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

use std::cell::Cell;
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
    /// The speed [`Drive::set_speed`] last set. A later read returns to it
    /// after a damaged stretch. None lifts the limit.
    normal_speed: Cell<Option<i32>>,
    /// Whether this drive returns C2 flags. A refusal settles it. Any other
    /// failed C2 read leaves it open. It stays until the drive is closed.
    c2: Cell<super::read::C2Memory>,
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
        Ok(Self {
            file,
            device: device.to_path_buf(),
            normal_speed: Cell::new(None),
            c2: Cell::new(super::read::C2Memory::default()),
        })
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

    /// The catalog number, the ISRCs, the gaps and pre-emphasis, read from the
    /// disc's subchannel. A drive that gives nothing leaves them unread, which
    /// is no error: a rip does without them. `stop` is looked at between
    /// commands.
    pub fn read_codes(&self, toc: &Toc, stop: &mut dyn FnMut() -> bool) -> Result<super::DiscCodes, DriveError> {
        super::codes::read(toc, &mut DriveCodes { drive: self, stop })
    }

    /// READ CD of `count` audio sectors from `lsn`. With `c2`, each sector is
    /// followed by its 294 C2 flag bytes. One attempt: a miss is the caller's
    /// to read again.
    pub fn read_audio(&self, lsn: i32, count: i32, c2: bool) -> Result<Vec<u8>, DriveError> {
        read_audio_fd(self.fd(), lsn, count, c2).map_err(|failure| explain_audio(&self.device, &failure))
    }

    /// Asks for a speed. `None` lifts the limit. A later read returns to
    /// whatever this was last asked for, after a damaged stretch. A clean read
    /// does not call this. A failed command leaves the remembered speed as it
    /// was. The kernel sends the drive's command: it refuses SET CD SPEED from
    /// a program that opened the device only to read. A drive can accept the
    /// speed and read at its own.
    pub fn set_speed(&self, multiple: Option<i32>) -> Result<(), DriveError> {
        let argument = speed_argument(multiple)?;
        // SAFETY: fd is the drive opened above. The request reads and writes
        // no memory of ours: the argument is a number.
        answer(unsafe { ioctl(self.fd(), CDROM_SELECT_SPEED, std::ptr::without_provenance_mut(argument)) })
            .map_err(|failure| explain_speed(&self.device, &failure))?;
        self.normal_speed.set(multiple);
        Ok(())
    }

    /// Unlocks the door, then opens the tray. udev keeps the door locked while
    /// a disc is in, and CDROMEJECT alone does not unlock it on every kernel:
    /// some send only the tray command, which the locked drive refuses. The
    /// unlock is refused while anything else has the device open. That is
    /// mostly another program's passing look for a disc, so it is asked again.
    pub fn eject(&self) -> Result<(), DriveError> {
        let mut left = EJECT_TRIES;
        let opened = loop {
            left -= 1;
            match self.simple(CDROM_LOCKDOOR).and_then(|()| self.simple(CDROMEJECT)) {
                Err(Failure::Os(err)) if left > 0 && err.kind() == std::io::ErrorKind::ResourceBusy => {
                    std::thread::sleep(EJECT_WAIT);
                }
                other => break other,
            }
        };
        opened.map_err(|failure| explain_eject(&self.device, &failure))
    }

    /// A cdrom ioctl whose argument is 0 or unused.
    fn simple(&self, request: u64) -> Result<(), Failure> {
        // SAFETY: fd is the drive opened above. Neither request reads or
        // writes memory of ours: the argument is a number, here 0.
        answer(unsafe { ioctl(self.fd(), request, std::ptr::null_mut()) })
    }

    /// One secure pass over track `number`. `offset_samples` is this drive's
    /// read offset, in samples. Positive means the drive returns audio early,
    /// so the track is taken from a later sample. The bytes are the track.
    pub fn read_track(
        &self,
        toc: &Toc,
        number: i32,
        offset_samples: i32,
        hooks: &mut super::read::ReadHooks<'_>,
    ) -> Result<(Vec<u8>, super::read::ReadReport), DriveError> {
        let source = DriveAudio { drive: self, audio_end: toc.audio_leadout_lsn() };
        super::read::read_track(
            source,
            toc,
            number,
            offset_samples,
            super::read::DEFAULT_MAX_RETRIES,
            self.normal_speed.get(),
            &self.c2,
            hooks,
        )
    }

    /// Bytes `[from_byte, to_byte)` of track `number`, read on their own.
    /// The first and last tracks use this for the sectors AccurateRip skips.
    pub fn read_part(
        &self,
        toc: &Toc,
        number: i32,
        offset_samples: i32,
        from_byte: i32,
        to_byte: i32,
        hooks: &mut super::read::ReadHooks<'_>,
    ) -> Result<(Vec<u8>, super::read::ReadReport), DriveError> {
        let track = toc.track(number).ok_or_else(|| DriveError::new(format!("Track {number} is not on the disc.")))?;
        if !track.is_audio {
            return Err(DriveError::new(format!("Track {number} is data, not audio.")));
        }
        let window = super::ReadWindow::for_track(toc, track, offset_samples)?.part(from_byte, to_byte)?;
        let source = DriveAudio { drive: self, audio_end: toc.audio_leadout_lsn() };
        super::read::read_window(
            source,
            window,
            super::read::DEFAULT_MAX_RETRIES,
            self.normal_speed.get(),
            &self.c2,
            hooks,
        )
    }

    /// The sectors a sample-offset measurement reads: the shortest middle
    /// track, with enough sectors on each side to try every offset. The bytes
    /// are that whole window, sector aligned. [`super::measure_offset`] finds
    /// the offset from AccurateRip blocks the caller already has.
    pub fn read_offset_window(
        &self,
        toc: &Toc,
        hooks: &mut super::read::ReadHooks<'_>,
    ) -> Result<(super::OffsetRead, Vec<u8>, super::read::ReadReport), DriveError> {
        let read = super::offset_read(toc)?;
        let source = DriveAudio { drive: self, audio_end: toc.audio_leadout_lsn() };
        let mut pass = super::read::PassReader::new(source, self.normal_speed.get(), &self.c2);
        let (bytes, report) = pass.read_sectors(
            read.first_sector,
            read.end_sector,
            read.readable_start,
            read.readable_end,
            super::read::DEFAULT_MAX_RETRIES,
            hooks,
        )?;
        Ok((read, bytes, report))
    }

    fn fd(&self) -> i32 {
        use std::os::unix::io::AsRawFd;
        self.file.as_raw_fd()
    }
}

