//! vdm's side of the saved passwords' services: one per person logged in at
//! the machine, started when the session is open and gone when it is over.
//!
//! Nothing here waits on a service, and nothing that goes wrong here reaches a
//! login or an unlock: the store stays closed, and it is said in the log.

use super::{ACCOUNT_KEY, Channel, Message, Purpose, Refusal, Shown, Yes, channel, socket};
use crate::proto::{self, FromVdm, ShownKey, ToVdm};
use crate::secret::Secret;
use crate::{paths, sys};
use std::collections::HashMap;
use std::ffi::c_int;
use std::io::{self, Error, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn dup2(from: c_int, to: c_int) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    fn setsid() -> c_int;
    fn setrlimit(resource: c_int, rlim: *const [u64; 2]) -> c_int;
}
const F_DUPFD_CLOEXEC: c_int = if cfg!(target_os = "linux") { 1030 } else { 17 };
const RLIMIT_MEMLOCK: c_int = if cfg!(target_os = "linux") { 8 } else { 6 };
/// The hardening's working memory (at most 1 GiB) stays out of swap.
const MEMLOCK: u64 = 2 << 30;

/// How long one asked to end has, before it is made to.
const TO_END: Duration = Duration::from_secs(2);
/// Before sleep, for all of them together.
const TO_CLOSE: Duration = Duration::from_secs(1);

/// The most messages heard from one at a time: it has little to say, and one
/// that never stops talking must not keep vdm listening.
const TO_HEAR: usize = 8;

pub const PROGRAM: &str = "vergence-keys";

pub struct Person {
    pub uid: u32,
    pub gid: u32,
    pub name: String,
    pub home: String,
}

/// vdm's end and the service's.
pub type Pair = (Channel, Channel);

struct Alive {
    pid: c_int,
    /// None once it is to end: that alone makes it wipe and exit.
    channel: Option<Channel>,
    started: Instant,
    kill_at: Option<Instant>,
    /// vdm wanted it to end. Otherwise it failed, and the next start waits.
    asked: bool,
    /// How many times it was told to close and has not said it did.
    owed: u32,
    /// The display servers it was told of.
    desks: Vec<u32>,
    /// What it wants of vdm, not looked at yet.
    said: Vec<Message>,
}

struct Run {
    person: Person,
    wanted: bool,
    /// Kept while the session lasts, so its address stays when a service is replaced.
    listener: UnixListener,
    /// A login's channel, what was typed perhaps already in it.
    pair: Option<Pair>,
    alive: Option<Alive>,
    next: Instant,
    /// Ends soon after a start, in a row.
    quick: u32,
}

pub struct Services {
    program: Option<PathBuf>,
    log: fn(&str),
    runs: HashMap<u32, Run>,
}

impl Alive {
    fn end(&mut self) {
        self.channel = None;
        self.kill_at.get_or_insert(Instant::now() + TO_END);
    }

    fn end_asked(&mut self) {
        self.asked = true;
        self.end();
    }

    /// What it said since, without waiting.
    fn hear(&mut self) {
        for _ in 0..TO_HEAR {
            let Some(c) = &self.channel else { return };
            match c.receive() {
                Ok(Some(Message::Closed)) => self.owed = self.owed.saturating_sub(1),
                Ok(Some(m @ (Message::Look { .. } | Message::Want(_) | Message::Drop(_)))) => self.said.push(m),
                Ok(Some(_)) => {}
                Ok(None) => return,
                Err(_) => return self.end(),
            }
        }
        self.end();
        self.kill();
    }

    fn kill(&self) {
        // SAFETY: our own child, not reaped yet, so the number is still its.
        unsafe { kill(self.pid, 9) };
    }
}

impl Services {
    /// program: where vergence-keys is installed.
    pub fn new(program: Option<PathBuf>, log: fn(&str)) -> Services {
        Services { program, log, runs: HashMap::new() }
    }

