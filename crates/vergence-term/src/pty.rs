// The shell's pseudo-terminal. In a Vergence session the shells are held by
// the keeper (vergence-term-keeper), so they outlive this program: a restart
// of the display server ends the terminal but not what runs in its tabs, and
// the terminal attaches to them again when it comes back. The keeper hands
// over a copy of each pty's master, so typing, the window size and the
// terminal's modes work on it as on a pty of the terminal's own; the output
// comes through the keeper. A terminal started to be measured, a program run
// with -e, a terminal on another desktop and a keeper that can't be reached
// keep a pty of the terminal's own (opened by the same code, in the keeper's
// crate).

use std::{
    collections::VecDeque,
    fs::File,
    io::{Read, Write},
    os::fd::AsRawFd,
    os::unix::net::UnixStream,
    process::Child,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
use std::os::fd::{FromRawFd, OwnedFd};

use vergence_term_keeper as keeper;

unsafe extern "C" {
    #[cfg(test)]
    fn signal(signum: i32, handler: usize) -> usize;
    fn tcgetpgrp(fd: i32) -> i32;
    fn tcgetattr(fd: i32, termios: *mut u8) -> i32;
    #[cfg(target_os = "linux")]
    fn tcflush(fd: i32, queue: i32) -> i32;
    fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
}

/// struct termios's c_lflag (after c_iflag, c_oflag and c_cflag, each a
/// 32-bit tcflag_t on Linux and FreeBSD) and its ECHO bit (8 on both);
/// ICANON's differs: 2 on Linux's common layout, 0x100 on FreeBSD and on
/// Linux's powerpc (alpha too, which Rust does not build for). Any other system (macOS's tcflag_t is 64 bits)
/// must be added here, read from its headers: a wrong bit would read every
/// password prompt as none (found in a security review).
const LFLAG_AT: usize = 12;
const ECHO: u32 = 0o10;
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const ICANON: u32 = 0o2;
#[cfg(any(target_os = "freebsd", all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const ICANON: u32 = 0x100;
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
compile_error!("vergence-term: struct termios's layout is not known for this system (pty.rs)");

/// c_lflag's ISIG bit (keys are signals), where the control characters start in
/// the struct (c_cc; Linux's common layout has c_line before it, its powerpc
/// after), and the interrupt, quit and suspend keys' places in them.
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const ISIG: u32 = 0o1;
#[cfg(any(target_os = "freebsd", all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const ISIG: u32 = 0x80;
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const CC_AT: usize = 17;
#[cfg(any(target_os = "freebsd", all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const CC_AT: usize = 16;
/// Each with the signal it sends.
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const SIGNAL_KEYS: [(usize, i32); 3] = [(0, 2), (1, 3), (10, 20)];
#[cfg(all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64")))]
const SIGNAL_KEYS: [(usize, i32); 3] = [(0, 2), (1, 3), (12, 20)];
#[cfg(target_os = "freebsd")]
const SIGNAL_KEYS: [(usize, i32); 3] = [(8, 2), (9, 3), (10, 18)];

/// c_lflag's NOFLSH bit: the keys that are signals drop no typing.
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const NOFLSH: u32 = 0x80;
#[cfg(any(target_os = "freebsd", all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const NOFLSH: u32 = 0x8000_0000;

/// ioctl on a pty's master: the signal goes to its foreground programs.
#[cfg(target_os = "freebsd")]
const TIOCSIG: std::ffi::c_ulong = 0x2004_745f;
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const TIOCSIG: std::ffi::c_ulong = 0x4004_5436;
#[cfg(all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64")))]
const TIOCSIG: std::ffi::c_ulong = 0x8004_5436;
/// The most that waits for a program that is not reading; a write that would go
/// past it is refused whole. A paste is refused sooner (several of the largest
/// fit), so that keys and the terminal's own answers have room behind it.
const MOST_WAITING: usize = 64 * 1024 * 1024;
const MOST_PASTED: usize = 48 * 1024 * 1024;

/// Waiting longer than this, what was typed is held up by the program, not on its way.
const HELD_UP_AFTER: Duration = Duration::from_millis(250);

/// What is typed into the pty, written by a thread of its own: once the system
/// holds all it takes that the program has not read (about 12 KB of short lines
/// on Linux), a write waits until it reads, and the window's thread (every
/// window's) must not. The thread starts with the first thing typed, and sleeps
/// while there is nothing to write or no room for it. It waits for room before it writes, never in the write, so that it can
/// be told to stop: a thread asleep in a write keeps the pty open for as long as
/// the program reads nothing. (The pty can't be made not to wait: that would be
/// so for the keeper's copy too.)
#[derive(Clone)]
pub struct Typing(Arc<TypingShared>);

struct TypingShared {
    queue: Mutex<Queue>,
    more: Condvar,
}

#[derive(Default)]
struct Queue {
    bytes: VecDeque<u8>,
    /// When what waits began to.
    since: Option<Instant>,
    /// When the system took the first of what the program may not have read yet.
    taken_since: Option<Instant>,
    /// Wakes the thread while it waits for room; None until it is started.
    wake: Option<UnixStream>,
    /// The terminal let the pty go: the thread ends once all is written.
    closed: bool,
}

/// The most written at once: what a pty said to have room takes without
/// waiting. Linux gives a write this small a buffer of its own while it is under
/// its limit. FreeBSD promises one byte, and a wait for each makes a large paste
/// slow there.
const PIECE: usize = if cfg!(target_os = "linux") { 256 } else { 1 };

/// More than this waiting is a paste, not keys on their way. Well under the
/// 4 KB the system takes before it stops looking at keys.
const A_PASTE: usize = 1024;

/// The largest empty queue kept: a larger one was a paste's.
const QUEUE_KEPT: usize = 64 * 1024;

impl Queue {
    fn held_up(&self) -> bool {
        self.since.is_some_and(|t| t.elapsed() > HELD_UP_AFTER)
    }

    /// Nothing waits any more, and a paste's memory is given back.
    fn clear(&mut self) {
        self.bytes.clear();
        self.since = None;
        if self.bytes.capacity() > QUEUE_KEPT {
            self.bytes = VecDeque::new();
        }
    }

    /// Wakes the thread from its wait for room, to look at the queue again.
    fn wake(&self) {
        if let Some(mut w) = self.wake.as_ref() {
            // Full: it is woken already.
            let _ = w.write(&[0]);
        }
    }
}

/// What the writing thread's wait ended with.
enum Ready {
    Room,
    /// Nothing holds the program's side any more.
    Gone,
    Woken,
}

/// Waits until pty `master` has room for a piece, or a byte comes on `wake`.
fn wait_for_room(master: &File, mut wake: &UnixStream) -> Ready {
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, count: std::ffi::c_ulong, timeout_ms: i32) -> i32;
    }
    // The same on Linux and FreeBSD.
    const POLLIN: i16 = 0x1;
    const POLLOUT: i16 = 0x4;
    let mut fds = [
        PollFd { fd: master.as_raw_fd(), events: POLLOUT, revents: 0 },
        PollFd { fd: wake.as_raw_fd(), events: POLLIN, revents: 0 },
    ];
    // SAFETY: two descriptors that outlive the call, in an array of two.
    if unsafe { poll(fds.as_mut_ptr(), 2, -1) } < 0 {
        return match std::io::Error::last_os_error().kind() {
            std::io::ErrorKind::Interrupted => Ready::Woken,
            _ => Ready::Gone,
        };
    }
    if fds[1].revents != 0 {
        let mut seen = [0u8; 64];
        let _ = wake.read(&mut seen);
        return Ready::Woken;
    }
    if fds[0].revents == POLLOUT { Ready::Room } else { Ready::Gone }
}

