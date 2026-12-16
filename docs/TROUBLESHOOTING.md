# Troubleshooting

> Fast fixes for the usual Windows, ViGEmBus, Bluetooth, and double-input suspects.

**Read next:** [Architecture](ARCHITECTURE.md) · [Wire Protocol](PROTOCOL.md) · [Building & CI](BUILDING.md)

---

## First checks

1. **Is the app running?** Look for the battery icon in the notification area. If it is hidden, click the `^` overflow arrow.
2. **Is the bridge active?** Open the flyout. **Xbox 360 bridge** should show **ACTIVE** and the status should say **Connected**.
3. **Is the controller connected?** Try USB first, then Bluetooth. A charge-only USB cable will not enumerate data.
4. **Are other translators closed?** DS4Windows, DSX, reWASD, Steam Input, and similar tools can fight over the same controller.
5. **Check the log:** `%TEMP%\dsdows.log`.

---

## "ViGEmBus required" / Install driver

**Symptom:** The welcome view says "Install the ViGEmBus driver to continue."

1. Click **Install driver**.
2. Approve the Windows UAC prompt. Only the verified installer is elevated.
3. Wait for "Verifying download", "Waiting for Windows approval", "Installing ViGEmBus", and "Checking driver".
4. If Windows asks for a restart, restart and launch dsdows again.

**If it fails:**

- Read `%TEMP%\dsdows.log` for the HTTP status, SHA-256 mismatch, or installer exit code.
- Check that the network allows GitHub release downloads.
- Retry from the setup view. A cancelled or failed install can be retried without reinstalling dsdows.
- If the driver installs but the interface is still missing, the setup view asks you to restart Windows. Do that; a driver service can be registered but not yet started.

> [!NOTE]
> ViGEmBus 1.22.0 is retired upstream, but it is still the pinned official release used by dsdows. The installer is downloaded from the official ViGEmBus GitHub release and verified against the Microsoft WinGet manifest hash.

---

## The controller is not detected

**Symptom:** The flyout says "Waiting for DualSense" or "Disconnected".

1. **USB:** Try a different cable and port. The controller must expose HID data, not just charge.
2. **Bluetooth:** Pair the DualSense in Windows Settings → Bluetooth & devices → Add device. Then press the PS button to reconnect.
3. **Close other tools** that open the controller exclusively: DS4Windows, DSX, reWASD, Steam Input, game launchers with controller overlays.
4. **Check Windows itself:** Run `joy.cpl` and confirm the DualSense appears. If Windows does not see it, dsdows cannot either.
5. **Run a capture:**

   ```powershell
   .\dsdows.exe --exit
   .\dsdows.exe --dump
   ```

   Move sticks and press buttons for ten seconds. The capture exits after 250 sampled reports or 60 seconds and appends to `%TEMP%\dsdows.log`. Review the log before sharing it.

Only **DualSense** (`PID 0x0CE6`) and **DualSense Edge** (`PID 0x0DF2`) are supported. DualShock 4 is not.

---

## The game sees two controllers / double input

The physical DualSense stays visible to Windows; dsdows adds a separate virtual Xbox 360 controller. That is by design.

- In Steam, disable **Steam Input** for the game or set it to "Never".
- Close DS4Windows, DSX, reWASD, and any other mapper.
- In the game's controller settings, select the **Xbox 360** / **XInput** device.
- In some games, unplugging the physical pad's other mappings or disabling its HID entry is unnecessary if the game lets you choose the XInput device.

If you use multiple physical pads, disconnect the extras while testing. dsdows handles one DualSense.

---

## Rumble or light bar does not work

**Rumble:**

- Test with a game that uses XInput vibration.
- ViGEm feedback is translated to the large and small motors at 75% gain.
- Adaptive trigger resistance and controller haptic audio are not implemented.

**Light bar:**

1. Open the flyout and click the color swatch.
2. Drag the hue strip or the saturation/value plane, or type six hex digits (`RRGGBB` or `#RRGGBB`).
3. Press **Apply**.
4. The color is saved to `%LOCALAPPDATA%\dsdows-light.txt` and sent again on reconnect.
5. `#000000` turns the light bar off.

If the color applies in the UI but not on the controller, check the log for `light bar:` errors. The first Bluetooth output also fades the controller's startup animation.

---

## Auto-off does not trigger

Auto-off is deliberately conservative. It only counts time while **all** of these are true:

- the link is **Bluetooth** (USB never auto-offs),
- the battery is **discharging** (charging and full inhibit it),
- the battery state is known (unknown inhibits it),
- no buttons or triggers are active,
- sticks are within 20 counts of center,
- no rumble motor is running,
- the timeout is not `0`.

The timer resets after any input, rumble, invalid report, wake, or reconnect. A game that leaves rumble on can prevent auto-off indefinitely. Set the timeout to `0` to disable auto-off completely.

The setting is stored in `%LOCALAPPDATA%\dsdows-minutes.txt` as a decimal integer `0–9999`.

---

## Bluetooth disconnect button does not appear

The blue Bluetooth button is only shown while a **Bluetooth** controller is connected and the bridge is active. It is hidden on USB.

When clicked, dsdows validates the pairing report, finds the connected radio, and sends `IOCTL_BTH_DISCONNECT_DEVICE`. It **does not** unpair the controller. Press the PS button to reconnect.

If it fails, the session stays alive and the log records the reason. A stale pairing record is not removed automatically.

---

## Run at login did not survive moving the exe

The Run entry is `"<absolute path to dsdows.exe>" --tray`. Moving or renaming the exe breaks it.

1. Open the flyout.
2. Turn **Run at login** off, then on again. This rewrites the path.
3. If the path is longer than 260 characters, the app refuses to write the entry and logs the error. Move the exe to a shorter path.

---

## The app launches but no flyout appears

- A second launch does not start a new process; it asks the resident instance to open its flyout.
- If the flyout is already open, clicking the tray icon hides it.
- The flyout hides on focus loss, `Esc`, or when the display/work area changes.
- Try `dsdows.exe --exit` and launch again.
- On a multi-monitor setup, the flyout opens next to the tray icon on the monitor that owns it. If the icon rectangle is unavailable, it falls back to the cursor position.

---

## SmartScreen / antivirus warning

dsdows is not code-signed. Windows SmartScreen may show "Windows protected your PC".

- Click **More info → Run anyway**, or build from source.
- Do not disable SmartScreen globally.
- The app's only network request is the optional ViGEmBus download.

---

## High memory or CPU

Idle memory is roughly 2 MB in Task Manager (see `docs/screenshots/ramusage.png`). A visible flyout with GDI+ surfaces uses more; the older visible-UI smoke measurement peaked at 22.8 MB working set and 4.0 MB private bytes.

- Close the flyout to release redraw surfaces.
- Make sure only one dsdows process is running (single-instance mutex should enforce this).
- Check `%TEMP%\dsdows.log` for repeated errors or a connect/disconnect loop.
- A controller that keeps disconnecting may cause repeated HID discovery. Try USB to isolate the Bluetooth link.

---

## `--dump` capture

`--dump` is the best diagnostic tool:

```powershell
.\dsdows.exe --exit
.\dsdows.exe --dump
```

- Hidden launch, no ViGEm virtual pad.
- Logs the transport and report sizes.
- Samples up to 250 reports per connection, every 40 ms.
- Exits after capture or 60 seconds.
- Appends to `%TEMP%\dsdows.log`.

The log contains raw input report bytes in dump mode. It does **not** contain pairing report bytes; only the validation result is logged. Review the log before sharing it.

---

## `--smoke` test

```powershell
.\dsdows.exe --exit
.\dsdows.exe --smoke
```

Runs for 30 seconds. With ViGEmBus present and a controller connected, it should attach the virtual pad and process input. Without ViGEmBus, it stays on the setup view and exits at the deadline. It requires an interactive desktop.

---

## Bluetooth pairing and reconnection

- Pair once in Windows Settings. dsdows does not pair controllers.
- After the blue disconnect button or auto-off, press the PS button to reconnect.
- If the controller does not reconnect, remove the device in Windows Settings and pair again.
- dsdows never removes pairing records itself.

---

## ARM64 notes

- Use `dsdows-arm64.exe` on Windows on ARM.
- The x64 exe may run under emulation, but the native ARM64 build is the supported path.
- The ViGEmBus 1.22.0 installer includes ARM64 support.
- If you build locally on ARM64, install the ARM64 MSVC tools and use the `aarch64-pc-windows-msvc` target. See [Building & CI](BUILDING.md).

---

## Still stuck?

Collect:

1. Windows version and architecture (Settings → System → About).
2. Connection type: USB or Bluetooth.
3. Controller model: DualSense or DualSense Edge.
4. `%TEMP%\dsdows.log` (remove the `--dump` report lines if you do not want to share input data).
5. What you tried, and whether `joy.cpl` sees the controller.