    fn installed(&self) -> Option<&Path> {
        self.program.as_deref().filter(|p| p.is_file())
    }

    /// For a login about to be checked: the channel its worker writes to on a
    /// yes, before there is a service to read it.
    pub fn for_login(&self, uid: u32) -> Option<Pair> {
        self.installed()?;
        self.account_key(uid);
        channel().map_err(|e| (self.log)(&format!("saved passwords: no channel: {e}"))).ok()
    }

    fn account_key(&self, uid: u32) {
        if let Err(e) = make_account_key(&account_keys(), uid) {
            (self.log)(&format!("saved passwords: the machine's key for uid {uid}: {e}"));
        }
    }

    /// This person has a session at the machine. pair: from their login.
    pub fn start(&mut self, person: Person, pair: Option<Pair>) {
        if self.installed().is_none() {
            return;
        }
        let uid = person.uid;
        self.account_key(uid);
        if let Some(r) = self.runs.get_mut(&uid) {
            // Another login: a service of its own, once the last one is gone.
            if pair.is_some() || !r.wanted {
                r.alive.iter_mut().for_each(Alive::end_asked);
                (r.pair, r.quick, r.next) = (pair, 0, Instant::now());
            }
            r.wanted = true;
        } else {
            match listen(uid, person.gid) {
                Ok(listener) => {
                    let run = Run { person, wanted: true, listener, pair, alive: None, next: Instant::now(), quick: 0 };
                    self.runs.insert(uid, run);
                }
                Err(e) => (self.log)(&format!("saved passwords for {}: {}: {e}", person.name, socket(uid).display())),
            }
        }
        self.tick();
    }

    /// Whose sessions there are: the others' services end.
    pub fn keep(&mut self, uids: &[u32]) {
        for (_, r) in self.runs.iter_mut().filter(|(u, r)| r.wanted && !uids.contains(u)) {
            r.wanted = false;
            r.pair = None;
            r.alive.iter_mut().for_each(Alive::end_asked);
        }
    }

    /// Starts, and ends what does not end by itself. Often, and never long.
    pub fn tick(&mut self) {
        let now = Instant::now();
        let (program, log) = (self.program.clone(), self.log);
        for (uid, r) in &mut self.runs {
            match &mut r.alive {
                Some(a) => {
                    if a.kill_at.is_some_and(|t| now >= t) {
                        a.kill();
                    }
                    a.hear();
                }
                None if r.wanted && now >= r.next => {
                    let started = program.as_deref().map(|p| launch(p, r));
                    match started {
                        Some(Ok(a)) => r.alive = Some(a),
                        Some(Err(e)) => {
                            log(&format!("saved passwords for {}: could not start: {e}", r.person.name));
                            r.next = now + Duration::from_secs(60);
                        }
                        None => r.next = now + Duration::from_secs(60),
                    }
                }
                None if !r.wanted => {
                    let _ = std::fs::remove_file(socket(*uid));
                }
                None => {}
            }
        }
        self.runs.retain(|_, r| r.wanted || r.alive.is_some());
    }

    /// Something is to be done soon.
    pub fn busy(&self) -> bool {
        self.runs.values().any(|r| r.alive.as_ref().is_some_and(|a| a.kill_at.is_some()))
    }

    /// A child of vdm's ended: whether it was one of these.
    pub fn ended(&mut self, pid: c_int, status: c_int) -> bool {
        let Some(r) = self.runs.values_mut().find(|r| r.alive.as_ref().is_some_and(|a| a.pid == pid)) else {
            return false;
        };
        let Some(a) = r.alive.take() else { return false };
        if r.wanted && !a.asked {
            r.quick = if a.started.elapsed() < Duration::from_secs(30) { r.quick + 1 } else { 0 };
            let pause = 1u64 << r.quick.min(8);
            r.next = Instant::now() + Duration::from_secs(pause);
            (self.log)(&format!(
                "saved passwords for {}: the service ended (status {status:#x}); started again, closed, in {pause} s",
                r.person.name
            ));
        }
        // Another that waited for this one to be gone, or nothing left of it.
        self.tick();
        true
    }

