# Architecture

> How dsdows turns a 64/78-byte DualSense report into an XInput state without a runtime, a Windows service, or a per-report lock.

**Read next:** [Wire Protocol](PROTOCOL.md) · [Building & CI](BUILDING.md) · [Troubleshooting](TROUBLESHOOTING.md) · [Design Notes](../DESIGN.md)

---

## 1. System at a glance

dsdows is a two-crate Rust workspace:

| Crate | Role | Safety boundary |
| :--- | :--- | :--- |
| `pad` | Pure protocol library: DualSense input parsing, CRC, XUSB conversion, output encoding, battery decode, idle timer, retry budget. | `#![forbid(unsafe_code)]` |
| `dsdows` (`bridge/`) | Windows binary: HID discovery, ViGEmBus client, Win32 dialog/tray, GDI+ rendering, driver installer, persistence. | `unsafe` only inside small FFI wrappers |

The app owns **one** DualSense and exposes **one** virtual Xbox 360 controller. It does not bundle a driver, does not install a service, and does not use ViGEmClient.dll. It speaks the ViGEmBus device interface directly with `DeviceIoControl`.

```mermaid
flowchart LR
  subgraph HOST["dsdows.exe — one UI thread"]
    HID["HID session<br/>overlapped ReadFile"]
    LOOP["Session loop<br/>MsgWaitForMultipleObjectsEx"]
    UI["Win32 dialog + tray<br/>owner-draw + GDI+"]
    BUS["ViGEm client<br/>overlapped DeviceIoControl"]
    SETUP["Driver setup<br/>one worker thread"]
  end

  subgraph LIB["pad crate — safe Rust"]
    PARSE["parse()<br/>framing + CRC"]
    XUSB["12-byte XUSB<br/>report"]
    ENCODE["Feedback::encode()<br/>rumble + RGB + CRC"]
    IDLE["Idle / Recovery"]
  end

  DS["DualSense<br/>USB 0x01 / BT 0x31"] --> HID
  HID --> PARSE --> XUSB --> BUS
  BUS --> GAME["Game / XInput"]
  GAME -->|"rumble + player LED"| BUS
  BUS --> ENCODE --> DS
  LOOP <--> HID
  LOOP <--> BUS
  LOOP <--> UI
  SETUP --> UI
```

### Design constraints

- **Small.** The release profile uses `lto = true`, `codegen-units = 1`, `strip = true`, and `opt-level = "s"`. The build in this checkout is 428,032 bytes.
- **Native.** The UI is a modeless Win32 dialog with owner-draw controls. There is no web view, no runtime, and no theme framework.
- **One pad.** Serial 1 is reserved by convention. A second dsdows instance forwards to the resident one instead of attaching another pad.
- **No hidden driver.** ViGEmBus is a separate, signed kernel driver. The app can download and install it, but never embeds it.
- **No telemetry.** The only network access is the optional ViGEmBus installer download.

---

## 2. Workspace map

```
Cargo.toml                  workspace, release profile
pad/
  src/lib.rs                protocol, battery, idle, recovery
  src/tests.rs              byte-level unit tests
bridge/
  src/main.rs               CLI, Session, main loop, settings
  src/bus.rs                ViGEmBus IOCTL client
  src/hid.rs                DualSense HID discovery + reads/writes
  src/io.rs                 overlapped Win32 I/O wrappers
  src/setup.rs              driver gate + setup state machine
  src/setup/installer.rs    download, SHA-256, staging, UAC
  src/tray.rs               dialog, tray icon, actions, menu
  src/tray/instance.rs      single-instance mutex + relaunch IPC
  src/tray/flyout.rs        tray anchoring + placement
  src/tray/picker.rs        light-bar HSV/hex picker
  src/design.rs             owner-draw view + palette
  src/design/paint.rs       GDI+ canvas + double buffering
  src/icon.rs               16x16 battery icon
  src/color.rs              hex <-> RGB <-> HSV
  src/login.rs              HKCU Run value
  src/radio.rs              Bluetooth disconnect
  window.rc                 dialog templates, manifest, icon
  build.rs                  resource compiler integration
  app.manifest              common controls 6.0 + DPI awareness
```

