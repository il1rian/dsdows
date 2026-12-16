//! Serialize startup before creating the dialog, tray icon or any device handles.
use super::{ACTION, EDIT, EXIT, HIDE, OPEN, TOGGLE};
use crate::{io::check, warn};
use std::{
    io::{Error, Result},
    os::windows::io::{FromRawHandle, OwnedHandle},
    ptr::null,
};
use windows_sys::{
    Win32::{Foundation::*, System::Threading::CreateMutexW, UI::WindowsAndMessaging::*},
    core::w,
};

fn acquire(name: &[u16]) -> Result<Option<OwnedHandle>> {
    if name.last() != Some(&0) {
        return Err(Error::other("unterminated instance name"));
    }
    // SAFETY: the name is terminated. A successful call transfers one handle,
    // including when Windows atomically opened an existing named object.
    unsafe {
        let raw = CreateMutexW(null(), 0, name.as_ptr());
        if raw.is_null() {
            return Err(Error::last_os_error());
        }
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = OwnedHandle::from_raw_handle(raw);
        Ok((!existing).then_some(handle))
    }
}

fn dialog() -> Option<HWND> {
    // SAFETY: FindWindow includes hidden top-level dialogs. Check the control
    // IDs too, since older dsdows builds predate the kernel object.
    unsafe {
        let hwnd = FindWindowW(w!("#32770"), w!("dsdows"));
        (!hwnd.is_null()
            && [EDIT, HIDE, TOGGLE]
                .iter()
                .all(|&id| !GetDlgItem(hwnd, id as i32).is_null()))
        .then_some(hwnd)
    }
}

pub fn start(hidden: bool, exit: bool) -> Result<Option<OwnedHandle>> {
    let name: Vec<_> = r"Local\dsdows.bridge.96e42b22"
        .encode_utf16()
        .chain([0])
        .collect();
    let guard = acquire(&name)?;
    if let Some(hwnd) = dialog() {
        // SAFETY: the handle belongs to the matching dialog. Post only a
        // value-only action, never pointers into this short-lived process.
        unsafe {
            if exit {
                check(PostMessageW(hwnd, ACTION, EXIT, 0))?;
            } else if !hidden {
                let mut pid = 0;
                if GetWindowThreadProcessId(hwnd, &mut pid) == 0 {
                    return Err(Error::last_os_error());
                }
                if let Err(e) = check(AllowSetForegroundWindow(pid)) {
                    warn(e)
                }
                check(PostMessageW(hwnd, ACTION, OPEN, 0))?;
            }
        }
        return Ok(None);
    }
    if exit {
        return Ok(None);
    }
    // Another process may be between acquiring the guard and creating its dialog.
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excludes_duplicates_until_drop() -> Result<()> {
        let name: Vec<_> = format!(r"Local\dsdows.test.{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let first = acquire(&name)?;
        assert!(first.is_some());
        assert!(acquire(&name)?.is_none());
        drop(first);
        assert!(acquire(&name)?.is_some());
        Ok(())
    }
}
