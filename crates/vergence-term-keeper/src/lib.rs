//! Shells that outlive Terminal's windows.
//!
//! A restart of the display server ends every app: each one's connection to
//! the server drops. A terminal's shells used to end with it, because the
//! terminal held their ptys and the kernel hangs up a pty whose master is
//! closed. The keeper (src/main.rs) holds them instead. It never connects to
//! the server, so a restart doesn't touch it, and it ends with the session:
//! the `vergence-session` launcher, whose pid is in [`SESSION_ENV`] and stays
//! the same across restarts.
//!
//! Terminal asks the keeper for a shell over a socket in the runtime
//! directory and gets back a copy of the pty's master (SCM_RIGHTS): it types,
//! resizes and reads the terminal's modes on that copy as on a pty of its
//! own. The keeper alone reads the output. It keeps the last [`MAX_KEPT`]
//! bytes and passes everything on to the terminal holding the shell. After a
//! restart a terminal attaches to the same shell and gets the kept output
//! first, then the live output.
//!
//! The wire, one connection per shell: the request (a u32 length, little
//! endian, then fields separated by NUL), the answer ([`HEADER`] bytes of
//! ASCII, padded with spaces, the master beside it), then the shell's output.
//! After its request the terminal writes only [`HANG_UP`], when the user
//! closes the tab. A connection that closes without it leaves the shell
//! running for the next terminal.
//!
//! Only the installed Terminal may ask, and a shell held by one terminal is
//! never handed to another (src/main.rs says how, and what that does and
//! doesn't keep out).
//!
//! **Shells after logging out** (a Terminal setting, off by default): the
//! keeper is then started with [`OUTLIVE_ARG`] and listens on a socket of the
//! user's, not the session's ([`user_socket_path`], in a private folder in
//! /tmp or [`TMPDIR_ENV`]: the runtime directory may be removed at logout,
//! /tmp is emptied at a reboot). It outlives the logout; a shell with a
//! process of root's on its terminal is hung up then all the same, and so is
//! every shell if the setting was turned off. The next login's Terminal finds it there (it looks
//! for the user's keeper first) and attaches as after a restart.
//!
//! This crate changes as rarely as possible: a new keeper means ending the
//! running one's shells. [`VERSION`] is the wire's. A keeper answers only
//! requests of its own version, and a terminal that meets another version
//! uses a pty of its own.

use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Read, Write},
    os::fd::{FromRawFd, OwnedFd},
    os::unix::{fs::OpenOptionsExt, net::UnixStream, process::CommandExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Duration,
};

use vergence_protocol::sock;

/// The wire's version: the first field of every request.
pub const VERSION: &str = "1";
/// The session launcher's pid (tools/vergence-session exports it). No keeper
/// without it: nothing would end the shells at logout.
pub const SESSION_ENV: &str = "VERGENCE_SESSION_PID";
/// The answer's length: ASCII, padded with spaces.
pub const HEADER: usize = 64;
/// The one byte a terminal sends after its request: the user closed the tab,
/// end the shell.
pub const HANG_UP: u8 = b'H';
/// Output kept per shell for a terminal that attaches later.
pub const MAX_KEPT: usize = 8 << 20;
/// The longest request taken (arguments and environment included).
pub const MAX_REQUEST: usize = 1 << 20;

/// What the keeper is started with to outlive the session (the setting).
pub const OUTLIVE_ARG: &str = "--outlive-session";

/// Whether a keeper this program starts outlives the session (Terminal's
/// "Keep shells running after logging out").
static OUTLIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Terminal's setting: a keeper started from now on outlives the session.
pub fn set_outlive(on: bool) {
    OUTLIVE.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// The setting as Terminal last read it.
pub fn outlive() -> bool {
    OUTLIVE.load(std::sync::atomic::Ordering::SeqCst)
}

/// Where the user keeper's folder is made instead of /tmp, as tmux takes
/// TMUX_TMPDIR: the display suite gives each of its sessions its own, so a
/// test's user keeper is never another test's, nor that of the person at
/// the machine.
pub const TMPDIR_ENV: &str = "VERGENCE_TERM_KEEPER_TMPDIR";

/// The socket of the keeper that outlives sessions: one per user, in a
/// folder of its own in /tmp, or in [`TMPDIR_ENV`] if that names a folder
/// by its full path (0700, the keeper refuses any other).
pub fn user_socket_path() -> PathBuf {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: geteuid takes nothing and cannot fail.
    let uid = unsafe { geteuid() };
    user_socket_in(std::env::var_os(TMPDIR_ENV).map(PathBuf::from), uid)
}

fn user_socket_in(tmp: Option<PathBuf>, uid: u32) -> PathBuf {
    let tmp = tmp.filter(|t| t.is_absolute()).unwrap_or_else(|| PathBuf::from("/tmp"));
    tmp.join(format!("vergence-term-keeper-{uid}/keeper.sock"))
}

/// Whether `dir` is this user's alone: a folder (not a link to one), ours,
/// with no access for anyone else.
pub fn private_folder(dir: &std::path::Path) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    let Ok(m) = std::fs::symlink_metadata(dir) else { return false };
    // SAFETY: geteuid takes nothing and cannot fail.
    m.is_dir() && m.uid() == unsafe { geteuid() } && m.permissions().mode() & 0o077 == 0
}

