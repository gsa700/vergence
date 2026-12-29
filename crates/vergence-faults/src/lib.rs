//! A machine going wrong under a program, on purpose (hostile input
//! milestone 1, B2): loaded into the program under test with LD_PRELOAD,
//! it answers chosen file calls itself, by path, and passes every other call
//! to the C library untouched. What a user and mount namespace cannot make
//! (tools/fault-place.sh makes a full disk and a read-only folder for real):
//! a read error in the middle of a file, a drive pulled while its files are
//! open, a network mount that never answers, a slow disk.
//!
//! Test-only. Never installed, never linked into a program: a scenario
//! starts the program with
//!
//! ```text
//! LD_PRELOAD=target-check/release/libvergence_faults.so \
//! VERGENCE_FAULTS='/tmp/x/usb=slow=300,gone:/tmp/x/pull;/mnt/nfs=hang' program
//! ```
//!
//! `VERGENCE_FAULTS` is rules separated by `;`, each a path prefix, `=`, and
//! effects separated by `,`:
//!
//! - `full@N`: writes under the prefix fail with ENOSPC once N bytes in all
//!   have been written there (the write that crosses N writes what fits);
//! - `eio@N`: reading a file past its first N bytes fails with EIO;
//! - `gone:FILE`: once FILE exists (the scenario makes it: the drive is
//!   pulled), opening anything there fails with ENOENT, and reading,
//!   writing or syncing a file already open there fails with EIO;
//! - `hang`: opening, listing or asking the free space there never returns;
//! - `slow=MS`: each open, list, read, write and free-space call there waits
//!   MS milliseconds first;
//! - `deny`: opening fails with EACCES;
//! - `syncfail`: fsync, fdatasync and syncfs fail with EIO;
//! - `stick:DIR`: the file system there is on a USB drive: asked where its
//!   disk is in /sys, by number or by name, the answer is the folder DIR
//!   (…/usb/sdz: the disk sdz), and once DIR is gone, that there is none;
//! - `diskfail`: syncfs alone does, as where only a file's bytes were lost.
//!
//! Calls taken: open, open64, openat, openat64, opendir, read, pread64,
//! write, pwrite64, fsync, fdatasync, syncfs, close, statfs, statfs64, statvfs,
//! statvfs64, realpath. A file is known by its path when it is opened (absolute, or
//! relative to the working folder); later calls follow its descriptor. A
//! descriptor the process was given open (a helper's) is looked up in
//! /proc/self/fd the first time it is used.
//! Linux with glibc (x86_64 and arm64); FreeBSD's libc has other names for
//! some of these and is not tested now.

#![allow(clippy::missing_safety_doc)]

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

const ENOENT: c_int = 2;
const EIO: c_int = 5;
const EACCES: c_int = 13;
const ENOSPC: c_int = 28;
const AT_FDCWD: c_int = -100;

/// What one rule does.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Effects {
    pub full_at: Option<u64>,
    pub eio_at: Option<u64>,
    pub gone_when: Option<String>,
    pub stick: Option<String>,
    pub hang: bool,
    pub slow_ms: u64,
    pub deny: bool,
    pub syncfail: bool,
    pub diskfail: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub prefix: String,
    pub effects: Effects,
}

/// The rules in `text` (VERGENCE_FAULTS's form); a rule or effect not
/// understood is left out and said on standard error once, never guessed.
pub fn parse(text: &str) -> Vec<Rule> {
    let mut out = Vec::new();
    for rule in text.split(';').map(str::trim).filter(|r| !r.is_empty()) {
        let Some((prefix, effects)) = rule.split_once('=') else {
            eprintln!("vergence-faults: not a rule (no '='): {rule}");
            continue;
        };
        let prefix = prefix.trim().trim_end_matches('/').to_string();
        if !prefix.starts_with('/') {
            eprintln!("vergence-faults: a prefix must be absolute: {prefix}");
            continue;
        }
        let mut e = Effects::default();
        let mut ok = true;
        for effect in effects.split(',').map(str::trim) {
            let num = |s: &str| s.parse::<u64>().ok();
            match effect {
                "hang" => e.hang = true,
                "deny" => e.deny = true,
                "syncfail" => e.syncfail = true,
                "diskfail" => e.diskfail = true,
                _ if effect.starts_with("full@") => e.full_at = num(&effect[5..]).or_else(|| bad(effect, &mut ok)),
                _ if effect.starts_with("eio@") => e.eio_at = num(&effect[4..]).or_else(|| bad(effect, &mut ok)),
                _ if effect.starts_with("slow=") => {
                    e.slow_ms = num(&effect[5..]).or_else(|| bad(effect, &mut ok)).unwrap_or(0)
                }
                _ if effect.starts_with("stick:/") => e.stick = Some(effect[6..].to_string()),
                _ if effect.starts_with("gone:") && effect.len() > 5 => e.gone_when = Some(effect[5..].to_string()),
                _ => {
                    bad::<u64>(effect, &mut ok);
                }
            }
        }
        if ok {
            out.push(Rule { prefix, effects: e });
        }
    }
    out
}

