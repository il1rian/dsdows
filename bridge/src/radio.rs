use crate::{hid::Sony, io::check, warn};
use std::{
    io::{Error, Result},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::HidD_GetFeature;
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
    let mut pairing = [0u8; 20];
    pairing[0] = 9;
    // SAFETY: pairing is a 20-byte feature including its report ID.
    if !unsafe { HidD_GetFeature(pad.device.as_raw_handle(), pairing.as_mut_ptr().cast(), 20) } {
        return Err(Error::last_os_error());
    }
    if pairing[0] != 9 || pad::crc(0xa3, &pairing[..16]).to_le_bytes() != pairing[16..] {
        return Err(Error::other("unverified Bluetooth pairing report"));
    }
    let mut bytes = [0; 8];
    bytes[..6].copy_from_slice(&pairing[1..7]);
    let addr = u64::from_le_bytes(bytes);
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
                    0x41000c,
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