    /// The registered display servers of each person, by process; is_server
    /// is asked of the new ones.
    pub fn desks(&mut self, now: &HashMap<u32, Vec<u32>>, is_server: impl Fn(u32) -> bool) {
        for (uid, r) in &mut self.runs {
            let Some(a) = &mut r.alive else { continue };
            let Some(c) = &a.channel else { continue };
            let there: &[u32] = now.get(uid).map_or(&[], |v| v);
            let gone = a.desks.iter().filter(|p| !there.contains(p)).map(|p| (*p, false));
            let new = there.iter().filter(|p| !a.desks.contains(p) && is_server(**p)).map(|p| (*p, true));
            let mut sent = true;
            let changes: Vec<(u32, bool)> = gone.chain(new).collect();
            for (p, here) in changes {
                sent &= c.send(&if here { Message::Desk(p) } else { Message::DeskGone(p) }).is_ok();
                a.desks.retain(|d| *d != p);
                if here {
                    a.desks.push(p);
                }
            }
            // One that does not read what it is told (its owner stopped it)
            // cannot be relied on to close: another takes its place.
            if !sent {
                a.end();
            }
        }
    }

    /// vdm's end of a person's channel, for a check to write to on a yes.
    pub fn hand(&self, uid: u32) -> Option<&Channel> {
        self.runs.get(&uid)?.alive.as_ref()?.channel.as_ref()
    }

    /// The person's service, by its process.
    pub fn process(&self, uid: u32) -> Option<c_int> {
        self.runs.get(&uid)?.alive.as_ref().map(|a| a.pid)
    }

    /// The channels, to wait for a word on.
    pub fn channels(&self) -> impl Iterator<Item = c_int> {
        self.runs.values().filter_map(|r| Some(r.alive.as_ref()?.channel.as_ref()?.as_raw_fd()))
    }

    /// What the services asked since the last time: whose, and which process.
    pub fn said(&mut self) -> Vec<(u32, c_int, Message)> {
        let of = |(uid, r): (&u32, &mut Run)| {
            let (uid, a) = (*uid, r.alive.as_mut()?);
            let pid = a.pid;
            Some(std::mem::take(&mut a.said).into_iter().map(move |m| (uid, pid, m)))
        };
        self.runs.iter_mut().filter_map(of).flatten().collect()
    }

    /// Before sleep, first: every store is told to close. What a login typed
    /// and no service has read yet goes too.
    pub fn close(&mut self) {
        for r in self.runs.values_mut() {
            r.pair = None;
            let Some(a) = &mut r.alive else { continue };
            match &a.channel {
                Some(c) if c.send(&Message::Close).is_ok() => a.owed += 1,
                // Ending already, or not reading: not left to do it in its own time.
                _ => {
                    a.end();
                    a.kill();
                }
            }
        }
    }

