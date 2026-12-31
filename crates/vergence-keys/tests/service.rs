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
use vergence_dm::keys::window::{Edit, FromService, Link, Older, PART_MOST, Part, Put, ToService, VERSION};
use vergence_dm::keys::{self, About, Ask, Channel, Message, Purpose, Refusal, Shown, State, Want, Yes, now};
use vergence_dm::secret::Wiping;
use vergence_keys::{Hardening, Key, RecoveryKey, Store, Unlock};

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
            assert!(start.elapsed() < Duration::from_secs(40), "no word from the service");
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

    /// A window, once vdm has said that it is one; what it is told first.
    fn window(&self) -> (Link, State) {
        let w = Link::connect(&self.socket()).unwrap();
        w.stream().set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let Message::Look { number, process } = self.hear() else { panic!() };
        self.greeted(w, number, process)
    }

    fn greeted(&self, mut w: Link, number: u64, process: u32) -> (Link, State) {
        assert_eq!(process, std::process::id());
        self.vdm().send(&Message::Looked { number, window: true }).unwrap();
        assert_eq!(w.read().unwrap(), (0, FromService::Hello(VERSION)));
        let (0, FromService::State { state, read_only: false, .. }) = w.read().unwrap() else { panic!() };
        (w, state)
    }

    fn want(&self) -> Want {
        let Message::Want(w) = self.hear() else { panic!() };
        w
    }

    /// An open store, the desk that keeps it so, and a window.
    fn open(&self) -> (UnixStream, Link) {
        let desk = self.desk();
        keys::ask(&desk, Ask::Unlocked).unwrap();
        self.yes(&[PASSWORD]);
        self.until(State::Open);
        let (w, state) = self.window();
        assert_eq!(state, State::Open);
        (desk, w)
    }

    fn folder(&self) -> PathBuf {
        self.home.join(".local/share/vergence/keys")
    }

    /// vdm's yes to making a store: this end of the line to the service, where
    /// the login password has been said.
    fn talk(&self, number: u64, password: &[u8]) -> Channel {
        let (ours, theirs) = keys::channel().unwrap();
        self.vdm().send(&Message::Talk { number, line: theirs }).unwrap();
        let mut y = Yes::new(now()).unwrap();
        y.account_mut().copy_from_slice(&ACCOUNT);
        y.push(password);
        ours.send(&Message::Yes(y)).unwrap();
        ours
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

fn ask(w: &mut Link, n: u32, m: ToService) -> FromService {
    w.say(n, &m).unwrap();
    loop {
        match w.read().unwrap() {
            (got, m) if got == n => return m,
            (0, FromService::State { .. }) => {}
            other => panic!("{other:?}"),
        }
    }
}

fn shop(password: &str) -> Put {
    Put {
        kind: 1,
        name: "Example Shop".into(),
        place: "https://shop.example".into(),
        user: "someone".into(),
        password: Edit::Set(Wiping(password.as_bytes().to_vec())),
        ..Put::default()
    }
}

fn add(w: &mut Link, p: Put) -> [u8; 16] {
    let FromService::Done(Some(id)) = ask(w, 90, ToService::Put(p)) else { panic!() };
    id
}

fn refused(why: Refusal) -> FromService {
    FromService::Refused { why, wait: 0 }
}

fn list(w: &mut Link) -> Vec<keys::window::Entry> {
    let mut all = Vec::new();
    loop {
        let FromService::Page { from, of, entries, .. } = ask(w, 91, ToService::List(all.len() as u32)) else {
            panic!()
        };
        assert_eq!(from as usize, all.len());
        all.extend(entries);
        if all.len() == of as usize {
            return all;
        }
    }
}

const SHOW: fn([u8; 16]) -> ToService = |id| ToService::Secret { id, part: Part::Password, purpose: Purpose::Show };

#[test]
fn entries_put_changed_and_removed() {
    let s = Service::start(Some(QUICK));
    let (_desk, mut w) = s.open();
    assert!(list(&mut w).is_empty());
    let id = add(&mut w, shop("first"));
    for n in 0..400 {
        add(&mut w, Put { name: format!("{n} {}", "x".repeat(200)), ..shop("p") });
    }
    let all = list(&mut w);
    assert_eq!(all.len(), 401);
    let e = &all[0];
    assert_eq!((e.id, e.name.as_str(), e.user.as_str()), (id, "Example Shop", "someone"));
    assert!(e.has_password && !e.has_note && e.made > 0 && e.changed >= e.made && e.used == 0);
    // Changed without its password being known; the kind too.
    let p = Put {
        id: Some(id),
        changed: e.changed,
        kind: 2,
        password: Edit::Keep,
        note: Edit::Set(Wiping(b"n".to_vec())),
        ..shop("")
    };
    assert_eq!(ask(&mut w, 1, ToService::Put(p)), FromService::Done(Some(id)));
    let e = &list(&mut w)[0];
    assert_eq!((e.kind, e.user.as_str(), e.has_password, e.has_note), (2, "someone", true, true));
    // From a list that is not the store's any more: not written over.
    let old = Put { id: Some(id), changed: e.changed - 1, ..shop("x") };
    assert_eq!(ask(&mut w, 2, ToService::Put(old)), refused(Refusal::Gone));
    let nobody = Put { id: Some([1; 16]), ..shop("x") };
    assert_eq!(ask(&mut w, 2, ToService::Put(nobody)), refused(Refusal::Gone));
    assert_eq!(ask(&mut w, 3, ToService::Remove(id)), FromService::Done(None));
    assert_eq!(ask(&mut w, 4, ToService::Remove(id)), refused(Refusal::Gone));
    assert_eq!(list(&mut w).len(), 400);
    // Another program is not a window, and a closed store has nothing to say.
    assert!(s.vdm().receive().unwrap().is_none(), "none of this asks the person");
    s.vdm().send(&Message::Close).unwrap();
    assert!(matches!(s.hear(), Message::Closed));
    assert_eq!(w.read().unwrap(), (0, FromService::State { state: State::Closed, read_only: false, older: false }));
    assert_eq!(ask(&mut w, 5, ToService::List(0)), refused(Refusal::Closed));
    assert_eq!(ask(&mut w, 6, ToService::Put(shop("x"))), refused(Refusal::Closed));
}

fn changed(w: &mut Link, id: [u8; 16]) -> u64 {
    list(w).iter().find(|e| e.id == id).unwrap().changed
}

/// Else a program that speaks for the window could have the bank's password
/// asked for as another's.
#[test]
fn a_secret_under_another_name_takes_a_yes() {
    let s = Service::start(Some(QUICK));
    let (_desk, mut w) = s.open();
    let id = add(&mut w, Put { note: Edit::Set(Wiping(b"n".to_vec())), ..shop("the secret") });
    let at = changed(&mut w, id);
    let kept = Put { id: Some(id), changed: at, password: Edit::Keep, ..shop("") };
    for (n, field) in [(1, 0), (2, 1), (3, 2)] {
        let mut p = kept.clone();
        *[&mut p.name, &mut p.place, &mut p.user][field] = "Newsletter".into();
        w.say(n, &ToService::Put(p)).unwrap();
        let want = s.want();
        let mut about = About { part: Part::Both, name: "Example Shop".into(), ..About::default() };
        about.new[field] = Some("Newsletter".into());
        assert_eq!((want.purpose, &want.about), (Purpose::Alter, &about), "the prompt says all of it");
        s.vdm().send(&Message::Refused { number: want.number, why: Refusal::Declined, wait: 0 }).unwrap();
        assert_eq!(w.read().unwrap(), (n, refused(Refusal::Declined)));
        assert_eq!(list(&mut w)[0].name, "Example Shop");
    }
    // The password another, and the note still there: the same.
    w.say(4, &ToService::Put(Put { name: "Newsletter".into(), changed: at, id: Some(id), ..shop("x") })).unwrap();
    let want = s.want();
    assert_eq!((want.purpose, want.about.part), (Purpose::Alter, Part::Note));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(w.read().unwrap(), (4, FromService::Done(Some(id))));
    assert_eq!(list(&mut w)[0].name, "Newsletter");
    // Another kind, or nothing left of what it had: no question.
    let at = changed(&mut w, id);
    let p = Put { kind: 2, name: "Newsletter".into(), changed: at, ..kept.clone() };
    assert_eq!(ask(&mut w, 5, ToService::Put(p)), FromService::Done(Some(id)));
    let at = changed(&mut w, id);
    let p = Put { name: "New".into(), changed: at, id: Some(id), note: Edit::Clear, ..shop("y") };
    assert_eq!(ask(&mut w, 6, ToService::Put(p)), FromService::Done(Some(id)));
    assert!(s.vdm().receive().unwrap().is_none());
    // Two of one name are told apart by their user names.
    let other = add(&mut w, Put { name: " new".into(), user: "me".into(), ..shop("z") });
    w.say(7, &SHOW(other)).unwrap();
    assert_eq!(s.want().about.user.as_deref(), Some("me"));
}

#[test]
fn entries_the_prompt_would_show_alike_are_told_apart() {
    let s = Service::start(Some(QUICK));
    let (_desk, mut w) = s.open();
    let long = |middle: &str| format!("{}{middle}{}", "Example ".repeat(5), " of the north".repeat(4));
    let mut put = |name: String, user: &str, place: &str| {
        add(&mut w, Put { name, user: user.into(), place: place.into(), ..shop("a") })
    };
    let (a, b) = (put(long("one"), "me", "a.example"), put(long("two"), "you", "a.example"));
    let (c, d) = (put("Mail".into(), "me", "c.example"), put("mail".into(), "me", "d.example"));
    let alone = put("Alone".into(), "me", "c.example");
    for (id, more) in [(a, Some("me")), (b, Some("you")), (c, Some("c.example")), (d, Some("d.example")), (alone, None)]
    {
        w.say(9, &SHOW(id)).unwrap();
        let want = s.want();
        assert_eq!(want.about.user.as_deref(), more);
        s.vdm().send(&Message::Refused { number: want.number, why: Refusal::Declined, wait: 0 }).unwrap();
        w.read().unwrap();
    }
}

#[test]
fn a_yes_that_comes_with_the_lock_gives_nothing() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    let id = add(&mut w, shop("the secret"));
    w.say(1, &SHOW(id)).unwrap();
    let want = s.want();
    let pid = s.child.id() as c_int;
    // Both are there when it looks.
    // SAFETY: a child of ours, not waited for yet.
    unsafe { kill(pid, SIGSTOP) };
    std::thread::sleep(Duration::from_millis(100));
    keys::ask(&desk, Ask::Locked).unwrap();
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    unsafe { kill(pid, SIGCONT) };
    assert_eq!(w.read().unwrap(), (1, refused(Refusal::Closed)));
}

