use super::{ACTION, Window, wide};
use crate::{
    color::{self, Hsv, Rgb},
    design,
    io::check,
    warn,
};
use std::{
    cell::Cell,
    io::{Error, Result},
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::DRAWITEMSTRUCT, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub const SWATCH: usize = 31;
pub(super) const HEX: i32 = 32;
pub const APPLY: usize = 33;
const CANCEL: usize = 34;

#[derive(Clone, Copy)]
enum Drag {
    Plane,
    Hue,
}
thread_local! {
    static DRAFT:Cell<Hsv>=const{Cell::new(Hsv{hue:0.,saturation:0.,value:0.})};
    static DRAG:Cell<Option<Drag>>=const{Cell::new(None)};
}

fn ink(rgb: Rgb) -> u32 {
    u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]])
}

struct Palette {
    w: i32,
    h: i32,
    pad: i32,
    right: i32,
    bottom: i32,
}
impl Palette {
    fn new(hwnd: HWND) -> Result<Self> {
        let mut rect = RECT::default();
        // SAFETY: hwnd is the picker, rect receives its client bounds.
        unsafe { check(GetClientRect(hwnd, &mut rect))? }
        let (w, h) = (rect.right, rect.bottom);
        if !(60..=4096).contains(&w) || !(50..=4096).contains(&h) {
            return Err(Error::other("invalid picker size"));
        }
        let pad = w / 21;
        Ok(Self {
            w,
            h,
            pad,
            right: w - 4 * pad,
            bottom: h * 2 / 3,
        })
    }
    fn input(&self, x: i32, y: i32, start: bool) -> Option<Hsv> {
        let p = self.pad;
        if start {
            let hit = if !(p..=self.bottom).contains(&y) {
                None
            } else if (p..=self.right).contains(&x) {
                Some(Drag::Plane)
            } else if (self.right + p..=self.w - p).contains(&x) {
                Some(Drag::Hue)
            } else {
                None
            };
            DRAG.set(hit);
        }
        let mut hsv = DRAFT.get();
        let fraction = (y - p) as f32 / (self.bottom - p) as f32;
        match DRAG.get()? {
            Drag::Plane => {
                hsv.saturation = ((x - p) as f32 / (self.right - p) as f32).clamp(0., 1.);
                hsv.value = 1. - fraction.clamp(0., 1.);
            }
            Drag::Hue => hsv.hue = fraction.clamp(0., 1.),
        }
        Some(hsv)
    }

    fn paint(&self, dc: HDC) -> Result<()> {
        let Self {
            w,
            h,
            pad: p,
            right,
            bottom,
        } = *self;
        let hsv = DRAFT.get();
        let mut pixels = vec![0xff111b2a; (w * h) as usize];
        let sx = p + ((right - p) as f32 * hsv.saturation).round() as i32;
        let sy = p + ((bottom - p) as f32 * (1. - hsv.value)).round() as i32;
        let hy = p + ((bottom - p) as f32 * hsv.hue).round() as i32;
        let radius = p / 2;
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
                *pixel = 0xff536579
            }
            if (p..=bottom).contains(&y) {
                let v = (y - p) as f32 / (bottom - p) as f32;
                if (p..=right).contains(&x) {
                    *pixel = ink(Hsv {
                        hue: hsv.hue,
                        saturation: (x - p) as f32 / (right - p) as f32,
                        value: 1. - v,
                    }
                    .rgb());
                } else if (right + p..=w - p).contains(&x) {
                    *pixel = ink(Hsv {
                        hue: v,
                        saturation: 1.,
                        value: 1.,
                    }
                    .rgb());
                }
            }
            let distance = (x - sx).pow(2) + (y - sy).pow(2);
            if ((radius - 2).pow(2)..=(radius + 1).pow(2)).contains(&distance) {
                *pixel = if distance > radius * radius {
                    0xff000000
                } else {
                    0xffffffff
                };
            }
            if (right + p - 3..=w - p + 3).contains(&x) && (y - hy).abs() <= 2 {
                *pixel = if (y - hy).abs() == 2 {
                    0xff000000
                } else {
                    0xffffffff
                };
            }
            let top = h * 3 / 4;
            if (p..p + h / 6).contains(&x) && (top..top + h / 6).contains(&y) {
                *pixel = ink(hsv.rgb())
            }
        }
        design::blit(dc, 0, 0, w, h, &pixels)
    }
}

fn read(hwnd: HWND) -> Option<Rgb> {
    let mut text = [0; 9];
    // SAFETY: buffer length includes room for a terminator.
    let len = unsafe { GetDlgItemTextW(hwnd, HEX, text.as_mut_ptr(), 9) };
    color::parse(&String::from_utf16_lossy(&text[..len as usize]))
}

