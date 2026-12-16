//! Double-buffer each control; the window manager applies opacity to the result.
use crate::warn;
use std::{
    io::{Error, Result},
    ptr::null_mut,
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        Graphics::{Gdi::*, GdiPlus::*},
        UI::{
            Controls::DRAWITEMSTRUCT,
            WindowsAndMessaging::{LWA_ALPHA, SetLayeredWindowAttributes},
        },
    },
    core::w,
};

fn ok(status: Status) -> Result<()> {
    if status == 0 {
        Result::Ok(())
    } else {
        Err(Error::other(format!("GDI+ status {status}")))
    }
}

macro_rules! owned {
    ($name:ident,$kind:ty,$release:ident) => {
        struct $name(*mut $kind);
        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: each wrapper adopts a successful GDI+ allocation once.
                if let Err(e) = ok(unsafe { $release(self.0) }) {
                    warn(e)
                }
            }
        }
    };
}
owned!(Image, GpImage, GdipDisposeImage);
owned!(Graphics, GpGraphics, GdipDeleteGraphics);
owned!(Path, GpPath, GdipDeletePath);
owned!(Brush, GpBrush, GdipDeleteBrush);
owned!(Family, GpFontFamily, GdipDeleteFontFamily);
owned!(Font, GpFont, GdipDeleteFont);
owned!(Format, GpStringFormat, GdipDeleteStringFormat);

struct Runtime(usize);
impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: the token came from GdiplusStartup and all graphics objects are gone.
        unsafe { GdiplusShutdown(self.0) }
    }
}

pub struct Renderer {
    family: Family,
    _runtime: Runtime,
}

impl Renderer {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let mut token = 0;
        let mut family = null_mut();
        // SAFETY: this dialog has WS_EX_LAYERED and the font is dropped before shutdown.
        unsafe {
            crate::io::check(SetLayeredWindowAttributes(hwnd, 0, 232, LWA_ALPHA))?;
            ok(GdiplusStartup(
                &mut token,
                &GdiplusStartupInput {
                    GdiplusVersion: 1,
                    ..Default::default()
                },
                null_mut(),
            ))?;
            let runtime = Runtime(token);
            ok(GdipCreateFontFamilyFromName(
                w!("Consolas"),
                null_mut(),
                &mut family,
            ))?;
            Result::Ok(Self {
                family: Family(family),
                _runtime: runtime,
            })
        }
    }

    pub fn render(
        &self,
        item: &DRAWITEMSTRUCT,
        logical_width: f32,
        draw: impl FnOnce(&Canvas) -> Result<()>,
    ) -> Result<()> {
        let w = item.rcItem.right - item.rcItem.left;
        let h = item.rcItem.bottom - item.rcItem.top;
        if !(1..=8192).contains(&w) || !(1..=4096).contains(&h) {
            return Err(Error::other("invalid control bounds"));
        }
        let scale = w as f32 / logical_width;
        let mut pixels = vec![super::BASE; (w * h) as usize];
        let mut bitmap = null_mut();
        let mut g = null_mut();
        // SAFETY: 32bpp PARGB with a four-byte aligned stride. The Vec stays
        // fixed until the graphics and bitmap have both been released.
        unsafe {
            const PARGB: i32 = 0x000e_200b;
            ok(GdipCreateBitmapFromScan0(
                w,
                h,
                w * 4,
                PARGB,
                pixels.as_mut_ptr().cast(),
                &mut bitmap,
            ))?;
            let surface = Image(bitmap.cast());
            ok(GdipGetImageGraphicsContext(surface.0, &mut g))?;
            let canvas = Canvas {
                g: Graphics(g),
                renderer: self,
                width: logical_width,
                height: h as f32 / scale,
            };
            ok(GdipSetPageUnit(g, UnitPixel))?;
            ok(GdipScaleWorldTransform(g, scale, scale, MatrixOrderAppend))?;
            ok(GdipSetSmoothingMode(g, SmoothingModeAntiAlias))?;
            ok(GdipSetTextRenderingHint(
                g,
                TextRenderingHintAntiAliasGridFit,
            ))?;
            draw(&canvas)?;
            drop(canvas);
            drop(surface);
            blit(item.hDC, item.rcItem.left, item.rcItem.top, w, h, &pixels)?;
        }
        Result::Ok(())
    }
}

