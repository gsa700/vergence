//! The erase itself, or the writing of an image, in processes of its own.
//!
//! The first ([`open_and_do`], `vdm disks-erase`) is root: it looks at the
//! drive once more, opens it for itself alone, asks the open drive whether it is
//! the one that was chosen, and starts the second with nothing but that drive.
//! The second ([`write`], `vdm disks-write`) gives up root and every way to open
//! or reach anything else, and only then works out and writes what goes on it.
//!
//! An image (`vdm disks-image`, `disks-image-write`) comes open from the program
//! that asked, over its own connection, which the first process has as its
//! standard input. The file is somebody's, and on whatever file system they have:
//! one that no longer answers holds for good any process that closes it. So a
//! third process ([`take`]) receives it, passes on only what is a plain file of
//! the right size on a file system of the kernel's own, and is not waited for.
//! The first then tells the program how far the second is, and hears its Cancel
//! ([`watched`]).
//!
//! All are this program started anew, so none holds anything of vdm's. How
//! it went is the exit code, and [`Ended`] its words.

use std::ffi::{c_int, c_ulong};
use std::fs::File;
use std::io::{Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use vergence_protocol::sock;

use super::write::{Plan, Wrong};
use super::{Erase, Job, Places, Step, WriteImage};
use crate::proto::{self, FromVdm};

/// The programs' names: vdm's first argument.
pub const OPEN: &str = "disks-erase";
pub const WRITE: &str = "disks-write";
pub const OPEN_IMAGE: &str = "disks-image";
pub const WRITE_IMAGE: &str = "disks-image-write";
pub const TAKE_IMAGE: &str = "disks-image-take";

/// How long the program has to hand over the image.
const HAND_OVER: Duration = Duration::from_secs(10);
/// A drive that takes nothing for this long is given up.
const STALLED: Duration = Duration::from_secs(300);

/// Said wherever the drive was changed and is not what was asked for.
pub const LOST: &str = "What was on it is lost, and it has to be erased before it can be used.";

/// How an erase ended, or the writing of an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Erased,
    /// Erased, but the kernel did not read the new table.
    ErasedUnseen,
    // Nothing was changed:
    Refused,
    InUse,
    Another,
    ReadOnly,
    CannotOpen,
    TooSmall,
    NotSafe,
    // It had begun:
    Removed,
    WriteFailed,
    ReadFailed,
    Differs,
    Crashed,
    // Of an image alone.
    Written,
    // Nothing was changed:
    NoImage,
    ImageAway,
    ImageChanged,
    NotBegun,
    // It had begun:
    Canceled,
    ImageFailed,
    Stalled,
}

impl Ended {
    pub const ALL: [Ended; 22] = [
        Ended::Erased,
        Ended::ErasedUnseen,
        Ended::Refused,
        Ended::InUse,
        Ended::Another,
        Ended::ReadOnly,
        Ended::CannotOpen,
        Ended::TooSmall,
        Ended::NotSafe,
        Ended::Removed,
        Ended::WriteFailed,
        Ended::ReadFailed,
        Ended::Differs,
        Ended::Crashed,
        Ended::Written,
        Ended::NoImage,
        Ended::ImageAway,
        Ended::ImageChanged,
        Ended::NotBegun,
        Ended::Canceled,
        Ended::ImageFailed,
        Ended::Stalled,
    ];

    /// From 40, clear of what a shell or a panic (101) ends with.
    pub fn code(self) -> i32 {
        match self {
            Ended::Erased => 0,
            other => 40 + other as i32,
        }
    }

    /// None: ended by a signal. A code that is none of these is a crash.
    pub fn from_code(code: Option<i32>) -> Ended {
        Ended::ALL.into_iter().find(|e| Some(e.code()) == code).unwrap_or(Ended::Crashed)
    }

    /// Whether the drive may not be as it was.
    pub fn begun(self) -> bool {
        use Ended::*;
        match self {
            Refused | InUse | Another | ReadOnly | CannotOpen | TooSmall | NotSafe => false,
            NoImage | ImageAway | ImageChanged | NotBegun => false,
            Erased | ErasedUnseen | Removed | WriteFailed | ReadFailed | Differs | Crashed => true,
            Written | Canceled | ImageFailed | Stalled => true,
        }
    }