#[test]
fn a_secret_takes_a_yes_each_time() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    let id = add(&mut w, shop("the secret"));
    let secret = |n| (n, FromService::Secret { password: Wiping(b"the secret".to_vec()), note: Wiping::default() });
    w.say(1, &SHOW(id)).unwrap();
    let want = s.want();
    assert_eq!(
        (want.purpose, want.about.name.as_str(), want.process),
        (Purpose::Show, "Example Shop", std::process::id())
    );
    // Another of the same window's, and another window's, meanwhile.
    assert_eq!(ask(&mut w, 2, SHOW(id)), refused(Refusal::Busy));
    let (mut other, _) = s.window();
    assert_eq!(ask(&mut other, 2, SHOW(id)), refused(Refusal::Busy));
    s.vdm().send(&Message::Granted(want.number.wrapping_add(1))).unwrap();
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(w.read().unwrap(), secret(1));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert!(list(&mut w)[0].used > 0, "and nothing before it: once is once");
    assert_eq!(list(&mut other).len(), 1);
    // A no, with its reason.
    w.say(3, &ToService::Secret { id, part: Part::Password, purpose: Purpose::Copy }).unwrap();
    let want = s.want();
    assert_eq!(want.purpose, Purpose::Copy);
    s.vdm().send(&Message::Refused { number: want.number, why: Refusal::Declined, wait: 10 }).unwrap();
    assert_eq!(w.read().unwrap(), (3, FromService::Refused { why: Refusal::Declined, wait: 10 }));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    // Renamed while the prompt named it (under a new password, which takes no
    // yes): not what the person said yes to.
    w.say(4, &SHOW(id)).unwrap();
    let want = s.want();
    let renamed = Put { id: Some(id), changed: changed(&mut other, id), name: "Another".into(), ..shop("new") };
    assert_eq!(ask(&mut other, 5, ToService::Put(renamed)), FromService::Done(Some(id)));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(w.read().unwrap(), (4, refused(Refusal::Gone)));
    // No such secret: the person is not asked.
    assert_eq!(
        ask(&mut w, 6, ToService::Secret { id, part: Part::Note, purpose: Purpose::Show }),
        refused(Refusal::Gone)
    );
    // Given up; vdm is told, and a yes that comes after gives nothing.
    w.say(7, &SHOW(id)).unwrap();
    let want = s.want();
    w.say(8, &ToService::Cancel).unwrap();
    assert_eq!(w.read().unwrap(), (7, refused(Refusal::Declined)));
    assert_eq!(w.read().unwrap(), (8, FromService::Done(None)));
    assert!(matches!(s.hear(), Message::Drop(n) if n == want.number));
    assert_eq!(ask(&mut w, 9, SHOW(id)), refused(Refusal::Busy), "until vdm has answered");
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    // The window goes; the next one gets nothing of its.
    w.say(10, &SHOW(id)).unwrap();
    let want = s.want();
    drop(w);
    assert!(matches!(s.hear(), Message::Drop(n) if n == want.number));
    let (mut w, _) = s.window();
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(list(&mut w).len(), 1);
    // A lock while the prompt is up.
    w.say(11, &SHOW(id)).unwrap();
    let want = s.want();
    keys::ask(&desk, Ask::Locked).unwrap();
    assert_eq!(w.read().unwrap(), (11, refused(Refusal::Closed)));
    assert!(matches!(s.hear(), Message::Drop(n) if n == want.number));
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(list(&mut w).len(), 1, "a yes from before the lock");
}

