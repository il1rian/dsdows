mod paint;
use crate::{
    io::check,
    tray::{HIDE, LOGIN, MENU, MINIMIZE, MINUS, OFF, PLUS, TOGGLE},
};
use pad::Battery;
use paint::{Canvas, Renderer};
use std::{cell::RefCell, io::Result};
use windows_sys::Win32::{Foundation::HWND, Graphics::Gdi::*, UI::Controls::*};

const BASE: u32 = 0xff0b_1019;
const WHITE: u32 = 0xfff2_f6ff;
const MUTED: u32 = 0xff99_aac2;
const LINE: u32 = 0xff2b_394d;
const CYAN: u32 = 0xff46_eff4;
const YELLOW: u32 = 0xffff_e64a;
const GREEN: u32 = 0xff64_f5ae;
const FIELD: u32 = 0xff1b_2b3c;

pub fn transport(link: pad::Link) -> &'static str {
    match link {
        pad::Link::Usb => "USB",
        pad::Link::Bluetooth => "Bluetooth",
    }
}

#[derive(Default)]
pub struct View {
    pub status: String,
    pub link: Option<pad::Link>,
    pub battery: Option<Battery>,
    pub enabled: bool,
    pub login: bool,
}

thread_local! {
    static UI:RefCell<Option<(Renderer,View)>>=const{RefCell::new(None)};
}

pub struct Theme;
impl Theme {
    pub fn start(hwnd: HWND) -> Result<Self> {
        let renderer = Renderer::new(hwnd)?;
        UI.with(|ui| ui.replace(Some((renderer, View::default()))));
        Ok(Self)
    }
    pub fn refresh(&self, h: HWND, view: View) -> Result<()> {
        UI.with_borrow_mut(|ui| {
            if let Some((_, state)) = ui {
                *state = view
            }
        });
        // SAFETY: invalidate this modeless dialog and all its own controls.
        unsafe {
            check(RedrawWindow(
                h,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN,
            ))
        }
    }
}
impl Drop for Theme {
    fn drop(&mut self) {
        UI.with(|ui| ui.take());
    }
}

pub fn background(dc: HDC, edit: bool) -> isize {
    let rgb = |argb: u32| argb.swap_bytes() >> 8;
    let color = rgb(if edit { FIELD } else { BASE });
    // SAFETY: the dialog supplies the DC. The stock brush is system-owned.
    unsafe {
        SetDCBrushColor(dc, color);
        if edit {
            SetTextColor(dc, rgb(CYAN));
            SetBkColor(dc, color);
        }
        GetStockObject(DC_BRUSH) as isize
    }
}

pub fn draw(item: &DRAWITEMSTRUCT) -> Result<()> {
    UI.with_borrow(|ui| {
        let Some((renderer, state)) = ui else {
            return Ok(());
        };
        if item.CtlType == ODT_MENU {
            return renderer.render(item, 216., |c| {
                let area = [0., 0., c.width, c.height];
                let ink = if item.itemState & (ODS_DISABLED | ODS_GRAYED) != 0 {
                    MUTED
                } else {
                    WHITE
                };
                if item.itemState & ODS_SELECTED != 0 {
                    c.rounded(area, 0., FIELD)?
                }
                let label = if item.itemID as usize == OFF {
                    "Power off controller"
                } else {
                    "Exit dsdows"
                };
                c.text(
                    label,
                    [10., 0., c.width - 12., c.height],
                    15.,
                    ink,
                    false,
                    false,
                )
            });
        }
        let id = item.CtlID as usize;
        let units = match id {
            21 => 207,
            MENU | MINIMIZE | HIDE => 23,
            25 => 175,
            PLUS | MINUS => 19,
            _ => 252,
        };
        renderer.render(item, units as f32 * 1.8, |c| {
            state.paint(c, id, item.itemState)
        })
    })
}

// Slanted lettering for the draggable title strip, drawn on a 14-unit grid.
fn wordmark(c: &Canvas) -> Result<()> {
    let top = (c.height - 14.) / 2.;
    let mut x = 19.;
    for ch in "DSDOWS".chars() {
        let shape = |points: &[[f32; 2]], ink| {
            let path: Vec<_> = points
                .iter()
                .map(|&[u, v]| [x + u + (14. - v) * 0.23, top + v])
                .collect();
            c.polygon(&path, ink)
        };
        match ch {
            'D' | 'O' => {
                let cut = if ch == 'D' { 0. } else { 3. };
                shape(
                    &[
                        [cut, 0.],
                        [12., 0.],
                        [15., 3.],
                        [15., 11.],
                        [12., 14.],
                        [cut, 14.],
                        [0., 14. - cut],
                        [0., cut],
                    ],
                    YELLOW,
                )?;
                shape(
                    &[
                        [4., 3.5],
                        [10., 3.5],
                        [11., 4.5],
                        [11., 9.5],
                        [10., 10.5],
                        [4., 10.5],
                    ],
                    BASE,
                )?;
            }
            'W' => shape(
                &[
                    [0., 0.],
                    [4., 0.],
                    [5., 9.],
                    [8., 4.],
                    [10., 4.],
                    [12., 9.],
                    [14., 0.],
                    [18., 0.],
                    [15., 14.],
                    [11., 14.],
                    [9., 10.],
                    [7., 14.],
                    [2., 14.],
                ],
                YELLOW,
            )?,
            _ => shape(
                &[
                    [3., 0.],
                    [15., 0.],
                    [14., 3.5],
                    [4., 3.5],
                    [4., 5.],
                    [13., 6.],
                    [15., 8.],
                    [15., 11.],
                    [12., 14.],
                    [0., 14.],
                    [1., 10.5],
                    [11., 10.5],
                    [11., 9.],
                    [2., 8.],
                    [0., 6.],
                    [0., 3.],
                ],
                YELLOW,
            )?,
        }
        x += if ch == 'W' { 20. } else { 17. };
    }
    c.rounded([x + 13., top + 7., c.width - x - 22., 1.], 0., LINE)
}