The `bridge` package is named `dsdows`, so the binary is `dsdows.exe`.

---

## 3. Process and thread model

### 3.1 The one-thread rule

All application state lives on the thread that creates the dialog. That thread owns:

- the modeless dialog (`#32770`, title `dsdows`),
- the tray icon and its callback messages,
- the HID device handle and its overlapped read,
- the ViGEm command/notification handles,
- the color picker child dialog,
- the settings values and the current `Session`.

The only other application thread is the short-lived **driver setup worker**. It performs the WinINet download, SHA-256 verification, staging, and UAC launch, then sends `Stage` values over an `mpsc` channel and wakes the UI with `PostThreadMessageW(WM_NULL)`.

This means the per-report path has no mutexes, no atomics for shared state, and no cross-thread queues. The cost is that a slow driver write can briefly delay UI input; the benefit is a very small, predictable state machine.

### 3.2 Overlapped I/O wrapper

`bridge/src/io.rs` wraps `ReadFile`, `WriteFile`, and `DeviceIoControl` in `Request`:

```rust
pub struct Request {
    device: Device,                     // Rc<OwnedHandle>
    event: OwnedHandle,                 // manual-reset event
    state: Rc<UnsafeCell<Buffers>>,     // OVERLAPPED + 32-byte packet
    data: Rc<UnsafeCell<[u8; 1024]>>,   // read/write buffer
    pending: bool,
}
```

- `start()` writes a fresh `OVERLAPPED` with the event handle, issues the operation, and accepts `ERROR_IO_PENDING` as success.
- `finish()` calls `GetOverlappedResult(..., TRUE)` to drain the operation and returns the completed byte slice.
- `wait(ms)` waits on the event; on timeout it calls `CancelIoEx` and drains the completion.
- `Drop` cancels any pending request.
- `Rc<UnsafeCell<...>>` keeps the buffer addresses stable even if the `Request` value moves. Only the kernel touches those buffers between `start()` and completion.

The `unsafe` is deliberately localized: the rest of the bridge works with `Result<&[u8]>`, `Result<()>`, and owned handles.

### 3.3 The wait set

The main loop blocks in:

```rust
MsgWaitForMultipleObjectsEx(
    handles.len(),
    handles.as_ptr(),
    timeout_ms,
    QS_ALLINPUT,
    MWMO_INPUTAVAILABLE,
)
```

`handles` is at most two entries:

| Index | Handle | Meaning |
| :---: | :--- | :--- |
| 0 | ViGEm notification event | A rumble/player-LED feedback packet arrived. |
| 1 | DualSense read event | An input report arrived. |

When no virtual pad is attached, the DualSense read event is the only handle and sits at index 0. Return values:

| Result | Meaning |
| :--- | :--- |
| `WAIT_OBJECT_0 + 0` | ViGEm feedback, or the HID read when there is no virtual pad. |
| `WAIT_OBJECT_0 + 1` | Finish the HID read, parse it, submit XUSB, schedule the next read. |
| `handles.len()` | A window message is queued; `tray.action()` pumps it. |
| `WAIT_TIMEOUT` | Retry deadline, smoke deadline, or no session. |

When there is no session, the wait set is empty and the timeout can be `INFINITE`. A controller still emits reports at rest, so a connected session never relies on a battery timer for UI updates; the HID event drives them.

### 3.4 Message plumbing

`bridge/src/tray.rs` converts window messages into value-only actions:

| Source | Action |
| :--- | :--- |
| `WM_DEVICECHANGE` arrival/removal | `SCAN` |
| `WM_POWERBROADCAST` suspend | `SUSPEND` |
| `WM_POWERBROADCAST` resume | `RESUME` |
| `WM_CLOSE`, `WM_COMMAND` cancel, minimize | `HIDE` |
| `WM_ACTIVATE` inactive while visible | `DISMISS` |
| tray icon left button down/up | `PRESS` / `RELEASE` |
| tray icon right button up | `MENU` |
| `WM_COMMAND` from a control | control ID as action |
| `WM_ENDSESSION` | `EXIT` |
| `TaskbarCreated` | re-add the notification icon |

