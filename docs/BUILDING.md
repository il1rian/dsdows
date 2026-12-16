# Building & CI

> How to build dsdows for x64 and ARM64, run the tests, and let GitHub Actions produce release artifacts on every push.

**Read next:** [Architecture](ARCHITECTURE.md) · [Wire Protocol](PROTOCOL.md) · [Troubleshooting](TROUBLESHOOTING.md)

---

## 1. Requirements

- Rust stable with edition 2024 support (Rust 1.85 or newer; the original build used 1.100.1).
- Visual Studio Build Tools with the **Desktop development with C++** workload and a Windows SDK.
- `rc.exe` and `link.exe` on `PATH`. The easiest way is a **Developer PowerShell for VS**, or the `ilammy/msvc-dev-cmd` action in CI.
- For ARM64 cross-builds: the MSVC ARM64 build tools (`VC.Tools.ARM64`) and Rust target `aarch64-pc-windows-msvc`.

No external libraries, no vcpkg, no cmake, no Node. The only Rust dependency is `windows-sys`, which pulls in `windows-link`.

---

## 2. Native Windows build (x64)

From a Developer PowerShell:

```powershell
rustup default stable
cargo build --locked --release -p dsdows --target x86_64-pc-windows-msvc
```

The exe is at:

```text
target\x86_64-pc-windows-msvc\release\dsdows.exe
```

If your host is already x64 Windows, this also works:

```powershell
cargo build --locked --release -p dsdows
# target\release\dsdows.exe
```

### What `build.rs` does

`bridge/build.rs` calls the resource compiler to embed:

- the application manifest (`app.manifest`),
- the multi-size icon (`dsdows.ico`),
- dialog resources `101` and `102` (`window.rc`).

For `*-pc-windows-msvc` targets it runs `rc.exe /fo window.res window.rc`. For non-MSVC Windows targets it runs `x86_64-w64-mingw32-windres`. If you see a resource-compiler error, your developer environment is not initialized.

---

## 3. Native or cross build for ARM64

```powershell
rustup target add aarch64-pc-windows-msvc
```

Then, from an **x64-hosted** Developer Command Prompt configured for ARM64:

```bat
call "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvarsall.bat" amd64_arm64
cargo build --locked --release -p dsdows --target aarch64-pc-windows-msvc
```

Or from a Developer PowerShell:

```powershell
cmd /c "`"$env:VSINSTALLDIR\VC\Auxiliary\Build\vcvarsall.bat`" amd64_arm64 && cargo build --locked --release -p dsdows --target aarch64-pc-windows-msvc"
```

Output:

```text
target\aarch64-pc-windows-msvc\release\dsdows.exe
```

On a native ARM64 Windows machine with the ARM64 toolchain installed, use `arch=arm64` instead. The resource compiler is host-tool architecture-neutral; the important part is that `link.exe` and the ARM64 libraries come from the ARM64 toolchain.

---

## 4. Build from Ubuntu in WSL2 with LLVM-MinGW

The original cross-build used a WSL2 checkout under `/mnt/c`, stable rustup with Clippy and rustfmt, and the x86_64 Ubuntu UCRT archive from [LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw/releases/tag/20251216) extracted into `~/.local/llvm-mingw` with the top directory stripped.

```sh
source ~/.cargo/env
export PATH="$HOME/.local/llvm-mingw/bin:$PATH"
export CARGO_TARGET_DIR="$HOME/dsdows-target"

target=x86_64-pc-windows-gnullvm
rustup target add "$target"

cargo fmt --all --check
cargo test -p pad
cargo test -p dsdows --target "$target"

cargo build --locked --release -p dsdows --target "$target"
cp "$CARGO_TARGET_DIR/$target/release/dsdows.exe" .
./dsdows.exe --smoke
```

`--smoke` launches the 30-second bridge (the flyout may open). Close any resident instance first with `dsdows.exe --exit`. If ViGEmBus is not installed, the smoke run stays on the setup view and exits at the deadline.

Notes:

- The `pad` crate is pure Rust and can be tested on the host.
- `dsdows` tests must target Windows because the crate calls Win32 APIs.
- The resource compiler for this target is `x86_64-w64-mingw32-windres`, provided by LLVM-MinGW's bin directory.
- `CARGO_TARGET_DIR` keeps the Windows target artifacts out of the `/mnt/c` checkout when desired.

### Optional interactive tests

These are `#[ignore]` and need a real Windows desktop; some need a real DualSense:

```sh
cargo test -p dsdows --target "$target" shell_flyout -- --ignored --nocapture
cargo test -p dsdows --target "$target" color_picker -- --ignored
cargo test -p dsdows --target "$target" welcome_screen -- --ignored
cargo test -p dsdows --target "$target" light_bar_write -- --ignored --nocapture
cargo test -p dsdows --target "$target" installed_driver -- --ignored
cargo test -p dsdows --target "$target" verify_release -- --ignored --nocapture
```