    /// For the person who asked.
    pub fn told(self) -> Result<String, String> {
        let e = match self {
            Ended::Written => {
                return Ok("the image is on the drive, and it was read back and compared; it is safe to remove".into());
            }
            Ended::Erased => return Ok("the drive is erased".into()),
            Ended::ErasedUnseen => {
                return Ok("the drive is erased; unplug it and plug it in again to use it".into());
            }
            Ended::Refused => "The drive changed while you were asked. Nothing was changed on it.".to_string(),
            Ended::InUse => "The drive is still in use. Nothing was changed on it.".into(),
            Ended::Another => "This is not the drive that was chosen. Nothing was changed on it.".into(),
            Ended::ReadOnly => "The drive can only be read. Nothing was changed on it.".into(),
            Ended::CannotOpen => "The drive could not be opened. Nothing was changed on it.".into(),
            Ended::TooSmall => "The drive cannot hold a volume of that format. Nothing was changed on it.".into(),
            Ended::NotSafe => "It could not be started safely. Nothing was changed on the drive.".into(),
            Ended::Removed => format!("The drive was unplugged before it was finished. {LOST}"),
            Ended::WriteFailed => format!("The drive stopped taking what was written. {LOST}"),
            Ended::ReadFailed => format!("The drive could not be read back. {LOST}"),
            Ended::Differs => "The drive did not keep what was written to it. It is failing, or smaller than it says. \
                 Do not trust it with anything."
                .into(),
            // Not known: it may have ended before the first write.
            Ended::Crashed => {
                "It stopped unexpectedly. What was on the drive may be lost: erase it before you use it.".into()
            }
            Ended::NoImage => "The image could not be read. Nothing was changed on the drive.".into(),
            Ended::ImageAway => "The image is where it cannot be read from safely. Copy it to a folder on this \
                                 computer first. Nothing was changed on the drive."
                .into(),
            Ended::ImageChanged => "The image changed while you were asked. Nothing was changed on the drive.".into(),
            Ended::NotBegun => "Writing was canceled. Nothing was changed on the drive.".into(),
            Ended::Canceled => format!("Writing was canceled. {LOST}"),
            Ended::ImageFailed => format!("The image could not be read to its end. {LOST}"),
            // The drive, or where the image is.
            Ended::Stalled => format!("Writing stopped: nothing moved for five minutes. {LOST}"),
        };
        Err(e)
    }
}

/// This program anew, with these words and nothing of the environment.
pub(crate) fn anew(name: &str) -> Command {
    // The kernel's own link: right also when an update has replaced the file.
    let me =
        if cfg!(target_os = "linux") { "/proc/self/exe".into() } else { std::env::current_exe().unwrap_or_default() };
    let mut c = Command::new(me);
    c.arg(name).env_clear().current_dir("/");
    c.stdin(Stdio::null()).stdout(Stdio::null());
    c
}

/// Starts it; the caller reaps it and reads its code. An image is asked of
/// `program`, over its connection. What went wrong is also said on standard
/// error, which is vdm's log.
pub fn start(job: &Job, program: &UnixStream) -> Result<u32, String> {
    let failed = |e: std::io::Error| format!("it could not be started: {e}");
    let mut c = match job {
        Job::Erase(_) => anew(OPEN),
        Job::Write(_) => {
            let mut c = anew(OPEN_IMAGE);
            c.stdin(OwnedFd::from(program.try_clone().map_err(failed)?));
            c
        }
    };
    c.args(job.words()).spawn().map(|c| c.id()).map_err(failed)
}

fn said(what: &str, e: &dyn std::fmt::Display) {
    eprintln!("vdm: disks: {what}: {e}");
}

/// The first process.
pub fn open_and_do(action: &str, words: &[&str]) -> Ended {
    let job = match Job::parse(action, words) {
        Ok(j) => j,
        Err(e) => {
            said("not a request", &e);
            return Ended::Refused;
        }
    };
    let places = Places::system();
    if let Err(e) = super::look(&places, &job) {
        said("refused", &e);
        return Ended::Refused;
    }
    let image = match &job {
        Job::Erase(_) => None,
        Job::Write(w) => match asked_for(w) {
            Ok(i) => Some(i),
            Err(ended) => return ended,
        },
    };
    let (to, from, sector) = match open(&places, &job) {
        Ok(o) => o,
        Err((ended, why)) => {
            said("not opened", &why);
            return ended;
        }
    };
    let Ok(table) = to.try_clone() else { return Ended::CannotOpen };
    let mut writer = anew(if image.is_some() { WRITE_IMAGE } else { WRITE });
    writer.args(job.words()).stdin(to).stdout(from);
    let me = std::process::id().to_string();
    let ended = match image {
        None => ended_with(writer.arg(sector.to_string()).arg(me).status()),
        Some((program, image)) => watched(writer, &me, program, image),
    };
    if !ended.begun() {
        return ended;
    }
    let failed =
        matches!(ended, Ended::WriteFailed | Ended::ReadFailed | Ended::Differs | Ended::Crashed | Ended::Stalled);
    if failed && went(&places, &job) {
        return Ended::Removed;
    }
    // Also after a failure: what the kernel still shows is not there any more.
    match (read_table_again(&table), ended) {
        (Err(e), Ended::Erased) => {
            said("the new table was not read", &e);
            Ended::ErasedUnseen
        }
        _ => ended,
    }
}

