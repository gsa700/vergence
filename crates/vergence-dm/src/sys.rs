//! The system calls VDM's parts share, declared here (no libc crate): the
//! peer of a local socket, memory that stays out of swap and core files, a
//! process no debugger of the same user can attach to, no core files.
//! Each says what it relies on; Linux and FreeBSD differ where marked.

#[cfg(target_os = "linux")]
use std::ffi::c_long;
use std::ffi::{c_int, c_void};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

unsafe extern "C" {
    fn getuid() -> u32;
    fn geteuid() -> u32;
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
    fn mlock(addr: *const c_void, len: usize) -> c_int;
    fn munlock(addr: *const c_void, len: usize) -> c_int;
    fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
    fn setrlimit(resource: c_int, rlim: *const [u64; 2]) -> c_int;
    #[cfg(target_os = "linux")]
    fn prctl(option: c_int, arg2: c_long, arg3: c_long, arg4: c_long, arg5: c_long) -> c_int;
    #[cfg(target_os = "freebsd")]
    fn procctl(idtype: c_int, id: i64, cmd: c_int, data: *mut c_void) -> c_int;
    #[cfg(not(target_os = "linux"))]
    fn getpeereid(fd: c_int, euid: *mut u32, egid: *mut u32) -> c_int;
    fn getsockopt(fd: c_int, level: c_int, name: c_int, val: *mut c_void, len: *mut u32) -> c_int;
    fn getgrouplist(name: *const std::ffi::c_char, gid: u32, groups: *mut u32, n: *mut c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn poll(fds: *mut [i32; 2], n: u64, timeout: c_int) -> c_int;
}

pub fn uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { getuid() }
}

pub fn euid() -> u32 {
    // SAFETY: geteuid cannot fail.
    unsafe { geteuid() }
}

/// The connecting process's effective uid, as the kernel recorded it when it
/// connected (threat model T7: never a name sent in a request). getpeereid on
/// FreeBSD; SO_PEERCRED on Linux, where glibc has no getpeereid.
pub fn peer_uid(stream: &UnixStream) -> Option<u32> {
    #[cfg(not(target_os = "linux"))]
    {
        let (mut uid, mut gid) = (u32::MAX, u32::MAX);
        // SAFETY: two out-parameters we own; the fd is the stream's.
        (unsafe { getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } == 0 && uid != u32::MAX).then_some(uid)
    }
    #[cfg(target_os = "linux")]
    {
        // struct ucred { pid_t pid; uid_t uid; gid_t gid; }; SOL_SOCKET 1, SO_PEERCRED 17.
        let mut buf = [0u8; 12];
        let mut len = buf.len() as u32;
        // SAFETY: a buffer of the size we pass; the fd is the stream's.
        let ok = unsafe { getsockopt(stream.as_raw_fd(), 1, 17, buf.as_mut_ptr().cast(), &mut len) } == 0;
        (ok && len == 12).then(|| u32::from_ne_bytes([buf[4], buf[5], buf[6], buf[7]]))
    }
}

/// The connecting process's pid, as the kernel recorded it: Linux's struct
/// ucred (pid first); FreeBSD's struct xucred from LOCAL_PEERCRED (SOL_LOCAL
/// 0, option 1): cr_version, cr_uid, cr_ngroups, `cr_groups[16]`, then a
/// pointer-sized union holding cr_pid at byte 80 (FreeBSD 13 and later).
pub fn peer_pid(stream: &UnixStream) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        let mut buf = [0u8; 12];
        let mut len = buf.len() as u32;
        // SAFETY: a buffer of the size we pass; the fd is the stream's.
        let ok = unsafe { getsockopt(stream.as_raw_fd(), 1, 17, buf.as_mut_ptr().cast(), &mut len) } == 0;
        (ok && len == 12).then(|| u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]])).filter(|p| *p > 0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut buf = [0u8; 88];
        let mut len = buf.len() as u32;
        // SAFETY: a struct xucred's size, ours; the fd is the stream's.
        let ok = unsafe { getsockopt(stream.as_raw_fd(), 0, 1, buf.as_mut_ptr().cast(), &mut len) } == 0;
        (ok && len as usize >= 84).then(|| u32::from_ne_bytes([buf[80], buf[81], buf[82], buf[83]])).filter(|p| *p > 0)
    }
}

