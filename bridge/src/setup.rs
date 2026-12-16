mod installer;
use crate::{
    bus,
    io::check,
    tray::{self, Tray},
    warn,
};
use std::{
    io::{Error, Result},
    os::windows::io::AsRawHandle,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{
            Registry::*,
            Threading::{GetCurrentThreadId, INFINITE},
        },
        UI::WindowsAndMessaging::{PostThreadMessageW, WM_NULL},
    },
    core::w,
};

pub const NOTICE: usize = 40;
pub const INSTALL: usize = 41;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Missing,
    Downloading(u8),
    Verifying,
    Elevating,
    Installing,
    Checking,
    Restart,
    Inactive,
    Failed,
    Cancelled,
    DetectionError,
}
impl Stage {
    pub fn label(self) -> String {
        match self {
            Self::Missing => "Install driver".into(),
            Self::Downloading(0) => "Connecting...".into(),
            Self::Downloading(p) => format!("Downloading  {p}%"),
            Self::Verifying => "Verifying download".into(),
            Self::Elevating => "Waiting for Windows approval".into(),
            Self::Installing => "Installing ViGEmBus".into(),
            Self::Checking => "Checking driver".into(),
            Self::Restart | Self::Inactive | Self::DetectionError => "Check again".into(),
            Self::Failed | Self::Cancelled => "Retry installation".into(),
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Restart => "Restart Windows to finish installing ViGEmBus.",
            Self::Inactive => "ViGEmBus is installed but unavailable. Restart Windows.",
            Self::Failed => "Installation failed. See %TEMP%\\dsdows.log.",
            Self::Cancelled => "Installation cancelled. ViGEmBus is still required.",
            Self::DetectionError => "Windows could not check the ViGEmBus driver.",
            _ => "Install the ViGEmBus driver to continue.",
        }
    }
    // Only download percentages are byte counts. Later positions are milestones.
    pub fn progress(self) -> Option<f32> {
        match self {
            Self::Downloading(p) => Some(f32::from(p) * 0.007),
            Self::Verifying => Some(0.74),
            Self::Elevating => Some(0.80),
            Self::Installing => Some(0.88),
            Self::Checking => Some(1.0),
            _ => None,
        }
    }
}

fn detect() -> Option<Stage> {
    match bus::available() {
        Ok(true) => return None,
        Err(e) => {
            warn(e);
            return Some(Stage::DetectionError);
        }
        Ok(false) => (),
    }
    let mut size = 0;
    // SAFETY: query only the size of the registered driver's ImagePath.
    let code = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Services\\ViGEmBus"),
            w!("ImagePath"),
            RRF_RT_ANY,
            null_mut(),
            null_mut(),
            &mut size,
        )
    };
    Some(match code {
        ERROR_SUCCESS => Stage::Inactive,
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Stage::Missing,
        other => {
            warn(Error::from_raw_os_error(other.cast_signed()));
            Stage::DetectionError
        }
    })
}

fn launch(
    tx: mpsc::Sender<Stage>,
    cancelled: Arc<AtomicBool>,
) -> Result<JoinHandle<Result<Stage>>> {
    // SAFETY: this is the thread that owns the existing dialog queue.
    let ui = unsafe { GetCurrentThreadId() };
    thread::Builder::new()
        .name("driver-setup".into())
        .spawn(move || {
            installer::run(&cancelled, |stage| {
                if tx.send(stage).is_ok() {
                    // SAFETY: a payload-free wakeup. The channel carries the data.
                    if let Err(e) = unsafe { check(PostThreadMessageW(ui, WM_NULL, 0, 0)) } {
                        warn(e)
                    }
                }
            })
        })
}

pub fn ready(tray: &mut Tray, hidden: bool) -> Result<bool> {
    let initial = detect();
    if initial.is_some() {
        tray.setup(initial)?
    }
    if !hidden {
        tray.open()
    }
    let Some(mut stage) = initial else {
        return Ok(true);
    };
    let (tx, rx) = mpsc::channel();
    let mut worker: Option<JoinHandle<Result<Stage>>> = None;
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut exiting = false;
    let mut drawn = initial;
    loop {
        if drawn != Some(stage) {
            tray.setup(Some(stage))?;
            drawn = Some(stage)
        }
        while let Some(action) = tray.action()? {
            match action {
                tray::EXIT => {
                    exiting = true;
                    cancelled.store(true, Ordering::Relaxed);
                    tray.hide()
                }
                tray::HIDE => tray.hide(),
                tray::MENU => tray.show("ViGEmBus required", false, false, 0)?,
                INSTALL | tray::SCAN | tray::RESUME if worker.is_none() && !exiting => {
                    let Some(now) = detect() else {
                        tray.setup(None)?;
                        return Ok(true);
                    };
                    if action == INSTALL {
                        let requested =
                            matches!(stage, Stage::Missing | Stage::Failed | Stage::Cancelled);
                        stage = now;
                        if requested && stage == Stage::Missing {
                            match launch(tx.clone(), cancelled.clone()) {
                                Ok(job) => {
                                    worker = Some(job);
                                    stage = Stage::Downloading(0)
                                }
                                Err(e) => {
                                    warn(e);
                                    stage = Stage::Failed
                                }
                            }
                        }
                    }
                }
                _ => (),
            }
        }
        for update in rx.try_iter() {
            stage = update
        }
        if exiting && worker.is_none() {
            return Ok(false);
        }
        if drawn != Some(stage) {
            continue;
        }
        if let Some(job) = &worker {
            if tray::wait(&[job.as_raw_handle()], INFINITE)? == WAIT_OBJECT_0
                && let Some(job) = worker.take()
            {
                let result = job
                    .join()
                    .map_err(|_| Error::other("Setup worker terminated"))?;
                // Drain obsolete progress before publishing the final state.
                for _ in rx.try_iter() {}
                if exiting {
                    return Ok(false);
                }
                stage = match result {
                    Ok(state) => state,
                    Err(e) => {
                        warn(format!("Driver setup: {e}"));
                        if e.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                            Stage::Cancelled
                        } else {
                            Stage::Failed
                        }
                    }
                };
                if stage == Stage::Checking {
                    match detect() {
                        None => {
                            tray.setup(None)?;
                            return Ok(true);
                        }
                        Some(Stage::DetectionError) => stage = Stage::DetectionError,
                        _ => stage = Stage::Restart,
                    }
                }
            }
        } else {
            tray::wait(&[], INFINITE)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires an installed and running ViGEmBus"]
    fn installed_driver() {
        assert_eq!(detect(), None);
    }
    #[test]
    fn progress_advances_and_retry_is_enabled() {
        let mut previous = 0.;
        for step in [
            Stage::Downloading(0),
            Stage::Downloading(50),
            Stage::Downloading(100),
            Stage::Verifying,
            Stage::Elevating,
            Stage::Installing,
            Stage::Checking,
        ] {
            let current = step.progress().unwrap();
            assert!((previous..=1.).contains(&current));
            previous = current;
        }
        assert_eq!(previous, 1.);
        for step in [
            Stage::Cancelled,
            Stage::Failed,
            Stage::Restart,
            Stage::Missing,
        ] {
            assert_eq!(step.progress(), None)
        }
    }
}
