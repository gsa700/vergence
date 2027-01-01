// vdm: the Vergence display manager's root daemon (vdm milestone 1).
// It checks a password for the lock screen of the account that asks, locks
// every session before sleep, and runs the login screen (step 4c) and checks
// its logins.
//
//   vdm [--socket PATH] [--service NAME]   the daemon
//   vdm before-sleep                       from the sleep hooks
//   vdm greeter [stop]                     start (keep running) or stop the login screen
//   vdm autologin on [USER] | off          automatic login at boot (root; the rules: below)
//
// It runs as root, started by the init system (it always runs: question 3).
// The unlock socket (paths::UNLOCK_SOCKET) takes any local user; vdm learns
// who connected from the kernel (getpeereid / SO_PEERCRED), never from the
// request, and checks only that account (threat model T7). Root and system
// accounts are refused (review I10). After a wrong answer an account waits
// before it may try again, longer each time, kept across restarts (T1, T8,
// review M1); one check at a time per account.
//
// Each check runs in a child of its own (review C5), with a time limit: a PAM
// module that blocks (a security key waiting for a touch, a network lookup)
// holds only that child, which is killed when the limit passes. The child
// speaks the protocol (vergence_dm::proto) with the client, runs PAM with our
// own service file (/etc/pam.d/vdm-unlock; vdm refuses to start without it,
// review I2), and exits with what PAM said. Passwords live in wiped,
// locked pages (vergence_dm::secret) and leave with the child.
//
// Every refusal, failure and success goes to standard error, which the
// service sends to the system log (user and time, never what was typed).

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use vergence_dm::drive_work::Work;
use vergence_dm::keys::{self, Yes};
use vergence_dm::pam::{self, Conversation, Outcome};
use vergence_dm::proto::SLEEP_LIMIT;
use vergence_dm::proto::{self, FromVdm, ProtoError, ToVdm};
use vergence_dm::secret::Secret;
use vergence_dm::{arrivals, paths, sys};

/// A session's PATH where PAM gave none, and the PATH of the power commands: the system's
/// sbin directories too, as a FreeBSD login gets them from login.conf (a
/// session from the login screen had no /sbin, so `zpool`, `ifconfig` and `sysctl` were
/// missing in Terminal and Disks found no disks).
const SYSTEM_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// How long one check may take, PAM's waits included.
const TIME_LIMIT: c_uint = 120;
/// How long the client has for each message.
const IO_LIMIT: Duration = Duration::from_secs(90);
/// The longest pause after failures, in seconds.
const MAX_PAUSE: u64 = 60;
/// Wrong answers in a row that cost nothing beyond PAM's own delay (typos).
const FREE_TRIES: u32 = 3;
/// Failures are forgotten after this long without another, in seconds.
const FORGET_AFTER: u64 = 15 * 60;

unsafe extern "C" {
    fn fork() -> c_int;
    fn _exit(status: c_int) -> !;
    fn alarm(secs: c_uint) -> c_uint;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    fn poll(fds: *mut PollFd, n: u64, timeout: c_int) -> c_int;
    fn getpwuid_r(uid: u32, pwd: *mut c_void, buf: *mut c_char, len: usize, result: *mut *mut c_void) -> c_int;
    fn getpwnam_r(
        name: *const c_char,
        pwd: *mut c_void,
        buf: *mut c_char,
        len: usize,
        result: *mut *mut c_void,
    ) -> c_int;
    fn setsid() -> c_int;
    fn setuid(uid: u32) -> c_int;
    fn setgid(gid: u32) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    /// SIG_DFL 0, SIG_IGN 1, or a handler's address.
    fn signal(sig: c_int, handler: usize) -> usize;
    #[cfg(target_os = "freebsd")]
    fn setlogin(name: *const c_char) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const WNOHANG: c_int = 1;

/// One line to the system log. Linux: standard error, which the service
/// hands on (runit's vlogger, systemd's journal). FreeBSD: syslog(3) itself
/// (auth.notice), with standard error /dev/null: daemon(8) reading vdm's
/// output waited for every process holding it, a running session's worker
/// among them, so `service vdm restart` hung.
/// Brightness requests being carried out (each on a thread of its own: a
/// monitor over DDC/CI is slow), and how many may be at once.
static BRIGHTNESS_BUSY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const BRIGHTNESS_AT_ONCE: usize = 4;
/// The same for the VPNs' list and switches (vpn.rs).
static VPN_BUSY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const VPN_AT_ONCE: usize = 4;

/// A refusal in the log. Any program may be refused as often as it likes: the
/// same line over and over is counted, and the number said with the next one,
/// or it would fill the disk and bury the others.
fn log_refused(msg: &str) {
    static SAID: std::sync::Mutex<Repeats> = std::sync::Mutex::new(Repeats(Vec::new()));
    let line = SAID.lock().unwrap_or_else(|e| e.into_inner()).line(msg, std::time::Instant::now());
    if let Some(line) = line {
        log(&line);
    }
}

/// The lines of the last minute: since when, how often, and what they say.
struct Repeats(Vec<(std::time::Instant, u32, String)>);

impl Repeats {
    const SPAN: Duration = Duration::from_secs(60);
    /// How often a line is written in that time, and how many lines are kept.
    const OFTEN: u32 = 5;
    const KEPT: usize = 64;

    fn line(&mut self, msg: &str, now: std::time::Instant) -> Option<String> {
        if let Some((since, n, _)) = self.0.iter_mut().find(|(.., m)| m == msg) {
            if now.duration_since(*since) < Self::SPAN {
                *n += 1;
                return (*n <= Self::OFTEN).then(|| msg.to_string());
            }
            let more = n.saturating_sub(Self::OFTEN);
            (*since, *n) = (now, 1);
            return Some(if more > 0 { format!("{msg} (and {more} times more before)") } else { msg.to_string() });
        }
        // One that was held back is kept as long as there is room: its number is still to be said.
        self.0.retain(|(since, n, _)| *n > Self::OFTEN || now.duration_since(*since) < Self::SPAN);
        if self.0.len() >= Self::KEPT {
            self.0.remove(0);
        }
        self.0.push((now, 1, msg.to_string()));
        Some(msg.to_string())
    }
}

fn log(msg: &str) {
    #[cfg(target_os = "freebsd")]
    {
        unsafe extern "C" {
            fn openlog(ident: *const c_char, option: c_int, facility: c_int);
            fn syslog(priority: c_int, fmt: *const c_char, ...);
        }
        static OPEN: std::sync::Once = std::sync::Once::new();
        // SAFETY: a static NUL-terminated name; LOG_PID 1, LOG_AUTH 4<<3.
        OPEN.call_once(|| unsafe { openlog(c"vdm".as_ptr(), 1, 4 << 3) });
        if let Ok(m) = std::ffi::CString::new(msg.replace('\0', "")) {
            // SAFETY: "%s" with one NUL-terminated string; LOG_AUTH | LOG_NOTICE 5.
            unsafe { syslog((4 << 3) | 5, c"%s".as_ptr(), m.as_ptr()) };
        }
    }
    #[cfg(not(target_os = "freebsd"))]
    eprintln!("{msg}");
}

/// An account's name by its uid (the first field of struct passwd on both
/// Linux and FreeBSD, whose structs differ after it).
fn user_name(uid: u32) -> Option<String> {
    let mut pwd = [0u64; 16];
    let mut buf = vec![0 as c_char; 4096];
    let mut result: *mut c_void = std::ptr::null_mut();
    // SAFETY: a struct passwd fits in 128 bytes on both; buf and its length.
    let r = unsafe { getpwuid_r(uid, pwd.as_mut_ptr().cast(), buf.as_mut_ptr(), buf.len(), &mut result) };
    if r != 0 || result.is_null() {
        return None;
    }
    let name = pwd[0] as *const c_char;
    if name.is_null() {
        return None;
    }
    // SAFETY: pw_name points into buf, NUL-terminated.
    Some(unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned())
}

/// An account by name.
#[derive(Clone)]
struct Account {
    name: String,
    uid: u32,
    gid: u32,
    home: String,
    shell: String,
}

/// An account by name: its uid, gid, home and login shell. struct passwd: pw_name,
/// pw_passwd, then pw_uid and pw_gid (one 8-byte word); Linux: pw_gecos,
/// pw_dir, pw_shell; FreeBSD: pw_change, pw_class, pw_gecos, pw_dir, pw_shell.
fn account(name: &str) -> Option<Account> {
    let c = std::ffi::CString::new(name).ok()?;
    let mut pwd = [0u64; 16];
    let mut buf = vec![0 as c_char; 4096];
    let mut result: *mut c_void = std::ptr::null_mut();
    // SAFETY: a struct passwd fits in 128 bytes on both; buf and its length.
    let r = unsafe { getpwnam_r(c.as_ptr(), pwd.as_mut_ptr().cast(), buf.as_mut_ptr(), buf.len(), &mut result) };
    if r != 0 || result.is_null() {
        return None;
    }
    let uid = (pwd[2] & 0xffff_ffff) as u32;
    let gid = (pwd[2] >> 32) as u32;
    let text = |i: usize| {
        let p = pwd[i] as *const c_char;
        if p.is_null() {
            String::new()
        } else {
            // SAFETY: the field points into buf, NUL-terminated.
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        }
    };
    let (dir, shell) = if cfg!(target_os = "linux") { (4, 5) } else { (6, 7) };
    Some(Account { name: name.to_string(), uid, gid, home: text(dir), shell: text(shell) })
}

/// Whether an account may log in at the login screen (review I10): not root
/// (nor FreeBSD's toor, uid 0 too), not a system account, with a shell that
/// is a real one.
fn may_log_in(uid: u32, shell: &str) -> bool {
    let real_shell = !shell.is_empty()
        && !shell.ends_with("/nologin")
        && !shell.ends_with("/false")
        && std::path::Path::new(shell).is_file();
    uid != 0 && uid >= paths::MIN_UID && real_shell
}

/// The people who may log in here: accounts that are not root nor system
/// accounts, with a real login shell (may_log_in), from every source the
/// system names accounts by (getpwent: files, and LDAP, sssd or NIS where
/// set up; finding 8: /etc/passwd alone missed those).
fn people() -> Vec<String> {
    unsafe extern "C" {
        fn setpwent();
        fn getpwent() -> *const c_void;
        fn endpwent();
    }
    let mut out = Vec::new();
    // SAFETY: vdm is single-threaded; each struct passwd is read before the
    // next call (layout as in account()).
    unsafe {
        setpwent();
        loop {
            let p = getpwent() as *const u64;
            if p.is_null() || out.len() > 10_000 {
                break;
            }
            let name = *p as *const c_char;
            let uid = (*p.add(2) & 0xffff_ffff) as u32;
            let shell = *p.add(if cfg!(target_os = "linux") { 5 } else { 7 }) as *const c_char;
            if name.is_null() || shell.is_null() {
                continue;
            }
            let shell = CStr::from_ptr(shell).to_string_lossy().into_owned();
            if may_log_in(uid, &shell) {
                let n = CStr::from_ptr(name).to_string_lossy().into_owned();
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        endpwent();
    }
    out
}

/// Whether automatic login may be on (answer 4 a in vdm milestone 1,
/// review M6): only where
/// exactly one person can log in, and nothing on the machine is encrypted.
/// That person's name, or why not.
fn autologin_allowed() -> Result<String, String> {
    let enc = vergence_dm::encryption::found()
        .map_err(|why| format!("it cannot be told whether storage here is encrypted: {why}"))?;
    if !enc.is_empty() {
        return Err(format!(
            "storage here is encrypted ({}): automatic login would unlock at power on what the encryption keeps",
            enc.join(", ")
        ));
    }
    match people().as_slice() {
        [one] => Ok(one.clone()),
        [] => Err("no one can log in here".into()),
        _ => Err("more than one person can log in here".into()),
    }
}

/// autologin_allowed, worked out at most once a minute for the Login page
/// (finding 3: anyone asking ran `zfs get` as root on vdm's main loop).
fn allowed_cached(cache: &mut Option<(std::time::Instant, Result<String, String>)>) -> Result<String, String> {
    if let Some((at, r)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(60)
    {
        return r.clone();
    }
    let r = autologin_allowed();
    *cache = Some((std::time::Instant::now(), r.clone()));
    r
}

/// The pause after `failures` wrong answers in a row: none for the first
/// FREE_TRIES (a typo, a lock key left on), then 5, 15, 30 seconds, then
/// MAX_PAUSE. Gentler than it was (1, 2, 4 ... 300 s from the first): a
/// keyboard light gone wrong could cost six tries and a 256 s wait. A guesser
/// at the console still gets about one try a minute (vdm milestone 1).
fn pause_after(failures: u32) -> u64 {
    match failures.saturating_sub(FREE_TRIES) {
        0 => 0,
        1 => 5,
        2 => 15,
        3 => 30,
        _ => MAX_PAUSE,
    }
}

/// The two clocks a pause is kept by. A running vdm counts by `up`, which
/// nobody sets: the wall clock is corrected while the machine runs (a hardware
/// clock in local time, or wrong until the network is up), and a pause ending
/// at a wall clock time then lasted as long as the correction, or not at all.
/// Only the wall clock means anything after a restart of the machine, so the
/// file has that.
#[derive(Clone, Copy)]
struct Now {
    /// Unix seconds.
    wall: u64,
    /// Seconds since the machine started, asleep or awake.
    up: i64,
}

impl Now {
    fn read() -> Now {
        let wall = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Now { wall, up: sys::uptime() as i64 }
    }
}

/// One account's failures in a row.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pause {
    failures: u32,
    /// When its pause ends, by `Now::up` (below zero: before the machine started).
    ends: i64,
    /// The same by the wall clock as it was at the failure, for the file.
    ends_wall: u64,
}

/// Failures in a row per uid and until when it must wait, kept in
/// STATE_DIR/pause so a restart does not forget them.
struct Pauses {
    by_uid: HashMap<u32, Pause>,
}

impl Pauses {
    fn path() -> std::path::PathBuf {
        std::path::Path::new(paths::STATE_DIR).join("pause")
    }

    fn load() -> Pauses {
        Self::parse(&std::fs::read_to_string(Self::path()).unwrap_or_default(), Now::read())
    }

    /// The file's lines ("uid failures end", the end in unix seconds) at
    /// `now`. An end further ahead than the failures call for was written
    /// under another clock: the whole pause is waited again, never more. The
    /// failures count on either way.
    fn parse(text: &str, now: Now) -> Pauses {
        let by_uid = text
            .lines()
            .filter_map(|l| {
                let mut f = l.split_whitespace().map(|x| x.parse::<u64>().ok());
                let (uid, failures, ends_wall) = (f.next()?? as u32, f.next()?? as u32, f.next()??);
                let left = ends_wall.saturating_sub(now.wall).min(pause_after(failures)) as i64;
                let over = i64::try_from(now.wall.saturating_sub(ends_wall)).unwrap_or(i64::MAX);
                let ends = now.up.saturating_add(left).saturating_sub(over);
                Some((uid, Pause { failures, ends, ends_wall }))
            })
            .collect();
        Pauses { by_uid }
    }

    fn text(&self) -> String {
        self.by_uid.iter().map(|(u, p)| format!("{u} {} {}\n", p.failures, p.ends_wall)).collect()
    }

    fn save(&self) {
        let dir = std::path::Path::new(paths::STATE_DIR);
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
        let beside = dir.join("pause.new");
        let written = std::fs::File::create(&beside).and_then(|mut f| {
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            f.write_all(self.text().as_bytes())?;
            f.sync_all()
        });
        if written.and_then(|_| std::fs::rename(&beside, Self::path())).is_err() {
            log("the pause file could not be written");
        }
    }

    /// Seconds this uid must still wait, 0 if none.
    fn wait(&self, uid: u32) -> u64 {
        self.wait_at(uid, Now::read())
    }

    fn wait_at(&self, uid: u32, now: Now) -> u64 {
        self.by_uid.get(&uid).map_or(0, |p| p.ends.saturating_sub(now.up).max(0) as u64)
    }

    fn failed(&mut self, uid: u32) {
        self.failed_at(uid, Now::read());
        self.save();
    }

    /// A failure at `now`: counted on from the last one, unless that was
    /// FORGET_AFTER ago or more (then it is the first again).
    fn failed_at(&mut self, uid: u32, now: Now) {
        let before = self.by_uid.get(&uid).filter(|p| now.up < p.ends.saturating_add(FORGET_AFTER as i64));
        let failures = before.map_or(0, |p| p.failures).saturating_add(1);
        let pause = pause_after(failures);
        let ends = now.up.saturating_add(pause as i64);
        self.by_uid.insert(uid, Pause { failures, ends, ends_wall: now.wall.saturating_add(pause) });
    }

    fn succeeded(&mut self, uid: u32) {
        if self.by_uid.remove(&uid).is_some() {
            self.save();
        }
    }
}

/// The child's conversation: PAM's messages to the client, its answers back.
struct Relay {
    stream: UnixStream,
    /// An answer was given: giving up after it counts as a wrong one, so the
    /// pause cannot be skipped by answering the password and cancelling at
    /// a second prompt (finding 10).
    answered: bool,
    /// The hidden answers, for the person's saved passwords (keys.rs), where
    /// a yes to this check may open them.
    typed: Option<Typed>,
}

/// Shared by the conversation and what follows a yes.
type Typed = std::rc::Rc<std::cell::RefCell<Option<Yes>>>;

impl Conversation for Relay {
    fn prompt(&mut self, echo: bool, text: &str) -> Option<Secret> {
        proto::send_from_vdm(&mut self.stream, &FromVdm::Prompt { echo, text: text.into() }).ok()?;
        match proto::read_to_vdm(&mut self.stream) {
            Ok(ToVdm::Answer(s)) => {
                self.answered = true;
                if let Some(typed) = self.typed.as_ref().filter(|_| !echo) {
                    let mut typed = typed.borrow_mut();
                    if typed.is_none() {
                        *typed = Yes::new(keys::now());
                    }
                    if let Some(y) = typed.as_mut() {
                        y.push(s.as_bytes());
                    }
                }
                Some(s)
            }
            _ => None,
        }
    }

    fn info(&mut self, text: &str) {
        let _ = proto::send_from_vdm(&mut self.stream, &FromVdm::Info(text.into()));
    }

    fn error(&mut self, text: &str) {
        let _ = proto::send_from_vdm(&mut self.stream, &FromVdm::Error(text.into()));
    }
}

/// In the child: one check, start to end. Its exit status is what PAM said;
/// the answer to the client (with the pause that follows a "no") is the
/// parent's to send, which alone keeps the pauses. An unlock's Hello is read
/// here; a login's was read by the parent (it had to know the account).
/// `then`: what a yes is for beyond itself; UNOPENED and UNMADE are a yes that
/// did not bring it about.
fn check(mut stream: UnixStream, name: &str, service: &str, hello_read: bool, then: Then) -> c_int {
    if !hello_read {
        match proto::read_to_vdm(&mut stream) {
            Ok(ToVdm::Hello { version: proto::VERSION, service: proto::Service::Unlock }) => {}
            Ok(ToVdm::Hello { .. }) => return 3,
            Ok(_) | Err(ProtoError::Bad(_)) | Err(ProtoError::Io(_)) => return 3,
        }
    }
    let typed = (!matches!(then, Then::Nothing)).then(Typed::default);
    let mut relay = Relay { stream, answered: false, typed: typed.clone() };
    let outcome = pam::authenticate(service, name, &mut relay);
    match outcome {
        Outcome::Yes => match then {
            Then::Open(channel, uid) => {
                if hand_over(channel, uid, typed, false) {
                    0
                } else {
                    UNOPENED
                }
            }
            Then::SetUp(line, uid, purpose) => {
                // Writing a key down takes longer than typing a password.
                // SAFETY: this process's own limit.
                unsafe { alarm(keys::run::SET_UP_LIMIT.as_secs() as c_uint) };
                let typed = typed.and_then(|t| t.borrow_mut().take());
                if keys::run::set_up(&mut relay.stream, &line, uid, typed, purpose) { 0 } else { UNMADE }
            }
            Then::Nothing => 0,
        },
        Outcome::No => 1,
        Outcome::GivenUp if relay.answered => 1,
        Outcome::GivenUp => 2,
        Outcome::Broken => 3,
    }
}

/// check()'s answer for a yes that opened no saved passwords.
const UNOPENED: c_int = 5;
/// For one after which no store was made, or its password not changed.
const UNMADE: c_int = 6;

/// What a check does after PAM's yes, in its own process.
enum Then<'a> {
    Nothing,
    /// What was typed opens the person's saved passwords.
    Open(&'a keys::Channel, u32),
    /// A store is made, or its password changed, in the prompt.
    SetUp(keys::Channel, u32, keys::Purpose),
}

/// What was typed, to the person's saved passwords, after PAM's yes. Whether
/// it went; that it did not is never the check's failure.
fn hand_over(channel: &keys::Channel, uid: u32, typed: Option<Typed>, changed: bool) -> bool {
    keys::run::deliver(channel, uid, typed.and_then(|t| t.borrow_mut().take()), changed).unwrap_or_else(|e| {
        log(&format!("saved passwords for uid {uid}: they stay closed: {e}"));
        false
    })
}

/// What a login starts, decided by the parent before the worker forks.
struct LoginPlan {
    account: Account,
    /// The session's command (its entry's Exec), run by the login shell.
    exec: String,
    vt: u32,
}

/// In the login worker (step 5): the check, and on a yes the whole session.
/// It tells the parent "Y" on `said` the moment PAM says yes (the parent
/// answers the login screen and stops it), then opens the PAM session ("S":
/// the home folder is there now),
/// starts the session on its VT and waits for it, ends whatever it left
/// (the reaper, review C6), and closes the PAM session. Its exit status:
/// 0 a session ran; 1 no; 2 given up; 3 PAM broken; 4 the session could not start.
fn login(
    stream: UnixStream,
    plan: &LoginPlan,
    service: &str,
    said: UnixStream,
    mut keys: Option<keys::run::Pair>,
) -> c_int {
    let mut typed = keys.as_ref().map(|_| Typed::default());
    let mut relay = Relay { stream, answered: false, typed: typed.clone() };
    let mut code = 0;
    // The session's terminal before the check; an expired password changed
    // before the yes (findings 6, 10).
    let opts =
        pam::Options { tty: Some(vergence_dm::vt::tty_path(plan.vt)), change_expired: true, ..Default::default() };
    let outcome = pam::authenticate_then(service, &plan.account.name, &mut relay, &opts, &mut |h| {
        // The check's limit does not apply to the session.
        // SAFETY: cancels this process's alarm.
        unsafe { alarm(0) };
        let _ = (&said).write_all(b"Y");
        // The channel's ends are closed here: held through the session, they
        // would keep its service alive after vdm.
        if let Some((ours, _theirs)) = keys.take() {
            hand_over(&ours, plan.account.uid, typed.take(), opts.changed.get());
        }
        code = run_session(h, plan, Some(&said));
    });
    match outcome {
        Outcome::Yes => code,
        Outcome::No => 1,
        Outcome::GivenUp if relay.answered => 1,
        Outcome::GivenUp => 2,
        Outcome::Broken => 3,
    }
}

/// The runtime directory, where no PAM module made one (review I3): Linux
/// `/run/user/<uid>`, FreeBSD `/var/run/xdg/<user>` (pam_xdg's), the user's and
/// 0700; one that is there must be the user's and not a link.
fn runtime_dir(a: &Account) -> std::io::Result<std::path::PathBuf> {
    let dir = if cfg!(target_os = "linux") {
        std::path::PathBuf::from(format!("/run/user/{}", a.uid))
    } else {
        std::path::PathBuf::from(format!("/var/run/xdg/{}", a.name))
    };
    if let Some(parent) = dir.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o755).create(parent)?;
    }
    match dir.symlink_metadata() {
        Ok(m) => {
            use std::os::unix::fs::MetadataExt;
            if !m.is_dir() || m.uid() != a.uid {
                return Err(std::io::Error::other(format!("{} is not {}'s", dir.display(), a.name)));
            }
        }
        Err(_) => {
            std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
            std::os::unix::fs::chown(&dir, Some(a.uid), Some(a.gid))?;
        }
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

/// The session, from the PAM session's opening to its closing.
fn run_session(h: &pam::Handle, plan: &LoginPlan, said: Option<&UnixStream>) -> c_int {
    use std::os::unix::process::CommandExt;
    let a = &plan.account;
    let tty = vergence_dm::vt::tty_path(plan.vt);
    // What logind (pam_systemd) needs to know before the session opens (review I4).
    h.set_item(pam::TTY, &tty);
    for kv in [
        "XDG_SEAT=seat0".to_string(),
        format!("XDG_VTNR={}", plan.vt),
        "XDG_SESSION_TYPE=wayland".into(),
        "XDG_SESSION_CLASS=user".into(),
    ] {
        h.putenv(&kv);
    }
    let r = h.setcred(pam::ESTABLISH_CRED);
    if r != pam::SUCCESS {
        log(&format!("session for {}: PAM would not give credentials: {}", a.name, pam::describe(r)));
        return 4;
    }
    let r = h.open_session();
    if r != pam::SUCCESS {
        log(&format!("session for {}: PAM would not open the session: {}", a.name, pam::describe(r)));
        h.setcred(pam::DELETE_CRED);
        return 4;
    }
    if let Some(mut s) = said {
        let _ = s.write_all(b"S");
    }
    if !sys::become_reaper() {
        log("session: could not become the reaper; leftovers may survive the session");
    }
    // The environment from nothing (threat model T17): PAM's, then ours.
    let mut env: Vec<(String, String)> =
        h.env().into_iter().filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()))).collect();
    let has = |env: &Vec<(String, String)>, k: &str| env.iter().any(|(n, _)| n == k);
    let runtime = match env.iter().find(|(k, _)| k == "XDG_RUNTIME_DIR") {
        Some((_, v)) => Ok(std::path::PathBuf::from(v)),
        None => runtime_dir(a),
    };
    let code = match runtime {
        Err(e) => {
            log(&format!("session for {}: no runtime directory: {e}", a.name));
            4
        }
        Ok(runtime) => {
            let set = |env: &mut Vec<(String, String)>, k: &str, v: String| {
                env.retain(|(n, _)| n != k);
                env.push((k.to_string(), v));
            };
            set(&mut env, "HOME", a.home.clone());
            set(&mut env, "USER", a.name.clone());
            set(&mut env, "LOGNAME", a.name.clone());
            set(&mut env, "SHELL", a.shell.clone());
            set(&mut env, "XDG_RUNTIME_DIR", runtime.display().to_string());
            set(&mut env, "XDG_SEAT", "seat0".into());
            set(&mut env, "XDG_VTNR", plan.vt.to_string());
            set(&mut env, "XDG_SESSION_TYPE", "wayland".into());
            set(&mut env, "XDG_SESSION_CLASS", "user".into());
            if !has(&env, "PATH") {
                set(&mut env, "PATH", SYSTEM_PATH.into());
            }
            // The system's locale where PAM gave none: /etc/locale.conf (Void and
            // systemd systems keep it there, and only a login shell's profile
            // reads it, so a session from the login screen had C.UTF-8 whatever
            // the machine said), else C.UTF-8.
            if !has(&env, "LANG") {
                let text = std::fs::read_to_string("/etc/locale.conf").unwrap_or_default();
                for (k, v) in locale_conf(&text) {
                    if !has(&env, &k) {
                        set(&mut env, &k, v);
                    }
                }
            }
            if !has(&env, "LANG") {
                set(&mut env, "LANG", "C.UTF-8".into());
            }
            let shell_name = std::path::Path::new(&a.shell)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "sh".into());
            let home = if std::path::Path::new(&a.home).is_dir() { a.home.clone() } else { "/".into() };
            let opened = vergence_dm::vt::open(plan.vt);
            let null = std::fs::OpenOptions::new().write(true).open("/dev/null");
            match (opened, null) {
                (Ok(tty_file), Ok(null)) => {
                    #[cfg(target_os = "freebsd")]
                    let name = std::ffi::CString::new(a.name.clone()).unwrap_or_default();
                    let (uid, gid, vt) = (a.uid, a.gid, plan.vt);
                    let groups = sys::groups_of(&a.name, gid);
                    let mut cmd = std::process::Command::new(&a.shell);
                    // A login shell ("-zsh"), which reads the user's profile, runs the session.
                    cmd.arg0(format!("-{shell_name}"))
                        .args(["-c", &format!("exec {}", plan.exec)])
                        .env_clear()
                        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
                        .current_dir(&home)
                        .stdin(tty_file)
                        .stdout(
                            null.try_clone().unwrap_or_else(|_| std::fs::File::open("/dev/null").expect("/dev/null")),
                        )
                        .stderr(null);
                    // SAFETY: the worker is single-threaded, so the forked child may call these.
                    unsafe {
                        cmd.pre_exec(move || {
                            if setsid() < 0 {
                                return Err(std::io::Error::last_os_error());
                            }
                            #[cfg(target_os = "freebsd")]
                            if setlogin(name.as_ptr()) != 0 {
                                return Err(std::io::Error::last_os_error());
                            }
                            vergence_dm::vt::make_controlling(0)?;
                            vergence_dm::vt::activate(0, vt)?;
                            sys::drop_to(uid, gid, &groups)
                        })
                    };
                    match cmd.spawn() {
                        Ok(child) => {
                            log(&format!(
                                "session for {} started on VT {vt} (pid {}): {}",
                                a.name,
                                child.id(),
                                plan.exec
                            ));
                            let status = wait_reaping(child.id());
                            log(&format!(
                                "session for {} ended ({})",
                                a.name,
                                status.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string())
                            ));
                            0
                        }
                        Err(e) => {
                            log(&format!("session for {}: could not start: {e}", a.name));
                            4
                        }
                    }
                }
                (Err(e), _) | (_, Err(e)) => {
                    log(&format!("session for {}: {tty}: {e}", a.name));
                    4
                }
            }
        }
    };
    // Whatever the session left running ends with it (review C6): asked,
    // then, after 3 s, made to. Except Terminal's keeper of this user's
    // when their "Keep shells running after logging out" is on: the one
    // thing the user asked to outlive the logout (it then ends root's
    // shells, or all of them if the setting is off by then, by its own rules).
    let kept = users_keepers(a);
    if !kept.is_empty() {
        log(&format!("session for {}: Terminal's keeper {kept:?} left running (keep-after-logout)", a.name));
    }
    end_leftovers(&a.name, &kept);
    let r = h.close_session();
    if r != pam::SUCCESS {
        log(&format!("session for {}: closing the PAM session: {}", a.name, pam::describe(r)));
    }
    h.setcred(pam::DELETE_CRED);
    code
}