/// Whether the user keeper's folder can be used. With the setting on it is
/// made first (0700) if missing, as tmux makes /tmp/tmux-<uid>: /tmp starts
/// empty after a reboot, and only checking left the setting doing nothing
/// until something else made the folder. A name another user took first
/// still fails the check.
fn user_folder(dir: &std::path::Path, create: bool) -> bool {
    use std::os::unix::fs::DirBuilderExt;
    if create {
        let _ = std::fs::DirBuilder::new().mode(0o700).create(dir);
    }
    private_folder(dir)
}

/// Connects to `path`, giving up after two seconds (a socket whose listener
/// never takes connections would otherwise hold the caller forever). The
/// connect left waiting ends with its own thread.
fn connect_within(path: &std::path::Path) -> io::Result<UnixStream> {
    let (tx, rx) = std::sync::mpsc::channel();
    let path = path.to_path_buf();
    std::thread::Builder::new().name("keeper-connect".into()).spawn(move || {
        let _ = tx.send(UnixStream::connect(path));
    })?;
    rx.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| Err(io::Error::from(io::ErrorKind::TimedOut)))
}

/// The session launcher's pid, if this is a Vergence session.
pub fn session_pid() -> Option<u32> {
    std::env::var(SESSION_ENV).ok()?.trim().parse().ok().filter(|p| *p > 1)
}

/// The keeper's socket: one per session (a new login starts a new keeper,
/// even if the last one were somehow still there).
pub fn socket_path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)?;
    Some(dir.join(format!("vergence-term-keeper-{}.sock", session_pid()?)))
}

/// A request on the wire: its length, then the fields separated by NUL (no
/// field can hold one: arguments, paths and the environment can't).
pub fn encode(fields: &[String]) -> Vec<u8> {
    let body = fields.join("\0").into_bytes();
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend(body);
    out
}

/// Reads one request's fields.
pub fn read_request(r: &mut impl Read) -> io::Result<Vec<String>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_REQUEST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "request too long"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let text = String::from_utf8(body).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not UTF-8"))?;
    Ok(text.split('\0').map(str::to_string).collect())
}

/// What a terminal asks of the keeper.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// A new shell: `program` with `args`, on a terminal of cols x rows,
    /// started in `cwd` (if it is a folder), with exactly this environment.
    Open { cols: u16, rows: u16, cwd: Option<String>, program: String, args: Vec<String>, env: Vec<(String, String)> },
    /// A shell already running, after a restart: its kept output, then the
    /// live output; the terminal is cols x rows now.
    Attach { id: u64, cols: u16, rows: u16 },
    /// The shells running, and whether a terminal holds each.
    List,
}

impl Request {
    pub fn fields(&self) -> Vec<String> {
        let mut f = vec![VERSION.to_string()];
        match self {
            Request::Open { cols, rows, cwd, program, args, env } => {
                f.extend(["open".into(), cols.to_string(), rows.to_string(), cwd.clone().unwrap_or_default()]);
                f.push(program.clone());
                f.push(args.len().to_string());
                f.extend(args.iter().cloned());
                f.extend(env.iter().map(|(k, v)| format!("{k}={v}")));
            }
            Request::Attach { id, cols, rows } => {
                f.extend(["attach".into(), id.to_string(), cols.to_string(), rows.to_string()]);
            }
            Request::List => f.push("list".into()),
        }
        f
    }

