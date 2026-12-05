//! vergence-term-keeper: holds Terminal's shells so a restart of the display
//! server doesn't end them (lib.rs has the why and the wire).
//!
//! Started by the first Terminal of a session, in a process session of its
//! own. It listens on the session's socket, starts shells on ptys, reads
//! their output (keeping the last MAX_KEPT bytes of each) and passes it on to
//! the terminal holding each shell. It ends:
//! - when the session ends (the launcher is gone): its shells are hung up
//!   first, as a logout ends everything else;
//! - when it has had no shells for IDLE.
//!
//! Who may ask: a pty's master reads and types into the shell, root shells
//! included, so it goes only to the installed Terminal. The peer must be
//! this user (the socket is 0600 in a 0700 runtime directory, and checked
//! again) and, on Linux, the `vergence-term` beside this program. A shell a
//! terminal holds is never handed to a second one.
//!
//! What that does not do: it is no wall between programs of the same user.
//! One that can run code as the user can still reach a shell no terminal
//! holds (during a restart, after a crash) by running that Terminal with
//! code of its own loaded into it, or by passing on a connection made just
//! before it runs it; the same program could already read the user's files
//! and, where ptrace is allowed, every process. The check stops a program
//! that simply connects and asks. On FreeBSD (not tested now) only the
//! user is checked, and the session launcher by its pid alone.

use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{Read, Write},
    net::Shutdown,
    os::fd::AsRawFd,
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::Child,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use vergence_protocol::sock;
use vergence_term_keeper::{self as keep, HANG_UP, MAX_KEPT, Request};

unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
    fn tcgetpgrp(fd: i32) -> i32;
    fn geteuid() -> u32;
    fn flock(fd: i32, op: i32) -> i32;
    #[cfg(target_os = "linux")]
    fn getsockopt(fd: i32, level: i32, name: i32, value: *mut std::ffi::c_void, len: *mut u32) -> i32;
}

const SIGHUP: i32 = 1;
const SIGKILL: i32 = 9;
const SIGWINCH: i32 = 28;
/// flock's exclusive lock, without waiting (the same on Linux and FreeBSD).
const LOCK_EX_NB: i32 = 2 | 4;
/// How long the keeper stays with no shells.
const IDLE: Duration = Duration::from_secs(600);
/// The most shells one keeper holds.
const MAX_SHELLS: usize = 256;
/// A terminal that takes no output for this long is let go (the shell runs
/// on, its output kept, until a terminal attaches again).
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// One shell: its pty, its kept output, the terminal holding it.
struct Shell {
    /// Its process id; 0 once it has been reaped (never signaled then: the
    /// number may belong to another process by now).
    pid: u32,
    /// A copy of the master, handed to terminals (the reading thread has its
    /// own); dropped at a hang-up, so the pty closes once the reader lets go.
    master: Option<File>,
    kept: VecDeque<u8>,
    /// Output was dropped from the front of `kept` (more than MAX_KEPT came).
    cut: bool,
    /// The terminal holding it: its turn and connection.
    client: Option<(u64, UnixStream)>,
    /// The user closed its tab: being ended, not offered to anyone.
    hung: bool,
    /// The write end of a pipe the reader waits on beside the pty: dropped
    /// at a hang-up, which wakes the reader at once (no polling).
    wake: Option<std::os::fd::OwnedFd>,
    /// The last bytes read, so a clear sequence split across two reads is seen.
    tail: Vec<u8>,
}

impl Shell {
    fn keep(&mut self, bytes: &[u8]) {
        // A clear of the scrollback (ESC [ 3 J, what `clear` sends) or a full
        // reset (ESC c) drops what came before it: text the user cleared away
        // (a token, a password typed with echo on) must not come back on
        // replay after a restart. Looked for across the end of the last read too.
        let mut seen = std::mem::take(&mut self.tail);
        let carried = seen.len();
        seen.extend_from_slice(bytes);
        let from = [b"\x1b[3J".as_slice(), b"\x1bc".as_slice()]
            .iter()
            .filter_map(|seq| seen.windows(seq.len()).rposition(|w| w == *seq))
            .max();
        self.tail = seen[seen.len().saturating_sub(3)..].to_vec();
        match from {
            Some(at) => {
                self.kept.clear();
                self.cut = false;
                self.kept.extend(&seen[at..]);
            }
            None => self.kept.extend(&seen[carried..]),
        }
        if self.kept.len() > MAX_KEPT {
            let over = self.kept.len() - MAX_KEPT;
            self.kept.drain(..over);
            self.cut = true;
        }
    }