/// Wait for the worker's own child `pid`, reaping on the way every orphan the
/// reaper role (sys::become_reaper) hands this worker: a process whose parent
/// ended before it did (an app started from a shell, a crashed helper) would
/// otherwise stay a zombie until the session ends.
fn wait_reaping(pid: u32) -> std::io::Result<std::process::ExitStatus> {
    use std::os::unix::process::ExitStatusExt;
    loop {
        let mut status: c_int = 0;
        // SAFETY: an out-parameter we own.
        let got = unsafe { waitpid(-1, &mut status, 0) };
        if got == pid as c_int {
            return Ok(std::process::ExitStatus::from_raw(status));
        }
        if got < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
        // Any other pid: an orphan, now gone.
    }
}

/// The setting in desktop.toml's text: `keep-after-logout = true` under
/// `[terminal]` (Terminal's own reading of it, vergence-term-keeper's).
fn keep_after_logout(text: &str) -> bool {
    let mut in_terminal = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_terminal = line == "[terminal]";
        } else if in_terminal
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == "keep-after-logout"
        {
            return v.split('#').next().unwrap_or("").trim() == "true";
        }
    }
    false
}

/// Whether `pid` is the installed `keeper` (vergence-term-keeper beside
/// vdm, root's to replace), started to outlive sessions, as `uid` alone
/// (every uid of its status line). An update replacing it while it runs
/// shows " (deleted)" after the same path.
#[cfg(target_os = "linux")]
fn is_users_keeper(pid: u32, uid: u32, keeper: &std::path::Path) -> bool {
    let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe")) else { return false };
    let deleted = std::path::PathBuf::from(format!("{} (deleted)", keeper.display()));
    if exe != keeper && exe != deleted {
        return false;
    }
    let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else { return false };
    if !cmdline.split(|b| *b == 0).skip(1).any(|a| a == b"--outlive-session") {
        return false;
    }
    let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else { return false };
    status.lines().find_map(|l| l.strip_prefix("Uid:")).is_some_and(|ids| {
        let ids: Vec<&str> = ids.split_whitespace().collect();
        ids.len() == 4 && ids.iter().all(|i| i.parse::<u32>() == Ok(uid))
    })
}

/// The keepers of `a`'s left below the worker that outlive the session, if
/// `a`'s setting is on (desktop.toml read as them: their home is theirs).
/// Linux only: elsewhere every leftover ends, as before.
fn users_keepers(a: &Account) -> Vec<u32> {
    #[cfg(target_os = "linux")]
    {
        let Some(keeper) =
            SERVER.get().cloned().flatten().and_then(|s| s.parent().map(|d| d.join("vergence-term-keeper")))
        else {
            return Vec::new();
        };
        let groups = sys::groups_of(&a.name, a.gid);
        let path = format!("{}/.config/vergence/desktop.toml", a.home);
        let on = read_as(a.uid, a.gid, &groups, &path).is_ok_and(|b| keep_after_logout(&String::from_utf8_lossy(&b)));
        if !on {
            return Vec::new();
        }
        sys::descendants(std::process::id()).into_iter().filter(|&p| is_users_keeper(p, a.uid, &keeper)).collect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = a;
        Vec::new()
    }
}

/// Every process left below the worker but `spare` and those below them:
/// SIGTERM, up to 3 s for them to go, then SIGKILL; each one reaped.
fn end_leftovers(who: &str, spare: &[u32]) {
    let reap = || loop {
        let mut status: c_int = 0;
        // SAFETY: an out-parameter we own.
        if unsafe { waitpid(-1, &mut status, WNOHANG) } <= 0 {
            break;
        }
    };
    reap();
    let asked = sys::signal_descendants(15, spare);
    if asked == 0 {
        return;
    }
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < until {
        reap();
        if sys::count_descendants(spare) == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // SIGKILL until none is left (on Linux the tree is read and then
    // signalled, so one that forks in a loop needs more than one pass).
    let mut killed = 0;
    for _ in 0..10 {
        let n = sys::signal_descendants(9, spare);
        killed += n;
        std::thread::sleep(Duration::from_millis(100));
        reap();
        if n == 0 || sys::count_descendants(spare) == 0 {
            break;
        }
    }
    log(&format!(
        "session for {who}: {asked} process(es) left at its end were ended{}",
        if killed > 0 { format!(", {killed} by force") } else { String::new() }
    ));
}

fn refuse(mut stream: UnixStream, wait: u64) {
    let _ = proto::send_from_vdm(&mut stream, &FromVdm::Done { ok: false, wait: wait.min(u16::MAX as u64) as u16 });
}

/// Make a listening socket: its directory root's and readable by all; a
/// socket left by a vdm that ended is replaced, anything else there is not
/// touched.
fn bind(socket: &str, mode: u32) -> UnixListener {
    let path = std::path::Path::new(socket);
    if let Some(dir) = path.parent() {
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o755).create(dir);
    }
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_socket() => {
            let _ = std::fs::remove_file(path);
        }
        Ok(_) => {
            log(&format!("{socket} is there and is not a socket; not starting"));
            std::process::exit(1);
        }
        Err(_) => {}
    }
    let listener = match UnixListener::bind(path) {
        Ok(l) => l,
        Err(e) => {
            log(&format!("{socket}: {e}"));
            std::process::exit(1);
        }
    };
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    let _ = listener.set_nonblocking(true);
    listener
}

/// `vdm before-sleep`, from the system's sleep hooks: ask the running vdm to
/// lock every session and wait (it answers within a few seconds). Never
/// fails the sleep: a vdm that is not there is said and left.
fn before_sleep() -> ! {
    use std::io::{BufRead, BufReader};
    match UnixStream::connect(paths::CONTROL_SOCKET) {
        Ok(mut s) => {
            let _ = s.set_read_timeout(Some(Duration::from_secs(SLEEP_LIMIT + 5)));
            let _ = s.write_all(b"before-sleep\n");
            let mut line = String::new();
            let _ = BufReader::new(&s).read_line(&mut line);
            eprintln!("vdm before-sleep: {}", line.trim());
        }
        Err(e) => eprintln!("vdm before-sleep: {}: {e}", paths::CONTROL_SOCKET),
    }
    std::process::exit(0)
}

/// `vdm greeter [stop]`: ask the running vdm to start (and keep running) the
/// login screen on its VT, or to stop it (step 4c; at boot from step 7).
fn control_command(line: &str) -> ! {
    use std::io::{BufRead, BufReader};
    match UnixStream::connect(paths::CONTROL_SOCKET) {
        Ok(mut s) => {
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let _ = s.write_all(format!("{line}\n").as_bytes());
            let mut answer = String::new();
            let _ = BufReader::new(&s).read_line(&mut answer);
            println!("vdm: {}", answer.trim());
            std::process::exit(0)
        }
        Err(e) => {
            eprintln!("vdm: {}: {e} (is vdm running? are you root?)", paths::CONTROL_SOCKET);
            std::process::exit(2)
        }
    }
}

/// The login screen as vdm keeps it (step 4c).
struct Greeter {
    /// Wanted: vdm starts it again when it ends.
    on: bool,
    pid: c_int,
    started: std::time::Instant,
    /// Ends within QUICK of starting, in a row: a pause before the next
    /// start doubles; after GIVE_UP of them vdm stops trying (and says so).
    quick: u32,
    next: Option<std::time::Instant>,
    /// The VT on the screen when `vdm greeter` was asked, to go back to
    /// when it is stopped (a blank screen otherwise).
    came_from: Option<u32>,
    back_to: Option<(u32, std::time::Instant)>,
}

const QUICK: Duration = Duration::from_secs(30);
const GIVE_UP: u32 = 5;

/// Start the login screen: vergence-server --drm --greeter beside vdm
/// ($prefix/bin), as the greeter account, on its VT (made the one on the
/// screen first, so seatd gives it the seat), in a session of its own with
/// the VT as its terminal, with a home and runtime directory made fresh each
/// time under vdm's run directory (nothing of a previous login screen is
/// kept), its output to STATE_DIR/greeter.log. Every descriptor of vdm's is
/// close-on-exec (Rust opens them so), so it inherits none.
fn start_greeter(uid: u32, gid: u32, close: &[c_int]) -> std::io::Result<c_int> {
    let server = SERVER
        .get()
        .cloned()
        .flatten()
        .filter(|p| p.is_file())
        .ok_or_else(|| std::io::Error::other("no vergence-server beside vdm ($prefix/bin)"))?;
    let base = std::path::Path::new(paths::GREETER_SOCKET)
        .parent()
        .ok_or_else(|| std::io::Error::other("no run directory"))?;
    let home = base.join("greeter-home");
    let run = home.join("run");
    // Nothing of a previous login screen runs on (security review,
    // finding 2): every process of the greeter account is ended
    // before a new one starts, by a child that becomes that account and
    // signals all of its processes.
    end_account_processes(uid, gid);
    if home.symlink_metadata().is_ok() {
        std::fs::remove_dir_all(&home)?;
    }
    // Both made while root owns them, the home handed over last (finding 1:
    // with the home already _vdm's, a leftover could swap `run` for a link
    // and have root's chown give it any file). Neither is followed if a link.
    for d in [&home, &run] {
        std::fs::DirBuilder::new().mode(0o700).create(d)?;
    }
    for d in [&run, &home] {
        chown_no_follow(d, uid, gid)?;
    }
    // What the login screen keeps from one start to the next (its text size):
    // its own small directory under vdm's state, the one thing that lasts.
    let keep = std::path::Path::new(paths::GREETER_KEEP);
    if keep.symlink_metadata().is_err() {
        std::fs::DirBuilder::new().mode(0o700).create(keep)?;
    }
    chown_no_follow(keep, uid, gid)?;
    let tty = vergence_dm::vt::open(vergence_dm::vt::GREETER_VT)?;
    let out = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(std::path::Path::new(paths::STATE_DIR).join("greeter.log"))?;
    // A worker holds the login screen's PAM session (logind's seat goes only
    // to a process in a session, review I4) and starts the server in it; vdm
    // knows the worker, which passes SIGTERM on to the server.
    // SAFETY: vdm is single-threaded; the worker runs greeter_worker and exits.
    let pid = unsafe { fork() };
    if pid < 0 {
        return Err(std::io::Error::last_os_error());
    }
    if pid > 0 {
        return Ok(pid);
    }
    // vdm's sockets and connections are not the worker's to hold (finding 10:
    // a server vdm dropped never saw its connection close).
    sys::close_fds(close, &[]);
    reset_sigterm();
    let code = greeter_worker(uid, gid, &server, &home, &run, tty, out);
    // SAFETY: leave without running the parent's exit handlers.
    unsafe { _exit(code) }
}

/// In a forked child: files it writes at most `bytes`; SIGXFSZ ignored, so a
/// write past it fails (EFBIG) instead of ending the program. RLIMIT_FSIZE 1
/// and SIGXFSZ 25 on both.
fn limit_file_size(bytes: u64) {
    unsafe extern "C" {
        fn setrlimit(resource: c_int, rlim: *const [u64; 2]) -> c_int;
    }
    // SAFETY: a limit we own; SIG_IGN is 1.
    unsafe {
        setrlimit(1, &[bytes, bytes]);
        signal(25, 1);
    }
}