    /// Before sleep, last: those that did not say they closed are ended, so
    /// that no key is in memory while the machine sleeps.
    pub fn closed(&mut self) {
        let until = Instant::now() + TO_CLOSE;
        for r in self.runs.values_mut() {
            let Some(a) = &mut r.alive else { continue };
            loop {
                a.hear();
                if a.channel.is_none() {
                    a.kill();
                    break;
                }
                if a.owed == 0 {
                    break;
                }
                if Instant::now() >= until {
                    (self.log)(&format!("saved passwords for {}: did not close; ended", r.person.name));
                    a.end();
                    a.kill();
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Every descriptor held here, for a forked child to close: one that
    /// kept an end would keep a service alive.
    pub fn fds(&self) -> Vec<c_int> {
        self.runs
            .values()
            .flat_map(|r| {
                let pair = r.pair.iter().flat_map(|(a, b)| [a.as_raw_fd(), b.as_raw_fd()]);
                let alive = r.alive.iter().filter_map(|a| a.channel.as_ref()).map(|c| c.as_raw_fd());
                pair.chain(alive).chain([r.listener.as_raw_fd()]).collect::<Vec<_>>()
            })
            .collect()
    }

    /// vdm stops: the services and their sockets go before it.
    pub fn stop(&self) {
        for (uid, r) in &self.runs {
            r.alive.iter().for_each(Alive::kill);
            let _ = std::fs::remove_file(socket(*uid));
        }
    }
}

/// The person's socket, listening: in root's folder, open to its person alone.
fn listen(uid: u32, gid: u32) -> io::Result<UnixListener> {
    let path = socket(uid);
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o755).create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))?;
    }
    // One an earlier vdm left; only root writes in that folder.
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let l = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    std::os::unix::fs::chown(&path, Some(uid), Some(gid))?;
    l.set_nonblocking(true)?;
    Ok(l)
}

fn launch(program: &Path, r: &mut Run) -> io::Result<Alive> {
    let (ours, theirs) = match r.pair.take() {
        Some(p) => p,
        None => channel()?,
    };
    let p = &r.person;
    let groups = sys::groups_of(&p.name, p.gid);
    let (l, c, uid, gid) = (r.listener.as_raw_fd(), theirs.as_raw_fd(), p.uid, p.gid);
    let mut command = std::process::Command::new(program);
    command
        .env_clear()
        .env("HOME", &p.home)
        .current_dir("/")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    // SAFETY: between fork and exec only system calls, on what was made before.
    unsafe {
        command.pre_exec(move || {
            if setsid() < 0 {
                return Err(Error::last_os_error());
            }
            // Out of the way first, so that neither lands on the other.
            let (l, c) = (fcntl(l, F_DUPFD_CLOEXEC, 10), fcntl(c, F_DUPFD_CLOEXEC, 10));
            if l < 0 || c < 0 || dup2(l, super::LISTENER_FD) < 0 || dup2(c, super::CHANNEL_FD) < 0 {
                return Err(Error::last_os_error());
            }
            setrlimit(RLIMIT_MEMLOCK, &[MEMLOCK, MEMLOCK]);
            // The first to go when memory runs out: it holds only what can be opened again.
            #[cfg(target_os = "linux")]
            let _ = std::fs::write("/proc/self/oom_score_adj", "800");
            sys::drop_to(uid, gid, &groups)
        });
    }
    // Reaped by vdm's loop, never by the Child.
    let child = std::mem::ManuallyDrop::new(command.spawn()?);
    Ok(Alive {
        pid: child.id() as c_int,
        channel: Some(ours),
        started: Instant::now(),
        kill_at: None,
        asked: false,
        owed: 0,
        desks: Vec::new(),
        said: Vec::new(),
    })
}

fn account_keys() -> PathBuf {
    Path::new(paths::STATE_DIR).join("keys")
}

/// The machine's half of what opens a store, made once. A damaged one is set
/// aside, never deleted, and another is made: the store is as one from another
/// machine then, and the recovery key opens it, which needs a key here to make
/// it this one's again.
fn make_account_key(dir: &Path, uid: u32) -> io::Result<()> {
    let path = dir.join(uid.to_string());
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && m.len() == ACCOUNT_KEY as u64 => {
            // Whole, but not kept as it is to be: still the one the store needs.
            if m.mode() & 0o077 != 0 {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            }
            return Ok(());
        }
        Ok(_) => {
            let free = |n: &u32| std::fs::symlink_metadata(dir.join(format!("{uid}.damaged-{n}"))).is_err();
            let n = (1..100).find(free).ok_or_else(|| Error::other("the file is damaged, and so were many before"))?;
            std::fs::rename(&path, dir.join(format!("{uid}.damaged-{n}")))?;
            eprintln!("vdm: the machine's key for {uid} was damaged; it is set aside, and another is made");
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let mut key = sys::LockedPage::new().ok_or_else(|| Error::other("no memory"))?;
    let key = &mut key.bytes_mut()[..ACCOUNT_KEY];
    std::fs::File::open("/dev/urandom")?.read_exact(key)?;
    let beside = dir.join(format!("{uid}.new"));
    let _ = std::fs::remove_file(&beside);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&beside)?;
    f.write_all(key)?;
    f.sync_all()?;
    // A link, not a rename: it fails where a file is there after all.
    let made = std::fs::hard_link(&beside, &path);
    let _ = std::fs::remove_file(&beside);
    made?;
    std::fs::File::open(dir)?.sync_all()?;
    // The folder itself may be new.
    dir.parent().map_or(Ok(()), |p| std::fs::File::open(p)?.sync_all())
}

