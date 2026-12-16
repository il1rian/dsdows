mod paint;
use crate::{
    icon,
    io::check,
    tray::{EXIT, LOGIN, OFF, TIME, TOGGLE},
};
use pad::Battery;
use paint::{Canvas, Renderer};
use std::{cell::RefCell, io::Result};
use windows_sys::Win32::{Foundation::HWND, Graphics::Gdi::*, UI::Controls::*};

const WHITE: u32 = 0xfff5_f8ff;
const SOFT: u32 = 0xffb5_c4da;
const ACCENT: u32 = 0xff8f_c4ff;
const PANEL: u32 = 0xff2c_3039;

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
    pub minutes: u32,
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

pub fn background(dc: HDC) -> isize {
    let mica = UI.with_borrow(|ui| ui.as_ref().is_some_and(|(r, _)| r.mica));
    // SAFETY: dialog manager supplies this DC. Stock brushes remain system-owned.
    unsafe {
        SetDCBrushColor(dc, if mica { 0 } else { 0x0026_201e });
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
            25 => 80,
            100 => 40,
            101 | 105 | 110 | 130 => 35,
            OFF => 170,
            EXIT => 84,
            _ => 260,
        };
        renderer.render(item, units as f32 * 1.8, |c| {
            state.paint(c, id, item.itemState)
        })
    })
}

impl View {
    fn paint(&self, c: &Canvas, id: usize, flags: u32) -> Result<()> {
        let w = c.width;
        let h = c.height;
        let focus = flags & ODS_FOCUS != 0 && flags & ODS_NOFOCUSRECT == 0;
        let down = flags & ODS_SELECTED != 0;
        let disabled = flags & ODS_DISABLED != 0;
        let ink = if disabled { 0xff8c_929f } else { WHITE };
        let bg = if down {
            0xff41_4e62
        } else if focus {
            0xff38_4353
        } else {
            PANEL
        };
        let frame = |radius: f32, color: u32| -> Result<()> {
            if focus {
                c.rounded([0., 0., w, h], radius, ACCENT)?;
                c.rounded([1.5, 1.5, w - 3., h - 3.], radius - 1., color)
            } else {
                c.rounded([0., 0., w, h], radius, color)
            }
        };
        match id {
            20 => self.hero(c),
            TOGGLE | LOGIN => {
                let bridge = id == TOGGLE;
                let on = if bridge { self.enabled } else { self.login };
                frame(9., bg)?;
                let title = if bridge {
                    "Xbox 360 bridge"
                } else {
                    "Run at login"
                };
                c.text(
                    title,
                    [14., 0., w - 110., if bridge { h * 0.64 } else { h }],
                    15.,
                    ink,
                    false,
                    false,
                )?;
                if bridge {
                    c.text(
                        &self.status,
                        [14., h * 0.47, w - 88., h * 0.43],
                        12.5,
                        SOFT,
                        false,
                        false,
                    )?;
                }
                let x = w - 59.;
                c.rounded(
                    [x, h / 2. - 11., 42., 22.],
                    11.,
                    if on { ACCENT } else { 0xff606977 },
                )?;
                c.rounded(
                    [x + if on { 23. } else { 3. }, h / 2. - 8., 16., 16.],
                    8.,
                    if on { 0xff10233b } else { WHITE },
                )
            }
            25 => {
                c.rounded([0., 0., w, h], 9., PANEL)?;
                c.rounded([w - 12., 0., 12., h], 0., PANEL)?;
                c.text("Auto-off", [14., 0., w - 18., h], 15., WHITE, false, false)
            }
            TIME..=130 => {
                let m = (id - TIME) as u32;
                let active = m == self.minutes;
                let label = if m == 0 {
                    "Off".to_owned()
                } else {
                    format!("{m} min")
                };
                c.rounded([0., 0., w, h], if m == 30 { 9. } else { 0. }, PANEL)?;
                if m == 30 {
                    c.rounded([0., 0., 12., h], 0., PANEL)?
                }
                let inset = if m == 30 { 6. } else { 2. };
                let tone = if active {
                    ACCENT
                } else if focus || down {
                    0xff506483
                } else {
                    0xff363b46
                };
                c.rounded([2., 7., w - 2. - inset, h - 14.], 6., tone)?;
                c.text(
                    &label,
                    [0., 0., w - inset + 2., h],
                    13.,
                    if active { 0xff10233b } else { WHITE },
                    active,
                    true,
                )
            }
            OFF | EXIT => {
                let color = if id == OFF && !disabled && !focus && !down {
                    0xff344c6c
                } else {
                    bg
                };
                frame(9., color)?;
                let label = if id == OFF {
                    "Power off controller"
                } else {
                    "Exit"
                };
                c.text(label, [0., 0., w, h], 14., ink, false, true)
            }
            _ => Ok(()),
        }
    }

    fn hero(&self, c: &Canvas) -> Result<()> {
        c.banner()?;
        c.controller()?;
        let mid = c.height / 2.;
        let link = self.link.map(transport);
        let badge = link.unwrap_or(if self.enabled {
            "Not connected"
        } else {
            "Stopped"
        });
        c.rounded(
            [24., mid - 48., 8., 8.],
            4.,
            if link.is_some() { 0xff67efb9 } else { SOFT },
        )?;
        c.text(badge, [38., mid - 59., 173., 30.], 14., WHITE, false, false)?;
        c.text(
            "DualSense",
            [18., mid - 25., 221., 46.],
            32.,
            WHITE,
            true,
            false,
        )?;
        let y = mid + 40.;
        c.rounded([24., y - 7., 26., 14.], 3., WHITE)?;
        c.rounded([25.5, y - 5.5, 23., 11.], 1.5, 0xff21334e)?;
        c.rounded([51., y - 3., 2., 6.], 1., WHITE)?;
        for n in 0..icon::bars(self.battery) {
            c.rounded([27. + n as f32 * 7., y - 4., 5.8, 8.], 0.7, WHITE)?;
        }
        let battery = match self.battery {
            Some(Battery::Discharging(n)) => format!("{n}%"),
            Some(Battery::Charging(n)) => format!("{n}%  Charging"),
            Some(Battery::Full) => "100%  Full".into(),
            _ => "Unavailable".into(),
        };
        c.text(
            &battery,
            [60., y - 15., 165., 30.],
            16.,
            WHITE,
            false,
            false,
        )
    }
}
