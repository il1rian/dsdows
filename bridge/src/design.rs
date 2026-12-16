mod paint;
use crate::{
    io::check,
    setup::{INSTALL, NOTICE, Stage},
    tray::{EXIT, GITHUB, HIDE, LOGIN, MINUS, OFF, PLUS, TOGGLE},
};
use pad::Battery;
pub(crate) use paint::blit;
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
    pub setup: Option<Stage>,
    pub status: String,
    pub rgb: crate::color::Rgb,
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
        let id = item.CtlID as usize;
        let units = match id {
            INSTALL => 176,
            20 => 150,
            21 => 229,
            GITHUB => 19,
            22 => 58,
            EXIT | OFF => 22,
            HIDE => 23,
            25 => 53,
            29 => 36,
            30 => 86,
            31 => 17,
            33 => 38,
            PLUS | MINUS => 16,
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

fn github(c: &Canvas, active: bool) -> Result<()> {
    let x = c.width / 2. - 10.;
    let y = c.height / 2. - 10.;
    let bg = if active { FIELD } else { BASE };
    if active {
        c.rounded([x - 5., y - 5., 30., 30.], 4., bg)?;
    }
    c.rounded(
        [x, y, 20., 20.],
        10.,
        if active { WHITE } else { 0xffcf_d7e4 },
    )?;
    let cut = |points: &[[f32; 2]]| {
        let shape: Vec<_> = points.iter().map(|[u, v]| [x + u, y + v]).collect();
        c.polygon(&shape, bg)
    };
    cut(&[
        [4., 9.],
        [5., 6.5],
        [5., 4.],
        [6., 4.],
        [8., 5.],
        [12., 5.],
        [14., 4.],
        [15., 4.],
        [15., 6.5],
        [16., 9.],
        [15.5, 12.],
        [14., 13.5],
        [11.5, 14.],
        [12.5, 15.5],
        [12.5, 21.],
        [7.5, 21.],
        [7.5, 15.5],
        [8.5, 14.],
        [6., 13.5],
        [4.5, 12.],
    ])?;
    cut(&[
        [8., 16.],
        [6., 16.],
        [4., 14.],
        [2.5, 14.],
        [4., 15.5],
        [5., 17.],
        [8., 17.5],
    ])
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
            GITHUB => github(c, focus || down),
            NOTICE => {
                let Some(stage) = self.setup else {
                    return Ok(());
                };
                let x = w / 2.;
                let y = h * 0.24;
                let triangle = |r: f32, color| {
                    c.polygon(
                        &[
                            [x, y - r],
                            [x + r * 1.1, y + r * 0.88],
                            [x - r * 1.1, y + r * 0.88],
                        ],
                        color,
                    )
                };
                triangle(21., YELLOW)?;
                triangle(16., BASE)?;
                c.rounded([x - 1.6, y - 7., 3.2, 12.], 1., YELLOW)?;
                c.rounded([x - 2., y + 7., 4., 4.], 2., YELLOW)?;
                c.text(
                    "DRIVER REQUIRED",
                    [0., h * 0.45, w, h * 0.26],
                    21.,
                    WHITE,
                    true,
                    true,
                )?;
                c.text(
                    stage.message(),
                    [0., h * 0.71, w, h * 0.22],
                    14.,
                    MUTED,
                    false,
                    true,
                )
            }
            INSTALL => {
                let Some(stage) = self.setup else {
                    return Ok(());
                };
                let frame = |d: f32, ink| {
                    c.polygon(
                        &[
                            [10. + d, d],
                            [w - d, d],
                            [w - d, h - 10. - d],
                            [w - 10. - d, h - d],
                            [d, h - d],
                            [d, 10. + d],
                        ],
                        ink,
                    )
                };
                frame(0., if focus { WHITE } else { CYAN })?;
                frame(1.5, if down { LINE } else { FIELD })?;
                if let Some(p) = stage.progress() {
                    let end = 12. + (w - 24.) * p;
                    c.polygon(
                        &[[12., 2.], [end, 2.], [end, h - 2.], [2., h - 2.], [2., 12.]],
                        0xff115264,
                    )?;
                    c.rounded([end - 2., 3., 2., h - 6.], 0., CYAN)?;
                }
                c.text(
                    &stage.label(),
                    [0., 0., w, h - 2.],
                    16.,
                    if disabled { WHITE } else { CYAN },
                    true,
                    true,
                )
            }
            20 => self.connection(c),
            22 => {
                if let Some(link) = self.link {
                    c.text(
                        &transport(link).to_uppercase(),
                        [0., 0., w, h],
                        15.,
                        CYAN,
                        true,
                        true,
                    )
                } else {
                    Ok(())
                }
            }
            23 => {
                c.rounded([0., 0., w, h], 0., LINE)?;
                c.rounded([0., 0., 40., h], 0., YELLOW)
            }
            EXIT | OFF => action_icon(c, id == EXIT, focus, down),
            HIDE | MINUS | PLUS => {
                let x = w / 2.;
                if id != HIDE || down || focus {
                    c.rounded([0., 0., w, h], 0., if down { LINE } else { FIELD })?;
                }
                if id == HIDE {
                    c.polygon(
                        &[
                            [x - 7., mid - 3.],
                            [x - 4., mid - 3.],
                            [x, mid + 1.],
                            [x + 4., mid - 3.],
                            [x + 7., mid - 3.],
                            [x, mid + 4.],
                            [x - 7., mid - 3.],
                        ],
                        fg,
                    )?;
                    c.rounded([x - 8., mid + 6., 16., 2.], 0., fg)
                } else {
                    c.rounded([x - 6., mid - 1., 12., 2.], 0., CYAN)?;
                    if id == PLUS {
                        c.rounded([x - 1., mid - 6., 2., 12.], 0., CYAN)?
                    }
                    Ok(())
                }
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
            25 => c.text("Auto-off", [0., 0., w, h], 16., WHITE, false, false),
            29 => c.text("min", [6., 0., w - 6., h], 14., MUTED, false, false),
            30 => {
                c.rounded([0., 9., 1., h - 18.], 0., LINE)?;
                c.text(
                    "Light bar",
                    [w - 105., 0., 105., h],
                    16.,
                    WHITE,
                    false,
                    false,
                )
            }
            31 => {
                let [r, g, b] = self.rgb;
                let size = w.min(h) - 4.;
                let x = (w - size) / 2.;
                let y = (h - size) / 2.;
                c.rounded(
                    [x, y, size, size],
                    3.,
                    if focus || down { WHITE } else { MUTED },
                )?;
                c.rounded([x + 1., y + 1., size - 2., size - 2.], 2., BASE)?;
                c.rounded(
                    [x + 3., y + 3., size - 6., size - 6.],
                    1.,
                    u32::from_be_bytes([255, r, g, b]),
                )
            }
            33 => {
                c.rounded(
                    [0., 0., w, h],
                    3.,
                    if disabled {
                        LINE
                    } else if down || focus {
                        WHITE
                    } else {
                        CYAN
                    },
                )?;
                c.text(
                    "Apply",
                    [0., 0., w, h],
                    14.,
                    if disabled { MUTED } else { BASE },
                    true,
                    true,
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
        if connected {
            c.rounded([155., h / 2. - 2., 4., 4.], 2., MUTED)?;
            let text = match self.battery {
                Some(Battery::Full) => "100%".into(),
                Some(Battery::Charging(n)) => format!("{n}% +"),
                Some(Battery::Discharging(n)) => format!("{n}%"),
                _ => "--%".into(),
            };
            c.text(&text, [170., 0., 128., h], 22., WHITE, true, false)?;
        } else if self.enabled && self.status != "Waiting for DualSense" {
            c.text(
                &self.status,
                [186., 0., w - 186., h],
                13.,
                YELLOW,
                false,
                false,
            )?;
        }
        Ok(())
    }
}

fn action_icon(c: &Canvas, exit: bool, focus: bool, down: bool) -> Result<()> {
    let (edge, shade) = if exit {
        (0xffff_5368, 0xff3b_1523)
    } else {
        (0xff49_acff, 0xff0d_2950)
    };
    let ink = if down {
        BASE
    } else if focus {
        WHITE
    } else {
        edge
    };
    let fill = if down { edge } else { shade };
    let (x, y) = (c.width / 2., c.height / 2.);
    let frame = |d: f32, color| {
        let (l, t, r, b) = (x - 18. + d, y - 17. + d, x + 18. - d, y + 17. - d);
        c.polygon(
            &[
                [l + 6., t],
                [r, t],
                [r, b - 6.],
                [r - 6., b],
                [l, b],
                [l, t + 6.],
            ],
            color,
        )
    };
    frame(0., if focus { WHITE } else { edge })?;
    frame(if focus { 2.5 } else { 1.3 }, fill)?;
    if exit {
        c.rounded([x - 9., y - 8., 18., 18.], 9., ink)?;
        c.rounded([x - 6.6, y - 5.6, 13.2, 13.2], 6.6, fill)?;
        c.rounded([x - 4., y - 10., 8., 7.], 0., fill)?;
        c.rounded([x - 1.25, y - 10., 2.5, 11.], 1., ink)
    } else {
        let cross = x + 8.5;
        for slope in [-1., 1.] {
            c.polygon(
                &[
                    [cross - 4.5, y - slope * 3.],
                    [cross - 3., y - slope * 4.5],
                    [cross + 4.5, y + slope * 3.],
                    [cross + 3., y + slope * 4.5],
                ],
                ink,
            )?;
        }
        let x = x - 5.5;
        c.polygon(
            &[
                [x - 1., y - 11.],
                [x + 7., y - 5.],
                [x - 6., y + 6.5],
                [x - 7.5, y + 5.],
                [x + 3.7, y - 5.],
                [x + 1., y - 7.],
                [x + 1., y + 7.],
                [x + 3.7, y + 5.],
                [x - 7.5, y - 5.],
                [x - 6., y - 6.5],
                [x + 7., y + 5.],
                [x - 1., y + 11.],
            ],
            ink,
        )
    }
}
