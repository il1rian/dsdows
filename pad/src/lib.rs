#![forbid(unsafe_code)]

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Usb,
    Bluetooth,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    Length,
    Id,
    Crc,
    Hat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Battery {
    Discharging(u8),
    Charging(u8),
    Full,
    Unknown(u8),
}

impl Battery {
    fn decode(raw: u8) -> Self {
        let level = raw & 15;
        match raw >> 4 {
            0 if level <= 10 => Self::Discharging((level * 10 + 5).min(100)),
            1 if level <= 10 => Self::Charging((level * 10 + 5).min(100)),
            2 => Self::Full,
            _ => Self::Unknown(raw),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Input {
    pub xbox: [u8; 12],
    pub battery: Battery,
    pub active: bool,
}

// Each half-axis is scaled independently into its exact signed range.
#[allow(clippy::cast_possible_truncation)]
fn axis(value: u8, invert: bool) -> i16 {
    let delta = i32::from(value) - 128;
    let signed = if invert { -delta } else { delta };
    let range = if signed < 0 { 32768 } else { 32767 };
    (signed * range / if delta < 0 { 128 } else { 127 }) as i16
}

fn crc(prefix: u8, data: &[u8]) -> u32 {
    let mut sum = !0u32;
    for byte in std::iter::once(prefix).chain(data.iter().copied()) {
        sum ^= u32::from(byte);
        for _ in 0..8 {
            sum = (sum >> 1) ^ if sum & 1 == 1 { 0xedb8_8320 } else { 0 };
        }
    }
    !sum
}

/// # Errors
/// Rejects a mismatched feature ID or corrupt Bluetooth pairing report.
pub fn address(data: &[u8; 20]) -> Result<u64, Invalid> {
    if data[0] != 9 {
        return Err(Invalid::Id);
    }
    if crc(0xa3, &data[..16]).to_le_bytes() != data[16..] {
        return Err(Invalid::Crc);
    }
    let mut bytes = [0; 8];
    bytes[..6].copy_from_slice(&data[1..7]);
    Ok(u64::from_le_bytes(bytes))
}

/// # Errors
/// Rejects incomplete, corrupt, compact or otherwise unsupported reports.
pub fn parse(link: Link, data: &[u8]) -> Result<Input, Invalid> {
    let b = match link {
        Link::Usb if data.len() == 64 && data[0] == 1 => &data[1..],
        Link::Bluetooth if data.len() == 78 && data[0] == 0x31 => {
            if crc(0xa1, &data[..74]).to_le_bytes() != data[74..] {
                return Err(Invalid::Crc);
            }
            &data[2..]
        }
        Link::Usb if data.len() != 64 => return Err(Invalid::Length),
        Link::Bluetooth if data.len() != 78 => return Err(Invalid::Length),
        _ => return Err(Invalid::Id),
    };
    let hat = [1u16, 9, 8, 10, 2, 6, 4, 5, 0]
        .get(usize::from(b[7] & 15))
        .ok_or(Invalid::Hat)?;
    // Square, cross, circle, triangle -> X, A, B, Y.
    let buttons = hat
        | (u16::from(b[7] & 0x10) << 10)
        | (u16::from(b[7] & 0x60) << 7)
        | (u16::from(b[7] & 0x80) << 8)
        | (u16::from(b[8] & 3) << 8)
        | (u16::from(b[8] & 16) << 1)
        | (u16::from(b[8] & 32) >> 1)
        | u16::from(b[8] & 0xc0)
        | (u16::from(b[9] & 1) << 10);
    let mut xbox = [0; 12];
    xbox[..2].copy_from_slice(&buttons.to_le_bytes());
    xbox[2..4].copy_from_slice(&b[4..6]);
    for (i, pair) in xbox[4..].as_chunks_mut::<2>().0.iter_mut().enumerate() {
        pair.copy_from_slice(&axis(b[i], i % 2 == 1).to_le_bytes());
    }
    let active =
        buttons != 0 || b[4] > 16 || b[5] > 16 || b[..4].iter().any(|v| v.abs_diff(128) > 20);
    Ok(Input {
        xbox,
        battery: Battery::decode(b[52]),
        active,
    })
}

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub struct Feedback {
    pub large: u8,
    pub small: u8,
    pub player: u8,
}

impl Feedback {
    #[must_use]
    pub fn running(self) -> bool {
        self.large | self.small != 0
    }

    #[must_use]
    pub fn encode(self, link: Link, seq: u8, rgb: [u8; 3], release_animation: bool) -> [u8; 78] {
        let mut packet = [0; 78];
        let start = match link {
            Link::Usb => {
                packet[0] = 2;
                1
            }
            Link::Bluetooth => {
                packet[..3].copy_from_slice(&[0x31, seq << 4, 0x10]);
                3
            }
        };
        let gain = |x: u8| x - x / 4;
        packet[start..start + 4].copy_from_slice(&[3, 16, gain(self.small), gain(self.large)]);
        packet[start + 43] = match self.player {
            1 => 4,
            2 => 10,
            3 => 21,
            4 => 27,
            _ => 0,
        };
        packet[start + 1] |= 0x04;
        packet[start + 44..start + 47].copy_from_slice(&rgb);
        if release_animation {
            // Fade out the controller's startup animation before taking control.
            packet[start + 38] = 2;
            packet[start + 41] = 2;
        }
        if link == Link::Bluetooth {
            let check = crc(0xa2, &packet[..74]);
            packet[74..].copy_from_slice(&check.to_le_bytes());
        }
        packet
    }
}

#[derive(Default)]
pub struct Idle {
    since: Option<Duration>,
}

impl Idle {
    // An interruption starts a fresh interval, including the end of rumble.
    pub fn due(
        &mut self,
        now: Duration,
        minutes: u32,
        link: Link,
        input: Input,
        rumble: bool,
    ) -> bool {
        if minutes == 0
            || link == Link::Usb
            || input.active
            || rumble
            || !matches!(input.battery, Battery::Discharging(_))
        {
            self.since = None;
            return false;
        }
        let start = *self.since.get_or_insert(now);
        now.saturating_sub(start) >= Duration::from_secs(u64::from(minutes) * 60)
    }
}

/// Counts short-lived sessions. Reset after stable input or removal.
#[derive(Default)]
pub struct Recovery(u8);

impl Recovery {
    pub fn failed(&mut self) -> Option<Duration> {
        self.0 = self.0.saturating_add(1);
        (!self.exhausted()).then(|| Duration::from_millis(500 * u64::from(self.0)))
    }

    #[must_use]
    pub fn exhausted(&self) -> bool {
        self.0 > 3
    }
}

#[cfg(test)]
mod tests;
