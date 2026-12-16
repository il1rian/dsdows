use crate::{io::check, warn};
use pad::Battery;
use std::io::{Error, Result};
use windows_sys::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub fn level(battery: Option<Battery>) -> Option<u8> {
    match battery? {
        Battery::Charging(n) | Battery::Discharging(n) => Some(n.min(100)),
        Battery::Full => Some(100),
        Battery::Unknown(_) => None,
    }
}

pub fn bars(battery: Option<Battery>) -> usize {
    match level(battery) {
        None | Some(0) => 0,
        Some(1..=33) => 1,
        Some(34..=66) => 2,
        Some(_) => 3,
    }
}

fn pixels(battery: Option<Battery>) -> [[u32; 16]; 16] {
    let mut image = [[0; 16]; 16];
    let edge = if level(battery).is_some() {
        0xffff_ffff
    } else {
        0xffa1_aaba
    };
    let fill = match battery {
        Some(Battery::Charging(_)) => 0xff71_efb7,
        Some(Battery::Discharging(0..=15)) => 0xffff_b870,
        _ => edge,
    };
    // Keep an even one-pixel gap at the native 16 px taskbar size.
    for (y, row) in image.iter_mut().enumerate().take(13).skip(3) {
        row[..14].fill(edge);
        if (4..=11).contains(&y) {
            row[1..13].fill(0xff18_1d29)
        }
        if (6..=9).contains(&y) {
            row[14..].fill(edge)
        }
        if (5..=10).contains(&y) {
            for n in 0..bars(battery) {
                row[2 + 4 * n..5 + 4 * n].fill(fill)
            }
        }
    }
    image
}

struct Bitmap(HBITMAP);
impl Bitmap {
    fn new(handle: HBITMAP) -> Result<Self> {
        if handle.is_null() {
            Err(Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: CreateIconIndirect copies both unselected bitmaps.
        if let Err(e) = unsafe { check(DeleteObject(self.0)) } {
            warn(e)
        }
    }
}

pub struct Icon(pub HICON);
impl Icon {
    pub fn new(battery: Option<Battery>) -> Result<Self> {
        let rgba = pixels(battery);
        let mask = [0u16; 16];
        // SAFETY: 16 rows of aligned 32-bit BGRA pixels and a word per mask row.
        // Every opaque pixel has full alpha, transparent pixels have zero RGB.
        unsafe {
            let color = Bitmap::new(CreateBitmap(16, 16, 1, 32, rgba.as_ptr().cast()))?;
            let mono = Bitmap::new(CreateBitmap(16, 16, 1, 1, mask.as_ptr().cast()))?;
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: 1,
                hbmColor: color.0,
                hbmMask: mono.0,
                ..Default::default()
            });
            if icon.is_null() {
                return Err(Error::last_os_error());
            }
            Ok(Self(icon))
        }
    }
}
impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the shell copied the image and the window no longer references it.
        if let Err(e) = unsafe { check(DestroyIcon(self.0)) } {
            warn(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn landscape_segments() {
        for (percent, count) in [(0, 0), (1, 1), (33, 1), (34, 2), (66, 2), (67, 3), (100, 3)] {
            let image = pixels(Some(Battery::Discharging(percent)));
            assert_eq!(image[8][15], 0xffff_ffff);
            assert_eq!(
                image[8][1..13]
                    .iter()
                    .filter(|&&p| p != 0xff18_1d29)
                    .count(),
                count * 3
            );
            assert_eq!(image[2], [0; 16]);
        }
        assert_eq!(bars(Some(Battery::Full)), 3);
        assert_eq!(bars(Some(Battery::Unknown(0xf0))), 0);
        assert_eq!(pixels(None), pixels(Some(Battery::Unknown(255))));
    }
}