    /// The kept output to send an attaching terminal: from the first whole
    /// line when the front was cut (half an escape sequence would be read as
    /// text).
    fn replay(&self) -> Vec<u8> {
        let (a, b) = self.kept.as_slices();
        let mut all = Vec::with_capacity(self.kept.len());
        all.extend_from_slice(a);
        all.extend_from_slice(b);
        if self.cut
            && let Some(nl) = all.iter().position(|b| *b == b'\n')
        {
            all.drain(..=nl);
        }
        all
    }

    /// The user closed the tab: the shell and its process group get the
    /// hangup a closed terminal gives (bash and zsh pass it on to their
    /// jobs), and the keeper lets go of the pty, so the kernel hangs up
    /// whatever else still has it. The reader, woken, kills the shell if it
    /// is still there half a second later.
    fn hang_up(&mut self) {
        self.hung = true;
        if self.pid != 0 {
            // SAFETY: the shell leads its own session and process group (setsid
            // at its start), and is not reaped yet (pid 0 once it is).
            unsafe {
                kill(-(self.pid as i32), SIGHUP);
                kill(self.pid as i32, SIGHUP);
            }
        }
        self.master = None;
        self.wake = None;
    }
}

#[derive(Default)]
struct State {
    shells: HashMap<u64, Arc<Mutex<Shell>>>,
    next_turn: u64,
    /// When the last shell ended (or the keeper started).
    empty_since: Option<Instant>,
    /// The keeper is ending: no new shells.
    exiting: bool,
}

type Shared = Arc<Mutex<State>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic on one thread must not take the shells with it.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A shell's number: random, so a number kept in a state file can never
/// name a shell of another keeper (a keeper that died and was started again
/// counts from nothing).
fn new_id(taken: &HashMap<u64, Arc<Mutex<Shell>>>) -> u64 {
    loop {
        let mut b = [0u8; 8];
        let random = File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_ok();
        if !random {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            b = ((t as u64) ^ (u64::from(std::process::id()) << 32) ^ taken.len() as u64).to_le_bytes();
        }
        // Kept below 2^53 so it reads the same anywhere a number is parsed.
        let id = u64::from_le_bytes(b) & ((1 << 53) - 1);
        if id != 0 && !taken.contains_key(&id) {
            return id;
        }
    }
}

/// The session launcher's start time (Linux: /proc's 22nd field), to tell it
/// from a later process that got the same pid. None elsewhere.
fn started(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit(')').next()?.split_whitespace().nth(19).map(str::to_string)
}

/// Whether `pid` is the session launcher: on Linux its command line names
/// `vergence-session` (a stale VERGENCE_SESSION_PID naming some other
/// process would tie the shells to that process's life instead).
fn is_launcher(pid: u32) -> bool {
    match std::fs::read(format!("/proc/{pid}/cmdline")) {
        // The program itself, or the script its interpreter runs (`sh
        // .../vergence-session`): not any argument (`vim vergence-session`).
        Ok(cmd) => {
            cmd.split(|b| *b == 0).take(2).any(|a| a.ends_with(b"/vergence-session") || a == b"vergence-session")
        }
        // No /proc (FreeBSD without it mounted): the pid alone.
        Err(_) => !Path::new("/proc/self").exists(),
    }
}

/// The runtime directory must be this user's alone: a directory others can
/// write to could hold a socket of theirs, and its shells' masters would be
/// handed to anyone who reached it.
fn private_dir(dir: &Path) -> bool {
    let Ok(m) = std::fs::symlink_metadata(dir) else { return false };
    // SAFETY: geteuid takes nothing and cannot fail.
    m.is_dir() && m.uid() == unsafe { geteuid() } && m.mode() & 0o077 == 0
}

/// The one program that may ask (Linux): the `vergence-term` installed
/// beside this keeper. Debug builds (the crate's own tests) may name another.
fn allowed_client() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("VERGENCE_TERM_KEEPER_CLIENT") {
        return Some(PathBuf::from(p));
    }
    Some(std::env::current_exe().ok()?.parent()?.join("vergence-term"))
}

/// Whether the program at the other end of `conn` is the allowed one: its
/// executable, as the kernel names it (SO_PEERCRED's pid, then /proc). A
/// program replaced on disk while it runs (an update) shows " (deleted)".
#[cfg(target_os = "linux")]
fn peer_allowed(conn: &UnixStream, allowed: &Path) -> bool {
    // struct ucred { pid_t pid; uid_t uid; gid_t gid; }; SOL_SOCKET 1, SO_PEERCRED 17.
    let mut buf = [0u8; 12];
    let mut len = buf.len() as u32;
    // SAFETY: a buffer of the size we pass; the fd is the stream's.
    let ok = unsafe { getsockopt(conn.as_raw_fd(), 1, 17, buf.as_mut_ptr().cast(), &mut len) } == 0;
    if !ok || len as usize != buf.len() {
        return false;
    }
    let pid = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe")) else { return false };
    let exe = exe.to_string_lossy();
    let allowed = allowed.to_string_lossy();
    exe == allowed || exe.strip_suffix(" (deleted)") == Some(&*allowed)
}

