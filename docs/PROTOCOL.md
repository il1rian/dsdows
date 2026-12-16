# Wire Protocol

> Byte-level notes for the DualSense reports, the XUSB report, and the ViGEmBus IOCTL packets used by dsdows. Everything here is implemented in `pad/src/lib.rs`, `bridge/src/hid.rs`, and `bridge/src/bus.rs`.

**Read next:** [Architecture](ARCHITECTURE.md) · [Building & CI](BUILDING.md) · [Troubleshooting](TROUBLESHOOTING.md)

---

## 1. Transport matrix

| Link | Input report | Length | Output report | CRC |
| :--- | :--- | :---: | :--- | :--- |
| USB | `0x01` | 64 | `0x02` | None |
| Bluetooth | `0x31` | 78 | `0x31` | CRC-32 over 74 bytes, prefix `0xA2` |

The HID caps classify the transport before any report is parsed:

| Input report byte length | Output report byte length | Link |
| :---: | :---: | :--- |
| 64 | 48–1024 | USB |
| 78 | 78–1024 | Bluetooth |

Bluetooth additionally requires a feature report read (`0x05`, 41-byte buffer) to select full input reports. If that fails in normal mode, the session is rejected. In `--dump` mode the failure is logged and capture continues with unmodified input.

---

## 2. DualSense input

### 2.1 Framing

`pad::parse(link, data)` uses a payload slice:

- USB: `b = &data[1..]` after checking `data.len() == 64` and `data[0] == 0x01`.
- Bluetooth: `b = &data[2..]` after checking `data.len() == 78`, `data[0] == 0x31`, and the CRC at `data[74..78]`.

The extra Bluetooth byte at `data[1]` is skipped. All payload indexes below are relative to `b`.

### 2.2 Payload byte map

| Payload | USB abs | BT abs | Field | Used by dsdows |
| :---: | :---: | :---: | :--- | :--- |
| `b[0]` | 1 | 2 | Left stick X | Yes |
| `b[1]` | 2 | 3 | Left stick Y | Yes |
| `b[2]` | 3 | 4 | Right stick X | Yes |
| `b[3]` | 4 | 5 | Right stick Y | Yes |
| `b[4]` | 5 | 6 | Left trigger (analog) | Yes |
| `b[5]` | 6 | 7 | Right trigger (analog) | Yes |
| `b[6]` | 7 | 8 | Sequence/other | No |
| `b[7]` | 8 | 9 | Hat + face buttons | Yes |
| `b[8]` | 9 | 10 | Shoulders, Create/Options, stick clicks | Yes |
| `b[9]` | 10 | 11 | PS, touchpad click, other | Only bit 0 |
| `b[52]` | 53 | 54 | Battery/charging byte | Yes |

Touchpad coordinates, gyro, accelerometer, timestamps, and the remaining bytes are ignored.

### 2.3 CRC-32

The Bluetooth input CRC is standard reflected CRC-32:

- polynomial `0xEDB88320` (reversed `0x04C11DB7`),
- initial value `0xFFFFFFFF`,
- final XOR `0xFFFFFFFF`,
- prefix byte `0xA1`,
- computed over `data[..74]`,
- appended little-endian at `data[74..78]`.

```text
crc = 0xFFFFFFFF
for byte in [0xA1] + data[0..74]:
    crc ^= byte
    repeat 8:
        crc = (crc >> 1) ^ (0xEDB88320 if crc & 1 else 0)
crc = ~crc
```

The same routine is used with prefix `0xA2` for output reports and `0xA3` for the pairing feature report.

### 2.4 Feature reports

| Feature ID | Length | Purpose |
| :---: | :---: | :--- |
| `0x05` | 41 | Select full Bluetooth input report mode; also used as a calibration read. |
| `0x09` | 20 | Read the controller's Bluetooth address for disconnect. |

`HidD_GetFeature` requires the collection's maximum feature report length, including the report ID. The code allocates that full length, writes the feature ID into byte 0, and copies the requested prefix into a fixed array.

Pairing report layout (`0x09`, 20 bytes):

| Offset | Size | Field |
| :---: | :---: | :--- |
| 0 | 1 | `0x09` |
| 1 | 6 | Bluetooth address, little-endian |
| 7 | 9 | Reserved/padding |
| 16 | 4 | CRC-32 LE over bytes 0–15 with prefix `0xA3` |

`pad::address()` validates the ID and CRC, then returns the 8-byte little-endian value with the top two bytes zero.

### 2.5 Sticks

Each half-axis is scaled independently into its exact signed 16-bit range:

```rust
fn axis(value: u8, invert: bool) -> i16 {
    let delta = i32::from(value) - 128;
    let signed = if invert { -delta } else { delta };
    let range = if signed < 0 { 32768 } else { 32767 };
    (signed * range / if delta < 0 { 128 } else { 127 }) as i16
}
```

