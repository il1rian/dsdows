#![windows_subsystem = "windows"]
mod bus;
mod color;
mod design;
mod hid;
mod icon;
mod io;
mod login;
mod radio;
mod setup;
mod tray;

fn warn(msg: impl std::fmt::Display) {
    use std::io::Write;
    let path = std::env::temp_dir().join("dsdows.log");
    if let Err(e) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| writeln!(f, "{msg}"))
    {
        eprintln!("{e}: {msg}")
    }
}

use pad::{Battery, Feedback, Idle, Link};
use std::{
    fs,
    io::{Error, Result},
    path::PathBuf,
    time::{Duration, Instant},
};
use tray::*;
use windows_sys::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};

struct Session {
    xbox: Option<bus::Xbox>,
    sony: hid::Sony,
    feedback: Feedback,
    battery: Option<Battery>,
    idle: Idle,
    invalid: u32,
    dump: usize,
    sample_at: Duration,
    origin: Instant,
}

impl Session {
    fn connect(dump: bool, rgb: color::Rgb) -> Result<Option<Self>> {
        let Some(mut sony) = hid::Sony::find(dump)? else {
            return Ok(None);
        };
        let xbox = if dump {
            warn(format!(
                "capture {:?} input/output/feature {:?}",
                sony.link,
                sony.sizes()
            ));
            if sony.link == Link::Bluetooth {
                match sony.pairing() {
                    Ok(data) => warn(format!(
                        "pairing validation {:?}",
                        pad::address(&data).map(|_| ())
                    )),
                    Err(e) => warn(format!("pairing read: {e}")),
                }
            }
            None
        } else {
            match bus::Xbox::attach() {
                Ok(x) => Some(x),
                Err(e) => {
                    warn(format!("ViGEm attach: {e}"));
                    None
                }
            }
        };
        sony.rgb = rgb;
        if !dump && let Err(e) = sony.send(Feedback::default()) {
            warn(format!("initial light bar: {e}"))
        }
        Ok(Some(Self {
            xbox,
            sony,
            feedback: Feedback::default(),
            battery: None,
            idle: Idle::default(),
            invalid: 0,
            dump: if dump { 250 } else { 0 },
            sample_at: Duration::ZERO,
            origin: Instant::now(),
        }))
    }

    fn mode(&self) -> &'static str {
        if self.xbox.is_some() {
            "Virtual controller active"
        } else if self.dump > 0 {
            "Capturing input"
        } else {
            "ViGEm unavailable"
        }
    }

    fn status(&self) -> String {
        let mode = self.mode();
        let link = design::transport(self.sony.link);
        format!("{link} / {mode}")
    }

    fn menu_status(&self) -> String {
        let state = match self.battery {
            Some(Battery::Charging(n)) => format!("~{n}% charging"),
            Some(Battery::Discharging(n)) => format!("~{n}% discharging"),
            Some(Battery::Full) => "100% full".into(),
            Some(Battery::Unknown(b)) => format!("battery unknown ({b:02x})"),
            None => "waiting for data".into(),
        };
        format!("{} / {state}", self.status())
    }

    fn turn(&mut self, minutes: u32, ms: u32) -> Result<bool> {
        let mut handles: [HANDLE; 2] = [self.sony.event(); 2];
        let count = if let Some(x) = &self.xbox {
            handles[0] = x.event();
            2
        } else {
            1
        };
        let event = wait(&handles[..count], ms)?;
        if event == WAIT_TIMEOUT || event == count as u32 {
            return Ok(false);
        }
        if event == 0
            && let Some(x) = &mut self.xbox
        {
            let fb = x.feedback()?;
            if fb != self.feedback {
                self.sony.send(fb)?;
                self.feedback = fb;
                if fb.running() {
                    self.idle = Idle::default()
                }
            }
            return Ok(false);
        }
        let data = self.sony.read.finish()?;
        let input = pad::parse(self.sony.link, data);
        if self.dump > 0 && self.origin.elapsed() >= self.sample_at {
            self.sample_at = self.origin.elapsed() + Duration::from_millis(40);
            warn(format!("{:02x?} {input:?}", data));
            self.dump -= 1;
        }
        self.sony.next()?;
        match input {
            Ok(input) => {
                self.invalid = 0;
                self.battery = Some(input.battery);
                if let Some(x) = &mut self.xbox {
                    x.send(input.xbox)?;
                    return Ok(self.idle.due(
                        self.origin.elapsed(),
                        minutes,
                        self.sony.link,
                        input,
                        self.feedback.running(),
                    ));
                }
            }
            Err(e) => {
                self.idle = Idle::default();
                self.invalid += 1;
                if self.invalid == 1 {
                    warn(format!("invalid input: {e:?}"))
                }
                if self.invalid == 8
                    && let Some(x) = &mut self.xbox
                {
                    x.send([0; 12])?
                }
                if self.invalid == 250 && self.dump == 0 {
                    return Err(Error::other("no valid extended reports"));
                }
            }
        }
        Ok(false)
    }
}