/// chown a directory without following a link: opened O_DIRECTORY|O_NOFOLLOW
/// and changed through the descriptor (fchown), so a name swapped for a link
/// fails instead of handing over what it points to.
fn chown_no_follow(path: &std::path::Path, uid: u32, gid: u32) -> std::io::Result<()> {
    // O_DIRECTORY | O_NOFOLLOW. Linux's values differ by processor: x86's
    // are O_DIRECT | O_LARGEFILE on ARM (where the open then failed on tmpfs
    // and followed links), which has the kernel's generic ones.
    #[cfg(all(target_os = "linux", any(target_arch = "x86", target_arch = "x86_64")))]
    const FLAGS: i32 = 0o200000 | 0o400000;
    #[cfg(all(target_os = "linux", not(any(target_arch = "x86", target_arch = "x86_64"))))]
    const FLAGS: i32 = 0o40000 | 0o100000;
    #[cfg(not(target_os = "linux"))]
    const FLAGS: i32 = 0x0002_0000 | 0x0100; // O_DIRECTORY | O_NOFOLLOW
    unsafe extern "C" {
        fn fchown(fd: c_int, uid: u32, gid: u32) -> c_int;
    }
    let d = std::fs::OpenOptions::new().read(true).custom_flags(FLAGS).open(path)?;
    if !d.metadata()?.is_dir() {
        return Err(std::io::Error::other(format!("{} is not a directory", path.display())));
    }
    // SAFETY: the descriptor we just opened.
    if unsafe { fchown(d.as_raw_fd(), uid, gid) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// End every process of an account (the greeter's): a child becomes it and
/// sends SIGKILL to all it may signal (kill(-1), which spares the sender),
/// then vdm waits for that child.
fn end_account_processes(uid: u32, gid: u32) {
    // SAFETY: vdm is single-threaded; the child only changes ids, signals and exits.
    let pid = unsafe { fork() };
    if pid == 0 {
        // SAFETY: async-signal-safe calls only, then _exit.
        unsafe {
            if setgid(gid) == 0 && setuid(uid) == 0 && setuid(0) != 0 {
                kill(-1, 9);
            }
            _exit(0);
        }
    }
    if pid > 0 {
        let mut status: c_int = 0;
        // SAFETY: our own child.
        unsafe { waitpid(pid, &mut status, 0) };
    }
}

/// In a forked worker: SIGTERM ends it again (vdm's own handler, which only
/// notes a stop for the main loop, is inherited by a fork; finding 10).
fn reset_sigterm() {
    // SAFETY: SIG_DFL is 0.
    unsafe { signal(15, 0) };
}

/// vdm was asked to stop (SIGTERM from its service): it stops the login
/// screen first, so a restarted vdm never finds an old one still on its VT.
/// Sessions it started run on (their workers end them when they end).
static STOPPING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn note_stop(_sig: c_int) {
    STOPPING.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The server the login screen's worker started, for SIGTERM to reach it.
static GREETER_SERVER: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// A SIGTERM that came before the server was started (finding 10).
static GREETER_TERM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn pass_term_on(_sig: c_int) {
    GREETER_TERM.store(true, std::sync::atomic::Ordering::Relaxed);
    let pid = GREETER_SERVER.load(std::sync::atomic::Ordering::Relaxed);
    if pid > 0 {
        // SAFETY: kill is async-signal-safe.
        unsafe { kill(pid, 15) };
    }
}

/// In the login screen's worker: its PAM session (when /etc/pam.d/vdm-greeter
/// is there), the server in it, and the session closed when the server ends.
fn greeter_worker(
    uid: u32,
    gid: u32,
    server: &std::path::Path,
    home: &std::path::Path,
    run: &std::path::Path,
    tty: std::fs::File,
    out: std::fs::File,
) -> c_int {
    // SAFETY: a handler that only touches atomics and calls kill.
    unsafe { signal(15, pass_term_on as extern "C" fn(c_int) as usize) };
    // Everything the login screen starts stays below this worker, and is
    // ended with it (finding 2).
    sys::become_reaper();
    let mut io = Some((tty, out));
    let mut code = 3;
    let tty_path = vergence_dm::vt::tty_path(vergence_dm::vt::GREETER_VT);
    let with_pam = paths::pam_service_exists(paths::GREETER_SERVICE);
    let mut run_it = |env: Vec<(String, String)>| -> c_int {
        let Some((tty, out)) = io.take() else { return 3 };
        match spawn_greeter_server(uid, gid, server, home, run, tty, out, env) {
            Ok(child) => {
                GREETER_SERVER.store(child.id() as i32, std::sync::atomic::Ordering::Relaxed);
                if GREETER_TERM.load(std::sync::atomic::Ordering::Relaxed) {
                    // SAFETY: our own child.
                    unsafe { kill(child.id() as c_int, 15) };
                }
                let _ = wait_reaping(child.id());
                end_leftovers("the login screen", &[]);
                0
            }
            Err(e) => {
                log(&format!("login screen: could not start the server: {e}"));
                3
            }
        }
    };
    if with_pam {
        let started = pam::session_only(paths::GREETER_SERVICE, paths::GREETER_USER, false, &mut |h| {
            h.set_item(pam::TTY, &tty_path);
            for kv in [
                "XDG_SEAT=seat0".to_string(),
                format!("XDG_VTNR={}", vergence_dm::vt::GREETER_VT),
                "XDG_SESSION_TYPE=wayland".into(),
                "XDG_SESSION_CLASS=greeter".into(),
            ] {
                h.putenv(&kv);
            }
            let r = h.open_session();
            if r != pam::SUCCESS {
                log(&format!("login screen: PAM would not open its session: {}", pam::describe(r)));
            }
            let env = h
                .env()
                .into_iter()
                .filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
                .collect();
            code = run_it(env);
            if r == pam::SUCCESS {
                h.close_session();
            }
        });
        if let Err(e) = started {
            log(&format!("login screen: {e}; running without its session"));
            code = run_it(Vec::new());
        }
    } else {
        code = run_it(Vec::new());
    }
    code
}

/// The login screen's server: as the greeter account, on its VT, in a
/// session of its own with the VT as its terminal, the environment from
/// nothing (PAM's session's, then ours).
/// The last session's main screen (ToVdm::MainScreen), for the login
/// screen to start on: STATE_DIR/main-screen, root's, a monitor id only.
fn main_screen_file() -> std::path::PathBuf {
    std::path::Path::new(paths::STATE_DIR).join("main-screen")
}

fn main_screen() -> Option<String> {
    std::fs::read_to_string(main_screen_file()).ok().map(|t| t.trim().to_string()).filter(|t| proto::is_monitor_id(t))
}

/// O_NOFOLLOW: a link planted where the file is written is refused, not
/// followed. Linux's value differs by processor (x86's, then ARM's generic one).
const fn libc_o_nofollow() -> i32 {
    #[cfg(all(target_os = "linux", any(target_arch = "x86", target_arch = "x86_64")))]
    return 0o400000;
    #[cfg(all(target_os = "linux", not(any(target_arch = "x86", target_arch = "x86_64"))))]
    return 0o100000;
    #[cfg(not(target_os = "linux"))]
    return 0x0100;
}

/// Kept for the next login screen (written beside, moved into place).
fn keep_main_screen(id: &str) {
    use std::io::Write;
    if !proto::is_monitor_id(id) || main_screen().as_deref() == Some(id) {
        return;
    }
    let path = main_screen_file();
    let beside = path.with_extension("new");
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .custom_flags(libc_o_nofollow())
        .open(&beside)
        .and_then(|mut f| f.write_all(format!("{id}\n").as_bytes()))
        .and_then(|_| std::fs::rename(&beside, &path));
    if let Err(e) = written {
        log(&format!("main screen: could not keep it: {e}"));
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_greeter_server(
    uid: u32,
    gid: u32,
    server: &std::path::Path,
    home: &std::path::Path,
    run: &std::path::Path,
    tty: std::fs::File,
    out: std::fs::File,
    pam_env: Vec<(String, String)>,
) -> std::io::Result<std::process::Child> {
    use std::os::unix::process::CommandExt;
    let groups = sys::groups_of(paths::GREETER_USER, gid);
    // logind's runtime directory where it made one; ours otherwise.
    let runtime = pam_env
        .iter()
        .find(|(k, _)| k == "XDG_RUNTIME_DIR")
        .map(|(_, v)| std::path::PathBuf::from(v))
        .unwrap_or_else(|| run.to_path_buf());
    let mut cmd = std::process::Command::new(server);
    cmd.args(["--drm", "--greeter"])
        .env_clear()
        .envs(pam_env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("VDM_KEEP", paths::GREETER_KEEP)
        .env("USER", paths::GREETER_USER)
        .env("LOGNAME", paths::GREETER_USER)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("XDG_SEAT", "seat0")
        .env("XDG_VTNR", vergence_dm::vt::GREETER_VT.to_string())
        .current_dir(home)
        .stdin(tty)
        .stdout(out.try_clone()?)
        .stderr(out);
    // SAFETY: the worker is single-threaded, so the forked child may call these.
    unsafe {
        cmd.pre_exec(move || {
            if setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            vergence_dm::vt::make_controlling(0)?;
            vergence_dm::vt::activate(0, vergence_dm::vt::GREETER_VT)?;
            // Its log (and any file it makes) at most 16 MB, the write past
            // that failing rather than ending it (finding 10: the log grew
            // unbounded in root's state directory).
            limit_file_size(16 << 20);
            sys::drop_to(uid, gid, &groups)
        })
    };
    // The screen to start on: the last session's main screen.
    if let Some(id) = main_screen() {
        cmd.env("VDM_MAIN_SCREEN", id);
    }
    // The machine's keyboard layout (step 6), which xkbcommon takes from these.
    if let Some(k) = vergence_dm::keyboard::system() {
        for (name, v) in
            [("XKB_DEFAULT_LAYOUT", k.layout), ("XKB_DEFAULT_VARIANT", k.variant), ("XKB_DEFAULT_OPTIONS", k.options)]
        {
            if !v.is_empty() {
                cmd.env(name, v);
            }
        }
    }
    cmd.spawn()
}

/// An elevation request waiting for its prompt (elevation milestone 1).
struct Elevation {
    id: u128,
    uid: u32,
    name: String,
    action: vergence_dm::elevate::Action,
    /// The asking program's name, from the kernel's pid.
    who: String,
    /// Told the outcome at the end.
    asker: Asker,
    /// The PAM check running for it: its worker and the server's connection.
    checking: Option<(c_int, UnixStream)>,
    /// Declined while that ran: over when it ends, whatever PAM says.
    given_up: bool,
    since: std::time::Instant,
    /// What an install's prompt took, on its way to the engine: never read here.
    taken: Option<std::io::PipeReader>,
}

/// A disk being looked at by the installer's engine, before anything is asked.
struct Looking {
    pid: c_int,
    said: std::process::ChildStdout,
    uid: u32,
    name: String,
    plan: Box<vergence_dm::install::plan::Plan>,
    who: String,
    program: UnixStream,
    since: std::time::Instant,
}

impl Looking {
    /// What the engine said, once it has ended; refused where that is not the
    /// disk the window named, whatever the window said of it.
    fn found(&mut self, status: c_int) -> Result<vergence_dm::install::Facts, String> {
        let unknown = || "the disk could not be looked at".to_string();
        if status != 0 {
            return Err(unknown());
        }
        // What is there, without a wait for more: a tool it started may outlive
        // it and have the pipe open still.
        let (mut all, mut part) = (Vec::new(), [0; 4096]);
        let there = [Some(self.said.as_raw_fd())];
        while all.len() < 64 * 1024
            && vergence_protocol::sock::poll_readable(&there, Some(Duration::ZERO)).is_ok_and(|r| r[0])
        {
            match self.said.read(&mut part).map_err(|_| unknown())? {
                0 => break,
                n => all.extend(&part[..n]),
            }
        }
        let facts = vergence_dm::install::Facts::parse(&String::from_utf8(all).map_err(|_| unknown())?)?;
        facts.of(&self.plan).map(|()| facts)
    }
}

/// Who asks for an action.
enum Asker {
    Program(UnixStream),
    /// The person's saved passwords' service, for the window: the request's
    /// number and the service's process.
    Keys {
        number: u64,
        service: c_int,
        /// It says that nobody waits for it any more.
        dropped: bool,
    },
}

impl Asker {
    fn fd(&self) -> Option<c_int> {
        if let Asker::Program(p) = self { Some(p.as_raw_fd()) } else { None }
    }

    fn gone(&self, uid: u32, services: &keys::run::Services) -> bool {
        match self {
            Asker::Program(p) => sys::hung_up(p),
            Asker::Keys { service, dropped, .. } => *dropped || services.process(uid) != Some(*service),
        }
    }

    /// The outcome; for the window a no has its reason, and how long to wait.
    fn finish(
        self,
        uid: u32,
        services: &keys::run::Services,
        outcome: Result<String, String>,
        (why, wait): (keys::Refusal, u64),
    ) {
        match self {
            Asker::Program(p) => finish(p, outcome),
            // The number alone: what was typed stayed with the check.
            Asker::Keys { number, service, .. } if services.process(uid) == Some(service) => {
                let wait = wait.min(u16::MAX.into()) as u16;
                let said = if outcome.is_ok() {
                    keys::Message::Granted(number)
                } else {
                    keys::Message::Refused { number, why, wait }
                };
                if let Some(c) = services.hand(uid) {
                    let _ = c.send(&said);
                }
            }
            Asker::Keys { .. } => {}
        }
    }
}

/// Seconds a person's requests wait after they said no: 10, and longer each
/// time in a row.
fn wait_declined(declined: &HashMap<u32, (std::time::Instant, u32)>, uid: u32) -> u64 {
    declined
        .get(&uid)
        .map_or(0, |(t, n)| (10u64 << (n.saturating_sub(1)).min(5)).min(300).saturating_sub(t.elapsed().as_secs()))
}

fn said_no(declined: &mut HashMap<u32, (std::time::Instant, u32)>, uid: u32) {
    let n = declined.get(&uid).map_or(0, |d| d.1);
    declined.insert(uid, (std::time::Instant::now(), n + 1));
}

/// Whether a process was started from the person's own session at the machine:
/// below its server, or below the worker vdm runs it in (finding 3).
fn at_machine(
    sessions: &[(u32, UnixStream)],
    session_pids: &HashMap<c_int, u32>,
    logins: &HashMap<c_int, LoginRun>,
    uid: u32,
    pid: u32,
) -> bool {
    let ancestors: Vec<u32> = sessions
        .iter()
        .filter(|(u, _)| *u == uid)
        .filter_map(|(_, st)| session_pids.get(&st.as_raw_fd()).copied())
        .chain(logins.iter().filter(|(_, l)| l.uid == uid && l.yes).map(|(p, _)| *p as u32))
        .collect();
    !ancestors.is_empty() && vergence_dm::elevate::descends_from(pid, &ancestors)
}

/// To every server of the person's (finding 5: not only the last to register).
/// Whether one took it.
/// One that does not read what it is told has its connection ended, and nobody
/// waits for it: the real server registers again.
fn tell_servers(sessions: &mut Vec<(u32, UnixStream)>, uid: u32, m: &FromVdm) -> bool {
    let mut sent = false;
    sessions.retain_mut(|(u, st)| {
        if *u != uid {
            return true;
        }
        let _ = st.set_write_timeout(Some(Duration::from_millis(20)));
        let took = proto::send_from_vdm(st, m).is_ok();
        sent |= took;
        took
    });
    sent
}

/// Requests that went away while their prompt was up, by person: a new one
/// waits a little, so that no program changes the question under someone's
/// hands, or asks and takes back without end. Longer each time in a row.
#[derive(Default)]
struct Withdrawn(HashMap<u32, (std::time::Instant, u32)>);

impl Withdrawn {
    /// After so long without one it begins anew.
    const FORGOTTEN: Duration = Duration::from_secs(600);

    fn one(&mut self, uid: u32) {
        let n = self.0.get(&uid).filter(|(t, _)| t.elapsed() < Self::FORGOTTEN).map_or(0, |w| w.1);
        self.0.insert(uid, (std::time::Instant::now(), n + 1));
    }

    fn wait(&self, uid: u32) -> u64 {
        self.0.get(&uid).map_or(0, |(t, n)| (3u64 << (n - 1).min(5)).min(60).saturating_sub(t.elapsed().as_secs()))
    }
}

/// How long a prompt waits for its answer.
const ELEVATION_LIMIT: Duration = Duration::from_secs(120);

/// Whether an account is an administrator (decision 1 a in
/// elevation milestone 1): in the system's
/// administrators' group (wheel). struct group: gr_name, gr_passwd, gr_gid
/// at byte 16, on both.
fn is_admin(name: &str, gid: u32) -> bool {
    unsafe extern "C" {
        fn getgrnam(name: *const c_char) -> *const u8;
    }
    let Ok(g) = std::ffi::CString::new(paths::ADMIN_GROUP) else { return false };
    // SAFETY: vdm is single-threaded; the struct is read at once.
    let p = unsafe { getgrnam(g.as_ptr()) };
    if p.is_null() {
        return false;
    }
    // SAFETY: gr_gid at offset 16 of the struct getgrnam gave.
    let admin = unsafe { std::ptr::read_unaligned(p.add(16) as *const u32) };
    sys::groups_of(name, gid).contains(&admin)
}

/// An approved action, done by vdm's own code: what it did, or why not.
/// `asker`: the account that asked (a picture is read as them).
fn carry_out(action: &vergence_dm::elevate::Action, asker: Option<&Account>) -> Result<String, String> {
    use vergence_dm::elevate::Action;
    match action {
        Action::LoginWallpaper(path) => {
            let a = asker.ok_or("no such account")?;
            let groups = sys::groups_of(&a.name, a.gid);
            let bytes = read_as(a.uid, a.gid, &groups, path)?;
            let ext = picture_kind(&bytes).ok_or("not a PNG, JPEG, WebP or SVG picture")?;
            put_login_wallpaper(&bytes, ext).map(|_| "the login screen shows the new picture".into())
        }
        Action::LoginWallpaperDefault => {
            for n in paths::LOGIN_WALLPAPER_NAMES {
                match std::fs::remove_file(std::path::Path::new(paths::LOOK_DIR).join(n)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            Ok("the login screen shows Vergence's own picture".into())
        }
        Action::AutologinOn(user) => match autologin_allowed() {
            Ok(one) if &one == user => std::fs::write(paths::autologin_file(), format!("{user}\n"))
                .map(|_| format!("automatic login is on for {user}"))
                .map_err(|e| e.to_string()),
            Ok(one) => Err(format!("only {one} can log in here")),
            Err(why) => Err(why),
        },
        Action::AutologinOff => match std::fs::remove_file(paths::autologin_file()) {
            Ok(()) => Ok("automatic login is off".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("automatic login was off".into()),
            Err(e) => Err(e.to_string()),
        },
        Action::LoginScreenOn => std::fs::write(paths::login_screen_file(), b"")
            .map(|_| "the login screen starts at boot".into())
            .map_err(|e| e.to_string()),
        Action::LoginScreenOff => match std::fs::remove_file(paths::login_screen_file()) {
            Ok(()) => Ok("no login screen at boot".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("there was no login screen at boot".into()),
            Err(e) => Err(e.to_string()),
        },
        // Checked again now: the prompt may have waited two minutes, and the
        // process may have ended (and its number gone to another) meanwhile.
        Action::ProcessSignal { pid, started, signal } => {
            if let Some(why) = vergence_dm::elevate::process_refused(*pid, *started) {
                return Err(why);
            }
            unsafe extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            // SAFETY: kill(2) with a checked pid above 1 and a signal number.
            if unsafe { kill(*pid as i32, signal.number()) } == 0 {
                Ok(format!("sent {} to process {pid}", signal.label()))
            } else {
                Err(std::io::Error::last_os_error().to_string())
            }
        }
        Action::WallpapersInstall(n) => wallpapers_job(*n, true),
        Action::TimeZone(zone) => vergence_types::zone::set(zone).map(|()| format!("the time zone is {zone}")),
        Action::KeyboardLayout(k) => vergence_dm::keyboard::set(k).map(|()| format!("the keyboard is {}", k.name)),
        // Its check sent them the password.
        Action::KeysOpen => Ok("your saved passwords are opening".into()),
        // The service does it, told by the request's number.
        Action::Keys { .. } => Ok("allowed".into()),
        Action::LoginShell(sh) => {
            let a = asker.ok_or("no such account")?;
            let path = vergence_dm::elevate::login_shell_path(sh).ok_or_else(|| format!("{sh} is not installed"))?;
            // As root chsh asks nothing; a fixed PATH and no environment of the asker's.
            let out = std::process::Command::new("chsh")
                .args(["-s", &path, &a.name])
                .env_clear()
                .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| format!("chsh: {e}"))?;
            if out.status.success() {
                Ok(format!("{}'s login shell is {path}", a.name))
            } else {
                Err(format!("chsh: {}", String::from_utf8_lossy(&out.stderr).trim()))
            }
        }
        Action::WallpapersRemove(n) => wallpapers_job(*n, false),
        // What was read and checked before the prompt is what is kept (vpn.rs).
        Action::VpnAdd { read: Some(r), .. } => match action.refused_now() {
            Some(why) => Err(why),
            None => vergence_dm::vpn::save(r).map(|()| format!("the VPN {} is kept; turn it on in Settings", r.name)),
        },
        Action::VpnAdd { read: None, .. } => Err("the settings file was not read".into()),
        // Answered when it is done: see erase_begins.
        // And the SSH server: see ssh_server_set.
        Action::Disk { .. } | Action::Install { .. } | Action::SshServer(_) => Err("not carried out here".into()),
        Action::VpnRemove(n) => vergence_dm::vpn::remove(n).map(|()| format!("the VPN {n} is removed")),
        Action::ProcessNice { pid, started, nice } => {
            if let Some(why) = vergence_dm::elevate::process_refused(*pid, *started) {
                return Err(why);
            }
            unsafe extern "C" {
                fn setpriority(which: i32, who: u32, prio: i32) -> i32;
            }
            // PRIO_PROCESS is 0 on both. SAFETY: integers only.
            if unsafe { setpriority(0, *pid, *nice) } == 0 {
                Ok(format!("process {pid} now has nice {nice}"))
            } else {
                Err(std::io::Error::last_os_error().to_string())
            }
        }
    }
}

/// The SSH server set as asked, by a process of its own that takes seconds: the
/// program that asked hears of it from a thread.
fn ssh_server_set(c: vergence_dm::ssh_server::Change, program: UnixStream, words: String) {
    std::thread::spawn(move || {
        let done = vergence_dm::ssh_server::ask_anew(c.word());
        log(&match &done {
            Ok(said) => format!("{words}: {said}"),
            Err(why) => format!("{words}: failed: {why}"),
        });
        finish(program, done);
    });
}

/// The wallpaper collection being installed or removed: its package
/// manager's pid, the collection, and whether it installs.
static WALL_JOB: std::sync::Mutex<Option<(i32, u32, bool)>> = std::sync::Mutex::new(None);

/// A collection installed or removed by the system's package manager, as a
/// child vdm does not wait for (a download may take minutes; vdm keeps
/// answering): the loop reaps it and wallpapers_ended writes how it went.
/// The package's name is made from the number (collections.rs); the command
/// runs with a fixed PATH and no environment of the asker's.
fn wallpapers_job(number: u32, install: bool) -> Result<String, String> {
    use vergence_dm::collections;
    let mut job = WALL_JOB.lock().unwrap_or_else(|e| e.into_inner());
    if job.is_some() {
        return Err("a wallpaper collection is being installed or removed already".into());
    }
    let _ = std::fs::remove_file(collections::RESULT_FILE);
    let (prog, args) = collections::command(number, install);
    let log_path = std::path::Path::new(paths::STATE_DIR).join("wallpapers.log");
    let out = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).map_err(|e| e.to_string())?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let child = std::process::Command::new(prog)
        .args(&args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    // Reaped by the loop's waitpid, never by the Child.
    *job = Some((child.id() as i32, number, install));
    Ok(format!("{} Wallpapers {number}", if install { "installing" } else { "removing" }))
}

/// If `pid` was the collection's package manager: how it went, written to
/// collections::RESULT_FILE for the Wallpaper page, and the words to log.
fn wallpapers_ended(pid: i32, status: c_int) -> Option<String> {
    use vergence_dm::collections;
    let mut job = WALL_JOB.lock().unwrap_or_else(|e| e.into_inner());
    let (_, number, install) = job.filter(|(p, ..)| *p == pid)?;
    *job = None;
    let code = if status & 0x7f == 0 { (status >> 8) & 0xff } else { -1 };
    // Whether the pictures are there decides, not the exit code alone (an
    // install of a package already present may say so and fail).
    let there = collections::installed(number).is_some();
    let (what, words) = match (install, there) {
        (true, true) => ("installed", format!("Wallpapers {number} is installed")),
        (false, false) => ("removed", format!("Wallpapers {number} is removed")),
        _ => {
            ("failed", format!("the package manager ended with status {code}; see {}/wallpapers.log", paths::STATE_DIR))
        }
    };
    let _ = std::fs::write(collections::RESULT_FILE, format!("{number} {what} {words}\n"));
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(collections::RESULT_FILE, std::fs::Permissions::from_mode(0o644));
    }
    Some(format!("wallpapers: {words}"))
}

/// The drive being erased or written: its process, who waits to hear, and the words for
/// the log. One at a time.
static ERASE_JOB: std::sync::Mutex<Option<(i32, UnixStream, String)>> = std::sync::Mutex::new(None);
/// The same for Vergence being installed on one.
static INSTALL_JOB: std::sync::Mutex<Option<(i32, UnixStream, String)>> = std::sync::Mutex::new(None);

/// What is being done to a drive now, also what an earlier vdm began: nothing
/// else is begun on one, and the computer stays on.
fn drive_work() -> Option<Work> {
    let on = |job: &std::sync::Mutex<Option<(i32, UnixStream, String)>>| {
        job.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    };
    match () {
        () if on(&INSTALL_JOB) => Some(Work::Install),
        () if on(&ERASE_JOB) => Some(Work::Erase),
        () => vergence_dm::drive_work::now(),
    }
}

/// For the session and for the next vdm.
fn drive_work_begun(pid: u32, work: Work) {
    if let Err(e) = vergence_dm::drive_work::begun(pid, work) {
        log(&format!("{}: not said to the sessions: {e}", vergence_dm::drive_work::FILE));
    }
}

/// After the last page: the engine started. What the window hears from here on
/// is that process's (install/run.rs), unless it ends without a word.
fn install_begins(
    plan: &vergence_dm::install::plan::Plan,
    taken: std::io::PipeReader,
    program: UnixStream,
    words: String,
) {
    let started = match drive_work() {
        Some(what) => Err(format!("{}. Try again when it is finished.", what.words())),
        None => vergence_dm::install::run::start(plan, taken.into(), &program),
    };
    match started {
        Ok(pid) => {
            log(&format!("{words}: begun"));
            drive_work_begun(pid, Work::Install);
            *INSTALL_JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some((pid as i32, program, words));
        }
        Err(why) => {
            log(&format!("{words}: failed: {why}"));
            finish(program, Err(why));
        }
    }
}

/// If `pid` was that process: the words to log.
fn install_ended(pid: i32, status: c_int) -> Option<String> {
    let (_, program, words) =
        INSTALL_JOB.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(going, ..)| *going == pid)?;
    vergence_dm::drive_work::ended();
    Some(match (status & 0x7f == 0).then_some((status >> 8) & 0xff) {
        Some(0) => format!("{words}: installed"),
        Some(1) => format!("{words}: failed"),
        _ => {
            vergence_dm::install::run::crashed();
            finish(program, Err(vergence_dm::install::run::CRASHED.into()));
            format!("{words}: ended without a word (status {status:#x})")
        }
    })
}

/// After the yes: the drive looked at again (the prompt may have waited two
/// minutes) and the work started as a child vdm does not wait for. The program
/// that asked hears how it ended, from erase_ended; what is said over an image
/// before that is between it and the child.
fn erase_begins(job_asked: &vergence_dm::disks::Job, program: UnixStream, words: String) {
    let started = match drive_work() {
        Some(Work::Install) => Err("Vergence is being installed. Try again when it is finished.".to_string()),
        Some(Work::Erase) => {
            Err("Another drive is being erased or written. Try again when it is finished.".to_string())
        }
        None => vergence_dm::disks::look(&vergence_dm::disks::Places::system(), job_asked)
            .and_then(|_| vergence_dm::disks::run::start(job_asked, &program)),
    };
    match started {
        Ok(pid) => {
            log(&format!("{words}: begun"));
            drive_work_begun(pid, Work::Erase);
            *ERASE_JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some((pid as i32, program, words));
        }
        Err(why) => {
            log(&format!("{words}: failed: {why}"));
            finish(program, Err(why));
        }
    }
}

/// If `pid` was that child: the program that asked is told, and the words to log.
fn erase_ended(pid: i32, status: c_int) -> Option<String> {
    let (_, program, words) =
        ERASE_JOB.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(erasing, ..)| *erasing == pid)?;
    vergence_dm::drive_work::ended();
    let ended = vergence_dm::disks::run::Ended::from_code((status & 0x7f == 0).then_some((status >> 8) & 0xff));
    finish(program, ended.told());
    Some(format!("{words}: {ended:?}"))
}

/// The connections of the programs waiting for a drive.
fn drive_fds() -> Vec<c_int> {
    [&ERASE_JOB, &INSTALL_JOB]
        .iter()
        .filter_map(|j| j.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, program, _)| program.as_raw_fd()))
        .collect()
}

/// The most a login screen picture may be (an 8K JPEG is about 20 MB).
const LOGIN_WALLPAPER_MAX: usize = 40 * 1024 * 1024;

/// A file's bytes, read by a child that has become `uid` (with its groups),
/// so root reads nothing the person could not: the path is theirs to name.
/// Only a plain file; opened without waiting (a FIFO named in its place does
/// not hang vdm); at most LOGIN_WALLPAPER_MAX.
///
/// vdm is single-threaded and the child is the person's to signal, so nothing
/// here may wait on it without end (review, finding 1: a FUSE file
/// that never answers, a child stopped and continued to trickle bytes, or
/// stopped before it exits): five seconds for the whole transfer, the child
/// killed on any ending but a clean one, and never a blocking waitpid; a
/// child that cannot be reaped at once (stuck in the kernel) is left to the
/// main loop's reaping of unknown children.
fn read_as(uid: u32, gid: u32, groups: &[u32], path: &str) -> Result<Vec<u8>, String> {
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    #[cfg(target_os = "linux")]
    const O_NONBLOCK: i32 = 0o4000;
    #[cfg(not(target_os = "linux"))]
    const O_NONBLOCK: i32 = 0x4;
    let (ours, mut theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
    // SAFETY: vdm is single-threaded; the child changes ids, reads one file,
    // writes it to its end of the pair and exits.
    let pid = unsafe { fork() };
    if pid < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if pid == 0 {
        drop(ours);
        reset_sigterm();
        // None of vdm's other descriptors goes with the person's process
        // (finding 8): only its end of the pair.
        let all: Vec<c_int> = (3..1024).collect();
        sys::close_fds(&all, &[theirs.as_raw_fd()]);
        let code = (|| -> Result<(), ()> {
            sys::drop_to(uid, gid, groups).map_err(|_| ())?;
            let mut f = std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(path).map_err(|_| ())?;
            if !f.metadata().map_err(|_| ())?.is_file() {
                return Err(());
            }
            let mut buf = Vec::new();
            Read::by_ref(&mut f).take(LOGIN_WALLPAPER_MAX as u64 + 1).read_to_end(&mut buf).map_err(|_| ())?;
            theirs.write_all(&buf).map_err(|_| ())
        })();
        // SAFETY: the child's end.
        unsafe { _exit(if code.is_ok() { 0 } else { 1 }) };
    }
    drop(theirs);
    let until = std::time::Instant::now() + Duration::from_secs(5);
    let mut bytes = Vec::new();
    let read = sys::Deadline { stream: &ours, until }.take(LOGIN_WALLPAPER_MAX as u64 + 1).read_to_end(&mut bytes);
    // Reaped only if it has already ended (WNOHANG 1), for a moment at most.
    let reap = |wait: Duration| -> Option<c_int> {
        let end = std::time::Instant::now() + wait;
        loop {
            let mut status: c_int = 0;
            // SAFETY: our own child; WNOHANG never waits.
            if unsafe { waitpid(pid, &mut status, 1) } == pid {
                return Some(status);
            }
            if std::time::Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let clean = read.is_ok() && bytes.len() <= LOGIN_WALLPAPER_MAX;
    let status = if clean { reap(Duration::from_millis(500)) } else { None };
    if status.is_none() {
        // Not done cleanly or not ended: killed, reaped now if it can be,
        // else by the main loop later.
        // SAFETY: our own child.
        unsafe { kill(pid, 9) };
        let _ = reap(Duration::from_millis(100));
    }
    match (read, status) {
        (Err(_), _) => Err("the picture took too long to read".into()),
        _ if bytes.len() > LOGIN_WALLPAPER_MAX => Err("the picture is larger than 40 MB".into()),
        (Ok(_), Some(0)) => Ok(bytes),
        _ => Err("the picture could not be read as you (is it a file you may read?)".into()),
    }
}

/// What kind of picture bytes are, by their first bytes only (root never
/// decodes them; the login screen does, as its own account, in the decode
/// helper): the file name it is kept under.
fn picture_kind(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("login-wallpaper.png")
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("login-wallpaper.jpg")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("login-wallpaper.webp")
    } else {
        let head = String::from_utf8_lossy(&b[..b.len().min(4096)]);
        let t = head.trim_start_matches('\u{feff}').trim_start();
        ((t.starts_with("<?xml") || t.starts_with("<svg") || t.starts_with("<!--")) && head.contains("<svg"))
            .then_some("login-wallpaper.svg")
    }
}

/// Keep the login screen's picture: LOOK_DIR made root's (0755, not followed
/// if a link), the bytes written beside the final name and renamed over it
/// (0644), any picture of another kind removed.
fn put_login_wallpaper(bytes: &[u8], name: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;
    let dir = std::path::Path::new(paths::LOOK_DIR);
    // Modes set outright, whatever vdm's umask (finding 4: under umask 077 the
    // login screen could not read its picture); an existing directory must be
    // root's and writable by no one else, or others could swap the picture.
    match std::fs::symlink_metadata(dir) {
        Ok(m) if m.file_type().is_dir() && m.uid() == 0 && m.mode() & 0o022 == 0 => {}
        Ok(_) => return Err(format!("{} is not root's alone; not writing there", dir.display())),
        Err(_) => {
            std::fs::DirBuilder::new().mode(0o755).create(dir).map_err(|e| e.to_string())?;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        }
    }
    let tmp = dir.join(format!(".{name}.new"));
    let _ = std::fs::remove_file(&tmp);
    let mut f =
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&tmp).map_err(|e| e.to_string())?;
    f.set_permissions(std::fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
    f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())?;
    // A picture of another kind left behind would win (png first): an error,
    // not a quiet success (finding 5).
    for other in paths::LOGIN_WALLPAPER_NAMES.iter().filter(|n| **n != name) {
        match std::fs::remove_file(dir.join(other)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("the old {other} could not be removed: {e}")),
        }
    }
    Ok(())
}

/// The locale settings in /etc/locale.conf's text: LANG, LANGUAGE and the
/// LC_* names, each `NAME=value` or `NAME="value"`, a value of letters, digits
/// and `_.@:-` only (anything else is left out: it goes into every session's
/// environment).
fn locale_conf(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.trim().split_once('=')?;
            let k = k.trim();
            let v = v.trim().trim_matches('"').trim_matches('\'');
            let name_ok = k == "LANG"
                || k == "LANGUAGE"
                || (k.starts_with("LC_") && k[3..].bytes().all(|b| b.is_ascii_uppercase()));
            let value_ok =
                !v.is_empty() && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.@:-".contains(&b));
            (name_ok && value_ok).then(|| (k.to_string(), v.to_string()))
        })
        .collect()
}

/// Tell the asking program how it ended.
fn finish(mut program: UnixStream, outcome: Result<String, String>) {
    let _ = program.set_write_timeout(Some(Duration::from_secs(1)));
    let ok = outcome.is_ok();
    let text = match outcome {
        Ok(t) | Err(t) => t,
    };
    let _ = proto::send_from_vdm(&mut program, &if ok { FromVdm::Info(text) } else { FromVdm::Error(text) });
    let _ = proto::send_from_vdm(&mut program, &FromVdm::Done { ok, wait: 0 });
}

/// A login vdm is running: its worker checks, then runs the session.
struct LoginRun {
    uid: u32,
    name: String,
    /// The login screen's connection, until it is answered.
    client: Option<UnixStream>,
    /// The worker says "Y" here the moment PAM says yes.
    said: UnixStream,
    vt: u32,
    yes: bool,
    /// The channel its worker writes what was typed to, for the saved
    /// passwords' service that starts when the session is open.
    keys: Option<keys::run::Pair>,
}

impl LoginRun {
    fn keys_fds(&self) -> Vec<c_int> {
        self.keys.iter().flat_map(|(a, b)| [a.as_raw_fd(), b.as_raw_fd()]).collect()
    }
}

/// Whose saved passwords' service it is to be.
fn keys_person(uid: u32) -> Option<keys::run::Person> {
    let a = account(&user_name(uid)?).filter(|a| a.uid == uid)?;
    Some(keys::run::Person { uid, gid: a.gid, name: a.name, home: a.home })
}

/// At most this many sessions at once (each on a VT of its own).
const MAX_SESSIONS: u32 = 4;

/// At most this many servers per account stay registered (the oldest go).
const SESSIONS_PER_UID: usize = 4;

/// Before the machine sleeps (review C4): every registered session is told
/// to lock, and vdm waits until each says the lock is on every screen, or
/// that it cannot lock, or SLEEP_LIMIT passes. Sessions that do not answer
/// are logged and dropped. What happened, for the hook.
fn lock_all(sessions: &mut Vec<(u32, UnixStream)>) -> String {
    let mut waiting: Vec<usize> = Vec::new();
    for (i, (uid, s)) in sessions.iter_mut().enumerate() {
        let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
        if proto::send_from_vdm(s, &FromVdm::LockNow).is_ok() {
            waiting.push(i);
        } else {
            log(&format!("before sleep: {}'s server could not be told", user_name(*uid).unwrap_or_default()));
        }
    }
    let total = waiting.len();
    let (mut shown, mut cannot) = (0, 0);
    let deadline = std::time::Instant::now() + Duration::from_secs(SLEEP_LIMIT);
    let mut dead: Vec<usize> = Vec::new();
    while !waiting.is_empty() {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        let mut fds: Vec<PollFd> =
            waiting.iter().map(|i| PollFd { fd: sessions[*i].1.as_raw_fd(), events: 1, revents: 0 }).collect();
        // SAFETY: pollfds we own, as many as we pass.
        unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, left.as_millis().min(i32::MAX as u128) as c_int) };
        let ready: Vec<usize> = waiting.iter().zip(&fds).filter(|(_, f)| f.revents != 0).map(|(i, _)| *i).collect();
        for i in ready {
            waiting.retain(|w| *w != i);
            let (uid, s) = &mut sessions[i];
            let who = user_name(*uid).unwrap_or_default();
            // The whole answer by the deadline, however slowly it comes (finding 3).
            match proto::read_to_vdm(&mut sys::Deadline { stream: &*s, until: deadline }) {
                Ok(ToVdm::Presented) => shown += 1,
                Ok(ToVdm::CannotLock(why)) => {
                    cannot += 1;
                    log(&format!("before sleep: {who}'s session cannot lock: {why}"));
                }
                // Its main screen, said just then: kept; its answer is still to come.
                Ok(ToVdm::MainScreen(id)) => {
                    keep_main_screen(&id);
                    waiting.push(i);
                }
                _ => dead.push(i),
            }
        }
    }
    for i in &waiting {
        log(&format!(
            "before sleep: {}'s session did not show the lock in time",
            user_name(sessions[*i].0).unwrap_or_default()
        ));
    }
    dead.sort_unstable();
    for i in dead.into_iter().rev() {
        sessions.remove(i);
    }
    let said = format!("{shown} of {total} sessions locked, {cannot} could not lock, {} did not answer", waiting.len());
    log(&format!("before sleep: {said}"));
    said
}