    pub fn parse(f: &[String]) -> Result<Request, String> {
        if f.first().map(String::as_str) != Some(VERSION) {
            return Err(format!("version {} (this keeper speaks {VERSION})", f.first().map_or("none", |v| v)));
        }
        let num = |i: usize| -> Result<u64, String> {
            f.get(i).and_then(|v| v.parse().ok()).ok_or_else(|| format!("field {i} is not a number"))
        };
        let size = |i: usize| -> Result<u16, String> { Ok(num(i)?.clamp(1, 2000) as u16) };
        match f.get(1).map(String::as_str) {
            Some("open") => {
                let cwd = f.get(4).filter(|c| !c.is_empty()).cloned();
                let program = f.get(5).filter(|p| !p.is_empty()).cloned().ok_or("no program")?;
                let n = num(6)? as usize;
                let end = n.checked_add(7).filter(|e| *e <= f.len()).ok_or("fewer arguments than said")?;
                let args = f[7..end].to_vec();
                let env = f[end..]
                    .iter()
                    .filter_map(|e| e.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
                    .filter(|(k, _)| !k.is_empty())
                    .collect();
                Ok(Request::Open { cols: size(2)?, rows: size(3)?, cwd, program, args, env })
            }
            Some("attach") => Ok(Request::Attach { id: num(2)?, cols: size(3)?, rows: size(4)? }),
            Some("list") => Ok(Request::List),
            other => Err(format!("unknown request {other:?}")),
        }
    }
}

/// An answer's bytes: `text`, padded with spaces to [`HEADER`].
pub fn header(text: &str) -> [u8; HEADER] {
    let mut h = [b' '; HEADER];
    let b = text.as_bytes();
    let n = b.len().min(HEADER);
    h[..n].copy_from_slice(&b[..n]);
    h
}

/// A shell the keeper holds, as a terminal has it.
pub struct Kept {
    pub id: u64,
    /// The shell's process id (its folder is read by it).
    pub pid: u32,
    /// A copy of the pty's master: input, size and the terminal's modes.
    pub master: File,
    /// The shell's output arrives here; [`HANG_UP`] goes back.
    pub conn: UnixStream,
    /// How many of the first bytes read from `conn` are kept output, written
    /// before this terminal attached (it must not answer queries in them).
    pub replay: u64,
}

impl Kept {
    /// The user closed the tab: the keeper ends the shell.
    pub fn hang_up(&self) {
        let _ = (&self.conn).write_all(&[HANG_UP]);
    }
}

/// A shell in the keeper's list.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub id: u64,
    pub pid: u32,
    /// A terminal holds it now.
    pub attached: bool,
}

/// The keeper beside this program (vergence-term and it are installed
/// together), else the one on the PATH.
fn keeper_program() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("vergence-term-keeper")))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("vergence-term-keeper"))
}