impl TypingShared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes what comes until the pty is let go.
    fn run(&self, master: File, wake: UnixStream) {
        loop {
            {
                let mut q = self.queue();
                while q.bytes.is_empty() {
                    q.clear();
                    if q.closed {
                        return;
                    }
                    q = self.more.wait(q).unwrap_or_else(|e| e.into_inner());
                }
            }
            let ready = wait_for_room(&master, &wake);
            // The queue is held for the write, which does not wait: what is
            // cleared from it is never on its way to the program.
            let mut q = self.queue();
            match ready {
                Ready::Woken => {}
                Ready::Gone => q.clear(),
                Ready::Room => {
                    if unread(master.as_raw_fd()) == 0 {
                        q.taken_since = Some(Instant::now());
                    }
                    let front = q.bytes.as_slices().0;
                    match (&master).write(&front[..front.len().min(PIECE)]) {
                        Ok(n) => drop(q.bytes.drain(..n)),
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => q.clear(),
                    }
                }
            }
        }
    }
}

impl Typing {
    fn new() -> Typing {
        Typing(Arc::new(TypingShared { queue: Mutex::default(), more: Condvar::new() }))
    }

    /// Whether the text was taken: not if more than `most` would wait.
    fn write(&self, master: &File, bytes: &[u8], most: usize) -> bool {
        let mut q = self.0.queue();
        if q.closed || q.bytes.len() + bytes.len() > most {
            return false;
        }
        if bytes.is_empty() {
            return true;
        }
        if q.wake.is_none() {
            match self.start(master) {
                Ok(wake) => q.wake = Some(wake),
                Err(_) => {
                    // No thread to be had: written from here, waiting if it must.
                    drop(q);
                    return (&*master).write_all(bytes).is_ok();
                }
            }
        }
        q.bytes.extend(bytes);
        q.since.get_or_insert_with(Instant::now);
        self.0.more.notify_all();
        true
    }

    /// Starts the writing thread; what wakes it.
    fn start(&self, master: &File) -> std::io::Result<UnixStream> {
        let (ours, its) = UnixStream::pair()?;
        ours.set_nonblocking(true)?;
        its.set_nonblocking(true)?;
        let (shared, copy) = (self.0.clone(), master.try_clone()?);
        std::thread::Builder::new().name("typing".into()).spawn(move || shared.run(copy, its))?;
        Ok(ours)
    }

    /// No more is typed. With `drop_waiting` (the program is being ended) what
    /// waits is dropped, and if any did, what the system holds before it.
    fn end(&self, master: i32, drop_waiting: bool) {
        let mut q = self.0.queue();
        q.closed = true;
        if drop_waiting && !q.bytes.is_empty() {
            q.clear();
            drop_unread(master);
            q.wake();
        }
        self.0.more.notify_all();
    }
}

/// Writes into the pty after what waits already, from another thread.
pub struct Replies {
    typing: Typing,
    master: File,
}

impl Replies {
    pub fn write(&self, bytes: &[u8]) {
        self.typing.write(&self.master, bytes, MOST_WAITING);
    }
}