#[test]
fn only_the_installed_window() {
    let s = Service::start(Some(QUICK));
    let (_desk, _w) = s.open();
    let mut w = Link::connect(&s.socket()).unwrap();
    w.say(1, &ToService::List(0)).unwrap();
    let Message::Look { number, .. } = s.hear() else { panic!() };
    // Not answered before vdm has.
    w.stream().set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    assert!(w.read().is_err());
    s.vdm().send(&Message::Looked { number: number + 1, window: true }).unwrap();
    assert!(w.read().is_err(), "an answer about another");
    s.vdm().send(&Message::Looked { number, window: false }).unwrap();
    w.stream().set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert_eq!(w.read().unwrap(), (0, refused(Refusal::NotHere)));
    assert!(w.read().is_err());
    // Many at once: vdm is asked about one at a time.
    let mut many: Vec<Link> = (0..5).map(|_| Link::connect(&s.socket()).unwrap()).collect();
    for _ in 0..5 {
        let Message::Look { number, .. } = s.hear() else { panic!() };
        std::thread::sleep(Duration::from_millis(50));
        assert!(s.vdm().receive().unwrap().is_none());
        s.vdm().send(&Message::Looked { number, window: true }).unwrap();
    }
    for w in &mut many {
        assert_eq!(w.read().unwrap(), (0, FromService::Hello(VERSION)));
    }
    // Before it says hello; another version is told which this is.
    let mut w = Link::connect(&s.socket()).unwrap();
    drop(s.hear());
    let mut raw = UnixStream::connect(s.socket()).unwrap();
    raw.write_all(&ToService::List(0).to_bytes(1)).unwrap();
    assert_eq!(raw.read(&mut [0; 9]).unwrap_or(0), 0);
    let mut raw = UnixStream::connect(s.socket()).unwrap();
    raw.write_all(&ToService::Hello(9).to_bytes(0)).unwrap();
    let mut got = Vec::new();
    let _ = raw.read_to_end(&mut got);
    assert_eq!(got, FromService::Hello(VERSION).to_bytes(0).to_vec());
    w.stream().set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    assert!(w.read().is_err());
}

/// One that asks and never reads holds nobody up, and a store that closes
/// leaves no secret waiting for it.
#[test]
fn a_window_that_does_not_read() {
    let s = Service::start(Some(QUICK));
    let (_desk, mut w) = s.open();
    for n in 0..300 {
        add(&mut w, Put { name: format!("{n}"), place: "p".repeat(1000), ..shop("p") });
    }
    let (mut idle, _) = s.window();
    idle.stream().set_nonblocking(true).unwrap();
    let start = Instant::now();
    let mut said = 0;
    while start.elapsed() < Duration::from_secs(2) && idle.say(said, &ToService::List(0)).is_ok() {
        said += 1;
    }
    let start = Instant::now();
    assert_eq!(list(&mut w).len(), 300);
    assert!(start.elapsed() < Duration::from_secs(2));
    // And after half a minute it is let go.
    std::thread::sleep(Duration::from_secs(31));
    idle.stream().set_nonblocking(false).unwrap();
    while idle.read().is_ok() {}
    assert_eq!(list(&mut w).len(), 300);
}

