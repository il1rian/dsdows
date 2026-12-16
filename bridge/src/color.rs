pub type Rgb = [u8; 3];

pub fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

pub fn parse(text: &str) -> Option<Rgb> {
    let s = text.strip_prefix('#').unwrap_or(text);
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(s, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

#[derive(Default, Clone, Copy)]
pub struct Hsv {
    pub hue: f32,
    pub saturation: f32,
    pub value: f32,
}

impl Hsv {
    pub fn from_rgb(rgb: Rgb) -> Self {
        let [r, g, b] = rgb.map(|v| f32::from(v) / 255.);
        let max = r.max(g).max(b);
        let range = max - r.min(g).min(b);
        if range == 0. {
            return Self {
                value: max,
                ..Default::default()
            };
        }
        let sector = if max == r {
            (g - b) / range
        } else if max == g {
            2. + (b - r) / range
        } else {
            4. + (r - g) / range
        };
        Self {
            hue: sector.rem_euclid(6.) / 6.,
            saturation: range / max,
            value: max,
        }
    }
    pub fn rgb(self) -> Rgb {
        let channel = |offset: f32| {
            let k = (offset + self.hue * 6.) % 6.;
            let loss = k.min(4. - k).clamp(0., 1.);
            (255. * self.value * (1. - self.saturation * loss)).round() as u8
        };
        [channel(5.), channel(3.), channel(1.)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_hex() {
        assert_eq!(parse("#Aa00f1"), Some([170, 0, 241]));
        assert_eq!(parse("0102ff"), Some([1, 2, 255]));
        for bad in ["#abc", "00000G", "1234567", "-12345", "é1234"] {
            assert_eq!(parse(bad), None)
        }
    }
    #[test]
    fn channels_round_trip() {
        for c in 0..=255 {
            for rgb in [
                [c, c, c],
                [c, 0, 255],
                [255, c, 0],
                [0, 255, c],
                [42, c, 89],
                [c, 19, 2],
            ] {
                assert_eq!(Hsv::from_rgb(rgb).rgb(), rgb);
                assert_eq!(parse(&hex(rgb)), Some(rgb));
            }
        }
    }
}
