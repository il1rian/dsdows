use super::Stage;
use crate::{io::check, warn};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{Error, Read, Result},
    os::windows::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Networking::WinInet::*,
        Security::Cryptography::*,
        Storage::FileSystem::FILE_SHARE_READ,
        System::{Com::*, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::SW_HIDE},
    },
    core::{PCWSTR, w},
};

const URL: PCWSTR = w!(
    "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe"
);
// Microsoft WinGet ViGEm.ViGEmBus 1.22.0 installer manifest.
const SHA256: &str = "89220A7865076B342892F98865F3499FB7C4CFD673159E89D352C360FD014C6A";
const LIMIT: usize = 16 * 1024 * 1024;

struct Internet(*mut c_void);
impl Internet {
    fn new(handle: *mut c_void) -> Result<Self> {
        if handle.is_null() {
            Err(Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
    fn header(&self, key: u32) -> Result<u32> {
        let mut value = 0u32;
        let mut len = 4;
        // SAFETY: HTTP_QUERY_FLAG_NUMBER requests one DWORD.
        unsafe {
            check(HttpQueryInfoW(
                self.0,
                key | HTTP_QUERY_FLAG_NUMBER,
                (&raw mut value).cast(),
                &mut len,
                null_mut(),
            ))?
        }
        Ok(value)
    }
}
impl Drop for Internet {
    fn drop(&mut self) {
        // SAFETY: owns exactly one synchronous WinINet handle.
        if let Err(e) = unsafe { check(InternetCloseHandle(self.0)) } {
            warn(e)
        }
    }
}

fn download(progress: &impl Fn(Stage)) -> Result<Vec<u8>> {
    // SAFETY: synchronous calls with static UTF-16 strings. The request drops
    // before the session and each read is bounded by the stack buffer.
    unsafe {
        let session = Internet::new(InternetOpenW(
            w!("dsdows/1"),
            INTERNET_OPEN_TYPE_PRECONFIG,
            null(),
            null(),
            0,
        ))?;
        let flags = INTERNET_FLAG_NO_CACHE_WRITE
            | INTERNET_FLAG_NO_COOKIES
            | INTERNET_FLAG_NO_UI
            | INTERNET_FLAG_RELOAD;
        let request = Internet::new(InternetOpenUrlW(session.0, URL, null(), 0, flags, 0))?;
        let status = request.header(HTTP_QUERY_STATUS_CODE)?;
        if status != 200 {
            return Err(Error::other(format!("ViGEmBus download HTTP {status}")));
        }
        let size = match request.header(HTTP_QUERY_CONTENT_LENGTH) {
            Ok(n) => n as usize,
            Err(e) if e.raw_os_error() == Some(ERROR_HTTP_HEADER_NOT_FOUND as i32) => 0,
            Err(e) => return Err(e),
        };
        if size > LIMIT {
            return Err(Error::other("Unexpected installer size"));
        }
        let mut bytes = Vec::with_capacity(size);
        let mut buf = [0; 32768];
        let mut last = 0;
        loop {
            let mut n = 0;
            check(InternetReadFile(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut n,
            ))?;
            if n == 0 {
                break;
            }
            if bytes.len() + n as usize > LIMIT {
                return Err(Error::other("Download exceeds limit"));
            }
            bytes.extend_from_slice(&buf[..n as usize]);
            if let Some(n) = (bytes.len() * 100).checked_div(size) {
                let percent = n.min(100) as u8;
                if percent != last {
                    progress(Stage::Downloading(percent));
                    last = percent;
                }
            }
        }
        if size != 0 && size != bytes.len() {
            return Err(Error::other("Incomplete installer download"));
        }
        Ok(bytes)
    }
}

fn verify(bytes: &[u8]) -> Result<()> {
    let mut hash = [0u8; 32];
    // SAFETY: the input is capped at LIMIT and the SHA-256 digest is 32 bytes.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            hash.as_mut_ptr(),
            32,
        )
    };
    if status < 0 {
        return Err(Error::other(format!("SHA-256 failed {status:#x}")));
    }
    if hash.iter().map(|b| format!("{b:02X}")).collect::<String>() != SHA256 {
        return Err(Error::other("ViGEmBus SHA-256 mismatch"));
    }
    Ok(())
}

struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(self.0.join("ViGEmBus.exe"))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn(e)
        }
        if let Err(e) = fs::remove_dir(&self.0) {
            warn(e)
        }
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: paired with successful initialization on this worker.
        unsafe { CoUninitialize() }
    }
}

fn install(mut bytes: Vec<u8>, cancelled: &AtomicBool, progress: &impl Fn(Stage)) -> Result<u32> {
    let mut nonce = [0u8; 16];
    // SAFETY: writable 16-byte buffer, system RNG requires no provider handle.
    if unsafe {
        BCryptGenRandom(
            null_mut(),
            nonce.as_mut_ptr(),
            16,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    } < 0
    {
        return Err(Error::other("Could not allocate installer staging name"));
    }
    let dir = std::env::temp_dir().join(format!("dsdows-{:032x}", u128::from_le_bytes(nonce)));
    fs::create_dir(&dir)?;
    let staging = Staging(dir);
    let path = staging.0.join("ViGEmBus.exe");
    fs::write(&path, &bytes)?;
    // Check the on-disk file with writes and deletion denied until setup exits.
    let mut file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)?;
    bytes.clear();
    (&mut file)
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    verify(&bytes)?;
    drop(bytes);
    let exe: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    if cancelled.load(Ordering::Relaxed) {
        return Err(Error::from_raw_os_error(ERROR_CANCELLED.cast_signed()));
    }
    let dir: Vec<_> = staging.0.as_os_str().encode_wide().chain([0]).collect();
    progress(Stage::Elevating);
    // SAFETY: all arguments outlive the synchronous shell call. Only the
    // verified installer requests elevation, and its process handle is owned.
    unsafe {
        let hr = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if hr < 0 {
            return Err(Error::other(format!("COM initialization failed {hr:#x}")));
        }
        let _com = Apartment;
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("runas"),
            lpFile: exe.as_ptr(),
            lpDirectory: dir.as_ptr(),
            lpParameters: w!("/exenoui /qn /norestart"),
            nShow: SW_HIDE,
            ..Default::default()
        };
        check(ShellExecuteExW(&mut info))?;
        if info.hProcess.is_null() {
            return Err(Error::other("Installer did not return a process"));
        }
        let process = OwnedHandle::from_raw_handle(info.hProcess);
        progress(Stage::Installing);
        if WaitForSingleObject(process.as_raw_handle(), INFINITE) != WAIT_OBJECT_0 {
            return Err(Error::last_os_error());
        }
        let mut code = 0;
        check(GetExitCodeProcess(process.as_raw_handle(), &mut code))?;
        Ok(code)
    }
}

pub(super) fn run(cancelled: &AtomicBool, progress: impl Fn(Stage)) -> Result<Stage> {
    let bytes = download(&progress)?;
    progress(Stage::Verifying);
    verify(&bytes)?;
    match install(bytes, cancelled, &progress)? {
        0 => Ok(Stage::Checking),
        3010 | 1641 => Ok(Stage::Restart),
        code => Err(Error::other(format!("ViGEmBus setup exited with {code}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_other_files() {
        assert!(verify(b"not an installer").is_err())
    }
    #[test]
    #[ignore = "downloads the pinned release without executing it"]
    fn verify_release() -> Result<()> {
        let data = download(&|_| {})?;
        verify(&data)?;
        println!("Verified {} bytes", data.len());
        Ok(())
    }
}
