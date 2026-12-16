use crate::{
    hid,
    icon::{Icon, level},
    io::check,
    warn,
};
use pad::Battery;
use std::{
    io::{Error, Result},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::Input::KeyboardAndMouse::EnableWindow,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const OPEN: usize = 9;
const DELAY: usize = 24;
const ICON: u32 = WM_APP + 1;
const ACTION: u32 = WM_APP + 2;
pub const SCAN: usize = 1;
pub const RESUME: usize = 2;
pub const SUSPEND: usize = 7;
pub const MENU: usize = 3;
pub const EXIT: usize = 4;
pub const TOGGLE: usize = 5;
pub const OFF: usize = 6;
pub const LOGIN: usize = 8;
pub const TIME: usize = 100;
pub const MINUTES: [u32; 5] = [0, 1, 5, 10, 30];

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: messages are forwarded unchanged or converted to value-only actions.
    unsafe {
        let action = match msg {
            WM_DEVICECHANGE
                if w == DBT_DEVICEARRIVAL as usize || w == DBT_DEVICEREMOVECOMPLETE as usize =>
            {
                SCAN
            }
            WM_POWERBROADCAST if w == 4 => SUSPEND,
            WM_POWERBROADCAST if matches!(w, 7 | 18) => RESUME,
            WM_INITDIALOG => return 1,
            WM_CLOSE => {
                ShowWindow(hwnd, SW_HIDE);
                return 1;
            }
            WM_ENDSESSION if w != 0 => EXIT,
            WM_COMMAND if w & 0xffff == 2 => {
                ShowWindow(hwnd, SW_HIDE);
                return 1;
            }
            WM_COMMAND if w & 0xffff == DELAY => {
                if w >> 16 != CBN_SELCHANGE as usize {
                    return 0;
                }
                let index = SendDlgItemMessageW(hwnd, DELAY as i32, CB_GETCURSEL, 0, 0);
                let Some(&m) = MINUTES.get(index as usize) else {
                    return 0;
                };
                TIME + m as usize
            }
            WM_COMMAND if w >> 16 == 0 && w != 1 => w & 0xffff,
            ICON if l as u32 == WM_LBUTTONUP => OPEN,
            ICON if l as u32 == WM_RBUTTONUP => MENU,
            _ => return 0,
        };
        if PostMessageW(hwnd, ACTION, action, 0) == 0 {
            warn(Error::last_os_error())
        }
        1
    }
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: created on this thread and never destroyed by the callback.
        if let Err(e) = unsafe { check(DestroyWindow(self.0)) } {
            warn(e)
        }
    }
}

struct Font(HFONT);
impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: the window and its child controls have already been destroyed.
        if let Err(e) = unsafe { check(DeleteObject(self.0)) } {
            warn(e)
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

impl Window {
    fn setup(&self) -> Result<Font> {
        let h = self.0;
        // SAFETY: the dialog template supplies all of these controls. The
        // combo copies strings and the header font outlives both statics.
        unsafe {
            let base = SendDlgItemMessageW(h, 20, WM_GETFONT, 0, 0);
            let mut style = LOGFONTW::default();
            if GetObjectW(
                base as HGDIOBJ,
                size_of::<LOGFONTW>() as i32,
                (&raw mut style).cast(),
            ) == 0
            {
                return Err(Error::last_os_error());
            }
            style.lfHeight = style.lfHeight * 8 / 5;
            style.lfWeight = 600;
            let font = CreateFontIndirectW(&style);
            if font.is_null() {
                return Err(Error::last_os_error());
            }
            for m in MINUTES {
                let label = if m == 0 {
                    "Disabled".to_owned()
                } else {
                    format!("{m} min")
                };
                if SendDlgItemMessageW(
                    h,
                    DELAY as i32,
                    CB_ADDSTRING,
                    0,
                    wide(&label).as_ptr() as isize,
                ) < 0
                {
                    if let Err(e) = check(DeleteObject(font)) {
                        warn(e)
                    }
                    return Err(Error::other("auto-off list failed"));
                }
            }
            for id in [20, 21] {
                SendDlgItemMessageW(h, id, WM_SETFONT, font as usize, 1);
            }
            Ok(Font(font))
        }
    }
}

struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: popup is never attached to the window.
        if let Err(e) = unsafe { check(DestroyMenu(self.0)) } {
            warn(e)
        }
    }
}

