//! The saved passwords' service: one per person, run as the person by vdm. It
//! holds the open store and nothing else does.
//!
//! It is started with two descriptors (vergence_dm::keys): the socket the
//! person's programs connect to, already listening, and vdm's channel, which
//! brings what was typed once PAM has said yes. When the channel ends, so does
//! this. When the store may be used is [vergence_keys::rules]' to say; this
//! does the waiting, and wipes.

mod confine;

use std::collections::HashMap;
use std::ffi::c_int;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use vergence_dm::keys::{self, Ask, Channel, Message, State, Yes, now};
use vergence_dm::sys;
use vergence_keys::rules::Rules;
use vergence_keys::{Error, Key, Store, Unlock};

/// Programs connected at once; more are turned away.
const CLIENTS: usize = 64;

fn main() {
    // First of all: no debugger, no core file, also none piped to a program.
    // The file cannot be read by the person, so the kernel has kept them out
    // since the first instruction; this holds where it was installed otherwise.
    let shut = sys::no_debugger();
    sys::no_core_files();
    if let Err(why) = if shut { run() } else { Err("debuggers could not be kept out".into()) } {
        eprintln!("vergence-keys: {why}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    if traced() {
        return Err("a debugger is attached".into());
    }
    let (listener, vdm) = given().ok_or("vdm starts this, with its two sockets")?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()).ok_or("no home folder")?;
    let folder = home.join(".local/share/vergence/keys");
    lock_memory();
    vergence_keys::crypto::ready().map_err(|e| e.to_string())?;
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)
            .map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    confine::enter(&folder).map_err(|e| format!("could not be shut in: {e}"))?;
    let mut service = Service {
        uid: sys::euid(),
        folder,
        rules: Rules::default(),
        store: None,
        trying: None,
        next: None,
        failed: None,
        clients: HashMap::new(),
        owed: 0,
    };
    let _ = vdm.send(&Message::Ready);
    service.serve(&listener, &vdm);
    Ok(())
}

/// The two descriptors, if both are sockets.
fn given() -> Option<(UnixListener, Channel)> {
    use std::os::unix::fs::FileTypeExt;
    let socket = |fd: RawFd| {
        // SAFETY: looked at through a File that is not closed after.
        let f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
        f.metadata().is_ok_and(|m| m.file_type().is_socket())
    };
    if !socket(keys::LISTENER_FD) || !socket(keys::CHANNEL_FD) {
        return None;
    }
    // SAFETY: given to this process by number, for it alone.
    unsafe {
        Some((UnixListener::from_raw_fd(keys::LISTENER_FD), Channel::from(OwnedFd::from_raw_fd(keys::CHANNEL_FD))))
    }
}

/// Whether a debugger was there before we could refuse it (Linux).
fn traced() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status.lines().filter_map(|l| l.strip_prefix("TracerPid:")).any(|p| p.trim() != "0")
}

/// Everything out of swap, Argon2's working memory too. vdm raises the limit
/// for it; under a lower one (a test) only the keys' own pages are locked,
/// since memory could not be had at all otherwise.
fn lock_memory() {
    unsafe extern "C" {
        fn getrlimit(resource: c_int, rlim: *mut [u64; 2]) -> c_int;
        fn mlockall(flags: c_int) -> c_int;
    }
    const MEMLOCK: c_int = if cfg!(target_os = "linux") { 8 } else { 6 };
    // What is there and what comes; on Linux each page as it is first touched.
    const ALL: c_int = if cfg!(target_os = "linux") { 1 | 2 | 4 } else { 1 | 2 };
    let mut limit = [0u64; 2];
    // SAFETY: a struct rlimit we own; then plain numbers.
    let locked = unsafe { getrlimit(MEMLOCK, &mut limit) == 0 && limit[0] >= 3 << 29 && mlockall(ALL) == 0 };
    if !locked {
        eprintln!("vergence-keys: not all memory could be locked; the keys' own is");
    }
}

/// One try at the store, on a thread of its own: hardening takes a while, and
/// a lock has to be heard meanwhile.
struct Try {
    began: u64,
    result: Receiver<Result<Store, Error>>,
    /// Ends when the thread does, however it does.
    ended: io::PipeReader,
}