fn settings(name: &str) -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("LOCALAPPDATA").ok_or_else(|| Error::other("LOCALAPPDATA missing"))?,
    )
    .join(name))
}

fn load() -> Result<u32> {
    match fs::read_to_string(settings("dsdows-minutes.txt")?) {
        Ok(s) => parse_minutes(s.trim()).ok_or_else(|| Error::other("invalid inactivity setting")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(5),
        Err(e) => Err(e),
    }
}

fn run() -> Result<()> {
    let dump = std::env::args_os().any(|s| s == "--dump");
    let smoke = std::env::args_os().any(|s| s == "--smoke");
    let deadline =
        (smoke || dump).then(|| Instant::now() + Duration::from_secs(if smoke { 30 } else { 60 }));
    let hidden = std::env::args_os().any(|s| s == "--tray") || dump;
    let exit = std::env::args_os().any(|s| s == "--exit");
    let Some(_instance) = instance::start(hidden || smoke, exit)? else {
        return Ok(());
    };
    let mut tray = Tray::new()?;
    if !dump && !setup::ready(&mut tray, hidden)? {
        return Ok(());
    }
    const LIGHT: &str = "dsdows-light.txt";
    match settings(LIGHT).and_then(fs::read_to_string) {
        Ok(text) => {
            if let Some(rgb) = color::parse(text.trim()) {
                tray.rgb = rgb
            } else {
                warn("invalid light bar color")
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => warn(e),
    }
    let mut dirty = true;
    let mut minutes = load().unwrap_or_else(|e| {
        warn(e);
        5
    });
    let mut enabled = true;
    let mut suspended = false;
    let mut session: Option<Session> = None;
    let mut scan = true;
    let mut retries = pad::Recovery::default();
    let mut retry = None;
    let mut status = "Waiting for DualSense".to_owned();
    loop {
        let now = Instant::now();
        if deadline.is_some_and(|d| now >= d) {
            break;
        }
        if retry.is_some_and(|d| now >= d) {
            scan = true;
            retry = None
        }
        let mut off = false;
        while let Some(action) = tray.action()? {
            dirty = true;
            match action {
                EXIT => return Ok(()),
                SUSPEND => {
                    suspended = true;
                    session = None;
                    retry = None;
                }
                RESUME => {
                    suspended = false;
                    session = None;
                    scan = true;
                    retries = pad::Recovery::default();
                }
                SCAN if session.is_none() && retry.is_none() => {
                    // Virtual HID arrivals must not restart a failed attach loop.
                    if retries.exhausted() && hid::Sony::candidates()?.next().is_none() {
                        retries = pad::Recovery::default();
                    }
                    scan = !retries.exhausted();
                }
                TOGGLE => {
                    enabled = !enabled;
                    session = None;
                    scan = enabled;
                    retries = pad::Recovery::default();
                    retry = None;
                }
                MENU => {
                    let label = if enabled {
                        session
                            .as_ref()
                            .map(Session::menu_status)
                            .unwrap_or_else(|| status.clone())
                    } else {
                        "Stopped".into()
                    };
                    let bt = session
                        .as_ref()
                        .is_some_and(|s| s.sony.link == Link::Bluetooth);
                    if let Err(e) = tray.show(&label, enabled, bt, minutes) {
                        warn(e)
                    }
                }
                OFF => {
                    off = session
                        .as_ref()
                        .is_some_and(|s| s.sony.link == Link::Bluetooth)
                }
                SWATCH => tray.picker.toggle(tray.rgb)?,
                APPLY => {
                    if let Some(rgb) = tray.picker.applied() {
                        tray.rgb = rgb;
                        if let Some(s) = &mut session
                            && !dump
                        {
                            s.sony.rgb = rgb;
                            if let Err(e) = s.sony.send(s.feedback) {
                                warn(format!("light bar: {e}"))
                            }
                        }
                        if let Err(e) = settings(LIGHT).and_then(|p| fs::write(p, color::hex(rgb)))
                        {
                            warn(e)
                        }
                    }
                }
                LOGIN => {
                    if let Err(e) = login::toggle() {
                        warn(e)
                    }
                }
                EDIT | MINUS | PLUS | HIDE => {
                    let next = tray.read_timeout(minutes, action);
                    if next != minutes {
                        minutes = next;
                        if let Some(s) = &mut session {
                            s.idle = Idle::default()
                        }
                        if let Err(e) = settings("dsdows-minutes.txt")
                            .and_then(|p| fs::write(p, minutes.to_string()))
                        {
                            warn(e)
                        }
                    }
                    if action == HIDE {
                        tray.hide()
                    }
                }
                _ => (),
            }
        }
        if scan && enabled && !suspended && session.is_none() {
            scan = false;
            dirty = true;
            status = "Waiting for DualSense".into();
            match Session::connect(dump, tray.rgb) {
                Ok(Some(s)) => {
                    session = Some(s);
                    retry = None;
                }
                Ok(None) => retries = pad::Recovery::default(),
                Err(e) => {
                    status = format!("Connection error: {e}");
                    warn(&status);
                    retry = retries.failed().map(|delay| Instant::now() + delay);
                }
            }
        }
        if dirty {
            let detail = if !enabled {
                "Bridge stopped"
            } else if suspended {
                "Suspended"
            } else {
                match &session {
                    Some(s) => s.mode(),
                    None => status.as_str(),
                }
            };
            let battery = session.as_ref().and_then(|s| s.battery);
            let link = session.as_ref().map(|s| s.sony.link);
            if let Err(e) = tray.update(detail, battery, enabled, link, minutes) {
                warn(e)
            }
            dirty = false;
        }
        let ms = deadline
            .into_iter()
            .chain(retry)
            .min()
            .map_or(u32::MAX, |d| {
                d.saturating_duration_since(Instant::now()).as_millis() as u32
            });
        let Some(s) = &mut session else {
            wait(&[], ms)?;
            continue;
        };
        if !off {
            let previous = s.battery;
            match s.turn(minutes, ms) {
                Ok(due) => {
                    dirty = previous != s.battery;
                    off = due;
                    if s.origin.elapsed() >= Duration::from_secs(5) && s.battery.is_some() {
                        retries = pad::Recovery::default()
                    }
                }
                Err(e) => {
                    dirty = true;
                    warn(format!("session ended: {e}"));
                    session = None;
                    scan = false;
                    retry = retries.failed().map(|delay| Instant::now() + delay);
                    status = format!("Disconnected: {e}");
                    continue;
                }
            }
        }
        if dump && s.dump == 0 {
            break;
        }
        if off {
            dirty = true;
            match radio::disconnect(&s.sony) {
                Ok(()) => {
                    session = None;
                    scan = false;
                    status = "Waiting for DualSense".into();
                }
                Err(e) => {
                    warn(format!("disconnect: {e}"));
                    s.idle = Idle::default();
                }
            }
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            warn(e);
            std::process::ExitCode::FAILURE
        }
    }
}