/// Whether process `pid` has a virtual terminal (a console of this machine)
/// as its controlling terminal: so it was started by someone at the machine,
/// not over ssh or from cron (security review, finding 4). Linux:
/// `/proc/<pid>/stat`'s tty_nr, major 4 and minor 1 to 63; FreeBSD: ps's tt
/// column ("v0" for ttyv0).
pub fn on_console(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { return false };
        let Some(after) = stat.rfind(')').map(|i| &stat[i + 1..]) else { return false };
        // After the name: state, ppid, pgrp, session, tty_nr.
        let Some(tty) = after.split_whitespace().nth(4).and_then(|t| t.parse::<u64>().ok()) else { return false };
        let major = (tty >> 8) & 0xfff;
        let minor = (tty & 0xff) | ((tty >> 12) & 0xfff00);
        major == 4 && (1..=63).contains(&minor)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let out =
            std::process::Command::new("/bin/ps").args(["-o", "tt=", "-p", &pid.to_string()]).env_clear().output();
        out.ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .is_some_and(|t| t.len() >= 2 && t.starts_with('v') && t[1..].chars().all(|c| c.is_ascii_hexdigit()))
    }
}

/// An account's groups (its own gid among them), read before a fork so the
/// child only calls setgroups: name lookups after PAM may not be safe in a
/// forked child (a module may have started threads).
pub fn groups_of(name: &str, gid: u32) -> Vec<u32> {
    let Ok(c) = std::ffi::CString::new(name) else { return vec![gid] };
    let mut n: c_int = 64;
    loop {
        let mut list = vec![0u32; n as usize];
        let want = n;
        // SAFETY: a list of n gids and its length, both ours.
        let r = unsafe { getgrouplist(c.as_ptr(), gid, list.as_mut_ptr(), &mut n) };
        if r >= 0 {
            list.truncate(n.max(0) as usize);
            return list;
        }
        if n <= want {
            n = want * 2;
        }
        if n > 65536 {
            return vec![gid];
        }
    }
}

/// Close each of `fds` but those in `keep` (in a forked child: vdm's sockets
/// and other connections it should not hold).
pub fn close_fds(fds: &[c_int], keep: &[c_int]) {
    for &fd in fds {
        if fd > 2 && !keep.contains(&fd) {
            // SAFETY: a descriptor this process holds and no longer uses.
            unsafe { close(fd) };
        }
    }
}

/// In a forked child before exec: become `uid`/`gid` with `groups` (read
/// before the fork: no name lookups after it, finding 10), and make sure
/// root cannot be had back.
pub fn drop_to(uid: u32, gid: u32, groups: &[u32]) -> std::io::Result<()> {
    unsafe extern "C" {
        #[cfg(target_os = "linux")]
        fn setgroups(n: usize, list: *const u32) -> c_int;
        #[cfg(not(target_os = "linux"))]
        fn setgroups(n: c_int, list: *const u32) -> c_int;
        fn setuid(uid: u32) -> c_int;
        fn setgid(gid: u32) -> c_int;
    }
    // SAFETY: a list and its length, ours.
    let r = unsafe { setgroups(groups.len() as _, groups.as_ptr()) };
    // SAFETY: plain id changes.
    if r != 0 || unsafe { setgid(gid) } != 0 || unsafe { setuid(uid) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: as above; must fail now.
    if unsafe { setuid(0) } == 0 {
        return Err(std::io::Error::other("could still become root"));
    }
    Ok(())
}

/// In a forked child: killed when its parent, whose process this was, ends.
/// False where that cannot be had, or the parent has gone already.
pub fn end_with_parent(parent: u32) -> bool {
    #[cfg(target_os = "linux")]
    let set = {
        unsafe extern "C" {
            fn prctl(
                option: c_int,
                a: std::ffi::c_long,
                b: std::ffi::c_long,
                c: std::ffi::c_long,
                d: std::ffi::c_long,
            ) -> c_int;
        }
        // SAFETY: plain numbers. PR_SET_PDEATHSIG 1, SIGKILL 9.
        unsafe { prctl(1, 9, 0, 0, 0) == 0 }
    };
    #[cfg(target_os = "freebsd")]
    let set = {
        let mut signal: c_int = 9;
        // SAFETY: this process (P_PID 0, 0), PROC_PDEATHSIG_CTL 11, and an int we own.
        unsafe { procctl(0, 0, 11, (&mut signal as *mut c_int).cast()) == 0 }
    };
    set && std::os::unix::process::parent_id() == parent
}

/// Whether the other end of a connection has gone (or sent something,
/// which a connection that should only listen counts the same): POLLIN 1,
/// POLLHUP 0x10, at once.
pub fn hung_up(stream: &UnixStream) -> bool {
    let mut p = [stream.as_raw_fd(), 1 | 0x10];
    // SAFETY: one pollfd we own; no waiting.
    unsafe { poll(&mut p, 1, 0) > 0 }
}

/// A reader that gives up when a deadline passes, however slowly the bytes
/// come (security review, finding 3: a byte every 1.9 s held vdm for minutes).
pub struct Deadline<'a> {
    pub stream: &'a UnixStream,
    pub until: std::time::Instant,
}

