//! The meter as the system shows it: a HID device, reached through the
//! kernel's /dev/hidrawN with plain reads and writes.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::protocol::PACKET;
use crate::{Link, MeterError};

/// The whole family's, whoever's name is on it: vendor and product.
const ID: (u32, u32) = (0x0765, 0x5020);

/// The meters plugged in, whether or not this user may open them.
pub fn found() -> Vec<PathBuf> {
    // Another folder of the same shape: a test's, with a meter that is not there.
    let class = std::env::var_os("VERGENCE_HIDRAW").map_or("/sys/class/hidraw".into(), PathBuf::from);
    found_in(&class)
}

fn found_in(class: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(class)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| std::fs::read_to_string(e.path().join("device/uevent")).is_ok_and(|t| is_meter(&t)))
        .map(|e| Path::new("/dev").join(e.file_name()))
        .collect();
    all.sort();
    all
}

/// By the kernel's line about it: HID_ID=0003:00000765:00005020.
fn is_meter(uevent: &str) -> bool {
    uevent.lines().filter_map(|l| l.strip_prefix("HID_ID=")).any(|id| {
        let mut n = id.split(':').skip(1).map(|h| u32::from_str_radix(h.trim(), 16));
        matches!((n.next(), n.next()), (Some(Ok(v)), Some(Ok(p))) if (v, p) == ID)
    })
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[cfg(target_os = "linux")]
type Count = std::ffi::c_ulong;
#[cfg(not(target_os = "linux"))]
type Count = std::ffi::c_uint;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, n: Count, ms: i32) -> i32;
}

const POLLIN: i16 = 1;

pub struct Hid(File);

impl Hid {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        Ok(Self(File::options().read(true).write(true).open(path)?))
    }

    /// Whether something is there to read before `wait` is over.
    fn ready(&self, wait: Duration) -> std::io::Result<bool> {
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let mut p = PollFd { fd: self.0.as_raw_fd(), events: POLLIN, revents: 0 };
            let ms = left.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
            // SAFETY: one pollfd, ours, for the length of the call.
            let n = unsafe { poll(&mut p, 1, ms) };
            if n >= 0 {
                return Ok(n > 0);
            }
            let e = std::io::Error::last_os_error();
            if e.kind() != ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }
}

impl Link for Hid {
    fn exchange(&mut self, message: &[u8; PACKET], wait: Duration) -> Result<[u8; PACKET], MeterError> {
        let mut answer = [0; PACKET];
        // An answer that came too late for the one who asked is not ours.
        while self.ready(Duration::ZERO)? {
            if self.0.read(&mut answer)? == 0 {
                return Err(std::io::Error::from(ErrorKind::UnexpectedEof).into());
            }
        }
        // The kernel takes the report's number first: it has none, so 0.
        let mut out = [0; PACKET + 1];
        out[1..].copy_from_slice(message);
        if self.0.write(&out)? != out.len() {
            return Err(std::io::Error::from(ErrorKind::WriteZero).into());
        }
        if !self.ready(wait)? {
            return Err(MeterError::Silent);
        }
        answer = [0; PACKET];
        match self.0.read(&mut answer)? {
            PACKET => Ok(answer),
            _ => Err(MeterError::Garbled("it is too short")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meter_is_known_by_its_number() {
        assert!(is_meter("DRIVER=hid-generic\nHID_ID=0003:00000765:00005020\nHID_NAME=X-Rite i1Display3\n"));
        assert!(!is_meter("HID_ID=0003:0000046D:0000C548\nHID_NAME=0765:5020\n"));
        assert!(!is_meter("HID_ID=\n") && !is_meter(""));
        assert!(found_in(Path::new("/nonexistent")).is_empty());
    }
}