pub struct Canvas<'a> {
    g: Graphics,
    renderer: &'a Renderer,
    pub width: f32,
    pub height: f32,
}

fn solid(color: u32) -> Result<Brush> {
    let mut p = null_mut();
    // SAFETY: p receives a solid brush, a GDI+ brush subtype.
    ok(unsafe { GdipCreateSolidFill(color, &mut p) })?;
    Result::Ok(Brush(p.cast()))
}

fn rect([x, y, w, h]: [f32; 4]) -> RectF {
    RectF {
        X: x,
        Y: y,
        Width: w,
        Height: h,
    }
}

impl Canvas<'_> {
    pub fn rounded(&self, area: [f32; 4], r: f32, color: u32) -> Result<()> {
        self.shape(area, r, solid(color)?)
    }
    pub fn polygon(&self, coords: &[[f32; 2]], color: u32) -> Result<()> {
        let vertices: Vec<_> = coords.iter().map(|&[x, y]| PointF { X: x, Y: y }).collect();
        let brush = solid(color)?;
        // SAFETY: the vertex array and solid brush both outlive the synchronous fill.
        ok(unsafe {
            GdipFillPolygon(
                self.g.0,
                brush.0,
                vertices.as_ptr(),
                vertices.len() as i32,
                FillModeWinding,
            )
        })
    }
    fn shape(&self, [x, y, w, h]: [f32; 4], radius: f32, brush: Brush) -> Result<()> {
        let mut p = null_mut();
        let d = (radius * 2.).min(w).min(h);
        // SAFETY: graphics, path and brush remain valid for all synchronous calls.
        unsafe {
            if d <= 0. {
                return ok(GdipFillRectangle(self.g.0, brush.0, x, y, w, h));
            }
            ok(GdipCreatePath(FillModeWinding, &mut p))?;
            let path = Path(p);
            for (left, top, angle) in [
                (x, y, 180.),
                (x + w - d, y, 270.),
                (x + w - d, y + h - d, 0.),
                (x, y + h - d, 90.),
            ] {
                ok(GdipAddPathArc(path.0, left, top, d, d, angle, 90.))?;
            }
            ok(GdipClosePathFigure(path.0))?;
            ok(GdipFillPath(self.g.0, brush.0, path.0))
        }
    }
    pub fn text(
        &self,
        text: &str,
        area: [f32; 4],
        size: f32,
        color: u32,
        bold: bool,
        center: bool,
    ) -> Result<()> {
        let wide: Vec<_> = text.encode_utf16().collect();
        let mut f = null_mut();
        let mut fmt = null_mut();
        let brush = solid(color)?;
        // SAFETY: the supplied length counts UTF-16 units. The family, layout,
        // brush and buffer remain live throughout the draw.
        unsafe {
            ok(GdipCreateFont(
                self.renderer.family.0,
                size,
                if bold {
                    FontStyleBold
                } else {
                    FontStyleRegular
                },
                UnitPixel,
                &mut f,
            ))?;
            let font = Font(f);
            ok(GdipCreateStringFormat(StringFormatFlagsNoWrap, 0, &mut fmt))?;
            let format = Format(fmt);
            ok(GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter))?;
            if center {
                ok(GdipSetStringFormatAlign(fmt, StringAlignmentCenter))?
            }
            ok(GdipSetStringFormatTrimming(
                fmt,
                StringTrimmingEllipsisCharacter,
            ))?;
            ok(GdipDrawString(
                self.g.0,
                wide.as_ptr(),
                wide.len() as i32,
                font.0,
                &rect(area),
                format.0,
                brush.0,
            ))
        }
    }
}
pub(crate) fn blit(dc: HDC, x: i32, y: i32, w: i32, h: i32, pixels: &[u32]) -> Result<()> {
    if w <= 0 || h <= 0 || w.checked_mul(h).map(|n| n as usize) != Some(pixels.len()) {
        return Err(Error::other("invalid surface dimensions"));
    }
    // SAFETY: a top-down BGRA slice with exactly w*h pixels, consumed synchronously.
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        if SetDIBitsToDevice(
            dc,
            x,
            y,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        ) == 0
        {
            return Err(Error::last_os_error());
        }
    }

    Result::Ok(())
}
