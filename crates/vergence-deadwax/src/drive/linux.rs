//! Linux: MMC commands through the SCSI generic ioctl (SG_IO) on /dev/srN.
//!
//! The header is the kernel's sg_io_hdr on 64-bit Linux, 88 bytes. The
//! timeout sits inside that ioctl. Ending the process while the call is
//! running resets the drive's USB link, and the next command then waits, so
//! a caller lets the call return.
//!
//! A transfer that stops early with a good status is still a failure. A drive
//! can end READ CD at a track boundary and leave the rest of the buffer zero,
//! and those zeros read as silence. Every command here asks for that check,
//! including the table of contents.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use super::{DriveError, parse};
use crate::toc::Toc;

/// What the drive told the kernel when it was attached. The same vendor,
/// model and revision an INQUIRY would return, read from sysfs, so naming
/// the drive sends it no command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveIdentity {
    pub vendor: String,
    pub model: String,
    pub revision: String,
}

impl std::fmt::Display for DriveIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {}", self.vendor, self.model, self.revision)
    }
}

/// The drive udev linked, or the lowest /dev/srN. After a USB reset the same
/// drive can come back as sr1 with no /dev/cdrom link, and the lowest srN is
/// the one to open. None when the system shows no sr device and no
/// /dev/cdrom link.
pub fn found_device() -> Option<PathBuf> {
    let cdrom = PathBuf::from("/dev/cdrom");
    if cdrom.exists() {
        return Some(cdrom);
    }
    let mut found = Vec::new();
    let entries = std::fs::read_dir("/dev").ok()?;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else { continue };
        let Some(index) = sr_index(name) else { continue };
        found.push((index, entry.path()));
    }
    found.sort_by_key(|item| item.0);
    found.into_iter().next().map(|(_, path)| path)
}

/// [`found_device`], or /dev/sr0 when the system has not made the names yet.
pub fn default_device() -> PathBuf {
    found_device().unwrap_or_else(|| PathBuf::from("/dev/sr0"))
}

/// The drive's name from sysfs. None when `device` is not an sr drive, or
/// the vendor and the model are both blank.
pub fn identity(device: &Path) -> Option<DriveIdentity> {
    let name = block_name(device)?;
    identity_at(Path::new("/sys/block"), &name)
}

/// An open drive. Dropping it closes the device.
#[derive(Debug)]
pub struct Drive {
    file: File,
    device: PathBuf,
}

impl Drive {
    /// Opens `device` for reading. O_NONBLOCK so the open returns while the
    /// drive is still becoming ready; a blocking open waits for a disc.
    pub fn open(device: impl AsRef<Path>) -> Result<Self, DriveError> {
        use std::os::unix::fs::OpenOptionsExt;
        let device = device.as_ref();
        let file = std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(device).map_err(|err| {
            let errno = err.raw_os_error().unwrap_or(0);
            DriveError::new(format!("Could not open {} (errno {errno}).", device.display()))
        })?;
        Ok(Self { file, device: device.to_path_buf() })
    }

    pub fn device(&self) -> &Path {
        &self.device
    }

    /// READ TOC format 2, from session 1, in minute/second/frame form.
    /// The block layer reporting a size of 0 means it sees no disc, so that
    /// case returns without a command.
    pub fn read_toc(&self) -> Result<(Toc, BTreeMap<i32, u8>), DriveError> {
        if reported_size(&self.device) == Some(0) {
            return Err(DriveError::new(format!("No disc in {}.", self.device.display())));
        }
        let answer = read_full_toc(self.fd()).map_err(|failure| explain(&self.device, &failure))?;
        parse(&answer)
    }

    fn fd(&self) -> i32 {
        use std::os::unix::io::AsRawFd;
        self.file.as_raw_fd()
    }
}

fn read_full_toc(fd: i32) -> Result<Vec<u8>, Failure> {
    let mut cdb = [0u8; 10];
    cdb[0] = 0x43;
    cdb[1] = 0x02;
    cdb[2] = 0x02;
    cdb[6] = 1;
    cdb[8] = 4;
    let mut head = [0u8; 4];
    run(fd, &cdb, &mut head)?;
    let length = (usize::from(head[0]) << 8 | usize::from(head[1])) + 2;
    if !(4..=TOC_BYTES_MAX).contains(&length) {
        return Err(Failure::Length(length));
    }
    let mut buffer = vec![0u8; length];
    cdb[7] = (length >> 8) as u8;
    cdb[8] = length as u8;
    run(fd, &cdb, &mut buffer)?;
    Ok(buffer)
}