#[test]
fn a_store_made_in_the_prompt() {
    let s = Service::start(None);
    let desk = s.desk();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    let (mut w, state) = s.window();
    assert_eq!(state, State::None);
    // The lock file aside.
    let made = || {
        let names = std::fs::read_dir(s.folder()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
        names.filter(|n| n != "lock").count() > 0
    };
    assert_eq!(ask(&mut w, 1, ToService::SetUp(Purpose::Change)), refused(Refusal::Gone));
    // Given up at the paper: nothing was made.
    w.say(2, &ToService::SetUp(Purpose::Make)).unwrap();
    let want = s.want();
    assert_eq!((want.purpose, want.about.name.as_str()), (Purpose::Make, ""));
    let next = |line: &Channel| line.wait(Duration::from_secs(20)).unwrap().expect("a word");
    let line = s.talk(want.number, PASSWORD);
    let Message::Paper(first) = next(&line) else { panic!() };
    line.send(&Message::Failed(Refusal::Declined)).unwrap();
    drop(line);
    s.vdm().send(&Message::Refused { number: want.number, why: Refusal::Trouble, wait: 0 }).unwrap();
    assert_eq!(w.read().unwrap(), (2, refused(Refusal::Declined)), "the reason is the line's");
    assert!(!made());
    // Locked at the paper: the same, and the line ends at once.
    w.say(3, &ToService::SetUp(Purpose::Make)).unwrap();
    let want = s.want();
    let line = s.talk(want.number, PASSWORD);
    assert!(matches!(next(&line), Message::Paper(_)));
    keys::ask(&desk, Ask::Locked).unwrap();
    assert_eq!(w.read().unwrap(), (3, refused(Refusal::Closed)));
    assert!(line.wait(Duration::from_secs(5)).is_err());
    assert!(matches!(s.hear(), Message::Drop(n) if n == want.number));
    s.vdm().send(&Message::Refused { number: want.number, why: Refusal::Closed, wait: 0 }).unwrap();
    assert_eq!(ask(&mut w, 4, ToService::SetUp(Purpose::Make)), refused(Refusal::Closed), "nobody at the desk");
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    assert!(!made());
    // Locked while the new keys are worked out: it failed, and nothing is written.
    w.say(7, &ToService::SetUp(Purpose::Make)).unwrap();
    let want = s.want();
    let line = s.talk(want.number, PASSWORD);
    let Message::Paper(paper) = next(&line) else { panic!() };
    line.send(&Message::Typed(paper)).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    keys::ask(&desk, Ask::Locked).unwrap();
    assert_eq!(w.read().unwrap(), (7, refused(Refusal::Closed)));
    std::thread::sleep(Duration::from_secs(3));
    assert!(!made() && s.state() == State::None);
    assert!(matches!(s.hear(), Message::Drop(n) if n == want.number));
    s.vdm().send(&Message::Refused { number: want.number, why: Refusal::Closed, wait: 0 }).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    // Made, after a slip of the pen.
    w.say(5, &ToService::SetUp(Purpose::Make)).unwrap();
    let want = s.want();
    let line = s.talk(want.number, PASSWORD);
    let Message::Paper(paper) = next(&line) else { panic!() };
    assert_ne!(paper.0.as_bytes(), first.0.as_bytes(), "another key each time");
    line.send(&Message::Typed(first)).unwrap();
    assert!(matches!(next(&line), Message::Again));
    assert!(!made() && s.state() == State::None);
    let text = String::from_utf8(paper.0.as_bytes().to_vec()).unwrap().to_lowercase().replace('-', " ");
    line.send(&Message::Typed(Shown::new(text.as_bytes()).unwrap())).unwrap();
    assert!(matches!(next(&line), Message::Made));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    s.until(State::Open);
    let mut said = [w.read().unwrap(), w.read().unwrap()];
    said.sort_by_key(|(n, _)| *n);
    let open = FromService::State { state: State::Open, read_only: false, older: false };
    assert_eq!(said, [(0, open), (5, FromService::Done(None))]);
    add(&mut w, shop("kept"));
    assert_eq!(ask(&mut w, 6, ToService::SetUp(Purpose::Make)), refused(Refusal::Exists));
    // It opens with the login password, and with the paper.
    keys::ask(&desk, Ask::Locked).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    let key = RecoveryKey::parse(paper.0.as_bytes()).unwrap();
    s.vdm().send(&Message::Close).unwrap();
    assert!(matches!(s.hear(), Message::Closed));
    assert_eq!(Store::open(&s.folder(), Unlock::Recovery(&key)).unwrap().entries().len(), 1);
}

#[test]
fn the_login_password_was_changed() {
    const NEW: &[u8] = b"battery staple";
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    add(&mut w, shop("kept"));
    let again = |password: &[u8], state| {
        keys::ask(&desk, Ask::Locked).unwrap();
        assert_ne!(s.state(), State::Open);
        keys::ask(&desk, Ask::Unlocked).unwrap();
        s.state();
        s.yes(&[password]);
        s.until(state);
    };
    again(NEW, State::OtherPassword);
    let next = |line: &Channel| line.wait(Duration::from_secs(20)).unwrap().expect("a word");
    let typed = |line: &Channel, t: &[u8]| line.send(&Message::Typed(Shown::new(t).unwrap())).unwrap();
    // By the old password: a new recovery key.
    let say = |w: &mut Link, n| {
        w.say(n, &ToService::SetUp(Purpose::Change)).unwrap();
        let want = s.want();
        assert_eq!(want.purpose, Purpose::Change);
        want.number
    };
    let done = |w: &mut Link, n, number| {
        s.vdm().send(&Message::Granted(number)).unwrap();
        while !matches!(w.read().unwrap(), (got, FromService::Done(None)) if got == n) {}
        s.until(State::Open);
        assert_eq!(list(w).len(), 1);
    };
    let number = say(&mut w, 1);
    let line = s.talk(number, NEW);
    assert!(matches!(next(&line), Message::Old));
    typed(&line, b"not this");
    assert!(matches!(next(&line), Message::Again));
    typed(&line, PASSWORD);
    let Message::Paper(paper) = next(&line) else { panic!() };
    assert_eq!(s.state(), State::OtherPassword, "nothing is written yet");
    typed(&line, paper.0.as_bytes());
    assert!(matches!(next(&line), Message::Made));
    done(&mut w, 1, number);
    again(PASSWORD, State::OtherPassword);
    again(NEW, State::Open);
    // By that recovery key, which stays the one there is.
    again(PASSWORD, State::OtherPassword);
    let number = say(&mut w, 2);
    let line = s.talk(number, PASSWORD);
    assert!(matches!(next(&line), Message::Old));
    typed(&line, RecoveryKey::random().unwrap().to_text().unwrap().to_vec().as_slice());
    assert!(matches!(next(&line), Message::Again));
    typed(&line, paper.0.as_bytes());
    assert!(matches!(next(&line), Message::Made));
    done(&mut w, 2, number);
    again(PASSWORD, State::Open);
    s.vdm().send(&Message::Close).unwrap();
    while !matches!(s.hear(), Message::Closed) {}
    let key = RecoveryKey::parse(paper.0.as_bytes()).unwrap();
    assert!(Store::open(&s.folder(), Unlock::Recovery(&key)).is_ok());
}

fn next(line: &Channel) -> Message {
    line.wait(Duration::from_secs(20)).unwrap().expect("a word")
}

fn typed(line: &Channel, t: &[u8]) {
    line.send(&Message::Typed(Shown::new(t).unwrap())).unwrap();
}

/// What the window asked for was done: vdm says so, and then the service.
fn done(s: &Service, w: &mut Link, n: u32, number: u64) {
    s.vdm().send(&Message::Granted(number)).unwrap();
    while !matches!(w.read().unwrap(), (got, FromService::Done(None)) if got == n) {}
    s.until(State::Open);
}

fn named(name: &str) -> Put {
    Put { name: name.into(), ..shop("p") }
}

fn older(w: &mut Link) -> Vec<Older> {
    let FromService::Older { all, .. } = ask(w, 90, ToService::Older) else { panic!() };
    all
}

fn names(w: &mut Link) -> Vec<String> {
    list(w).into_iter().map(|e| e.name).collect()
}

/// The prompt answered with the login password; the line after that.
fn back(s: &Service, w: &mut Link, n: u32, to: Older) -> (u64, Channel) {
    w.say(n, &ToService::Back(to)).unwrap();
    let want = s.want();
    assert_eq!((want.purpose, want.about.at), (Purpose::Back, to.saved_at));
    (want.number, s.talk(want.number, PASSWORD))
}

#[test]
fn back_to_an_older_version() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    for name in ["one", "two", "three"] {
        add(&mut w, named(name));
    }
    let all = older(&mut w);
    assert!(all.is_sorted_by(|a, b| a.counter > b.counter) && all.len() >= 2);
    let gone = Older { counter: 99, ..all[0] };
    assert_eq!(ask(&mut w, 1, ToService::Back(gone)), refused(Refusal::Gone));
    // With the open store's own key, at once; and forward again.
    let (number, line) = back(&s, &mut w, 2, all[1]);
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 2, number);
    assert_eq!(names(&mut w), ["one"]);
    let forward = older(&mut w)[0];
    let (number, line) = back(&s, &mut w, 3, forward);
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 3, number);
    assert_eq!(names(&mut w), ["one", "two", "three"]);
    // Damaged on the disk: said at the next unlock, and an older one opens by
    // the password. The damaged file is kept.
    keys::ask(&desk, Ask::Locked).unwrap();
    s.until(State::Closed);
    assert_eq!(ask(&mut w, 4, ToService::Older), refused(Refusal::Closed), "nobody at the desk");
    let file = s.folder().join("store");
    let mut bytes = std::fs::read(&file).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&file, &bytes).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes(&[PASSWORD]);
    s.until(State::Damaged);
    let newest = older(&mut w)[0];
    let (number, line) = back(&s, &mut w, 5, newest);
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 5, number);
    assert_eq!(names(&mut w), ["one"]);
    let kept = std::fs::read_dir(s.folder()).unwrap().any(|f| std::fs::read(f.unwrap().path()).unwrap() == bytes);
    assert!(kept, "the damaged file is gone");
}