impl View {
    fn paint(&self, c: &Canvas, id: usize, flags: u32) -> Result<()> {
        let (w, h) = (c.width, c.height);
        let focus = flags & ODS_FOCUS != 0 && flags & ODS_NOFOCUSRECT == 0;
        let down = flags & ODS_SELECTED != 0;
        let disabled = flags & ODS_DISABLED != 0;
        let fg = if disabled {
            MUTED
        } else if focus || down {
            CYAN
        } else {
            WHITE
        };
        let mid = h / 2.;
        match id {
            21 => wordmark(c),
            20 => self.connection(c),
            MENU | MINIMIZE | HIDE | MINUS | PLUS => {
                let field = matches!(id, MINUS | PLUS);
                if field || down || focus {
                    c.rounded([0., 0., w, h], 0., if down { LINE } else { FIELD })?
                }
                let ink = if field { CYAN } else { fg };
                let x = w / 2.;
                match id {
                    MENU => {
                        for i in [-6., 0., 6.] {
                            c.rounded([x + i - 1.5, mid - 1.5, 3., 3.], 1.5, ink)?
                        }
                    }
                    HIDE => {
                        for s in [-1., 1.] {
                            c.polygon(
                                &[
                                    [x - 6., mid - s * 5.],
                                    [x - 5., mid - s * 6.],
                                    [x + 6., mid + s * 5.],
                                    [x + 5., mid + s * 6.],
                                ],
                                ink,
                            )?
                        }
                    }
                    _ => {
                        c.rounded([x - 6., mid - 1., 12., 2.], 0., ink)?;
                        if id == PLUS {
                            c.rounded([x - 1., mid - 6., 2., 12.], 0., ink)?
                        }
                    }
                }
                Ok(())
            }
            LOGIN | TOGGLE => {
                let bridge = id == TOGGLE;
                let on = if bridge { self.enabled } else { self.login };
                if down || focus {
                    c.rounded([0., 0., w, h], 0., FIELD)?
                }
                c.text(
                    if bridge {
                        "Xbox 360 bridge"
                    } else {
                        "Run at login"
                    },
                    [0., 0., 180., h],
                    16.,
                    fg,
                    false,
                    false,
                )?;
                if bridge && self.link.is_some() {
                    let active = self.status == "Virtual controller active";
                    let label = if active {
                        "ACTIVE"
                    } else {
                        self.status.as_str()
                    };
                    c.text(
                        label,
                        [186., 0., 190., h],
                        13.,
                        if active { CYAN } else { YELLOW },
                        false,
                        true,
                    )?;
                }
                let x = w - 46.;
                let edge = if on { CYAN } else { 0xff506075 };
                c.polygon(
                    &[
                        [x + 4., mid - 10.],
                        [w, mid - 10.],
                        [w - 4., mid + 10.],
                        [x, mid + 10.],
                    ],
                    edge,
                )?;
                let left = x + if on { 25. } else { 4. };
                c.polygon(
                    &[
                        [left + 3., mid - 7.],
                        [left + 17., mid - 7.],
                        [left + 14., mid + 7.],
                        [left, mid + 7.],
                    ],
                    if on { BASE } else { WHITE },
                )?;
                c.rounded([0., h - 1., w, 1.], 0., LINE)
            }
            25 => {
                c.text("Auto-off", [0., 0., 96., h], 16., WHITE, false, false)?;
                c.text(
                    "MINUTES  /  0 = OFF",
                    [101., 0., 207., h],
                    13.,
                    MUTED,
                    false,
                    false,
                )
            }
            _ => Ok(()),
        }
    }

    fn connection(&self, c: &Canvas) -> Result<()> {
        let (w, h) = (c.width, c.height);
        let connected = self.link.is_some();
        let ink = if connected { GREEN } else { MUTED };
        let label = if connected {
            "Connected"
        } else if self.enabled {
            "Disconnected"
        } else {
            "Stopped"
        };
        c.rounded([3., h / 2. - 4.5, 9., 9.], 4.5, ink)?;
        c.text(label, [20., 0., 204., h], 23., ink, true, false)?;
        if let Some(link) = self.link {
            c.rounded([155., h / 2. - 2., 4., 4.], 2., MUTED)?;
            let text = match self.battery {
                Some(Battery::Full) => "100%".into(),
                Some(Battery::Charging(n)) => format!("{n}% +"),
                Some(Battery::Discharging(n)) => format!("{n}%"),
                _ => "--%".into(),
            };
            c.text(&text, [170., 0., 128., h], 22., WHITE, true, false)?;
            c.text(
                &transport(link).to_uppercase(),
                [w - 98., 0., 98., h],
                15.,
                CYAN,
                true,
                true,
            )?;
        } else if self.enabled && self.status != "Waiting for DualSense" {
            c.text(
                &self.status,
                [200., 0., w - 202., h],
                13.,
                YELLOW,
                false,
                false,
            )?;
        }
        c.rounded([0., h - 2., w, 1.], 0., LINE)?;
        c.rounded([0., h - 3., 40., 2.], 0., YELLOW)
    }
}