The dialog procedure posts `WM_APP + 2` actions to itself instead of doing work inside the callback. `Tray::action()` then drains `PeekMessageW`, filters picker messages, handles `WM_QUIT`, checks the click state machine, and otherwise calls `IsDialogMessageW` / `TranslateMessage` / `DispatchMessageW`.

---

## 4. Startup and lifecycle

### 4.1 CLI modes

| Flag | Behavior |
| :--- | :--- |
| *(none)* | Normal start. Show the flyout if the driver is ready; otherwise show the setup view. |
| `--tray` | Start hidden in the notification area. |
| `--exit` | Ask the resident instance to exit, then return. |
| `--dump` | Hidden diagnostic capture. Skips ViGEm, samples up to 250 reports per connection, exits after capture or 60 seconds. |
| `--smoke` | 30-second deadline. Used for a quick end-to-end run. |

`--dump` implies hidden. `--smoke` and `--dump` both set a deadline; `--smoke` uses 30 seconds and `--dump` uses 60.

### 4.2 Single instance

Before creating any window, tray icon, or device handle:

1. `CreateMutexW(Local\dsdows.bridge.96e42b22)`.
2. If the mutex already exists, find the resident dialog with `FindWindowW("#32770", "dsdows")`.
3. Verify the control IDs for compatibility with older builds: `EDIT (27)`, `HIDE (11)`, `TOGGLE (5)`.
4. `PostMessageW` an `OPEN` or `EXIT` action. For `OPEN`, call `AllowSetForegroundWindow` on the resident PID first.
5. Exit immediately.

The first process holds the mutex handle through shutdown. The dialog lookup includes hidden windows. This prevents duplicate bridges, duplicate virtual pads, and races between the mutex acquisition and dialog creation.

### 4.3 Driver gate

Before opening the controller, `setup::ready()` checks the ViGEmBus interface:

1. `bus::available()` enumerates device interfaces for the ViGEm bus GUID `96e42b22-f5e9-42f8-b043-ed0f932f014f`.
2. If the interface exists, continue.
3. If it does not, read `HKLM\SYSTEM\CurrentControlSet\Services\ViGEmBus\ImagePath`:
   - value present → `Stage::Inactive` ("installed but unavailable, restart Windows"),
   - value missing → `Stage::Missing` ("install driver"),
   - other error → `Stage::DetectionError`.
4. If the driver is missing, the same dialog switches to the setup view. Only an explicit **Install driver** or **Retry** starts a download.

The setup view reuses the main dialog. Controls for the normal settings are hidden and the notice/install controls are shown. Progress is stage-based; only the download percentage is byte-based.

### 4.4 Main loop

```mermaid
stateDiagram-v2
  [*] --> Waiting
  Waiting --> Connected: HID found + ViGEm attach
  Connected --> Waiting: unplug / read error / invalid storm
  Connected --> Suspended: WM_POWERBROADCAST suspend
  Suspended --> Waiting: resume
  Connected --> Stopped: bridge toggle off
  Stopped --> Waiting: bridge toggle on
  Connected --> Disconnecting: auto-off due
  Disconnecting --> Waiting: IOCTL_BTH_DISCONNECT_DEVICE
  Waiting --> Waiting: retry backoff / scan
```

Per iteration:

1. Check the smoke/dump deadline.
2. If a retry deadline expired, set `scan = true`.
3. Drain all tray actions.
4. If `scan && enabled && !suspended && session.is_none()`, try `Session::connect`.
5. If the view is dirty, refresh the tray icon, tooltip, dialog text, and owner-draw state.
6. Compute the next wait timeout from the deadline/retry.
7. Wait on the ViGEm + HID events, or on messages.
8. If a session exists and is not suspended, call `Session::turn`.
9. If auto-off is due, disconnect Bluetooth and return to `Waiting`.

Actions handled in the loop: `EXIT`, `SUSPEND`, `RESUME`, `SCAN`, `TOGGLE`, `MENU`, `OFF`, `SWATCH`, `APPLY`, `LOGIN`, `EDIT`, `MINUS`, `PLUS`, `HIDE`, `GITHUB`.

---

## 5. Device discovery and session creation

### 5.1 Finding the controller

`bridge/src/hid.rs`:

1. `HidD_GetHidGuid()` obtains the HID device interface class GUID.
2. `io::paths()` calls `CM_Get_Device_Interface_List_SizeW` / `CM_Get_Device_Interface_ListW`, retrying on `CR_BUFFER_SMALL`.
3. Candidate paths are filtered by lowercase string:
   - `vid_054c`, `vid&0002054c`, `vid&0001054c`
   - `pid_0ce6`, `pid_0df2`, `pid&0ce6`, `pid&0df2`
4. Each candidate is opened with `CreateFileW`:
   - `GENERIC_READ | GENERIC_WRITE`
   - `FILE_SHARE_READ | FILE_SHARE_WRITE`
   - `OPEN_EXISTING`
   - `FILE_FLAG_OVERLAPPED`
5. `HidD_GetAttributes` must report exactly `VID 0x054C` and `PID 0x0CE6` or `0x0DF2`.
6. `HidP_GetCaps` must report usage page `1`, usage `5` (gamepad).
7. Input/output report lengths classify the transport:

| Input length | Output length | Transport |
| :---: | :---: | :--- |
| 64 | 48–1024 | USB |
| 78 | 78–1024 | Bluetooth |

Anything else is rejected with `unsupported HID lengths`.

For Bluetooth, the code reads feature report `0x05` with a 41-byte buffer. This selects the controller's full input report mode. In dump mode a calibration failure is logged and capture continues with unmodified input; in normal mode it is a connection error.

### 5.2 Session creation

`Session::connect()`:

1. Find the first usable DualSense.
2. In normal mode, attach the ViGEm virtual pad. If attach fails, the session still exists with `xbox = None`; the UI shows "ViGEm unavailable" and HID parsing continues.
3. In dump mode, skip ViGEm and log the transport, sizes, and pairing validation result.
4. Store the current light-bar RGB.
5. Send a neutral output report to apply the light bar immediately (normal mode only).
6. Start the session clock (`origin`) and, in dump mode, a 250-report budget.

The session stores `feedback`, `battery`, `idle`, `invalid`, `dump`, `sample_at`, and `origin`.

---

## 6. Input path

```mermaid
sequenceDiagram
  participant DS as DualSense
  participant R as HID Request
  participant P as pad::parse
  participant X as ViGEm submit
  participant G as Game
  DS->>R: 64-byte USB or 78-byte BT report
  R->>P: &[u8]
  P->>P: length + ID + CRC + hat checks
  P->>X: [u8; 12] XUSB report
  X->>G: XInput state
```

`Session::turn()` waits on the session events. When the HID read event fires:

1. `sony.read.finish()` drains the overlapped read.
2. `pad::parse(link, data)` validates and converts.
3. In dump mode, every 40 ms (up to 250 samples) the raw report and parsed input are appended to the log.
4. `sony.next()` starts the next overlapped read.
5. On success:
   - reset `invalid`,
   - store the battery,
   - submit the 12-byte XUSB report if the virtual pad exists,
   - ask `Idle::due()` whether auto-off is due.
6. On failure:
   - reset the idle timer,
   - increment `invalid`,
   - log the first failure,
   - send a zeroed report after 8 consecutive failures,
   - abort the session after 250 consecutive failures (unless dumping).

The `pad` crate rejects:

| Error | Cause |
| :--- | :--- |
| `Length` | USB report not 64 bytes, or Bluetooth report not 78 bytes. |
| `Id` | Wrong report ID (`0x01` USB, `0x31` Bluetooth), or wrong feature ID. |
| `Crc` | Bluetooth input or pairing CRC mismatch. |
| `Hat` | Hat value outside the 0–8 table. |

The XUSB conversion is intentionally direct: sticks are scaled, Y axes are inverted, triggers pass through, and the face/shoulder/hat bits are remapped. See [Wire Protocol](PROTOCOL.md) for the exact tables.

### Why the physical pad stays visible

dsdows does not hide or claim the physical DualSense. Windows still enumerates it, and games may see both pads. This is deliberate: the bridge is a translator, not a device filter. Disable other translators and, if a game insists on the physical pad, select the virtual Xbox 360 pad in its controller settings.

---

## 7. Output path