#[test]
fn a_store_from_another_machine() {
    let s = Service::start(None);
    let (paper, there) = (RecoveryKey::random().unwrap(), Key::from_slice(&[6; 32]).unwrap().unwrap());
    let mut store = Store::create(&s.folder(), b"another password", &there, &paper, QUICK).unwrap();
    store.with(vergence_keys::Save::Change, |s| s.add(1)).unwrap();
    drop(store);
    let text = paper.to_text().unwrap().to_vec();
    let desk = s.desk();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.yes(&[PASSWORD]);
    s.until(State::OtherMachine);
    let (mut w, _) = s.window();
    assert_eq!(ask(&mut w, 1, ToService::SetUp(Purpose::Change)), refused(Refusal::Gone));
    let files = || {
        let all = std::fs::read_dir(s.folder()).unwrap().map(|f| f.unwrap().path());
        let mut all: Vec<_> = all.map(|p| (p.clone(), std::fs::read(p).unwrap())).collect();
        all.sort();
        all
    };
    let before = files();
    let start = |w: &mut Link, n| {
        w.say(n, &ToService::SetUp(Purpose::Recover)).unwrap();
        let want = s.want();
        assert_eq!(want.purpose, Purpose::Recover);
        let line = s.talk(want.number, PASSWORD);
        assert!(matches!(next(&line), Message::Old));
        (want.number, line)
    };
    // Its password is no way in from here, nor is another paper.
    let (number, line) = start(&mut w, 2);
    for wrong in [b"another password".to_vec(), RecoveryKey::random().unwrap().to_text().unwrap().to_vec()] {
        typed(&line, &wrong);
        assert!(matches!(next(&line), Message::Again));
    }
    line.send(&Message::Failed(Refusal::Declined)).unwrap();
    s.vdm().send(&Message::Refused { number, why: Refusal::Trouble, wait: 0 }).unwrap();
    assert_eq!(w.read().unwrap(), (2, refused(Refusal::Declined)));
    assert_eq!(files(), before);
    let (number, line) = start(&mut w, 3);
    typed(&line, &text);
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 3, number);
    assert_eq!(list(&mut w).len(), 1);
    // This machine's now, and the file it came as is kept.
    keys::ask(&desk, Ask::Locked).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    let theirs = older(&mut w)[0];
    // Back to that one: no password opens it here, its recovery key does.
    let (number, line) = back(&s, &mut w, 4, theirs);
    assert!(matches!(next(&line), Message::Name));
    keys::ask(&desk, Ask::Locked).unwrap();
    assert!(line.wait(Duration::from_secs(5)).is_err(), "locked, and it goes on");
    assert!(matches!(s.hear(), Message::Drop(_)));
    while !matches!(w.read().unwrap(), (4, m) if m == refused(Refusal::Closed)) {}
    s.vdm().send(&Message::Refused { number, why: Refusal::Closed, wait: 0 }).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    let (number, line) = back(&s, &mut w, 5, theirs);
    assert!(matches!(next(&line), Message::Name));
    let mut y = Yes::new(now()).unwrap();
    y.account_mut().copy_from_slice(&ACCOUNT);
    y.push(PASSWORD);
    line.send(&Message::Yes(y)).unwrap();
    assert!(matches!(next(&line), Message::Old));
    typed(&line, &text);
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 5, number);
    assert_eq!(list(&mut w).len(), 1);
}

/// The store's file as a window gets it for a backup.
fn backup(w: &mut Link) -> Vec<u8> {
    let mut file = Vec::new();
    loop {
        let FromService::Sealed { of, bytes } = ask(w, 92, ToService::Sealed(file.len() as u32)) else { panic!() };
        assert!(!bytes.is_empty());
        file.extend(bytes);
        if file.len() == of as usize {
            return file;
        }
    }
}

/// Sends a backup, all of it but the answer to the last part.
fn send(w: &mut Link, n: u32, file: &[u8]) {
    let of = file.len() as u32;
    let part = |i: usize| ToService::Restore {
        from: (i * PART_MOST) as u32,
        of,
        bytes: file[i * PART_MOST..].iter().take(PART_MOST).copied().collect(),
    };
    let parts = file.len().div_ceil(PART_MOST);
    for i in 0..parts - 1 {
        assert_eq!(ask(w, 93, part(i)), FromService::Done(None));
    }
    w.say(n, &part(parts - 1)).unwrap();
}

fn backed_up(w: &mut Link) -> (u64, u32) {
    let FromService::Page { backed_up, .. } = ask(w, 94, ToService::List(0)) else { panic!() };
    backed_up
}

