use crate::{hid::Sony, io::check, warn};
use std::{
    io::{Error, Result},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};

use windows_sys::Win32::{Devices::Bluetooth::*, Foundation::*, System::IO::DeviceIoControl};

struct Search(HANDLE);
impl Drop for Search {
    fn drop(&mut self) {
        // SAFETY: valid enumeration handle owned by this search.
        if let Err(e) = unsafe { check(BluetoothFindRadioClose(self.0)) } {
            warn(e)
        }
    }
}

pub fn disconnect(pad: &Sony) -> Result<()> {
    if pad.link != pad::Link::Bluetooth {
        return Err(Error::other("USB cannot be disconnected"));
    }
    let addr = pad::address(&pad.pairing()?)
        .map_err(|e| Error::other(format!("pairing report: {e:?}")))?;
    let bytes = addr.to_le_bytes();
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut raw = null_mut();
    // SAFETY: enumeration transfers each radio to OwnedHandle. The info and
    // address buffers remain live until the synchronous radio IOCTL returns.
    unsafe {
        let search = BluetoothFindFirstRadio(&params, &mut raw);
        if search.is_null() {
            return Err(Error::last_os_error());
        }
        let search = Search(search);
        loop {
            let radio = OwnedHandle::from_raw_handle(raw);
            let mut info = BLUETOOTH_DEVICE_INFO {
                dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                ..Default::default()
            };
            info.Address.Anonymous.ullLong = addr;
            let status = BluetoothGetDeviceInfo(radio.as_raw_handle(), &mut info);
            if status == 0 && info.fConnected != 0 {
                let mut count = 0;
                return check(DeviceIoControl(
                    radio.as_raw_handle(),
                    0x0041_000c,
                    bytes.as_ptr().cast(),
                    8,
                    null_mut(),
                    0,
                    &mut count,
                    null_mut(),
                ));
            }
            if status != 0 && status != ERROR_NOT_FOUND {
                warn(Error::from_raw_os_error(status as i32))
            }
            if BluetoothFindNextRadio(search.0, &mut raw) == 0 {
                return Err(Error::last_os_error());
            }
        }
    }
}
