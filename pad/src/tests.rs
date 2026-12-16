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
    let usb = fb.encode(Usb, 0);
    assert_eq!(usb[..5], [2, 3, 16, 3, 192]);
    assert_eq!(usb[44], 21);
    let bt = fb.encode(Bluetooth, 17);
    assert_eq!(bt[..3], [49, 16, 16]);
    assert_eq!(bt[3..47], usb[1..45]);
    assert_eq!(bt[74..], crc(0xa2, &bt[..74]).to_le_bytes());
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