#[test]
fn a_backup_and_what_it_brings_back() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    let note = Edit::Set(Wiping(vec![b'n'; 16_000]));
    for name in ["one", "two", "three"] {
        add(&mut w, Put { note: note.clone(), ..named(name) });
    }
    assert_eq!(ask(&mut w, 1, ToService::BackedUp), refused(Refusal::Gone), "nothing was read");
    let file = backup(&mut w);
    assert!(file.len() > PART_MOST && file == std::fs::read(s.folder().join("store")).unwrap());
    assert_eq!(backed_up(&mut w).0, 0);
    // Changed between the reading and the word that it is made.
    add(&mut w, Put { user: "sam".into(), ..named("four") });
    assert_eq!(ask(&mut w, 1, ToService::BackedUp), FromService::Done(None));
    assert!(backed_up(&mut w).0 > 0 && backed_up(&mut w).1 == 1);
    // Added from, with the open store's own key: what was removed comes back.
    let id = list(&mut w)[0].id;
    assert_eq!(ask(&mut w, 1, ToService::Remove(id)), FromService::Done(None));
    send(&mut w, 2, &file);
    let want = s.want();
    assert_eq!(want.purpose, Purpose::AddMissing);
    assert!(want.about.at > 1_700_000_000);
    let line = s.talk(want.number, PASSWORD);
    assert!(matches!(next(&line), Message::Made));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(w.read().unwrap(), (2, FromService::Added { added: 1, here: 2, left: 0 }));
    assert_eq!(names(&mut w).len(), 4);
    // Damaged, cut short, out of order, or something else altogether.
    let mut bad = file.clone();
    *bad.last_mut().unwrap() ^= 1;
    send(&mut w, 3, &bad);
    let want = s.want();
    let line = s.talk(want.number, PASSWORD);
    assert!(matches!(next(&line), Message::Failed(Refusal::Damaged)));
    s.vdm().send(&Message::Refused { number: want.number, why: Refusal::Trouble, wait: 0 }).unwrap();
    assert_eq!(w.read().unwrap(), (3, refused(Refusal::Damaged)));
    for bad in [b"a letter".to_vec(), file[..file.len() - 1].to_vec()] {
        send(&mut w, 4, &bad);
        assert_eq!(w.read().unwrap(), (4, refused(Refusal::Damaged)));
    }
    let odd = [(5, 9, 2), (0, 1, 2), (0, u32::MAX, 2), (0, 2, 0)];
    for (from, of, len) in odd {
        let part = ToService::Restore { from, of, bytes: vec![1; len] };
        assert_eq!(ask(&mut w, 5, part), refused(Refusal::Damaged));
    }
    // The store damaged: the backup takes its place, by the login password.
    keys::ask(&desk, Ask::Locked).unwrap();
    s.until(State::Closed);
    std::fs::write(s.folder().join("store"), &bad).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    let part = ToService::Restore { from: 0, of: 9, bytes: vec![1] };
    assert_eq!(ask(&mut w, 6, part), refused(Refusal::Exists), "it may open yet");
    s.yes(&[PASSWORD]);
    s.until(State::Damaged);
    send(&mut w, 7, &file);
    let want = s.want();
    assert_eq!(want.purpose, Purpose::Restore);
    let line = s.talk(want.number, PASSWORD);
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 7, want.number);
    assert_eq!(names(&mut w), ["one", "two", "three"]);
    let (at, since) = backed_up(&mut w);
    assert!(at > 0 && since == 0, "the backup it came from");
    let kept = std::fs::read_dir(s.folder()).unwrap().any(|f| std::fs::read(f.unwrap().path()).unwrap() == bad);
    assert!(kept, "the damaged file is gone");
}

/// Brought in together: one save, or nothing.
#[test]
fn many_at_once() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    add(&mut w, named("before"));
    let changes = |w: &mut Link| {
        let FromService::Page { counter, backed_up, .. } = ask(w, 94, ToService::List(0)) else { panic!() };
        (counter, backed_up.1)
    };
    let was = changes(&mut w);
    let one = |n: u32, of: u32| ToService::Import { n, of, put: named(&format!("n{n}")) };
    for n in 0..3 {
        assert_eq!(names(&mut w), ["before"], "none before the last");
        assert_eq!(ask(&mut w, n, one(n, 3)), FromService::Done(None));
    }
    assert_eq!(names(&mut w), ["before", "n0", "n1", "n2"]);
    assert_eq!(changes(&mut w), (was.0 + 1, was.1 + 1), "one save, and one older version");
    // Out of order, too many, or one that is to change what is there.
    let id = list(&mut w)[0].id;
    let odd = [
        (one(1, 3), Refusal::Trouble),
        (one(0, 0), Refusal::Trouble),
        (one(0, 10_001), Refusal::TooBig),
        (ToService::Import { n: 0, of: 1, put: Put { id: Some(id), ..named("x") } }, Refusal::Trouble),
    ];
    for (m, why) in odd {
        assert_eq!(ask(&mut w, 9, m), refused(why));
    }
    // Begun again, and a lock in the middle: what had come is forgotten.
    assert_eq!(ask(&mut w, 1, one(0, 3)), FromService::Done(None));
    assert_eq!(ask(&mut w, 1, one(0, 2)), FromService::Done(None));
    keys::ask(&desk, Ask::Locked).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    w.say(7, &one(1, 2)).unwrap();
    while w.read().unwrap() != (7, refused(Refusal::Trouble)) {}
    assert_eq!(names(&mut w).len(), 4);
}

/// Locked between the end of the work and vdm's word for it: it was done.
#[test]
fn done_before_a_lock_is_said_to_be_done() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    add(&mut w, named("one"));
    let file = backup(&mut w);
    let id = list(&mut w)[0].id;
    assert_eq!(ask(&mut w, 1, ToService::Remove(id)), FromService::Done(None));
    // The file goes bad while the store is open: what is open is written anew.
    std::fs::write(s.folder().join("store"), b"bad").unwrap();
    send(&mut w, 2, &file);
    let want = s.want();
    let line = s.talk(want.number, PASSWORD);
    assert!(matches!(next(&line), Message::Made));
    keys::ask(&desk, Ask::Locked).unwrap();
    while !matches!(w.read().unwrap(), (2, FromService::Added { added: 1, here: 0, left: 0 })) {}
    s.until(State::Closed);
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    assert_eq!(names(&mut w), ["one"]);
}

#[test]
fn a_backup_from_another_machine() {
    let (paper, there) = (RecoveryKey::random().unwrap(), Key::from_slice(&[6; 32]).unwrap().unwrap());
    let text = paper.to_text().unwrap().to_vec();
    let s = Service::start(None);
    let elsewhere = s.home.join("elsewhere");
    let mut store = Store::create(&elsewhere, b"another password", &there, &paper, QUICK).unwrap();
    store.with(vergence_keys::Save::Change, |s| s.add(1)).unwrap();
    let file = store.sealed().unwrap();
    drop(store);
    let desk = s.desk();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    let (mut w, state) = s.window();
    assert_eq!(state, State::None);
    // Where there is nothing: the login password by name, then the paper.
    send(&mut w, 1, &file);
    let want = s.want();
    assert_eq!(want.purpose, Purpose::Restore);
    let line = s.talk(want.number, PASSWORD);
    assert!(matches!(next(&line), Message::Name));
    let mut y = Yes::new(now()).unwrap();
    y.account_mut().copy_from_slice(&ACCOUNT);
    y.push(PASSWORD);
    line.send(&Message::Yes(y)).unwrap();
    assert!(matches!(next(&line), Message::Old));
    typed(&line, b"another password");
    assert!(matches!(next(&line), Message::Again));
    assert!(!s.folder().join("store").exists());
    typed(&line, &text);
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 1, want.number);
    assert_eq!(list(&mut w).len(), 1);
    keys::ask(&desk, Ask::Locked).unwrap();
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    s.yes(&[PASSWORD]);
    s.until(State::Open);
    // Added from: the paper alone, and what is here already stays.
    send(&mut w, 2, &file);
    let want = s.want();
    let line = s.talk(want.number, PASSWORD);
    assert!(matches!(next(&line), Message::Old));
    typed(&line, &text);
    assert!(matches!(next(&line), Message::Made));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    while !matches!(w.read().unwrap(), (2, FromService::Added { added: 0, here: 1, left: 0 })) {}
}

