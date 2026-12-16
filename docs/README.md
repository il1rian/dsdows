# dsdows docs

> Start here if you want the nerdy version.

## Reading order

1. [Architecture](ARCHITECTURE.md) — how the process, thread model, session loop, HID path, ViGEm client, UI, and installer fit together.
2. [Wire Protocol](PROTOCOL.md) — byte offsets, button maps, CRCs, XUSB layout, ViGEm IOCTLs, output report fields.
3. [Building & CI](BUILDING.md) — MSVC, ARM64, WSL2 + LLVM-MinGW, tests, GitHub Actions.
4. [Troubleshooting](TROUBLESHOOTING.md) — driver install, double input, Bluetooth, logs, `--dump`.
5. [Design Notes](../DESIGN.md) — the original design rationale and hardware evidence.

## Fast facts

| Fact | Value |
| :--- | :--- |
| Binary | `dsdows.exe` (x64) / `dsdows-arm64.exe` |
| Language | Rust 2024 edition |
| UI | Native Win32 dialog + GDI+ owner-draw |
| Virtual pad | Xbox 360 controller via ViGEmBus |
| Supported controllers | DualSense (`0x0CE6`), DualSense Edge (`0x0DF2`) |
| Transports | USB `0x01`, Bluetooth `0x31` |
| Input report | 64 bytes USB / 78 bytes Bluetooth |
| Output report | USB `0x02`, Bluetooth `0x31` + CRC |
| XUSB report | 12 bytes |
| Default light bar | `#0080FF` |
| Default auto-off | 5 minutes |
| Exe size | ~428 KB |
| Idle memory | ~2.1 MB in Task Manager |
| Network | Only the optional ViGEmBus installer download |

## Glossary

| Term | Meaning |
| :--- | :--- |
| **HID** | Human Interface Device. Windows exposes the DualSense as a HID gamepad; dsdows reads its input reports and writes output reports. |
| **XUSB** | The 12-byte Xbox 360 controller report format consumed by XInput. |
| **XInput** | Microsoft's controller API used by most PC games. A virtual Xbox 360 pad is broadly compatible. |
| **ViGEmBus** | A signed kernel driver that creates virtual game controllers. dsdows talks to its bus interface directly. |
| **IOCTL** | `DeviceIoControl` request used to talk to a Windows driver. |
| **Overlapped I/O** | Asynchronous `ReadFile` / `WriteFile` / `DeviceIoControl` using an `OVERLAPPED` structure and an event handle. |
| **Owner-draw** | A Win32 control sends `WM_DRAWITEM` and the app paints it. dsdows uses this for its cyberpunk UI. |
| **GDI+** | Windows drawing API used to render anti-aliased shapes and text into a 32bpp bitmap. |
| **CRC-32** | Reflected CRC used by DualSense Bluetooth reports. Prefixes: `0xA1` input, `0xA2` output, `0xA3` pairing. |
| **DualSense Edge** | Sony's pro DualSense variant. It shares the report layout and is matched by PID `0x0DF2`. |

## Source map

| Path | Responsibility |
| :--- | :--- |
| `pad/src/lib.rs` | Pure protocol and state machines |
| `bridge/src/main.rs` | CLI, `Session`, main loop, settings |
| `bridge/src/hid.rs` | DualSense discovery and I/O |
| `bridge/src/bus.rs` | ViGEmBus IOCTL client |
| `bridge/src/io.rs` | Overlapped Win32 I/O wrappers |
| `bridge/src/setup.rs` | Driver gate and setup state machine |
| `bridge/src/setup/installer.rs` | Download, SHA-256, staging, UAC |
| `bridge/src/tray.rs` | Dialog, tray icon, actions |
| `bridge/src/tray/flyout.rs` | Tray anchoring and placement |
| `bridge/src/tray/instance.rs` | Single-instance mutex and relaunch IPC |
| `bridge/src/tray/picker.rs` | Light-bar HSV/hex picker |
| `bridge/src/design.rs` | Palette and owner-draw view |
| `bridge/src/design/paint.rs` | GDI+ canvas and double buffering |
| `bridge/src/icon.rs` | Runtime 16×16 battery icon |
| `bridge/src/color.rs` | RGB/HSV/hex conversions |
| `bridge/src/login.rs` | `HKCU\...\Run` toggle |
| `bridge/src/radio.rs` | Bluetooth disconnect |
| `bridge/window.rc` | Dialog templates, manifest, icon |
| `bridge/build.rs` | Resource compiler integration |
| `.github/workflows/build.yml` | x64 + ARM64 CI and tag releases |
