//! The erase itself, in two processes of its own.
//!
//! The first ([`open_and_erase`], `vdm disks-erase`) is root: it looks at the
//! drive once more, opens it for itself alone, asks the open drive whether it is
//! the one that was chosen, and starts the second with nothing but that drive.
//! The second ([`write`], `vdm disks-write`) gives up root and every way to open
//! or reach anything else, and only then works out and writes what goes on it.
//!
//! Both are this program started anew, so neither holds anything of vdm's. How
//! it went is the exit code, and [`Ended`] its words.

use std::ffi::{c_int, c_ulong};
use std::fs::File;
use std::io::Read;
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Stdio};

use super::write::{Plan, Wrong};
use super::{Erase, Places};

/// The two programs' names: vdm's first argument.
pub const OPEN: &str = "disks-erase";
pub const WRITE: &str = "disks-write";

/// How an erase ended.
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
}

impl Ended {
    const ALL: [Ended; 14] = [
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

    fn begun(self) -> bool {
        self as i32 >= Ended::Removed as i32 || matches!(self, Ended::Erased | Ended::ErasedUnseen)
    }

    /// For the person who asked.
    pub fn told(self) -> Result<String, String> {
        const AGAIN: &str = "What was on it is lost, and it cannot be used until it is erased again.";
        let e = match self {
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
            Ended::NotSafe => "The erase could not be started safely. Nothing was changed on the drive.".into(),
            Ended::Removed => format!("The drive was unplugged before it was finished. {AGAIN}"),
            Ended::WriteFailed => format!("The drive stopped taking what was written. {AGAIN}"),
            Ended::ReadFailed => format!("The drive could not be read back. {AGAIN}"),
            Ended::Differs => "The drive did not keep what was written to it. It is failing, or smaller than it says. \
                 Do not trust it with anything."
                .into(),
            // Not known: it may have ended before the first write.
            Ended::Crashed => "Erasing stopped unexpectedly. What was on the drive may be lost: erase it again \
                               before you use it."
                .into(),
        };
        Err(e)
    }
}

/// This program anew, with these words and nothing of the environment.
fn anew(name: &str, ask: &Erase) -> Command {
    // The kernel's own link: right also when an update has replaced the file.
    let me =
        if cfg!(target_os = "linux") { "/proc/self/exe".into() } else { std::env::current_exe().unwrap_or_default() };
    let mut c = Command::new(me);
    c.arg(name).args(ask.words()).env_clear().current_dir("/");
    c.stdin(Stdio::null()).stdout(Stdio::null());
    c
}

/// Starts the erase; the caller reaps it and reads its code. What went wrong is
/// also said on standard error, which is vdm's log.
pub fn start(ask: &Erase) -> Result<u32, String> {
    anew(OPEN, ask).spawn().map(|c| c.id()).map_err(|e| format!("the erase could not be started: {e}"))
}

/// The first process.
pub fn open_and_erase(words: &[&str]) -> Ended {
    let said = |what: &str, e: &dyn std::fmt::Display| eprintln!("vdm: erase: {what}: {e}");
    let ask = match Erase::parse(words) {
        Ok(a) => a,
        Err(e) => {
            said("not a request", &e);
            return Ended::Refused;
        }
    };
    let places = Places::system();
    if let Err(e) = super::look(&places, &ask) {
        said("refused", &e);
        return Ended::Refused;
    }
    let (to, from, sector) = match open(&places, &ask) {
        Ok(o) => o,
        Err((ended, why)) => {
            said("not opened", &why);
            return ended;
        }
    };
    let Ok(table) = to.try_clone() else { return Ended::CannotOpen };
    let status =
        anew(WRITE, &ask).arg(sector.to_string()).arg(std::process::id().to_string()).stdin(to).stdout(from).status();
    let ended = match status {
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
    };
    if !ended.begun() {
        return ended;
    }
    if ended != Ended::Erased && went(&places, &ask) {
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

/// Whether the drive was taken out. A write to it fails a moment before the
/// kernel lets go of it, so it is given two seconds.
fn went(at: &Places, ask: &Erase) -> bool {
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
fn open(at: &Places, ask: &Erase) -> Result<(File, File, u32), (Ended, String)> {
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
        .and_then(|_| settles(|| !opened_elsewhere(at, ask)))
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
fn opened_elsewhere(at: &Places, ask: &Erase) -> bool {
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
fn open(_: &Places, _: &Erase) -> Result<(File, File, u32), (Ended, String)> {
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
    if let Err(what) = confine(Some(parent)) {
        eprintln!("vdm: erase: {what} could not be set; nothing was written");
        return Ended::NotSafe;
    }
    let plan = match Plan::new(&ask, sector, random) {
        Ok(p) => p,
        Err(_) => return Ended::TooSmall,
    };
    // SAFETY: the standard two, which nothing else here uses. Never closed: the
    // process ends next, and closing one asks the system more than is allowed.
    let [mut to, mut from] = unsafe { [0, 1].map(|n| ManuallyDrop::new(File::from_raw_fd(n))) };
    match super::write::erase(&mut *to, &mut *from, &plan) {
        Ok(()) => Ended::Erased,
        Err(Wrong::Write(_)) => Ended::WriteFailed,
        Err(Wrong::Read) => Ended::ReadFailed,
        Err(Wrong::Differs) => Ended::Differs,
    }
}

/// For the tests: confined as the writer is, then a file opened, which must be
/// the end of this process.
pub fn try_to_escape() -> i32 {
    if confine(None).is_err() {
        return 3;
    }
    i32::from(File::open("/dev/null").is_ok())
}

/// From here this process has its standard descriptors and memory: no root, no
/// other account's rights, and no system call that opens, connects, starts or
/// signals anything. Any other call ends it.
#[cfg(target_os = "linux")]
fn confine(parent: Option<u32>) -> Result<(), &'static str> {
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
    // SAFETY: close_range(2), 436 on every processor: all but the standard three.
    if unsafe { syscall(436, 3u32, u32::MAX, 0u32) } != 0 {
        return Err("the open files");
    }
    // Core files, open files, memory: RLIMIT_CORE 4, NOFILE 7, AS 9.
    for (what, most) in [(4, 0), (7, 3), (9, 2 << 30)] {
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
fn confine(_: Option<u32>) -> Result<(), &'static str> {
    Err("a sandbox (none on this system yet)")
}

/// The processor as the filter is told it, and what the writer may call:
/// read, write, close, lseek, fsync, mmap, mprotect, munmap, brk,
/// rt_sigprocmask, rt_sigreturn, mremap, madvise, exit, sigaltstack, futex,
/// clock_gettime, exit_group, getrandom.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const CALLS: Option<(u32, &[u32])> =
    Some((0xC000_003E, &[0, 1, 3, 8, 74, 9, 10, 11, 12, 14, 15, 25, 28, 60, 131, 202, 228, 231, 318]));
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const CALLS: Option<(u32, &[u32])> =
    Some((0xC000_00B7, &[63, 64, 57, 62, 82, 222, 226, 215, 214, 135, 139, 216, 233, 93, 132, 98, 113, 94, 278]));
#[cfg(all(target_os = "linux", not(any(target_arch = "x86_64", target_arch = "aarch64"))))]
const CALLS: Option<(u32, &[u32])> = None;

#[cfg(test)]
mod tests {
    use super::*;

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
        for code in [None, Some(1), Some(101), Some(39), Some(54)] {
            assert_eq!(Ended::from_code(code), Ended::Crashed);
        }
    }
}