#[test]
fn another_recovery_key() {
    let s = Service::start(Some(QUICK));
    let (_desk, mut w) = s.open();
    add(&mut w, named("kept"));
    w.say(1, &ToService::SetUp(Purpose::NewKey)).unwrap();
    let want = s.want();
    let line = s.talk(want.number, PASSWORD);
    let Message::Paper(paper) = next(&line) else { panic!() };
    assert!(!older(&mut w).is_empty());
    typed(&line, paper.0.as_bytes());
    // Changed while the keys are being made: it is in the store after.
    let id = add(&mut w, named("meanwhile"));
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 1, want.number);
    assert_eq!(names(&mut w), ["kept", "meanwhile"]);
    // None of them opens with the key that is no longer to open anything.
    assert!(older(&mut w).is_empty());
    w.say(2, &SHOW(id)).unwrap();
    s.vdm().send(&Message::Granted(s.want().number)).unwrap();
    assert!(matches!(w.read().unwrap(), (2, FromService::Secret { .. })));
    s.vdm().send(&Message::Close).unwrap();
    while !matches!(s.hear(), Message::Closed) {}
    let key = RecoveryKey::parse(paper.0.as_bytes()).unwrap();
    assert_eq!(Store::open(&s.folder(), Unlock::Recovery(&key)).unwrap().entries().len(), 2);
}

#[test]
fn nonsense_on_the_socket() {
    let s = Service::start(Some(QUICK));
    let mut rng = vergence_fuzz::Rng::new(0x6b65_7973);
    for _ in 0..vergence_fuzz::iters_at_most(500, 200_000) {
        let data: Vec<u8> = (0..rng.below(40) + 1).map(|_| rng.below(6) as u8).collect();
        vergence_fuzz::trying("keys-socket", &data);
        let mut c = UnixStream::connect(s.socket()).unwrap();
        let _ = c.write_all(&data);
    }
    // The window's words, broken in every way. First the end of what was sent
    // above: some of it said, as this process, that the desk is locked.
    std::thread::sleep(Duration::from_millis(300));
    let (_desk, mut w) = s.open();
    let id = add(&mut w, shop("p"));
    let good = [ToService::List(0), ToService::Put(shop("x")), ToService::Remove([1; 16]), ToService::Cancel, SHOW(id)];
    for _ in 0..vergence_fuzz::iters_at_most(300, 200_000) {
        let mut data = good[rng.below(good.len())].to_bytes(7)[1..].to_vec();
        for _ in 0..=rng.below(3) {
            vergence_fuzz::mutate_once(&mut rng, &mut data);
        }
        // Not a display server's, which could close the store.
        data.insert(0, keys::window::MARK);
        vergence_fuzz::trying("keys-window-socket", &data);
        let c = Link::connect(&s.socket()).unwrap();
        c.stream().set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let (mut c, _) = loop {
            match s.hear() {
                Message::Look { number, process } => break s.greeted(c, number, process),
                // Late, from the one before.
                Message::Want(w) => {
                    s.vdm().send(&Message::Refused { number: w.number, why: Refusal::Declined, wait: 0 }).unwrap();
                }
                _ => {}
            }
        };
        let _ = c.stream().write_all(&data);
        // Read to the end of it, or for a moment.
        let _ = c.say(8, &ToService::Cancel);
        c.stream().set_read_timeout(Some(Duration::from_millis(3))).unwrap();
        while c.read().is_ok() {}
        drop(c);
        std::thread::sleep(Duration::from_millis(1));
        while let Some(m) = s.vdm().receive().unwrap() {
            if let Message::Want(w) = m {
                s.vdm().send(&Message::Refused { number: w.number, why: Refusal::Declined, wait: 0 }).unwrap();
            }
        }
    }
    assert!(!list(&mut w).is_empty());
    s.vdm().send(&Message::Close).unwrap();
    while !matches!(s.hear(), Message::Closed) {}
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

fn a_file(s: &Service, name: &str) -> (PathBuf, std::fs::File) {
    use std::os::unix::fs::OpenOptionsExt;
    let at = s.home.join(name);
    let f = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&at).unwrap();
    (at, f)
}

/// What comes for that request.
fn answer(w: &mut Link, n: u32) -> FromService {
    loop {
        match w.read().unwrap() {
            (0, FromService::State { .. }) => {}
            (got, m) => {
                assert_eq!(got, n, "{m:?}");
                return m;
            }
        }
    }
}

const EXPORTED: &str = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\r\n\
    ,,login,\"Example Shop\",,,0,\"https://shop.example\",\"someone\",\"=a \"\"secret\"\",\",\r\n\
    ,,note,\" =Wi-Fi\",\"one\n two\",,0,,,,\r\n";

#[test]
fn everything_in_a_file() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    let (at, f) = a_file(&s, "none.csv");
    w.hand(1, &ToService::Export, &f).unwrap();
    assert_eq!(answer(&mut w, 1), refused(Refusal::Gone), "there is nothing to write");
    add(&mut w, shop("=a \"secret\","));
    add(
        &mut w,
        Put { kind: 4, name: "=Wi-Fi".into(), note: Edit::Set(Wiping(b"one\r\n two".to_vec())), ..Put::default() },
    );
    // What is no new file of the person's own is not asked about.
    let refuses = |w: &mut Link, f: &std::fs::File, what: &str| {
        w.hand(2, &ToService::Export, f).unwrap();
        assert_eq!(answer(w, 2), refused(Refusal::NotSaved), "{what}");
    };
    refuses(&mut w, &std::fs::File::open(&at).unwrap(), "only to be read");
    std::fs::hard_link(&at, s.home.join("twice")).unwrap();
    refuses(&mut w, &f, "two names");
    std::fs::remove_file(s.home.join("twice")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o640)).unwrap();
    refuses(&mut w, &f, "read by others");
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o600)).unwrap();
    (&f).write_all(b"x").unwrap();
    refuses(&mut w, &f, "not empty");
    f.set_len(0).unwrap();
    refuses(&mut w, &std::fs::File::options().write(true).open("/dev/null").unwrap(), "a device");
    // Asked, and a no.
    w.hand(3, &ToService::Export, &f).unwrap();
    let want = s.want();
    assert_eq!((want.purpose, want.about.count), (Purpose::Export, 2));
    s.vdm().send(&Message::Refused { number: want.number, why: Refusal::Declined, wait: 0 }).unwrap();
    assert_eq!(answer(&mut w, 3), refused(Refusal::Declined));
    // Given another name while it was asked.
    w.hand(4, &ToService::Export, &f).unwrap();
    let want = s.want();
    std::fs::hard_link(&at, s.home.join("twice")).unwrap();
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(answer(&mut w, 4), refused(Refusal::NotSaved));
    std::fs::remove_file(s.home.join("twice")).unwrap();
    assert_eq!(f.metadata().unwrap().len(), 0);
    // A yes: once.
    w.hand(5, &ToService::Export, &f).unwrap();
    let want = s.want();
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(answer(&mut w, 5), FromService::Exported { entries: 2, partly: 0 });
    assert_eq!(std::fs::read_to_string(&at).unwrap(), EXPORTED);
    f.set_len(0).unwrap();
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    // More of them than the prompt said.
    w.hand(6, &ToService::Export, &f).unwrap();
    let want = s.want();
    let (mut other, _) = s.window();
    add(&mut other, named("another"));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    assert_eq!(answer(&mut w, 6), refused(Refusal::Gone));
    // Locked while it is asked: a yes after that writes nothing.
    w.hand(7, &ToService::Export, &f).unwrap();
    let want = s.want();
    keys::ask(&desk, Ask::Locked).unwrap();
    assert_eq!(answer(&mut w, 7), refused(Refusal::Closed));
    s.vdm().send(&Message::Granted(want.number)).unwrap();
    s.state();
    w.hand(8, &ToService::Export, &f).unwrap();
    assert_eq!(answer(&mut w, 8), refused(Refusal::Closed));
    assert_eq!(f.metadata().unwrap().len(), 0);
}