fn set(hwnd: HWND, hsv: Hsv) -> Result<()> {
    DRAFT.set(hsv);
    // SAFETY: synchronous copy of a terminated color string.
    unsafe {
        check(SetDlgItemTextW(
            hwnd,
            HEX,
            wide(&color::hex(hsv.rgb())).as_ptr(),
        ))?;
        check(InvalidateRect(hwnd, null(), 0))
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: the dialog owns both children. Pointer arguments are used only
    // during the matching synchronous message. No references survive dispatch.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if let Err(e) = Palette::new(hwnd).and_then(|p| p.paint(dc)) {
                    warn(e)
                }
                EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return 1,
            WM_CTLCOLOREDIT => return design::background(w as _, true),
            WM_DRAWITEM if l != 0 => {
                if let Err(e) = design::draw(&*(l as *const DRAWITEMSTRUCT)) {
                    warn(e)
                }
            }
            WM_LBUTTONDOWN | WM_MOUSEMOVE if msg == WM_LBUTTONDOWN || GetCapture() == hwnd => {
                let x = l as i16 as i32;
                let y = (l >> 16) as i16 as i32;
                match Palette::new(hwnd) {
                    Ok(p) => {
                        if let Some(hsv) = p.input(x, y, msg == WM_LBUTTONDOWN) {
                            if msg == WM_LBUTTONDOWN {
                                SetCapture(hwnd);
                            }
                            if let Err(e) = set(hwnd, hsv) {
                                warn(e)
                            }
                        }
                    }
                    Err(e) => warn(e),
                }
            }
            WM_LBUTTONUP if GetCapture() == hwnd => {
                ReleaseCapture();
            }
            WM_CAPTURECHANGED => DRAG.set(None),
            WM_COMMAND if w & 0xffff == HEX as usize && w >> 16 == EN_CHANGE as usize => {
                let color = read(hwnd);
                EnableWindow(GetDlgItem(hwnd, APPLY as i32), i32::from(color.is_some()));
                if let Some(rgb) = color
                    && rgb != DRAFT.get().rgb()
                {
                    DRAFT.set(Hsv::from_rgb(rgb));
                    if let Err(e) = check(InvalidateRect(hwnd, null(), 0)) {
                        warn(e)
                    }
                }
            }
            WM_COMMAND if matches!(w, 1 | 2 | APPLY) => {
                let action = if w == 2 { CANCEL } else { APPLY };
                if let Err(e) = check(PostMessageW(GetParent(hwnd), ACTION, action, 0)) {
                    warn(e)
                }
            }
            _ => return 0,
        }
        1
    }
}

pub struct Picker(Window);
impl Picker {
    pub fn new(parent: HWND) -> Result<Self> {
        // SAFETY: embedded resource 102 is a child dialog of the main window.
        unsafe {
            let h = CreateDialogParamW(
                GetModuleHandleW(null()),
                102usize as *const u16,
                parent,
                Some(procedure),
                0,
            );
            if h.is_null() {
                return Err(Error::last_os_error());
            }
            SendDlgItemMessageW(h, HEX, 0x00c5, 7, 0);
            Ok(Self(Window(h)))
        }
    }
    pub(super) fn handle(&self) -> HWND {
        self.0.0
    }
    pub fn close(&self) {
        // SAFETY: the picker is owned until before its parent is destroyed.
        unsafe {
            let h = self.handle();
            if GetCapture() == h {
                ReleaseCapture();
            }
            if IsChild(h, GetFocus()) != 0 {
                SetFocus(GetDlgItem(GetParent(h), SWATCH as i32));
            }
            ShowWindow(h, SW_HIDE);
        }
    }
    pub fn toggle(&self, rgb: Rgb) -> Result<()> {
        let h = self.handle();
        // SAFETY: the template provides the edit field and the parent stays live.
        unsafe {
            if IsWindowVisible(h) != 0 {
                self.close();
                return Ok(());
            }
            set(h, Hsv::from_rgb(rgb))?;
            let parent = GetParent(h);
            let mut anchor = RECT::default();
            let mut panel = RECT::default();
            check(GetWindowRect(
                GetDlgItem(parent, SWATCH as i32),
                &mut anchor,
            ))?;
            check(GetWindowRect(h, &mut panel))?;
            let mut point = POINT {
                x: anchor.right - panel.right + panel.left,
                y: anchor.top - panel.bottom + panel.top - 5,
            };
            check(ScreenToClient(parent, &mut point))?;
            check(SetWindowPos(
                h,
                HWND_TOP,
                point.x,
                point.y,
                0,
                0,
                SWP_NOSIZE | SWP_SHOWWINDOW,
            ))?;
            SetFocus(GetDlgItem(h, HEX));
            SendDlgItemMessageW(h, HEX, 0x00b1, 0, -1);
        }
        Ok(())
    }
    pub fn applied(&self) -> Option<Rgb> {
        let rgb = read(self.handle())?;
        self.close();
        Some(rgb)
    }
    pub fn filter(&self, msg: &MSG) -> bool {
        let h = self.handle();
        // SAFETY: called only with a live message from the dialog thread.
        unsafe {
            if IsWindowVisible(h) == 0 {
                return false;
            }
            if msg.message == ACTION && msg.wParam == CANCEL {
                self.close();
                return true;
            }
            if msg.hwnd == h || IsChild(h, msg.hwnd) != 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == 13 && msg.hwnd == GetDlgItem(h, HEX) {
                    if read(h).is_some()
                        && let Err(e) = check(PostMessageW(GetParent(h), ACTION, APPLY, 0))
                    {
                        warn(e)
                    }
                    return true;
                }
                if msg.message == WM_KEYDOWN && msg.wParam == 27 {
                    self.close();
                    return true;
                }
                return IsDialogMessageW(h, msg) != 0;
            }
            if matches!(msg.message, WM_LBUTTONDOWN | WM_RBUTTONDOWN)
                && GetDlgCtrlID(msg.hwnd) != SWATCH as i32
            {
                self.close();
            }
            false
        }
    }
}