fn bad<T>(effect: &str, ok: &mut bool) -> Option<T> {
    eprintln!("vergence-faults: an effect not understood: {effect}");
    *ok = false;
    None
}

/// Whether `path` is the prefix or under it (a whole part: /tmp/ab is not under /tmp/a).
pub fn under(path: &str, prefix: &str) -> bool {
    path == prefix || (path.starts_with(prefix) && path.as_bytes().get(prefix.len()) == Some(&b'/'))
}

const MOST_RULES: usize = 16;
const MOST_FDS: usize = 65536;

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    static MAKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if let Some(r) = RULES.get() {
        return r;
    }
    // Making the rules can itself make a call taken here (an effect not
    // understood is said on standard error, through write): such a call,
    // or another thread's meanwhile, passes untouched rather than waiting
    // on a OnceLock its own thread is filling (which never returns).
    if MAKING.swap(true, Ordering::SeqCst) {
        return &[];
    }
    RULES.get_or_init(|| {
        let mut r = std::env::var("VERGENCE_FAULTS").map(|t| parse(&t)).unwrap_or_default();
        r.truncate(MOST_RULES);
        r
    })
}

/// Each descriptor's rule (its index + 1; 0: none) and bytes read from it.
static FD_RULE: [AtomicU8; MOST_FDS] = [const { AtomicU8::new(0) }; MOST_FDS];
/// Whether a descriptor's path is known: set when this process opens or
/// closes it, or when one it was given (a helper's descriptor 3, passed
/// open by the program that started it) is first used and looked up.
static FD_KNOWN: [AtomicU8; MOST_FDS] = [const { AtomicU8::new(0) }; MOST_FDS];
static FD_READ: [AtomicU64; MOST_FDS] = [const { AtomicU64::new(0) }; MOST_FDS];
/// Bytes written under each rule's prefix.
static WRITTEN: [AtomicU64; MOST_RULES] = [const { AtomicU64::new(0) }; MOST_RULES];

fn rule_of_path(path: *const c_char) -> Option<usize> {
    if path.is_null() || rules().is_empty() {
        return None;
    }
    // SAFETY: the caller's path, a C string by the call's contract.
    let p = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    let full = if p.starts_with('/') {
        p.into_owned()
    } else {
        let cwd = std::env::current_dir().ok()?;
        cwd.join(&*p).to_string_lossy().into_owned()
    };
    rules().iter().position(|r| under(&full, &r.prefix))
}

fn rule_of_fd(fd: c_int) -> Option<usize> {
    let i = usize::try_from(fd).ok().filter(|&i| i < MOST_FDS)?;
    if FD_KNOWN[i].swap(1, Ordering::Relaxed) == 0 && !rules().is_empty() {
        // Not opened here: its path from the kernel, once.
        if let Ok(path) = std::fs::read_link(format!("/proc/self/fd/{fd}")) {
            let path = path.to_string_lossy();
            if let Some(r) = rules().iter().position(|r| under(&path, &r.prefix)) {
                FD_RULE[i].store(r as u8 + 1, Ordering::Relaxed);
            }
        }
    }
    match FD_RULE[i].load(Ordering::Relaxed) {
        0 => None,
        n => Some(n as usize - 1),
    }
}

fn remember(fd: c_int, rule: Option<usize>) {
    if let Some(i) = usize::try_from(fd).ok().filter(|&i| i < MOST_FDS) {
        FD_RULE[i].store(rule.map_or(0, |r| r as u8 + 1), Ordering::Relaxed);
        FD_READ[i].store(0, Ordering::Relaxed);
        FD_KNOWN[i].store(1, Ordering::Relaxed);
    }
}

fn gone(r: usize) -> bool {
    rules()[r].effects.gone_when.as_deref().is_some_and(|f| std::path::Path::new(f).exists())
}

fn wait(r: usize) {
    let e = &rules()[r].effects;
    if e.slow_ms > 0 {
        std::thread::sleep(Duration::from_millis(e.slow_ms));
    }
}