impl std::io::Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "too slow"));
        }
        // struct pollfd { int fd; short events; short revents; }: POLLIN 1.
        let mut p = [self.stream.as_raw_fd(), 1];
        // SAFETY: one pollfd we own.
        let r = unsafe { poll(&mut p, 1, left.as_millis().clamp(1, i32::MAX as u128) as c_int) };
        if r <= 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "too slow"));
        }
        std::io::Read::read(&mut &*self.stream, buf)
    }
}

/// One page of memory of its own: locked in RAM where the system allows it
/// (never written to swap) and left out of core files. For passwords
/// ([`crate::secret::Secret`]). x86_64 only, as Vergence is: 4096-byte pages.
pub struct LockedPage {
    ptr: *mut u8,
}

pub const PAGE: usize = 4096;

const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const MAP_PRIVATE: c_int = 2;
#[cfg(target_os = "linux")]
const MAP_ANON: c_int = 0x20;
#[cfg(not(target_os = "linux"))]
const MAP_ANON: c_int = 0x1000;
// MADV_DONTDUMP on Linux; MADV_NOCORE on FreeBSD.
#[cfg(target_os = "linux")]
const MADV_NO_CORE: c_int = 16;
#[cfg(not(target_os = "linux"))]
const MADV_NO_CORE: c_int = 8;