fn ended_with(status: std::io::Result<ExitStatus>) -> Ended {
    match status {
        Ok(s) => {
            if let Some(signal) = s.signal() {
                said("the writer was ended by a signal", &signal);
            }
            Ended::from_code(s.code())
        }
        Err(e) => {
            said("the writer did not start", &e);
            Ended::NotSafe
        }
    }
}

/// What the program sends beside the image, and what [`take`] says of it.
pub const HERE: u8 = 1;

/// Asks the program for the image: its connection, and the file.
fn asked_for(ask: &WriteImage) -> Result<(UnixStream, File), Ended> {
    let none = |what: &'static str| {
        move |e: std::io::Error| {
            said(what, &e);
            Ended::NoImage
        }
    };
    let program = std::io::stdin().as_fd().try_clone_to_owned().map_err(none("no program"))?;
    let mut program = UnixStream::from(program);
    let _ = program.set_write_timeout(Some(Duration::from_secs(1)));
    let (ours, theirs) = UnixStream::pair().map_err(none("no connection"))?;
    let its = OwnedFd::from(program.try_clone().map_err(none("no program"))?);
    // Not waited for: see above. It ends when this process has.
    let _taker = anew(TAKE_IMAGE)
        .arg(ask.bytes().to_string())
        .stdin(its)
        .stdout(OwnedFd::from(theirs))
        .spawn()
        .map_err(none("the image's process did not start"))?;
    proto::send_from_vdm(&mut program, &FromVdm::HandOver).map_err(none("the program does not hear"))?;
    let _ = ours.set_read_timeout(Some(HAND_OVER + Duration::from_secs(5)));
    let (word, image) = received(&ours).map_err(none("no image came"))?;
    match (word, image) {
        (HERE, Some(image)) => Ok((program, File::from(image))),
        (other, _) => Err(match Ended::from_code(Some(i32::from(other))) {
            Ended::Crashed => Ended::NoImage,
            why => why,
        }),
    }
}

/// One byte, and the one open file that came beside it.
fn received(from: &UnixStream) -> std::io::Result<(u8, Option<OwnedFd>)> {
    let (mut word, mut files) = ([0u8; 1], std::collections::VecDeque::new());
    if sock::recv_with_fds(from, &mut word, &mut files, 2)? == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    let one = if files.len() == 1 { files.pop_front() } else { None };
    Ok((word[0], one))
}

/// The third process: the program's connection is its standard input, and the
/// first process's its standard output.
pub fn take(words: &[&str]) {
    let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
    let (Ok(program), Ok(first)) = (stdin.as_fd().try_clone_to_owned(), stdout.as_fd().try_clone_to_owned()) else {
        return;
    };
    let (program, first) = (UnixStream::from(program), UnixStream::from(first));
    let _ = program.set_read_timeout(Some(HAND_OVER));
    let (image, verdict) = match received(&program) {
        Ok((HERE, Some(image))) => {
            let image = File::from(image);
            let bytes = words.first().and_then(|w| super::number(w));
            let verdict = bytes.ok_or(Ended::NoImage).and_then(|bytes| fit(&image, bytes));
            (Some(image), verdict)
        }
        // The first byte of a Cancel, which came before it was asked for.
        Ok((0, None)) => (None, Err(Ended::NotBegun)),
        Ok(_) | Err(_) => (None, Err(Ended::NoImage)),
    };
    let _ = match (&image, verdict) {
        (Some(i), Ok(())) => sock::send_all(&first, &[HERE], &[i.as_raw_fd()]),
        (_, Err(why)) => sock::send_all(&first, &[why.code() as u8], &[]),
        (None, Ok(())) => Ok(()),
    };
    // Closed only now: that may be where it waits for good.
    drop(image);
}