#[cfg(not(target_os = "linux"))]
fn peer_allowed(_conn: &UnixStream, _allowed: &Path) -> bool {
    // FreeBSD (not tested now): the same user, as checked before this.
    true
}

fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("vergence-term-keeper {} (wire {})", env!("CARGO_PKG_VERSION"), keep::VERSION);
        return;
    }
    let (Some(session), Some(path)) = (keep::session_pid(), keep::socket_path()) else {
        eprintln!("vergence-term-keeper: no {} or XDG_RUNTIME_DIR: not in a Vergence session", keep::SESSION_ENV);
        std::process::exit(2);
    };
    if !path.parent().is_some_and(private_dir) {
        eprintln!("vergence-term-keeper: the runtime directory is not this user's alone (0700): not starting");
        std::process::exit(1);
    }
    if !is_launcher(session) {
        eprintln!("vergence-term-keeper: {} ({session}) is not the session launcher: not starting", keep::SESSION_ENV);
        std::process::exit(1);
    }
    let session_started = started(session);
    // One keeper a session: the lock is held for the keeper's life, so two
    // started at once can't both take the socket.
    let lock_path = path.with_extension("lock");
    let Ok(lock_file) =
        std::fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(&lock_path)
    else {
        std::process::exit(1);
    };
    // SAFETY: a plain call on our own descriptor.
    if unsafe { flock(lock_file.as_raw_fd(), LOCK_EX_NB) } != 0 {
        return;
    }
    let Some(allowed) = allowed_client() else { std::process::exit(1) };
    let state: Shared = Arc::new(Mutex::new(State { empty_since: Some(Instant::now()), ..Default::default() }));
    if let Err(e) = listen(&path, &state, &allowed) {
        eprintln!("vergence-term-keeper: {}: {e}", path.display());
        std::process::exit(1);
    }
    watch(session, session_started, &path, &lock_path, &state, &allowed);
    drop(lock_file);
}

/// Listens on `path` (a socket left there is taken over: the lock says no
/// other keeper of this session runs), on a thread of its own.
fn listen(path: &Path, state: &Shared, allowed: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    // Only its owner may ask it anything (the runtime directory is the owner's too).
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    let (state, allowed) = (state.clone(), allowed.to_path_buf());
    std::thread::Builder::new().name("listen".into()).spawn(move || {
        for conn in listener.incoming().flatten() {
            let (state, allowed) = (state.clone(), allowed.clone());
            let _ = std::thread::Builder::new().name("conn".into()).spawn(move || serve(conn, &state, &allowed));
        }
    })?;
    Ok(())
}

/// Ends the keeper with the session (its launcher gone, or its pid now
/// another process's), or after IDLE with no shells. A socket someone
/// deleted is made again: the shells are still here, and a terminal must
/// be able to find them.
fn watch(session: u32, session_started: Option<String>, path: &Path, lock_path: &Path, state: &Shared, allowed: &Path) {
    loop {
        std::thread::sleep(Duration::from_secs(2));
        if !path.exists() && path.parent().is_some_and(private_dir) {
            let _ = listen(path, state, allowed);
        }
        // SAFETY: signal 0 only asks whether the process is there.
        let session_gone = unsafe { kill(session as i32, 0) } != 0 || started(session) != session_started;
        // Decided under the lock, and no shell is started after it.
        let idle = {
            let mut st = lock(state);
            let idle = st.empty_since.is_some_and(|t| t.elapsed() > IDLE) && st.shells.is_empty();
            st.exiting |= idle || session_gone;
            idle
        };
        if session_gone || idle {
            let _ = std::fs::remove_file(path);
            let _ = std::fs::remove_file(lock_path);
            if session_gone {
                end_all(state);
            }
            std::process::exit(0);
        }
    }
}

/// The session is over: every shell gets the hangup a closed terminal gives
/// (most shells pass it to their jobs), and what is left after a moment is killed.
fn end_all(state: &Shared) {
    let shells: Vec<Arc<Mutex<Shell>>> = lock(state).shells.values().cloned().collect();
    let signal = |sig: i32| {
        for s in &shells {
            let s = lock(s);
            if s.pid != 0 {
                // SAFETY: our own child, not yet reaped (pid 0 once it is).
                unsafe { kill(s.pid as i32, sig) };
            }
        }
    };
    signal(SIGHUP);
    std::thread::sleep(Duration::from_millis(500));
    signal(SIGKILL);
}