/// Starts the keeper in a process session of its own (the same as the
/// server starts apps): no terminal, nothing of ours inherited, so it stays
/// when this program ends. Reaped here if it ends first.
fn start_keeper(outlive: bool) -> io::Result<()> {
    unsafe extern "C" {
        fn setsid() -> i32;
    }
    let mut cmd = Command::new(keeper_program());
    if outlive {
        cmd.arg(OUTLIVE_ARG);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe; a freshly forked child is not a group leader.
    unsafe {
        cmd.pre_exec(|| {
            setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    std::thread::Builder::new().name("keeper-reap".into()).spawn(move || {
        let _ = child.wait();
    })?;
    Ok(())
}

/// A connection to the keeper: the user's, if one outlived a session (its
/// shells are there, whatever the setting says now), else the session's, if
/// it runs (the setting changed during the session: it holds this session's
/// shells, and the change counts from the next keeper); started if neither
/// runs, the user's when the setting is on.
fn connect(start: bool) -> io::Result<UnixStream> {
    let session = socket_path().ok_or_else(|| io::Error::other(format!("no {SESSION_ENV} or XDG_RUNTIME_DIR")))?;
    let user = user_socket_path();
    // The user's folder only if it is ours alone (tmux's rule for its own
    // folder in /tmp): another user can make that name first, and a socket
    // of theirs that never answers would hold every Terminal up (security
    // pass, Dec 2026, finding 1). Not ours: as if there were no user keeper.
    let outlive = OUTLIVE.load(std::sync::atomic::Ordering::SeqCst);
    let user_ok = user.parent().is_some_and(|d| user_folder(d, outlive));
    if user_ok
        && let Ok(s) = connect_within(&user)
        && sock::same_user(&s)
    {
        return Ok(s);
    }
    let path = if outlive && user_ok && UnixStream::connect(&session).is_err() { user } else { session };
    // Whoever answers must be this user: the environment and every key typed
    // go to it (a runtime directory others could write to would let them
    // answer first; the keeper refuses one, but this side checks too).
    let mine = |s: UnixStream| {
        if sock::same_user(&s) { Ok(s) } else { Err(io::Error::other("the keeper's socket is another user's")) }
    };
    if let Ok(s) = connect_within(&path) {
        return mine(s);
    }
    if !start {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no keeper running"));
    }
    start_keeper(path == user_socket_path())?;
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(50));
        if let Ok(s) = UnixStream::connect(&path) {
            return mine(s);
        }
    }
    Err(io::Error::other("the keeper did not start"))
}

/// Reads the answer: exactly [`HEADER`] bytes (never into the output after
/// it), and the descriptor that came beside them.
fn answer(conn: &UnixStream) -> io::Result<(String, Option<OwnedFd>)> {
    let mut buf = [0u8; HEADER];
    let mut got = 0;
    let mut fds = VecDeque::new();
    while got < HEADER {
        let n = sock::recv_with_fds(conn, &mut buf[got..], &mut fds, 1)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the keeper closed the connection"));
        }
        got += n;
    }
    Ok((String::from_utf8_lossy(&buf).trim_end().to_string(), fds.pop_front()))
}

fn ask(request: &Request, start: bool) -> io::Result<UnixStream> {
    let conn = connect(start)?;
    conn.set_read_timeout(Some(Duration::from_secs(5)))?;
    (&conn).write_all(&encode(&request.fields()))?;
    Ok(conn)
}

/// "ok <id> <pid> <replay>" with the master: the shell. "gone": no such shell.
fn take(conn: UnixStream) -> io::Result<Option<Kept>> {
    let (text, fd) = answer(&conn)?;
    let mut w = text.split_whitespace();
    match w.next() {
        Some("ok") => {
            let mut n = || w.next().and_then(|v| v.parse::<u64>().ok());
            let (Some(id), Some(pid), Some(replay)) = (n(), n(), n()) else {
                return Err(io::Error::other(format!("the keeper said {text:?}")));
            };
            let fd = fd.ok_or_else(|| io::Error::other("no terminal came with the keeper's answer"))?;
            conn.set_read_timeout(None)?;
            Ok(Some(Kept { id, pid: pid as u32, master: File::from(fd), conn, replay }))
        }
        Some("gone") => Ok(None),
        Some("busy") => Err(io::Error::new(io::ErrorKind::WouldBlock, "another terminal holds that shell")),
        _ => Err(io::Error::other(format!("the keeper said {text:?}"))),
    }
}

/// A new shell held by the keeper (started if need be).
pub fn open(
    program: &str,
    args: &[String],
    cols: u16,
    rows: u16,
    cwd: Option<&str>,
    env: &[(String, String)],
) -> io::Result<Kept> {
    let request = Request::Open {
        cols,
        rows,
        cwd: cwd.map(str::to_string),
        program: program.to_string(),
        args: args.to_vec(),
        env: env.to_vec(),
    };
    take(ask(&request, true)?)?.ok_or_else(|| io::Error::other("the keeper started no shell"))
}

/// The shell `id`, if the keeper still has it (None: it ended, or no keeper).
/// A shell another terminal holds is never handed over; one whose terminal
/// is only now going (a restart) is free a moment later, so a busy answer is
/// asked again for a second.
pub fn attach(id: u64, cols: u16, rows: u16) -> io::Result<Option<Kept>> {
    for _ in 0..5 {
        match ask(&Request::Attach { id, cols, rows }, false).and_then(take) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(200)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => return other,
        }
    }
    Err(io::Error::other("another terminal holds that shell"))
}

/// The keeper's shells; none if no keeper runs (it is not started for this).
pub fn list() -> Vec<Listed> {
    let Ok(conn) = ask(&Request::List, false) else { return Vec::new() };
    let Ok((text, _)) = answer(&conn) else { return Vec::new() };
    if !text.starts_with("list") {
        return Vec::new();
    }
    let mut rest = String::new();
    if (&conn).take(1 << 20).read_to_string(&mut rest).is_err() {
        return Vec::new();
    }
    rest.lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            Some(Listed { id: f.next()?.parse().ok()?, pid: f.next()?.parse().ok()?, attached: f.next()? == "1" })
        })
        .collect()
}