```mermaid
sequenceDiagram
  participant G as Game
  participant V as ViGEm notification
  participant P as pad::Feedback
  participant S as Sony::send
  participant DS as DualSense
  G->>V: rumble + player LED
  V->>P: Feedback {large, small, player}
  P->>P: encode 78-byte report + CRC
  P->>S: USB 0x02 or BT 0x31
  S->>DS: WriteFile(output_report_length)
```

When the ViGEm notification event fires:

1. `Xbox::feedback()` reads the 12-byte notification and validates the serial.
2. If the feedback differs from the last value, `Sony::send(fb)` encodes and writes it.
3. If either motor is running, the idle timer is reset.
4. The notification request is re-armed.

`Feedback::encode()` builds a 78-byte report:

- USB: report ID `0x02`, payload starts at byte 1.
- Bluetooth: `0x31`, `seq << 4`, `0x10`, payload starts at byte 3.
- Rumble gain is 75% (`x - x/4`).
- Player LED masks: 1 → 4, 2 → 10, 3 → 21, 4 → 27.
- RGB is written at USB bytes 45–47 / Bluetooth bytes 47–49.
- The first Bluetooth output after connection also sets the startup-animation release bytes.
- Bluetooth CRC-32 is computed over the first 74 bytes with prefix `0xA2` and appended little-endian at 74–77.

`Sony::send()` copies the 78 bytes into a 1024-byte buffer, writes `caps.OutputReportByteLength` bytes, waits up to 500 ms, increments the Bluetooth sequence nibble, and marks the output as touched.

On drop, the HID session cancels the read, clears the RGB field, and sends a neutral report if it had ever written one. That clears rumble and the light bar on a clean exit. Forced termination or an unresponsive kernel driver cannot guarantee cleanup.

---

## 8. Battery, activity, and auto-off

### 8.1 Battery decode

The raw battery byte is `b[52]` in the parsed payload (USB report byte 53, Bluetooth report byte 54):

| High nibble | Low nibble | Meaning |
| :---: | :---: | :--- |
| 0 | 0–10 | Discharging, `(level * 10 + 5).min(100)` percent |
| 1 | 0–10 | Charging, same percentage |
| 2 | any | Full |
| other | any | Unknown, raw byte preserved |

The tray icon uses three segments:

| Level | Bars |
| :--- | :---: |
| no reading or 0% | 0 |
| 1–33% | 1 |
| 34–66% | 2 |
| 67–100% | 3 |

Bars are white, amber at 15% or below while discharging, and green while charging. A gray outline means no reading.

### 8.2 Activity

`Input::active` is true if any of these hold:

- any button bit is set,
- either analog trigger is above 16,
- any stick axis deviates from center by more than 20 counts.

This is deliberately generous: tiny stick noise should not keep a controller awake forever.

### 8.3 Auto-off

`Idle::due(now, minutes, link, input, rumble)` returns true only when **all** of these are true:

- `minutes != 0`,
- link is Bluetooth,
- `input.active == false`,
- no rumble is running (`large | small == 0`),
- battery is `Discharging(_)`.

Any other condition resets the interval to `None`. That means USB, charging, full/unknown battery, held controls, and active rumble all inhibit auto-off. The timer restarts after invalid input, wake, or reconnect. A game that leaves rumble on can prevent auto-off indefinitely; that is a deliberate safety choice.

When due, `radio::disconnect()` drops the Bluetooth link. It never removes pairing. The controller can reconnect with the PS button.

---

## 9. Recovery and error handling

`pad::Recovery` counts short-lived sessions:

| Failure | Delay |
| :---: | :--- |
| 1 | 500 ms |
| 2 | 1000 ms |
| 3 | 1500 ms |
| 4+ | exhausted (`None`) |

A stable session (5 seconds with a battery reading) resets the budget. On a device-arrival `SCAN`, if the budget is exhausted and there are no HID candidates, the budget resets so a newly connected pad can be tried. Toggling the bridge or resuming from sleep also resets it.

Failure behavior:

| Failure | Behavior |
| :--- | :--- |
| ViGEm attach fails | Session continues with `xbox = None`; UI shows "ViGEm unavailable". |
| HID read fails | Session ends, retry budget increments, status shows "Disconnected: ...". |
| Invalid reports | First logged; zeroed XUSB report after 8; session ends after 250. |
| Driver detection error | Setup view shows "Windows could not check the ViGEmBus driver." |
| Installer download/hash/UAC failure | Setup view shows a retry button and logs details. |
| Bluetooth disconnect failure | Idle timer resets; session stays alive. |

---

## 10. Tray, flyout, and rendering

### 10.1 Dialog templates

`bridge/window.rc` defines two modeless dialogs:

- **101** — the main flyout: wordmark, GitHub link, hide button, connection status, Bluetooth disconnect, power, bridge toggle, run-at-login, auto-off editor, light-bar swatch, driver notice, install button.
- **102** — the light-bar picker: hex edit and Apply button. The HSV plane and hue strip are painted in `WM_PAINT`.

Controls are owner-draw (`BS_OWNERDRAW`, `SS_OWNERDRAW`) or custom-painted. The dialog uses `WS_EX_LAYERED | WS_EX_TOOLWINDOW`, so it has no taskbar or Alt+Tab entry.

### 10.2 GDI+ pipeline

`bridge/src/design/paint.rs`:

1. `Theme::start()` calls `GdiplusStartup`, loads the `Consolas` family, and sets the layered window alpha to `232/255`.
2. On `WM_DRAWITEM`, `design::draw()` looks up the control ID and logical width.
3. `Renderer::render()` allocates a 32bpp PARGB bitmap exactly the size of the control, creates a GDI+ graphics context, applies a scale transform, enables anti-aliasing and `TextRenderingHintAntiAliasGridFit`, and invokes the `View` painter.
4. The result is blitted with `SetDIBitsToDevice`.

Palette:

| Name | ARGB | Use |
| :--- | :--- | :--- |
| `BASE` | `#0B1019` | Window and control background |
| `WHITE` | `#F2F6FF` | Primary text |
| `MUTED` | `#99AAC2` | Secondary text |
| `LINE` | `#2B394D` | Rules and borders |
| `CYAN` | `#46EFF4` | Active state, transport, focus |
| `YELLOW` | `#FFE64A` | Wordmark, warnings, battery accent |
| `GREEN` | `#64F5AE` | Connected, charging |
| `FIELD` | `#1B2B3C` | Edit field and pressed controls |

The `DSDOWS` wordmark is not a font: it is a set of hand-drawn polygons on a 14-unit grid, skewed by `0.23` per vertical unit. The toggle switches are slanted parallelograms. The power and Bluetooth icons are polygon paths.

### 10.3 Flyout placement

`bridge/src/tray/flyout.rs`:

1. Ask `Shell_NotifyIconGetRect` for the notification icon rectangle.
2. If unavailable, use the cursor for a tray click or the primary work area's lower right for a launch.
3. Pick the monitor nearest the anchor.
4. Compute a centered position above the taskbar; if it would overflow the top, place it below.
5. Clamp to the monitor work area.
6. Set `HWND_TOPMOST`, show, and activate. If activation fails, hide again.

The gap is `max(GetDpiForWindow(hwnd) / 12, 1)` pixels, so it scales with DPI. Focus loss hides the flyout. A small click state machine (`IconClick`) remembers a dismissal so the button-up from the same click does not immediately reopen it.

### 10.4 Light-bar picker

`bridge/src/tray/picker.rs`:

- The draft color lives in a thread-local `Cell<Hsv>`.
- The palette paints a saturation/value plane and a hue strip into a pixel buffer, then blits it.
- Dragging captures the mouse and updates the draft.
- The hex field accepts `RRGGBB` or `#RRGGBB`; invalid text disables Apply.
- Enter applies, Escape cancels, clicking outside closes.
- Apply posts `APPLY` to the parent, which persists the color and sends it to the controller.
- The swatch always shows the saved color, even while disconnected.

### 10.5 Tray icon

`bridge/src/icon.rs` builds a 16×16 icon at runtime:

- rows 3–12 form the battery body,
- rows 6–9 form the side terminal,
- three 3-pixel segments fill from the left,
- charging uses green, low battery uses amber, no reading uses gray.

