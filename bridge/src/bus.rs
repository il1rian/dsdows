use crate::{
    io::{Request, open, paths},
    warn,
};
use pad::Feedback;
use std::io::{Error, Result};
use windows_sys::{Win32::Foundation::HANDLE, core::GUID};

const BUS: GUID = GUID::from_u128(0x96e42b22_f5e9_42f8_b043_ed0f932f014f);

pub fn available() -> Result<bool> {
    Ok(!paths(BUS)?.is_empty())
}

// FILE_DEVICE_BUS_EXTENDER, METHOD_BUFFERED. Notifications need both access bits.
const fn control(function: u32) -> u32 {
    (0x2a << 16) | (if function == 0xa01 { 3 } else { 2 } << 14) | (function << 2)
}

fn packet<const N: usize>(value: u32) -> [u8; N] {
    let mut bytes = [0; N];
    bytes[..4].copy_from_slice(&(N as u32).to_le_bytes());
    bytes[4..8].copy_from_slice(&value.to_le_bytes());
    bytes
}

pub struct Xbox {
    command: Request,
    notice: Request,
    last: Option<[u8; 12]>,
}

impl Xbox {
    pub fn attach() -> Result<Self> {
        let path = paths(BUS)?
            .into_iter()
            .next()
            .ok_or_else(|| Error::other("ViGEmBus missing"))?;
        let bus = open(&path)?;
        let mut command = Request::new(&bus)?;
        let notice = Request::new(&bus)?;
        command.ioctl(control(0x803), &packet::<8>(1), 0)?;
        command.wait(2000)?;
        // One bridge owns serial 1 or fails without disturbing another client.
        let mut plug = packet::<16>(1);
        plug[12..].copy_from_slice(&[0x5e, 0x04, 0x8e, 0x02]);
        command.ioctl(control(0x801), &plug, 0)?;
        command.finish()?;
        let mut pad = Self {
            command,
            notice,
            last: None,
        };
        pad.command.ioctl(control(0x804), &packet::<8>(1), 0)?;
        pad.command.wait(5000)?;
        pad.listen()?;
        Ok(pad)
    }

    fn listen(&mut self) -> Result<()> {
        self.notice.ioctl(control(0xa01), &packet::<12>(1), 12)
    }

    pub fn event(&self) -> HANDLE {
        self.notice.event()
    }

    pub fn feedback(&mut self) -> Result<Feedback> {
        let reply = self.notice.finish()?;
        if reply.len() != 12 || reply[4..8] != 1u32.to_le_bytes() {
            return Err(Error::other("invalid ViGEm notification"));
        }
        let fb = Feedback {
            large: reply[8],
            small: reply[9],
            player: reply[10],
        };
        self.listen()?;
        Ok(fb)
    }

    pub fn send(&mut self, report: [u8; 12]) -> Result<()> {
        if self.last == Some(report) {
            return Ok(());
        }
        let mut request = packet::<20>(1);
        request[8..].copy_from_slice(&report);
        self.command.ioctl(control(0xa02), &request, 0)?;
        self.command.wait(1000)?;
        self.last = Some(report);
        Ok(())
    }
}

impl Drop for Xbox {
    fn drop(&mut self) {
        self.notice.cancel();
        self.command.cancel();
        if let Err(e) = self
            .command
            .ioctl(control(0x802), &packet::<8>(1), 0)
            .and_then(|()| self.command.wait(2000))
        {
            warn(format!("unplug: {e}"))
        }
    }
}