// The pty itself, straight from the operating system: open a master, start
// the program on its slave as a new session with the slave as its
// controlling terminal. Used by the keeper, and by Terminal for the ptys it
// keeps itself (a terminal started to be measured, a program run with -e).

unsafe extern "C" {
    fn posix_openpt(flags: i32) -> i32;
    fn grantpt(fd: i32) -> i32;
    fn unlockpt(fd: i32) -> i32;
    fn ptsname(fd: i32) -> *const std::ffi::c_char;
    fn setsid() -> i32;
    fn signal(signum: i32, handler: usize) -> usize;
    fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
}

const O_RDWR: i32 = 2;
// Close-on-exec: the master must not be handed down to the programs started
// on it. Without it every shell held its own terminal's master (and those of
// the tabs opened before it), so a killed terminal's programs never saw the
// hangup and ran on (found in Terminal's stress test).
#[cfg(target_os = "freebsd")]
const O_CLOEXEC: i32 = 0x0010_0000;
#[cfg(not(target_os = "freebsd"))]
const O_CLOEXEC: i32 = 0o2_000_000;
#[cfg(target_os = "freebsd")]
const O_NOCTTY: i32 = 0x8000;
#[cfg(not(target_os = "freebsd"))]
const O_NOCTTY: i32 = 0o400;
#[cfg(target_os = "freebsd")]
const TIOCSCTTY: std::ffi::c_ulong = 0x2000_7461; // _IO('t', 97)
#[cfg(not(target_os = "freebsd"))]
const TIOCSCTTY: std::ffi::c_ulong = 0x540e;
#[cfg(target_os = "freebsd")]
const TIOCSWINSZ: std::ffi::c_ulong = 0x8008_7467; // _IOW('t', 103, struct winsize)
#[cfg(not(target_os = "freebsd"))]
const TIOCSWINSZ: std::ffi::c_ulong = 0x5414;

#[repr(C)]
struct Winsize {
    rows: u16,
    cols: u16,
    xpixel: u16,
    ypixel: u16,
}