| Input | Non-inverted | Inverted |
| :---: | :---: | :---: |
| 0 | −32768 | 32767 |
| 128 | 0 | 0 |
| 255 | 32767 | −32768 |

The XUSB pairs are filled from `b[0..4]`; odd indexes are inverted, so both Y axes point up for positive values. There is no deadzone and no smoothing: small movements are preserved.

### 2.6 Buttons and hat

Hat lookup (`b[7] & 0x0F`):

| Value | Direction | XInput bits |
| :---: | :--- | :---: |
| 0 | North | `0x0001` |
| 1 | North-east | `0x0009` |
| 2 | East | `0x0008` |
| 3 | South-east | `0x000A` |
| 4 | South | `0x0002` |
| 5 | South-west | `0x0006` |
| 6 | West | `0x0004` |
| 7 | North-west | `0x0005` |
| 8 | Neutral | `0x0000` |
| 9–15 | Invalid | `Invalid::Hat` |

Face and system buttons:

| Source | Bit | XInput bit | XInput button |
| :--- | :---: | :---: | :--- |
| `b[7]` | `0x10` | `0x4000` | X (Square) |
| `b[7]` | `0x20` | `0x1000` | A (Cross) |
| `b[7]` | `0x40` | `0x2000` | B (Circle) |
| `b[7]` | `0x80` | `0x8000` | Y (Triangle) |
| `b[8]` | `0x01` | `0x0100` | LB (L1) |
| `b[8]` | `0x02` | `0x0200` | RB (R1) |
| `b[8]` | `0x04` | — | L2 digital, not mapped |
| `b[8]` | `0x08` | — | R2 digital, not mapped |
| `b[8]` | `0x10` | `0x0020` | Back (Create) |
| `b[8]` | `0x20` | `0x0010` | Start (Options) |
| `b[8]` | `0x40` | `0x0040` | Left stick click (L3) |
| `b[8]` | `0x80` | `0x0080` | Right stick click (R3) |
| `b[9]` | `0x01` | `0x0400` | Guide (PS) |
| `b[9]` | `0x02` | — | Touchpad click, not mapped |

Analog triggers use `b[4]` and `b[5]` directly as XUSB trigger bytes. The digital L2/R2 bits are ignored because the analog value is always available in the extended report.

### 2.7 Battery

`b[52]` is decoded as:

```text
state = raw >> 4
level = raw & 0x0F

state 0, level 0..10 -> Discharging((level * 10 + 5).min(100))
state 1, level 0..10 -> Charging((level * 10 + 5).min(100))
state 2              -> Full
anything else        -> Unknown(raw)
```

Examples:

| Raw | Result |
| :---: | :--- |
| `0x00` | Discharging 5% |
| `0x0A` | Discharging 100% |
| `0x1A` | Charging 100% |
| `0x2A` | Full |
| `0xF3` | Unknown (`0xF3`) |

The percentage is the midpoint of a ten-point bin, capped at 100.

### 2.8 Activity

`Input::active` is true if any of these are true:

- any button bit is set,
- `b[4] > 16` or `b[5] > 16`,
- any of `b[0..4]` differs from 128 by more than 20.

This drives auto-off. It is intentionally loose so small stick noise does not keep a pad awake forever.

---

## 3. DualSense output

### 3.1 Report layout

`Feedback::encode()` always builds a 78-byte report. The caller writes `caps.OutputReportByteLength` bytes, so USB may write fewer than 78; the fields below fit in the minimum 48-byte USB output report.

| Field | USB abs | BT abs | Value |
| :--- | :---: | :---: | :--- |
| Report ID | 0 | 0 | `0x02` USB, `0x31` BT |
| BT sequence | — | 1 | `seq << 4` |
| BT header | — | 2 | `0x10` |
| Flags 1 | 1 | 3 | `0x03` |
| Flags 2 | 2 | 4 | `0x14` (`0x10 | 0x04`) |
| Small motor | 3 | 5 | `small - small / 4` |
| Large motor | 4 | 6 | `large - large / 4` |
| Animation release | 39 | 41 | `0x02` on the first BT output |
| Animation release | 42 | 44 | `0x02` on the first BT output |
| Player LED mask | 44 | 46 | 0, 4, 10, 21, or 27 |
| Light bar R | 45 | 47 | 0–255 |
| Light bar G | 46 | 48 | 0–255 |
| Light bar B | 47 | 49 | 0–255 |
| CRC | — | 74–77 | CRC-32 LE over bytes 0–73 with prefix `0xA2` |

All other bytes are zero.

### 3.2 Rumble gain

The legacy ViGEm vibration is scaled to 75%:

```text
encoded = value - value / 4
```

