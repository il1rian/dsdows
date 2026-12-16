//! GDI+ draws into a premultiplied buffer so the unpainted pixels reveal Mica.
use crate::warn;
use std::{
    ffi::c_void,
    io::{Error, Result},
    ptr::null_mut,
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        Graphics::{Dwm::*, Gdi::*, GdiPlus::*},
        UI::{
            Controls::{DRAWITEMSTRUCT, MARGINS},
            Shell::SHCreateMemStream,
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

struct Stream(*mut c_void);
impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: SHCreateMemStream returns an owned IStream. Its first three
        // vtable slots are IUnknown's QueryInterface, AddRef and Release.
        unsafe {
            type Release = unsafe extern "system" fn(*mut c_void) -> u32;
            let table = *self.0.cast::<*const Release>();
            (*table.add(2))(self.0);
        }
    }
}

pub struct Renderer {
    art: Image,
    _stream: Stream,
    family: Family,
    _runtime: Runtime,
    pub mica: bool,
}

impl Renderer {
    pub fn new(hwnd: HWND) -> Result<Self> {
        const PNG: &[u8] = include_bytes!("../../controller.png");
        let mut token = 0;
        let mut image = null_mut();
        let mut family = null_mut();
        // SAFETY: allocation outputs are initialized on success. Fields are
        // dropped in dependency order, keeping the PNG stream and runtime alive.
        unsafe {
            ok(GdiplusStartup(
                &mut token,
                &GdiplusStartupInput {
                    GdiplusVersion: 1,
                    ..Default::default()
                },
                null_mut(),
            ))?;
            let runtime = Runtime(token);
            let raw = SHCreateMemStream(PNG.as_ptr(), PNG.len() as u32);
            if raw.is_null() {
                return Err(Error::other("PNG stream failed"));
            }
            let stream = Stream(raw);
            ok(GdipCreateBitmapFromStream(stream.0, &mut image))?;
            let art = Image(image.cast());
            ok(GdipCreateFontFamilyFromName(
                w!("Segoe UI"),
                null_mut(),
                &mut family,
            ))?;
            let attribute = |key: i32, value: i32| {
                DwmSetWindowAttribute(hwnd, key as u32, (&raw const value).cast(), 4)
            };
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let mica = attribute(DWMWA_USE_IMMERSIVE_DARK_MODE, 1) >= 0
                && attribute(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW) >= 0
                && DwmExtendFrameIntoClientArea(hwnd, &margins) >= 0;
            if !mica {
                warn("Using solid dark background. Mica unavailable.")
            }
            Result::Ok(Self {
                art,
                _stream: stream,
                family: Family(family),
                _runtime: runtime,
                mica,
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
        let mut pixels = vec![if self.mica { 0u32 } else { 0xff1e_2026 }; (w * h) as usize];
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
                item.hDC,
                item.rcItem.left,
                item.rcItem.top,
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
    pub fn banner(&self) -> Result<()> {
        let area = [0., 0., self.width, self.height];
        let mut b = null_mut();
        // SAFETY: brush creation copies the bounds.
        ok(unsafe {
            GdipCreateLineBrushFromRect(
                &rect(area),
                0xff182438,
                0xff385e9d,
                LinearGradientModeForwardDiagonal,
                WrapModeTile,
                &mut b,
            )
        })?;
        self.shape(area, 14., Brush(b.cast()))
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
    pub fn controller(&self) -> Result<()> {
        let w = 222f32.min((self.height - 16.) * 1.5);
        // SAFETY: the renderer retains both image and stream for this paint.
        unsafe {
            ok(GdipSetInterpolationMode(
                self.g.0,
                InterpolationModeHighQualityBicubic,
            ))?;
            ok(GdipDrawImageRect(
                self.g.0,
                self.renderer.art.0,
                self.width - w - 12.,
                (self.height - w / 1.5) / 2.,
                w,
                w / 1.5,
            ))
        }
    }
}