/// Whether the image is a plain file of that size, open only for reading, on a file
/// system that answers for itself.
fn fit(image: &File, bytes: u64) -> Result<(), Ended> {
    // Before anything is asked of the file, which could wait for an answer.
    if !kernels_own(image) {
        return Err(Ended::ImageAway);
    }
    // One open for writing too could wait for its server when it is closed.
    if !only_read(image) {
        return Err(Ended::NoImage);
    }
    let m = image.metadata().map_err(|_| Ended::NoImage)?;
    if !m.is_file() {
        return Err(Ended::NoImage);
    }
    // Its first byte: one open only for writing gives none.
    std::os::unix::fs::FileExt::read_exact_at(image, &mut [0; 1], 0).map_err(|_| Ended::NoImage)?;
    if m.len() == bytes { Ok(()) } else { Err(Ended::ImageChanged) }
}

/// Whether the file is on a mount this process can see, and not on one that a
/// program answers for (FUSE).
fn kernels_own(f: &File) -> bool {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let info = read(&format!("/proc/self/fdinfo/{}", f.as_raw_fd()));
    let Some(mount) = info.lines().find_map(|l| l.strip_prefix("mnt_id:")) else { return false };
    mount_kind(&read("/proc/self/mountinfo"), mount.trim()).is_some_and(|k| !k.starts_with("fuse"))
}

fn mount_kind<'a>(mounts: &'a str, id: &str) -> Option<&'a str> {
    let (_, after) = mounts.lines().find(|l| l.split(' ').next() == Some(id))?.split_once(" - ")?;
    after.split(' ').next()
}

unsafe extern "C" {
    fn fcntl(fd: c_int, what: c_int, ...) -> c_int;
}

/// How an open file was opened: not for writing.
fn only_read(f: &File) -> bool {
    const F_GETFL: c_int = 3;
    // Of its flags, those that say reading (0), writing or both.
    const O_ACCMODE: c_int = 3;
    // SAFETY: asks about an open file, no memory passed.
    let flags = unsafe { fcntl(f.as_raw_fd(), F_GETFL) };
    flags != -1 && flags & O_ACCMODE == 0
}

/// Above the numbers the writer gives its own.
const ABOVE: c_int = 10;

/// The same open file under a number above [`ABOVE`], which a program started
/// from here gets too.
fn handed_on(f: &impl AsRawFd) -> std::io::Result<OwnedFd> {
    const F_DUPFD: c_int = 0;
    // SAFETY: a new number for an open file, ours from here.
    match unsafe { fcntl(f.as_raw_fd(), F_DUPFD, ABOVE) } {
        -1 => Err(std::io::Error::last_os_error()),
        n => Ok(unsafe { OwnedFd::from_raw_fd(n) }),
    }
}

/// Runs the writer of an image: tells the program how far it is, ends it when
/// the program says Cancel or the drive takes nothing any more. A program that
/// goes away does not end it. `me`: this process's number, for the writer.
pub fn watched(mut writer: Command, me: &str, mut program: UnixStream, image: File) -> Ended {
    let (mut heard, mut listening) = (Vec::new(), true);
    // Opening the drive can take some seconds: said in them, it is in time.
    let waits = sock::poll_readable(&[Some(program.as_raw_fd())], Some(Duration::ZERO));
    if waits.is_ok_and(|w| w[0]) {
        match cancel(&program, &mut heard) {
            Some(true) => return Ended::NotBegun,
            Some(false) => listening = false,
            None => {}
        }
    }
    let begun = sock::pipe().and_then(|(ours, theirs)| {
        let (image, theirs) = (handed_on(&image)?, handed_on(&theirs)?);
        let numbers = [&image, &theirs].map(|f| f.as_raw_fd().to_string());
        Ok((File::from(ours), writer.args(numbers).arg(me).spawn()?))
    });
    drop(image);
    let (mut pipe, mut child) = match begun {
        Ok(b) => b,
        Err(e) => return ended_with(Err(e)),
    };
    let (mut frames, mut step) = (Vec::new(), None);
    let (mut moved, mut told) = (Instant::now(), None::<Instant>);
    let mut stopped = None;
    while stopped.is_none() {
        let on = [Some(pipe.as_raw_fd()), listening.then(|| program.as_raw_fd())];
        let Ok(ready) = sock::poll_readable(&on, Some(Duration::from_secs(1))) else {
            stopped = Some(Ended::Crashed);
            break;
        };
        if ready[0] {
            let mut some = [0; 9 * 64];
            match pipe.read(&mut some) {
                // It has ended.
                Ok(0) | Err(_) => break,
                Ok(n) => frames.extend(&some[..n]),
            }
            moved = Instant::now();
            let whole = frames.len() / 9 * 9;
            if let Some((now, done)) = frames[..whole].as_chunks().0.last().and_then(far) {
                let due = step != Some(now) || told.is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
                step = Some(now);
                // One that does not read is not told again.
                if due && listening {
                    told = Some(moved);
                    listening = proto::send_from_vdm(&mut program, &FromVdm::Progress { step: now, done }).is_ok();
                }
            }
            frames.drain(..whole);
        }
        if ready[1] && listening {
            match cancel(&program, &mut heard) {
                Some(true) if step < Some(Step::Finishing) => stopped = Some(Ended::Canceled),
                Some(_) => listening = false,
                None => {}
            }
        }
        if moved.elapsed() > STALLED {
            stopped = Some(Ended::Stalled);
        }
    }
    if stopped.is_some() {
        let _ = child.kill();
    }
    let status = child.wait();
    match stopped {
        // Unless it was done already.
        Some(why) if !matches!(&status, Ok(s) if s.code() == Some(Ended::Written.code())) => why,
        _ => ended_with(status),
    }
}

