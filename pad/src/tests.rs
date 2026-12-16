use super::*;
use Link::*;

fn neutral() -> [u8; 64] {
    let mut data = [0; 64];
    data[0] = 1;
    data[1..5].fill(128);
    data[8] = 8;
    data
}

#[test]
fn bluetooth_address() {
    let mut report = [0; 20];
    report[..7].copy_from_slice(&[9, 6, 5, 4, 3, 2, 1]);
    let sum = crc(0xa3, &report[..16]);
    report[16..].copy_from_slice(&sum.to_le_bytes());
    assert_eq!(address(&report), Ok(0x010203040506));
    report[1] ^= 1;
    assert_eq!(address(&report), Err(Invalid::Crc));
    report[0] = 5;
    assert_eq!(address(&report), Err(Invalid::Id));
}

#[test]
fn sticks() {
    for (x, y) in [
        (false, [i16::MIN, 0, i16::MAX]),
        (true, [i16::MAX, 0, i16::MIN]),
    ] {
        assert_eq!([0, 128, 255].map(|v| axis(v, x)), y);
        for v in 1..=255 {
            assert_eq!(axis(v, x) < axis(v - 1, x), x);
        }
    }
}

#[test]
fn controls() {
    let mut d = neutral();
    for (hat, expected) in [1, 9, 8, 10, 2, 6, 4, 5, 0].into_iter().enumerate() {
        d[8] = hat as u8;
        assert_eq!(parse(Usb, &d).unwrap().xbox[0], expected);
    }
    for (i, expected) in [
        0x4000u16, 0x1000, 0x2000, 0x8000, 256, 512, 0, 0, 32, 16, 64, 128, 1024,
    ]
    .into_iter()
    .enumerate()
    {
        d = neutral();
        d[8 + (i + 4) / 8] |= 1 << ((i + 4) % 8);
        assert_eq!(parse(Usb, &d).unwrap().xbox[..2], expected.to_le_bytes());
    }
    d[5..7].copy_from_slice(&[77, 255]);
    assert_eq!(parse(Usb, &d).unwrap().xbox[2..4], [77, 255]);
}

#[test]
fn framing() {
    let mut d = neutral();
    for n in 0..64 {
        assert_eq!(parse(Usb, &d[..n]), Err(Invalid::Length));
    }
    d[8] = 9;
    assert_eq!(parse(Usb, &d), Err(Invalid::Hat));
    d[0] = 49;
    assert_eq!(parse(Usb, &d), Err(Invalid::Id));
    let mut bt = [0; 78];
    bt[0] = 49;
    assert_eq!(crc(0xa1, &bt[..74]), 0x1c9c519d);
    bt[2..65].copy_from_slice(&neutral()[1..]);
    let check = crc(0xa1, &bt[..74]);
    bt[74..].copy_from_slice(&check.to_le_bytes());
    assert_eq!(parse(Bluetooth, &bt), parse(Usb, &neutral()));
    bt[40] ^= 1;
    assert_eq!(parse(Bluetooth, &bt), Err(Invalid::Crc));
    assert_eq!(parse(Bluetooth, &bt[..77]), Err(Invalid::Length));
}

#[test]
fn output() {
    let fb = Feedback {
        large: 255,
        small: 4,
        player: 3,
    };
    let usb = fb.encode(Usb, 0, [12, 34, 56], false);
    assert_eq!(usb[..5], [2, 3, 20, 3, 192]);
    assert_eq!(usb[44], 21);
    assert_eq!(usb[45..48], [12, 34, 56]);
    let bt = fb.encode(Bluetooth, 17, [12, 34, 56], false);
    assert_eq!(bt[47..50], [12, 34, 56]);
    let start = fb.encode(Bluetooth, 0, [0; 3], true);
    assert_eq!((start[41], start[44]), (2, 2));
    assert_eq!(start[74..], crc(0xa2, &start[..74]).to_le_bytes());
    assert_eq!(bt[..3], [49, 16, 16]);
    assert_eq!(bt[3..47], usb[1..45]);
    assert_eq!(bt[74..], crc(0xa2, &bt[..74]).to_le_bytes());
}

#[test]
fn battery_and_activity() {
    let mut d = neutral();
    for (raw, state) in [
        (0x00, Battery::Discharging(5)),
        (0x1a, Battery::Charging(100)),
        (0x2a, Battery::Full),
        (0xf3, Battery::Unknown(0xf3)),
    ] {
        d[53] = raw;
        let input = parse(Usb, &d).unwrap();
        assert_eq!(input.battery, state);
        assert!(!input.active);
    }
    for (i, value) in [
        (1, 149),
        (4, 106),
        (5, 17),
        (6, 255),
        (8, 0),
        (9, 2),
        (10, 1),
    ] {
        let mut d = neutral();
        d[i] = value;
        assert!(parse(Usb, &d).unwrap().active);
    }
}

#[test]
fn inactivity_requires_a_continuous_interval() {
    let input = parse(Usb, &neutral()).unwrap();
    let mut idle = Idle::default();
    for (time, rumble, expected) in [
        (0, false, false),
        (59, true, false),
        (61, false, false),
        (120, false, false),
        (121, false, true),
    ] {
        assert_eq!(
            idle.due(Duration::from_secs(time), 1, Bluetooth, input, rumble),
            expected
        );
    }
    assert!(!Idle::default().due(Duration::from_secs(9999), 1, Bluetooth, input, false));
}

#[test]
fn reconnect_budget() {
    let mut retry = Recovery::default();
    for n in 1..=3 {
        assert_eq!(retry.failed(), Some(Duration::from_millis(n * 500)))
    }
    for _ in 0..300 {
        assert_eq!(retry.failed(), None)
    }
    assert!(retry.exhausted());
    assert!(!Recovery::default().exhausted());
}

#[test]
fn timeout() {
    let mut d = neutral();
    d[2] = 108;
    d[5] = 16;
    let mut idle = Idle::default();
    let mut tick =
        |s, m, l, d: &[u8], r| idle.due(Duration::from_secs(s), m, l, parse(Usb, d).unwrap(), r);
    assert!(!tick(0, 5, Bluetooth, &d, false));
    assert!(!tick(299, 5, Bluetooth, &d, false));
    assert!(tick(300, 5, Bluetooth, &d, false));
    assert!(!tick(301, 5, Bluetooth, &d, true));
    assert!(!tick(999, 5, Bluetooth, &d, false));
    d[2] = 107;
    assert!(!tick(1400, 5, Bluetooth, &d, false));
    d[2] = 128;
    assert!(!tick(1500, 5, Bluetooth, &d, false));
    for b in [0x13, 0x2a, 0xf0, 0x0f] {
        d[53] = b;
        assert!(!tick(2000, 5, Bluetooth, &d, false));
    }
    d[53] = 0;
    assert!(!tick(2500, 0, Bluetooth, &d, false));
    assert!(!tick(3000, 5, Usb, &d, false));
}