Examples: `255 → 192`, `4 → 3`, `0 → 0`.

`Feedback::running()` is true when `large | small != 0`. While true, the auto-off timer is reset.

### 3.3 Player LEDs

| `player` | Mask |
| :---: | :---: |
| 0 | 0 |
| 1 | 4 |
| 2 | 10 |
| 3 | 21 |
| 4 | 27 |
| other | 0 |

The masks are one-based player-light patterns. dsdows does not expose a separate player-LED setting; the value comes from ViGEm.

### 3.4 Light bar

RGB starts at USB byte 45 or Bluetooth byte 47. The saved color is stored as `#RRGGBB` in `%LOCALAPPDATA%\dsdows-light.txt` and sent:

- immediately when a session starts,
- whenever the picker applies a new color,
- again after reconnect.

The first Bluetooth output after connection sets the animation-release bytes so the controller's startup light animation fades before dsdows takes over. A clean shutdown writes a neutral report to clear rumble and the light bar.

### 3.5 Bluetooth sequence and CRC

Each Bluetooth output increments `seq` (`u8`, wrapping). The sequence nibble is `seq << 4` in byte 1. The CRC is recalculated after every field update and appended at bytes 74–77. USB output has no CRC.

---

## 4. XUSB report

The virtual pad is a standard Xbox 360 controller. dsdows builds a 12-byte report:

| Offset | Size | Field | Notes |
| :---: | :---: | :--- | :--- |
| 0 | 2 | Buttons | Little-endian `u16` |
| 2 | 1 | Left trigger | 0–255 |
| 3 | 1 | Right trigger | 0–255 |
| 4 | 2 | Left stick X | Little-endian `i16` |
| 6 | 2 | Left stick Y | Little-endian `i16` |
| 8 | 2 | Right stick X | Little-endian `i16` |
| 10 | 2 | Right stick Y | Little-endian `i16` |

Button bits:

| Bit | Button |
| :---: | :--- |
| `0x0001` | D-pad up |
| `0x0002` | D-pad down |
| `0x0004` | D-pad left |
| `0x0008` | D-pad right |
| `0x0010` | Start |
| `0x0020` | Back |
| `0x0040` | Left thumb |
| `0x0080` | Right thumb |
| `0x0100` | LB |
| `0x0200` | RB |
| `0x0400` | Guide |
| `0x1000` | A |
| `0x2000` | B |
| `0x4000` | X |
| `0x8000` | Y |

Identical consecutive reports are skipped in `bus::Xbox::send()` to avoid redundant IOCTLs.

---

## 5. ViGEmBus IOCTL protocol

### 5.1 Device interface

- Bus GUID: `96e42b22-f5e9-42f8-b043-ed0f932f014f`
- The first interface path is opened with `CreateFileW` and `FILE_FLAG_OVERLAPPED`.
- All requests are asynchronous and complete on the UI thread's event wait.

### 5.2 IOCTL encoding

```rust
const fn control(function: u32) -> u32 {
    (0x2a << 16)                      // FILE_DEVICE_BUS_EXTENDER
        | ((if function == 0xa01 { 3 } else { 2 }) << 14)
        | (function << 2)
}
```

`0x2a` is `FILE_DEVICE_BUS_EXTENDER`; `METHOD_BUFFERED` is used. The notification function `0xa01` needs both access bits (`3`), the others use `2`.

| Function | Purpose | Input | Output |
| :---: | :--- | :---: | :---: |
| `0x803` | Version handshake | 8 | 0 |
| `0x801` | Plug virtual pad | 16 | 0 |
| `0x804` | Wait for readiness | 8 | 0 |
| `0xa01` | Register notification | 12 | 12 |
| `0xa02` | Submit input report | 20 | 0 |
| `0x802` | Unplug | 8 | 0 |

### 5.3 Packet layouts

All integers are little-endian.

**8-byte packet** (version, readiness, unplug):

| Offset | Size | Field |
| :---: | :---: | :--- |
| 0 | 4 | Size = 8 |
| 4 | 4 | Serial = 1 |

**16-byte plug packet**:

| Offset | Size | Field |
| :---: | :---: | :--- |
| 0 | 4 | Size = 16 |
| 4 | 4 | Serial = 1 |
| 8 | 4 | Reserved = 0 |
| 12 | 2 | Vendor ID = `0x045E` |
| 14 | 2 | Product ID = `0x028E` |

**20-byte submit packet**:

| Offset | Size | Field |
| :---: | :---: | :--- |
| 0 | 4 | Size = 20 |
| 4 | 4 | Serial = 1 |
| 8 | 12 | XUSB report |

**12-byte notification packet**:

| Offset | Size | Field |
| :---: | :---: | :--- |
| 0 | 4 | Size = 12 |
| 4 | 4 | Serial = 1 |
| 8 | 1 | Large motor |
| 9 | 1 | Small motor |
| 10 | 1 | Player LED mask |
| 11 | 1 | Padding |