/// How far the writer is: its step, then how many bytes.
fn far([step, done @ ..]: &[u8; 9]) -> Option<(Step, u64)> {
    Some((Step::from_number(*step)?, u64::from_be_bytes(*done)))
}

/// What the program sent while the image is written: Some(true) for a Cancel,
/// Some(false) when it is not listened to any more, None: not whole yet.
fn cancel(mut program: &UnixStream, heard: &mut Vec<u8>) -> Option<bool> {
    let mut some = [0; 3];
    match program.read(&mut some[..3 - heard.len()]) {
        Ok(0) | Err(_) => return Some(false),
        Ok(n) => heard.extend(&some[..n]),
    }
    (heard.len() == 3).then(|| *heard == proto::CANCEL)
}

/// Whether the drive was taken out. A write to it fails a moment before the
/// kernel lets go of it, so it is given two seconds.
fn went(at: &Places, job: &Job) -> bool {
    let ask = job.drive();
    let file = at.sys.join("block").join(&ask.disk).join("diskseq");
    for _ in 0..40 {
        if !std::fs::read_to_string(&file).is_ok_and(|s| s.trim() == ask.sequence.to_string()) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

#[cfg(target_os = "linux")]
mod asks {
    //! linux/fs.h.
    use std::ffi::c_ulong;
    pub const BLKRRPART: c_ulong = 0x125F;
    pub const BLKROGET: c_ulong = 0x125E;
    pub const BLKSSZGET: c_ulong = 0x1268;
    pub const BLKGETSIZE64: c_ulong = 0x8008_1272;
    pub const BLKGETDISKSEQ: c_ulong = 0x8008_1280;
}

unsafe extern "C" {
    fn ioctl(fd: c_int, what: c_ulong, ...) -> c_int;
}

#[cfg(target_os = "linux")]
fn number(f: &File, what: c_ulong) -> std::io::Result<u64> {
    // Some of these write 32 bits and some 64: zeros first, and room for both.
    let mut n = [0u8; 8];
    // SAFETY: each writes at most eight bytes, there.
    if unsafe { ioctl(f.as_raw_fd(), what, n.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(match what {
        asks::BLKROGET | asks::BLKSSZGET => u64::from(u32::from_ne_bytes([n[0], n[1], n[2], n[3]])),
        _ => u64::from_ne_bytes(n),
    })
}

#[cfg(target_os = "linux")]
fn read_table_again(f: &File) -> std::io::Result<()> {
    // SAFETY: takes nothing.
    if unsafe { ioctl(f.as_raw_fd(), asks::BLKRRPART) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn read_table_again(_: &File) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// The drive for writing, held by this process alone; the drive for reading
/// back, past the kernel's memory of it; and its sector size.
#[cfg(target_os = "linux")]
fn open(at: &Places, job: &Job) -> Result<(File, File, u32), (Ended, String)> {
    let ask = job.drive();
    const O_EXCL: i32 = 0o200;
    const O_DSYNC: i32 = 0o10000;
    // ARM has these two at places of its own.
    #[cfg(not(any(target_arch = "arm", target_arch = "aarch64")))]
    const O_NOFOLLOW: i32 = 0o400000;
    #[cfg(not(any(target_arch = "arm", target_arch = "aarch64")))]
    const O_DIRECT: i32 = 0o40000;
    #[cfg(any(target_arch = "arm", target_arch = "aarch64"))]
    const O_NOFOLLOW: i32 = 0o100000;
    #[cfg(any(target_arch = "arm", target_arch = "aarch64"))]
    const O_DIRECT: i32 = 0o200000;
    let path = Path::new("/dev").join(&ask.disk);
    let failed = |e: std::io::Error| {
        let ended = match e.raw_os_error() {
            Some(16) => Ended::InUse,         // EBUSY
            Some(13 | 30) => Ended::ReadOnly, // EACCES (the kernel's for a locked card), EROFS
            _ => Ended::CannotOpen,
        };
        (ended, e.to_string())
    };
    // On a block device O_EXCL is refused while it, or a part of it, is mounted
    // or built on, and holds those off while it is open.
    // O_DSYNC: each write is on the drive before the next, so that none waits in
    // memory and lands on another card put in the reader meanwhile.
    let flags = O_EXCL | O_NOFOLLOW | O_DSYNC;
    let to = std::fs::OpenOptions::new().write(true).custom_flags(flags).open(&path).map_err(failed)?;
    let from =
        std::fs::OpenOptions::new().read(true).custom_flags(O_DIRECT | O_NOFOLLOW).open(&path).map_err(failed)?;
    let number_in_sys = std::fs::read_to_string(at.sys.join("block").join(&ask.disk).join("dev")).map_err(failed)?;
    for f in [&to, &from] {
        let m = f.metadata().map_err(failed)?;
        if !m.file_type().is_block_device()
            || number_in_sys.trim() != device_number(&m)
            || number(f, asks::BLKGETDISKSEQ).map_err(failed)? != ask.sequence
            || number(f, asks::BLKGETSIZE64).map_err(failed)? != ask.bytes
        {
            return Err((Ended::Another, "another drive is there now".into()));
        }
    }
    if number(&to, asks::BLKROGET).map_err(failed)? != 0 {
        return Err((Ended::ReadOnly, "it can only be read".into()));
    }
    let sector = number(&to, asks::BLKSSZGET).map_err(failed)?;
    // O_EXCL does not see a program that merely has it open, and what that one
    // still writes would land in the new volume. The kernel reads the table
    // again only when no part of the drive is open to anyone (a loop device
    // too); the drive itself is looked for in every process.
    // Any other error than EBUSY says nothing about that: a first sector that
    // cannot be read is a reason to erase, and writing often mends it.
    const EBUSY: i32 = 16;
    settles(|| read_table_again(&to).err().and_then(|e| e.raw_os_error()) != Some(EBUSY))
        .and_then(|_| settles(|| !opened_elsewhere(at, job)))
        .ok_or((Ended::InUse, "a program has it open".into()))?;
    Ok((to, from, sector as u32))
}

/// Tried for three seconds: udev and its like open a drive for a moment
/// whenever something about it changes.
#[cfg(target_os = "linux")]
fn settles(done: impl Fn() -> bool) -> Option<()> {
    for _ in 0..30 {
        if done() {
            return Some(());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    None
}

/// Whether another process has the drive or a part of it open; also when that
/// cannot be found out. By the name each open file has in /proc, which asks
/// nothing of the file systems they are on: a network drive whose server is
/// gone would hold this process, and with it sleep and shutdown, for good.
#[cfg(target_os = "linux")]
fn opened_elsewhere(at: &Places, job: &Job) -> bool {
    let ask = job.drive();
    let Some(parts) = super::parts(&at.sys.join("block").join(&ask.disk), &ask.disk) else { return true };
    let Ok(all) = std::fs::read_dir("/proc") else { return true };
    let me = std::process::id().to_string();
    all.flatten()
        .filter(|p| p.file_name().to_str().is_some_and(|n| n != me && n.bytes().all(|c| c.is_ascii_digit())))
        // A process that ends meanwhile has nothing open.
        .filter_map(|p| std::fs::read_dir(p.path().join("fd")).ok())
        .flat_map(|fds| fds.flatten())
        .filter_map(|f| std::fs::read_link(f.path()).ok())
        .any(|open| parts.iter().any(|p| open == Path::new("/dev").join(&p.name)))
}

/// A device's number as /sys has it, "8:17".
#[cfg(target_os = "linux")]
fn device_number(m: &std::fs::Metadata) -> String {
    format!("{}:{}", m.rdev() >> 8 & 0xFFF, m.rdev() & 0xFF | m.rdev() >> 12 & 0xF_FF00)
}

#[cfg(not(target_os = "linux"))]
fn open(_: &Places, _: &Job) -> Result<(File, File, u32), (Ended, String)> {
    let _ = (std::fs::OpenOptions::new().custom_flags(0), Path::new("/"));
    Err((Ended::CannotOpen, "not on this system yet".into()))
}

/// The second process: the drive for writing is its standard input, and for
/// reading its standard output. The last two words are the sector size and the
/// first process's number: without that one it does not go on, as nobody would
/// hear how it ended or keep the computer awake.
pub fn write(words: &[&str]) -> Ended {
    let [words @ .., sector, parent] = words else { return Ended::Refused };
    let (Ok(ask), Ok(sector), Ok(parent)) = (Erase::parse(words), sector.parse::<u32>(), parent.parse::<u32>()) else {
        return Ended::Refused;
    };
    let mut random = [0u8; 40];
    if File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut random)).is_err() {
        return Ended::NotSafe;
    }
    if let Err(what) = confine(Some(parent), 3) {
        said("nothing was written; could not be set", &what);
        return Ended::NotSafe;
    }
    let plan = match Plan::new(&ask, sector, random) {
        Ok(p) => p,
        Err(_) => return Ended::TooSmall,
    };
    // SAFETY: the standard two, which nothing else here uses. Never closed: the
    // process ends next, and closing one asks the system more than is allowed.
    let [mut to, mut from] = unsafe { [0, 1].map(|n| ManuallyDrop::new(File::from_raw_fd(n))) };
    super::write::erase(&mut *to, &mut *from, &plan).map_or_else(ended_wrong, |()| Ended::Erased)
}

fn ended_wrong(w: Wrong) -> Ended {
    match w {
        Wrong::Write(_) => Ended::WriteFailed,
        Wrong::Read => Ended::ReadFailed,
        Wrong::Differs => Ended::Differs,
        Wrong::NoImage => Ended::NoImage,
        Wrong::Image => Ended::ImageFailed,
    }
}

/// The second process with an image: the drive as in [`write`], and the last
/// words are the numbers of the image and of the pipe it tells how far it is,
/// then the first process's.
pub fn write_image(words: &[&str]) -> Ended {
    let [words @ .., image, pipe, parent] = words else { return Ended::Refused };
    let (Ok(ask), Ok(image), Ok(pipe), Ok(parent)) =
        (WriteImage::parse(words), image.parse::<c_int>(), pipe.parse::<c_int>(), parent.parse::<u32>())
    else {
        return Ended::Refused;
    };
    unsafe extern "C" {
        fn dup2(from: c_int, to: c_int) -> c_int;
    }
    // At 3 and 4, all above is closed next. SAFETY: two open files under
    // numbers nothing here uses.
    if image < ABOVE || pipe < ABOVE || unsafe { dup2(image, 3) } != 3 || unsafe { dup2(pipe, 4) } != 4 {
        return Ended::NotSafe;
    }
    if let Err(what) = confine(Some(parent), 5) {
        said("nothing was written; could not be set", &what);
        return Ended::NotSafe;
    }
    // SAFETY: as in `write`.
    let [mut to, mut from, image, mut pipe] = unsafe { [0, 1, 3, 4].map(|n| ManuallyDrop::new(File::from_raw_fd(n))) };
    let tell = |step: Step, done: u64| {
        let mut frame = [step as u8; 9];
        frame[1..].copy_from_slice(&done.to_be_bytes());
        // Nobody hears it: then the first process has ended, and this one with it.
        let _ = pipe.write_all(&frame);
    };
    super::write::image(&mut *to, &mut *from, ask.drive.bytes, &*image, ask.image, tell)
        .map_or_else(ended_wrong, |()| Ended::Written)
}

/// For the tests: confined as the writer is, then a file opened, which must be
/// the end of this process.
pub fn try_to_escape() -> i32 {
    if confine(None, 3).is_err() {
        return 3;
    }
    i32::from(File::open("/dev/null").is_ok())
}

/// From here this process has its first `files` descriptors and memory: no root, no
/// other account's rights, and no system call that opens, connects, starts or
/// signals anything. Any other call ends it.
#[cfg(target_os = "linux")]
fn confine(parent: Option<u32>, files: u32) -> Result<(), &'static str> {
    use std::ffi::c_long;
    unsafe extern "C" {
        fn setgroups(n: usize, list: *const u32) -> c_int;
        fn setgid(gid: u32) -> c_int;
        fn setuid(uid: u32) -> c_int;
        fn setrlimit(resource: c_int, rlim: *const [u64; 2]) -> c_int;
        fn prctl(option: c_int, a: c_long, b: c_long, c: c_long, d: c_long) -> c_int;
        fn syscall(n: i64, ...) -> i64;
    }
    /// "nobody", which owns nothing.
    const NOBODY: u32 = 65534;
    // Not root (a test): it has no more than its account's to give up.
    if crate::sys::euid() == 0 {
        // SAFETY: plain numbers and an empty list. setuid(0) must fail now.
        let dropped = unsafe {
            setgroups(0, std::ptr::null()) == 0 && setgid(NOBODY) == 0 && setuid(NOBODY) == 0 && setuid(0) != 0
        };
        if !dropped {
            return Err("an account without rights");
        }
    }
    if let Some(parent) = parent {
        // Killed when the first process ends. PR_SET_PDEATHSIG is 1, SIGKILL 9;
        // after the change of account, which forgets it. SAFETY: plain numbers.
        let set = unsafe { prctl(1, 9, 0, 0, 0) } == 0;
        if !set || std::os::unix::process::parent_id() != parent {
            return Err("an end with the process that started it");
        }
    }
    // SAFETY: close_range(2), 436 on every processor: all but those.
    if unsafe { syscall(436, files, u32::MAX, 0u32) } != 0 {
        return Err("the open files");
    }
    // Core files, open files, memory: RLIMIT_CORE 4, NOFILE 7, AS 9.
    for (what, most) in [(4, 0), (7, u64::from(files)), (9, 2 << 30)] {
        // SAFETY: a limit we own.
        if unsafe { setrlimit(what, &[most, most]) } != 0 {
            return Err("a limit");
        }
    }
    // SAFETY: PR_SET_NO_NEW_PRIVS is 38; plain numbers.
    if unsafe { prctl(38, 1, 0, 0, 0) } != 0 {
        return Err("no-new-privileges");
    }
    let Some((processor, calls)) = CALLS else { return Err("a list of system calls for this processor") };
    #[repr(C)]
    struct Step(u16, u8, u8, u32);
    #[repr(C)]
    struct Program(u16, *const Step);
    const KILL: u32 = 0x8000_0000;
    const ALLOW: u32 = 0x7FFF_0000;
    // Load the processor (at 4), then the call (at 0); 0x15 jumps if equal.
    let mut steps = vec![Step(0x20, 0, 0, 4), Step(0x15, 1, 0, processor), Step(0x06, 0, 0, KILL), Step(0x20, 0, 0, 0)];
    for call in calls {
        steps.extend([Step(0x15, 0, 1, *call), Step(0x06, 0, 0, ALLOW)]);
    }
    steps.push(Step(0x06, 0, 0, KILL));
    let program = Program(steps.len() as u16, steps.as_ptr());
    // SAFETY: PR_SET_SECCOMP 22, SECCOMP_MODE_FILTER 2; the kernel copies the
    // program before it returns.
    if unsafe { prctl(22, 2, (&raw const program) as c_long, 0, 0) } != 0 {
        return Err("the filter of system calls");
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn confine(_: Option<u32>, _: u32) -> Result<(), &'static str> {
    Err("a sandbox (none on this system yet)")
}

/// The processor as the filter is told it, and what the writer may call:
/// read, write, close, lseek, fsync, mmap, mprotect, munmap, brk,
/// rt_sigprocmask, rt_sigreturn, mremap, madvise, exit, sigaltstack, futex,
/// clock_gettime, exit_group, getrandom, pread64.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const CALLS: Option<(u32, &[u32])> =
    Some((0xC000_003E, &[0, 1, 3, 8, 74, 9, 10, 11, 12, 14, 15, 25, 28, 60, 131, 202, 228, 231, 318, 17]));
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const CALLS: Option<(u32, &[u32])> =
    Some((0xC000_00B7, &[63, 64, 57, 62, 82, 222, 226, 215, 214, 135, 139, 216, 233, 93, 132, 98, 113, 94, 278, 67]));
#[cfg(all(target_os = "linux", not(any(target_arch = "x86_64", target_arch = "aarch64"))))]
const CALLS: Option<(u32, &[u32])> = None;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_mount_is_known_by_its_number() {
        let mounts = "30 1 8:2 / / rw,noatime shared:1 - ext4 /dev/sda2 rw\n\
                      130 30 0:60 / /media/a\\040-\\040b rw shared:9 - fuse.sshfs host:/ rw\n";
        assert_eq!(mount_kind(mounts, "30"), Some("ext4"));
        assert_eq!(mount_kind(mounts, "130"), Some("fuse.sshfs"));
        assert_eq!(mount_kind(mounts, "13"), None);
    }

    #[test]
    fn an_ending_is_known_by_its_code() {
        for e in Ended::ALL {
            assert_eq!(Ended::from_code(Some(e.code())), e);
            let words = match e.told() {
                Ok(w) | Err(w) => w,
            };
            let unchanged = words.contains("Nothing was changed");
            assert_eq!(unchanged, !e.begun(), "{e:?} says whether the drive was changed: {words}");
        }
        for code in [None, Some(1), Some(101), Some(39), Some(62)] {
            assert_eq!(Ended::from_code(code), Ended::Crashed);
        }
    }
}
