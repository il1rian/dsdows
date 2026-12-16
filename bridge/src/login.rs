use std::{
    io::{Error, Result},
    os::windows::ffi::OsStrExt,
    ptr::null_mut,
};
use windows_sys::{
    Win32::{Foundation::*, System::Registry::*},
    core::{PCWSTR, w},
};

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("dsdows");

pub fn enabled() -> Result<bool> {
    let mut size = 0;
    // SAFETY: query only the size. Both key strings are static and terminated.
    match unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            NAME,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        )
    } {
        ERROR_SUCCESS => Ok(true),
        ERROR_FILE_NOT_FOUND => Ok(false),
        code => Err(Error::from_raw_os_error(code.cast_signed())),
    }
}

pub fn toggle() -> Result<()> {
    let status = if enabled()? {
        // SAFETY: only our named value in the current user's Run key.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) }
    } else {
        let exe = std::env::current_exe()?;
        let command: Vec<u16> = std::iter::once(34)
            .chain(exe.as_os_str().encode_wide())
            .chain([34])
            .chain(" --tray".encode_utf16())
            .chain([0])
            .collect();
        if command.len() > 261 {
            return Err(Error::other("login command exceeds 260 characters"));
        }
        // SAFETY: the bounded UTF-16 command includes quotes and a terminal NUL.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        }
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(Error::from_raw_os_error(status.cast_signed()))
    }
}
