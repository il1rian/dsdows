use crate::{io::check, warn};
use pad::Battery;
use std::io::{Error, Result};
use windows_sys::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};

const DIGITS: [[u8; 7]; 10] = [
    [14, 17, 17, 17, 17, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [14, 16, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 1, 14],
];

pub fn level(battery: Option<Battery>) -> Option<u8> {
    match battery? {
        Battery::Charging(n) | Battery::Discharging(n) => Some(n.min(100)),
        Battery::Full => Some(100),
        Battery::Unknown(_) => None,
    }
}

fn pixels(battery: Option<Battery>) -> [[u32; 16]; 16] {
    let value = level(battery);
    let color = match battery {
        Some(Battery::Charging(_) | Battery::Full) => 0xff58_e5a3,
        Some(Battery::Discharging(0..=15)) => 0xffff_ad51,
        Some(Battery::Discharging(_)) => 0xff50_cfff,
        _ => 0xffa1_acbc,
    };
    let mut image = [[0; 16]; 16];
    // A raised terminal, inset number and four tiny charge segments.
    image[0][6..10].fill(color);
    for (y, row) in image.iter_mut().enumerate().skip(1) {
        let side = if y == 1 || y == 15 { 2 } else { 0 };
        row[side..16 - side].fill(0xffed_f4fc);
        if side == 0 {
            row[1..15].fill(0xff10_1c2b)
        }
    }
    let mut digit = |x: usize, d: u8| {
        for (y, bits) in DIGITS[usize::from(d)].iter().enumerate() {
            for col in 0..5 {
                if bits & (16 >> col) != 0 {
                    image[3 + y][x + col] = 0xffff_ffff
                }
            }
        }
    };
    match value {
        None => image[6][5..11].fill(color),
        Some(100) => {
            digit(4, 0);
            digit(10, 0);
            for row in &mut image[3..10] {
                row[2] = 0xffff_ffff
            }
        }
        Some(n @ 0..=9) => digit(5, n),
        Some(n) => {
            digit(2, n / 10);
            digit(9, n % 10)
        }
    }
    for x in 0..4 {
        let ink = if usize::from(value.unwrap_or_default()) > x * 25 {
            color
        } else {
            0xff45_5367
        };
        for row in &mut image[11..14] {
            row[2 + x * 3..4 + x * 3].fill(ink)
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
    fn readable_levels() {
        assert_eq!(pixels(None), pixels(Some(Battery::Unknown(255))));
        let images: std::collections::HashSet<_> = (0..=100)
            .map(|n| pixels(Some(Battery::Discharging(n))))
            .collect();
        assert_eq!(images.len(), 101);
        assert_ne!(
            pixels(Some(Battery::Charging(5))),
            pixels(Some(Battery::Discharging(5)))
        );
        assert_eq!(level(Some(Battery::Full)), Some(100));
    }
}