fn read_account_key(dir: &Path, uid: u32, to: &mut [u8]) -> io::Result<()> {
    let mut f = std::fs::File::open(dir.join(uid.to_string()))?;
    let m = f.metadata()?;
    if !m.is_file() || m.len() != ACCOUNT_KEY as u64 || m.mode() & 0o077 != 0 {
        return Err(Error::other("the machine's key is damaged"));
    }
    f.read_exact(to)
}

/// In a check's own process, after PAM's yes: what was typed, with the
/// machine's key, to the person's service. Whether it was sent.
pub fn deliver(channel: &Channel, uid: u32, typed: Option<Yes>, changed: bool) -> io::Result<bool> {
    let Some(mut yes) = typed.filter(|y| y.answers().next().is_some()) else { return Ok(false) };
    if changed {
        yes.set_changed();
    }
    read_account_key(&account_keys(), uid, yes.account_mut())?;
    channel.send(&Message::Yes(yes))?;
    Ok(true)
}

/// How long making a store may take, from the yes on: the key is written down
/// meanwhile.
pub const SET_UP_LIMIT: Duration = Duration::from_secs(30 * 60);
/// And one page of it. The server gives up a little sooner.
const PAGE_LIMIT: Duration = Duration::from_secs(proto::PAGE_SECONDS + 30);
/// How long the service may work at one thing: hardening, twice, on a slow
/// machine. Long, since what is given up here may still be done there; the
/// server waits 150 seconds for the next page.
const WORK_LIMIT: Duration = Duration::from_secs(140);
/// How often the login password may be mistyped after it was right for PAM.
const TRIES: usize = 5;

/// A page of the prompt, and what the person typed there. None: they gave
/// up, or the service has (the store was closed: the screen locked).
fn ask(server: &mut UnixStream, line: &Channel, page: &FromVdm) -> Option<Secret> {
    proto::send_from_vdm(server, page).ok()?;
    let both = [Some(server.as_raw_fd()), Some(line.as_raw_fd())];
    let ready = vergence_protocol::sock::poll_readable(&both, Some(PAGE_LIMIT)).ok()?;
    // The service has nothing to say now, so it is the end of it.
    if ready[1] || !ready[0] {
        return None;
    }
    match proto::read_to_vdm(server) {
        Ok(ToVdm::Answer(s)) => Some(s),
        _ => None,
    }
}

/// In a check's own process, after PAM's yes: a store made, or opened with the
/// new login password from now on, in the prompt and in vdm's words. The
/// service does it at the other end of the line; the window has no part in it.
///
/// PAM may have asked for a PIN, a code or a touch. So the login password is
/// asked for by name, and used only if it is one of the hidden answers PAM took:
/// nothing else becomes what the store opens with.
pub fn set_up(server: &mut UnixStream, line: &Channel, uid: u32, typed: Option<Yes>, purpose: Purpose) -> bool {
    match try_set_up(server, line, uid, typed, purpose) {
        Ok(()) => true,
        Err(why) => {
            let _ = line.send(&Message::Failed(why));
            false
        }
    }
}

