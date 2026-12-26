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
    #[cfg(target_os = "linux")]
    fn tcflow(fd: i32, action: i32) -> i32;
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

/// c_lflag's ISIG bit (the interrupt key is a signal) and where the interrupt
/// character is in the struct (c_cc's VINTR; Linux's common layout has c_line
/// before c_cc, its powerpc after).
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const ISIG: u32 = 0o1;
#[cfg(any(target_os = "freebsd", all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const ISIG: u32 = 0x80;
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const VINTR_AT: usize = 17;
#[cfg(all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64")))]
const VINTR_AT: usize = 16;
#[cfg(target_os = "freebsd")]
const VINTR_AT: usize = 16 + 8;

/// ioctl on a pty's master: the signal goes to its foreground programs.
#[cfg(target_os = "freebsd")]
const TIOCSIG: std::ffi::c_ulong = 0x2004_745f;
#[cfg(all(target_os = "linux", not(any(target_arch = "powerpc", target_arch = "powerpc64"))))]
const TIOCSIG: std::ffi::c_ulong = 0x4004_5436;
#[cfg(all(target_os = "linux", any(target_arch = "powerpc", target_arch = "powerpc64")))]
const TIOCSIG: std::ffi::c_ulong = 0x8004_5436;
const SIGINT: i32 = 2;

/// The interrupt key's byte.
const INTERRUPT: u8 = 3;

/// The most that waits for a program that is not reading (several of the
/// largest pastes); a write that would go past it is dropped whole.
const MOST_WAITING: usize = 64 * 1024 * 1024;

/// Waiting longer than this, what was typed is held up by the program, not on its way.
const HELD_UP_AFTER: Duration = Duration::from_millis(250);

/// What is typed into the pty, written by a thread of its own: once the system
/// holds some 64 KB the program has not read, a write waits until it reads, and
/// the window's thread (every window's) must not. The thread starts with the
/// first thing typed and sleeps while there is nothing to write.
#[derive(Clone)]
pub struct Typing(Arc<TypingShared>);

struct TypingShared {
    queue: Mutex<Queue>,
    more: Condvar,
}

#[derive(Default)]
struct Queue {
    bytes: VecDeque<u8>,
    /// When what waits, or is being written, began to.
    since: Option<Instant>,
    started: bool,
    /// The terminal let the pty go: the thread ends once all is written.
    closed: bool,
}

impl Queue {
    fn held_up(&self) -> bool {
        self.since.is_some_and(|t| t.elapsed() > HELD_UP_AFTER)
    }
}

impl TypingShared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes what comes until the pty is let go.
    fn run(&self, mut master: File) {
        let mut q = self.queue();
        loop {
            if q.bytes.is_empty() {
                q.since = None;
                self.more.notify_all();
                if q.closed {
                    return;
                }
                q = self.more.wait(q).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            // A piece at a time, so that the interrupt key can drop the rest.
            let n = q.bytes.len().min(4096);
            let piece: Vec<u8> = q.bytes.drain(..n).collect();
            drop(q);
            let written = master.write_all(&piece);
            q = self.queue();
            if written.is_err() {
                // The program is gone: nothing reads the rest either.
                q.bytes.clear();
            }
        }
    }
}

impl Typing {
    fn new() -> Typing {
        Typing(Arc::new(TypingShared { queue: Mutex::default(), more: Condvar::new() }))
    }

    fn write(&self, master: &File, bytes: &[u8]) {
        let mut q = self.0.queue();
        if bytes.is_empty() || q.closed || q.bytes.len() + bytes.len() > MOST_WAITING {
            return;
        }
        if !q.started {
            let shared = self.0.clone();
            let started = master
                .try_clone()
                .and_then(|copy| std::thread::Builder::new().name("typing".into()).spawn(move || shared.run(copy)));
            if started.is_err() {
                // No thread to be had: written from here, waiting if it must.
                drop(q);
                let _ = (&*master).write_all(bytes);
                return;
            }
            q.started = true;
        }
        q.bytes.extend(bytes);
        q.since.get_or_insert_with(Instant::now);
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
        self.typing.write(&self.master, bytes);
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
        let (lflag, _) = self.modes()?;
        Some(lflag & ECHO == 0 && lflag & ICANON != 0)
    }

