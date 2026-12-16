mod flyout;
use crate::setup::{INSTALL, NOTICE, Stage};
mod picker;
pub use picker::{APPLY, SWATCH};
pub mod instance;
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
        UI::Controls::DRAWITEMSTRUCT,
        UI::Input::KeyboardAndMouse::EnableWindow,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const OPEN: usize = 9;
const DISMISS: usize = 12;
const PRESS: usize = 13;
const RELEASE: usize = 14;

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
pub const HIDE: usize = 11;
pub const GITHUB: usize = 35;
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
            WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize && IsWindowVisible(hwnd) != 0 => {
                DISMISS
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE if IsWindowVisible(hwnd) != 0 => HIDE,
            WM_ENDSESSION if w != 0 => EXIT,
            WM_COMMAND if w & 0xffff == 2 => HIDE,
            WM_SYSCOMMAND if w & 0xfff0 == SC_MINIMIZE as usize => HIDE,
            WM_COMMAND if w & 0xffff == EDIT && w >> 16 == EN_KILLFOCUS as usize => EDIT,
            WM_CTLCOLORDLG => return design::background(w as _, false),
            WM_CTLCOLOREDIT => return design::background(w as _, true),
            WM_DRAWITEM if l != 0 => {
                // SAFETY: WM_DRAWITEM supplies a borrowed DRAWITEMSTRUCT for this call.
                if let Err(e) = design::draw(&*(l as *const DRAWITEMSTRUCT)) {
                    warn(e)
                }
                return 1;
            }
            WM_COMMAND if w >> 16 == 0 && w != 1 => w & 0xffff,
            ICON if l as u32 == WM_LBUTTONDOWN => PRESS,
            ICON if l as u32 == WM_LBUTTONUP => RELEASE,
            ICON if l as u32 == WM_RBUTTONUP => MENU,
            _ => return 0,
        };
        if PostMessageW(hwnd, ACTION, action, 0) == 0 {
            warn(Error::last_os_error())
        }
        1
    }
}

// Explorer can take focus before delivering the very click that closed the
// flyout. Remember that press so its button-up won't open the window again.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum IconClick {
    #[default]
    Idle,
    Dismissed(u32),
    Closing,
}
impl IconClick {
    fn press(self, visible: bool, time: u32) -> Self {
        if visible || matches!(self, Self::Dismissed(t) if time.wrapping_sub(t)<200) {
            Self::Closing
        } else {
            Self::Idle
        }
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
    pub picker: picker::Picker,
    pub rgb: crate::color::Rgb,
    window: Window,
    theme: Theme,
    image: Icon,
    minutes: Option<u32>,
    subscription: HDEVNOTIFY,
    icon: NOTIFYICONDATAW,
    restart: u32,
    menu: Option<Menu>,
    click: IconClick,
    welcome: bool,
    installing: bool,
}

impl Tray {
    pub fn new() -> Result<Self> {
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
                uID: flyout::ICON_ID,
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
            let picker = picker::Picker::new(hwnd)?;
            let subscription = RegisterDeviceNotificationW(
                hwnd,
                (&raw const filter).cast(),
                DEVICE_NOTIFY_WINDOW_HANDLE,
            );
            if subscription.is_null() {
                return Err(Error::last_os_error());
            }
            let tray = Self {
                picker,
                rgb: [0, 128, 255],
                window,
                theme,
                minutes: None,
                image,
                subscription,
                icon,
                restart,
                menu: None,
                click: Default::default(),
                welcome: false,
                installing: false,
            };
            check(Shell_NotifyIconW(NIM_ADD, &tray.icon))?;
            Ok(tray)
        }
    }

    pub fn open(&self) {
        if let Err(e) = flyout::open(self.window.0, false) {
            warn(e)
        }
    }

    pub fn setup(&mut self, stage: Option<Stage>) -> Result<()> {
        let h = self.window.0;
        let welcome = stage.is_some();
        self.installing = stage.and_then(Stage::progress).is_some();
        self.theme.refresh(
            h,
            View {
                setup: stage,
                ..Default::default()
            },
        )?;
        // SAFETY: these IDs belong to the same dialog. Keep the title and
        // hide button in both views, and reveal Bluetooth only on connection.
        unsafe {
            if welcome != self.welcome {
                for id in [
                    20, 22, 23, EXIT, TOGGLE, LOGIN, 25, MINUS, EDIT, PLUS, 29, 30, SWATCH, NOTICE,
                    INSTALL,
                ] {
                    let show = matches!(id, NOTICE | INSTALL) == welcome;
                    ShowWindow(
                        GetDlgItem(h, id as i32),
                        if show { SW_SHOWNA } else { SW_HIDE },
                    );
                }
                self.welcome = welcome;
            }
            if let Some(stage) = stage {
                check(SetDlgItemTextW(
                    h,
                    NOTICE as i32,
                    wide(stage.message()).as_ptr(),
                ))?;
                check(SetDlgItemTextW(
                    h,
                    INSTALL as i32,
                    wide(&stage.label()).as_ptr(),
                ))?;
                EnableWindow(
                    GetDlgItem(h, INSTALL as i32),
                    i32::from(stage.progress().is_none()),
                );
            }
        }
        Ok(())
    }