### 5.4 Lifecycle

```text
open bus interface
  -> 0x803 version (wait 2 s)
  -> 0x801 plug serial 1, VID 0x045E, PID 0x028E
  -> 0x804 wait for readiness (5 s)
  -> 0xa01 notification request (12-byte output)
  -> loop:
       submit 0xa02 (20 bytes) when input changes
       complete 0xa01 when the game sends feedback
       re-arm 0xa01
  -> 0x802 unplug on drop (2 s)
```

The submit path waits up to 1 second. A failed attach does not kill the HID session; the UI reports "ViGEm unavailable" and keeps parsing input. Serial 1 is reserved; if another client owns it, attach can fail without disturbing that client.

---

## 6. Driver installer protocol

The installer is downloaded only after the user clicks **Install driver** or **Retry**.

| Constant | Value |
| :--- | :--- |
| URL | `https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe` |
| SHA-256 | `89220A7865076B342892F98865F3499FB7C4CFD673159E89D352C360FD014C6A` |
| Size cap | 16 MiB |
| HTTP status | Must be 200 |
| Download flags | No cache, no cookies, no UI, reload |
| Staging | `%TEMP%\dsdows-<128-bit nonce>\ViGEmBus.exe` |
| File share while verifying | `FILE_SHARE_READ` (deny write/delete) |
| Elevation | `ShellExecuteExW`, verb `runas` |
| Installer args | `/exenoui /qn /norestart` |
| Success codes | `0`; `3010` and `1641` mean restart required |

The download is hashed in memory, staged, reopened with writes denied, read back, and hashed again before `ShellExecuteExW`. The staging directory is removed by `Drop` on success and failure.

---

## 7. Bluetooth disconnect

1. Read feature report `0x09` (20 bytes) and validate the `0xA3` CRC.
2. Extract the 6-byte address from bytes 1–6.
3. Enumerate Bluetooth radios with `BluetoothFindFirstRadio` / `BluetoothFindNextRadio`.
4. For each radio, fill `BLUETOOTH_DEVICE_INFO.Address` and call `BluetoothGetDeviceInfo`.
5. If the device is connected (`fConnected != 0`), issue:

```text
DeviceIoControl(
    radio,
    0x0041000C,        // IOCTL_BTH_DISCONNECT_DEVICE
    &address_le,       // 8 bytes
    8,
    null,
    0,
    &returned,
    null
)
```

This drops the link. It does **not** remove the pairing record. The controller can reconnect with the PS button.

---

## 8. Persistence formats

| File/value | Format | Default |
| :--- | :--- | :--- |
| `%LOCALAPPDATA%\dsdows-light.txt` | `#RRGGBB` (case-insensitive parse, uppercase write) | `#0080FF` |
| `%LOCALAPPDATA%\dsdows-minutes.txt` | Decimal integer `0–9999` | `5` |
| `HKCU\...\Run\dsdows` | `"<absolute exe path>" --tray` | absent |
| `%TEMP%\dsdows.log` | Append-only text | created on first warning |

Invalid files are ignored with a log line; defaults remain. The Run command is rejected if it would exceed 260 characters.

---

## 9. Log format

`warn()` appends one line per message to `%TEMP%\dsdows.log`:

```text
ViGEm attach: ...
invalid input: Crc
session ended: ...
pairing validation Ok(())
```

`--dump` adds sampled reports every 40 ms, up to 250 per connection:

```text
capture Bluetooth input/output/feature (78, 78, 41)
[31, 10, 00, ...] Ok(Input { xbox: [...], battery: Discharging(35), active: false })
```

The raw report bytes are logged only in dump mode. The pairing report bytes are never logged; only the validation result is.

---

## 10. Constants quick reference

| Constant | Value |
| :--- | :--- |
| USB input report | 64 bytes, ID `0x01` |
| Bluetooth input report | 78 bytes, ID `0x31` |
| USB output report | ID `0x02` |
| Bluetooth output report | ID `0x31`, CRC at 74–77 |
| XUSB report | 12 bytes |
| CRC prefixes | `0xA1` input, `0xA2` output, `0xA3` pairing |
| ViGEm bus GUID | `96e42b22-f5e9-42f8-b043-ed0f932f014f` |
| Virtual pad | VID `0x045E`, PID `0x028E`, serial 1 |
| Default light bar | `#0080FF` |
| Default auto-off | 5 minutes |
| Max auto-off | 9999 minutes |
| Retry budget | 3 retries, 500 ms × attempt |
| Layered window opacity | 232/255 |
| Installer size cap | 16 MiB |
| Bluetooth disconnect IOCTL | `0x0041000C` |
