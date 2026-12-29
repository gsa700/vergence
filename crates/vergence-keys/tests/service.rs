//! The service as vdm runs it: a process of its own, with a listening socket
//! and a channel, and this test in vdm's and the display server's places.
#![cfg(target_os = "linux")]

use std::ffi::c_int;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use vergence_dm::keys::{self, Ask, Channel, Message, State, Yes, now};
use vergence_keys::{Hardening, Key, RecoveryKey, Store};

unsafe extern "C" {
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn dup2(from: c_int, to: c_int) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
}
const F_DUPFD_CLOEXEC: c_int = 1030;
const SIGSTOP: c_int = 19;
const SIGCONT: c_int = 18;

const PASSWORD: &[u8] = b"correct horse";
const ACCOUNT: [u8; 32] = [5; 32];
const QUICK: Hardening = Hardening { passes: 3, memory_kib: 64 * 1024 };
/// Long enough to do something in the middle of.
const SLOW: Hardening = Hardening { passes: 10, memory_kib: 400 * 1024 };

struct Service {
    child: Child,
    home: PathBuf,
    vdm: Option<Channel>,
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

impl Service {
    fn start(store: Option<Hardening>) -> Service {
        static N: AtomicU32 = AtomicU32::new(0);
        let name = format!("vergence-keys-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
        let home = std::env::temp_dir().join(name);
        let folder = home.join(".local/share/vergence/keys");
        std::fs::create_dir_all(&home).unwrap();
        if let Some(h) = store {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).unwrap();
            let account = Key::from_slice(&ACCOUNT).unwrap().unwrap();
            Store::create(&folder, PASSWORD, &account, &RecoveryKey::random().unwrap(), h).unwrap();
        }
        let listener = UnixListener::bind(home.join("socket")).unwrap();
        let (vdm, theirs) = keys::channel().unwrap();
        let (l, c) = (listener.as_raw_fd(), theirs.as_raw_fd());
        let mut command = Command::new(env!("CARGO_BIN_EXE_vergence-keys"));
        command.env_clear().env("HOME", &home).stdin(Stdio::null()).stderr(Stdio::piped());
        // SAFETY: only system calls between fork and exec. Out of the way
        // first, so that neither lands on the other.
        unsafe {
            command.pre_exec(move || {
                let (l, c) = (fcntl(l, F_DUPFD_CLOEXEC, 10), fcntl(c, F_DUPFD_CLOEXEC, 10));
                if l < 0 || c < 0 || dup2(l, keys::LISTENER_FD) < 0 || dup2(c, keys::CHANNEL_FD) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().unwrap();
        let s = Service { child, home, vdm: Some(vdm) };
        assert!(matches!(s.hear(), Message::Ready));
        s
    }

    fn vdm(&self) -> &Channel {
        self.vdm.as_ref().unwrap()
    }

    fn hear(&self) -> Message {
        let start = Instant::now();
        loop {
            if let Some(m) = self.vdm().receive().expect("the service is there") {
                return m;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no word from the service");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn socket(&self) -> PathBuf {
        self.home.join("socket")
    }

    fn state(&self) -> State {
        keys::state(&self.socket()).expect("an answer")
    }

    fn until(&self, want: State) {
        let start = Instant::now();
        while self.state() != want {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}, not {want:?}", self.state());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn yes_from(&self, began: u64, answers: &[&[u8]], account: [u8; 32]) {
        let mut y = Yes::new(began).unwrap();
        y.account_mut().copy_from_slice(&account);
        answers.iter().for_each(|a| y.push(a));
        self.vdm().send(&Message::Yes(y)).unwrap();
    }

    fn yes(&self, answers: &[&[u8]]) {
        self.yes_from(now(), answers, ACCOUNT);
    }

    /// This process as the desk.
    fn desk(&self) -> UnixStream {
        self.vdm().send(&Message::Desk(std::process::id())).unwrap();
        UnixStream::connect(self.socket()).unwrap()
    }

    /// Waits for the end, and says whether it was a clean one.
    fn ended(&mut self) -> bool {
        let start = Instant::now();
        loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                return s.success();
            }
            assert!(start.elapsed() < Duration::from_secs(10), "it runs on");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn a_day() {
    let s = Service::start(Some(QUICK));
    assert_eq!(s.state(), State::Closed);
    s.yes(&[PASSWORD]);
    let desk = s.desk();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(s.state(), State::Closed, "open, but the desk has not spoken");
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.until(State::Open);
    keys::ask(&desk, Ask::Locked).unwrap();
    s.until(State::Closed);
    keys::ask(&desk, Ask::Unlocked).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.state(), State::Closed, "unlocked without a password");
    s.yes(&[b"a code from an app", PASSWORD]);
    s.until(State::Open);
    // Before sleep.
    s.vdm().send(&Message::Close).unwrap();
    assert!(matches!(s.hear(), Message::Closed));
    assert_eq!(s.state(), State::Closed);
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    // The display server is gone.
    drop(desk);
    s.until(State::Closed);
}

#[test]
fn vdm_gone_ends_it() {
    let mut s = Service::start(Some(QUICK));
    s.vdm = None;
    assert!(s.ended());
}

#[test]
fn what_does_not_open_it() {
    let s = Service::start(Some(QUICK));
    let desk = s.desk();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.yes(&[b"another"]);
    s.until(State::OtherPassword);
    s.yes_from(now(), &[PASSWORD], [6; 32]);
    s.until(State::OtherMachine);
    let before = now();
    keys::ask(&desk, Ask::Locked).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes_from(before, &[PASSWORD], ACCOUNT);
    std::thread::sleep(Duration::from_millis(800));
    assert_ne!(s.state(), State::Open, "a check from before the lock");
    s.yes(&[PASSWORD]);
    s.until(State::Open);
}

#[test]
fn no_store() {
    let s = Service::start(None);
    assert_eq!(s.state(), State::None);
    s.yes(&[PASSWORD]);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(s.state(), State::None);
    let folder = s.home.join(".local/share/vergence/keys");
    assert_eq!(std::fs::metadata(folder).unwrap().mode() & 0o777, 0o700);
}

/// The lock is heard while the key is worked out, and what comes of it is not kept.
#[test]
fn a_lock_in_the_middle() {
    let s = Service::start(Some(SLOW));
    let desk = s.desk();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    let start = Instant::now();
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    let whole = start.elapsed();
    s.vdm().send(&Message::Close).unwrap();
    assert!(matches!(s.hear(), Message::Closed));

    s.yes(&[PASSWORD]);
    std::thread::sleep(whole / 4);
    let start = Instant::now();
    s.vdm().send(&Message::Close).unwrap();
    assert_eq!(s.state(), State::Closed);
    assert!(start.elapsed() < whole / 4, "answered after {:?} of {whole:?}", start.elapsed());
    // It holds what was typed until the try ends, and says closed only then.
    assert!(s.vdm().receive().unwrap().is_none(), "said closed with the password in memory");
    assert!(matches!(s.hear(), Message::Closed));
    std::thread::sleep(whole);
    assert_eq!(s.state(), State::Closed);
    // One that comes while an older one is still at work gets its turn.
    s.yes(&[PASSWORD]);
    s.vdm().send(&Message::Close).unwrap();
    assert!(matches!(s.hear(), Message::Closed));
    s.yes(&[PASSWORD]);
    s.until(State::Open);
}

/// Its owner can stop it. Whoever sends to it must not wait for it.
#[test]
fn stopped() {
    let s = Service::start(Some(QUICK));
    // SAFETY: a signal to the child this test started.
    unsafe { kill(s.child.id() as c_int, SIGSTOP) };
    let start = Instant::now();
    let sent = (0..100_000).take_while(|_| s.vdm().send(&Message::Desk(1)).is_ok()).count();
    assert!(sent < 100_000 && start.elapsed() < Duration::from_secs(5), "{sent} in {:?}", start.elapsed());
    // SAFETY: as above.
    unsafe { kill(s.child.id() as c_int, SIGCONT) };
    assert_eq!(s.state(), State::Closed);
}

/// No debugger, no other process reading it, no new sockets or programs.
#[test]
fn shut_in() {
    let s = Service::start(Some(QUICK));
    let of = |f: &str| format!("/proc/{}/{f}", s.child.id());
    let status = std::fs::read_to_string(of("status")).unwrap();
    let field = |n: &str| status.lines().find_map(|l| l.strip_prefix(n)).map(|v| v.trim().to_string());
    assert_eq!(field("Seccomp:").as_deref(), Some("2"));
    assert_eq!(field("NoNewPrivs:").as_deref(), Some("1"));
    assert!(std::fs::File::open(of("mem")).is_err(), "its memory can be read");
    assert!(std::fs::read_dir(of("fd")).is_err(), "its descriptors can be seen");
}

#[test]
fn nonsense_on_the_socket() {
    let s = Service::start(Some(QUICK));
    let mut rng = vergence_fuzz::Rng::new(0x6b65_7973);
    for _ in 0..vergence_fuzz::iters(500) {
        let data: Vec<u8> = (0..rng.below(40) + 1).map(|_| rng.below(6) as u8).collect();
        vergence_fuzz::trying("keys-socket", &data);
        let mut c = UnixStream::connect(s.socket()).unwrap();
        let _ = c.write_all(&data);
    }
    // Another version: let go, not answered.
    let mut c = UnixStream::connect(s.socket()).unwrap();
    c.write_all(&[keys::VERSION + 1, 1]).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert!(!matches!(c.read(&mut [0; 2]), Ok(1..)));
    // Many at once: some are turned away, and it goes on.
    let many: Vec<_> = (0..200).filter_map(|_| UnixStream::connect(s.socket()).ok()).collect();
    drop(many);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.state(), State::Closed);
}

#[test]
fn started_by_hand() {
    let o = Command::new(env!("CARGO_BIN_EXE_vergence-keys")).stdin(Stdio::null()).output().unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("vdm starts this"));
}
