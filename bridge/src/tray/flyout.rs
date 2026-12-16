use crate::{io::check, warn};
use std::io::{Error, Result};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub const ICON_ID: u32 = 1;

pub(super) fn bounds(hwnd: HWND) -> Option<RECT> {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    };
    let mut rect = RECT::default();
    // SAFETY: the identifier names our registered icon and rect is writable.
    let result = unsafe { Shell_NotifyIconGetRect(&id, &mut rect) };
    if result < 0 || rect.right <= rect.left || rect.bottom <= rect.top {
        warn(format!(
            "Tray icon bounds unavailable ({result:#x}), using fallback position"
        ));
        None
    } else {
        Some(rect)
    }
}

fn origin(work: RECT, anchor: RECT, width: i32, height: i32, gap: i32) -> POINT {
    let x = anchor.left + (anchor.right - anchor.left) / 2 - width / 2;
    let above = anchor.top.min(work.bottom) - gap - height;
    let below = anchor.bottom.max(work.top) + gap;
    let y = if above < work.top && below + height <= work.bottom {
        below
    } else {
        above
    };
    POINT {
        x: x.clamp(work.left, (work.right - width).max(work.left)),
        y: y.clamp(work.top, (work.bottom - height).max(work.top)),
    }
}

pub fn open(hwnd: HWND, from_tray: bool) -> Result<()> {
    let mut anchor = bounds(hwnd);
    let mut window = RECT::default();
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: all coordinates are in screen space. The borrowed monitor handle
    // needs no cleanup and the dialog remains owned by the calling thread.
    unsafe {
        let display = if let Some(rect) = anchor {
            MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST)
        } else if from_tray {
            let mut p = POINT::default();
            check(GetCursorPos(&mut p))?;
            anchor = Some(RECT {
                left: p.x,
                top: p.y,
                right: p.x,
                bottom: p.y,
            });
            MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
        };
        check(GetMonitorInfoW(display, &mut monitor))?;
        check(GetWindowRect(hwnd, &mut window))?;
        let work = monitor.rcWork;
        let anchor = anchor.unwrap_or(RECT {
            left: work.right,
            right: work.right,
            top: work.bottom,
            bottom: work.bottom,
        });
        let width = window.right - window.left;
        let gap = (windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as i32 / 12).max(1);
        let pos = origin(work, anchor, width, window.bottom - window.top, gap);
        check(SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            pos.x,
            pos.y,
            0,
            0,
            SWP_NOSIZE | SWP_SHOWWINDOW,
        ))?;
        if SetForegroundWindow(hwnd) == 0 && GetForegroundWindow() != hwnd {
            ShowWindow(hwnd, SW_HIDE);
            return Err(Error::other("Cannot activate tray flyout"));
        }
    }
    Ok(())
}

pub fn over_icon(hwnd: HWND) -> bool {
    let mut p = POINT::default();
    // SAFETY: p receives one screen-space point.
    if let Err(e) = unsafe { check(GetCursorPos(&mut p)) } {
        warn(e);
        return false;
    }
    bounds(hwnd)
        .is_some_and(|r| (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn place(work: RECT, left: i32, top: i32) -> (i32, i32) {
        let p = origin(
            work,
            RECT {
                left,
                top,
                right: left + 20,
                bottom: top + 20,
            },
            500,
            280,
            8,
        );
        (p.x, p.y)
    }
    #[test]
    fn bottom_taskbar_and_corners() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(place(work, 1300, 1050), (1060, 752));
        assert_eq!(place(work, 1900, 1050), (1420, 752));
        assert_eq!(place(work, 0, 1050), (0, 752));
    }
    #[test]
    fn secondary_screen_top_taskbar_and_overflow() {
        let work = RECT {
            left: -1600,
            top: 40,
            right: 0,
            bottom: 900,
        };
        assert_eq!(place(work, -400, 10), (-640, 48));
        assert_eq!(place(work, -300, 720), (-540, 432));
        assert_eq!(place(work, -10, 880), (-500, 592));
    }
}