/// One command. `data` is what the drive returns; an empty buffer sends no
/// data. Ok when the drive accepted the command, reported no error, and
/// delivered every byte asked for.
fn run(fd: i32, cdb: &[u8], data: &mut [u8]) -> Result<(), Failure> {
    if cdb.is_empty() || cdb.len() > 16 {
        return Err(Failure::Length(cdb.len()));
    }
    let mut command = [0u8; 16];
    command[..cdb.len()].copy_from_slice(cdb);
    let mut sense = [0u8; 32];
    let mut hdr = SgIoHdr::zero();
    hdr.interface_id = i32::from(b'S');
    hdr.dxfer_direction = if data.is_empty() { SG_DXFER_NONE } else { SG_DXFER_FROM_DEV };
    hdr.cmd_len = cdb.len() as u8;
    hdr.mx_sb_len = 32;
    let Ok(dxfer_len) = u32::try_from(data.len()) else {
        return Err(Failure::Length(data.len()));
    };
    hdr.dxfer_len = dxfer_len;
    hdr.dxferp = if data.is_empty() { std::ptr::null_mut() } else { data.as_mut_ptr() };
    hdr.cmdp = command.as_mut_ptr();
    hdr.sbp = sense.as_mut_ptr();
    hdr.timeout = TIMEOUT_MS;
    // SAFETY: fd is the drive opened above. The header, the command, the
    // sense buffer and `data` all live until this call returns, and the
    // kernel writes only those. SG_IO is the SCSI generic ioctl.
    let rc = unsafe { ioctl(fd, SG_IO, &mut hdr) };
    if rc != 0 {
        return Err(Failure::Os(std::io::Error::last_os_error()));
    }
    if hdr.status == 0 && hdr.host_status == 0 && hdr.driver_status == 0 && hdr.resid == 0 {
        return Ok(());
    }
    Err(Failure::Incomplete {
        status: hdr.status,
        host: hdr.host_status,
        driver: hdr.driver_status,
        resid: hdr.resid,
        sense: sense_hex(&sense, hdr.sb_len_wr),
    })
}

fn explain(device: &Path, failure: &Failure) -> DriveError {
    let base = format!("No disc in {}, or the disc has no table of contents.", device.display());
    let detail = match failure {
        Failure::Os(err) => format!("errno {}", err.raw_os_error().unwrap_or(0)),
        Failure::Incomplete { status, host, driver, resid, sense } => {
            format!("status {status:#x}, host {host:#x}, driver {driver:#x}, resid {resid}, sense {sense}")
        }
        Failure::Length(length) => format!("length {length}"),
    };
    DriveError::new(format!("{base} ({detail})"))
}

fn sense_hex(sense: &[u8], written: u8) -> String {
    sense.iter().take(usize::from(written)).map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" ")
}

fn block_name(device: &Path) -> Option<String> {
    let resolved = std::fs::canonicalize(device).ok()?;
    resolved.file_name()?.to_str().map(str::to_string)
}

fn identity_at(block_root: &Path, name: &str) -> Option<DriveIdentity> {
    let dir = block_root.join(name).join("device");
    let vendor = field(&dir.join("vendor"))?;
    let model = field(&dir.join("model"))?;
    let revision = field(&dir.join("rev"))?;
    if vendor.is_empty() && model.is_empty() {
        return None;
    }
    Some(DriveIdentity { vendor, model, revision })
}

fn field(path: &Path) -> Option<String> {
    Some(std::fs::read_to_string(path).ok()?.trim().to_string())
}

/// The kernel's size for the sr device, in 512-byte units. Zero means the
/// block layer sees no disc. None when sysfs has no size for this path.
fn reported_size(device: &Path) -> Option<u64> {
    let name = block_name(device)?;
    let text = std::fs::read_to_string(Path::new("/sys/block").join(name).join("size")).ok()?;
    text.trim().parse().ok()
}

fn sr_index(name: &str) -> Option<i32> {
    name.strip_prefix("sr")?.parse().ok()
}

enum Failure {
    Os(std::io::Error),
    Incomplete { status: u8, host: u16, driver: u16, resid: i32, sense: String },
    Length(usize),
}

/// O_RDONLY is 0. O_NONBLOCK on Linux.
const O_NONBLOCK: i32 = 0o4000;

/// The SCSI generic ioctl, and the two transfer directions this reader uses.
const SG_IO: u64 = 0x2285;
const SG_DXFER_NONE: i32 = -1;
const SG_DXFER_FROM_DEV: i32 = -3;

/// Inside the ioctl, in milliseconds. A full TOC is far shorter than this.
const TIMEOUT_MS: u32 = 30_000;

/// MMC's largest TOC plus the four-byte header. A longer answer is refused.
const TOC_BYTES_MAX: usize = 36_864 + 4;