fn serve(conn: UnixStream, state: &Shared, allowed: &Path) {
    if !sock::same_user(&conn) || !peer_allowed(&conn, allowed) {
        return;
    }
    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
    let request = keep::read_request(&mut &conn).map_err(|e| e.to_string()).and_then(|f| Request::parse(&f));
    match request {
        Err(e) => {
            let _ = (&conn).write_all(&keep::header(&format!("err {e}")));
        }
        Ok(Request::List) => {
            let shells: Vec<(u64, Arc<Mutex<Shell>>)> =
                lock(state).shells.iter().map(|(id, s)| (*id, s.clone())).collect();
            let mut out = String::new();
            let mut n = 0;
            for (id, s) in shells {
                let s = lock(&s);
                if !s.hung {
                    out += &format!("{id} {} {}\n", s.pid, u8::from(s.client.is_some()));
                    n += 1;
                }
            }
            let _ = (&conn).write_all(&keep::header(&format!("list {n}")));
            let _ = (&conn).write_all(out.as_bytes());
        }
        Ok(Request::Open { cols, rows, cwd, program, args, env }) => {
            if lock(state).shells.len() >= MAX_SHELLS {
                let _ = (&conn).write_all(&keep::header("err too many shells"));
                return;
            }
            let (wake_r, wake_w) = match sock::pipe() {
                Ok(p) => p,
                Err(e) => {
                    let _ = (&conn).write_all(&keep::header(&format!("err {e}")));
                    return;
                }
            };
            let (master, mut child) = match keep::spawn_pty(&program, &args, cols, rows, cwd.as_deref(), true, &env) {
                Ok(p) => p,
                Err(e) => {
                    let _ = (&conn).write_all(&keep::header(&format!("err {e}")));
                    return;
                }
            };
            let (Ok(reader), Ok(copy)) = (master.try_clone(), master.try_clone()) else { return };
            let shell = Arc::new(Mutex::new(Shell {
                pid: child.id(),
                master: Some(copy),
                kept: VecDeque::new(),
                cut: false,
                client: None,
                hung: false,
                wake: Some(wake_w),
                tail: Vec::new(),
            }));
            let id = {
                let mut st = lock(state);
                if st.exiting {
                    drop(st);
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = (&conn).write_all(&keep::header("err the keeper is ending"));
                    return;
                }
                let id = new_id(&st.shells);
                st.shells.insert(id, shell.clone());
                st.empty_since = None;
                id
            };
            {
                let (shell, state) = (shell.clone(), state.clone());
                let _ = std::thread::Builder::new()
                    .name(format!("shell-{id}"))
                    .spawn(move || read_shell(id, reader, wake_r, child, &shell, &state));
            }
            hold(id, &shell, conn, false, state);
        }
        Ok(Request::Attach { id, cols, rows }) => {
            let shell = lock(state).shells.get(&id).cloned().filter(|s| !lock(s).hung);
            let Some(shell) = shell else {
                let _ = (&conn).write_all(&keep::header("gone"));
                return;
            };
            {
                let s = lock(&shell);
                // Never taken from a terminal that holds it.
                if s.client.is_some() {
                    let _ = (&conn).write_all(&keep::header("busy"));
                    return;
                }
                if let Some(m) = &s.master {
                    keep::set_size(m.as_raw_fd(), cols, rows, (0, 0));
                }
            }
            hold(id, &shell, conn, true, state);
        }
    }
}