/// Hear one message from a registered server, by `until`: whether it stays
/// registered. Its main screen is what it may say unasked; its answer to a
/// LockNow may also come after vdm stopped waiting for it (a slow screen, the
/// machine asleep in between), and says nothing that still matters. Anything
/// else is out of turn, and a server that went away reads as an error.
fn hear_session(stream: &UnixStream, until: std::time::Instant) -> bool {
    match proto::read_to_vdm(&mut sys::Deadline { stream, until }) {
        Ok(ToVdm::MainScreen(id)) => {
            keep_main_screen(&id);
            true
        }
        Ok(ToVdm::Presented | ToVdm::CannotLock(_)) => true,
        _ => false,
    }
}

/// The display server the login screen runs, beside vdm ($prefix/bin), found
/// once at the start: an install that replaces vdm's file while it runs (a
/// session up, its restart left for later) leaves the running vdm unable to
/// name its own file on FreeBSD, and every login screen after the next
/// log out failed to start.
static SERVER: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();

/// A helper vdm keeps running: vdm-wifi, vdm-bluetooth.
struct KeptChild {
    /// Its file's name in libexec/vergence.
    name: &'static str,
    pid: c_int,
    next: std::time::Instant,
    quick: u32,
    started: std::time::Instant,
}

impl KeptChild {
    fn new(name: &'static str) -> KeptChild {
        KeptChild { name, pid: 0, next: std::time::Instant::now(), quick: 0, started: std::time::Instant::now() }
    }

    /// libexec/vergence/<name> beside vdm's prefix (sbin or bin).
    fn program(&self) -> Option<std::path::PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let p = exe.parent()?.parent()?.join("libexec/vergence").join(self.name);
        p.is_file().then_some(p)
    }

    fn start(&mut self) {
        let Some(program) = self.program() else {
            // Not installed: looked for again in a minute.
            self.next = std::time::Instant::now() + Duration::from_secs(60);
            return;
        };
        match std::process::Command::new(&program).env_clear().env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin").spawn() {
            // Reaped by the loop's waitpid, never by the Child.
            Ok(child) => {
                self.pid = child.id() as c_int;
                self.started = std::time::Instant::now();
                std::mem::forget(child);
            }
            Err(e) => {
                log(&format!("{}: could not start: {e}", self.name));
                self.next = std::time::Instant::now() + Duration::from_secs(60);
            }
        }
    }

    fn ended(&mut self, status: c_int) {
        self.pid = 0;
        self.quick = if self.started.elapsed() < Duration::from_secs(30) { self.quick + 1 } else { 0 };
        let pause = 1u64 << self.quick.min(8);
        log(&format!("{} ended (status {status:#x}); started again in {pause} s", self.name));
        self.next = std::time::Instant::now() + Duration::from_secs(pause);
    }
}

