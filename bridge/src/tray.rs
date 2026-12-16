use crate::{
    design::{self, Theme, View},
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
        System::LibraryLoader::GetModuleHandleW,
        UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODT_MENU},
        UI::Input::KeyboardAndMouse::{EnableWindow, ReleaseCapture},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const MORE: usize = 12;
const OPEN: usize = 9;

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
pub const MINIMIZE: usize = 10;
pub const HIDE: usize = 11;
pub const MINUS: usize = 26;
pub const EDIT: usize = 27;
pub const PLUS: usize = 28;
pub const MAX_MINUTES: u32 = 9999;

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
            WM_CLOSE => HIDE,
            WM_LBUTTONDOWN => {
                ReleaseCapture();
                SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    HTCAPTION as usize,
                    GetMessagePos() as isize,
                );
                return 1;
            }
            WM_ENDSESSION if w != 0 => EXIT,
            WM_COMMAND if w & 0xffff == 2 => HIDE,
            WM_COMMAND if w & 0xffff == MINIMIZE => {
                ShowWindow(hwnd, SW_MINIMIZE);
                return 1;
            }
            WM_COMMAND if w & 0xffff == EDIT && w >> 16 == EN_KILLFOCUS as usize => EDIT,
            WM_CTLCOLORDLG => return design::background(w as _, false),
            WM_CTLCOLOREDIT => return design::background(w as _, true),
            WM_COMMAND if w == MENU => MORE,
            WM_MEASUREITEM if l != 0 => {
                let item = &mut *(l as *mut MEASUREITEMSTRUCT);
                if item.CtlType != ODT_MENU {
                    return 0;
                }
                let mut bounds = RECT {
                    right: 115,
                    bottom: 16,
                    ..Default::default()
                };
                if MapDialogRect(hwnd, &mut bounds) == 0 {
                    return 0;
                }
                item.itemWidth = bounds.right as u32;
                item.itemHeight = bounds.bottom as u32;
                return 1;
            }
            WM_DRAWITEM if l != 0 => {
                // SAFETY: WM_DRAWITEM supplies a borrowed DRAWITEMSTRUCT for this call.
                if let Err(e) = design::draw(&*(l as *const DRAWITEMSTRUCT)) {
                    warn(e)
                }
                return 1;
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

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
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
    theme: Theme,
    image: Icon,
    minutes: Option<u32>,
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
            check(SetWindowTextW(hwnd, w!("dsdows")))?;
            let theme = Theme::start(hwnd)?;
            const LIMIT_TEXT: u32 = 0x00c5;
            SendDlgItemMessageW(hwnd, EDIT as i32, LIMIT_TEXT, 4, 0);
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
                theme,
                minutes: None,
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

    pub fn hide(&self) {
        // SAFETY: this thread owns the modeless window.
        unsafe {
            ShowWindow(self.window.0, SW_HIDE);
        }
    }

    pub fn read_timeout(&mut self, current: u32, action: usize) -> u32 {
        let mut text = [0; 6];
        // SAFETY: text holds six UTF-16 units including the terminator.
        let n = unsafe {
            GetDlgItemTextW(
                self.window.0,
                EDIT as i32,
                text.as_mut_ptr(),
                text.len() as i32,
            )
        };
        self.minutes = None;
        let m = parse_minutes(&String::from_utf16_lossy(&text[..n as usize])).unwrap_or(current);
        match action {
            MINUS => m.saturating_sub(1),
            PLUS => (m + 1).min(MAX_MINUTES),
            _ => m,
        }
    }

    pub fn update(
        &mut self,
        status: &str,
        battery: Option<Battery>,
        enabled: bool,
        link: Option<pad::Link>,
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

        let tip = match link {
            Some(link) => format!(
                "dsdows - {} / {status} - {percent} {state}",
                design::transport(link)
            ),
            None => format!("dsdows - {status}"),
        };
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
            check(SetDlgItemTextW(h, 20, wide(&tip).as_ptr()))?;
            check(SetDlgItemTextW(
                h,
                TOGGLE as i32,
                wide(if enabled {
                    "Stop Xbox 360 bridge"
                } else {
                    "Start Xbox 360 bridge"
                })
                .as_ptr(),
            ))?;
            if self.minutes != Some(timeout) {
                check(SetDlgItemInt(h, EDIT as i32, timeout, 0))?;
                self.minutes = Some(timeout);
            }
            EnableWindow(GetDlgItem(h, LOGIN as i32), i32::from(login.is_some()));
        }
        self.theme.refresh(
            h,
            View {
                status: status.into(),
                link,
                battery,
                enabled,
                login: login == Some(true),
            },
        )
    }

    pub fn show(
        &mut self,
        status: &str,
        enabled: bool,
        wireless: bool,
        timeout: u32,
        compact: bool,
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
            let hwnd = self.window.0;
            let mut p = POINT::default();
            if compact {
                let mut bounds = RECT::default();
                check(GetWindowRect(GetDlgItem(hwnd, MENU as i32), &mut bounds))?;
                p.x = bounds.right;
                p.y = bounds.bottom;
                check(AppendMenuW(
                    h,
                    MF_OWNERDRAW | if wireless { 0 } else { MF_GRAYED },
                    OFF,
                    null(),
                ))?;
                check(AppendMenuW(h, MF_OWNERDRAW, EXIT, null()))?;
            } else {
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
                let delay = if timeout == 0 {
                    "Auto-off disabled".into()
                } else {
                    format!("Auto-off after {timeout} min")
                };
                item(0, &delay, MF_GRAYED)?;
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
                check(GetCursorPos(&mut p))?;
            }
            if SetForegroundWindow(hwnd) == 0 {
                warn("cannot foreground tray menu")
            }
            check(TrackPopupMenu(
                h,
                TPM_RIGHTBUTTON | if compact { TPM_RIGHTALIGN } else { 0 },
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
                    WM_KEYDOWN
                        if m.wParam == 13 && m.hwnd == GetDlgItem(self.window.0, EDIT as i32) =>
                    {
                        return Ok(Some(EDIT));
                    }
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

pub fn parse_minutes(s: &str) -> Option<u32> {
    s.parse().ok().filter(|&m| m <= MAX_MINUTES)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_minutes() {
        for n in [0, 1, 7, 42, 9999] {
            assert_eq!(parse_minutes(&n.to_string()), Some(n))
        }
        for bad in ["", "-1", "5m", "0.5", "10000"] {
            assert_eq!(parse_minutes(bad), None)
        }
    }
}