pub struct Tray {
    window: Window,
    _header: Font,
    image: Icon,
    subscription: HDEVNOTIFY,
    icon: NOTIFYICONDATAW,
    restart: u32,
    menu: Option<Menu>,
}

impl Tray {
    pub fn new(hidden: bool) -> Result<Self> {
        let image = Icon::new(None)?;
        // SAFETY: resource 101 is the embedded modeless dialog and its
        // procedure has static lifetime. Registration copies the HID filter.
        unsafe {
            let hwnd = CreateDialogParamW(
                GetModuleHandleW(null()),
                101usize as *const u16,
                null_mut(),
                Some(procedure),
                0,
            );
            if hwnd.is_null() {
                return Err(Error::last_os_error());
            }
            let window = Window(hwnd);
            let header = window.setup()?;
            let restart = RegisterWindowMessageW(w!("TaskbarCreated"));
            if restart == 0 {
                return Err(Error::last_os_error());
            }
            let mut icon = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
                uCallbackMessage: ICON,
                hIcon: image.0,
                ..Default::default()
            };
            icon.szTip[..7].copy_from_slice(&wide("dsdows"));
            let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
                dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
                dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE,
                dbcc_classguid: hid::class(),
                ..Default::default()
            };
            let subscription = RegisterDeviceNotificationW(
                hwnd,
                (&raw const filter).cast(),
                DEVICE_NOTIFY_WINDOW_HANDLE,
            );
            if subscription.is_null() {
                return Err(Error::last_os_error());
            }
            let tray = Self {
                window,
                _header: header,
                image,
                subscription,
                icon,
                restart,
                menu: None,
            };
            check(Shell_NotifyIconW(NIM_ADD, &tray.icon))?;
            if !hidden {
                ShowWindow(hwnd, SW_SHOW);
            }
            Ok(tray)
        }
    }

    pub fn update(
        &mut self,
        status: &str,
        battery: Option<Battery>,
        enabled: bool,
        wireless: bool,
        timeout: u32,
    ) -> Result<()> {
        let h = self.window.0;
        let image = Icon::new(battery)?;
        let percent = level(battery).map_or_else(|| "--".into(), |n| format!("{n}%"));
        let state = match battery {
            Some(Battery::Charging(_)) => "Charging",
            Some(Battery::Discharging(_)) => "On battery",
            Some(Battery::Full) => "Full",
            _ => "Battery",
        };
        let tip = format!("dsdows - {status} - {percent} {state}");
        let mut icon = self.icon;
        icon.hIcon = image.0;
        icon.szTip.fill(0);
        for (dest, c) in icon.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
            *dest = c
        }
        let login = crate::login::enabled().map_err(warn).ok();
        // SAFETY: synchronous control messages copy their text. The replacement
        // icon is retained until both the taskbar and window finish using it.
        unsafe {
            check(Shell_NotifyIconW(NIM_MODIFY, &icon))?;
            SendMessageW(h, WM_SETICON, ICON_SMALL as usize, image.0 as isize);
            self.icon = icon;
            self.image = image;
            for (id, text) in [
                (21, percent.as_str()),
                (22, status),
                (23, state),
                (
                    TOGGLE as i32,
                    if enabled {
                        "Stop bridge"
                    } else {
                        "Start bridge"
                    },
                ),
            ] {
                check(SetDlgItemTextW(h, id, wide(text).as_ptr()))?;
            }
            EnableWindow(GetDlgItem(h, OFF as i32), i32::from(wireless));
            EnableWindow(GetDlgItem(h, LOGIN as i32), i32::from(login.is_some()));
            SendDlgItemMessageW(
                h,
                LOGIN as i32,
                BM_SETCHECK,
                usize::from(login == Some(true)),
                0,
            );
            if let Some(i) = MINUTES.iter().position(|&m| m == timeout) {
                SendDlgItemMessageW(h, DELAY as i32, CB_SETCURSEL, i, 0);
            }
        }
        Ok(())
    }

    pub fn show(
        &mut self,
        status: &str,
        enabled: bool,
        wireless: bool,
        timeout: u32,
    ) -> Result<()> {
        // SAFETY: all strings are terminated and copied by AppendMenuW. A
        // modeless popup stays owned until the next invocation or shutdown.
        unsafe {
            let h = CreatePopupMenu();
            if h.is_null() {
                return Err(Error::last_os_error());
            }
            let menu = Menu(h);
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_STYLE,
                dwStyle: MNS_MODELESS,
                ..Default::default()
            };
            check(SetMenuInfo(h, &info))?;
            let item = |id: usize, label: &str, flags: u32| {
                let text: Vec<_> = label.encode_utf16().chain([0]).collect();
                check(AppendMenuW(h, flags, id, text.as_ptr()))
            };
            item(0, status, MF_GRAYED)?;
            item(OPEN, "Open dsdows", 0)?;
            item(
                TOGGLE,
                if enabled {
                    "Stop bridge"
                } else {
                    "Start bridge"
                },
                0,
            )?;
            item(
                OFF,
                "Power off controller (Bluetooth)",
                if wireless { 0 } else { MF_GRAYED },
            )?;
            item(0, "", MF_SEPARATOR)?;
            for m in MINUTES {
                let label = if m == 0 {
                    "Auto-off disabled".to_owned()
                } else {
                    format!("Auto-off after {m} min")
                };
                item(
                    TIME + m as usize,
                    &label,
                    if m == timeout { MF_CHECKED } else { 0 },
                )?;
            }
            item(0, "", MF_SEPARATOR)?;
            let flags = match crate::login::enabled() {
                Ok(true) => MF_CHECKED,
                Ok(false) => 0,
                Err(e) => {
                    warn(e);
                    MF_GRAYED
                }
            };
            item(LOGIN, "Run at login", flags)?;
            item(EXIT, "Exit", 0)?;
            let mut p = POINT::default();
            check(GetCursorPos(&mut p))?;
            let hwnd = self.window.0;
            if SetForegroundWindow(hwnd) == 0 {
                warn("cannot foreground tray menu")
            }
            check(TrackPopupMenu(
                h,
                TPM_RIGHTBUTTON,
                p.x,
                p.y,
                0,
                hwnd,
                null(),
            ))?;
            self.menu = Some(menu);
            Ok(())
        }
    }

    pub fn action(&self) -> Result<Option<usize>> {
        // SAFETY: MSG is written before use. Dispatch runs on the window thread.
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                match m.message {
                    WM_QUIT => return Ok(Some(EXIT)),
                    ACTION if m.wParam == OPEN => {
                        ShowWindow(self.window.0, SW_RESTORE);
                        if SetForegroundWindow(self.window.0) == 0 {
                            warn("cannot foreground dsdows")
                        }
                    }
                    ACTION => return Ok(Some(m.wParam)),
                    id if id == self.restart => check(Shell_NotifyIconW(NIM_ADD, &self.icon))?,
                    _ => {
                        if IsDialogMessageW(self.window.0, &m) != 0 {
                            continue;
                        }
                        TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                }
            }
        }
        Ok(None)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: both registrations belong to this still-live window.
        unsafe {
            if let Err(e) = check(Shell_NotifyIconW(NIM_DELETE, &self.icon)) {
                warn(e)
            }
            if let Err(e) = check(UnregisterDeviceNotification(self.subscription)) {
                warn(e)
            }
        }
    }
}

pub fn wait(events: &[HANDLE], ms: u32) -> Result<u32> {
    // SAFETY: caller supplies live event handles for the duration of the wait.
    let result = unsafe {
        MsgWaitForMultipleObjectsEx(
            events.len() as u32,
            events.as_ptr(),
            ms,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        )
    };
    if result == WAIT_FAILED {
        Err(Error::last_os_error())
    } else {
        Ok(result)
    }
}