The icon is installed with `Shell_NotifyIconW(NIM_ADD)` and updated with `NIM_MODIFY`. The tooltip includes transport, status, battery percentage, and charging state. `TaskbarCreated` re-adds the icon after Explorer restarts.

---

## 11. Driver installer

`bridge/src/setup/installer.rs` implements a deliberately boring, verifiable path.

### 11.1 Download

- URL: the pinned ViGEmBus 1.22.0 release asset.
- SHA-256: `89220A7865076B342892F98865F3499FB7C4CFD673159E89D352C360FD014C6A` (from the Microsoft WinGet manifest).
- WinINet with no cache, no cookies, no UI, and reload.
- Requires HTTP 200.
- Content length is optional; the hard cap is 16 MiB.
- Reads 32 KiB chunks and reports byte-based download percentages.

### 11.2 Verify and stage

1. `BCryptHash(BCRYPT_SHA256_ALG_HANDLE, ...)` hashes the in-memory bytes.
2. The hash must match the pinned value.
3. A random 128-bit nonce names a staging directory under `%TEMP%`: `dsdows-<32 hex>`.
4. The installer is written there and reopened with `FILE_SHARE_READ` only, denying writes and deletion.
5. The file is read back and hashed again.
6. Only then is it executed.

### 11.3 Elevate

- `CoInitializeEx(COINIT_APARTMENTTHREADED)`.
- `ShellExecuteExW` with `lpVerb = "runas"`, `SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI`.
- Parameters: `/exenoui /qn /norestart`.
- The process handle is owned and waited on.
- Exit code `0` → `Checking`; `3010` or `1641` → `Restart`; anything else → failure.
- The staging directory is removed by `Drop`, even on failure.

The app itself never runs elevated. Only the verified installer is elevated, and only after the hash check.

---

## 12. Persistence and OS integration

| Item | Location | Format |
| :--- | :--- | :--- |
| Light bar | `%LOCALAPPDATA%\dsdows-light.txt` | `#RRGGBB` |
| Auto-off | `%LOCALAPPDATA%\dsdows-minutes.txt` | Decimal `0–9999` |
| Log | `%TEMP%\dsdows.log` | Append-only text lines |
| Run at login | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `dsdows` | `"<exe>" --tray` |
| Driver detection | `HKLM\SYSTEM\CurrentControlSet\Services\ViGEmBus\ImagePath` | Read-only query |
| Single instance | `Local\dsdows.bridge.96e42b22` | Named mutex |

Defaults: light bar `#0080FF`, auto-off 5 minutes. The Run command is rejected if it would exceed 260 characters, which prevents a silently broken login entry after moving the exe.

---

## 13. Safety, security, and failure boundaries

### 13.1 Memory safety

- `pad` forbids `unsafe`.
- The bridge uses `windows-sys` for raw FFI. `unsafe` blocks are small and documented:
  - overlapped I/O (`io.rs`),
  - HID feature/report calls (`hid.rs`),
  - ViGEm IOCTLs (`bus.rs`),
  - GDI+ object lifecycle (`design/paint.rs`),
  - shell/registry/COM calls (`setup`, `tray`, `login`, `radio`).
- Owned handles use `OwnedHandle`, `Rc`, and `Drop` to avoid leaks and double-closes.
- Buffers handed to the kernel are stable `Rc<UnsafeCell<...>>` allocations held until completion.

### 13.2 Security posture

- No bundled driver.
- The installer is downloaded only on explicit user action.
- The download is pinned by SHA-256 and re-verified on disk.
- Only the verified installer is elevated.
- The normal app runs as the current user.
- Bluetooth disconnect never removes pairing.
- No telemetry, no analytics, no auto-update.
- `--dump` logs input reports; review the log before sharing. Pairing report bytes are not logged.

### 13.3 Failure boundaries

- Forced process termination can leave the virtual pad or controller output in its last state.
- An unresponsive kernel driver can block a write; the UI may briefly stall because the I/O is on the UI thread.
- Serial 1 is reserved by convention. If another client occupies it, attach can fail; dsdows does not forcibly remove existing pads.
- ViGEmBus 1.22.0 is retired. It still works, but newer Windows or driver changes may eventually break it.
- The physical DualSense remains visible; games may see two pads.

