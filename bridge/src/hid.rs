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
    device: Device,
    feature_len: u16,
    pub read: Request,
    write: Request,
    input: u16,
    output: u16,
    seq: u8,
    touched: bool,
    pub rgb: [u8; 3],
}

fn feature<const N: usize>(device: &Device, length: u16, id: u8) -> Result<[u8; N]> {
    if usize::from(length) < N || N == 0 {
        return Err(Error::other("feature buffer too small"));
    }
    let mut buf = vec![0u8; usize::from(length)];
    buf[0] = id;
    // SAFETY: Windows requires the collection maximum, including the report ID.
    if !unsafe {
        HidD_GetFeature(
            device.as_raw_handle(),
            buf.as_mut_ptr().cast(),
            length.into(),
        )
    } {
        return Err(Error::last_os_error());
    }
    if buf[0] != id {
        return Err(Error::other("unexpected feature ID"));
    }
    let mut result = [0; N];
    result.copy_from_slice(&buf[..N]);
    Ok(result)
}

impl Sony {
    pub fn pairing(&self) -> Result<[u8; 20]> {
        feature(&self.device, self.feature_len, 9)
    }
    pub fn candidates() -> Result<impl Iterator<Item = Vec<u16>>> {
        Ok(paths(class())?.into_iter().filter(|path| {
            let id = String::from_utf16_lossy(path).to_ascii_lowercase();
            (id.contains("vid_054c") || id.contains("vid&0002054c") || id.contains("vid&0001054c"))
                && (id.contains("pid_0ce6")
                    || id.contains("pid_0df2")
                    || id.contains("pid&0ce6")
                    || id.contains("pid&0df2"))
        }))
    }

    pub fn find(dump: bool) -> Result<Option<Self>> {
        let mut error = None;
        for path in Self::candidates()? {
            match Self::connect(&path, dump) {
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

    fn connect(path: &[u16], dump: bool) -> Result<Option<Self>> {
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
            // Reading calibration selects full Bluetooth reports.
            if let Err(e) = feature::<41>(&device, caps.FeatureReportByteLength, 5) {
                if !dump {
                    return Err(e);
                }
                warn(format!(
                    "calibration failed, capturing unmodified input: {e}"
                ));
            }
        }
        let mut read = Request::new(&device)?;
        let write = Request::new(&device)?;
        read.read(input)?;
        Ok(Some(Self {
            link,
            device,
            feature_len: caps.FeatureReportByteLength,
            read,
            write,
            input,
            output,
            seq: 0,
            touched: false,
            rgb: [0; 3],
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
        bytes[..78].copy_from_slice(&fb.encode(
            self.link,
            self.seq,
            self.rgb,
            !self.touched && self.link == Link::Bluetooth,
        ));
        self.touched = true;
        self.seq = self.seq.wrapping_add(1);
        self.write.write(&bytes[..usize::from(self.output)])?;
        self.write.wait(500)
    }

    pub fn sizes(&self) -> (u16, u16, u16) {
        (self.input, self.output, self.feature_len)
    }
}

impl Drop for Sony {
    fn drop(&mut self) {
        self.read.cancel();
        self.rgb = [0; 3];
        if self.touched
            && let Err(e) = self.send(Feedback::default())
        {
            warn(format!("clear output: {e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a connected controller and the resident bridge to be closed"]
    fn light_bar_write() -> Result<()> {
        let mut pad = Sony::find(false)?.ok_or_else(|| Error::other("No connected DualSense"))?;
        pad.rgb = [0, 128, 255];
        pad.send(Feedback::default())?;
        pad.send(Feedback::default())?;
        println!(
            "{:?} initial and normal RGB reports completed ({} bytes requested)",
            pad.link, pad.output
        );
        Ok(())
    }
}