    /// The terminal's c_lflag and its interrupt character.
    fn modes(&self) -> Option<(u32, u8)> {
        // Larger than either system's struct termios (Linux 60 bytes, FreeBSD 44).
        let mut t = [0u8; 128];
        // SAFETY: a buffer larger than the struct, and our own descriptor.
        if unsafe { tcgetattr(self.master.as_raw_fd(), t.as_mut_ptr()) } != 0 {
            return None;
        }
        let lflag = u32::from_ne_bytes([t[LFLAG_AT], t[LFLAG_AT + 1], t[LFLAG_AT + 2], t[LFLAG_AT + 3]]);
        Some((lflag, t[VINTR_AT]))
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

    /// Types `bytes` to the program, without waiting for it to read them.
    pub fn write(&mut self, bytes: &[u8]) {
        if bytes == [INTERRUPT] && self.interrupt() {
            return;
        }
        self.typing.write(&self.master, bytes);
    }

    /// The interrupt key while earlier typing waits to be read: behind it the
    /// key would reach nobody, as the system looks at it only when the program
    /// reads. What waits is dropped (the system drops unread typing at an
    /// interrupt too) and the signal sent as the key sends it. False if nothing
    /// is held up, or if the key is no signal to this program: then it goes in its
    /// turn, and nothing is dropped, so a paste keeps its end marker.
    fn interrupt(&self) -> bool {
        let mut q = self.typing.0.queue();
        if !q.held_up() || !self.modes().is_some_and(|(l, key)| l & ISIG != 0 && key == INTERRUPT) {
            return false;
        }
        let fd = self.master.as_raw_fd();
        q.bytes.clear();
        // Before the signal: a shell that goes on at it would run what is left.
        // The first time lets the piece being written in, the second drops it.
        drop_unread(fd);
        let wait = self.typing.0.more.wait_timeout_while(q, Duration::from_millis(50), |q| q.since.is_some());
        drop(wait);
        drop_unread(fd);
        // SAFETY: our own descriptor, and a number for its argument.
        unsafe { ioctl(fd, TIOCSIG, SIGINT) == 0 }
    }

    /// Whether what was typed is held up: the program is not reading.
    pub fn behind(&self) -> bool {
        self.typing.0.queue().held_up()
    }

    /// The size the program is told: cells, and the text area in pixels
    /// (0 where not known), as TIOCGWINSZ reads it.
    pub fn resize(&self, cols: u16, rows: u16, px: (u16, u16)) {
        keeper::set_size(self.master.as_raw_fd(), cols, rows, px);
    }
}

/// Drops what the system holds for the program on pty master `fd` and it has
/// not read, and wakes a write that waits for room.
#[cfg(target_os = "linux")]
fn drop_unread(fd: i32) {
    #[cfg(not(any(target_arch = "powerpc", target_arch = "powerpc64")))]
    const TIOCGPTPEER: std::ffi::c_ulong = 0x5441;
    #[cfg(any(target_arch = "powerpc", target_arch = "powerpc64"))]
    const TIOCGPTPEER: std::ffi::c_ulong = 0x2000_5441;
    const O_RDWR_NOCTTY_CLOEXEC: i32 = 0o2 | 0o400 | 0o2000000;
    const TCIFLUSH: i32 = 0;
    const TCOFLUSH: i32 = 1;
    const TCOOFF: i32 = 0;
    const TCOON: i32 = 1;
    // SAFETY: our own descriptor, numbers for arguments, and a new descriptor
    // that is this function's to close.
    unsafe {
        // On its way to the program's side, then what has come there.
        tcflush(fd, TCOFLUSH);
        let program_side = ioctl(fd, TIOCGPTPEER, O_RDWR_NOCTTY_CLOEXEC);
        if program_side >= 0 {
            let program_side = OwnedFd::from_raw_fd(program_side);
            tcflush(program_side.as_raw_fd(), TCIFLUSH);
        }
        // Neither wakes a write; output stopped and started again does.
        tcflow(fd, TCOOFF);
        tcflow(fd, TCOON);
    }
}

/// The signal alone: how FreeBSD's pts drops unread typing is not known here.
#[cfg(not(target_os = "linux"))]
fn drop_unread(_: i32) {}

impl Drop for Pty {
    fn drop(&mut self) {
        self.typing.0.queue().closed = true;
        self.typing.0.more.notify_all();
        match &mut self.kind {
            Kind::Own(child) => {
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
                if self.closed.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(conn) = conn.try_clone() else { return };
                PENDING.fetch_add(1, Ordering::SeqCst);
                let sent = std::thread::Builder::new().name("hang-up".into()).spawn(move || {
                    std::thread::sleep(HANG_UP_AFTER);
                    if !LEAVING.load(Ordering::SeqCst) {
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

    /// The same under a shell, which goes on: the interrupt key ends what it
    /// runs, what is typed next runs, and the rest of the paste does not.
    #[test]
    fn a_shell_goes_on_after_an_interrupted_paste() {
        let mut p = super::Pty::spawn("/bin/sh", &[], 80, 24, None).unwrap();
        let r = p.reader().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || super::read_loop(r, move |b| tx.send(b).is_ok()));
        let mut seen = String::new();
        let mut wait_for = |word: &str| {
            let started = std::time::Instant::now();
            while !seen.contains(word) && started.elapsed() < std::time::Duration::from_secs(8) {
                if let Ok(b) = rx.recv_timeout(std::time::Duration::from_millis(200)) {
                    seen.push_str(&String::from_utf8_lossy(&b));
                }
            }
            (seen.contains(word), seen.matches("pasted-42").count())
        };
        p.write(b"echo up-$((40+2)); sleep 60\n");
        assert!(wait_for("up-42").0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        p.write("echo pasted-$((40+2))\n".repeat(20_000).as_bytes());
        std::thread::sleep(std::time::Duration::from_millis(500));
        p.write(b"\x03");
        p.write(b"echo after-$((40+2))\n");
        let (after, ran) = wait_for("after-42");
        assert!(after, "the shell took no more: {ran} pasted lines ran");
        assert_eq!(ran, 0, "pasted lines ran after the interrupt");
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
