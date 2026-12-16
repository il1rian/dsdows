<div align="center">
  <img src="docs/assets/banner.svg" alt="dsdows — DualSense to Xbox 360 bridge" width="100%">
  <br><br>
  <a href="https://github.com/il1rian/dsdows/releases/latest"><img src="https://img.shields.io/badge/DOWNLOAD-LATEST-FFE64A?style=for-the-badge&labelColor=0B1019&logo=github&logoColor=FFE64A" alt="Download the latest release"></a>
  <br><br>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-46EFF4?style=flat-square&labelColor=0B1019" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/arch-x64%20%7C%20ARM64-FFE64A?style=flat-square&labelColor=0B1019" alt="x64 and ARM64">
  <img src="https://img.shields.io/badge/RAM-~2.1%20MB-64F5AE?style=flat-square&labelColor=0B1019" alt="About 2.1 MB of RAM">
  <img src="https://img.shields.io/badge/driver-ViGEmBus-B18CFF?style=flat-square&labelColor=0B1019" alt="ViGEmBus driver">
  <img src="https://img.shields.io/badge/built%20with-Rust-FF6B35?style=flat-square&labelColor=0B1019&logo=rust&logoColor=white" alt="Built with Rust">
  <img src="https://img.shields.io/badge/license-GPLv3-64F5AE?style=flat-square&labelColor=0B1019" alt="GPLv3 license">
</div>

<h1 align="center">Your DualSense. XInput mode.</h1>

**dsdows** is a tiny native Windows bridge that makes a Sony DualSense — and DualSense Edge — look like an Xbox 360 controller. Games that speak XInput, which is most controller-supported PC games, just work.

No Electron. No WebView. No Windows service. No 200 MB launcher. Just a tray app, a verified driver installer, and about **2 MB of RAM**.

> **TL;DR:** download → launch → click **Install driver** if asked → play.

---

## ⚡ QUICK START

### 01 · Download the exe