    pub fn hide(&self) {
        self.picker.close();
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
            let label = format!("Light bar color {}", crate::color::hex(self.rgb));
            check(SetDlgItemTextW(h, SWATCH as i32, wide(&label).as_ptr()))?;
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
            let bt = link == Some(pad::Link::Bluetooth);
            let button = GetDlgItem(h, OFF as i32);
            EnableWindow(button, i32::from(bt));
            ShowWindow(button, if bt { SW_SHOWNA } else { SW_HIDE });
            check(SetDlgItemTextW(
                h,
                22,
                wide(link.map_or("", design::transport)).as_ptr(),
            ))?;
            EnableWindow(GetDlgItem(h, LOGIN as i32), i32::from(login.is_some()));
        }
        self.theme.refresh(
            h,
            View {
                setup: None,
                status: status.into(),
                rgb: self.rgb,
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
            item(0, status, MF_GRAYED)?;
            item(OPEN, "Open dsdows", 0)?;
            if !self.welcome {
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
                    "Disconnect Bluetooth controller",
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
            }
            item(EXIT, "Exit", 0)?;
            check(GetCursorPos(&mut p))?;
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

    pub fn action(&mut self) -> Result<Option<usize>> {
        // SAFETY: MSG is written before use. Dispatch runs on the window thread.
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if self.picker.filter(&m) {
                    continue;
                }
                match m.message {
                    WM_QUIT => return Ok(Some(EXIT)),
                    ACTION if m.wParam == DISMISS => {
                        let hwnd = self.window.0;
                        if !self.installing && IsWindowVisible(hwnd) != 0 {
                            if flyout::over_icon(hwnd) {
                                self.click = IconClick::Dismissed(m.time);
                            }
                            return Ok(Some(HIDE));
                        }
                    }
                    ACTION if m.wParam == PRESS => {
                        let visible = IsWindowVisible(self.window.0) != 0;
                        self.click = self.click.press(visible, m.time);
                    }
                    ACTION if matches!(m.wParam, OPEN | RELEASE) => {
                        let click = std::mem::take(&mut self.click);
                        if m.wParam == RELEASE
                            && (matches!(click, IconClick::Closing | IconClick::Dismissed(_))
                                || IsWindowVisible(self.window.0) != 0)
                        {
                            return Ok(Some(HIDE));
                        }
                        if let Err(e) = flyout::open(self.window.0, true) {
                            warn(e)
                        }
                    }
                    ACTION if m.wParam == GITHUB => {
                        // SAFETY: static UTF-16 URL and verb, no shell parameters.
                        let result = ShellExecuteW(
                            self.window.0,
                            w!("open"),
                            w!("https://github.com/il1rian/dsdows"),
                            null(),
                            null(),
                            SW_SHOWNORMAL,
                        ) as isize;
                        if result <= 32 {
                            warn(format!("Opening GitHub failed (ShellExecute {result})"));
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
    fn click_after_focus_loss() {
        assert_eq!(
            IconClick::Dismissed(20).press(false, 24),
            IconClick::Closing
        );
        assert_eq!(IconClick::Dismissed(20).press(false, 300), IconClick::Idle);
        assert_eq!(IconClick::Idle.press(true, 20), IconClick::Closing);
    }
    #[test]
    #[ignore = "creates a temporary icon and opens a flyout on an interactive desktop"]
    fn shell_flyout() -> Result<()> {
        let mut tray = Tray::new()?;
        let hwnd = tray.window.0;
        let pump = |tray: &mut Tray| -> Result<()> {
            while let Some(action) = tray.action()? {
                if action == HIDE {
                    tray.hide()
                }
            }
            Ok(())
        };
        // SAFETY: send callback messages only to the window owned by this test.
        unsafe {
            let click = |tray: &mut Tray| -> Result<()> {
                for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                    check(PostMessageW(
                        hwnd,
                        ICON,
                        flyout::ICON_ID as usize,
                        msg as isize,
                    ))?;
                }
                pump(tray)
            };
            assert_eq!(IsWindowVisible(hwnd), 0);
            click(&mut tray)?;
            assert_ne!(IsWindowVisible(hwnd), 0);
            let mut window = RECT::default();
            check(GetWindowRect(hwnd, &mut window))?;
            let anchor =
                flyout::bounds(hwnd).ok_or_else(|| Error::other("missing tray rectangle"))?;
            println!(
                "icon ({}, {})...({}, {}), flyout ({}, {})...({}, {})",
                anchor.left,
                anchor.top,
                anchor.right,
                anchor.bottom,
                window.left,
                window.top,
                window.right,
                window.bottom
            );
            assert!(window.bottom <= anchor.top || window.top >= anchor.bottom);
            click(&mut tray)?;
            assert_eq!(IsWindowVisible(hwnd), 0);
            click(&mut tray)?;
            assert_ne!(IsWindowVisible(hwnd), 0);
            let other = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Focus test"),
                WS_POPUP,
                0,
                0,
                2,
                2,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if other.is_null() {
                return Err(Error::last_os_error());
            }
            let other = Window(other);
            ShowWindow(other.0, SW_SHOW);
            assert_eq!(
                windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow(),
                other.0
            );
            pump(&mut tray)?;
            assert_eq!(IsWindowVisible(hwnd), 0);
        }
        Ok(())
    }
    #[test]
    #[ignore = "opens a non-activating test flyout on the Windows desktop"]
    fn color_picker() -> Result<()> {
        let mut tray = Tray::new()?;
        let hwnd = tray.window.0;
        // SAFETY: all messages target this test's dialog and its own children.
        unsafe {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            tray.picker.toggle([0x12, 0x34, 0x56])?;
            let picker = tray.picker.handle();
            let mut area = RECT::default();
            let mut swatch = RECT::default();
            check(GetWindowRect(picker, &mut area))?;
            check(GetWindowRect(GetDlgItem(hwnd, SWATCH as i32), &mut swatch))?;
            assert_eq!(area.right, swatch.right);
            assert!(area.bottom < swatch.top);
            assert_ne!(IsWindowVisible(picker), 0);
            check(SetDlgItemTextW(picker, picker::HEX, wide("XYZ").as_ptr()))?;
            assert_eq!(tray.picker.applied(), None);
            check(SetDlgItemTextW(
                picker,
                picker::HEX,
                wide("#E91A73").as_ptr(),
            ))?;
            SendDlgItemMessageW(picker, APPLY as i32, BM_CLICK, 0, 0);
            assert_eq!(tray.action()?, Some(APPLY));
            assert_eq!(tray.picker.applied(), Some([233, 26, 115]));
            assert_eq!(IsWindowVisible(picker), 0);

            tray.picker.toggle([0, 255, 0])?;
            let point = (25 << 16) | 30;
            SendMessageW(picker, WM_LBUTTONDOWN, 0, point);
            SendMessageW(picker, WM_LBUTTONUP, 0, point);
            let rgb = tray
                .picker
                .applied()
                .ok_or_else(|| Error::other("missing palette sample"))?;
            assert_ne!(rgb, [0, 255, 0]);
            assert!(rgb[1] > rgb[0]);
        }
        Ok(())
    }
    #[test]
    #[ignore = "exercises the welcome screen without launching the installer"]
    fn welcome_screen() -> Result<()> {
        let mut tray = Tray::new()?;
        let hwnd = tray.window.0;
        tray.setup(Some(Stage::Missing))?;
        // SAFETY: all controls belong to this test's non-activating dialog.
        unsafe {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let shown = |id: usize| IsWindowVisible(GetDlgItem(hwnd, id as i32)) != 0;
            let clickable = || {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(GetDlgItem(
                    hwnd,
                    INSTALL as i32,
                )) != 0
            };
            assert!(shown(21) && shown(GITHUB) && shown(NOTICE) && shown(INSTALL) && clickable());
            assert!(!shown(TOGGLE) && !shown(SWATCH) && !shown(EDIT));
            for stage in [
                Stage::Downloading(42),
                Stage::Verifying,
                Stage::Elevating,
                Stage::Installing,
            ] {
                tray.setup(Some(stage))?;
                assert!(!clickable());
                check(windows_sys::Win32::Graphics::Gdi::UpdateWindow(hwnd))?;
            }
            tray.setup(Some(Stage::Cancelled))?;
            assert!(clickable());
            tray.setup(None)?;
            assert!(!shown(INSTALL) && !shown(NOTICE));
            assert!(shown(21) && shown(GITHUB) && shown(TOGGLE) && shown(EDIT) && shown(SWATCH));
        }
        Ok(())
    }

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