fn try_set_up(
    server: &mut UnixStream,
    line: &Channel,
    uid: u32,
    typed: Option<Yes>,
    purpose: Purpose,
) -> Result<(), Refusal> {
    let mut first = typed.filter(|y| y.answers().next().is_some()).ok_or(Refusal::NoPassword)?;
    let _ = server.set_read_timeout(Some(Duration::from_secs(10)));
    let mut ask = |title: &str, words: &str, label: &str, key: Option<ShownKey>, echo| {
        let page =
            FromVdm::Page { title: title.into(), words: words.into(), label: label.into(), echo, empty: false, key };
        ask(server, line, &page).ok_or(Refusal::Declined)
    };
    let title = match purpose {
        Purpose::Change => "Your new login password, once more",
        _ => "Your login password, once more",
    };
    // For the password by name, where the service may still want it.
    let mut typed = None;
    if purpose.tries_first() {
        // An older version or a backup mostly opens with one of these, and nothing else is
        // asked. Where it does not, the service wants the password by name.
        read_account_key(&account_keys(), uid, first.account_mut()).map_err(|_| Refusal::Trouble)?;
        let all = Message::Yes(first);
        line.send(&all).map_err(|_| Refusal::Closed)?;
        let Message::Yes(back) = all else { return Err(Refusal::Trouble) };
        typed = Some(back);
    } else {
        // Named, it is all that is needed; the rest is wiped here.
        let yes = login_password(&mut ask, title, &first, uid)?;
        drop(first);
        line.send(&Message::Yes(yes)).map_err(|_| Refusal::Closed)?;
    }
    let mut again = false;
    // The recovery key, while it is to be typed back.
    let mut paper: Option<Shown> = None;
    loop {
        match line.wait(WORK_LIMIT) {
            Ok(Some(Message::Made)) => return Ok(()),
            Ok(Some(Message::Failed(why))) => return Err(why),
            Ok(Some(Message::Name)) if purpose.tries_first() => {
                let yes = login_password(&mut ask, title, &typed.take().ok_or(Refusal::Trouble)?, uid)?;
                line.send(&Message::Yes(yes)).map_err(|_| Refusal::Closed)?;
                continue;
            }
            Ok(Some(Message::Old)) => {}
            Ok(Some(Message::Paper(key))) => (paper, again) = (Some(key), false),
            Ok(Some(Message::Again)) => again = true,
            Ok(_) => return Err(Refusal::Trouble),
            Err(_) => return Err(Refusal::Closed),
        }
        let said = if let Some(key) = &paper {
            let words = if again {
                "What you typed is not this key. Compare what you wrote down with it, letter by letter. Next, you type it again."
            } else {
                "Keep it on paper, away from this computer. It opens your passwords without your login password. It is \
                 shown only now, and nobody can find it for you later. Next, you type it once, so a slip of the pen \
                 shows now."
            };
            let key = ShownKey::new(key.0.as_bytes()).ok_or(Refusal::Trouble)?;
            ask("Write down your recovery key", words, "", Some(key), false)?;
            let words = "From the paper. Small letters will do, and the dashes can be left out.";
            // Seen as it is typed: thirty characters, and the paper beside them.
            ask("Type your recovery key", words, "Recovery key", None, true)?
        } else if purpose != Purpose::Change {
            let words = match (again, purpose) {
                (true, _) => "That does not open them. Compare it with the paper, letter by letter.",
                (_, Purpose::Back) => {
                    "That copy is from before your keys were changed. The recovery key you had then opens it. Small \
                     letters will do, and the dashes can be left out."
                }
                (_, Purpose::Restore | Purpose::AddMissing) => {
                    "The one you had when the backup was made. Small letters will do, and the dashes can be left out."
                }
                _ => "From the paper you wrote it on. Small letters will do, and the dashes can be left out.",
            };
            ask("Your recovery key", words, "Recovery key", None, true)?
        } else {
            let words = if again {
                "That opens nothing. Type the login password you had before, or your recovery key."
            } else {
                "Your passwords still open with that one. If you no longer know it, type your recovery key here."
            };
            ask("Your old login password", words, "Old password, or recovery key", None, false)?
        };
        line.send(&Message::Typed(Shown(said))).map_err(|_| Refusal::Closed)?;
    }
}