/// sg_io_hdr, 64-bit Linux. The field order is the kernel's, including the
/// padding a pointer needs after `pack_id`.
#[repr(C)]
struct SgIoHdr {
    interface_id: i32,
    dxfer_direction: i32,
    cmd_len: u8,
    mx_sb_len: u8,
    iovec_count: u16,
    dxfer_len: u32,
    dxferp: *mut u8,
    cmdp: *mut u8,
    sbp: *mut u8,
    timeout: u32,
    flags: u32,
    pack_id: i32,
    usr_ptr: *mut u8,
    status: u8,
    masked_status: u8,
    msg_status: u8,
    sb_len_wr: u8,
    host_status: u16,
    driver_status: u16,
    resid: i32,
    duration: u32,
    info: u32,
}

impl SgIoHdr {
    fn zero() -> Self {
        Self {
            interface_id: 0,
            dxfer_direction: 0,
            cmd_len: 0,
            mx_sb_len: 0,
            iovec_count: 0,
            dxfer_len: 0,
            dxferp: std::ptr::null_mut(),
            cmdp: std::ptr::null_mut(),
            sbp: std::ptr::null_mut(),
            timeout: 0,
            flags: 0,
            pack_id: 0,
            usr_ptr: std::ptr::null_mut(),
            status: 0,
            masked_status: 0,
            msg_status: 0,
            sb_len_wr: 0,
            host_status: 0,
            driver_status: 0,
            resid: 0,
            duration: 0,
            info: 0,
        }
    }
}

const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<SgIoHdr>() == 88);
    assert!(offset_of!(SgIoHdr, interface_id) == 0);
    assert!(offset_of!(SgIoHdr, dxfer_direction) == 4);
    assert!(offset_of!(SgIoHdr, cmd_len) == 8);
    assert!(offset_of!(SgIoHdr, mx_sb_len) == 9);
    assert!(offset_of!(SgIoHdr, dxfer_len) == 12);
    assert!(offset_of!(SgIoHdr, dxferp) == 16);
    assert!(offset_of!(SgIoHdr, cmdp) == 24);
    assert!(offset_of!(SgIoHdr, sbp) == 32);
    assert!(offset_of!(SgIoHdr, timeout) == 40);
    assert!(offset_of!(SgIoHdr, status) == 64);
    assert!(offset_of!(SgIoHdr, host_status) == 68);
    assert!(offset_of!(SgIoHdr, driver_status) == 70);
    assert!(offset_of!(SgIoHdr, resid) == 72);
};

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, argp: *mut SgIoHdr) -> i32;
}

#[cfg(test)]
mod tests {
    use super::{identity_at, sr_index};

    #[test]
    fn an_sr_name_is_its_number() {
        assert_eq!(sr_index("sr0"), Some(0));
        assert_eq!(sr_index("sr12"), Some(12));
        assert_eq!(sr_index("sr"), None);
        assert_eq!(sr_index("cdrom"), None);
        assert_eq!(sr_index("sr1p"), None);
    }

    #[test]
    fn sysfs_names_the_drive_without_a_command() {
        let root = std::env::temp_dir().join(format!("deadwax-sysfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("sr0").join("device");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("vendor"), "PIONEER \n").unwrap();
        std::fs::write(dir.join("model"), "BD-RW   BDR-209D\n").unwrap();
        std::fs::write(dir.join("rev"), "1.10\n").unwrap();
        let id = identity_at(&root, "sr0").unwrap();
        assert_eq!(id.vendor, "PIONEER");
        assert_eq!(id.model, "BD-RW   BDR-209D");
        assert_eq!(id.revision, "1.10");
        assert_eq!(id.to_string(), "PIONEER BD-RW   BDR-209D 1.10");
        assert!(identity_at(&root, "missing").is_none());

        std::fs::write(dir.join("vendor"), " \n").unwrap();
        std::fs::write(dir.join("model"), "\n").unwrap();
        assert!(identity_at(&root, "sr0").is_none());

        std::fs::write(dir.join("vendor"), "PIONEER\n").unwrap();
        std::fs::remove_file(dir.join("rev")).unwrap();
        assert!(identity_at(&root, "sr0").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Opens the drive only when DEADWAX_DRIVE names it. A plain test run
    /// leaves the device alone, so a machine with no drive still passes.
    #[test]
    fn live_read_toc_when_asked() {
        let Ok(device) = std::env::var("DEADWAX_DRIVE") else {
            return;
        };
        if device.is_empty() {
            return;
        }
        let path = std::path::Path::new(&device);
        let name = super::identity(path);
        let drive = super::Drive::open(path).expect("open");
        let (toc, control) = drive.read_toc().expect("toc");
        eprintln!("identity={name:?} tracks={} leadout={}", toc.tracks().len(), toc.leadout_lsn());
        for track in toc.tracks() {
            eprintln!(
                "track {} start {} audio {} control {:#x}",
                track.number,
                track.start_lsn,
                track.is_audio,
                control.get(&track.number).copied().unwrap_or(0)
            );
        }
        assert!(!toc.tracks().is_empty());
    }
}
