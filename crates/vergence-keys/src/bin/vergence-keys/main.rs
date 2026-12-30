//! The saved passwords' service: one per person, run as the person by vdm. It
//! holds the open store and nothing else does.
//!
//! It is started with two descriptors (vergence_dm::keys): the socket the
//! person's programs connect to, already listening, and vdm's channel, which
//! brings what was typed once PAM has said yes. When the channel ends, so does
//! this. When the store may be used is [vergence_keys::rules]' to say, and what
//! waits for the person's yes [vergence_keys::requests]'; this does the waiting,
//! and wipes. The Passwords window is served in `clients`, and a store made or
//! its password changed in `set_up`.

mod clients;
mod confine;
mod export;
mod set_up;
mod waits;

use clients::{Client, What};
use set_up::{Got, Job, SetUp};
use std::collections::{HashMap, VecDeque};
use std::ffi::c_int;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use vergence_dm::keys::{self, Channel, Message, Refusal, State, now};
use vergence_dm::sys;
use vergence_keys::requests::Requests;
use vergence_keys::rules::Rules;
use vergence_keys::{Added, Error, Store, Waits};
use waits::Early;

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
    if sys::traced() {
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
    let early = Early::default();
    let vdm = Arc::new(vdm);
    let waits = waits::while_it_works(vdm.clone(), early.clone());
    let mut service = Service {
        early,
        waits,
        uid: sys::euid(),
        folder,
        rules: Rules::default(),
        store: None,
        trying: None,
        jobs: VecDeque::new(),
        set_up: None,
        refused: None,
        added: None,
        done: None,
        heard: None,
        there: false,
        failed: None,
        last: None,
        older: false,
        clients: HashMap::new(),
        connections: 0,
        looking: None,
        looks: 0,
        export: None,
        requests: Requests::new(u64::from_le_bytes(vergence_keys::crypto::random_array().map_err(|e| e.to_string())?)),
        owed: 0,
        vdm,
    };
    let _ = service.vdm.send(&Message::Ready);
    service.serve(&listener);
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

/// Work on the store, on a thread of its own: hardening takes a while, and a
/// lock has to be heard meanwhile. One at a time: two would fight over the
/// store's lock.
struct Try {
    began: u64,
    opens: bool,
    result: Receiver<Result<Got, Error>>,
    /// Ends when the thread does, however it does.
    ended: io::PipeReader,
}

struct Service {
    /// What came while the disk was waited for.
    early: Early,
    /// How it is waited for.
    waits: Waits,
    uid: u32,
    folder: PathBuf,
    vdm: Arc<Channel>,
    rules: Rules,
    store: Option<Store>,
    trying: Option<Try>,
    /// What waits for that to end; of the yeses that open the store, the newest alone.
    jobs: VecDeque<Job>,
    /// A store being made, or its password changed, in the prompt.
    set_up: Option<SetUp>,
    /// Why the last of those came to nothing, for when vdm says that it is over.
    refused: Option<(u64, Refusal)>,
    /// What the last backup brought in, for the window's answer.
    added: Option<Added>,
    /// The request whose set-up is done, for a lock that comes before vdm's word.
    done: Option<u64>,
    /// When what is being handled was heard, where that was before this turn.
    heard: Option<u64>,
    /// Whether there is a store, open or not, as it was looked at last.
    there: bool,
    /// Why the last try failed.
    failed: Option<State>,
    /// Which store was open last, and its count of saves.
    last: Option<([u8; 16], u64)>,
    /// The one open now counts less than that: another copy was put there.
    older: bool,
    clients: HashMap<RawFd, Client>,
    /// How many there were: the newest one's number.
    connections: u64,
    /// The look vdm was asked for, and at which connection's process.
    looking: Option<(u64, u64)>,
    looks: u64,
    /// A file being looked at or written, for an export.
    export: Option<export::Work>,
    requests: Requests<What>,
    /// How many times vdm asked to close and was not told yet.
    owed: u32,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn poll(fds: *mut PollFd, n: u64, timeout: c_int) -> c_int;
}

const CLIENTS_A_TURN: usize = 16;

const READ: i16 = 1;
const WRITE: i16 = 4;

impl Service {
    fn serve(&mut self, listener: &UnixListener) {
        self.look();
        loop {
            self.early.new_turn();
            let others = [
                self.trying.as_ref().map(|t| t.ended.as_raw_fd()),
                self.set_up.as_ref().map(SetUp::fd),
                self.export.as_ref().map(export::Work::fd),
            ];
            let mut fds: Vec<PollFd> = [self.vdm.as_raw_fd(), listener.as_raw_fd()]
                .into_iter()
                .chain(others.into_iter().flatten())
                .map(|fd| PollFd { fd, events: READ, revents: 0 })
                .chain(self.clients.iter().map(|(fd, c)| PollFd { fd: *fd, events: c.events(), revents: 0 }))
                .collect();
            let next = [self.rules.next(), self.requests.next(), self.slowest()].into_iter().flatten().min();
            // What was heard while the disk was waited for is in no poll.
            let next = if self.early.is_empty() { next } else { Some(0) };
            let wait = next.map_or(-1, |t| (t.saturating_sub(now()) / 1_000_000 + 1).min(60_000) as c_int);
            // SAFETY: pollfds we own, as many as we pass.
            unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, wait) };
            // vdm first: a Close before anything a program asks.
            let mut granted = Vec::new();
            loop {
                let (heard, m) = self.early.next().map_or_else(|| (None, self.vdm.receive()), |(at, m)| (Some(at), m));
                self.heard = heard;
                match m {
                    // Not before the desks have spoken: one may have locked.
                    Ok(Some(Message::Granted(number))) => granted.push(number),
                    Ok(Some(m)) => self.vdm_said(m),
                    Ok(None) => break,
                    // vdm is gone, or not one we understand.
                    Err(_) => {
                        self.close();
                        return self.leave_export();
                    }
                }
            }
            self.heard = None;
            // Desks next, each asked whatever poll said, since vdm was heard
            // after it: a lock before a yes, and before anything a program asks.
            let desks: Vec<RawFd> = self.clients.iter().filter(|(_, c)| c.desk).map(|(fd, _)| *fd).collect();
            self.early.desks(&desks);
            desks.into_iter().for_each(|fd| self.client_ready(fd, READ));
            for number in granted {
                self.granted(number);
                self.given_up_waiting();
            }
            for f in fds.iter().filter(|f| f.revents != 0) {
                // A lock was heard meanwhile: it comes first, in the next turn.
                if self.early.pressed().is_some() {
                    break;
                }
                self.client_ready(f.fd, f.revents);
                self.given_up_waiting();
            }
            self.set_up_said();
            self.given_up_waiting();
            self.end_try();
            self.given_up_waiting();
            self.end_export();
            if self.rules.late(now()) {
                self.close();
            }
            if let Some(e) = self.requests.late(now()) {
                self.given_up(e, Refusal::NoAnswer);
            }
            self.let_go_of_the_slow();
            // A few each time round: a flood of them must not keep a lock waiting.
            for (stream, _) in std::iter::from_fn(|| listener.accept().ok()).take(CLIENTS_A_TURN) {
                self.connected(stream);
            }
            self.tell_state();
        }
    }

    /// A disk that does not answer was waited for until something else was more
    /// pressing. What the file holds may not be known then, and will be read.
    fn given_up_waiting(&mut self) {
        if self.early.gave_up() {
            eprintln!("vergence-keys: the disk does not answer; closed");
            // A yes that came since is not from before the lock.
            self.heard = self.early.pressed();
            self.close();
            self.heard = None;
        }
    }

    /// Wipes the key, and draws the line for every yes before now. What waits
    /// for the person's yes is over, and so is a store being made.
    fn close(&mut self) {
        self.rules.close(self.heard.unwrap_or_else(now));
        if let Some(s) = self.store.take() {
            let most = self.last.filter(|(id, _)| *id == s.id()).map_or(0, |(_, counter)| counter);
            self.last = Some((s.id(), s.counter().max(most)));
        }
        self.older = false;
        self.jobs.clear();
        self.set_up = None;
        if let Some(e) = self.requests.close() {
            if self.done == Some(e.number) {
                self.done_all_the_same(e);
            } else {
                // What went wrong before says more.
                let known = self.refused.take_if(|(n, _)| *n == e.number);
                self.given_up(e, known.map_or(Refusal::Closed, |(_, why)| why));
            }
        }
        self.wipe_answers();
        self.stop_export(None, Refusal::Closed);
    }

    fn close_if(&mut self, close: bool) {
        if close {
            self.close();
        }
    }

    fn vdm_said(&mut self, m: Message) {
        match m {
            Message::Yes(y) => {
                if !self.rules.open() && self.rules.yes(y.began()) {
                    self.failed = None;
                    self.jobs.retain(|j| !matches!(j, Job::Open(_)));
                    self.start(Job::Open(y));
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
                self.say_closed();
            }
            Message::Looked { number, window } => self.looked(number, window),
            Message::Refused { number, why, wait } => {
                // The line's last word came before this one, and says why.
                self.set_up_said();
                self.refused(number, why, wait);
            }
            Message::Talk { number, line } => self.begin_set_up(number, line),
            // Its own words, or a line's.
            _ => {}
        }
    }

    /// Not while a try is going on: it holds what was typed, and the machine
    /// may sleep on this word.
    fn say_closed(&mut self) {
        if self.trying.is_none() {
            for _ in 0..std::mem::take(&mut self.owed) {
                let _ = self.vdm.send(&Message::Closed);
            }
        }
    }

    fn start(&mut self, job: Job) {
        self.jobs.push_back(job);
        self.start_next();
    }

    fn start_next(&mut self) {
        if self.trying.is_some() {
            return;
        }
        let Some(job) = self.jobs.pop_front() else { return };
        let (began, opens) = (job.began(), matches!(job, Job::Open(_)));
        let folder = self.folder.clone();
        let (tell, result) = channel();
        // A pipe: the filter refuses new sockets, pairs too.
        let started = io::pipe().and_then(|(ended, end)| {
            std::thread::Builder::new()
                .spawn(move || {
                    let _end = end;
                    let _ = tell.send(job.work(&folder));
                })
                .map(|_| ended)
        });
        match started {
            Ok(ended) => self.trying = Some(Try { began, opens, result, ended }),
            Err(e) => self.tried(began, opens, Some(Err(e.into()))),
        }
    }

    fn end_try(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(t) = &self.trying else { return };
        let (began, opens) = (t.began, t.opens);
        let result = match t.result.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Disconnected) => None,
            Err(TryRecvError::Empty) => return,
        };
        self.trying = None;
        self.tried(began, opens, result);
        self.say_closed();
        self.start_next();
    }

    /// What came of a job; None where its thread died.
    fn tried(&mut self, began: u64, opens: bool, result: Option<Result<Got, Error>>) {
        if !opens {
            self.set_up_tried(began, result);
            return self.look();
        }
        let opened = matches!(result, Some(Ok(_)));
        let keep = self.rules.tried(began, opened, now());
        match result {
            Some(Ok(Got::Store(mut store))) if keep => {
                store.set_waits(self.waits.clone());
                self.older = self.is_older(&store);
                self.store = Some(store);
            }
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
        self.look();
    }

    /// Nobody asked for an older one, and there it is.
    fn is_older(&self, store: &Store) -> bool {
        let older = self.last.is_some_and(|(id, counter)| id == store.id() && store.counter() < counter);
        if older {
            eprintln!("vergence-keys: the store is an older one than was open last");
        }
        older
    }

    /// Whether there is a store by now. The disk may not answer this either.
    fn look(&mut self) {
        let folder = self.folder.clone();
        if let Ok(there) = vergence_keys::look(&self.waits, move || Store::exists(&folder)) {
            self.there = there;
        }
    }

    fn state(&self) -> State {
        if self.store.is_some() && self.rules.usable() {
            return State::Open;
        }
        if self.store.is_none() && !self.there {
            return State::None;
        }
        self.failed.unwrap_or(State::Closed)
    }
}