/// The open drive as the secure pass's audio source. Failures become a missed
/// read, which the pass reads again. The audio end is the TOC's audio
/// lead-out, so a cache-defeating read stays in the audio.
struct DriveAudio<'a> {
    drive: &'a Drive,
    audio_end: i32,
}

impl super::read::AudioSource for DriveAudio<'_> {
    fn read_audio(&mut self, lsn: i32, count: i32, c2: bool) -> Result<Vec<u8>, super::read::AudioMiss> {
        match read_audio_fd(self.drive.fd(), lsn, count, c2) {
            Ok(bytes) => Ok(bytes),
            Err(failure) => Err(audio_miss(&failure)),
        }
    }

    fn audio_end(&self) -> i32 {
        self.audio_end
    }

    fn set_speed(&mut self, multiple: Option<i32>) -> bool {
        self.drive.set_speed(multiple).is_ok()
    }
}

/// The open drive as the subchannel's reader needs it.
struct DriveCodes<'a> {
    drive: &'a Drive,
    stop: &'a mut dyn FnMut() -> bool,
}

impl super::codes::Subchannel for DriveCodes<'_> {
    fn q(&mut self, lsn: i32, count: i32) -> Option<Vec<u8>> {
        let mut bytes = vec![0u8; usize::try_from(count).ok()? * super::codes::Q_BYTES];
        run(self.drive.fd(), &super::codes::q_cdb(lsn, count), &mut bytes).ok().map(|()| bytes)
    }

    fn ask(&mut self, ask: super::codes::Ask) -> Option<[u8; super::codes::ANSWER_BYTES]> {
        let mut answer = [0u8; super::codes::ANSWER_BYTES];
        run(self.drive.fd(), &super::codes::ask_cdb(ask), &mut answer).ok().map(|()| answer)
    }

    fn stopped(&mut self) -> bool {
        (self.stop)()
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

fn read_audio_fd(fd: i32, lsn: i32, count: i32, c2: bool) -> Result<Vec<u8>, Failure> {
    let len = audio_byte_len(count, c2)?;
    if lsn < 0 {
        return Err(Failure::Length(len));
    }
    let mut buffer = Vec::new();
    if buffer.try_reserve_exact(len).is_err() {
        return Err(Failure::Length(len));
    }
    buffer.resize(len, 0);
    run(fd, &read_cd_cdb(lsn, count, c2), &mut buffer)?;
    Ok(buffer)
}

/// Bytes READ CD returns for `count` sectors. A count that does not fit the
/// 24-bit field, or whose buffer does not fit the ioctl, is refused.
fn audio_byte_len(count: i32, c2: bool) -> Result<usize, Failure> {
    if count <= 0 || count > 0x00FF_FFFF {
        return Err(Failure::Length(usize::try_from(count).unwrap_or(0)));
    }
    let per = super::read::SECTOR_BYTES + if c2 { super::read::C2_BYTES } else { 0 };
    let len = usize::try_from(count).ok().and_then(|n| n.checked_mul(per)).ok_or(Failure::Length(0))?;
    if u32::try_from(len).is_err() {
        return Err(Failure::Length(len));
    }
    Ok(len)
}

/// READ CD, the whole 2352-byte sector. Bit 1 of byte 9 asks for the 294 C2
/// flag bytes after each sector. Subchannel is a different command.
fn read_cd_cdb(lsn: i32, count: i32, c2: bool) -> [u8; 12] {
    let mut cdb = [0u8; 12];
    cdb[0] = 0xBE;
    cdb[2] = (lsn >> 24) as u8;
    cdb[3] = (lsn >> 16) as u8;
    cdb[4] = (lsn >> 8) as u8;
    cdb[5] = lsn as u8;
    cdb[6] = (count >> 16) as u8;
    cdb[7] = (count >> 8) as u8;
    cdb[8] = count as u8;
    cdb[9] = 0xF8 | if c2 { 0x02 } else { 0 };
    cdb
}

/// The kernel's argument for a speed: a multiple of 1x, and 0 for no limit.
fn speed_argument(multiple: Option<i32>) -> Result<usize, DriveError> {
    match multiple.map(usize::try_from) {
        None => Ok(0),
        Some(Ok(speed)) if speed > 0 => Ok(speed),
        _ => Err(DriveError::new("A speed is a multiple of 1x, or none to lift the limit.")),
    }
}

/// What a cdrom ioctl returned. Above 0 is the drive's own refusal, as a SCSI
/// status, and errno then says nothing.
fn answer(rc: i32) -> Result<(), Failure> {
    match rc {
        0 => Ok(()),
        rc if rc > 0 => Err(Failure::Refused(rc)),
        _ => Err(Failure::Os(std::io::Error::last_os_error())),
    }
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
    let written = usize::from(hdr.sb_len_wr).min(sense.len());
    Err(Failure::Incomplete {
        status: hdr.status,
        host: hdr.host_status,
        driver: hdr.driver_status,
        resid: hdr.resid,
        sense: sense[..written].to_vec(),
    })
}

/// CHECK CONDITION is status 0x02. Sense key 5, ILLEGAL REQUEST, is the drive
/// saying it cannot do the command. Fixed sense (70h/71h) keeps the key in
/// byte 2. Descriptor sense (72h/73h) keeps it in byte 1. The key is the low
/// four bits. The high bit of the response code is the valid bit, not the code.
fn sense_key(sense: &[u8]) -> Option<u8> {
    let code = sense.first()? & 0x7f;
    let byte = match code {
        0x70 | 0x71 => sense.get(2)?,
        0x72 | 0x73 => sense.get(1)?,
        _ => return None,
    };
    Some(byte & 0x0f)
}

fn is_c2_refusal(status: u8, sense: &[u8]) -> bool {
    status == 0x02 && sense_key(sense) == Some(0x05)
}

fn audio_miss(failure: &Failure) -> super::read::AudioMiss {
    if let Failure::Incomplete { status, sense, .. } = failure
        && is_c2_refusal(*status, sense)
    {
        return super::read::AudioMiss::Refused;
    }
    super::read::AudioMiss::Failed
}

fn failure_detail(failure: &Failure) -> String {
    match failure {
        Failure::Os(err) => {
            let errno = err.raw_os_error().unwrap_or(0);
            format!("errno {errno}")
        }
        Failure::Incomplete { status, host, driver, resid, sense } => {
            let sense = sense_hex(sense, u8::try_from(sense.len()).unwrap_or(u8::MAX));
            format!("status {status:#x}, host {host:#x}, driver {driver:#x}, resid {resid}, sense {sense}")
        }
        Failure::Refused(status) => format!("the drive refused, status {status:#x}"),
        Failure::Length(length) => format!("length {length}"),
    }
}

fn explain(device: &Path, failure: &Failure) -> DriveError {
    let device = device.display();
    let detail = failure_detail(failure);
    DriveError::new(format!("No disc in {device}, or the disc has no table of contents. ({detail})"))
}

fn explain_audio(device: &Path, failure: &Failure) -> DriveError {
    let device = device.display();
    let detail = failure_detail(failure);
    DriveError::new(format!("The drive did not return the audio from {device}. ({detail})"))
}

fn explain_speed(device: &Path, failure: &Failure) -> DriveError {
    let device = device.display();
    let detail = failure_detail(failure);
    DriveError::new(format!("The drive did not accept a speed on {device}. ({detail})"))
}

fn explain_eject(device: &Path, failure: &Failure) -> DriveError {
    let device = device.display();
    let detail = failure_detail(failure);
    DriveError::new(format!("The drive did not open the tray on {device}. ({detail})"))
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

#[derive(Debug)]
enum Failure {
    Os(std::io::Error),
    /// The drive refused, and the kernel passed on only its status.
    Refused(i32),
    Incomplete {
        status: u8,
        host: u16,
        driver: u16,
        resid: i32,
        sense: Vec<u8>,
    },
    Length(usize),
}

/// O_RDONLY is 0. O_NONBLOCK on Linux.
const O_NONBLOCK: i32 = 0o4000;

/// The SCSI generic ioctl, and the two transfer directions this reader uses.
const SG_IO: u64 = 0x2285;
const SG_DXFER_NONE: i32 = -1;
const SG_DXFER_FROM_DEV: i32 = -3;

/// Sets the read speed, as a multiple of 1x.
const CDROM_SELECT_SPEED: u64 = 0x5322;
/// Locks the door, or with 0 unlocks it.
const CDROM_LOCKDOOR: u64 = 0x5329;
/// Opens the tray.
const CDROMEJECT: u64 = 0x5309;
const EJECT_TRIES: u32 = 10;
const EJECT_WAIT: std::time::Duration = std::time::Duration::from_millis(300);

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
    fn a_status_from_the_drive_is_a_refusal_not_an_errno() {
        assert!(super::answer(0).is_ok());
        assert!(matches!(super::answer(2), Err(super::Failure::Refused(2))));
    }

    /// A file is not a drive: the kernel says so, and it is not asked again.
    #[test]
    fn an_eject_that_is_refused_says_so() {
        let drive = super::Drive::open("/dev/null").unwrap();
        let started = std::time::Instant::now();
        let said = drive.eject().unwrap_err().to_string();
        assert!(said.starts_with("The drive did not open the tray on /dev/null."), "{said}");
        assert!(started.elapsed() < super::EJECT_WAIT);
    }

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

    #[test]
    fn a_refusal_is_sense_key_five_on_either_layout() {
        assert!(super::is_c2_refusal(0x02, &[0x70, 0x00, 0x05]));
        assert!(super::is_c2_refusal(0x02, &[0xF0, 0x00, 0x85]));
        assert!(super::is_c2_refusal(0x02, &[0x71, 0x00, 0x05]));
        assert!(super::is_c2_refusal(0x02, &[0x72, 0x05]));
        assert!(super::is_c2_refusal(0x02, &[0xF2, 0x45]));
        assert!(super::is_c2_refusal(0x02, &[0x73, 0x05]));
        assert!(!super::is_c2_refusal(0x02, &[0x70, 0x00, 0x03]));
        assert!(!super::is_c2_refusal(0x00, &[0x70, 0x00, 0x05]));
        assert!(!super::is_c2_refusal(0x02, &[0x80]));
        assert!(!super::is_c2_refusal(0x02, &[]));
        assert_eq!(super::sense_key(&[0x70, 0x00, 0x05]), Some(0x05));
        assert_eq!(super::sense_key(&[0x72, 0x05]), Some(0x05));
    }

    #[test]
    fn read_cd_asks_for_the_whole_sector_and_c2_when_wanted() {
        let plain = super::read_cd_cdb(0x0102_0304, 0x0005_0607, false);
        assert_eq!(plain, [0xBE, 0, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0xF8, 0, 0]);
        let c2 = super::read_cd_cdb(0, 24, true);
        assert_eq!(c2[0], 0xBE);
        assert_eq!(c2[8], 24);
        assert_eq!(c2[9], 0xFA);
        assert_eq!(super::audio_byte_len(24, true).unwrap(), 24 * (2352 + 294));
        assert_eq!(super::audio_byte_len(1, false).unwrap(), 2352);
        assert!(super::audio_byte_len(0, false).is_err());
        assert!(super::audio_byte_len(-1, true).is_err());
        assert!(matches!(super::read_audio_fd(-1, -1, 1, false), Err(super::Failure::Length(_))));
        assert!(matches!(super::read_audio_fd(-1, 0, 0, false), Err(super::Failure::Length(_))));
    }

    #[test]
    fn a_speed_is_the_kernels_multiple_and_nothing_lifts_it() {
        assert_eq!(super::speed_argument(Some(4)).unwrap(), 4);
        assert_eq!(super::speed_argument(None).unwrap(), 0);
        assert!(super::speed_argument(Some(0)).is_err());
        assert!(super::speed_argument(Some(-1)).is_err());
    }

    /// Reads the codes and gaps of the disc in DEADWAX_CODES's drive, twice,
    /// and prints them with the time each took. Both must agree.
    #[test]
    fn live_codes_when_asked() {
        let Ok(device) = std::env::var("DEADWAX_CODES") else {
            return;
        };
        let drive = super::Drive::open(&device).unwrap();
        let (toc, _) = drive.read_toc().unwrap();
        let read = || {
            let began = std::time::Instant::now();
            let codes = drive.read_codes(&toc, &mut || false).unwrap();
            println!("{:.1} s: {codes:?}", began.elapsed().as_secs_f64());
            codes
        };
        assert_eq!(read(), read());
    }

    /// Opens the drive only when both DEADWAX_DRIVE and DEADWAX_FLAC are set,
    /// so a table-of-contents check does not start a rip. The bytes are
    /// compared with the FLAC. DEADWAX_OFFSET defaults to 667 samples, the
    /// correction recorded for this firmware; the library takes the offset
    /// from the caller.
    #[test]
    fn live_read_track_when_asked() {
        let Ok(device) = std::env::var("DEADWAX_DRIVE") else {
            return;
        };
        let Ok(flac_path) = std::env::var("DEADWAX_FLAC") else {
            return;
        };
        if device.is_empty() || flac_path.is_empty() {
            return;
        }
        let number = std::env::var("DEADWAX_TRACK").ok().and_then(|text| text.parse().ok()).unwrap_or(1);
        let offset = std::env::var("DEADWAX_OFFSET").ok().and_then(|text| text.parse().ok()).unwrap_or(667);
        let path = std::path::Path::new(&device);
        let drive = super::Drive::open(path).expect("open");
        let (toc, _) = drive.read_toc().expect("toc");
        eprintln!(
            "identity={:?} track={number} offset={offset} tracks={} leadout={}",
            super::identity(path),
            toc.tracks().len(),
            toc.leadout_lsn()
        );
        let mut mark = 0i32;
        let mut progress = |done: i32, total: i32| {
            if done >= mark + 2000 || done == total {
                eprintln!("sectors {done} of {total}");
                let _ = std::io::Write::flush(&mut std::io::stderr());
                mark = done;
            }
        };
        let mut hooks =
            super::super::read::ReadHooks { progress: Some(&mut progress), ..super::super::read::ReadHooks::default() };
        let started = std::time::Instant::now();
        let (audio, report) = drive.read_track(&toc, number, offset, &mut hooks).expect("read");
        let flac = std::fs::read(&flac_path).expect("flac");
        let (pcm, info) = crate::flac::decode_pcm(&flac).expect("decode");
        eprintln!(
            "c2={:?} skips={} read_errors={} repairs={} elapsed={:?} flac_samples={} rate={}",
            report.c2,
            report.skips(),
            report.read_errors(),
            report.repairs(),
            started.elapsed(),
            info.total_samples,
            info.sample_rate
        );
        if pcm != audio {
            let shared = pcm.len().min(audio.len());
            let at = pcm[..shared].iter().zip(&audio[..shared]).position(|(left, right)| left != right);
            panic!(
                "track {number} differs from the FLAC ({} bytes and {} bytes, first different byte {at:?})",
                pcm.len(),
                audio.len()
            );
        }
    }

    /// Opens the drive only when DEADWAX_DRIVE and DEADWAX_ACCURATERIP are
    /// both set. The file is an AccurateRip database body the caller fetched;
    /// this test does not open a socket. DEADWAX_OFFSET_EXPECT, when set, is
    /// an offset the measurement must report. The library does not assume one.
    #[test]
    fn live_measure_offset_when_asked() {
        let Ok(device) = std::env::var("DEADWAX_DRIVE") else {
            return;
        };
        let Ok(bin_path) = std::env::var("DEADWAX_ACCURATERIP") else {
            return;
        };
        if device.is_empty() || bin_path.is_empty() {
            return;
        }
        let path = std::path::Path::new(&device);
        let drive = super::Drive::open(path).expect("open");
        let (toc, _) = drive.read_toc().expect("toc");
        let id = crate::accuraterip::AccurateRipId::of(&toc);
        let blocks = crate::accuraterip::parse(&std::fs::read(&bin_path).expect("accuraterip")).expect("parse");
        eprintln!(
            "identity={:?} disc={} track_count={} accuraterip={} pressings={}",
            super::identity(path),
            crate::disc_id::musicbrainz(&toc),
            toc.tracks().len(),
            id.file_name(),
            blocks.len()
        );
        if !blocks.iter().any(|block| block.id1 == id.id1 && block.id2 == id.id2 && block.cddb == id.cddb) {
            panic!("AccurateRip file is not this disc ({})", id.file_name());
        }
        let mut mark = 0i32;
        let mut progress = |done: i32, total: i32| {
            if done >= mark + 2000 || done == total {
                eprintln!("sectors {done} of {total}");
                let _ = std::io::Write::flush(&mut std::io::stderr());
                mark = done;
            }
        };
        let mut hooks =
            super::super::read::ReadHooks { progress: Some(&mut progress), ..super::super::read::ReadHooks::default() };
        let started = std::time::Instant::now();
        let (read, audio, report) = drive.read_offset_window(&toc, &mut hooks).expect("window");
        let mut offset_mark = 0i32;
        let mut offsets = |done: i32, total: i32| {
            if done >= offset_mark + 500 || done == total {
                eprintln!("offsets {done} of {total}");
                let _ = std::io::Write::flush(&mut std::io::stderr());
                offset_mark = done;
            }
        };
        let mut measure =
            super::super::MeasureHooks { progress: Some(&mut offsets), ..super::super::MeasureHooks::default() };
        let search = super::super::measure_offset(&read, &audio, &blocks, &mut measure).expect("measure");
        eprintln!(
            "track {} index {} pressings {} candidates {} c2={:?} skips={} read_errors={} repairs={} elapsed={:?}",
            search.track,
            read.track_index,
            search.pressings,
            search.candidates.len(),
            report.c2,
            report.skips(),
            report.read_errors(),
            report.repairs(),
            started.elapsed()
        );
        for candidate in &search.candidates {
            eprintln!("offset {} confidence {}", candidate.offset, candidate.confidence);
        }
        if let Ok(text) = std::env::var("DEADWAX_OFFSET_EXPECT")
            && let Ok(want) = text.parse::<i32>()
        {
            assert!(search.candidates.iter().any(|c| c.offset == want), "offset {want} was not among the matches");
        }
    }
}