/// The login password asked for by name, and with it the machine's key. Only
/// one of the hidden answers PAM took will do.
fn login_password(
    ask: &mut impl FnMut(&str, &str, &str, Option<ShownKey>, bool) -> Result<Secret, Refusal>,
    title: &str,
    typed: &Yes,
    uid: u32,
) -> Result<Yes, Refusal> {
    let mut yes = Yes::new(typed.began()).ok_or(Refusal::Trouble)?;
    read_account_key(&account_keys(), uid, yes.account_mut()).map_err(|_| Refusal::Trouble)?;
    let mut words = "Your saved passwords open with it from now on. The password itself: a PIN, or a code from a phone, would not \
                     open them again.";
    for _ in 0..TRIES {
        let again = ask(title, words, "Login password", None, false)?;
        if typed.answers().any(|a| a == again.as_bytes()) {
            yes.push(again.as_bytes());
            return Ok(yes);
        }
        words = "That is not the login password you gave before. Type that one.";
    }
    Err(Refusal::Declined)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alive(channel: Channel) -> (Alive, std::process::Child) {
        let child = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let a = Alive {
            pid: child.id() as c_int,
            channel: Some(channel),
            started: Instant::now(),
            kill_at: None,
            asked: false,
            owed: 2,
            desks: Vec::new(),
            said: Vec::new(),
        };
        (a, child)
    }

    #[test]
    fn one_that_never_stops_talking_is_ended() {
        use std::os::unix::process::ExitStatusExt;
        let (ours, theirs) = channel().unwrap();
        let (mut a, mut child) = alive(ours);
        // What it has to say is heard, and it lives.
        for m in [Message::Ready, Message::Closed] {
            theirs.send(&m).unwrap();
        }
        a.hear();
        assert!(a.owed == 1 && a.channel.is_some() && child.try_wait().unwrap().is_none());
        while theirs.send(&Message::Ready).is_ok() {}
        a.hear();
        assert!(a.channel.is_none() && !a.asked);
        assert_eq!(child.wait().unwrap().signal(), Some(9));
    }

    #[test]
    fn the_machine_s_key_is_made_once() {
        let dir = std::env::temp_dir().join(format!("vdm-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        make_account_key(&dir, 1000).unwrap();
        let read = |to: &mut [u8; 32]| read_account_key(&dir, 1000, to);
        let (mut a, mut b) = ([0; 32], [0; 32]);
        read(&mut a).unwrap();
        make_account_key(&dir, 1000).unwrap();
        read(&mut b).unwrap();
        assert!(a == b && a != [0; 32]);
        assert_eq!(std::fs::metadata(dir.join("1000")).unwrap().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing left beside it");
        // Whole, and open to others: closed to them, and the same key.
        std::fs::set_permissions(dir.join("1000"), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read(&mut b).is_err());
        make_account_key(&dir, 1000).unwrap();
        read(&mut b).unwrap();
        assert_eq!(a, b);
        // Damaged: kept beside, each time, and another is made.
        for (n, bad) in [(1, "short"), (2, "short again")] {
            std::fs::write(dir.join("1000"), bad).unwrap();
            assert!(read(&mut b).is_err());
            make_account_key(&dir, 1000).unwrap();
            read(&mut b).unwrap();
            assert_ne!(a, b);
            assert_eq!(std::fs::read(dir.join(format!("1000.damaged-{n}"))).unwrap(), bad.as_bytes());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
