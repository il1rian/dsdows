//! Standalone diagnostic, intentionally samples XInput for a short time.
use std::{
    io::{Error, Result},
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::Input::XboxController::*;

fn check(code: u32) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::from_raw_os_error(code.cast_signed()))
    }
}

fn motors(slot: u32, left: u16, right: u16) -> Result<()> {
    let speeds = XINPUT_VIBRATION {
        wLeftMotorSpeed: left,
        wRightMotorSpeed: right,
    };
    // SAFETY: the caller has selected one of the four slots. XInput copies both speeds.
    check(unsafe { XInputSetState(slot, &speeds) })
}

fn main() -> Result<()> {
    let slot = std::env::args()
        .nth(1)
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n < 4)
        .ok_or_else(|| {
            Error::other("usage: xinput.exe SLOT (0-3). Pulses both motors in sequence.")
        })?;
    for (name, left, right) in [("large", 42000, 0), ("small", 0, 42000)] {
        println!("Slot {slot}, {name} motor");
        motors(slot, left, right)?;
        sleep(Duration::from_millis(650));
        motors(slot, 0, 0)?;
        sleep(Duration::from_millis(350));
    }
    println!("Move sticks, squeeze triggers, press buttons (15 seconds)");
    let start = Instant::now();
    let mut last = None;
    while start.elapsed() < Duration::from_secs(15) {
        let mut state = XINPUT_STATE::default();
        // SAFETY: pointer addresses one initialized, writable XINPUT_STATE.
        check(unsafe { XInputGetState(slot, &mut state) })?;
        if last != Some(state.dwPacketNumber) {
            let p = state.Gamepad;
            println!(
                "buttons {:04x} | LT {} RT {} | L {},{} R {},{}",
                p.wButtons,
                p.bLeftTrigger,
                p.bRightTrigger,
                p.sThumbLX,
                p.sThumbLY,
                p.sThumbRX,
                p.sThumbRY
            );
            last = Some(state.dwPacketNumber);
        }
        sleep(Duration::from_millis(50));
    }
    Ok(())
}