---

## 5. Tests and checks

### Fast checks

```sh
cargo fmt --all --check
cargo test -p pad
cargo test -p dsdows --target x86_64-pc-windows-msvc
```

### Clippy

```sh
cargo clippy -p pad -- -D warnings -D clippy::pedantic
cargo clippy --workspace --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```

### What the unit tests cover

`pad`:

- Bluetooth pairing address validation and CRC.
- Stick scaling and inversion for every input value.
- Hat, face buttons, shoulders, stick clicks, Create/Options, PS.
- USB/Bluetooth framing, lengths, IDs, CRC, invalid hat.
- Output report offsets, player masks, rumble gain, startup-animation bytes, CRC.
- Battery decode and activity thresholds.
- Idle timer gating and persistence.
- Retry budget and backoff.

`dsdows` (non-ignored):

- Hex/HSV round-trip.
- Battery icon segment count.
- Flyout placement on taskbars, corners, secondary monitors.
- Timeout parsing bounds.
- Tray click state machine.
- Installer hash rejection.
- Single-instance mutex behavior.

### Diagnostic flags

| Flag | Use |
| :--- | :--- |
| `--smoke` | 30-second end-to-end run; the flyout may open. |
| `--dump` | Hidden capture to `%TEMP%\dsdows.log`, max 250 reports per connection, 60-second cap. |
| `--exit` | Stop the resident instance. |
| `--tray` | Start hidden in the notification area. |

---

## 6. GitHub Actions

The workflow is [`.github/workflows/build.yml`](../.github/workflows/build.yml).

### Triggers

- Any push (branches and tags).
- Pull requests to `main`.
- Manual `workflow_dispatch`.

### Jobs

| Job | Runner | What it does |
| :--- | :--- | :--- |
| `test` | `windows-latest` | Runs `cargo test --locked -p pad`. |
| `build` (matrix: x64, arm64) | `windows-latest` | Configures MSVC, installs the Rust target, builds a release exe, uploads an artifact. |
| `release` | `ubuntu-latest` | On `v*` tags only: downloads both artifacts, generates `SHA256SUMS.txt`, and creates a GitHub Release with both exes and checksums. |

The build matrix uses `ilammy/msvc-dev-cmd`:

- x64: `arch: amd64`, target `x86_64-pc-windows-msvc`, artifact `dsdows.exe`.
- arm64: `arch: amd64_arm64`, target `aarch64-pc-windows-msvc`, artifact `dsdows-arm64.exe`.

`Swatinem/rust-cache` caches Cargo artifacts per target. `--locked` ensures CI uses the checked-in `Cargo.lock`.

### Releasing

```sh
git tag v0.1.0
git push origin v0.1.0
```

The workflow builds both architectures and attaches them to a GitHub Release with generated notes. The release job has `contents: write` permission; the build and test jobs are read-only.

### Signing

The workflow does **not** code-sign the exe. Windows SmartScreen may warn on first launch. To sign, add a `signtool` step with your certificate secret before the upload step; keep the certificate out of the repository.

---

## 7. Build troubleshooting

| Symptom | Fix |
| :--- | :--- |
| `rc.exe` not found | Run from a Developer PowerShell/Command Prompt or use `ilammy/msvc-dev-cmd`. Verify the Windows SDK is installed. |
| `link.exe` not found | MSVC toolchain is not on `PATH`. Initialize the developer environment. |
| `x86_64-w64-mingw32-windres` not found | Add LLVM-MinGW's `bin` directory to `PATH` for the `gnullvm` build. |
| ARM64 linker errors | Use `vcvarsall.bat amd64_arm64` (or `VsDevCmd.bat -arch=arm64 -host_arch=amd64`) and install the ARM64 MSVC tools. |
| `cargo test -p dsdows` fails on Linux | It is a Windows crate. Test with a Windows target or on Windows. |
| `--smoke` hangs or exits on setup | ViGEmBus is missing or inactive. Install/restart the driver, or use `--dump` which skips ViGEm. |
| `--smoke` fails with "Cannot activate tray flyout" | Run it on an interactive desktop, not a headless service session. |
| Release exe is huge | Check you are building `--release` with the workspace profile (`lto`, `strip`, `opt-level = "s"`). |

---

## 8. Release profile

The workspace root sets:

```toml
[profile.release]
lto = true
codegen-units = 1
strip = true
opt-level = "s"
```

This is why the exe is around 428 KB instead of several megabytes. Build times are slightly longer; runtime size is much smaller.

---

## 9. Related documents

- [Architecture](ARCHITECTURE.md)
- [Wire Protocol](PROTOCOL.md)
- [Troubleshooting](TROUBLESHOOTING.md)
- [Design Notes](../DESIGN.md)