/// A lock while it is written: what was written is taken back, or it was done before.
#[test]
fn a_lock_while_everything_is_written() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    let note = || Edit::Set(Wiping(vec![b'n'; 16 << 10]));
    for n in 0..600 {
        let put = Put { note: note(), ..named(&format!("n{n}")) };
        assert_eq!(ask(&mut w, 1, ToService::Import { n, of: 600, put }), FromService::Done(None));
    }
    let mut taken_back = 0;
    // After so many ms; None: once some of it is in the file.
    for (n, wait) in [Some(0), Some(5), Some(20)].into_iter().chain([None; 8]).enumerate() {
        let (_, f) = a_file(&s, &format!("{n}.csv"));
        w.hand(2, &ToService::Export, &f).unwrap();
        let want = s.want();
        s.vdm().send(&Message::Granted(want.number)).unwrap();
        match wait {
            Some(ms) => std::thread::sleep(Duration::from_millis(ms)),
            None => while f.metadata().unwrap().len() == 0 {},
        }
        s.vdm().send(&Message::Close).unwrap();
        let said = answer(&mut w, 2);
        while !matches!(s.hear(), Message::Closed) {}
        let began = Instant::now();
        let stopped = |said: &FromService| *said == refused(Refusal::Closed);
        while stopped(&said) && f.metadata().unwrap().len() > 0 && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let len = f.metadata().unwrap().len();
        match said {
            FromService::Exported { entries: 600, .. } => assert!(len > 600 * (16 << 10)),
            m => {
                assert_eq!((m, len), (refused(Refusal::Closed), 0), "{wait:?}");
                taken_back += usize::from(wait.is_none());
            }
        }
        keys::ask(&desk, Ask::Unlocked).unwrap();
        s.yes(&[PASSWORD]);
        s.until(State::Open);
    }
    assert!(taken_back > 0, "none was stopped on the way");
}

/// The person logs out while it is written: vdm's channel ends, and so does this.
#[test]
fn the_end_while_everything_is_written() {
    for _ in 0..4 {
        let mut s = Service::start(Some(QUICK));
        let (_desk, mut w) = s.open();
        let note = || Edit::Set(Wiping(vec![b'n'; 16 << 10]));
        for n in 0..300 {
            let put = Put { note: note(), ..named(&format!("n{n}")) };
            assert_eq!(ask(&mut w, 1, ToService::Import { n, of: 300, put }), FromService::Done(None));
        }
        let (_, f) = a_file(&s, "x.csv");
        w.hand(2, &ToService::Export, &f).unwrap();
        let want = s.want();
        s.vdm().send(&Message::Granted(want.number)).unwrap();
        while f.metadata().unwrap().len() == 0 {}
        s.vdm = None;
        assert!(s.ended());
        let done = matches!(w.read(), Ok((2, FromService::Exported { .. })));
        assert!(done || f.metadata().unwrap().len() == 0);
    }
}

/// Half a message at a lock: its connection goes, with what had come.
#[test]
fn half_a_message_at_a_lock() {
    let s = Service::start(Some(QUICK));
    let (desk, mut w) = s.open();
    let m = ToService::Put(shop("half a secret")).to_bytes(1);
    w.stream().write_all(&m[..m.len() - 3]).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    keys::ask(&desk, Ask::Locked).unwrap();
    while w.read().is_ok() {}
    s.until(State::Closed);
}

/// Files that come with other words, or none where one has to: the end of that connection.
#[test]
fn files_nobody_asked_for() {
    let s = Service::start(Some(QUICK));
    let (_desk, _w) = s.open();
    let (_, f) = a_file(&s, "x");
    let (mut w, _) = s.window();
    w.hand(1, &ToService::Older, &f).unwrap();
    assert!(w.read().is_err());
    let (mut w, _) = s.window();
    w.say(1, &ToService::Export).unwrap();
    assert!(w.read().is_err());
    assert_eq!(s.state(), State::Open);
}

/// Nothing opens the store any more: another is begun, and the files are kept.
#[test]
fn begun_anew() {
    let s = Service::start(Some(QUICK));
    let desk = s.desk();
    let (mut w, _) = s.window();
    let begin = |w: &mut Link, n| ask(w, n, ToService::SetUp(Purpose::StartAgain));
    keys::ask(&desk, Ask::Unlocked).unwrap();
    s.state();
    assert_eq!(begin(&mut w, 1), refused(Refusal::Gone), "not where it may still open");
    let old = std::fs::read(s.folder().join("store")).unwrap();
    s.yes(&[b"another password"]);
    s.until(State::OtherPassword);
    w.say(2, &ToService::SetUp(Purpose::StartAgain)).unwrap();
    let want = s.want();
    assert_eq!(want.purpose, Purpose::StartAgain);
    let line = s.talk(want.number, b"another password");
    let Message::Paper(paper) = next(&line) else { panic!() };
    assert_eq!(std::fs::read(s.folder().join("store")).unwrap(), old, "nothing is moved yet");
    line.send(&Message::Typed(paper)).unwrap();
    assert!(matches!(next(&line), Message::Made));
    done(&s, &mut w, 2, want.number);
    s.until(State::Open);
    assert!(list(&mut w).is_empty());
    assert_eq!(std::fs::read(s.folder().join("before.1.store")).unwrap(), old);
    assert_eq!(begin(&mut w, 3), refused(Refusal::Gone));
}
