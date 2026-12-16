use crate::{
    io::{Device, Request, open, paths},
    warn,
};
use pad::{Feedback, Link};
use std::{
    io::{Error, Result},
    os::windows::io::AsRawHandle,
};
use windows_sys::{
    Win32::{Devices::HumanInterfaceDevice::*, Foundation::HANDLE},
    core::GUID,
};

pub fn class() -> GUID {
    let mut id = GUID::default();
    // SAFETY: writes one GUID.
    unsafe { HidD_GetHidGuid(&mut id) }
    id
}

struct Descriptor(isize);
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: obtained once from HidD_GetPreparsedData.
        if !unsafe { HidD_FreePreparsedData(self.0) } {
            warn(Error::last_os_error())
        }
    }
}

pub struct Sony {
    pub link: Link,
    pub device: Device,
    pub read: Request,
    write: Request,
    input: u16,
    output: u16,
    seq: u8,
    touched: bool,
}

impl Sony {
    pub fn find() -> Result<Option<Self>> {
        let mut error = None;
        for path in paths(class())? {
            let id = String::from_utf16_lossy(&path).to_ascii_lowercase();
            if !(id.contains("vid_054c")
                || id.contains("vid&0002054c")
                || id.contains("vid&0001054c"))
                || !(id.contains("pid_0ce6")
                    || id.contains("pid_0df2")
                    || id.contains("pid&0ce6")
                    || id.contains("pid&0df2"))
            {
                continue;
            }
            match Self::connect(&path) {
                Ok(Some(pad)) => return Ok(Some(pad)),
                Ok(None) => (),
                Err(e) => {
                    warn(&e);
                    error = Some(e)
                }
            }
        }
        error.map_or(Ok(None), Err)
    }

    fn connect(path: &[u16]) -> Result<Option<Self>> {
        let device = open(path)?;
        let h = device.as_raw_handle();
        let mut attrs = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        let mut caps = HIDP_CAPS::default();
        let mut raw = 0;
        // SAFETY: the handle remains open and all SDK outputs have their declared sizes.
        unsafe {
            if !HidD_GetAttributes(h, &mut attrs) {
                return Err(Error::last_os_error());
            }
            if attrs.VendorID != 0x054c || !matches!(attrs.ProductID, 0x0ce6 | 0x0df2) {
                return Ok(None);
            }
            if !HidD_GetPreparsedData(h, &mut raw) {
                return Err(Error::last_os_error());
            }
            let desc = Descriptor(raw);
            if HidP_GetCaps(desc.0, &mut caps) != HIDP_STATUS_SUCCESS {
                return Err(Error::other("HID caps"));
            }
        }
        if (caps.UsagePage, caps.Usage) != (1, 5) {
            return Ok(None);
        }
        let input = caps.InputReportByteLength;
        let output = caps.OutputReportByteLength;
        let link = match (input, output) {
            (64, 48..=1024) => Link::Usb,
            (78, 78..=1024) => Link::Bluetooth,
            _ => {
                return Err(Error::other(format!(
                    "unsupported HID lengths {input}/{output}"
                )));
            }
        };
        if link == Link::Bluetooth {
            let mut feature = [0u8; 41];
            feature[0] = 5;
            // SAFETY: calibration feature includes ID and CRC. Reading enables extended input.
            if !unsafe { HidD_GetFeature(h, feature.as_mut_ptr().cast(), 41) } {
                return Err(Error::last_os_error());
            }
        }
        let mut read = Request::new(&device)?;
        let write = Request::new(&device)?;
        read.read(input)?;
        Ok(Some(Self {
            link,
            device,
            read,
            write,
            input,
            output,
            seq: 0,
            touched: false,
        }))
    }

    pub fn event(&self) -> HANDLE {
        self.read.event()
    }
    pub fn next(&mut self) -> Result<()> {
        self.read.read(self.input)
    }

    pub fn send(&mut self, fb: Feedback) -> Result<()> {
        let mut bytes = [0; 1024];
        bytes[..78].copy_from_slice(&fb.encode(self.link, self.seq));
        self.touched = true;
        self.seq = self.seq.wrapping_add(1);
        self.write.write(&bytes[..usize::from(self.output)])?;
        self.write.wait(500)
    }

    pub fn sizes(&self) -> (u16, u16) {
        (self.input, self.output)
    }
}

impl Drop for Sony {
    fn drop(&mut self) {
        self.read.cancel();
        if self.touched
            && let Err(e) = self.send(Feedback::default())
        {
            warn(format!("clear output: {e}"))
        }
    }
}
