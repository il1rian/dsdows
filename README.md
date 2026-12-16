# dsdows

Native Windows x64 utility for one DualSense.

1. Launch `dsdows.exe` as your normal user. If ViGEmBus is missing, select **Install driver** and approve Windows UAC. The button displays download and setup progress. The app requests quiet installation without an automatic restart. If prompted, restart Windows. [ViGEmBus 1.22.0](https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0) is retired. No ViGEmClient DLL is needed.
2. With the driver running, the app goes directly to controller settings. Running it again requests the existing flyout. Duplicate `--tray` launches exit quietly. Connect by USB or pair in Windows Bluetooth settings. The window shows the link, virtual controller status, battery estimate and charging state.
3. Left-click the battery in the Windows notification area to toggle the settings flyout. It opens above the icon without a taskbar or Alt+Tab entry. Click outside, press Escape or use the down arrow to dismiss it while the bridge keeps running. Right-click the tray battery for shortcuts.

The blue Bluetooth button disconnects a wireless controller without unpairing it. The red power button exits dsdows. Turning off **Xbox 360 bridge** removes the virtual pad until you turn it back on.

Click the square beside **Light bar**. Drag the hue strip and color field, or enter six hexadecimal RGB digits, then click **Apply**. Escape cancels. The swatch shows the saved setting, including while disconnected. Blue (`#0080FF`) is the default. Use `#000000` for off. The selection is stored in `%LOCALAPPDATA%\dsdows-light.txt` and sent on reconnect.

The landscape tray battery shows one bar for 1–33%, two for 34–66% and three for 67–100%. A gray empty outline means no reading. Bars are white, amber at 15% or below and green while charging. Hover for the numerical estimate. The dark window is slightly transparent. Use `--tray` to start hidden. New Run at login entries use this option.

The physical pad stays visible. Disable other controller translation while testing. Cross/Circle/Square/Triangle map to A/B/X/Y. Create/Options map to Back/Start, PS to Guide. Sticks, clicks, hat, shoulders and analog triggers map directly.

Auto-off defaults to five minutes. Enter 0 to disable or 1–9999 whole minutes. Press Enter or leave the field to apply, or use the minus and plus buttons. It applies only to a discharging Bluetooth pad with no active motors or meaningful input. USB power-off is disabled. Timeout persists in `%LOCALAPPDATA%\dsdows-minutes.txt`. Run at login toggles the current user's Run value named `dsdows`. Turn it off before moving or deleting the executable.

## Build from Ubuntu in WSL2

Use a checkout under /mnt/c, stable [rustup](https://rustup.rs/) with Clippy and rustfmt, and the x86_64 Ubuntu UCRT archive from [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw/releases/tag/20251216) extracted into ~/.local/llvm-mingw with its top directory stripped. The build here used Rust 1.100.1 and LLVM-MinGW 20251216. No sudo needed.

```sh
source ~/.cargo/env
export PATH="$HOME/.local/llvm-mingw/bin:$PATH"
export CARGO_TARGET_DIR="$HOME/dsdows-target"
target=x86_64-pc-windows-gnullvm
rustup target add "$target"
cargo fmt --all --check
cargo test -p pad
cargo test -p dsdows --target "$target"
# Optional interactive Windows test with a temporary notification icon
cargo test -p dsdows --target "$target" shell_flyout -- --ignored --nocapture
cargo test -p dsdows --target "$target" color_picker -- --ignored
cargo test -p dsdows --target "$target" welcome_screen -- --ignored
cargo clippy -p pad -- -D warnings -D clippy::pedantic
cargo clippy --workspace --all-targets --target "$target" -- -D warnings
cargo build --locked --release -p dsdows --target "$target" --bins --examples
cp "$CARGO_TARGET_DIR/$target/release/dsdows.exe" .
cp "$CARGO_TARGET_DIR/$target/release/examples/xinput.exe" .
./dsdows.exe --smoke
```

Exit the running bridge first with its red button or `dsdows.exe --exit`. The timed run exits after 30 seconds. In PowerShell run `.\measure.ps1 | Format-Table` from the checkout with dsdows closed to measure it. Use `.\measure.ps1 -Tray | Format-Table` for a hidden launch. Repeat once disconnected and once connected and idle.

## Check on hardware

* Close other bridges and disconnect other XInput pads. Start dsdows with the controller unplugged. Connect USB and check `joy.cpl` for one added Xbox 360 controller. Stop should remove it. Start should restore it.
* Run `.\xinput.exe 0` from PowerShell with only the intended Xbox pad present. It pulses the large then small motor, then displays changes for 15 seconds. Slot numbers are zero-based. Check the center player light for slot 0, stick centers near zero, extremes -32768 and 32767, positive Y up, both triggers separately and together from 0 to 255, all eight hat positions and buttons. Standard XInput may reserve Guide.
* Repeat over Bluetooth. Check battery status on and off a charger. Set one minute, move a stick at 45 seconds, then leave idle. Expect disconnect about a minute after release. Confirm USB and charging stay connected. Test manual power-off and reconnect with PS without pairing again. Sleep and wake Windows, unplug during play, reconnect and Exit. Check for stale pads after each change.
* For input diagnosis, Exit first, then run `.\dsdows.exe --dump`. Move sticks and press buttons for ten seconds. Capture skips ViGEm and appends up to 250 sampled reports per connection to `%TEMP%\dsdows.log`, exiting after capture or 60 seconds. Review before sharing. Send the new lines with transport, controller model, firmware and actions. The same log contains normal errors. No pairing report bytes are logged.

See [DESIGN.md](DESIGN.md) for protocol sources, assumptions and limits.
