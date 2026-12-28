//! A locked meter unlocked by Argyll's spotread, where that is installed: run
//! once for one reading, as a program of its own. It takes the meter from the
//! kernel to do so and leaves it like that, so it is given back after.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::MeterError;

/// What one reading of spotread may take.
const PATIENCE: Duration = Duration::from_secs(30);

/// Runs spotread once. Whether the meter is unlocked is then the meter's to
/// say. An error if it is not installed.
pub fn with_argyll() -> Result<(), MeterError> {
    // It wants no terminal for one reading (-O), of a screen's light (-e, -yl).
    let mut child = Command::new("spotread")
        .args(["-e", "-O", "-yl"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let until = Instant::now() + PATIENCE;
    while child.try_wait()?.is_none() {
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    give_back();
    // The kernel makes its device again, and udev says who may use it.
    let until = Instant::now() + Duration::from_secs(5);
    let usable = || crate::hid::found().iter().any(|p| crate::hid::Hid::open(p).is_ok());
    while !usable() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// The meter given back to the kernel's own driver, after a program that took
/// it: until then there is no /dev/hidrawN of it.
#[cfg(target_os = "linux")]
pub fn give_back() {
    /// The kernel's usbdevfs_ioctl: a request to one interface's driver.
    #[repr(C)]
    struct ToInterface {
        interface: i32,
        code: i32,
        data: *mut std::ffi::c_void,
    }
    unsafe extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, arg: *mut ToInterface) -> i32;
    }
    // USBDEVFS_IOCTL, and USBDEVFS_CONNECT within it.
    let request = 0xc000_5512 | (size_of::<ToInterface>() as std::ffi::c_ulong) << 16;
    for node in nodes(Path::new("/sys/bus/usb/devices")) {
        let Ok(f) = File::options().read(true).write(true).open(&node) else { continue };
        let mut to = ToInterface { interface: 0, code: 0x5517, data: std::ptr::null_mut() };
        // SAFETY: the struct is the kernel's, ours for the length of the call,
        // and CONNECT takes no data. A refusal (it is connected) is no matter.
        unsafe { ioctl(f.as_raw_fd(), request as _, &mut to) };
    }
}

#[cfg(not(target_os = "linux"))]
pub fn give_back() {}

/// The meters' own USB nodes, by what the kernel says of each device.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn nodes(devices: &Path) -> Vec<PathBuf> {
    let says = |d: &Path, what: &str| std::fs::read_to_string(d.join(what)).ok().map(|s| s.trim().to_string());
    std::fs::read_dir(devices)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|d| says(d, "idVendor").as_deref() == Some("0765") && says(d, "idProduct").as_deref() == Some("5020"))
        .filter_map(|d| {
            let n = |what| says(&d, what)?.parse::<u32>().ok();
            Some(PathBuf::from(format!("/dev/bus/usb/{:03}/{:03}", n("busnum")?, n("devnum")?)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meters_node_is_found_among_the_others() {
        let d = std::env::temp_dir().join(format!("vergence-meter-{}", std::process::id()));
        for (name, vendor, number) in [("1-2", "0765", "7"), ("1-3", "046d", "8")] {
            std::fs::create_dir_all(d.join(name)).unwrap();
            for (file, text) in [("idVendor", vendor), ("idProduct", "5020"), ("busnum", "1"), ("devnum", number)] {
                std::fs::write(d.join(name).join(file), format!("{text}\n")).unwrap();
            }
        }
        assert_eq!(nodes(&d), [PathBuf::from("/dev/bus/usb/001/007")]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