---

## 14. Performance and size

The release profile is intentionally size-oriented:

```toml
[profile.release]
lto = true
codegen-units = 1
strip = true
opt-level = "s"
```

Observed numbers:

| Metric | Value | Context |
| :--- | :--- | :--- |
| Exe size | 428,032 bytes | Current build artifact |
| Task Manager memory | 2.1 MB | Screenshot in `docs/screenshots/ramusage.png` |
| Older smoke run, visible UI | 22.8 MB peak working set, 4.0 MB private bytes | 30-second Bluetooth session, five samples after warm-up |
| Older smoke run, CPU | 0.53 s over 20.08 s (2.65% of one logical processor) | Includes UI inspection and controller traffic |

Task Manager's "Memory" column can show a different counter than peak working set, and an open flyout with GDI+ surfaces costs more than a hidden tray process. The 2.1 MB screenshot and the 22.8 MB peak are not contradictory; they measure different states and counters.

Why it stays small:

- no web view, runtime, or package manager,
- no per-frame timer; the UI redraws on state changes,
- identical XUSB reports are skipped,
- fixed 1024-byte I/O buffers per request,
- one 16×16 icon generated at runtime,
- `opt-level = "s"`, LTO, one codegen unit, stripped symbols.

---

## 15. Testing strategy

### Unit tests (`pad`)

- Bluetooth pairing address CRC and ID validation.
- Stick scaling and inversion, including every input value.
- Hat, face, shoulder, stick-click, Create/Options, and PS mappings.
- USB/Bluetooth framing, length, ID, CRC, and hat rejection.
- Output report offsets, CRC, player masks, and startup-animation bytes.
- Battery decode and activity thresholds.
- Idle timer gating and persistence.
- Retry budget and backoff.

### Unit tests (`bridge`, non-interactive)

- Hex/HSV round-trip.
- Battery icon segments.
- Flyout placement on bottom/top taskbars, corners, and secondary monitors.
- Minute parsing bounds.
- Tray click state machine.
- Installer hash rejection.
- Single-instance mutex behavior.

### Ignored hardware/interactive tests

Run only with a real controller and an interactive desktop:

- `light_bar_write` — opens the controller and writes two RGB reports.
- `installed_driver` — asserts ViGEmBus is present.
- `shell_flyout` — creates a temporary notification icon and exercises open/hide/focus-loss.
- `color_picker` — opens the picker and drives the hex field and palette.
- `welcome_screen` — exercises the setup view without launching the installer.
- `verify_release` — downloads the pinned ViGEmBus installer and verifies its SHA-256 without executing it.

### CLI diagnostics

- `dsdows.exe --smoke` — 30-second end-to-end run.
- `dsdows.exe --dump` — hidden capture, up to 250 samples per connection, 60-second cap.
- `dsdows.exe --exit` — stop the resident instance.

See [Troubleshooting](TROUBLESHOOTING.md) for the log format and hardware checklist.

---

## 16. Limitations and non-goals

- One DualSense per process. No multi-pad support.
- DualSense and DualSense Edge only. No DualShock 4, no Xbox controllers as input.
- No adaptive-trigger effects, gyro, touchpad mapping, controller speaker, or haptic audio.
- Light bar is a solid RGB color; no per-zone or animated effects.
- No automatic Bluetooth pairing. Pair in Windows settings first.
- Auto-off applies only to a discharging Bluetooth pad with no input or rumble.
- The virtual pad is an Xbox 360 controller, so Guide may be reserved by XInput.
- No code signing, auto-update, crash reporter, or telemetry.
- No bundled ViGEmBus installer; the app downloads the pinned official release on demand.

---

## 17. Where to read next

- [Wire Protocol](PROTOCOL.md) — byte offsets, CRCs, IOCTL packets, output report fields.
- [Building & CI](BUILDING.md) — MSVC, ARM64, WSL2/LLVM-MinGW, tests, GitHub Actions.
- [Troubleshooting](TROUBLESHOOTING.md) — logs, driver issues, double input, Bluetooth quirks.
- [Design Notes](../DESIGN.md) — original design rationale and hardware evidence.