/// Never returns while the program that started this one is there. Says
/// first, on standard error, which call it holds and where the program made
/// it (a backtrace): which of an app's calls reach a silent mount is what a
/// scenario wants to know.
///
/// The library is inherited: a helper the app under test starts (System
/// Monitor's df, FileView's) hangs too. When the scenario stops the app
/// the helper would hang on, orphaned, for good (30 df on a lab machine in
/// two days), so once its parent is gone it ends: no one waits for the
/// call any more. The parent is the one it had when the library was loaded
/// (PARENT): the app may be stopped before the helper reaches the call; or
/// even between starting the helper and the helper's start, when it is
/// init's from the first (a program under test is always started by
/// something, the session's server or a test, never by init).
fn hang_forever(call: &str) -> ! {
    eprintln!(
        "vergence-faults: holding {call} on thread {:?}, from:\n{}",
        std::thread::current().name().unwrap_or("(unnamed)"),
        std::backtrace::Backtrace::force_capture()
    );
    let parent = match PARENT.load(Ordering::Relaxed) {
        0 => std::os::unix::process::parent_id(),
        p => p,
    };
    loop {
        let now = std::os::unix::process::parent_id();
        if now != parent || now == 1 {
            unsafe extern "C" {
                fn _exit(status: c_int) -> !;
            }
            // SAFETY: ends the process at once (no exit handlers: another
            // thread may be anywhere).
            unsafe { _exit(1) }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The process's parent when the library was loaded (0: not known).
static PARENT: AtomicU32 = AtomicU32::new(0);

extern "C" fn note_parent() {
    PARENT.store(std::os::unix::process::parent_id(), Ordering::Relaxed);
}

/// Run by the dynamic loader as the library is loaded, before main.
#[used]
#[unsafe(link_section = ".init_array")]
static NOTE_PARENT: extern "C" fn() = note_parent;

fn fail<T: From<i8>>(errno: c_int) -> T {
    unsafe extern "C" {
        fn __errno_location() -> *mut c_int;
    }
    // SAFETY: glibc's thread's errno.
    unsafe { *__errno_location() = errno };
    T::from(-1)
}

/// The C library's own `name`, found once (RTLD_NEXT: the next object after this one).
macro_rules! next {
    ($name:literal, $ty:ty) => {{
        static AT: AtomicUsize = AtomicUsize::new(0);
        let mut f = AT.load(Ordering::Relaxed);
        if f == 0 {
            unsafe extern "C" {
                fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
            }
            const RTLD_NEXT: *mut c_void = -1isize as *mut c_void;
            // SAFETY: dlsym with a NUL-ended name.
            f = unsafe { dlsym(RTLD_NEXT, concat!($name, "\0").as_ptr().cast()) } as usize;
            AT.store(f, Ordering::Relaxed);
        }
        // SAFETY: the C library's function of this name has this type.
        unsafe { std::mem::transmute::<usize, $ty>(f) }
    }};
}

/// What an open under a rule does before the real one; None: go on.
fn before_open(rule: Option<usize>) -> Option<c_int> {
    let r = rule?;
    let e = &rules()[r].effects;
    if e.hang {
        hang_forever("open");
    }
    wait(r);
    if gone(r) {
        return Some(fail(ENOENT));
    }
    if e.deny {
        return Some(fail(EACCES));
    }
    None
}

// The mode is passed only with O_CREAT; taken here as a plain third
// argument (the x86_64 and arm64 calling conventions pass it the same way),
// since a variadic definition needs an unstable feature.
#[unsafe(no_mangle)]
#[allow(invalid_runtime_symbol_definitions)] // the mode as a plain argument, above
pub unsafe extern "C" fn open(path: *const c_char, flags: c_int, mode: c_uint) -> c_int {
    let rule = rule_of_path(path);
    if let Some(r) = before_open(rule) {
        return r;
    }
    let fd = {
        let f = next!("open", unsafe extern "C" fn(*const c_char, c_int, c_uint) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(path, flags, mode) }
    };
    remember(fd, rule);
    fd
}

#[unsafe(no_mangle)]
#[allow(invalid_runtime_symbol_definitions)] // the mode as a plain argument, above
pub unsafe extern "C" fn open64(path: *const c_char, flags: c_int, mode: c_uint) -> c_int {
    let rule = rule_of_path(path);
    if let Some(r) = before_open(rule) {
        return r;
    }
    let fd = {
        let f = next!("open64", unsafe extern "C" fn(*const c_char, c_int, c_uint) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(path, flags, mode) }
    };
    remember(fd, rule);
    fd
}

fn rule_at(dirfd: c_int, path: *const c_char) -> Option<usize> {
    // SAFETY: the caller's path, a C string by the call's contract.
    let absolute = !path.is_null() && unsafe { *path } == b'/' as c_char;
    if absolute || dirfd == AT_FDCWD { rule_of_path(path) } else { rule_of_fd(dirfd) }
}

#[unsafe(no_mangle)]
#[allow(invalid_runtime_symbol_definitions)] // the mode as a plain argument, above
pub unsafe extern "C" fn openat(dirfd: c_int, path: *const c_char, flags: c_int, mode: c_uint) -> c_int {
    let rule = rule_at(dirfd, path);
    if let Some(r) = before_open(rule) {
        return r;
    }
    let fd = {
        let f = next!("openat", unsafe extern "C" fn(c_int, *const c_char, c_int, c_uint) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(dirfd, path, flags, mode) }
    };
    remember(fd, rule);
    fd
}

#[unsafe(no_mangle)]
#[allow(invalid_runtime_symbol_definitions)] // the mode as a plain argument, above
pub unsafe extern "C" fn openat64(dirfd: c_int, path: *const c_char, flags: c_int, mode: c_uint) -> c_int {
    let rule = rule_at(dirfd, path);
    if let Some(r) = before_open(rule) {
        return r;
    }
    let fd = {
        let f = next!("openat64", unsafe extern "C" fn(c_int, *const c_char, c_int, c_uint) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(dirfd, path, flags, mode) }
    };
    remember(fd, rule);
    fd
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn opendir(path: *const c_char) -> *mut c_void {
    if let Some(r) = rule_of_path(path) {
        let e = &rules()[r].effects;
        if e.hang {
            hang_forever("opendir");
        }
        wait(r);
        if gone(r) {
            fail::<i8>(ENOENT);
            return std::ptr::null_mut();
        }
        if e.deny {
            fail::<i8>(EACCES);
            return std::ptr::null_mut();
        }
    }
    {
        let f = next!("opendir", unsafe extern "C" fn(*const c_char) -> *mut c_void);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(path) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn close(fd: c_int) -> c_int {
    remember(fd, None);
    {
        let f = next!("close", unsafe extern "C" fn(c_int) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(fd) }
    }
}

/// How much of a read of `n` may go on (None: fail with EIO now).
fn before_read(fd: c_int, n: usize) -> Option<usize> {
    let Some(r) = rule_of_fd(fd) else { return Some(n) };
    wait(r);
    if gone(r) {
        return None;
    }
    if let Some(at) = rules()[r].effects.eio_at {
        let done = FD_READ[fd as usize].load(Ordering::Relaxed);
        if done >= at {
            return None;
        }
        return Some(n.min((at - done) as usize));
    }
    Some(n)
}

fn after_read(fd: c_int, got: isize) {
    if got > 0 && rule_of_fd(fd).is_some() {
        FD_READ[fd as usize].fetch_add(got as u64, Ordering::Relaxed);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize {
    let Some(n) = before_read(fd, n) else { return fail(EIO) };
    let got = {
        let f = next!("read", unsafe extern "C" fn(c_int, *mut c_void, usize) -> isize);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(fd, buf, n) }
    };
    after_read(fd, got);
    got
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pread64(fd: c_int, buf: *mut c_void, n: usize, off: i64) -> isize {
    let Some(n) = before_read(fd, n) else { return fail(EIO) };
    let got = {
        let f = next!("pread64", unsafe extern "C" fn(c_int, *mut c_void, usize, i64) -> isize);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(fd, buf, n, off) }
    };
    after_read(fd, got);
    got
}

/// How much of a write of `n` may go on (Err: fail with that errno now).
fn before_write(fd: c_int, n: usize) -> Result<usize, c_int> {
    let Some(r) = rule_of_fd(fd) else { return Ok(n) };
    wait(r);
    if gone(r) {
        return Err(EIO);
    }
    if let Some(most) = rules()[r].effects.full_at {
        let done = WRITTEN[r].load(Ordering::Relaxed);
        if done >= most {
            return Err(ENOSPC);
        }
        return Ok(n.min((most - done) as usize));
    }
    Ok(n)
}

fn after_write(fd: c_int, put: isize) {
    if put > 0
        && let Some(r) = rule_of_fd(fd)
    {
        WRITTEN[r].fetch_add(put as u64, Ordering::Relaxed);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn write(fd: c_int, buf: *const c_void, n: usize) -> isize {
    let n = match before_write(fd, n) {
        Ok(n) => n,
        Err(e) => return fail(e),
    };
    let put = {
        let f = next!("write", unsafe extern "C" fn(c_int, *const c_void, usize) -> isize);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(fd, buf, n) }
    };
    after_write(fd, put);
    put
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn pwrite64(fd: c_int, buf: *const c_void, n: usize, off: i64) -> isize {
    let n = match before_write(fd, n) {
        Ok(n) => n,
        Err(e) => return fail(e),
    };
    let put = {
        let f = next!("pwrite64", unsafe extern "C" fn(c_int, *const c_void, usize, i64) -> isize);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(fd, buf, n, off) }
    };
    after_write(fd, put);
    put
}

fn sync_fails(fd: c_int) -> bool {
    rule_of_fd(fd).is_some_and(|r| rules()[r].effects.syncfail || gone(r))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsync(fd: c_int) -> c_int {
    if sync_fails(fd) {
        return fail(EIO);
    }
    {
        let f = next!("fsync", unsafe extern "C" fn(c_int) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(fd) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn syncfs(fd: c_int) -> c_int {
    if sync_fails(fd) || rule_of_fd(fd).is_some_and(|r| rules()[r].effects.diskfail) {
        return fail(EIO);
    }
    {
        let f = next!("syncfs", unsafe extern "C" fn(c_int) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(fd) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fdatasync(fd: c_int) -> c_int {
    if sync_fails(fd) {
        return fail(EIO);
    }
    {
        let f = next!("fdatasync", unsafe extern "C" fn(c_int) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(fd) }
    }
}

/// The free-space calls: a hung mount never answers them.
/// The folder a question about /sys is about instead (`stick:`).
fn stick_of(asked: &str) -> Option<&'static str> {
    use std::os::unix::fs::MetadataExt;
    let asked = asked.strip_prefix("/sys/")?;
    rules().iter().find_map(|r| {
        let dir = r.effects.stick.as_deref()?;
        let name = dir.rsplit('/').next()?;
        let named = ["block/", "class/block/"].iter().any(|p| asked.strip_prefix(p) == Some(name));
        let numbered = || {
            let dev = std::fs::metadata(&r.prefix).ok()?.dev();
            let (major, minor) = (dev >> 8 & 0xfff, (dev & 0xff) | (dev >> 12 & 0xfff00));
            (asked.strip_prefix("dev/block/")? == format!("{major}:{minor}")).then_some(())
        };
        (named || numbered().is_some()).then_some(dir)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn realpath(path: *const c_char, out: *mut c_char) -> *mut c_char {
    let f = next!("realpath", unsafe extern "C" fn(*const c_char, *mut c_char) -> *mut c_char);
    // SAFETY: a path from the caller, as the C library takes it.
    let asked = if path.is_null() { None } else { unsafe { CStr::from_ptr(path) }.to_str().ok() };
    match asked.and_then(stick_of).and_then(|d| std::ffi::CString::new(d).ok()) {
        // SAFETY: the C library's own call, with a path of ours.
        Some(dir) => unsafe { f(dir.as_ptr(), out) },
        // SAFETY: the C library's own call, with the caller's arguments.
        None => unsafe { f(path, out) },
    }
}

fn before_space(path: *const c_char) -> Option<c_int> {
    let r = rule_of_path(path)?;
    if rules()[r].effects.hang {
        hang_forever("statfs or statvfs");
    }
    wait(r);
    gone(r).then(|| fail(ENOENT))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn statfs(path: *const c_char, buf: *mut c_void) -> c_int {
    if let Some(r) = before_space(path) {
        return r;
    }
    {
        let f = next!("statfs", unsafe extern "C" fn(*const c_char, *mut c_void) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(path, buf) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn statfs64(path: *const c_char, buf: *mut c_void) -> c_int {
    if let Some(r) = before_space(path) {
        return r;
    }
    {
        let f = next!("statfs64", unsafe extern "C" fn(*const c_char, *mut c_void) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(path, buf) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn statvfs(path: *const c_char, buf: *mut c_void) -> c_int {
    if let Some(r) = before_space(path) {
        return r;
    }
    {
        let f = next!("statvfs", unsafe extern "C" fn(*const c_char, *mut c_void) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(path, buf) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn statvfs64(path: *const c_char, buf: *mut c_void) -> c_int {
    if let Some(r) = before_space(path) {
        return r;
    }
    {
        let f = next!("statvfs64", unsafe extern "C" fn(*const c_char, *mut c_void) -> c_int);
        // SAFETY: the C library's own call, with the caller's arguments.
        unsafe { f(path, buf) }
    }
}