impl LockedPage {
    pub fn new() -> Option<LockedPage> {
        // SAFETY: an anonymous private mapping of one page; checked below.
        let p = unsafe { mmap(std::ptr::null_mut(), PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0) };
        if p.is_null() || p as isize == -1 {
            return None;
        }
        // SAFETY: the page just mapped. Either may fail (RLIMIT_MEMLOCK): the
        // page is still wiped when dropped, so that is not fatal.
        unsafe {
            mlock(p, PAGE);
            madvise(p, PAGE, MADV_NO_CORE);
        }
        Some(LockedPage { ptr: p.cast() })
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: PAGE bytes mapped read-write for our lifetime.
        unsafe { std::slice::from_raw_parts(self.ptr, PAGE) }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and we are its only owner.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, PAGE) }
    }

    /// Every byte zero, written so the compiler cannot leave it out.
    pub fn wipe(&mut self) {
        for i in 0..PAGE {
            // SAFETY: within the page.
            unsafe { std::ptr::write_volatile(self.ptr.add(i), 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

impl Drop for LockedPage {
    fn drop(&mut self) {
        self.wipe();
        // SAFETY: the page we mapped, unmapped once.
        unsafe {
            munlock(self.ptr.cast(), PAGE);
            munmap(self.ptr.cast(), PAGE);
        }
    }
}

// A page belongs to one owner at a time; sending it to another thread moves it.
unsafe impl Send for LockedPage {}
// Shared, it can only be read.
unsafe impl Sync for LockedPage {}

/// No core files from this process (review I1): they could hold a password.
pub fn no_core_files() {
    // RLIMIT_CORE: 4 on both Linux (x86_64) and FreeBSD.
    let zero = [0u64, 0u64];
    // SAFETY: a struct rlimit of two rlim_t (u64 on both, x86_64).
    unsafe { setrlimit(4, &zero) };
}

/// Whether a debugger was there before it could be refused. Linux says so in
/// /proc; where it does not, it is taken as one. FreeBSD ends a trace itself.
pub fn traced() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let tracer = status.lines().find_map(|l| l.strip_prefix("TracerPid:")).map(str::trim);
    cfg!(target_os = "linux") && tracer != Some("0")
}

/// No debugger of the same user may attach to this process (threat model
/// T6, review I1): PR_SET_DUMPABLE 0 on Linux (also hides `/proc/<pid>/mem`
/// from the user); on FreeBSD procctl PROC_TRACE_CTL with
/// PROC_TRACE_CTL_DISABLE_EXEC, which lasts until this process runs another
/// program, so the programs the server starts can still be debugged.
/// Whether it was set.
pub fn no_debugger() -> bool {
    #[cfg(target_os = "linux")]
    {
        // PR_SET_DUMPABLE 4, value 0.
        // SAFETY: prctl with integer arguments only.
        unsafe { prctl(4, 0, 0, 0, 0) == 0 }
    }
    #[cfg(target_os = "freebsd")]
    {
        // P_PID 0; PROC_TRACE_CTL 7; PROC_TRACE_CTL_DISABLE_EXEC 3.
        let mut v: c_int = 3;
        // SAFETY: our own pid, an int argument we own.
        unsafe { procctl(0, std::process::id() as i64, 7, (&mut v as *mut c_int).cast()) == 0 }
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        false
    }
}

/// This process becomes the reaper of everything it starts (review C6):
/// whatever a session leaves behind, however it detaches, stays below it,
/// so it can be ended with [`signal_descendants`]. Linux PR_SET_CHILD_SUBREAPER
/// 36; FreeBSD procctl PROC_REAP_ACQUIRE 2. Whether it was set.
pub fn become_reaper() -> bool {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: prctl with integer arguments only.
        unsafe { prctl(36, 1, 0, 0, 0) == 0 }
    }
    #[cfg(target_os = "freebsd")]
    {
        // SAFETY: our own pid; PROC_REAP_ACQUIRE takes no data.
        unsafe { procctl(0, std::process::id() as i64, 2, std::ptr::null_mut()) == 0 }
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        false
    }
}

/// Send `sig` to every process below this one (the reaper's), except
/// `spare` and the processes below them. FreeBSD: PROC_REAP_KILL 6, all
/// descendants (flags 0; nothing is spared there yet). Linux: the tree from
/// /proc's parent links (orphans have come back to us as the reaper).
/// How many were sent it.
pub fn signal_descendants(sig: c_int, spare: &[u32]) -> usize {
    #[cfg(target_os = "freebsd")]
    {
        #[repr(C)]
        struct ReaperKill {
            sig: c_int,
            flags: u32,
            subtree: c_int,
            killed: u32,
            fpid: c_int,
            pad: [u32; 15],
        }
        let _ = spare;
        let mut k = ReaperKill { sig, flags: 0, subtree: 0, killed: 0, fpid: 0, pad: [0; 15] };
        // SAFETY: our own pid and a struct procctl_reaper_kill we own.
        unsafe { procctl(0, std::process::id() as i64, 6, (&mut k as *mut ReaperKill).cast()) };
        k.killed as usize
    }
    #[cfg(not(target_os = "freebsd"))]
    {
        unsafe extern "C" {
            fn kill(pid: c_int, sig: c_int) -> c_int;
        }
        let pids = descendants_sparing(std::process::id(), spare);
        for &p in &pids {
            // SAFETY: a plain signal to a process below us.
            unsafe { kill(p as c_int, sig) };
        }
        pids.len()
    }
}

/// How many processes are below this one (the reaper's), not counting
/// `spare` and those below them. FreeBSD: PROC_REAP_STATUS 4's
/// rs_descendants (all of them); Linux: /proc's tree.
pub fn count_descendants(spare: &[u32]) -> usize {
    #[cfg(target_os = "freebsd")]
    {
        #[repr(C)]
        struct ReaperStatus {
            flags: u32,
            children: u32,
            descendants: u32,
            reaper: c_int,
            pid: c_int,
            pad: [u32; 15],
        }
        let _ = spare;
        let mut st = ReaperStatus { flags: 0, children: 0, descendants: 0, reaper: 0, pid: 0, pad: [0; 15] };
        // SAFETY: our own pid and a struct procctl_reaper_status we own.
        if unsafe { procctl(0, std::process::id() as i64, 4, (&mut st as *mut ReaperStatus).cast()) } != 0 {
            return 0;
        }
        st.descendants as usize
    }
    #[cfg(not(target_os = "freebsd"))]
    {
        descendants_sparing(std::process::id(), spare).len()
    }
}

/// Every process below `root`, from `/proc/<pid>/stat`'s parent field.
#[cfg(not(target_os = "freebsd"))]
pub fn descendants(root: u32) -> Vec<u32> {
    descendants_sparing(root, &[])
}

/// Every process below `root` except `spare` and the processes below them.
#[cfg(not(target_os = "freebsd"))]
pub fn descendants_sparing(root: u32, spare: &[u32]) -> Vec<u32> {
    let mut parent: Vec<(u32, u32)> = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else { continue };
        // "pid (comm) state ppid ...": comm may hold spaces and parentheses.
        let Some(after) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
        if let Some(ppid) = after.split_whitespace().nth(1).and_then(|p| p.parse().ok()) {
            parent.push((pid, ppid));
        }
    }
    let mut out = Vec::new();
    let mut frontier = vec![root];
    while let Some(p) = frontier.pop() {
        for &(c, pp) in &parent {
            if pp == p && !out.contains(&c) && !spare.contains(&c) {
                out.push(c);
                frontier.push(c);
            }
        }
    }
    out
}

/// Seconds since the machine started: Linux CLOCK_BOOTTIME 7, FreeBSD
/// CLOCK_UPTIME 5.
pub fn uptime() -> u64 {
    unsafe extern "C" {
        fn clock_gettime(clock: c_int, ts: *mut [i64; 2]) -> c_int;
    }
    let clock = if cfg!(target_os = "linux") { 7 } else { 5 };
    let mut ts = [0i64; 2];
    // SAFETY: a struct timespec (two 64-bit fields on both) we own.
    if unsafe { clock_gettime(clock, &mut ts) } != 0 {
        return u64::MAX;
    }
    ts[0].max(0) as u64
}

/// A moment by this machine's clock and calendar.
pub struct LocalTime {
    pub year: i64,
    /// 0 for January.
    pub month: usize,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
}

/// Whether this system was started from the live image: the kernel's own
/// word (the boot loader's line for it), not a file an installer could carry
/// over to a disk.
pub fn live_session() -> bool {
    let says = |file: &str, live: fn(&str) -> bool| std::fs::read_to_string(file).is_ok_and(|text| live(&text));
    says("/proc/cmdline", live_line) && says("/proc/self/mountinfo", over_an_image)
}

/// Whether the system's root is a layer over an image that is not changed, by
/// either of the ways dracut makes one: an installed system's never is,
/// whatever its kernel was told.
fn over_an_image(mounts: &str) -> bool {
    let root = mounts.lines().rfind(|l| l.split(' ').nth(4) == Some("/"));
    root.and_then(|l| l.split_once(" - ")).is_some_and(|(_, after)| {
        after.starts_with("overlay ") || after.split(' ').nth(1) == Some("/dev/mapper/live-rw")
    })
}

fn live_line(line: &str) -> bool {
    line.split_whitespace().any(|w| w.starts_with("root=live:"))
}

/// localtime_r(3): glibc's and FreeBSD's struct tm agree on these fields.
pub fn local_time(secs: i64) -> Option<LocalTime> {
    #[repr(C)]
    #[derive(Default)]
    struct Tm {
        // sec, min, hour, mday, mon, year, wday, yday, isdst.
        n: [c_int; 9],
        gmtoff: i64,
        zone: usize,
    }
    unsafe extern "C" {
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    vergence_types::zone::refresh();
    let mut tm = Tm::default();
    // SAFETY: reads the time and fills the struct we own.
    if unsafe { localtime_r(&secs, &mut tm) }.is_null() {
        return None;
    }
    let [_, minute, hour, day, month, year, ..] = tm.n;
    Some(LocalTime { year: i64::from(year) + 1900, month: usize::try_from(month).ok()?, day, hour, minute })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_session_by_the_kernel_s_line() {
        assert!(live_line("BOOT_IMAGE=/boot/vmlinuz root=live:CDLABEL=VOID_LIVE init=/sbin/init ro"));
        assert!(!live_line("BOOT_IMAGE=/vmlinuz root=UUID=0a1b ro quiet"));
        assert!(!live_line("root=UUID=0a1b note=root=live:x"));
        assert!(over_an_image("22 1 0:21 / / rw shared:1 - overlay LiveOS_rootfs rw,lowerdir=/run/rootfsbase\n"));
        assert!(over_an_image("22 1 254:0 / / rw shared:1 - ext4 /dev/mapper/live-rw rw\n"));
        assert!(!over_an_image("22 1 0:21 /@ / rw shared:1 - btrfs /dev/sda4 rw\n30 22 0:9 / /x rw - overlay a rw\n"));
    }

    /// A spared process and everything below it are left out of the tree.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_spared_process_keeps_its_whole_subtree() {
        let me = std::process::id();
        // A shell with a sleep of its own below it, and a plain sleep.
        let mut keeper = std::process::Command::new("sh").args(["-c", "sleep 5 & wait"]).spawn().unwrap();
        let mut other = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let all = descendants(me);
        let below = descendants(keeper.id());
        assert_eq!(below.len(), 1, "the shell's sleep");
        assert!(all.contains(&keeper.id()) && all.contains(&below[0]) && all.contains(&other.id()));
        let left = descendants_sparing(me, &[keeper.id()]);
        assert!(!left.contains(&keeper.id()) && !left.contains(&below[0]));
        assert!(left.contains(&other.id()));
        let _ = (keeper.kill(), other.kill(), keeper.wait(), other.wait());
        unsafe extern "C" {
            fn kill(pid: c_int, sig: c_int) -> c_int;
        }
        // SAFETY: the shell's own sleep, a child of ours no more.
        unsafe { kill(below[0] as c_int, 9) };
    }

    #[test]
    fn a_locked_page_is_wiped() {
        let mut p = LockedPage::new().expect("a page");
        p.bytes_mut()[..6].copy_from_slice(b"secret");
        assert_eq!(&p.bytes()[..6], b"secret");
        p.wipe();
        assert!(p.bytes().iter().all(|b| *b == 0));
    }

    #[test]
    fn the_peer_of_our_own_socket_is_us() {
        let (a, _b) = UnixStream::pair().unwrap();
        assert_eq!(peer_uid(&a), Some(euid()));
        assert_eq!(peer_pid(&a), Some(std::process::id()));
    }

    #[test]
    fn a_slow_peer_meets_the_deadline() {
        use std::io::Read;
        let (a, mut b) = UnixStream::pair().unwrap();
        std::io::Write::write_all(&mut b, b"ab").unwrap();
        let mut r = Deadline { stream: &a, until: std::time::Instant::now() + std::time::Duration::from_millis(200) };
        let mut buf = [0u8; 8];
        assert_eq!(r.read(&mut buf).unwrap(), 2);
        let t = std::time::Instant::now();
        assert!(r.read(&mut buf).is_err(), "nothing more came");
        assert!(t.elapsed() < std::time::Duration::from_secs(1));
    }
}