/// Gives the shell to the terminal on `conn`: the answer with the master
/// beside it, the kept output if it attaches, then its output as it comes
/// (read_shell writes it). Then waits on the terminal's side: HANG_UP ends
/// the shell; the connection closing leaves it running.
fn hold(id: u64, shell: &Arc<Mutex<Shell>>, conn: UnixStream, attach: bool, state: &Shared) {
    let turn = {
        let mut st = lock(state);
        st.next_turn += 1;
        st.next_turn
    };
    {
        let mut s = lock(shell);
        // Taken in the moment since the check (two attaching at once): the first keeps it.
        if s.client.is_some() || s.hung {
            let _ = (&conn).write_all(&keep::header("busy"));
            return;
        }
        let Some(master) = s.master.as_ref().map(|m| m.as_raw_fd()) else { return };
        let kept = if attach { s.replay() } else { Vec::new() };
        let head = keep::header(&format!("ok {id} {} {}", s.pid, kept.len()));
        if sock::send_all(&conn, &head, &[master]).is_err() {
            return;
        }
        let _ = conn.set_write_timeout(Some(WRITE_TIMEOUT));
        if !kept.is_empty() && (&conn).write_all(&kept).is_err() {
            return;
        }
        let Ok(copy) = conn.try_clone() else { return };
        s.client = Some((turn, copy));
        if attach {
            // Full-screen programs (Claude Code, vim, htop) draw again for the
            // new terminal, whose screen holds only the replay.
            // SAFETY: a plain call on our own descriptor.
            let group = unsafe { tcgetpgrp(master) };
            if group > 0 {
                // SAFETY: a process group on this shell's own terminal.
                unsafe { kill(-group, SIGWINCH) };
            }
        }
    }
    let _ = conn.set_read_timeout(None);
    let mut b = [0u8; 1];
    let hang_up = loop {
        match (&conn).read(&mut b) {
            Ok(1) if b[0] == HANG_UP => break true,
            Ok(1) => continue,
            _ => break false,
        }
    };
    let mut s = lock(shell);
    if s.client.as_ref().map(|(t, _)| *t) == Some(turn) {
        s.client = None;
    }
    if hang_up {
        s.hang_up();
    }
}

/// Reads one shell's output until the pty ends or the shell is hung up:
/// kept, and written to the terminal holding it. Then the shell is reaped
/// and forgotten, and its terminal sees the end of its connection.
fn read_shell(
    id: u64,
    mut r: File,
    wake: std::os::fd::OwnedFd,
    mut child: Child,
    shell: &Arc<Mutex<Shell>>,
    state: &Shared,
) {
    let mut buf = vec![0u8; 65536];
    loop {
        // Waits on the pty and the wake pipe: a hang-up closes the pipe's other
        // end, and then this copy of the master is let go too, so with the
        // keeper's last copy gone the kernel hangs up the pty.
        match sock::poll_readable(&[Some(r.as_raw_fd()), Some(wake.as_raw_fd())], None) {
            Ok(ready) if ready.get(1) == Some(&true) => break,
            Ok(ready) if ready.first() == Some(&true) => {}
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        let n = match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            // EIO: nothing holds the pty's other side any more.
            Err(_) => break,
        };
        let mut s = lock(shell);
        s.keep(&buf[..n]);
        let gone = s.client.as_ref().is_some_and(|(_, c)| (&*c).write_all(&buf[..n]).is_err());
        if gone && let Some((_, c)) = s.client.take() {
            let _ = c.shutdown(Shutdown::Both);
        }
    }
    drop(r);
    // Hung up: the shell had its hangup; killed if still there after a moment.
    if lock(shell).hung {
        for _ in 0..10 {
            if matches!(child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Not reaped yet, so the pid is still the shell's: safe to kill.
        let _ = child.kill();
    }
    // From here the pid is not signaled again: once reaped, its number can
    // be another process's.
    let client = {
        let mut s = lock(shell);
        s.pid = 0;
        s.master = None;
        s.client.take()
    };
    if let Some((_, c)) = client {
        let _ = c.shutdown(Shutdown::Both);
    }
    let _ = child.wait();
    let mut st = lock(state);
    st.shells.remove(&id);
    if st.shells.is_empty() {
        st.empty_since = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> Shell {
        Shell {
            pid: 0,
            master: None,
            kept: VecDeque::new(),
            cut: false,
            client: None,
            hung: false,
            wake: None,
            tail: Vec::new(),
        }
    }

    #[test]
    fn a_clear_drops_what_came_before_even_split_across_reads() {
        let mut s = shell();
        s.keep(b"secret-token\r\n");
        s.keep(b"more\x1b[3J");
        assert_eq!(s.replay(), b"\x1b[3J");
        let mut s = shell();
        s.keep(b"secret-token\r\n\x1b[");
        s.keep(b"3Jafter");
        assert_eq!(s.replay(), b"\x1b[3Jafter", "a clear split across two reads");
        let mut s = shell();
        s.keep(b"old\x1b");
        s.keep(b"cnew");
        assert_eq!(s.replay(), b"\x1bcnew", "a reset split across two reads");
        let mut s = shell();
        s.keep(b"kept ");
        s.keep(b"as is");
        assert_eq!(s.replay(), b"kept as is");
    }

    #[test]
    fn a_cut_replay_starts_at_a_whole_line() {
        let mut s = shell();
        s.keep(&vec![b'x'; MAX_KEPT]);
        s.keep(b"\nline\n");
        assert!(s.cut);
        assert_eq!(s.replay(), b"line\n");
    }
}