/// Shells go to the keeper (main.rs sets it: a Vergence session, on the
/// native road, not a terminal started to be measured).
static USE_KEEPER: AtomicBool = AtomicBool::new(false);
/// The program is ending because the display server went away: the shells
/// its windows held stay with the keeper (see `Drop`).
static LEAVING: AtomicBool = AtomicBool::new(false);
/// Hang-ups on their way to the keeper (see `Drop`).
static PENDING: AtomicUsize = AtomicUsize::new(0);
/// How long a closed tab's hang-up waits before it is sent.
const HANG_UP_AFTER: Duration = Duration::from_millis(500);

pub fn use_keeper(on: bool) {
    USE_KEEPER.store(on, Ordering::SeqCst);
}

/// Whether this is a session with a keeper: the launcher said who it is.
pub fn keeper_possible() -> bool {
    keeper::session_pid().is_some()
}

pub fn keeper_in_use() -> bool {
    USE_KEEPER.load(Ordering::SeqCst)
}

/// The display server is gone and the program ends: the shells stay with the keeper.
pub fn leaving() {
    LEAVING.store(true, Ordering::SeqCst);
}

/// The program ends by itself (its last window closed): the closed tabs'
/// hang-ups are sent before it goes (at most two seconds).
pub fn finish_hang_ups() {
    for _ in 0..40 {
        if PENDING.load(Ordering::SeqCst) == 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The shells the keeper holds that no terminal holds now and that aren't
/// in `claimed` (the state file's tabs): left without a window.
pub fn unclaimed(claimed: &[u64]) -> Vec<u64> {
    keeper::list().into_iter().filter(|s| !s.attached && !claimed.contains(&s.id)).map(|s| s.id).collect()
}

enum Kind {
    /// A pty of the terminal's own: the program is its child.
    Own(Child),
    /// A shell the keeper holds: its output comes on `conn`.
    Kept { id: u64, pid: u32, conn: UnixStream, replay: u64 },
}

pub struct Pty {
    master: File,
    typing: Typing,
    kind: Kind,
    /// Its program was ended by `close` (the hang-up is sent).
    closed: AtomicBool,
}

/// What every program on one of our terminals is told about it.
fn terminal_env() -> Vec<(String, String)> {
    [
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("TERM_PROGRAM", "vergence-term"),
        ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

impl Pty {
    /// Starts `program` with `args` (what `-e` named, or a shell) on a new
    /// pty of the terminal's own, of cols x rows.
    pub fn spawn(program: &str, args: &[String], cols: u16, rows: u16, cwd: Option<&str>) -> std::io::Result<Pty> {
        let (master, child) = keeper::spawn_pty(program, args, cols, rows, cwd, false, &terminal_env())?;
        Ok(Pty { master, typing: Typing::new(), kind: Kind::Own(child), closed: AtomicBool::new(false) })
    }

    /// Starts the user's shell: held by the keeper when it is in use (with
    /// this program's environment), else on a pty of the terminal's own.
    pub fn shell(program: &str, cols: u16, rows: u16, cwd: Option<&str>) -> std::io::Result<Pty> {
        if keeper_in_use() {
            let mut env: Vec<(String, String)> = std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
                .filter(|(k, _)| !terminal_env().iter().any(|(t, _)| t == k))
                .collect();
            env.extend(terminal_env());
            match keeper::open(program, &[], cols, rows, cwd, &env) {
                Ok(k) => return Ok(Pty::kept(k)),
                Err(e) => eprintln!("vergence-term: the keeper: {e}; this shell is the terminal's own"),
            }
        }
        Pty::spawn(program, &[], cols, rows, cwd)
    }

    /// The keeper's shell `id`, after a restart: Ok(None) if it has ended;
    /// Err if it couldn't be had (another terminal holds it, or the keeper
    /// didn't answer): then it is still running, and not this tab's.
    pub fn attach(id: u64, cols: u16, rows: u16) -> Result<Option<Pty>, ()> {
        if !keeper_in_use() {
            return Ok(None);
        }
        match keeper::attach(id, cols, rows) {
            Ok(k) => Ok(k.map(Pty::kept)),
            Err(e) => {
                eprintln!("vergence-term: the keeper: {e}");
                Err(())
            }
        }
    }

    fn kept(k: keeper::Kept) -> Pty {
        Pty {
            master: k.master,
            typing: Typing::new(),
            kind: Kind::Kept { id: k.id, pid: k.pid, conn: k.conn, replay: k.replay },
            closed: AtomicBool::new(false),
        }
    }

    /// The user closed its tab, pane or window: a shell the keeper holds is
    /// hung up now, not when the pty is dropped (a close just before a
    /// restart would otherwise leave it running, to come back in a window).
    /// A pty of the terminal's own ends when dropped, as always.
    pub fn close(&self) {
        if let Kind::Kept { conn, .. } = &self.kind
            && !self.closed.swap(true, Ordering::SeqCst)
        {
            self.typing.end(self.master.as_raw_fd(), true);
            let _ = (&*conn).write_all(&[keeper::HANG_UP]);
        }
    }

    /// The window closed for the session: the shell is the keeper's to end
    /// with the session or keep, never hung up from here (not when dropped).
    pub fn leave_to_keeper(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    /// Whether the shell outlives the session: the keeper holding it is the
    /// user's, told by the socket the connection reached, and the setting is
    /// on now (turned off, that keeper ends its shells at this logout).
    pub fn outlives_session(&self) -> bool {
        if !keeper::outlive() {
            return false;
        }
        match &self.kind {
            Kind::Kept { conn, .. } => conn
                .peer_addr()
                .ok()
                .and_then(|a| a.as_pathname().map(|p| p == keeper::user_socket_path()))
                .unwrap_or(false),
            Kind::Own(_) => false,
        }
    }

    /// The keeper's number for the shell, if the keeper holds it.
    pub fn kept_id(&self) -> Option<u64> {
        match self.kind {
            Kind::Kept { id, .. } => Some(id),
            Kind::Own(_) => None,
        }
    }

    /// How many of the first bytes read are output from before this terminal
    /// attached: drawn, but the queries in them are not answered (they were
    /// answered when they came).
    pub fn replay(&self) -> u64 {
        match self.kind {
            Kind::Kept { replay, .. } => replay,
            Kind::Own(_) => 0,
        }
    }

    /// The program's process id (its working directory is read by it, program.rs).
    pub fn pid(&self) -> u32 {
        match &self.kind {
            Kind::Own(child) => child.id(),
            Kind::Kept { pid, .. } => *pid,
        }
    }

    /// The terminal's foreground process group: the program the user is
    /// typing to now (the shell itself, or what it started). Asked of the
    /// master (POSIX: Linux and FreeBSD answer there for the slave).
    pub fn foreground(&self) -> Option<u32> {
        let group = unsafe { tcgetpgrp(self.master.as_raw_fd()) };
        (group > 0).then_some(group as u32)
    }

    /// Whether a password is being asked (terminal agent milestone 1: an
    /// agent may not type then): input read a line at a time (canonical) and
    /// not echoed, as `sudo`, `ssh` and `read -s` read it. Echo off alone is
    /// not enough: a shell's line editor (zsh's zle, bash's readline,
    /// FreeBSD sh's libedit) turns it off while a command is typed and echoes
    /// itself, but reads a key at a time (not canonical). Asked of the
    /// master: Linux answers a terminal-mode request on a pty's master for its
    /// slave (tty_mode_ioctl uses the linked tty), and FreeBSD's pts takes it
    /// on either side. None: not known.
    pub fn asks_password(&self) -> Option<bool> {
        let lflag = lflag(&self.modes()?);
        Some(lflag & ECHO == 0 && lflag & ICANON != 0)
    }

    /// The terminal's modes, a struct termios.
    fn modes(&self) -> Option<[u8; 128]> {
        // Larger than either system's struct termios (Linux 60 bytes, FreeBSD 44).
        let mut t = [0u8; 128];
        // SAFETY: a buffer larger than the struct, and our own descriptor.
        if unsafe { tcgetattr(self.master.as_raw_fd(), t.as_mut_ptr()) } != 0 {
            return None;
        }
        Some(t)
    }

    /// A handle for reading the program's output on another thread: the
    /// master, or the keeper's connection.
    pub fn reader(&self) -> std::io::Result<Box<dyn Read + Send>> {
        Ok(match &self.kind {
            Kind::Own(_) => Box::new(self.master.try_clone()?),
            Kind::Kept { conn, .. } => Box::new(conn.try_clone()?),
        })
    }

    /// A handle for writing to the program from another thread (the
    /// terminal's answers to its queries).
    pub fn writer(&self) -> std::io::Result<Replies> {
        Ok(Replies { typing: self.typing.clone(), master: self.master.try_clone()? })
    }

    /// Types a paste, or as much text at once: false, and none of it typed, if so
    /// much waits already that the program is plainly not reading.
    pub fn paste(&mut self, bytes: &[u8]) -> bool {
        self.typing.write(&self.master, bytes, MOST_PASTED)
    }

    /// Types `bytes` to the program, without waiting for it to read them. Whether
    /// they were taken: what keys send always is, unless the program floods the
    /// terminal with questions and reads no answer.
    pub fn write(&mut self, bytes: &[u8]) -> bool {
        if let [key] = bytes
            && self.signal_key(*key)
        {
            return true;
        }
        self.typing.write(&self.master, bytes, MOST_WAITING)
    }

    /// The interrupt key (or quit, or suspend) while earlier typing waits to be
    /// read: behind it the key would reach nobody, as the system looks at it only
    /// when it has room for more. What waits is dropped (the system drops unread
    /// typing at these keys too, unless `stty noflsh` tells it not to) and the
    /// signal sent as the key sends it. False if nothing waits, or if the key is no
    /// signal to this program: then it goes in its turn, and nothing is dropped, so
    /// a paste keeps its end marker.
    fn signal_key(&self, key: u8) -> bool {
        let Some((signal, drops)) = self.signal_of(key) else { return false };
        let mut q = self.typing.0.queue();
        let fd = self.master.as_raw_fd();
        // A paste just made counts at once: the program may take none of it.
        if !q.held_up() && q.bytes.len() <= A_PASTE && unread(fd) == 0 {
            return false;
        }
        // Before the signal: a shell that goes on at it would run what is left.
        if drops {
            q.clear();
            drop_unread(fd);
            q.wake();
        }
        // SAFETY: our own descriptor, and a number for its argument.
        unsafe { ioctl(fd, TIOCSIG, signal) == 0 }
    }

    /// The signal the system makes of `key` for the program now, if it does, and
    /// whether it drops unread typing with it.
    fn signal_of(&self, key: u8) -> Option<(i32, bool)> {
        // Not a key anyone turned off (0 on Linux, 0xff on FreeBSD), nor a letter.
        if !(1..0x20).contains(&key) {
            return None;
        }
        let modes = self.modes()?;
        let lflag = lflag(&modes);
        let (_, signal) = SIGNAL_KEYS.iter().find(|(at, _)| lflag & ISIG != 0 && modes[CC_AT + at] == key)?;
        Some((*signal, lflag & NOFLSH == 0))
    }

    /// Whether what was typed is held up: the program is not reading. What the
    /// system took for it counts, once it has lain there a moment: a shell
    /// between two commands leaves typing unread too.
    pub fn behind(&self) -> bool {
        let q = self.typing.0.queue();
        q.held_up() || q.taken_since.is_none_or(|t| t.elapsed() > HELD_UP_AFTER) && unread(self.master.as_raw_fd()) > 0
    }

    /// The size the program is told: cells, and the text area in pixels
    /// (0 where not known), as TIOCGWINSZ reads it.
    pub fn resize(&self, cols: u16, rows: u16, px: (u16, u16)) {
        keeper::set_size(self.master.as_raw_fd(), cols, rows, px);
    }
}

/// A struct termios's c_lflag.
fn lflag(t: &[u8; 128]) -> u32 {
    u32::from_ne_bytes([t[LFLAG_AT], t[LFLAG_AT + 1], t[LFLAG_AT + 2], t[LFLAG_AT + 3]])
}

/// The program's side of pty master `fd`, opened to ask or tell it something.
#[cfg(target_os = "linux")]
fn program_side(fd: i32) -> Option<OwnedFd> {
    #[cfg(not(any(target_arch = "powerpc", target_arch = "powerpc64")))]
    const TIOCGPTPEER: std::ffi::c_ulong = 0x5441;
    #[cfg(any(target_arch = "powerpc", target_arch = "powerpc64"))]
    const TIOCGPTPEER: std::ffi::c_ulong = 0x2000_5441;
    const O_RDWR_NOCTTY_CLOEXEC: i32 = 0o2 | 0o400 | 0o2000000;
    // SAFETY: a number for its argument; a new descriptor, owned from here on.
    unsafe {
        let side = ioctl(fd, TIOCGPTPEER, O_RDWR_NOCTTY_CLOEXEC);
        (side >= 0).then(|| OwnedFd::from_raw_fd(side))
    }
}

/// How many bytes the system has taken for the program on pty master `fd` and
/// it has not read (of a line not ended yet, none: no program could).
#[cfg(target_os = "linux")]
fn unread(fd: i32) -> usize {
    #[cfg(not(any(target_arch = "powerpc", target_arch = "powerpc64")))]
    const FIONREAD: std::ffi::c_ulong = 0x541b;
    #[cfg(any(target_arch = "powerpc", target_arch = "powerpc64"))]
    const FIONREAD: std::ffi::c_ulong = 0x4004_667f;
    let mut n = 0i32;
    if let Some(side) = program_side(fd) {
        // SAFETY: our own descriptor, and an int for the answer.
        unsafe { ioctl(side.as_raw_fd(), FIONREAD, &mut n as *mut i32) };
    }
    n.max(0) as usize
}

/// Not known: FreeBSD's pts tells its master nothing of it.
#[cfg(not(target_os = "linux"))]
fn unread(_: i32) -> usize {
    0
}

/// Drops what the system holds for the program on pty master `fd` and it has
/// not read. This wakes no wait for room.
#[cfg(target_os = "linux")]
fn drop_unread(fd: i32) {
    const TCIFLUSH: i32 = 0;
    const TCOFLUSH: i32 = 1;
    // SAFETY: our own descriptors, and numbers for arguments.
    unsafe {
        // On its way to the program's side, then what has come there.
        tcflush(fd, TCOFLUSH);
        if let Some(side) = program_side(fd) {
            tcflush(side.as_raw_fd(), TCIFLUSH);
        }
    }
}

/// Nothing: how FreeBSD's pts drops unread typing is not known here.
#[cfg(not(target_os = "linux"))]
fn drop_unread(_: i32) {}

impl Drop for Pty {
    fn drop(&mut self) {
        match &mut self.kind {
            Kind::Own(child) => {
                self.typing.end(self.master.as_raw_fd(), true);
                let _ = child.kill();
                let _ = child.wait();
            }
            // A pane closed by the user ends its shell. But the toolkit also
            // drops every window when the display server goes away (a
            // restart), and those shells must stay. The two look the same
            // here, so the hang-up waits a moment: main.rs calls `leaving()`
            // as soon as the toolkit returns with the server gone, and then
            // it is never sent (the process ends first).
            Kind::Kept { conn, .. } => {
                // A shell that goes on without this window still gets what was typed.
                self.typing.end(self.master.as_raw_fd(), false);
                if self.closed.load(Ordering::SeqCst) {
                    return;
                }
                let (Ok(conn), Ok(master)) = (conn.try_clone(), self.master.try_clone()) else { return };
                let typing = self.typing.clone();
                PENDING.fetch_add(1, Ordering::SeqCst);
                let sent = std::thread::Builder::new().name("hang-up".into()).spawn(move || {
                    std::thread::sleep(HANG_UP_AFTER);
                    if !LEAVING.load(Ordering::SeqCst) {
                        typing.end(master.as_raw_fd(), true);
                        drop(master);
                        let _ = (&conn).write_all(&[keeper::HANG_UP]);
                    }
                    PENDING.fetch_sub(1, Ordering::SeqCst);
                });
                if sent.is_err() {
                    PENDING.fetch_sub(1, Ordering::SeqCst);
                }
            }
        }
    }
}

/// Read the program's output until it ends, handing each chunk to `f`.
pub fn read_loop(mut r: impl Read, mut f: impl FnMut(Vec<u8>) -> bool) {
    let mut buf = vec![0u8; 65536];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
            Ok(n) => {
                if !f(buf[..n].to_vec()) {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// A shell started in a terminal has its own three descriptors and no
    /// others: not its terminal's master, and not an earlier terminal's.
    #[test]
    fn a_shell_inherits_no_terminal_masters() {
        let _earlier = super::Pty::spawn("/bin/sh", &[], 80, 24, None).unwrap();
        let mut p = super::Pty::spawn("/bin/sh", &[], 80, 24, None).unwrap();
        let r = p.reader().unwrap();
        // Each descriptor from 3 to 12 that can be written to is reported.
        p.write(b"for fd in 3 4 5 6 7 8 9 10 11 12; do if (: >&$fd) 2>/dev/null; then echo held-$fd; fi; done; echo checked-$((40+2)); exit\n");
        let mut all = Vec::new();
        super::read_loop(r, |b| {
            all.extend(b);
            true
        });
        let text = String::from_utf8_lossy(&all);
        assert!(text.contains("checked-42"), "{text}");
        let held: Vec<&str> = text.lines().filter(|l| l.starts_with("held-")).collect();
        assert!(held.is_empty(), "descriptors handed down to the shell: {held:?}");
    }

    /// The password state, seen from the master (Linux and FreeBSD alike):
    /// a line read without echo while `sleep` holds the terminal after
    /// `stty -echo`, and not once echo is back. (A shell's line editor, while
    /// it waits for a command, reads keys without echo but not a line: not a
    /// password either.)
    #[test]
    fn a_password_prompt_is_seen_from_the_master() {
        let mut p = super::Pty::spawn("/bin/sh", &[], 80, 24, None).unwrap();
        let r = p.reader().unwrap();
        std::thread::spawn(move || super::read_loop(r, |_| true));
        let wait_for = |want: bool, p: &super::Pty| {
            for _ in 0..150 {
                if p.asks_password() == Some(want) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            false
        };
        assert!(wait_for(false, &p), "a shell waiting for a command asks no password");
        p.write(b"stty -echo; sleep 2; stty echo\n");
        assert!(wait_for(true, &p), "a line without echo is a password's");
        assert!(wait_for(false, &p), "and not once echo is back");
        p.write(b"exit\n");
    }

    /// Far more than the system holds, for a program that reads nothing: the
    /// window's thread is not kept waiting, and the interrupt key still ends
    /// the program.
    #[test]
    fn a_paste_nobody_reads_holds_nothing_up() {
        let mut p = super::Pty::spawn("/bin/sleep", &["60".into()], 80, 24, None).unwrap();
        let r = p.reader().unwrap();
        std::thread::spawn(move || super::read_loop(r, |_| true));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            p.write("a line\n".repeat(150_000).as_bytes());
            let _ = tx.send(p);
        });
        let mut p = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the write waits for the program");
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(p.behind(), "it is known that the program is not reading");
        p.write(b"\x03");
        let super::Kind::Own(child) = &mut p.kind else { unreachable!("a pty of the terminal's own") };
        for _ in 0..100 {
            if child.try_wait().unwrap().is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the interrupt key did not reach the program");
    }

    /// A shell runs `sleep`, `bytes` or a little more of lines are pasted, and
    /// `after` that `key` is typed, then a command: whether that ran, and how
    /// many of the pasted lines did.
    fn paste_then_key(bytes: usize, after: std::time::Duration, key: &[u8]) -> (bool, usize) {
        paste_then_key_in("", bytes, after, key)
    }

    /// The same, the command `first` run before.
    fn paste_then_key_in(first: &str, bytes: usize, after: std::time::Duration, key: &[u8]) -> (bool, usize) {
        let mut p = super::Pty::spawn("/bin/sh", &[], 80, 24, None).unwrap();
        let r = p.reader().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || super::read_loop(r, move |b| tx.send(b).is_ok()));
        let mut seen = String::new();
        let mut wait_for = |word: &str| {
            let started = std::time::Instant::now();
            // (Long: a slow machine takes many seconds over the longest paste.)
            while !seen.contains(word) && started.elapsed() < std::time::Duration::from_secs(60) {
                if let Ok(b) = rx.recv_timeout(std::time::Duration::from_millis(100)) {
                    seen.push_str(&String::from_utf8_lossy(&b));
                }
            }
            (seen.contains(word), seen.matches("pasted-42").count())
        };
        p.write(format!("{first}\necho up-$((40+2)); sleep 60\n").as_bytes());
        assert!(wait_for("up-42").0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let line = "echo pasted-$((40+2))\n";
        p.write(line.repeat(bytes.div_ceil(line.len())).as_bytes());
        std::thread::sleep(after);
        p.write(key);
        p.write(b"echo after-$((40+2))\n");
        wait_for("after-42")
    }

    /// Under a shell, which goes on: the interrupt key ends what it runs, what
    /// is typed next runs, and the paste does not, whether the system took all
    /// of it, a part, or had no time to.
    #[test]
    fn a_shell_goes_on_after_an_interrupted_paste() {
        for after in [500, 0] {
            for bytes in [4000, 4090, 4200, 6000, 8000, 11_000, 16_000, 70_000, 1_000_000] {
                let got = paste_then_key(bytes, std::time::Duration::from_millis(after), b"\x03");
                assert_eq!(got, (true, 0), "{bytes} bytes, the key after {after} ms");
            }
        }
    }

    /// The other keys the system makes signals of: quit, and suspend.
    #[test]
    fn quit_and_suspend_get_past_a_paste() {
        for key in [b"\x1c", b"\x1a"] {
            for bytes in [8000, 200_000] {
                let got = paste_then_key(bytes, std::time::Duration::from_millis(500), key);
                assert_eq!(got, (true, 0), "{key:?} after {bytes} bytes");
            }
        }
    }

    /// With `stty noflsh` these keys drop nothing: the program ends, and all that
    /// was typed ahead of the key is still read.
    #[test]
    fn noflsh_keeps_what_was_typed() {
        for bytes in [8000usize, 200_000] {
            let got = paste_then_key_in("stty noflsh", bytes, std::time::Duration::from_millis(500), b"\x03");
            assert_eq!(got, (true, bytes.div_ceil("echo pasted-$((40+2))\n".len())), "{bytes} bytes");
        }
    }

    /// Text the system took but the program has not read counts as unread.
    #[test]
    fn a_short_paste_nobody_reads_is_known() {
        let mut p = super::Pty::spawn("/bin/sleep", &["60".into()], 80, 24, None).unwrap();
        assert!(!p.behind());
        p.write("a line\n".repeat(1000).as_bytes());
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(p.behind());
        let mut p = super::Pty::spawn("/bin/cat", &[], 80, 24, None).unwrap();
        let r = p.reader().unwrap();
        std::thread::spawn(move || super::read_loop(r, |_| true));
        p.write("a line\n".repeat(1000).as_bytes());
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(!p.behind(), "all of it was read");
    }

    /// A paste that does not fit is refused whole; keys behind what waits still
    /// go in, and once it is dropped a paste fits again.
    #[test]
    fn a_paste_too_many_is_refused() {
        let mut p = super::Pty::spawn("/bin/sleep", &["60".into()], 80, 24, None).unwrap();
        let paste = "a line\n".repeat(16 * 1024 * 1024 / 7);
        let took: Vec<bool> = (0..4).map(|_| p.paste(paste.as_bytes())).collect();
        assert_eq!(took, [true, true, true, false]);
        let waits = |p: &super::Pty| p.typing.0.queue().bytes.len();
        // Once the system has taken what it does.
        let mut before = 0;
        while before != waits(&p) {
            before = waits(&p);
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        p.write(b"x");
        assert_eq!(waits(&p), before + 1);
        p.write(b"\x03");
        assert_eq!(waits(&p), 0);
        assert!(p.typing.0.queue().bytes.capacity() <= super::QUEUE_KEPT, "its memory is given back");
        assert!(p.paste(paste.as_bytes()));
    }

    /// This process's threads and open descriptors.
    #[cfg(target_os = "linux")]
    fn held() -> (usize, usize) {
        let count = |dir: &str| std::fs::read_dir(dir).unwrap().count();
        (count("/proc/self/task"), count("/proc/self/fd"))
    }

    /// Closing a terminal while a paste is held up leaves no thread and no
    /// descriptor behind, whoever holds its shell and though that lives on.
    #[cfg(target_os = "linux")]
    #[test]
    fn closing_while_a_paste_waits_leaves_nothing() {
        // Counted in a process of its own, where no other test runs.
        const ALONE: &str = "VERGENCE_TERM_TEST_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let me = std::env::current_exe().unwrap();
            let name = "pty::tests::closing_while_a_paste_waits_leaves_nothing";
            let out = std::process::Command::new(me).args(["--exact", name]).env(ALONE, "1").output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
            return;
        }
        let paste = "a line\n".repeat(150_000);
        let before = held();
        let mut keepers = Vec::new();
        for n in 0..10 {
            let mut p = super::Pty::spawn("/bin/sleep", &["60".into()], 80, 24, None).unwrap();
            if n % 2 == 1 {
                // As if the keeper held it: its program is not ended from here.
                let (conn, keeper) = std::os::unix::net::UnixStream::pair().unwrap();
                let kept = super::Kind::Kept { id: 1, pid: p.pid(), conn, replay: 0 };
                let super::Kind::Own(child) = std::mem::replace(&mut p.kind, kept) else { unreachable!() };
                keepers.push((child, keeper));
            }
            p.write(paste.as_bytes());
            std::thread::sleep(std::time::Duration::from_millis(50));
            p.close();
            drop(p);
        }
        let mut now = held();
        // Each stand-in for the keeper has one descriptor of its own.
        let expected = (before.0, before.1 + keepers.len());
        for _ in 0..60 {
            if now == expected {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            now = held();
        }
        for (child, _) in &mut keepers {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert_eq!(now, expected, "threads and descriptors");
    }

    /// A shell the keeper goes on holding gets what was typed before the window
    /// went, held up or not.
    #[test]
    fn a_shell_left_to_the_keeper_gets_what_was_typed() {
        for lines in [1000, 20_000] {
            let script = format!("stty -echo; echo ready; sleep 1; head -n {lines} | cksum");
            let mut p = super::Pty::spawn("/bin/sh", &["-c".into(), script], 80, 24, None).unwrap();
            let mut r = p.reader().unwrap();
            let (conn, _keeper) = std::os::unix::net::UnixStream::pair().unwrap();
            let kept = super::Kind::Kept { id: 1, pid: p.pid(), conn, replay: 0 };
            let super::Kind::Own(mut child) = std::mem::replace(&mut p.kind, kept) else { unreachable!() };
            let mut buf = [0u8; 4096];
            let n = std::io::Read::read(&mut r, &mut buf).unwrap();
            assert!(buf[..n].starts_with(b"ready"));
            p.write("a line\n".repeat(lines).as_bytes());
            p.leave_to_keeper();
            drop(p);
            let mut text = String::new();
            super::read_loop(r, |b| {
                text.push_str(&String::from_utf8_lossy(&b));
                true
            });
            let _ = child.wait();
            assert!(text.contains(&format!(" {}", lines * 7)), "{lines} lines: {text:?}");
        }
    }

    /// A long paste into a program that reads late arrives whole and in order,
    /// and what is typed after it comes after it.
    #[test]
    fn a_long_paste_arrives_whole() {
        let script = "stty -echo; echo ready; sleep 1; awk '$1 != NR { bad = 1 } NR == 60001 { print (bad ? \"mixed\" : \"whole\"); exit }'";
        let mut p = super::Pty::spawn("/bin/sh", &["-c".into(), script.into()], 80, 24, None).unwrap();
        let mut r = p.reader().unwrap();
        let mut seen = String::new();
        let mut read_until = |word: &str| {
            let mut buf = [0u8; 4096];
            while !seen.contains(word) {
                match std::io::Read::read(&mut r, &mut buf) {
                    Ok(n) if n > 0 => seen.push_str(&String::from_utf8_lossy(&buf[..n])),
                    _ => break,
                }
            }
            seen.clone()
        };
        read_until("ready");
        p.write((1..=60_000).map(|i| format!("{i}\n")).collect::<String>().as_bytes());
        p.write(b"60001\n");
        let text = read_until("e\r\n");
        assert!(text.contains("whole"), "{text}");
    }

    #[test]
    fn a_shell_echoes_through_the_terminal() {
        let mut p = super::Pty::spawn("/bin/sh", &[], 80, 24, None).unwrap();
        let r = p.reader().unwrap();
        p.write(b"echo vergence-$((40+2)); exit\n");
        let mut all = Vec::new();
        super::read_loop(r, |b| {
            all.extend(b);
            true
        });
        let text = String::from_utf8_lossy(&all);
        assert!(text.contains("vergence-42"), "{text}");
    }

    /// `-e`: a program with its arguments, no shell between, on the terminal.
    #[test]
    fn a_program_runs_with_its_arguments() {
        // The program waits a moment after writing. On FreeBSD, when the
        // session leader that has the pty as its controlling terminal exits,
        // the terminal is revoked and output its master has not read yet is
        // thrown away, even if another descriptor of the slave is open (Linux
        // keeps it). A program quicker than the reading thread (here, under a
        // loaded test run) lost all its output: the test failed now and then
        // on FreeBSD. Shells and real programs live longer than
        // their first output; a one-line `-e` command's window closes as it
        // exits anyway.
        let p = super::Pty::spawn(
            "/bin/sh",
            &["-c".into(), "echo ran-$((40+2)) \"$0\"; sleep 0.5".into(), "two words".into()],
            80,
            24,
            None,
        )
        .unwrap();
        let r = p.reader().unwrap();
        let mut all = Vec::new();
        super::read_loop(r, |b| {
            all.extend(b);
            true
        });
        let text = String::from_utf8_lossy(&all);
        assert!(text.contains("ran-42 two words"), "{text}");
    }

    /// When the terminal goes (its end of the pty is closed, as when the
    /// terminal's process is killed), a program on it is ended by the
    /// system's hangup even if it never reads or writes the terminal and so
    /// never meets an error of its own: nothing is left running behind a
    /// dead terminal.
    #[test]
    fn a_program_that_ignores_its_terminal_ends_with_it() {
        use std::os::unix::fs::PermissionsExt;
        let script = std::env::temp_dir().join(format!("vergence-term-quiet-{}.sh", std::process::id()));
        std::fs::write(&script, "#!/bin/sh\nwhile :; do sleep 1; done\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Started as under `nohup`, or from a launcher that ignores hangups: what a
        // process ignores, the programs it starts ignore too, unless told otherwise.
        const SIGHUP: i32 = 1;
        // SAFETY: the disposition of one signal, put back below; 1 is SIG_IGN.
        let before = unsafe { super::signal(SIGHUP, 1) };
        let p = super::Pty::spawn(script.to_str().unwrap(), &[], 80, 24, None);
        // SAFETY: as above.
        unsafe { super::signal(SIGHUP, before) };
        let p = p.unwrap();
        // The terminal's end is closed and nothing else is done: no kill, as when
        // the terminal itself is killed.
        let mut p = std::mem::ManuallyDrop::new(p);
        // SAFETY: the file is read out once and `p` is never dropped, so it is closed once.
        drop(unsafe { std::ptr::read(&p.master) });
        let super::Kind::Own(child) = &mut p.kind else { unreachable!("a pty of the terminal's own") };
        let started = std::time::Instant::now();
        let ended = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break Some(status);
            }
            if started.elapsed() > std::time::Duration::from_secs(5) {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let _ = std::fs::remove_file(&script);
        if ended.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert!(ended.is_some(), "the program was still running five seconds after its terminal was closed");
    }
}