struct Client {
    stream: UnixStream,
    process: Option<u32>,
    /// It spoke as a desk.
    desk: bool,
    /// Half a request.
    half: Option<u8>,
}

struct Service {
    uid: u32,
    folder: PathBuf,
    rules: Rules,
    store: Option<Store>,
    trying: Option<Try>,
    /// The newest yes that waits for that try to end: two would fight over the
    /// store's lock.
    next: Option<Yes>,
    /// Why the last try failed.
    failed: Option<State>,
    clients: HashMap<RawFd, Client>,
    /// How many times vdm asked to close and was not told yet.
    owed: u32,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

impl Service {
    fn serve(&mut self, listener: &UnixListener, vdm: &Channel) {
        unsafe extern "C" {
            fn poll(fds: *mut PollFd, n: u64, timeout: c_int) -> c_int;
        }
        loop {
            let mut fds: Vec<PollFd> = [vdm.as_raw_fd(), listener.as_raw_fd()]
                .into_iter()
                .chain(self.trying.as_ref().map(|t| t.ended.as_raw_fd()))
                .chain(self.clients.keys().copied())
                .map(|fd| PollFd { fd, events: 1, revents: 0 })
                .collect();
            let wait = self.rules.next().map_or(-1, |t| (t.saturating_sub(now()) / 1_000_000 + 1).min(60_000) as c_int);
            // SAFETY: pollfds we own, as many as we pass.
            unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, wait) };
            // vdm first: a Close before anything a program asks.
            loop {
                match vdm.receive() {
                    Ok(Some(m)) => self.vdm_said(m, vdm),
                    Ok(None) => break,
                    // vdm is gone, or not one we understand.
                    Err(_) => return self.close(),
                }
            }
            // Desks next: a lock before anything a program asks.
            let mut ready: Vec<RawFd> = fds.iter().filter(|f| f.revents != 0).map(|f| f.fd).collect();
            ready.sort_by_key(|fd| !self.clients.get(fd).is_some_and(|c| c.desk));
            for fd in ready {
                if self.clients.contains_key(&fd) {
                    self.client_said(fd);
                }
            }
            self.end_try(vdm);
            if self.rules.late(now()) {
                self.close();
            }
            while let Ok((stream, _)) = listener.accept() {
                self.connected(stream);
            }
        }
    }

    /// Wipes the key, and draws the line for every yes before now.
    fn close(&mut self) {
        self.rules.close(now());
        self.store = None;
        self.next = None;
    }

    fn close_if(&mut self, close: bool) {
        if close {
            self.close();
        }
    }

    fn vdm_said(&mut self, m: Message, vdm: &Channel) {
        match m {
            Message::Yes(y) => {
                if !self.rules.open() && self.rules.yes(y.began()) {
                    self.failed = None;
                    self.next = Some(y);
                    self.start_try();
                }
            }
            Message::Desk(p) => self.rules.desk_named(p),
            Message::DeskGone(p) => {
                let close = self.rules.desk_gone(p);
                self.close_if(close);
            }
            Message::Close => {
                self.close();
                self.owed += 1;
                self.say_closed(vdm);
            }
            Message::Ready | Message::Closed => {}
        }
    }

    /// Not while a try is going on: it holds what was typed, and the machine
    /// may sleep on this word.
    fn say_closed(&mut self, vdm: &Channel) {
        if self.trying.is_none() {
            for _ in 0..std::mem::take(&mut self.owed) {
                let _ = vdm.send(&Message::Closed);
            }
        }
    }

    fn start_try(&mut self) {
        if self.trying.is_some() {
            return;
        }
        let Some(yes) = self.next.take() else { return };
        let began = yes.began();
        let folder = self.folder.clone();
        let (tell, result) = channel();
        // A pipe: the filter refuses new sockets, pairs too.
        let Ok((ended, end)) = io::pipe() else {
            self.failed = Some(State::Trouble);
            self.rules.tried(began, false, now());
            return;
        };
        let started = std::thread::Builder::new().spawn(move || {
            let _end = end;
            let _ = tell.send(try_open(&folder, &yes));
        });
        if started.is_ok() {
            self.trying = Some(Try { began, result, ended });
        } else {
            self.failed = Some(State::Trouble);
            self.rules.tried(began, false, now());
        }
    }

    fn end_try(&mut self, vdm: &Channel) {
        use std::sync::mpsc::TryRecvError;
        let Some(t) = &self.trying else { return };
        let (began, result) = match t.result.try_recv() {
            Ok(r) => (t.began, Some(r)),
            Err(TryRecvError::Disconnected) => (t.began, None),
            Err(TryRecvError::Empty) => return,
        };
        self.trying = None;
        let opened = matches!(result, Some(Ok(_)));
        let keep = self.rules.tried(began, opened, now());
        match result {
            Some(Ok(store)) if keep => self.store = Some(store),
            // Closed meanwhile: wiped as it is dropped.
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                if !matches!(e, Error::Missing) {
                    eprintln!("vergence-keys: the store stays closed: {e}");
                }
                self.failed = match e {
                    Error::Missing => None,
                    Error::WrongPassword => Some(State::OtherPassword),
                    Error::OtherMachine => Some(State::OtherMachine),
                    Error::TooNew => Some(State::TooNew),
                    Error::Damaged(_) | Error::OnlyOlder | Error::NotPrivate(_) => Some(State::Damaged),
                    _ => Some(State::Trouble),
                };
            }
            None => self.failed = Some(State::Trouble),
        }
        self.say_closed(vdm);
        self.start_try();
    }

    fn state(&self) -> State {
        if self.store.is_some() && self.rules.usable() {
            return State::Open;
        }
        if self.store.is_none() && !Store::exists(&self.folder) {
            return State::None;
        }
        self.failed.unwrap_or(State::Closed)
    }

    fn connected(&mut self, stream: UnixStream) {
        if sys::peer_uid(&stream) != Some(self.uid)
            || self.clients.len() >= CLIENTS
            || stream.set_nonblocking(true).is_err()
        {
            return;
        }
        let process = sys::peer_pid(&stream);
        self.clients.insert(stream.as_raw_fd(), Client { stream, process, desk: false, half: None });
    }

    fn client_said(&mut self, fd: RawFd) {
        let mut room = [0u8; 64];
        let Some(c) = self.clients.get_mut(&fd) else { return };
        let got = match c.stream.read(&mut room) {
            Ok(0) => return self.gone(fd),
            Ok(n) => n,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => return,
            Err(_) => return self.gone(fd),
        };
        for b in &room[..got] {
            let Some(c) = self.clients.get_mut(&fd) else { return };
            let Some(version) = c.half.take() else {
                c.half = Some(*b);
                continue;
            };
            match Ask::from_bytes([version, *b]) {
                Some(a) => self.asked(fd, a),
                None => return self.gone(fd),
            }
        }
    }

    fn asked(&mut self, fd: RawFd, a: Ask) {
        let state = self.state();
        let Some(c) = self.clients.get_mut(&fd) else { return };
        match (a, c.process) {
            (Ask::State, _) => {
                // One that does not read its answers is let go.
                if (&c.stream).write_all(&[keys::VERSION, state as u8]).is_err() {
                    self.gone(fd);
                }
            }
            (Ask::Locked | Ask::Unlocked, Some(process)) => {
                c.desk = true;
                let close = self.rules.desk_said(process, a == Ask::Unlocked);
                self.close_if(close);
            }
            (Ask::Locked | Ask::Unlocked, None) => self.gone(fd),
            (Ask::Close, _) => self.close(),
        }
    }

    fn gone(&mut self, fd: RawFd) {
        let Some(c) = self.clients.remove(&fd) else { return };
        // The last connection of that desk, or it has another.
        if let Some(p) = c.process.filter(|_| c.desk)
            && !self.clients.values().any(|o| o.desk && o.process == Some(p))
        {
            let close = self.rules.desk_silent(p);
            self.close_if(close);
        }
    }
}

/// Each hidden answer in turn: which one was the password is not known.
fn try_open(folder: &std::path::Path, yes: &Yes) -> Result<Store, Error> {
    let account = Key::from_slice(yes.account())?.ok_or(Error::OtherMachine)?;
    let mut result = Err(Error::WrongPassword);
    for password in yes.answers() {
        result = Store::open(folder, Unlock::Password { password, account: &account });
        if !matches!(result, Err(Error::WrongPassword)) {
            break;
        }
    }
    result
}
