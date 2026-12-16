use crate::warn;
use std::{
    cell::UnsafeCell,
    io::{Error, Result},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::*,
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::*, Threading::*},
    },
    core::GUID,
};

pub fn check(ok: i32) -> Result<()> {
    if ok == 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn paths(class: GUID) -> Result<Vec<Vec<u16>>> {
    let mut n = 0;
    // SAFETY: class and size live across each call. The list is sized in WCHARs.
    unsafe {
        loop {
            let status = CM_Get_Device_Interface_List_SizeW(&mut n, &class, null(), 0);
            if status != CR_SUCCESS {
                return Err(Error::other(format!("interface size CM {status}")));
            }
            let mut list = vec![0u16; n as usize];
            match CM_Get_Device_Interface_ListW(&class, null(), list.as_mut_ptr(), n, 0) {
                CR_BUFFER_SMALL => continue,
                CR_SUCCESS => {
                    return Ok(list
                        .split_inclusive(|v| *v == 0)
                        .take_while(|s| s.len() > 1)
                        .map(<[u16]>::to_vec)
                        .collect());
                }
                code => return Err(Error::other(format!("interface list CM {code}"))),
            }
        }
    }
}

pub type Device = Rc<OwnedHandle>;

pub fn open(path: &[u16]) -> Result<Device> {
    if path.last() != Some(&0) {
        return Err(Error::other("unterminated path"));
    }
    // SAFETY: path is terminated and successful CreateFile transfers ownership.
    unsafe {
        let h = CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            return Err(Error::last_os_error());
        }
        Ok(Rc::new(OwnedHandle::from_raw_handle(h)))
    }
}

#[derive(Default)]
struct Buffers {
    ov: OVERLAPPED,
    packet: [u8; 32],
}

// Rc keeps both addresses stable even if the request moves. Only the kernel
// accesses the buffers between initiation and completion.
pub struct Request {
    device: Device,
    event: OwnedHandle,
    state: Rc<UnsafeCell<Buffers>>,
    data: Rc<UnsafeCell<[u8; 1024]>>,
    pending: bool,
}

impl Request {
    pub fn new(device: &Device) -> Result<Self> {
        // SAFETY: unnamed manual-reset event with default security, owned on success.
        let event = unsafe {
            let raw = CreateEventW(null(), 1, 0, null());
            if raw.is_null() {
                return Err(Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(raw)
        };
        Ok(Self {
            device: device.clone(),
            event,
            state: Rc::default(),
            data: Rc::new(UnsafeCell::new([0; 1024])),
            pending: false,
        })
    }

    pub fn event(&self) -> HANDLE {
        self.event.as_raw_handle()
    }

    fn start(&mut self, issue: impl FnOnce(HANDLE, &mut Buffers, *mut u8) -> i32) -> Result<()> {
        if self.pending {
            return Err(Error::other("request in flight"));
        }
        // SAFETY: exclusive access until issue hands off the raw pointers.
        let state = unsafe { &mut *self.state.get() };
        state.ov = OVERLAPPED {
            hEvent: self.event(),
            ..Default::default()
        };
        if issue(self.device.as_raw_handle(), state, self.data.get().cast()) == 0 {
            let e = Error::last_os_error();
            if e.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(e);
            }
        }
        self.pending = true;
        Ok(())
    }

    pub fn read(&mut self, size: u16) -> Result<()> {
        if size > 1024 {
            return Err(Error::other("oversize read"));
        }
        // SAFETY: requested length fits stable storage held through finish.
        self.start(|h, s, d| unsafe { ReadFile(h, d, size.into(), null_mut(), &mut s.ov) })
    }

    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        if data.len() > 1024 {
            return Err(Error::other("oversize write"));
        }
        // SAFETY: the source cannot alias the request's private buffer.
        self.start(|h, s, d| unsafe {
            d.copy_from_nonoverlapping(data.as_ptr(), data.len());
            WriteFile(h, d, data.len() as u32, null_mut(), &mut s.ov)
        })
    }

    pub fn ioctl(&mut self, code: u32, input: &[u8], output: u32) -> Result<()> {
        if input.len() > 32 || output > 1024 {
            return Err(Error::other("IOCTL length"));
        }
        // SAFETY: both validated buffers and OVERLAPPED live through completion.
        self.start(|h, s, d| unsafe {
            s.packet[..input.len()].copy_from_slice(input);
            DeviceIoControl(
                h,
                code,
                s.packet.as_ptr().cast(),
                input.len() as u32,
                if output == 0 { null_mut() } else { d.cast() },
                output,
                null_mut(),
                &mut s.ov,
            )
        })
    }

    pub fn finish(&mut self) -> Result<&[u8]> {
        if !self.pending {
            return Err(Error::other("no request pending"));
        }
        let mut n = 0;
        // SAFETY: these pointers belong to the current operation. TRUE drains it.
        unsafe {
            let ov = &raw mut (*self.state.get()).ov;
            let result = check(GetOverlappedResult(
                self.device.as_raw_handle(),
                ov,
                &mut n,
                1,
            ));
            self.pending = false;
            result?;
            (&*self.data.get())
                .get(..n as usize)
                .ok_or_else(|| Error::other("invalid completion length"))
        }
    }

    pub fn wait(&mut self, ms: u32) -> Result<()> {
        // SAFETY: request owns the event until after this wait.
        match unsafe { WaitForSingleObject(self.event(), ms) } {
            WAIT_OBJECT_0 => self.finish().map(|_| ()),
            WAIT_TIMEOUT => {
                self.cancel();
                Err(Error::from(std::io::ErrorKind::TimedOut))
            }
            _ => Err(Error::last_os_error()),
        }
    }

    pub fn cancel(&mut self) {
        if !self.pending {
            return;
        }
        // SAFETY: cancel only this operation, and drain even if completion raced.
        if let Err(e) = unsafe {
            check(CancelIoEx(
                self.device.as_raw_handle(),
                &raw mut (*self.state.get()).ov,
            ))
        } && e.raw_os_error() != Some(ERROR_NOT_FOUND as i32)
        {
            warn(e)
        }
        if let Err(e) = self.finish()
            && e.raw_os_error() != Some(ERROR_OPERATION_ABORTED as i32)
        {
            warn(e)
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        self.cancel()
    }
}