Grab **`dsdows.exe`** from the [latest release](https://github.com/il1rian/dsdows/releases/latest).

On a Windows-on-ARM PC, grab **`dsdows-arm64.exe`** instead.

### 02 · Launch it

Double-click the exe. If ViGEmBus is not installed, dsdows tells you. Click **Install driver**, approve the Windows UAC prompt, and wait a few seconds. The app downloads the official installer, verifies its SHA-256, and runs it quietly.

### 03 · Play

That's it. Connect the DualSense over USB or Bluetooth, and Windows games see an Xbox 360 controller.

> [!TIP]
> Close DS4Windows, DSX, reWASD, Steam Input, or any other controller translator while testing. Two bridges fighting over one pad is a bad time.

---

## 🖥️ THE INTERFACE

<p align="center">
  <img src="docs/screenshots/ui.png" alt="dsdows tray flyout showing a connected DualSense at 35% battery" width="620">
</p>
<p align="center"><sub>Native Win32 flyout. Dark, translucent, anchored to the tray, and out of your way.</sub></p>

| Feature | What it does |
| :--- | :--- |
| **Xbox 360 bridge** | Exposes one virtual Xbox 360 controller through ViGEmBus. |
| **USB + Bluetooth** | Full DualSense reports over both transports. Bluetooth CRCs are checked. |
| **Tray battery** | A 16 px landscape battery with three segments, charging state, and a numeric tooltip. |
| **Auto-off** | Disconnects an idle wireless pad after 5 minutes by default. USB and charging stay connected. |
| **Light bar** | Pick any solid RGB color with the HSV picker or a hex field. It persists across reconnects. |
| **Run at login** | Writes a single `HKCU\...\Run` value. No scheduled task, no service. |
| **Single instance** | A second launch opens the resident flyout instead of starting another bridge. |
| **Tiny footprint** | 428 KB exe. About 2.1 MB of RAM at idle. No telemetry. |

### Tray controls

| Control | What it does |
| :--- | :--- |
| **Left-click** the tray battery | Toggle the settings flyout. |
| **Right-click** the tray battery | Quick menu: open, stop/start the bridge, disconnect Bluetooth, run at login, exit. |
| **Xbox 360 bridge** | Stop or restart the virtual pad without quitting dsdows. |
| **Auto-off** | `0` disables it. `1–9999` sets whole minutes. Enter or leave the field to apply. |
| **Light bar** | Click the square swatch, drag the hue strip or color field, or type `#RRGGBB`. Press **Apply**. |
| **Blue Bluetooth button** | Drops the wireless link without unpairing the controller. |
| **Red power button** | Exits dsdows cleanly. |

---

## 📸 SCREENSHOTS

<table>
  <tr>
    <td align="center" width="65%">
      <img src="docs/screenshots/ui.png" alt="dsdows flyout UI" width="620"><br>
      <sub><b>The flyout.</b> Hand-drawn wordmark, slanted toggles, cyan-on-dark telemetry.</sub>
    </td>
    <td align="center" width="35%">
      <img src="docs/screenshots/ramusage.png" alt="dsdows using 2.1 MB of RAM in Task Manager" width="340"><br>
      <sub><b>The footprint.</b> 2.1 MB working set, 0% CPU at idle.</sub>
    </td>
  </tr>
</table>

---

## 🧠 UNDER THE HOOD

- **Safe protocol core.** The `pad` crate is `#![forbid(unsafe_code)]`. It parses USB `0x01` and Bluetooth `0x31` reports, validates CRCs, converts sticks and buttons to a 12-byte XUSB report, encodes rumble and light-bar output, and owns the inactivity and retry state machines.
- **One application thread.** The dialog, tray icon, HID reads, and ViGEm requests share one message loop. Overlapped I/O events and window messages arrive through `MsgWaitForMultipleObjectsEx`. No locks on the per-report path.
- **Direct ViGEmBus IOCTLs.** No ViGEmClient DLL. The bridge opens the bus device interface and speaks the documented plug/submit/notification protocol directly.
- **Native Win32 UI.** A modeless dialog with owner-draw controls, GDI+ double-buffering, and a layered window at 232/255 opacity. No web view, no runtime, no theme engine.
- **Verified driver setup.** If ViGEmBus is missing, the app downloads the pinned official installer, checks its SHA-256 against the WinGet manifest, stages it with write/delete denied, and elevates only that verified file.
- **No telemetry.** The only network request is the optional ViGEmBus download. Logs stay local.

Want the byte-level details? Start with [Architecture](docs/ARCHITECTURE.md), then [Wire Protocol](docs/PROTOCOL.md).

---

## ✅ COMPATIBILITY

| | |
| :--- | :--- |
| **Controllers** | DualSense (`VID 0x054C`, `PID 0x0CE6`) and DualSense Edge (`PID 0x0DF2`). |
| **Connections** | USB and Bluetooth. |
| **Windows** | Windows 10 and 11, x64 and ARM64. |
| **Games** | Anything that accepts an Xbox 360 / XInput controller. |
| **Driver** | ViGEmBus 1.22.0. dsdows offers to install it if missing. |
| **Not supported** | DualShock 4, adaptive triggers, gyro/touchpad mapping, controller audio/haptics, more than one pad. |

---

## 🛠️ BUILD FROM SOURCE

```sh
git clone https://github.com/il1rian/dsdows.git
cd dsdows
cargo build --locked --release -p dsdows
```

The exe lands in `target\release\dsdows.exe`.

For MSVC, ARM64 cross-compilation, WSL2 + LLVM-MinGW, tests, and CI details, see [Building & CI](docs/BUILDING.md).

---

## ❓ FAQ

<details>
<summary><strong>Do I need to install ViGEmBus myself?</strong></summary>

No. Launch dsdows without it and the app shows an **Install driver** button. It downloads the official ViGEmBus installer, verifies the hash, and runs it with UAC. If Windows asks for a restart, restart.

</details>

<details>
<summary><strong>Does it work over Bluetooth?</strong></summary>

Yes. dsdows requests the controller's full Bluetooth report mode, validates the Bluetooth CRC on every input frame, and re-encodes the light bar and rumble output with the correct sequence nibble and CRC.

</details>

<details>
<summary><strong>Will my game see two controllers?</strong></summary>

The physical DualSense remains visible to Windows, and dsdows adds a virtual Xbox 360 pad. Disable Steam Input, DS4Windows, DSX, reWASD, or any other mapper while testing so the game uses the virtual pad only.

</details>

<details>
<summary><strong>Does rumble work?</strong></summary>

Yes. ViGEm feedback is mapped to the DualSense's large and small motors at 75% gain. Adaptive trigger effects and the controller's audio/haptic actuators are not implemented.

</details>

<details>
<summary><strong>Can I change the light bar?</strong></summary>

Yes. Click the color swatch, drag the hue strip or the color plane, or type six hex digits. Press **Apply**. The color is saved to `%LOCALAPPDATA%\dsdows-light.txt` and sent again on reconnect. `#000000` turns it off.

</details>

<details>
<summary><strong>Why does SmartScreen warn me?</strong></summary>

The exe is not code-signed. Choose **More info → Run anyway**, or build it yourself from source. Do not disable SmartScreen globally.

</details>

<details>
<summary><strong>How do I quit it?</strong></summary>

Click the red power button in the flyout, choose **Exit** from the tray menu, or run `dsdows.exe --exit`.

</details>

<details>
<summary><strong>What are the command-line flags?</strong></summary>

| Flag | Effect |
| :--- | :--- |
| `--tray` | Start hidden in the notification area. |
| `--exit` | Ask the resident instance to exit. |
| `--dump` | Hidden diagnostic capture: no ViGEm, up to 250 sampled reports, 60-second cap. |
| `--smoke` | 30-second smoke run. Useful for a quick end-to-end hardware check. |

</details>

---

## 📚 DOCS

| Document | What's inside |
| :--- | :--- |
| [Architecture](docs/ARCHITECTURE.md) | Process model, state machine, threading, HID discovery, ViGEm client, UI rendering, installer, failure modes. |
| [Wire Protocol](docs/PROTOCOL.md) | DualSense USB/Bluetooth byte maps, CRCs, XUSB layout, ViGEm IOCTLs, output report fields. |
| [Building & CI](docs/BUILDING.md) | MSVC, ARM64 cross-compiles, WSL2 + LLVM-MinGW, tests, GitHub Actions. |
| [Troubleshooting](docs/TROUBLESHOOTING.md) | Driver issues, double input, logs, `--dump`, Bluetooth quirks, SmartScreen. |
| [Design Notes](DESIGN.md) | The original design and evidence log, including hardware checks and measurements. |

---

## 🙏 CREDITS

- [ViGEmBus](https://github.com/nefarius/ViGEmBus) by Nefarius — the virtual gamepad bus.
- [DualSense report documentation](https://controllers.fandom.com/wiki/Sony_DualSense/Report_Summaries) and the community reverse-engineering notes linked in [DESIGN.md](DESIGN.md).
- dsdows is an independent project. DualSense is a Sony trademark; Xbox is a Microsoft trademark. Not affiliated with either company.

---

## 📜 LICENSE

dsdows is free software, licensed under the **GNU General Public License v3.0**. See [LICENSE](LICENSE) for the full text.