/// Starts `program` with `args` on a new pty of cols x rows, in `cwd` if it
/// is a folder. `clear_env`: the environment is exactly `env` (the keeper
/// starts shells with the terminal's); otherwise `env` is added to this
/// program's. Returns the master and the program's process.
pub fn spawn_pty(
    program: &str,
    args: &[String],
    cols: u16,
    rows: u16,
    cwd: Option<&str>,
    clear_env: bool,
    env: &[(String, String)],
) -> io::Result<(File, Child)> {
    // SAFETY: plain calls on a descriptor we own; checked below.
    let fd = unsafe { posix_openpt(O_RDWR | O_NOCTTY | O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a descriptor just opened, owned from here on.
    let master = unsafe { File::from_raw_fd(fd) };
    if unsafe { grantpt(fd) } != 0 || unsafe { unlockpt(fd) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // ptsname answers in one buffer shared by the whole process, so two
    // threads asking at once could read each other's name, or half of
    // one: a shell then started on the wrong terminal, or the open below
    // failed on "/dev/pts/" (seen on FreeBSD). One at a time,
    // and the name is copied before the next may ask.
    static NAMING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let name = {
        let _one = NAMING.lock().unwrap_or_else(|e| e.into_inner());
        let name = unsafe { ptsname(fd) };
        if name.is_null() {
            return Err(io::Error::last_os_error());
        }
        unsafe { std::ffi::CStr::from_ptr(name) }.to_string_lossy().into_owned()
    };
    // O_NOCTTY: if we are a session leader with no terminal (started by a
    // launcher that called setsid, as the keeper is), opening the slave would
    // make it OUR controlling terminal, and the shell's TIOCSCTTY would then
    // fail (EPERM).
    let slave = std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(&name)?;
    set_size(fd, cols, rows, (0, 0));
    let mut cmd = Command::new(program);
    // Where it starts: a restored tab's directory, if it is still there.
    if let Some(dir) = cwd.filter(|d| std::path::Path::new(d).is_dir()) {
        cmd.current_dir(dir);
    }
    if clear_env {
        cmd.env_clear();
    }
    cmd.args(args)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            // The signals a terminal's programs are ended and interrupted by are
            // theirs to take: if this process was started ignoring any of them
            // (under `nohup`, by a launcher), its programs are not to be born
            // ignoring them too. One that ignored the hangup would run on after
            // its terminal was gone (as under a server started with nohup).
            // Hangup, interrupt, quit, terminate; 0 is the default action.
            for number in [1, 2, 3, 15] {
                signal(number, 0);
            }
            // A new session, with the terminal (now fd 0) as its controlling terminal.
            if setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            if ioctl(0, TIOCSCTTY, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = cmd.spawn()?;
    Ok((master, child))
}

/// The size the program on pty master `fd` is told: cells, and the text
/// area in pixels (0 where not known), as TIOCGWINSZ reads it.
pub fn set_size(fd: i32, cols: u16, rows: u16, (xpixel, ypixel): (u16, u16)) {
    let ws = Winsize { rows, cols, xpixel, ypixel };
    // SAFETY: a winsize the kernel only reads.
    unsafe { ioctl(fd, TIOCSWINSZ, &ws as *const Winsize) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_keepers_folder() {
        let at = |t: Option<&str>| user_socket_in(t.map(PathBuf::from), 1000);
        assert_eq!(at(None), PathBuf::from("/tmp/vergence-term-keeper-1000/keeper.sock"));
        assert_eq!(at(Some("/w/3/tmp")), PathBuf::from("/w/3/tmp/vergence-term-keeper-1000/keeper.sock"));
        // Not a full path: /tmp, as if unset.
        assert_eq!(at(Some("tmp")), at(None));
        assert_eq!(at(Some("")), at(None));
    }

    #[test]
    fn requests_survive_the_wire() {
        let open = Request::Open {
            cols: 80,
            rows: 24,
            cwd: Some("/tmp/two words".into()),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "echo a=b; echo\nnext".into()],
            env: vec![("TERM".into(), "xterm-256color".into()), ("EMPTY".into(), String::new())],
        };
        for r in [open, Request::Attach { id: 7, cols: 100, rows: 30 }, Request::List] {
            let bytes = encode(&r.fields());
            let back = read_request(&mut bytes.as_slice()).unwrap();
            assert_eq!(Request::parse(&back), Ok(r));
        }
    }

    #[test]
    fn another_version_or_a_bad_request_is_refused() {
        let mut f = Request::List.fields();
        f[0] = "2".into();
        assert!(Request::parse(&f).unwrap_err().contains("version 2"));
        let short =
            vec![VERSION.to_string(), "open".into(), "80".into(), "24".into(), String::new(), "sh".into(), "3".into()];
        assert!(Request::parse(&short).is_err());
        let mut long = (MAX_REQUEST as u32 + 1).to_le_bytes().to_vec();
        long.extend([0u8; 8]);
        assert!(read_request(&mut long.as_slice()).is_err());
    }

    #[test]
    fn a_header_is_padded_and_cut() {
        assert_eq!(&header("ok 1 2 3")[..9], b"ok 1 2 3 ");
        assert_eq!(header(&"x".repeat(100)).len(), HEADER);
    }
}

#[cfg(test)]
mod folder_tests {
    use std::os::unix::fs::PermissionsExt;

    /// The user's keeper folder is used only if it is ours alone: open to
    /// others, or a link, it is passed over (security pass, Dec 2026, finding 1).
    #[test]
    fn only_a_private_folder_of_ours_is_used() {
        let base = std::env::temp_dir().join(format!("vg-keeper-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let mine = base.join("mine");
        std::fs::create_dir(&mine).unwrap();
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(super::private_folder(&mine));
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!super::private_folder(&mine));
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link = base.join("link");
        std::os::unix::fs::symlink(&mine, &link).unwrap();
        assert!(!super::private_folder(&link));
        assert!(!super::private_folder(&base.join("none")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_setting_on_makes_a_missing_folder_and_only_that() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("vg-keeper-make-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let dir = base.join("keeper");
        // The setting off: nothing made.
        assert!(!super::user_folder(&dir, false));
        assert!(!dir.exists());
        // On, after a reboot emptied /tmp: made, private, used.
        assert!(super::user_folder(&dir, true));
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        // One already there that others can reach is left as it is, unused.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!super::user_folder(&dir, true));
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o755);
        // Nor is a link followed.
        let link = base.join("link");
        std::os::unix::fs::symlink(&base, &link).unwrap();
        assert!(!super::user_folder(&link, true));
        let _ = std::fs::remove_dir_all(&base);
    }
}