fn main() {
    let _ = SERVER.set(
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().and_then(|d| d.parent()).map(|p| p.join("bin/vergence-server"))),
    );
    let args: Vec<String> = std::env::args().collect();
    // The processes of an erase and of an image (disks/run.rs), started by vdm as
    // itself anew.
    {
        use vergence_dm::disks::{self, run};
        let words: Vec<&str> = args.iter().skip(2).map(String::as_str).collect();
        match args.get(1).map(String::as_str) {
            Some(run::OPEN) => std::process::exit(run::open_and_do(disks::ERASE, &words).code()),
            Some(run::OPEN_IMAGE) => std::process::exit(run::open_and_do(disks::WRITE, &words).code()),
            Some(run::TAKE_IMAGE) => {
                run::take(&words);
                std::process::exit(0);
            }
            Some(vergence_dm::install::run::RUN) => std::process::exit(vergence_dm::install::run::carry_out(&words)),
            Some(vergence_dm::ssh_server::RUN) => std::process::exit(vergence_dm::ssh_server::carry_out(&words)),
            Some(run::WRITE_IMAGE) => std::process::exit(run::write_image(&words).code()),
            Some(run::WRITE) if words == ["check"] => std::process::exit(run::try_to_escape()),
            Some(run::WRITE) => std::process::exit(run::write(&words).code()),
            _ => {}
        }
    }
    if args.get(1).map(String::as_str) == Some("before-sleep") {
        before_sleep();
    }
    if args.get(1).map(String::as_str) == Some("autologin") {
        let line = match (args.get(2).map(String::as_str), args.get(3)) {
            (Some("on"), Some(u)) => format!("autologin on {u}"),
            (Some("on"), None) => "autologin on".to_string(),
            (Some("off"), _) => "autologin off".to_string(),
            _ => {
                eprintln!("usage: vdm autologin on [USER] | off");
                std::process::exit(2)
            }
        };
        control_command(&line);
    }
    // The login screen at boot, on or off (root): the file vdm reads when it
    // starts (paths::login_screen_file); what `tools/install.sh --vdm` did,
    // for a package's admin step.
    if args.get(1).map(String::as_str) == Some("login-screen") {
        let file = paths::login_screen_file();
        let r = match args.get(2).map(String::as_str) {
            Some("on") => std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(paths::STATE_DIR)
                .and_then(|_| std::fs::write(&file, b"")),
            Some("off") => std::fs::remove_file(&file)
                .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
            // vdm's state directory is root's alone: an ordinary account
            // can't see the file, so it is told so, not "off".
            Some("status") | None => match std::fs::metadata(&file) {
                Ok(_) => {
                    println!("login screen at boot: on");
                    std::process::exit(0)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    println!("login screen at boot: off");
                    std::process::exit(0)
                }
                Err(e) => {
                    eprintln!("vdm: {}: {e} (as root: sudo vdm login-screen status)", file.display());
                    std::process::exit(1)
                }
            },
            _ => {
                eprintln!("usage: vdm login-screen on | off | status");
                std::process::exit(2)
            }
        };
        match r {
            Ok(()) => {
                println!("login screen at boot: {} (from vdm's next start)", if file.exists() { "on" } else { "off" });
                std::process::exit(0)
            }
            Err(e) => {
                eprintln!("vdm: {}: {e} (as root: sudo vdm login-screen ...)", file.display());
                std::process::exit(1)
            }
        }
    }
    if args.get(1).map(String::as_str) == Some("greeter") {
        let line = if args.get(2).map(String::as_str) == Some("stop") { "greeter stop" } else { "greeter" };
        control_command(line);
    }
    let opt = |name: &str, default: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_else(|| default.to_string())
    };
    let socket = opt("--socket", paths::UNLOCK_SOCKET);
    let service = opt("--service", paths::UNLOCK_SERVICE);
    if sys::euid() != 0 {
        eprintln!("vdm: must run as root");
        std::process::exit(1);
    }
    // Our own PAM file, or nothing: without it PAM would use "other", which
    // differs between systems (review I2).
    if !paths::pam_service_exists(&service) {
        log(&format!(
            "{}/{service} is missing; not starting (the package or tools/install.sh puts it there)",
            paths::PAM_DIRS.join(" or ")
        ));
        std::process::exit(1);
    }
    sys::no_core_files();
    sys::no_debugger();
    // FreeBSD: vdm writes to syslog itself (log()); its standard output and
    // error, daemon(8)'s pipe, go to /dev/null, so no session or login screen
    // started from it holds that pipe: daemon waited for them to close it
    // before a restart could finish.
    #[cfg(target_os = "freebsd")]
    if let Ok(null) = std::fs::OpenOptions::new().write(true).open("/dev/null") {
        unsafe extern "C" {
            fn dup2(from: c_int, to: c_int) -> c_int;
        }
        // SAFETY: our own descriptors; /dev/null stays open in 1 and 2.
        unsafe {
            dup2(null.as_raw_fd(), 1);
            dup2(null.as_raw_fd(), 2);
        }
    }

    let listener = bind(&socket, 0o666);
    let session_listener = bind(paths::SESSION_SOCKET, 0o666);
    let control = bind(paths::CONTROL_SOCKET, 0o600);
    // Sleep, Restart, Shut Down (step 6): anyone may ask; vdm decides by who.
    let power = bind(paths::POWER_SOCKET, 0o666);
    // What may wake the machine, counted before each sleep, and what had its
    // waking taken for waking a laptop with its lid shut (wakers.rs).
    let usb = std::path::Path::new(vergence_dm::wakers::USB);
    let mut wake_counts = vergence_dm::wakers::Counts::new();
    let mut wake_muted: Vec<vergence_dm::wakers::Muted> = Vec::new();
    // Elevation (elevation milestone 1): anyone may ask; vdm decides.
    let elevate = bind(paths::ELEVATE_SOCKET, 0o666);
    // The login screen's socket: its account's only (threat model T9).
    let greeter_account = account(paths::GREETER_USER);
    let greeter_uid = greeter_account.as_ref().map(|a| a.uid);
    let greeter = greeter_uid.map(|uid| {
        let l = bind(paths::GREETER_SOCKET, 0o600);
        if let Err(e) = std::os::unix::fs::chown(paths::GREETER_SOCKET, Some(uid), None) {
            log(&format!("{}: {e}", paths::GREETER_SOCKET));
        }
        l
    });
    if greeter.is_none() {
        log(&format!("no {} account: no login screen (tools/install.sh makes it)", paths::GREETER_USER));
    }
    let login_service = paths::LOGIN_SERVICE.to_string();
    log(&format!("checking unlocks on {socket} with PAM service {service}; sessions on {}", paths::SESSION_SOCKET));

    let mut pauses = Pauses::load();
    // The check running for each uid, by its child's pid, with the client's
    // connection (the parent answers it when the child ends).
    let mut running: HashMap<c_int, (u32, UnixStream, bool)> = HashMap::new();
    // The servers registered to be locked before sleep, by account.
    let mut sessions: Vec<(u32, UnixStream)> = Vec::new();
    // Logins by their worker's pid: checking, then (yes) the running session
    // (made above, with an automatic login's).
    // The login screen at boot, where the machine is set up for it (step 7).
    let at_boot = paths::login_screen_file().is_file() && greeter_account.is_some();
    if at_boot {
        log(&format!("the login screen starts with vdm ({} is there)", paths::login_screen_file().display()));
    }
    // At boot (the machine up less than 3 minutes): at once, so the text
    // console shows only for a moment. Otherwise (vdm
    // restarted under running servers) after 6 s: they have registered by
    // then, and the login screen waits for them.
    let first = (at_boot && sys::uptime() >= 180).then(|| std::time::Instant::now() + Duration::from_secs(6));
    {
        // SAFETY: a handler that only sets an atomic; SIGTERM 15.
        unsafe { signal(15, note_stop as extern "C" fn(c_int) as usize) };
    }
    // Automatic login at boot (step 8): only at boot, only if turned on, and
    // only while the rules still hold (checked now, every boot: M6).
    let mut logins: HashMap<c_int, LoginRun> = HashMap::new();
    // Once per boot (finding 8: a vdm restarted soon after boot logged in
    // again): a mark in the run directory, which boot clears.
    let autologin_done = std::path::Path::new(paths::GREETER_SOCKET).with_file_name("autologin-done");
    if at_boot
        && sys::uptime() < 180
        && !autologin_done.exists()
        && std::fs::write(&autologin_done, b"").is_ok()
        && let Ok(wanted) = std::fs::read_to_string(paths::autologin_file())
    {
        let wanted = wanted.trim().to_string();
        match autologin_allowed() {
            Ok(user) if user == wanted => {
                let exec = vergence_dm::sessions::list()
                    .first()
                    .and_then(|e| std::fs::read_to_string(&e.file).ok())
                    .and_then(|t| vergence_dm::sessions::entry_exec(&t));
                match (account(&user), exec, UnixStream::pair()) {
                    (Some(acct), Some(exec), Ok((said, _other))) => {
                        let uid = acct.uid;
                        let vt = vergence_dm::vt::GREETER_VT + 1;
                        let plan = LoginPlan { account: acct, exec, vt };
                        // SAFETY: vdm is single-threaded; the worker runs the session and exits.
                        let pid = unsafe { fork() };
                        if pid == 0 {
                            reset_sigterm();
                            let mut code = 4;
                            let started = pam::session_only(paths::AUTOLOGIN_SERVICE, &user, true, &mut |h| {
                                code = run_session(h, &plan, None)
                            });
                            if let Err(e) = &started {
                                log(&format!("automatic login for {user}: {e}"));
                            }
                            // SAFETY: leave without running the parent's exit handlers.
                            unsafe { _exit(if started.is_ok() { code } else { 3 }) };
                        }
                        if pid > 0 {
                            log(&format!("automatic login for {user} on VT {vt}"));
                            logins.insert(
                                pid,
                                LoginRun { uid, name: user.clone(), client: None, said, vt, yes: true, keys: None },
                            );
                        }
                    }
                    _ => log(&format!("automatic login for {user}: no account or no session to start")),
                }
            }
            Ok(user) => {
                log(&format!("automatic login not done: it is set for {wanted}, but {user} is the one who can log in"))
            }
            Err(why) => log(&format!("automatic login not done: {why}")),
        }
    }
    let mut allowed_cache: Option<(std::time::Instant, Result<String, String>)> = None;
    // Elevation requests waiting for their prompt's answer, one per person.
    let mut elevations: Vec<Elevation> = Vec::new();
    let mut looking: Vec<Looking> = Vec::new();
    vergence_dm::install::run::left_over();
    // When a person last said no to a prompt (or let it run out), and how
    // many times in a row: a new request waits 10 s, then 20, 40 ... up to
    // 5 minutes (elevation review, finding 4: a program asking again and
    // again); a yes clears it.
    let mut declined: HashMap<u32, (std::time::Instant, u32)> = HashMap::new();
    let mut withdrawn = Withdrawn::default();
    // Connections that have said nothing yet.
    let mut asking = arrivals::Arrivals::new(arrivals::request);
    let mut asking_power = arrivals::Arrivals::new(arrivals::line);
    // Registered servers that began to say something, and since when.
    let mut half: HashMap<c_int, std::time::Instant> = HashMap::new();
    // Each registered server's pid, by its connection's descriptor (an
    // asker must run below one of its person's: finding 3).
    let mut session_pids: HashMap<c_int, u32> = HashMap::new();
    // vdm-wifi (vergence_dm::wifi): wpa_supplicant's sockets with only
    // Vergence's commands passed on; started now, again if it ends (after
    // a pause that grows while it keeps ending).
    let mut wifi_run = KeptChild::new("vdm-wifi");
    // A VPN's name servers are asked first only while its tunnel is up, and
    // they are kept where a restart does not clear them (resolv.rs): those of
    // tunnels that are not up are taken out now.
    for name in vergence_dm::vpn::sweep_names() {
        log(&format!("vpn {name}: not up; its name servers taken out"));
    }
    // vdm-bluetooth (vergence-bluetooth's helper.rs): BlueZ asked for the
    // people at the machine, who it learns of here (`at-machine`). Kept the
    // same way; it waits on its socket and does nothing until someone opens
    // the settings app's Bluetooth page.
    let mut bluetooth_run = KeptChild::new("vdm-bluetooth");
    // Everyone's saved passwords (keys/run.rs): a service per person logged in here.
    let mut services = keys::run::Services::new(KeptChild::new(keys::run::PROGRAM).program(), log);
    let mut greeter_run = Greeter {
        on: at_boot,
        pid: 0,
        started: std::time::Instant::now(),
        quick: 0,
        next: first,
        came_from: None,
        back_to: None,
    };
    // The power key, held from the system while a session is registered
    // (menus milestone 1: it opens the session dialog); one a vdm before
    // this one never gave back, given back first.
    vergence_dm::powerkey::recover();
    let mut power_hold: Option<vergence_dm::powerkey::Hold> = None;
    // FreeBSD: devd's pipe, for the power button the server cannot see, and
    // what of a line has come; tried again every 10 s while it is not there.
    let mut devd: Option<(UnixStream, Vec<u8>)> = None;
    let mut devd_next = std::time::Instant::now();
    loop {
        if STOPPING.load(std::sync::atomic::Ordering::Relaxed) {
            if let Some(h) = power_hold.take() {
                vergence_dm::powerkey::release(h);
            }
            if greeter_run.pid > 0 {
                // SAFETY: our own child (the worker passes it on to the server).
                unsafe { kill(greeter_run.pid, 15) };
                let until = std::time::Instant::now() + Duration::from_secs(3);
                while std::time::Instant::now() < until {
                    let mut status: c_int = 0;
                    // SAFETY: an out-parameter we own.
                    if unsafe { waitpid(greeter_run.pid, &mut status, WNOHANG) } == greeter_run.pid {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            // Its sockets go with it (finding 9: a lock checking for them
            // would have locked with no one to open it).
            for p in [
                socket.as_str(),
                paths::SESSION_SOCKET,
                paths::CONTROL_SOCKET,
                paths::POWER_SOCKET,
                paths::ELEVATE_SOCKET,
                paths::GREETER_SOCKET,
            ] {
                let _ = std::fs::remove_file(p);
            }
            services.stop();
            log("stopping (asked to); the login screen stopped, sessions run on");
            std::process::exit(0);
        }
        // The login screen, when wanted and not running, once its pause is over.
        // A yes: answer the login screen, which then gives way to the session.
        for l in logins.values_mut() {
            let mut b = [0u8; 1];
            // Its session is open, the home folder there.
            if l.yes {
                if l.keys.is_some() && matches!((&l.said).read(&mut b), Ok(1)) && b[0] == b'S' {
                    // Said once: without a person to start it for, what was typed goes.
                    let pair = l.keys.take();
                    if let Some(person) = keys_person(l.uid) {
                        services.start(person, pair);
                    }
                }
                continue;
            }
            if matches!((&l.said).read(&mut b), Ok(1)) && b[0] == b'Y' {
                l.yes = true;
                pauses.succeeded(l.uid);
                log(&format!("login for {}: yes; the session starts on VT {}", l.name, l.vt));
                if let Some(mut c) = l.client.take() {
                    let _ = c.set_write_timeout(Some(Duration::from_secs(1)));
                    let _ = proto::send_from_vdm(&mut c, &FromVdm::Done { ok: true, wait: 0 });
                }
                if greeter_run.pid > 0 {
                    // SAFETY: our own child; SIGTERM 15.
                    unsafe { kill(greeter_run.pid, 15) };
                }
            }
        }
        // After `vdm greeter stop`: the console it was asked from, once the login screen has gone.
        if let Some((vt, at)) = greeter_run.back_to
            && greeter_run.pid == 0
            && std::time::Instant::now() >= at
        {
            greeter_run.back_to = None;
            if let Err(e) = vergence_dm::vt::switch_to(vt) {
                log(&format!("back to VT {vt}: {e}"));
            }
        }
        // Never over a session: one of vdm's, or a server registered from a
        // console (whose end then brings the login screen).
        let session_running = logins.values().any(|l| l.yes) || !sessions.is_empty();
        if greeter_run.on
            && greeter_run.pid == 0
            && !session_running
            && greeter_run.next.is_none_or(|t| std::time::Instant::now() >= t)
        {
            greeter_run.next = None;
            let mut ours: Vec<c_int> = [
                Some(&listener),
                Some(&session_listener),
                Some(&control),
                Some(&power),
                Some(&elevate),
                greeter.as_ref(),
            ]
            .into_iter()
            .flatten()
            .map(|l| l.as_raw_fd())
            .collect();
            ours.extend(sessions.iter().map(|(_, s)| s.as_raw_fd()));
            ours.extend(running.values().map(|(_, s, _)| s.as_raw_fd()));
            ours.extend(
                logins
                    .values()
                    .flat_map(|l| [Some(l.said.as_raw_fd()), l.client.as_ref().map(|c| c.as_raw_fd())])
                    .flatten(),
            );
            ours.extend(
                elevations
                    .iter()
                    .flat_map(|e| [e.asker.fd(), e.checking.as_ref().map(|(_, s)| s.as_raw_fd())])
                    .flatten(),
            );
            ours.extend(elevations.iter().filter_map(|e| e.taken.as_ref().map(|t| t.as_raw_fd())));
            ours.extend(drive_fds());
            ours.extend(looking.iter().flat_map(|l| [l.program.as_raw_fd(), l.said.as_raw_fd()]));
            ours.extend(services.fds());
            ours.extend(asking.fds().chain(asking_power.fds()));
            ours.extend(logins.values().flat_map(LoginRun::keys_fds));
            match greeter_account.as_ref().map(|a| start_greeter(a.uid, a.gid, &ours)) {
                Some(Ok(pid)) => {
                    greeter_run.pid = pid;
                    greeter_run.started = std::time::Instant::now();
                    log(&format!("login screen started on VT {} (pid {pid})", vergence_dm::vt::GREETER_VT));
                }
                Some(Err(e)) => {
                    log(&format!("login screen: could not start: {e}"));
                    greeter_run.on = false;
                }
                None => greeter_run.on = false,
            }
        }
        // Children that ended: what PAM said for their account.
        loop {
            let mut status: c_int = 0;
            // SAFETY: an out-parameter we own.
            let pid = unsafe { waitpid(-1, &mut status, WNOHANG) };
            if pid <= 0 {
                break;
            }
            if pid == bluetooth_run.pid {
                bluetooth_run.ended(status);
                continue;
            }
            if pid == wifi_run.pid {
                wifi_run.ended(status);
                continue;
            }
            if services.ended(pid, status) {
                continue;
            }
            if let Some(words) = wallpapers_ended(pid, status)
                .or_else(|| erase_ended(pid, status))
                .or_else(|| install_ended(pid, status))
            {
                log(&words);
                continue;
            }
            if pid == greeter_run.pid {
                greeter_run.pid = 0;
                let ran = greeter_run.started.elapsed();
                // Stopped for a session: not a failure.
                let for_session = logins.values().any(|l| l.yes);
                greeter_run.quick = if ran < QUICK && !for_session { greeter_run.quick + 1 } else { 0 };
                log(&format!("login screen ended after {} s (status {status:#x})", ran.as_secs()));
                if greeter_run.on && greeter_run.quick >= GIVE_UP {
                    greeter_run.on = false;
                    log(&format!(
                        "login screen: ended {GIVE_UP} times in a row within {} s; not starting it again (see {}/greeter.log)",
                        QUICK.as_secs(),
                        paths::STATE_DIR
                    ));
                } else if greeter_run.on {
                    let pause = 1u64 << greeter_run.quick.min(6);
                    greeter_run.next = Some(std::time::Instant::now() + Duration::from_secs(pause));
                }
                continue;
            }
            if let Some(i) = looking.iter().position(|l| l.pid == pid) {
                let mut l = looking.remove(i);
                let found = l.found(status);
                let Looking { uid, name, plan, who, program, .. } = l;
                let id = vergence_dm::elevate::random_id();
                match found {
                    Err(why) => {
                        log(&format!("elevation: an install asked for by {who} ({name}): {why}"));
                        finish(program, Err(why));
                    }
                    Ok(found) => {
                        let action = vergence_dm::elevate::Action::Install { plan, found: Some(found) };
                        let ask = FromVdm::Ask { id, what: action.describe(), who: who.clone(), pages: true };
                        if tell_servers(&mut sessions, uid, &ask) {
                            log(&format!("elevation: {who} asks for {} ({name})", action.logged()));
                            elevations.push(Elevation {
                                id,
                                uid,
                                name,
                                action,
                                who,
                                asker: Asker::Program(program),
                                checking: None,
                                given_up: false,
                                since: std::time::Instant::now(),
                                taken: None,
                            });
                        } else {
                            finish(program, Err("the prompt could not be shown".into()));
                        }
                    }
                }
                continue;
            }
            if let Some(i) = elevations.iter().position(|e| {
                matches!(e.action, vergence_dm::elevate::Action::Install { .. })
                    && e.checking.as_ref().is_some_and(|(p, _)| *p == pid)
            }) {
                // Its pages, where a yes is a word and no password was checked.
                let mut e = elevations.remove(i);
                let yes = status == 0 && !e.given_up && !e.asker.gone(e.uid, &services);
                if let Some((_, mut server)) = e.checking.take() {
                    let _ = server.set_write_timeout(Some(Duration::from_secs(1)));
                    let _ = proto::send_from_vdm(&mut server, &FromVdm::Done { ok: yes, wait: 0 });
                }
                tell_servers(&mut sessions, e.uid, &FromVdm::Withdrawn(e.id));
                let words = format!("elevation: {} by {} through {}", e.action.logged(), e.name, e.who);
                match (e.action, e.asker, e.taken) {
                    (vergence_dm::elevate::Action::Install { plan, .. }, Asker::Program(program), Some(taken))
                        if yes =>
                    {
                        declined.remove(&e.uid);
                        withdrawn.0.remove(&e.uid);
                        install_begins(&plan, taken, program, words);
                    }
                    (_, asker, _) => {
                        log(&format!("{words}: declined"));
                        said_no(&mut declined, e.uid);
                        let wait = wait_declined(&declined, e.uid);
                        let no = Err(vergence_dm::elevate::DECLINED.into());
                        asker.finish(e.uid, &services, no, (keys::Refusal::Declined, wait));
                    }
                }
                continue;
            }
            if let Some(i) = elevations.iter().position(|e| e.checking.as_ref().is_some_and(|(p, _)| *p == pid)) {
                let code = if status & 0x7f == 0 { (status >> 8) & 0xff } else { -1 };
                let (_, mut server) = elevations[i].checking.take().expect("checking");
                let _ = server.set_write_timeout(Some(Duration::from_secs(1)));
                let uid = elevations[i].uid;
                if code == 0 && elevations[i].given_up && !elevations[i].action.done_in_the_check() {
                    // The password was right, but the prompt was closed while it was checked.
                    pauses.succeeded(uid);
                    let _ = proto::send_from_vdm(&mut server, &FromVdm::Done { ok: false, wait: 0 });
                    let e = elevations.remove(i);
                    log(&format!("elevation: {} by {} through {}: declined", e.action.name(), e.name, e.who));
                    said_no(&mut declined, uid);
                    let no = Err(vergence_dm::elevate::DECLINED.into());
                    let wait = wait_declined(&declined, uid);
                    e.asker.finish(uid, &services, no, (keys::Refusal::Declined, wait));
                } else if code == 0 || code == UNOPENED {
                    pauses.succeeded(uid);
                    declined.remove(&uid);
                    withdrawn.0.remove(&uid);
                    let e = elevations.remove(i);
                    let _ = proto::send_from_vdm(&mut server, &FromVdm::Done { ok: true, wait: 0 });
                    // Another session of the person's has the prompt up too.
                    tell_servers(&mut sessions, uid, &FromVdm::Withdrawn(e.id));
                    let e = match e {
                        Elevation {
                            action: vergence_dm::elevate::Action::Disk { ref job, .. },
                            asker: Asker::Program(program),
                            ..
                        } => {
                            let words = format!("elevation: {} by {} through {}", e.action.logged(), e.name, e.who);
                            erase_begins(job, program, words);
                            continue;
                        }
                        Elevation {
                            action: vergence_dm::elevate::Action::SshServer(c),
                            asker: Asker::Program(program),
                            ..
                        } => {
                            let words = format!("elevation: {} by {} through {}", e.action.logged(), e.name, e.who);
                            ssh_server_set(c, program, words);
                            continue;
                        }
                        e => e,
                    };
                    let asker = account(&e.name).filter(|a| a.uid == e.uid);
                    let outcome = match &e.action {
                        vergence_dm::elevate::Action::KeysOpen if code == UNOPENED => {
                            Err("they stay closed: no password reached them".into())
                        }
                        action => carry_out(action, asker.as_ref()),
                    };
                    log(&format!(
                        "elevation: {} by {} through {}: {}",
                        e.action.logged(),
                        e.name,
                        e.who,
                        match &outcome {
                            Ok(m) => m.clone(),
                            Err(m) => format!("failed: {m}"),
                        }
                    ));
                    // After the server's answer: the keyboard is the window's again.
                    e.asker.finish(uid, &services, outcome, (keys::Refusal::Trouble, 0));
                } else if code == UNMADE || code != 1 && elevations[i].action.sets_up() {
                    // Not done, or its process ended in the middle: over either
                    // way, since the prompt has no page to go on from.
                    if code == UNMADE {
                        pauses.succeeded(uid);
                        declined.remove(&uid);
                        withdrawn.0.remove(&uid);
                    }
                    let e = elevations.remove(i);
                    log(&format!("elevation: {} by {} through {}: not done", e.action.logged(), e.name, e.who));
                    let _ = proto::send_from_vdm(&mut server, &FromVdm::Done { ok: false, wait: 0 });
                    tell_servers(&mut sessions, uid, &FromVdm::Withdrawn(e.id));
                    // The service knows why, and says it.
                    e.asker.finish(uid, &services, Err("not done".into()), (keys::Refusal::Trouble, 0));
                } else {
                    if code == 1 {
                        pauses.failed(uid);
                    }
                    let wait = pauses.wait(uid);
                    log(&format!(
                        "elevation: {} by {}: {}",
                        elevations[i].action.name(),
                        elevations[i].name,
                        if code == 1 {
                            format!("wrong password (a pause of {wait} s)")
                        } else {
                            format!("not checked (status {code})")
                        }
                    ));
                    let _ = proto::send_from_vdm(
                        &mut server,
                        &FromVdm::Done { ok: false, wait: wait.min(u16::MAX as u64) as u16 },
                    );
                    if elevations[i].given_up {
                        let e = elevations.remove(i);
                        log(&format!("elevation: {} by {} through {}: declined", e.action.name(), e.name, e.who));
                        tell_servers(&mut sessions, uid, &FromVdm::Withdrawn(e.id));
                        said_no(&mut declined, uid);
                        let wait = wait.max(wait_declined(&declined, uid));
                        let no = Err(vergence_dm::elevate::DECLINED.into());
                        e.asker.finish(uid, &services, no, (keys::Refusal::Declined, wait));
                    }
                }
                continue;
            }
            if let Some(mut l) = logins.remove(&pid) {
                let code = if status & 0x7f == 0 { (status >> 8) & 0xff } else { -1 };
                if l.yes {
                    log(&format!("session for {} on VT {}: over (status {code})", l.name, l.vt));
                    // The login screen again, if it is wanted.
                    if greeter_run.on && greeter_run.pid == 0 {
                        greeter_run.quick = 0;
                        greeter_run.next = None;
                    }
                    continue;
                }
                match code {
                    1 => {
                        pauses.failed(l.uid);
                        log(&format!(
                            "login for {}: no (a pause of {} s before the next try)",
                            l.name,
                            pauses.wait(l.uid)
                        ));
                    }
                    2 => log(&format!("login for {}: given up", l.name)),
                    -1 => log(&format!("login for {}: the check ran out of time", l.name)),
                    _ => log(&format!("login for {}: PAM could not run (status {code})", l.name)),
                }
                if let Some(mut c) = l.client.take() {
                    let _ = c.set_write_timeout(Some(Duration::from_secs(1)));
                    let wait = pauses.wait(l.uid).min(u16::MAX as u64) as u16;
                    let _ = proto::send_from_vdm(&mut c, &FromVdm::Done { ok: false, wait });
                }
                continue;
            }
            let Some((uid, mut client, login)) = running.remove(&pid) else { continue };
            let what = if login { "login" } else { "unlock" };
            let code = if status & 0x7f == 0 { (status >> 8) & 0xff } else { -1 };
            // Saved passwords that stay closed are not the unlock's failure.
            let code = if code == UNOPENED { 0 } else { code };
            let who = user_name(uid).unwrap_or_else(|| uid.to_string());
            match code {
                0 => {
                    log(&format!("{what} for {who}: yes"));
                    pauses.succeeded(uid);
                }
                1 => {
                    pauses.failed(uid);
                    log(&format!("{what} for {who}: no (a pause of {} s before the next try)", pauses.wait(uid)));
                }
                2 => log_refused(&format!("{what} for {who}: given up")),
                -1 => log(&format!("{what} for {who}: the check ran out of time")),
                _ => log_refused(&format!("{what} for {who}: PAM could not run (status {code})")),
            }
            // The answer, with the pause it starts, so the lock counts it down at once.
            let _ = client.set_write_timeout(Some(Duration::from_secs(1)));
            let wait = pauses.wait(uid).min(u16::MAX as u64) as u16;
            let _ = proto::send_from_vdm(&mut client, &FromVdm::Done { ok: code == 0, wait });
        }
        // The power key: the session's while one is registered, else the system's.
        if !sessions.is_empty() && power_hold.is_none() {
            let (h, done) = vergence_dm::powerkey::hold();
            log(&format!(
                "power key: the session's ({})",
                if done.is_empty() { "nothing to hold it from" } else { &done }
            ));
            power_hold = Some(h);
        } else if sessions.is_empty()
            && let Some(h) = power_hold.take()
        {
            vergence_dm::powerkey::release(h);
            log("power key: the system's again");
        }
        if cfg!(target_os = "freebsd") && devd.is_none() && std::time::Instant::now() >= devd_next {
            devd_next = std::time::Instant::now() + Duration::from_secs(10);
            if let Ok(s) = UnixStream::connect(vergence_dm::powerkey::DEVD_PIPE)
                && s.set_nonblocking(true).is_ok()
            {
                devd = Some((s, Vec::new()));
            }
        }
        if bluetooth_run.pid == 0 && std::time::Instant::now() >= bluetooth_run.next {
            bluetooth_run.start();
        }
        if wifi_run.pid == 0 && std::time::Instant::now() >= wifi_run.next {
            wifi_run.start();
        }
        let mut fds: Vec<PollFd> =
            [Some(&listener), Some(&session_listener), Some(&control), Some(&power), Some(&elevate), greeter.as_ref()]
                .into_iter()
                .flatten()
                .map(|l| PollFd { fd: l.as_raw_fd(), events: 1, revents: 0 })
                .collect();
        if let Some((d, _)) = &devd {
            fds.push(PollFd { fd: d.as_raw_fd(), events: 1, revents: 0 });
        }
        let first_session = fds.len();
        half.retain(|fd, _| sessions.iter().any(|(_, s)| s.as_raw_fd() == *fd));
        // Below zero: not looked at, or one that hung up would end every wait.
        let looked_at = |fd: c_int| if half.contains_key(&fd) { -1 } else { fd };
        fds.extend(sessions.iter().map(|(_, s)| PollFd { fd: looked_at(s.as_raw_fd()), events: 1, revents: 0 }));
        let registered = first_session..fds.len();
        // What the saved passwords' services ask is heard at once.
        fds.extend(services.channels().map(|fd| PollFd { fd, events: 1, revents: 0 }));
        // SAFETY: pollfds we own. A check running: look again in 50 ms, so its
        // answer goes out as soon as it ends; none: a second's wait.
        let wait = if running.is_empty()
            && elevations.iter().all(|e| e.checking.is_none())
            && looking.is_empty()
            && greeter_run.next.is_none()
            && greeter_run.back_to.is_none()
            && logins.values().all(|l| l.yes && l.keys.is_none())
            && !services.busy()
        {
            1000
        } else {
            50
        };
        let wait = asking_power.look_again(asking.look_again(wait));
        let wait = if half.is_empty() { wait } else { wait.min(arrivals::LOOK_AGAIN) };
        unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, wait) };
        // devd's lines: the power button pressed, while the key is the
        // session's, goes to every registered server (FreeBSD).
        if let Some((d, pending)) = devd.as_mut() {
            let mut buf = [0u8; 4096];
            let mut gone = false;
            loop {
                match d.read(&mut buf) {
                    Ok(0) => {
                        gone = true;
                        break;
                    }
                    Ok(n) => pending.extend_from_slice(&buf[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        gone = true;
                        break;
                    }
                }
            }
            let mut pressed = false;
            while let Some(i) = pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = pending.drain(..=i).collect();
                pressed |= vergence_dm::powerkey::is_power_button(&String::from_utf8_lossy(&line));
            }
            // A line that never ends is not kept for ever.
            if pending.len() > 16 * 1024 {
                pending.clear();
            }
            if pressed && power_hold.is_some() {
                log("power key: pressed; the session asks");
                for (_, s) in sessions.iter_mut() {
                    let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
                    let _ = proto::send_from_vdm(s, &FromVdm::PowerKey);
                }
            }
            if gone {
                devd = None;
            }
        }
        // A registered server that went away (or said something out of turn):
        // dropped.
        let gone: Vec<usize> = fds[registered]
            .iter()
            .enumerate()
            .filter(|(_, f)| f.revents != 0 || f.fd < 0)
            .map(|(i, _)| (i, sessions[i].1.as_raw_fd()))
            .collect::<Vec<_>>()
            .into_iter()
            .filter(|&(i, fd)| {
                let s = &sessions[i].1;
                // Not all of it yet: nobody waits for the rest.
                if arrivals::ready(s, arrivals::said) == Some(false) {
                    let since = half.entry(fd).or_insert_with(std::time::Instant::now);
                    return since.elapsed() > Duration::from_secs(1);
                }
                half.remove(&fd);
                !hear_session(s, std::time::Instant::now() + Duration::from_millis(100))
            })
            .map(|(i, _)| i)
            .collect();
        for i in gone.into_iter().rev() {
            // Its number may be another's before this turn is over.
            half.remove(&sessions.remove(i).1.as_raw_fd());
        }
        // A server registering: the connection is the registration.
        // Only a server on one of the machine's consoles counts as someone at
        // the machine (finding 4: an ssh login registering got Sleep,
        // Restart and Shut Down, and kept the login screen away).
        if let Ok((s, _)) = session_listener.accept() {
            let _ = s.set_nonblocking(false);
            let console = sys::peer_pid(&s).is_some_and(sys::on_console);
            match sys::peer_uid(&s) {
                Some(uid) if uid != 0 && uid >= paths::MIN_UID && !console => {
                    log_refused(&format!(
                        "session registration from {} refused: not on a console of this machine",
                        user_name(uid).unwrap_or_else(|| uid.to_string())
                    ));
                }
                Some(uid) if uid != 0 && uid >= paths::MIN_UID => {
                    if sessions.iter().filter(|(u, _)| *u == uid).count() >= SESSIONS_PER_UID
                        && let Some(oldest) = sessions
                            .iter()
                            // Not a display server first: it must not push one out.
                            .position(|(u, st)| {
                                let p = session_pids.get(&st.as_raw_fd());
                                *u == uid && !p.is_some_and(|p| vergence_dm::elevate::is_server(*p))
                            })
                            .or_else(|| sessions.iter().position(|(u, _)| *u == uid))
                    {
                        sessions.remove(oldest);
                    }
                    if let Some(p) = sys::peer_pid(&s) {
                        session_pids.insert(s.as_raw_fd(), p);
                    }
                    sessions.push((uid, s));
                    // A session the login screen did not start has its service from here;
                    // so has one whose login's yes is not read yet, with what was typed.
                    if let Some(person) = keys_person(uid) {
                        let pair = logins.values_mut().find(|l| l.uid == uid).and_then(|l| l.keys.take());
                        services.start(person, pair);
                    }
                }
                _ => {}
            }
        }
        // The saved passwords' services: whose sessions there are, and which
        // display servers say whether they are locked.
        let mut desks: HashMap<u32, Vec<u32>> = HashMap::new();
        for (uid, s) in &sessions {
            desks.entry(*uid).or_default().extend(session_pids.get(&s.as_raw_fd()));
        }
        let here: Vec<u32> = desks.keys().copied().chain(logins.values().filter(|l| l.yes).map(|l| l.uid)).collect();
        services.keep(&here);
        services.tick();
        services.desks(&desks, vergence_dm::elevate::is_server);
        // What they ask, for the Passwords window.
        for (uid, service, m) in services.said() {
            let tell = |m| {
                if let Some(c) = services.hand(uid) {
                    let _ = c.send(&m);
                }
            };
            match m {
                keys::Message::Look { number, process } => {
                    let window = vergence_dm::elevate::is_passwords(process, uid)
                        && at_machine(&sessions, &session_pids, &logins, uid, process);
                    tell(keys::Message::Looked { number, window });
                }
                keys::Message::Drop(n) => {
                    let of_it = |e: &&mut Elevation| {
                        e.uid == uid && matches!(e.asker, Asker::Keys { number, .. } if number == n)
                    };
                    if let Some(e) = elevations.iter_mut().find(of_it) {
                        // Over at once, or when its check ends; the prompt goes now.
                        let id = e.id;
                        if let Asker::Keys { dropped, .. } = &mut e.asker {
                            *dropped = true;
                        }
                        tell_servers(&mut sessions, uid, &FromVdm::Withdrawn(id));
                    }
                }
                keys::Message::Want(w) => {
                    use keys::Refusal;
                    let person = user_name(uid).and_then(|n| account(&n)).filter(|a| may_log_in(a.uid, &a.shell));
                    let pause = wait_declined(&declined, uid).max(pauses.wait(uid)).max(withdrawn.wait(uid));
                    let no = |why, wait: u64| {
                        let wait = wait.min(u16::MAX.into()) as u16;
                        tell(keys::Message::Refused { number: w.number, why, wait });
                    };
                    let Some(person) = person.filter(|_| {
                        // The installed window alone, whatever the service says.
                        vergence_dm::elevate::is_passwords(w.process, uid)
                            && at_machine(&sessions, &session_pids, &logins, uid, w.process)
                    }) else {
                        no(Refusal::NotHere, 0);
                        continue;
                    };
                    if elevations.iter().any(|e| e.uid == uid) {
                        no(Refusal::Busy, 0);
                    } else if pause > 0 {
                        no(Refusal::Wait, pause);
                    } else if !paths::pam_service_exists(paths::ELEVATE_SERVICE) {
                        log(&format!("{}/{} is missing", paths::PAM_DIRS[0], paths::ELEVATE_SERVICE));
                        no(Refusal::Trouble, 0);
                    } else {
                        let id = vergence_dm::elevate::random_id();
                        let action = vergence_dm::elevate::Action::Keys { purpose: w.purpose, about: w.about };
                        let who = vergence_dm::elevate::program_shown(w.process);
                        let what = action.describe();
                        // It would be cut, and the person would say yes to half of it.
                        if what.len() > proto::MAX_TEXT {
                            no(Refusal::TooLong, 0);
                            continue;
                        }
                        let ask = FromVdm::Ask { id, what, who: who.clone(), pages: false };
                        if tell_servers(&mut sessions, uid, &ask) {
                            log(&format!("elevation: {who} asks for {} ({})", action.name(), person.name));
                            elevations.push(Elevation {
                                id,
                                uid,
                                name: person.name,
                                action,
                                who,
                                asker: Asker::Keys { number: w.number, service, dropped: false },
                                checking: None,
                                given_up: false,
                                since: std::time::Instant::now(),
                                taken: None,
                            });
                        } else {
                            no(Refusal::Trouble, 0);
                        }
                    }
                }
                _ => {}
            }
        }
        // Root's: lock every session before sleeping.
        if let Ok((mut s, _)) = control.accept() {
            let _ = s.set_nonblocking(false);
            if sys::peer_uid(&s) == Some(0) {
                use std::io::{BufRead, BufReader};
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                let _ = BufReader::new(&s).read_line(&mut line);
                let answer = match line.trim() {
                    "before-sleep" => {
                        wake_counts = vergence_dm::wakers::counts(usb);
                        logins.values_mut().for_each(|l| l.keys = None);
                        services.close();
                        let said = lock_all(&mut sessions);
                        // Again, for a password typed while the screens locked.
                        services.close();
                        services.closed();
                        said
                    }
                    "greeter" if greeter_account.is_none() => format!("no {} account (tools/install.sh makes it)", paths::GREETER_USER),
                    // Not over someone's session: the login screen would take the screen
                    // from it (it once started over a running session by mistake).
                    "greeter" if !greeter_run.on && (!sessions.is_empty() || logins.values().any(|l| l.yes)) => {
                        "not started: someone is logged in (log out first; it comes back by itself after a login screen's session)".to_string()
                    }
                    "greeter" => {
                        if !greeter_run.on {
                            greeter_run.came_from = vergence_dm::vt::active().filter(|v| *v != vergence_dm::vt::GREETER_VT);
                        }
                        greeter_run.on = true;
                        greeter_run.quick = 0;
                        if greeter_run.pid == 0 {
                            greeter_run.next = None;
                        }
                        format!("the login screen is on VT {} (Ctrl+Alt+F{0})", vergence_dm::vt::GREETER_VT)
                    }
                    "greeter stop" => {
                        greeter_run.on = false;
                        greeter_run.next = None;
                        if greeter_run.pid > 0 {
                            // SAFETY: our own child; SIGTERM 15.
                            unsafe { kill(greeter_run.pid, 15) };
                        }
                        // Back to the console it was asked from (once it has let go of the seat).
                        if let Some(vt) = greeter_run.came_from.take() {
                            greeter_run.back_to = Some((vt, std::time::Instant::now() + Duration::from_millis(500)));
                        }
                        "the login screen is stopping".to_string()
                    }
                    cmd if cmd.starts_with("autologin on") => {
                        let asked = cmd.strip_prefix("autologin on").map(str::trim).filter(|u| !u.is_empty());
                        match autologin_allowed() {
                            Ok(user) if asked.is_none_or(|a| a == user) => match std::fs::write(paths::autologin_file(), format!("{user}\n")) {
                                Ok(()) => {
                                    log(&format!("automatic login turned on for {user}"));
                                    format!("automatic login is on for {user} (at boot; the rules are checked again each time)")
                                }
                                Err(e) => format!("not turned on: {e}"),
                            },
                            Ok(user) => format!("not turned on: only {user} can log in here"),
                            Err(why) => format!("not turned on: {why}"),
                        }
                    }
                    "autologin off" => {
                        let _ = std::fs::remove_file(paths::autologin_file());
                        log("automatic login turned off");
                        "automatic login is off".to_string()
                    }
                    other => format!("unknown: {other}"),
                };
                let _ = s.write_all(format!("{answer}\n").as_bytes());
            }
        }
        // Sleep, Restart, Shut Down (step 6): for root, the login screen
        // when no one is logged in, and anyone with a session here; restart
        // and shut down not while someone else has one (review M2).
        let registered = |pid: u32| {
            sessions.iter().any(|(_, s)| session_pids.get(&s.as_raw_fd()) == Some(&pid))
                && vergence_dm::elevate::is_server(pid)
        };
        if let Some((mut s, until)) = asking_power.next(&power, registered) {
            use std::io::{BufRead, BufReader};
            let mut line = String::new();
            // One short line within a second, or nothing (finding 3).
            let _ = BufReader::new(sys::Deadline { stream: &s, until }.take(64)).read_line(&mut line);
            let uid = sys::peer_uid(&s);
            let has_session =
                |u: u32| sessions.iter().any(|(x, _)| *x == u) || logins.values().any(|l| l.yes && l.uid == u);
            let others = |u: u32| sessions.iter().any(|(x, _)| *x != u) || logins.values().any(|l| l.yes && l.uid != u);
            // Who may ask for sleep: root, the login screen with nobody logged in,
            // and anyone with a session at the machine.
            let at_machine = |u: u32| {
                u == 0
                    || (Some(u) == greeter_uid && !logins.values().any(|l| l.yes))
                    || (u >= paths::MIN_UID && has_session(u))
            };
            let who = uid.map(|u| user_name(u).unwrap_or_else(|| u.to_string())).unwrap_or_else(|| "?".into());
            // A screen's brightness (brightness milestone 1): for root and
            // anyone with a session here, as Sleep; the screen named by its
            // connector, its control found again in vergence_dm. On a thread:
            // a monitor over DDC/CI takes its time, and vdm's loop must not wait.
            // The VPNs the machine keeps (vpn.rs): the list, and one up or down,
            // for root and anyone with a session here. On a thread too: a
            // tunnel's server is found by name, which can take seconds.
            if let Some(wanted) = vergence_dm::vpn::Wanted::from_line(&line) {
                let allowed = uid.is_some_and(|u| u == 0 || (u >= paths::MIN_UID && has_session(u)));
                if !allowed {
                    log_refused(&format!("{} for {who}: refused (no session here)", wanted.words()));
                    let _ = s.write_all(b"no: only someone logged in at this machine can do that\n");
                } else if VPN_BUSY.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= VPN_AT_ONCE {
                    VPN_BUSY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    let _ = s.write_all(b"no: busy\n");
                } else {
                    std::thread::spawn(move || {
                        let answer = vergence_dm::vpn::answer(&wanted);
                        if wanted != vergence_dm::vpn::Wanted::List {
                            log(&format!("{} for {who}: {}", wanted.words(), answer.split(' ').next().unwrap_or("?")));
                        }
                        let _ = s.write_all(format!("{answer}\n").as_bytes());
                        VPN_BUSY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    });
                }
            } else if line.trim() == vergence_dm::ssh_server::RUN {
                // Whether the SSH server is on, and takes passwords: a process of
                // its own, whose tools take a moment.
                if !uid.is_some_and(|u| u == 0 || (u >= paths::MIN_UID && has_session(u))) {
                    log_refused(&format!("{} for {who}: refused (no session here)", line.trim()));
                    let _ = s.write_all(b"no: only someone logged in at this machine can ask that\n");
                } else if VPN_BUSY.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= VPN_AT_ONCE {
                    VPN_BUSY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    let _ = s.write_all(b"no: busy\n");
                } else {
                    std::thread::spawn(move || {
                        let answer = match vergence_dm::ssh_server::ask_anew("state") {
                            Ok(said) => format!("ok {said}\n"),
                            Err(why) => format!("no: {why}\n"),
                        };
                        let _ = s.write_all(answer.as_bytes());
                        VPN_BUSY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    });
                }
            } else if line.trim().starts_with("brightness") || vergence_dm::monitor::is_ours(&line) {
                let parts: Vec<String> = line.split_whitespace().map(str::to_string).collect();
                let allowed = uid.is_some_and(|u| u == 0 || (u >= paths::MIN_UID && has_session(u)));
                let known = (parts.len() == 1 && parts[0] == "brightness-list")
                    || (parts.len() == 3 && parts[0] == "brightness")
                    || vergence_dm::monitor::is_ours(&line);
                if !known {
                    let _ = s.write_all(b"no: not understood\n");
                } else if !allowed {
                    log_refused(&format!("brightness for {who}: refused (no session here)"));
                    let _ = s.write_all(b"no: only someone logged in at this machine can do that\n");
                } else if BRIGHTNESS_BUSY.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= BRIGHTNESS_AT_ONCE {
                    // A program asking faster than monitors answer: not a thread each.
                    BRIGHTNESS_BUSY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    let _ = s.write_all(b"no: busy\n");
                } else {
                    std::thread::spawn(move || {
                        let answer = if parts[0] == "brightness-list" {
                            format!("ok {}", vergence_dm::brightness::list_externals())
                        } else if vergence_dm::monitor::is_ours(&parts[0]) {
                            // A monitor's color controls (monitor.rs).
                            let asked = parts.join(" ");
                            let answer = vergence_dm::monitor::answer(&asked);
                            if parts[0] == "monitor-set" {
                                log(&format!("{asked} for {who}: {answer}"));
                            }
                            answer
                        } else {
                            match vergence_dm::brightness::set_named(&parts[1], &parts[2]) {
                                Ok(()) => "ok".to_string(),
                                Err(why) => {
                                    log(&format!("brightness: {} {} for {who}: {why}", parts[1], parts[2]));
                                    format!("no: {why}")
                                }
                            }
                        };
                        let _ = s.write_all(format!("{answer}\n").as_bytes());
                        BRIGHTNESS_BUSY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    });
                }
            } else {
                let answer = match line.trim() {
                    // Whether an account has a session here (bluetooth.rs): asked by
                    // root's vdm-bluetooth before it asks BlueZ for that account.
                    // Told to root alone: who is logged in is nobody else's to ask.
                    l if vergence_dm::bluetooth::at_machine_wanted(l).is_some() => {
                        match (uid, vergence_dm::bluetooth::at_machine_wanted(l)) {
                            (Some(0), Some(u)) if u == 0 || (u >= paths::MIN_UID && has_session(u)) => {
                                "yes".to_string()
                            }
                            (Some(0), Some(_)) => "no".to_string(),
                            _ => "no: not understood".to_string(),
                        }
                    }
                    // Bluetooth on or off (bluetooth.rs): for root and anyone with a
                    // session here, as a screen's brightness.
                    l if vergence_dm::bluetooth::wanted(l).is_some() => {
                        let on = vergence_dm::bluetooth::wanted(l) == Some(true);
                        let word = if on { "on" } else { "off" };
                        if !uid.is_some_and(|u| u == 0 || (u >= paths::MIN_UID && has_session(u))) {
                            log_refused(&format!("bluetooth {word} for {who}: refused (no session here)"));
                            "no: only someone logged in at this machine can do that".to_string()
                        } else {
                            match vergence_dm::bluetooth::set(on) {
                                Ok(()) => {
                                    log(&format!("bluetooth {word} for {who}"));
                                    "ok".to_string()
                                }
                                Err(e) => {
                                    log(&format!("bluetooth {word} for {who}: {e}"));
                                    format!("no: {e}")
                                }
                            }
                        }
                    }
                    // What the settings app's Login page shows (anyone may ask).
                    "login-state" => {
                        let auto = std::fs::read_to_string(paths::autologin_file())
                            .ok()
                            .map(|t| t.trim().to_string())
                            .filter(|t| !t.is_empty());
                        format!(
                            "login-screen={}\tautologin={}\tallowed={}",
                            if paths::login_screen_file().is_file() { "on" } else { "off" },
                            auto.as_deref().unwrap_or("-"),
                            match allowed_cached(&mut allowed_cache) {
                                Ok(u) => u,
                                Err(why) => format!("no: {why}"),
                            }
                        )
                    }
                    // The lid opened (the server at the machine says): what was kept
                    // from waking the machine may wake it again (wakers.rs).
                    vergence_dm::power::LID_OPEN => {
                        if !uid.is_some_and(at_machine) {
                            "no: only someone logged in at this machine can do that".to_string()
                        } else {
                            for m in wake_muted.drain(..) {
                                match vergence_dm::wakers::restore(usb, &m) {
                                    Ok(true) => log(&format!("wake: {} ({}) may wake the machine again", m.id, m.name)),
                                    Ok(false) => {}
                                    Err(e) => log(&format!("wake: {} ({}): not given back: {e}", m.id, m.name)),
                                }
                            }
                            "ok".to_string()
                        }
                    }
                    // The battery is almost empty, the server says: vdm reads it too,
                    // and only then shuts down whoever else is logged in (power.rs).
                    vergence_dm::power::BATTERY_SHUT_DOWN
                        if !vergence_dm::power::battery_almost_empty(&vergence_power::power()) =>
                    {
                        log_refused(&format!(
                            "power: shut-down for the battery, for {who}: refused (it is not that low)"
                        ));
                        "no: the battery is not that low".to_string()
                    }
                    word => match (
                        vergence_dm::power::Power::from_word(match word {
                            vergence_dm::power::LID_SLEEP => vergence_dm::power::Power::Sleep.word(),
                            vergence_dm::power::BATTERY_SHUT_DOWN => vergence_dm::power::Power::ShutDown.word(),
                            w => w,
                        }),
                        uid,
                    ) {
                        (None, _) | (_, None) => "no: not understood".to_string(),
                        (Some(p), Some(u)) => {
                            let allowed = at_machine(u);
                            // Awake with the lid shut: whatever has signaled a waking since
                            // the last sleep began woke it, and would again.
                            if allowed && word == vergence_dm::power::LID_SLEEP {
                                let now = vergence_dm::wakers::counts(usb);
                                for m in vergence_dm::wakers::risen(&wake_counts, &now) {
                                    match vergence_dm::wakers::mute(usb, &m) {
                                        Ok(()) => {
                                            log(&format!(
                                                "wake: {} ({}) woke the machine with its lid shut; it cannot until the lid opens",
                                                m.id, m.name
                                            ));
                                            wake_muted.push(m);
                                        }
                                        Err(e) => log(&format!("wake: {} ({}): still may wake it: {e}", m.id, m.name)),
                                    }
                                }
                            }
                            if !allowed {
                                log_refused(&format!("power: {} for {who}: refused (no session here)", p.word()));
                                "no: only someone logged in at this machine can do that".to_string()
                            } else if let Some(what) =
                                drive_work().filter(|_| word != vergence_dm::power::BATTERY_SHUT_DOWN)
                            {
                                // The drive would be left without a volume, or with
                                // half a system. An empty battery does not wait for it.
                                log_refused(&format!("power: {} for {who}: refused ({})", p.word(), what.words()));
                                format!("no: {}; try again when it is finished", what.words())
                            } else if p != vergence_dm::power::Power::Sleep
                                && word != vergence_dm::power::BATTERY_SHUT_DOWN
                                && u != 0
                                && others(u)
                            {
                                log_refused(&format!(
                                    "power: {} for {who}: refused (someone else is logged in)",
                                    p.word()
                                ));
                                "no: someone else is logged in".to_string()
                            } else {
                                let (cmd, args) = p.command();
                                let started = std::process::Command::new(cmd)
                                    .args(args)
                                    .env_clear()
                                    .env("PATH", SYSTEM_PATH)
                                    .stdin(std::process::Stdio::null())
                                    .stdout(std::process::Stdio::null())
                                    .stderr(std::process::Stdio::null())
                                    .spawn();
                                match started {
                                    Ok(_) => {
                                        log(&format!("power: {} for {who} ({cmd})", p.word()));
                                        "ok".to_string()
                                    }
                                    Err(e) => {
                                        log(&format!("power: {} for {who}: {cmd}: {e}", p.word()));
                                        format!("no: {cmd}: {e}")
                                    }
                                }
                            }
                        }
                    },
                };
                let _ = s.write_all(format!("{answer}\n").as_bytes());
            }
        }
        // Elevation prompts that waited too long: over.
        let now = std::time::Instant::now();
        // A disk that does not answer: nothing is asked then.
        while let Some(i) =
            looking.iter().position(|l| now.duration_since(l.since) > vergence_dm::install::run::LOOK_LIMIT)
        {
            let l = looking.remove(i);
            log(&format!("elevation: an install asked for by {}: the disk did not answer", l.who));
            // SAFETY: a child of ours that was not reaped yet, and its group.
            unsafe { kill(-l.pid, 9) };
            finish(l.program, Err("the disk does not answer".into()));
        }
        while let Some(i) =
            elevations.iter().position(|e| e.checking.is_none() && now.duration_since(e.since) > ELEVATION_LIMIT)
        {
            let e = elevations.remove(i);
            log(&format!(
                "elevation: {} by {} through {}: no answer in {} s",
                e.action.name(),
                e.name,
                e.who,
                ELEVATION_LIMIT.as_secs()
            ));
            said_no(&mut declined, e.uid);
            tell_servers(&mut sessions, e.uid, &FromVdm::Withdrawn(e.id));
            let wait = wait_declined(&declined, e.uid);
            let no = Err("no answer at the prompt".into());
            e.asker.finish(e.uid, &services, no, (keys::Refusal::NoAnswer, wait));
        }
        // A request whose program went away, or whose person has no session
        // left, is over (finding 7): it is not carried out for no one.
        while let Some(i) = elevations.iter().position(|e| {
            e.checking.is_none() && (e.asker.gone(e.uid, &services) || !sessions.iter().any(|(u, _)| *u == e.uid))
        }) {
            let e = elevations.remove(i);
            log(&format!(
                "elevation: {} by {} through {}: withdrawn (the program or the session went away)",
                e.action.name(),
                e.name,
                e.who
            ));
            withdrawn.one(e.uid);
            tell_servers(&mut sessions, e.uid, &FromVdm::Withdrawn(e.id));
            // The service keeps the request's place until it is answered.
            if matches!(e.asker, Asker::Keys { .. }) {
                e.asker.finish(e.uid, &services, Err(String::new()), (keys::Refusal::Closed, 0));
            }
        }
        // Elevation (elevation milestone 1): a program asking for a
        // named action, or the person's server answering or declining.
        let registered = |pid: u32| {
            sessions.iter().any(|(_, s)| session_pids.get(&s.as_raw_fd()) == Some(&pid))
                && vergence_dm::elevate::is_server(pid)
        };
        let arrived = asking.next(&elevate, registered);
        if let Some((mut c, until)) = arrived {
            let (uid, pid) = (sys::peer_uid(&c), sys::peer_pid(&c));
            // Who asks, from the kernel, before anything it sends is read (finding 2).
            let who = pid.map(vergence_dm::elevate::program_shown).unwrap_or_default();
            let first = {
                let mut r = sys::Deadline { stream: &c, until };
                proto::read_request(&mut r)
            };
            let refuse_with = |mut c: UnixStream, why: &str| {
                let _ = proto::send_from_vdm(&mut c, &FromVdm::Error(why.into()));
                let _ = proto::send_from_vdm(&mut c, &FromVdm::Done { ok: false, wait: 0 });
            };
            match (first, uid, pid) {
                (Ok(ToVdm::Act(words)), Some(uid), Some(pid)) => {
                    let acct = user_name(uid).and_then(|n| account(&n));
                    let action = vergence_dm::elevate::Action::parse(&words);
                    let at_console = at_machine(&sessions, &session_pids, &logins, uid, pid);
                    let pam_file = paths::pam_service_exists(paths::ELEVATE_SERVICE);
                    let wait_declined = wait_declined(&declined, uid);
                    match (acct, action) {
                        (_, Err(why)) => refuse_with(c, &why),
                        (None, _) => refuse_with(c, "no such account"),
                        (Some(a), Ok(_)) if !may_log_in(a.uid, &a.shell) || !at_console => {
                            refuse_with(c, "only someone logged in at this machine can ask")
                        }
                        (Some(a), Ok(action)) if !action.own_account_only() && !is_admin(&a.name, a.gid) => {
                            log_refused(&format!("elevation: refused for {} (not in {})", a.name, paths::ADMIN_GROUP));
                            refuse_with(
                                c,
                                &format!("only an administrator (the {} group) can do that", paths::ADMIN_GROUP),
                            );
                        }
                        (Some(a), Ok(action)) if action.free_when_live() && sys::live_session() => {
                            let outcome = carry_out(&action, Some(&a));
                            log(&format!(
                                "elevation: {} by {} through {who}: {}, not asked for in a live session",
                                action.logged(),
                                a.name,
                                if outcome.is_ok() { "done" } else { "failed" }
                            ));
                            finish(c, outcome);
                        }
                        (Some(_), Ok(_))
                            if elevations.iter().any(|e| e.uid == uid) || looking.iter().any(|l| l.uid == uid) =>
                        {
                            refuse_with(c, "another request is waiting at the prompt")
                        }
                        (Some(_), Ok(_)) if wait_declined > 0 => {
                            refuse_with(c, &format!("the last request was declined; wait {wait_declined} s"))
                        }
                        (Some(_), Ok(_)) if withdrawn.wait(uid) > 0 => {
                            refuse_with(c, &format!("the last request was taken back; wait {} s", withdrawn.wait(uid)))
                        }
                        (Some(_), Ok(_)) if !pam_file => refuse_with(
                            c,
                            &format!(
                                "{}/{} is missing (the package or tools/install.sh writes it)",
                                paths::PAM_DIRS[0],
                                paths::ELEVATE_SERVICE
                            ),
                        ),
                        (Some(_), Ok(_)) if pauses.wait(uid) > 0 => {
                            refuse_with(c, &format!("wait {} s after a wrong password", pauses.wait(uid)))
                        }
                        // Never a prompt for a process vdm would refuse after it.
                        (Some(_), Ok(action)) if action.refused_now().is_some() => {
                            refuse_with(c, &action.refused_now().unwrap_or_default())
                        }
                        (Some(_), Ok(vergence_dm::elevate::Action::KeysOpen)) if services.hand(uid).is_none() => {
                            refuse_with(c, "the saved passwords' service is not running")
                        }
                        // The engine looks at the disk, which may take a moment: in a
                        // process of its own, and the prompt comes when that has ended.
                        (Some(a), Ok(vergence_dm::elevate::Action::Install { plan, .. })) => {
                            let begun = match drive_work() {
                                Some(what) => Err(format!("{} already; try again when it is finished", what.words())),
                                None => vergence_dm::install::run::look(&plan.disk),
                            };
                            match begun.map(|mut child| (child.id(), child.stdout.take())) {
                                Ok((pid, Some(said))) => looking.push(Looking {
                                    pid: pid as c_int,
                                    said,
                                    uid,
                                    name: a.name,
                                    plan,
                                    who,
                                    program: c,
                                    since: std::time::Instant::now(),
                                }),
                                Ok(_) => refuse_with(c, "the disk could not be looked at"),
                                Err(why) => refuse_with(c, &why),
                            }
                        }
                        // A VPN's settings file is read now, as the person who asks, and
                        // checked whole: the prompt says what the tunnel is, and a file
                        // that is not one never reaches a prompt.
                        (Some(a), Ok(action)) => match action
                            .with_file(|path| read_as(a.uid, a.gid, &sys::groups_of(&a.name, a.gid), path))
                            .and_then(|action| action.refused_now().map_or(Ok(action), Err))
                        {
                            Err(why) => refuse_with(c, &why),
                            Ok(action) => {
                                let id = vergence_dm::elevate::random_id();
                                let what = action.describe();
                                let ask = FromVdm::Ask { id, what: what.clone(), who: who.clone(), pages: false };
                                if what.len() > proto::MAX_TEXT {
                                    refuse_with(c, "this is too long to be shown in the question");
                                } else if tell_servers(&mut sessions, uid, &ask) {
                                    log(&format!("elevation: {} asks for {} ({})", who, action.name(), a.name));
                                    elevations.push(Elevation {
                                        id,
                                        uid,
                                        name: a.name,
                                        action,
                                        who,
                                        asker: Asker::Program(c),
                                        checking: None,
                                        given_up: false,
                                        since: std::time::Instant::now(),
                                        taken: None,
                                    });
                                } else {
                                    refuse_with(c, "the prompt could not be shown");
                                }
                            }
                        },
                    }
                }
                // The person's server answers prompt `id`: its PAM check, in a worker.
                (Ok(ToVdm::Answering(id)), Some(uid), Some(pid))
                    if sys::on_console(pid) && vergence_dm::elevate::is_server(pid) =>
                {
                    let elevation_fds: Vec<c_int> = elevations
                        .iter()
                        .flat_map(|e| [e.asker.fd(), e.checking.as_ref().map(|(_, st)| st.as_raw_fd())])
                        .flatten()
                        .collect();
                    let taken_fds: Vec<c_int> =
                        elevations.iter().filter_map(|e| e.taken.as_ref().map(|t| t.as_raw_fd())).collect();
                    match elevations.iter_mut().find(|e| e.id == id && e.uid == uid && e.checking.is_none()) {
                        Some(e) if pauses.wait(uid) == 0 => {
                            let _ = c.set_read_timeout(Some(IO_LIMIT));
                            let _ = c.set_write_timeout(Some(IO_LIMIT));
                            let name = e.name.clone();
                            if let Ok(theirs) = c.try_clone() {
                                // vdm's sockets and connections, closed in the worker (finding 6).
                                let mut ours: Vec<c_int> = [
                                    Some(&listener),
                                    Some(&session_listener),
                                    Some(&control),
                                    Some(&power),
                                    Some(&elevate),
                                    greeter.as_ref(),
                                ]
                                .into_iter()
                                .flatten()
                                .map(|l| l.as_raw_fd())
                                .collect();
                                ours.extend(asking.fds().chain(asking_power.fds()));
                                ours.extend(sessions.iter().map(|(_, st)| st.as_raw_fd()));
                                ours.extend(running.values().map(|(_, st, _)| st.as_raw_fd()));
                                ours.extend(
                                    logins
                                        .values()
                                        .flat_map(|l| {
                                            [Some(l.said.as_raw_fd()), l.client.as_ref().map(|x| x.as_raw_fd())]
                                        })
                                        .flatten(),
                                );
                                ours.extend(&elevation_fds);
                                ours.extend(drive_fds());
                                ours.extend(looking.iter().flat_map(|l| [l.program.as_raw_fd(), l.said.as_raw_fd()]));
                                ours.extend(&taken_fds);
                                ours.push(c.as_raw_fd());
                                ours.extend(services.fds());
                                ours.extend(logins.values().flat_map(LoginRun::keys_fds));
                                // This prompt alone opens the saved passwords; another's yes must not.
                                let opens = matches!(e.action, vergence_dm::elevate::Action::KeysOpen);
                                // Making a store: the check and the service talk over a line of
                                // their own, so nothing of it passes through here.
                                let mut line = None;
                                let mut sets_up = false;
                                if let vergence_dm::elevate::Action::Keys { purpose, .. } = &e.action
                                    && purpose.sets_up()
                                    && let Asker::Keys { number, .. } = &e.asker
                                {
                                    sets_up = true;
                                    line = keys::channel().ok().and_then(|(ours, theirs)| {
                                        let talk = keys::Message::Talk { number: *number, line: theirs };
                                        services.hand(uid)?.send(&talk).ok()?;
                                        Some((ours, *purpose))
                                    });
                                }
                                let vdm = std::process::id();
                                // An install's pages, which ask for no password of the live
                                // session's: everyone knows that one.
                                if let vergence_dm::elevate::Action::Install { plan, found: Some(found) } = &e.action
                                    && let Asker::Program(window) = &e.asker
                                {
                                    use vergence_dm::install::run;
                                    let Ok((taken, mut to)) = std::io::pipe() else {
                                        let _ = proto::send_from_vdm(&mut c, &FromVdm::Done { ok: false, wait: 0 });
                                        continue;
                                    };
                                    // SAFETY: vdm is single-threaded; the child asks and exits.
                                    let pid = unsafe { fork() };
                                    if pid == 0 {
                                        drop(taken);
                                        let mut server = theirs;
                                        sys::close_fds(&ours, &[server.as_raw_fd(), window.as_raw_fd()]);
                                        reset_sigterm();
                                        // SAFETY: this process's own limit.
                                        unsafe { alarm(run::PROMPT_LIMIT.as_secs() as c_uint) };
                                        // It holds passwords: not longer than vdm waits for them.
                                        let code = if sys::end_with_parent(vdm)
                                            && run::prompt(&mut server, window, plan, found, &mut to).is_ok()
                                        {
                                            0
                                        } else {
                                            UNMADE
                                        };
                                        // SAFETY: leave without running the parent's exit handlers.
                                        unsafe { _exit(code) };
                                    }
                                    if pid > 0 {
                                        e.taken = Some(taken);
                                        e.checking = Some((pid, c));
                                    }
                                    continue;
                                }
                                // SAFETY: vdm is single-threaded; the child runs check() and exits.
                                let pid = unsafe { fork() };
                                if pid == 0 {
                                    let channel = services.hand(uid).filter(|_| opens);
                                    let keep = [theirs.as_raw_fd(), channel.map_or(-1, |c| c.as_raw_fd())];
                                    sys::close_fds(&ours, &keep);
                                    let then = match (channel, line) {
                                        (Some(c), _) => Then::Open(c, uid),
                                        (None, Some((line, purpose))) => Then::SetUp(line, uid, purpose),
                                        _ => Then::Nothing,
                                    };
                                    reset_sigterm();
                                    // SAFETY: the check's own limit.
                                    unsafe { alarm(TIME_LIMIT) };
                                    // It holds a service's channel: not longer than vdm does.
                                    if !matches!(then, Then::Nothing) && !sys::end_with_parent(vdm) {
                                        // SAFETY: as below.
                                        unsafe { _exit(3) };
                                    }
                                    // The service went while the prompt was up.
                                    let unopened = opens && channel.is_none();
                                    let unmade = sets_up && !matches!(then, Then::SetUp(..));
                                    let code = match check(theirs, &name, paths::ELEVATE_SERVICE, true, then) {
                                        0 if unopened => UNOPENED,
                                        0 if unmade => UNMADE,
                                        code => code,
                                    };
                                    // SAFETY: leave without running the parent's exit handlers.
                                    unsafe { _exit(code) };
                                }
                                drop(theirs);
                                if pid > 0 {
                                    e.checking = Some((pid, c));
                                }
                            }
                        }
                        Some(_) => {
                            let w = pauses.wait(uid).min(u16::MAX as u64) as u16;
                            let _ = proto::send_from_vdm(&mut c, &FromVdm::Done { ok: false, wait: w });
                        }
                        None => {
                            let _ = proto::send_from_vdm(&mut c, &FromVdm::Done { ok: false, wait: 0 });
                        }
                    }
                }
                (Ok(ToVdm::Decline(id)), Some(uid), Some(pid))
                    if sys::on_console(pid) && vergence_dm::elevate::is_server(pid) =>
                {
                    if let Some(e) = elevations.iter_mut().find(|e| e.id == id && e.uid == uid && e.checking.is_some())
                    {
                        // Its check ends with the conversation, which the server closes too.
                        e.given_up = true;
                    } else if let Some(i) = elevations.iter().position(|e| e.id == id && e.uid == uid) {
                        let e = elevations.remove(i);
                        log(&format!("elevation: {} by {} through {}: declined", e.action.name(), e.name, e.who));
                        tell_servers(&mut sessions, uid, &FromVdm::Withdrawn(e.id));
                        said_no(&mut declined, uid);
                        let no = Err(vergence_dm::elevate::DECLINED.into());
                        let wait = wait_declined(&declined, uid);
                        e.asker.finish(uid, &services, no, (keys::Refusal::Declined, wait));
                    }
                }
                // The server asks whether a Vergence Remote connection came
                // through the system's sshd (sshd.rs).
                (Ok(ToVdm::IsSshd(q)), Some(uid), _) => {
                    let _ = proto::send_from_vdm(&mut c, &FromVdm::Sshd(vergence_dm::sshd::answer(&q, uid)));
                }
                // Unreadable (a word it doesn't take, or another version), or cut
                // short: said, each in its own words, not a closed connection
                // the asker can only report as cut off.
                (Err(why), Some(_), Some(_)) => refuse_with(c, why),
                // A prompt's answer from what is not the session's display
                // server at the machine: refused, and said in the log (it
                // was silent, and the prompt only showed "could not be reached").
                (Ok(ToVdm::Answering(_) | ToVdm::Decline(_)), _, Some(pid)) => {
                    let what = vergence_dm::elevate::program_path(pid)
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| format!("process {pid}"));
                    log_refused(&format!(
                        "elevation: an answer from {what}, not the display server at the console: refused"
                    ));
                    refuse_with(c, "only the display server at the machine answers a prompt");
                }
                _ => {}
            }
        }
        // The login screen asking to log someone in (step 4).
        let greeter_fd = greeter.as_ref().map_or(-1, |l| l.as_raw_fd());
        if let Some(Ok((mut g, _))) = greeter.as_ref().map(|l| l.accept()) {
            let _ = g.set_nonblocking(false);
            let _ = g.set_write_timeout(Some(IO_LIMIT));
            // Only the running login screen is heard (finding 2), its request
            // whole within a second (finding 3).
            let until = std::time::Instant::now() + Duration::from_secs(1);
            let request = if sys::peer_uid(&g) == greeter_uid && greeter_run.pid > 0 {
                let mut r = sys::Deadline { stream: &g, until };
                match (proto::read_to_vdm(&mut r), proto::read_to_vdm(&mut r)) {
                    (
                        Ok(ToVdm::Hello { version: proto::VERSION, service: proto::Service::Login }),
                        Ok(ToVdm::Login { user, session }),
                    ) => Some((user, session)),
                    _ => None,
                }
            } else {
                None
            };
            if let Some((user, session)) = request {
                match account(&user) {
                    Some(acct) if may_log_in(acct.uid, &acct.shell) => {
                        let uid = acct.uid;
                        let wait = pauses.wait(uid);
                        // The session the login screen chose, by vdm's own reading of the list (review M2).
                        let exec = vergence_dm::sessions::list()
                            .get(session as usize)
                            .and_then(|e| std::fs::read_to_string(&e.file).ok())
                            .and_then(|t| vergence_dm::sessions::entry_exec(&t));
                        let vt = (0..MAX_SESSIONS)
                            .map(|k| vergence_dm::vt::GREETER_VT + 1 + k)
                            .find(|vt| !logins.values().any(|l| l.vt == *vt));
                        // One session per person for now: a second would share the
                        // first's runtime directory and its apps' sockets (step 6).
                        let elsewhere =
                            sessions.iter().any(|(u, _)| *u == uid) || logins.values().any(|l| l.uid == uid && l.yes);
                        if elsewhere {
                            log_refused(&format!("login for {user}: refused (already logged in)"));
                            let _ = proto::send_from_vdm(
                                &mut g,
                                &FromVdm::Error(
                                    "You are already logged in on another console. Log out there first.".into(),
                                ),
                            );
                            refuse(g, 0);
                        } else if running.values().any(|(u, ..)| *u == uid)
                            || logins.values().any(|l| l.uid == uid && !l.yes)
                        {
                            refuse(g, 1);
                        } else if wait > 0 {
                            log_refused(&format!("login for {user}: refused, {wait} s of its pause left"));
                            refuse(g, wait);
                        } else if let (Some(exec), Some(vt)) = (exec, vt) {
                            let _ = g.set_read_timeout(Some(IO_LIMIT));
                            let plan = LoginPlan { account: acct, exec, vt };
                            match UnixStream::pair() {
                                Ok((said_parent, said_child)) => {
                                    let mut login_keys = services.for_login(uid);
                                    // SAFETY: vdm is single-threaded; the child runs login() and exits.
                                    let pid = unsafe { fork() };
                                    if pid == 0 {
                                        reset_sigterm();
                                        drop(listener);
                                        drop(session_listener);
                                        drop(control);
                                        drop(power);
                                        drop(elevate);
                                        drop((asking, asking_power));
                                        drop(sessions);
                                        drop(running);
                                        drop(logins);
                                        drop(elevations);
                                        drop(looking);
                                        sys::close_fds(&drive_fds(), &[]);
                                        drop(said_parent);
                                        sys::close_fds(&services.fds(), &[]);
                                        // The greeter listener, borrowed here, by its number (finding 10).
                                        sys::close_fds(&[greeter_fd], &[]);
                                        // SAFETY: the check's limit (login() cancels it on a yes).
                                        unsafe { alarm(TIME_LIMIT) };
                                        let code = login(g, &plan, &login_service, said_child, login_keys.take());
                                        // SAFETY: leave without running the parent's exit handlers.
                                        unsafe { _exit(code) };
                                    }
                                    if pid > 0 {
                                        let _ = said_parent.set_nonblocking(true);
                                        logins.insert(
                                            pid,
                                            LoginRun {
                                                uid,
                                                name: user.clone(),
                                                client: Some(g),
                                                said: said_parent,
                                                vt,
                                                yes: false,
                                                keys: login_keys,
                                            },
                                        );
                                    }
                                }
                                Err(e) => log(&format!("login for {user}: {e}")),
                            }
                        } else {
                            log_refused(&format!(
                                "login for {user}: refused (no such session, or {MAX_SESSIONS} sessions running)"
                            ));
                            refuse(g, 0);
                        }
                    }
                    // Root, system accounts, no real shell, no such account:
                    // the same "no" as a wrong password, logged apart.
                    _ => {
                        // What names no account may be a password typed in the wrong place.
                        let who = account(&user).map_or("someone unknown here", |_| user.as_str());
                        log_refused(&format!(
                            "login for {who}: refused (root, a system account, no login shell, or no such account)"
                        ));
                        refuse(g, 0);
                    }
                }
            }
        }
        let stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(_) => continue,
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(IO_LIMIT));
        let _ = stream.set_write_timeout(Some(IO_LIMIT));
        let Some(uid) = sys::peer_uid(&stream) else { continue };
        if uid == 0 || uid < paths::MIN_UID {
            log_refused(&format!("unlock asked for uid {uid}: refused (root and system accounts)"));
            refuse(stream, 0);
            continue;
        }
        let Some(name) = user_name(uid) else {
            log_refused(&format!("unlock asked for uid {uid}: refused (no such account)"));
            refuse(stream, 0);
            continue;
        };
        // One check at a time per account, a login's included (finding 10).
        // Another program's holds up no display server: nobody could unlock.
        let server = |s: &UnixStream| sys::peer_pid(s).is_some_and(vergence_dm::elevate::is_server);
        let ours = server(&stream);
        if running.values().any(|(u, s, _)| *u == uid && (!ours || server(s)))
            || logins.values().any(|l| l.uid == uid && !l.yes)
        {
            refuse(stream, 1);
            continue;
        }
        let wait = pauses.wait(uid);
        if wait > 0 {
            log_refused(&format!("unlock for {name}: refused, {wait} s of its pause left"));
            refuse(stream, wait);
            continue;
        }
        let vdm = std::process::id();
        // SAFETY: vdm is single-threaded; the child only runs check() and exits.
        let pid = unsafe { fork() };
        if pid == 0 {
            drop(listener);
            drop(session_listener);
            reset_sigterm();
            drop(control);
            drop(power);
            drop(elevate);
            drop((asking, asking_power));
            drop(sessions);
            drop(running);
            drop(greeter);
            drop(logins);
            drop(elevations);
            drop(looking);
            sys::close_fds(&drive_fds(), &[]);
            // SAFETY: the child's own limit: SIGALRM ends it if PAM blocks.
            unsafe { alarm(TIME_LIMIT) };
            let channel = services.hand(uid);
            sys::close_fds(&services.fds(), &[channel.map_or(-1, |c| c.as_raw_fd())]);
            // It holds a service's channel: not longer than vdm does.
            if channel.is_some() && !sys::end_with_parent(vdm) {
                // SAFETY: as below.
                unsafe { _exit(3) };
            }
            let code = check(stream, &name, &service, false, channel.map_or(Then::Nothing, |c| Then::Open(c, uid)));
            // SAFETY: leave without running the parent's exit handlers.
            unsafe { _exit(code) };
        }
        if pid < 0 {
            log("fork failed");
            continue;
        }
        running.insert(pid, (uid, stream, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that start children hold this: one that waits for any child
    /// would otherwise reap another test's.
    static CHILDREN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_refusal_over_and_over_is_counted() {
        let mut r = Repeats(Vec::new());
        let now = std::time::Instant::now();
        assert_eq!((0..100).filter(|_| r.line("no", now).is_some()).count(), 5);
        assert_eq!(r.line("another", now).as_deref(), Some("another"));
        let later = now + Repeats::SPAN;
        assert_eq!(r.line("no", later).as_deref(), Some("no (and 95 times more before)"));
        for i in 0..200 {
            assert!(r.line(&i.to_string(), later).is_some());
        }
        assert!(r.0.len() <= Repeats::KEPT);
    }

    #[test]
    fn withdrawn_again_and_again_waits_longer() {
        let mut w = Withdrawn::default();
        assert_eq!(w.wait(7), 0);
        let waits: Vec<u64> = (0..7)
            .map(|_| {
                w.one(7);
                w.wait(7)
            })
            .collect();
        assert!(waits[0] >= 2 && waits[0] <= 3 && waits[6] >= 59 && waits[6] <= 60, "{waits:?}");
        assert_eq!(w.wait(8), 0, "one person's is not another's");
    }

    /// Terminal's setting as desktop.toml says it, and nothing else.
    #[test]
    fn the_keep_after_logout_setting() {
        assert!(keep_after_logout("[terminal]\nopacity = 0.97\nkeep-after-logout = true\n"));
        assert!(keep_after_logout("[terminal]\nkeep-after-logout = true # on\n"));
        assert!(!keep_after_logout("[terminal]\nkeep-after-logout = false\n"));
        assert!(!keep_after_logout("[other]\nkeep-after-logout = true\n[terminal]\n"));
        assert!(!keep_after_logout("keep-after-logout = true\n"));
        assert!(!keep_after_logout(""));
    }

    /// Only the keeper program itself, started to outlive sessions, as this
    /// user alone, is taken for the user's keeper.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_users_keeper_is_known_by_program_flag_and_owner() {
        let _one = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
        // Two commands, so bash stays itself rather than becoming the sleep.
        let bash = std::fs::canonicalize("/bin/bash").unwrap();
        let mut kept =
            std::process::Command::new(&bash).args(["-c", "sleep 5; :", "--outlive-session"]).spawn().unwrap();
        let mut plain = std::process::Command::new(&bash).args(["-c", "sleep 5; :", "--other"]).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        unsafe extern "C" {
            fn getuid() -> u32;
        }
        // SAFETY: getuid takes nothing and cannot fail.
        let me = unsafe { getuid() };
        assert!(is_users_keeper(kept.id(), me, &bash));
        assert!(!is_users_keeper(plain.id(), me, &bash), "no --outlive-session");
        assert!(!is_users_keeper(kept.id(), me + 1, &bash), "another user's");
        assert!(
            !is_users_keeper(kept.id(), me, std::path::Path::new("/usr/bin/vergence-term-keeper")),
            "another program"
        );
        let _ = (kept.kill(), plain.kill(), kept.wait(), plain.wait());
    }

    /// /etc/locale.conf's settings, and nothing that does not belong there.
    #[test]
    fn the_system_locale() {
        let got = locale_conf(
            "# comment\nLANG=en_US.UTF-8\nLC_COLLATE=C\nLC_TIME=\"en_GB.UTF-8\"\nPATH=/evil\nLC_bad=x\nLANG2=y\nLC_ALL=a;rm\n",
        );
        assert_eq!(
            got,
            vec![
                ("LANG".to_string(), "en_US.UTF-8".to_string()),
                ("LC_COLLATE".to_string(), "C".to_string()),
                ("LC_TIME".to_string(), "en_GB.UTF-8".to_string()),
            ]
        );
    }

    /// The login screen's picture is told by its first bytes only.
    #[test]
    fn picture_kinds_by_their_first_bytes() {
        assert_eq!(picture_kind(b"\x89PNG\r\n\x1a\n...."), Some("login-wallpaper.png"));
        assert_eq!(picture_kind(&[0xff, 0xd8, 0xff, 0xe0, 0, 0]), Some("login-wallpaper.jpg"));
        assert_eq!(picture_kind(b"RIFF\x00\x00\x00\x00WEBPVP8 "), Some("login-wallpaper.webp"));
        assert_eq!(picture_kind(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), Some("login-wallpaper.svg"));
        assert_eq!(picture_kind(b"\xef\xbb\xbf<?xml version='1.0'?>\n<svg/>"), Some("login-wallpaper.svg"));
        assert_eq!(picture_kind(b"#!/bin/sh\nrm -rf /"), None);
        assert_eq!(picture_kind(b"<html><body>no</body></html>"), None);
        assert_eq!(picture_kind(b""), None);
    }

    /// A process orphaned while the worker waits is reaped on the way, not
    /// left a zombie until the session ends (two of Firefox's processes
    /// were seen under a session's worker). This binary has no other
    /// tests, so the test process may become a reaper itself.
    #[test]
    fn pauses_are_gentle_then_firm_and_forgotten() {
        assert_eq!((1..=8).map(pause_after).collect::<Vec<_>>(), vec![0, 0, 0, 5, 15, 30, 60, 60]);
        let mut p = Pauses { by_uid: HashMap::new() };
        for _ in 0..4 {
            p.failed_at(1000, at(10_000, 500));
        }
        assert_eq!(p.by_uid[&1000], Pause { failures: 4, ends: 505, ends_wall: 10_005 });
        assert_eq!((500..=506).map(|up| p.wait_at(1000, at(0, up))).collect::<Vec<_>>(), [5, 4, 3, 2, 1, 0, 0]);
        // Just short of a quarter of an hour after the last pause ended it still counts.
        let quarter = FORGET_AFTER as i64;
        let mut q = Pauses { by_uid: p.by_uid.clone() };
        q.failed_at(1000, at(0, 504 + quarter));
        assert_eq!(q.by_uid[&1000].failures, 5);
        // Then the count starts again.
        p.failed_at(1000, at(20_000, 505 + quarter));
        assert_eq!(p.by_uid[&1000], Pause { failures: 1, ends: 505 + quarter, ends_wall: 20_000 });
    }

    fn at(wall: u64, up: i64) -> Now {
        Now { wall, up }
    }

    /// `failures` wrong answers in a row, all at `now`.
    fn failed_times(failures: u32, now: Now) -> Pauses {
        let mut p = Pauses { by_uid: HashMap::new() };
        for _ in 0..failures {
            p.failed_at(1000, now);
        }
        p
    }

    /// The clock corrected while vdm runs, back or ahead: a pause lasts what
    /// it says, and the failures count on.
    #[test]
    fn a_clock_set_right_neither_stretches_nor_skips_a_pause() {
        const DAY: u64 = 24 * 3600;
        for corrected in [100 * DAY - 6 * 3600, 0, 200 * DAY] {
            let typo = failed_times(1, at(100 * DAY, 1000));
            assert_eq!(typo.wait_at(1000, at(corrected, 1000)), 0, "a typo costs nothing");
            let mut p = failed_times(7, at(100 * DAY, 1000));
            assert_eq!(p.wait_at(1000, at(corrected, 1001)), 59);
            assert_eq!(p.wait_at(1000, at(corrected + 59, 1060)), 0);
            p.failed_at(1000, at(corrected + 59, 1060));
            assert_eq!(p.by_uid[&1000].failures, 8, "not forgotten");
        }
    }

    /// The same across a restart, where only the file's wall clock time is left.
    #[test]
    fn a_restart_keeps_the_pause_and_never_stretches_it() {
        let again = |p: &Pauses, now: Now| Pauses::parse(&p.text(), now);
        let p = failed_times(7, at(100_000, 5000));
        // Twenty seconds later: what is left of the minute.
        let q = again(&p, at(100_020, 9));
        assert_eq!((q.wait_at(1000, at(0, 9)), q.wait_at(1000, at(0, 49))), (40, 0));
        // The clock behind: the whole minute, counted down however slow the clock.
        for wall in [0, 50_000, 99_999] {
            let mut q = again(&p, at(wall, 9));
            assert_eq!((q.wait_at(1000, at(wall, 9)), q.wait_at(1000, at(wall, 69))), (60, 0));
            q.failed_at(1000, at(wall, 69));
            assert_eq!(q.by_uid[&1000].failures, 8);
        }
        assert_eq!(again(&failed_times(3, at(100_000, 5000)), at(0, 9)).wait_at(1000, at(0, 9)), 0);
        // Over, but not a quarter of an hour ago: it counts on; later it does not.
        let quarter = FORGET_AFTER;
        for (wall, failures) in [(100_059 + quarter, 8), (100_060 + quarter, 1)] {
            let mut q = again(&p, at(wall, 9));
            assert_eq!(q.wait_at(1000, at(wall, 9)), 0);
            q.failed_at(1000, at(wall, 9));
            assert_eq!(q.by_uid[&1000].failures, failures);
        }
        // Another account's failure does not rewrite this one's time in the file.
        let mut q = again(&p, at(0, 9));
        q.failed_at(1001, at(0, 9));
        assert!(q.text().lines().any(|l| l == "1000 7 100060"), "{}", q.text());
        // Whatever the file holds, it is read without a panic or a long wait.
        let max = u64::MAX;
        let q = Pauses::parse(&format!("1000 9 {max}\n1001 {max} 0\nx\n1002 1\n"), at(5, 9));
        assert_eq!((q.wait_at(1000, at(5, 9)), q.wait_at(1001, at(5, 9)), q.by_uid.len()), (60, 0, 2));
        assert_eq!(Pauses::parse("1000 9 0", at(max, 0)).wait_at(1000, at(max, 0)), 0);
    }

    /// A lock shown just after vdm stopped waiting is answered late: the
    /// session stays registered, or the next sleep would not lock it.
    #[test]
    fn a_late_answer_to_lock_now_keeps_the_session() {
        let soon = || std::time::Instant::now() + Duration::from_millis(200);
        let (vdm, mut server) = UnixStream::pair().unwrap();
        proto::send_to_vdm(&mut server, &ToVdm::Presented).unwrap();
        assert!(hear_session(&vdm, soon()), "shown, late");
        proto::send_to_vdm(&mut server, &ToVdm::CannotLock("a reason".into())).unwrap();
        assert!(hear_session(&vdm, soon()), "cannot lock, late");
        proto::send_to_vdm(&mut server, &ToVdm::Cancel).unwrap();
        assert!(!hear_session(&vdm, soon()), "out of turn");
        drop(server);
        assert!(!hear_session(&vdm, soon()), "gone");
    }

    #[test]
    // Both children are reaped by waitpid, not by Child::wait.
    #[allow(clippy::zombie_processes)]
    fn orphans_are_reaped_while_waiting() {
        let _one = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
        if !sys::become_reaper() {
            eprintln!("no reaper role on this system; skipped");
            return;
        }
        // The shell leaves a background sleep behind and exits: the sleep is
        // handed to us and ends while we still wait for `main`.
        std::process::Command::new("/bin/sh").args(["-c", "sleep 0.2 & exit 0"]).spawn().expect("sh");
        let main = std::process::Command::new("/bin/sh").args(["-c", "sleep 1; exit 3"]).spawn().expect("sh");
        let status = wait_reaping(main.id()).expect("wait");
        assert_eq!(status.code(), Some(3));
        // Nothing left to reap: no zombie below us, and nothing running.
        let mut st: c_int = 0;
        // SAFETY: an out-parameter we own.
        let left = unsafe { waitpid(-1, &mut st, WNOHANG) };
        assert_eq!(left, -1, "a child was still there to reap");
    }
}
