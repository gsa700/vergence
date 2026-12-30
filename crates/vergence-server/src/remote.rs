//! Vergence Remote's socket (remote milestone 1, step 3).
//! Beside the bus, the server listens on
//! `$XDG_RUNTIME_DIR/vergence-remote-<display>` (owner only, the same user
//! only, as the bus); `vergence-remote`, run by SSH for a viewer, connects
//! and speaks Vergence Remote's own protocol (crates/vergence-remote,
//! docs/remote-protocol.md). On this local leg frames go uncompressed:
//! `vergence-remote` compresses them before they go out on SSH, so the
//! compositor's loop never spends its time on that.
//!
//! The screen's stream is a channel of its own, never the agent interface
//! (the agent layer is frozen); only the Dockworker's tile (drm.rs) is
//! shared machinery. Each connection: a thread reading the viewer's
//! messages (handed to the main loop on a channel), a thread writing what
//! the main loop gives it. A few frames may be in flight, as many as the link
//! carries without a line forming (remote_flow.rs, from the viewer's Acks);
//! until there is room for the next the view is not drawn, and whatever
//! changed meanwhile is merged into it.
//!
//! Who comes in unasked: the installed `vergence-remote` started under the
//! system's sshd, root's (SSH with the session's own user's key is the
//! person); the tile always shows, with the address it came from. Anything
//! else that reaches the socket (any program of the same user, on this
//! machine) is asked about at the desk before it sees a pixel or sends a key,
//! and refused where nobody can answer (locked, no monitors). Its name on the
//! tile is its own word: format characters are taken out of it.
//!
//! What that does not stop. Whether the process called sshd is sshd, only
//! root can see, so vdm is asked (vergence_dm::sshd). Where vdm does not run,
//! or is an older one, root's process of that name is taken for it, or a
//! machine with nobody at it could not be reached without vdm: a program of
//! the user's that may use sudo can then pose as sshd. And with vdm too, a
//! program that can write the user's authorized_keys can log in by SSH as the
//! person does.

use crate::wake::InsertMarked;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc;

use smithay::reexports::calloop::channel;
use vergence_remote::clip::Queue;
use vergence_remote::proto::{self, Encoding, Frame, Rect, ToHost, ToViewer};
use vergence_sysinfo::procs::Identity;

use crate::Server;

/// What the connections' threads tell the main loop.
pub enum Event {
    /// `ssh`: the SSH client's address, when the connection is the installed
    /// vergence-remote started under sshd.
    Opened {
        conn: u32,
        writer: mpsc::Sender<Vec<u8>>,
        program: String,
        ssh: Option<String>,
        /// The connection itself, to hand a pipe over on (remote_files).
        stream: Option<UnixStream>,
        /// The clipboard's messages handed to `writer` and not written yet.
        clips: Queue,
        /// The sessions it is in and is seen from (vergence_remote::chain).
        from: Vec<String>,
    },
    Message {
        conn: u32,
        msg: ToHost,
    },
    Closed {
        conn: u32,
        why: String,
    },
}

#[derive(Default)]
pub struct Remotes {
    pub conns: Vec<Conn>,
    pub path: Option<PathBuf>,
    /// This session's number, and where it is kept with its viewers' for the
    /// Remote windows in it (vergence_remote::chain), once the socket was open.
    chain: Option<(String, PathBuf)>,
    /// The accepting thread's go-on flag, while the socket is open.
    open: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// A remote view is being drawn now (drm.rs): behind the curtain it
    /// draws the session, not the lock (decor.rs).
    pub drawing: bool,
    /// A remote viewer's input is being handled now: it passes the curtain
    /// (lock.rs `locked_for_input`).
    pub passing: bool,
    /// A session with no monitors: the size its viewer's window asked for
    /// and when, to give the screen once it has held for a moment.
    screen_want: Option<((u32, u32), std::time::Instant)>,
    /// That screen has a size its viewer chose, not its window's.
    chosen: bool,
    /// The clipboard is being set to what this connection's viewer has copied:
    /// not said back to it.
    pub clip_from: Option<u32>,
}

pub struct Conn {
    pub id: u32,
    /// Its remote view (drm.rs), once it said Hello.
    pub view: Option<u32>,
    writer: mpsc::Sender<Vec<u8>>,
    /// The frames on their way to it, and whether there is room for another.
    flow: crate::remote_flow::Flow,
    seq: u32,
    program: String,
    /// Where it came from: the SSH client's address, or None for a local
    /// program (asked about at the desk).
    ssh: Option<String>,
    /// The sessions its viewer is in and is seen from, by number.
    from: Vec<String>,
    /// Let in: through SSH, or the person said yes.
    allowed: bool,
    /// The size it wants for the desktop of a session with no monitors, if
    /// not its window's.
    desktop: Option<(u32, u32)>,
    /// That is its room, drawn with the window's pixels, not at scale 1.
    sharp: bool,
    /// Its window's pixels and scale, as last said.
    window: ((u32, u32), f32),
    /// It listens to the session's sound, and sees nothing: no viewer, and
    /// gone when the last of those goes.
    listens: bool,
    /// It carries files for this viewer's connection, and goes with it.
    pub carries: Option<u32>,
    stream: Option<UnixStream>,
    /// Its Hello, kept while the person is asked.
    waiting: Option<ToHost>,
    /// The clipboard shared with it (remote_clip.rs).
    pub clip: crate::remote_clip::Clip,
    /// The pointer's shape as last told, once its own pointer takes it.
    shape: Option<u16>,
    /// Keys and mouse buttons this viewer holds down here: let go when it
    /// goes, so no key stays down on this machine (a Ctrl held across a
    /// disconnect turned Shift+F into Find).
    keys_down: Vec<u32>,
    buttons_down: Vec<u32>,
}

impl Conn {
    /// Whether this input of the viewer's goes on to the session, noting what
    /// it holds down (to let go of when it goes). While the elevation prompt
    /// is up (`prompt`) nothing does, for that is answered at the machine,
    /// but the letting go of what was down before it: a Ctrl whose release
    /// was dropped would stay down here once the prompt has gone.
    fn takes(&mut self, msg: &ToHost, prompt: bool) -> bool {
        let (held, code, pressed) = match *msg {
            ToHost::Key { code, pressed } => (&mut self.keys_down, code, pressed),
            ToHost::Button { code, pressed } => (&mut self.buttons_down, code, pressed),
            _ => return !prompt,
        };
        let was = held.contains(&code);
        if !pressed {
            held.retain(|h| *h != code);
            return was || !prompt;
        }
        if prompt {
            return false;
        }
        if !was {
            held.push(code);
        }
        true
    }
}

/// desktop.toml's `[remote] enabled`: whether Vergence Remote may reach this
/// computer (Privacy > Remote; off by default). Read at most
/// once a second.
pub fn enabled() -> bool {
    static CACHE: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, v)) = *cache
        && t.elapsed() < std::time::Duration::from_secs(1)
    {
        return v;
    }
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    let v = text
        .parse::<toml::Table>()
        .ok()
        .and_then(|t| t.get("remote").and_then(|r| r.get("enabled")).and_then(|v| v.as_bool()))
        .unwrap_or(false);
    *cache = Some((std::time::Instant::now(), v));
    v
}

/// The socket opened or closed to follow the setting (the dock's tick, once
/// a second): off, there is no socket at all, and any connection ends.
pub fn follow_setting(state: &mut Server) {
    let on = enabled();
    if on && state.remote.open.is_none() {
        listen(state);
    } else if !on && state.remote.open.is_some() {
        unlisten(state);
    }
}

fn unlisten(state: &mut Server) {
    if let Some(flag) = state.remote.open.take() {
        flag.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(path) = state.remote.path.take() {
        // The accepting thread wakes on a connection, sees the flag, and ends.
        let _ = UnixStream::connect(&path);
        let _ = std::fs::remove_file(&path);
    }
    while let Some(c) = state.remote.conns.pop() {
        send(&c.writer, &ToViewer::Bye { reason: TURNED_OFF.into() });
        state.remote_left(c);
    }
    if state.lock.curtain {
        state.curtain_to_lock();
    }
    tracing::info!("remote: off (Privacy > Remote)");
}

/// What a socket's threads say, unless Remote was turned off since. A
/// connection can have waited for vdm until then, unknown to unlisten: its
/// viewer is told and never let in. Nor is anything it says taken for a
/// connection of the next socket's, which counts from 1 again.
fn still_open(e: Event, open: &std::sync::atomic::AtomicBool) -> Option<Event> {
    if open.load(std::sync::atomic::Ordering::Relaxed) {
        return Some(e);
    }
    if let Event::Opened { writer, .. } = &e {
        send(writer, &ToViewer::Bye { reason: TURNED_OFF.into() });
    }
    None
}

const TURNED_OFF: &str = "Vergence Remote was turned off on this computer";

pub fn listen(state: &mut Server) {
    if !enabled() {
        return;
    }
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        return tracing::warn!("remote: no XDG_RUNTIME_DIR");
    };
    let path = vergence_remote::socket_for(&runtime, &state.session_name);
    if UnixStream::connect(&path).is_ok() {
        return tracing::warn!("remote: {} belongs to a running server", path.display());
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => return tracing::warn!("remote: {}: {e}", path.display()),
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    let (tx, rx) = channel::channel::<Event>();
    let open = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let listening = open.clone();
    let res = state.loop_handle.insert_marked(rx, move |ev, _, state| {
        if let channel::Event::Msg(e) = ev
            && let Some(e) = still_open(e, &listening)
        {
            state.remote_event(e);
        }
    });
    if let Err(e) = res {
        return tracing::warn!("remote: {e}");
    }
    let ours = crate::control::our_uid();
    state.remote.open = Some(open.clone());
    std::thread::spawn(move || {
        let mut next = 1u32;
        for stream in listener.incoming().flatten() {
            if !open.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            if crate::control::peer_uid(&stream) != Some(ours) {
                tracing::warn!("remote: a connection from another user, refused");
                continue;
            }
            let pid = crate::control::peer_pid(&stream);
            let program = pid
                .and_then(vergence_dm::elevate::program_path)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "?".into());
            // Its start too, before it can say anything: a later process with
            // the same number is not the one that connected.
            let peer = pid.and_then(|p| Some((p, vergence_sysinfo::procs::identity(p)?.started)));
            let (conn, tx) = (next, tx.clone());
            next = next.wrapping_add(1).max(1);
            std::thread::spawn(move || serve(conn, stream, program, peer, tx));
        }
    });
    tracing::info!("remote {}", path.display());
    state.remote.path = Some(path);
    // The number it had, where the server was started again within the session
    // or Remote was off for a while: viewers from here may still be connected
    // elsewhere, and gave that one.
    let file = vergence_remote::chain::file(&runtime, &state.session_name);
    let had = std::fs::read_to_string(&file).ok().and_then(|s| vergence_remote::chain::ids(&s).into_iter().next());
    state.remote.chain = Some((had.unwrap_or_else(crate::session_id), file));
    state.remote_chain();
    // Started at a size its viewer chose (vergence-remote), and again so at
    // each restart of the server within the session.
    state.remote.chosen = crate::monitorless() && std::env::var_os("VERGENCE_DESKTOP_CHOSEN").is_some();
}

/// One connection's reading side (and its writer thread).
/// The SSH client's address, if `pid` is the installed vergence-remote (the
/// one beside this server) with the system's sshd among its parents; "SSH" if
/// its environment does not say the address (its own word: sshd set it, but
/// the login may have changed it since).
fn through_ssh((pid, started): (u32, u64)) -> Option<String> {
    let ours = std::env::current_exe().ok()?.parent()?.join("vergence-remote");
    let theirs = vergence_dm::elevate::program_path(pid)?;
    if std::fs::canonicalize(&theirs).ok()? != std::fs::canonicalize(&ours).ok()? {
        return None;
    }
    let identity = vergence_sysinfo::procs::identity;
    let (above, sshd) = under_sshd(pid, std::process::id(), identity)?;
    if identity(pid)?.started.abs_diff(started) > 1 {
        return None;
    }
    // Whether that is sshd and not something else of root's called so (sudo
    // through a link), only root can see: vdm, where it runs.
    let q = vergence_dm::sshd::Question { pid, started, above, above_started: sshd.started };
    if vergence_dm::sshd::ask(q) == vergence_dm::sshd::Said::No {
        tracing::warn!("remote: vdm says process {above}, {:?}, is not the system's sshd", sshd.name);
        return None;
    }
    let env = vergence_sysinfo::procs::details(pid).env;
    let from = env
        .iter()
        .find_map(|e| e.strip_prefix("SSH_CONNECTION="))
        .and_then(|v| v.split_whitespace().next())
        .filter(|a| a.parse::<std::net::IpAddr>().is_ok())
        .map(str::to_string);
    Some(from.unwrap_or_else(|| "SSH".into()))
}

/// Root's sshd among the parents of `pid`, by its name, if there is one. Its
/// process that runs as the user who logged in does not count, nor any other
/// of that user's: a process's name is its file's, so any program can be
/// called sshd. Each connection has one of root's above that one. A program
/// started in this session (`ours`, the server, is above it) is no login,
/// whatever is above the session: one with no monitors was itself started by
/// an SSH login.
fn under_sshd(pid: u32, ours: u32, identity: impl Fn(u32) -> Option<Identity>) -> Option<(u32, Identity)> {
    let mut p = pid;
    for _ in 0..16 {
        if p == ours {
            return None;
        }
        let id = identity(p)?;
        // OpenSSH's per-connection process is "sshd-session" since 9.8, "sshd" before.
        if id.uid == 0 && (id.name == "sshd" || id.name == "sshd-session" || id.name.starts_with("sshd:")) {
            return Some((p, id));
        }
        if id.ppid <= 1 {
            return None;
        }
        p = id.ppid;
    }
    None
}

/// Local connections let in unasked: only in a session started without
/// monitors (a test session, or one a test started for its viewer) whose
/// environment said so when it started (`VERGENCE_REMOTE_LOCAL=allow`: the
/// display suite's). Read once, at start: no program can turn it on for a
/// running session, and a session on monitors never honors it.
fn local_allowed() -> bool {
    static ALLOWED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ALLOWED.get_or_init(|| crate::headless() && std::env::var("VERGENCE_REMOTE_LOCAL").as_deref() == Ok("allow"))
}

/// Whether a viewer that came from `place` (its SSH address) is looking.
fn viewed_from(conns: &[Conn], place: &Option<String>) -> bool {
    conns.iter().any(|c| c.view.is_some() && c.ssh == *place)
}

/// A viewer's name as the tile shows it: no control or format characters
/// (bidi overrides, invisible ones), at most 40 characters.
fn clean_name(name: &str) -> String {
    let s = vergence_types::plain(name, 40);
    if s.is_empty() { "Remote viewer".into() } else { s }
}

fn serve(conn: u32, stream: UnixStream, program: String, peer: Option<(u32, u64)>, tx: channel::Sender<Event>) {
    let Ok(mut w) = stream.try_clone() else { return };
    let whole = stream.try_clone().ok();
    let mut r = std::io::BufReader::new(stream);
    if let Err(e) = proto::write_opening(&mut w).map_err(proto::Error::Io).and_then(|_| proto::read_opening(&mut r)) {
        let _ = tx.send(Event::Closed { conn, why: e.to_string() });
        return;
    }
    // Only for one that speaks: vergence-remote looks for the session by
    // connecting, several times, and vdm need not be asked about those.
    let ssh = peer.and_then(through_ssh);
    let from = peer.map(|(pid, _)| vergence_remote::chain::from_args(&vergence_sysinfo::procs::details(pid).args));
    let from = from.unwrap_or_default();
    let (wtx, wrx) = mpsc::channel::<Vec<u8>>();
    let clips = Queue::default();
    let written = clips.clone();
    std::thread::spawn(move || {
        for bytes in wrx {
            if w.write_all(&bytes).and_then(|_| w.flush()).is_err() {
                break;
            }
            if ToViewer::is_clip(&bytes) {
                written.written();
            }
        }
        let _ = w.shutdown(std::net::Shutdown::Both);
    });
    if tx.send(Event::Opened { conn, writer: wtx, program, ssh, stream: whole, clips, from }).is_err() {
        return;
    }
    loop {
        match ToHost::read(&mut r) {
            Ok(msg) => {
                if tx.send(Event::Message { conn, msg }).is_err() {
                    return;
                }
            }
            Err(e) => {
                let why = match e {
                    proto::Error::Io(ref io) if io.kind() == std::io::ErrorKind::UnexpectedEof => "gone".into(),
                    e => e.to_string(),
                };
                let _ = tx.send(Event::Closed { conn, why });
                return;
            }
        }
    }
}

fn send(writer: &mpsc::Sender<Vec<u8>>, m: &ToViewer) {
    let mut b = Vec::new();
    if m.write(&mut b).is_ok() {
        let _ = writer.send(b);
    }
}

fn host_name() -> String {
    let mut buf = [0u8; 256];
    unsafe extern "C" {
        fn gethostname(name: *mut std::ffi::c_char, len: usize) -> i32;
    }
    // SAFETY: gethostname(3) into a buffer of its length.
    if unsafe { gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return "this computer".into();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

impl Server {
    pub fn remote_event(&mut self, e: Event) {
        match e {
            Event::Opened { conn, writer, program, ssh, stream, clips, from } => {
                match &ssh {
                    Some(from) => tracing::info!("remote: connection {conn} ({program}) through SSH from {from}"),
                    None => tracing::info!("remote: connection {conn} ({program}), not through SSH: to be asked"),
                }
                self.remote.conns.push(Conn {
                    id: conn,
                    view: None,
                    clip: crate::remote_clip::Clip::new(writer.clone(), clips),
                    writer,
                    flow: Default::default(),
                    seq: 0,
                    program,
                    from,
                    allowed: ssh.is_some() || local_allowed(),
                    ssh,
                    desktop: None,
                    sharp: false,
                    listens: false,
                    carries: None,
                    stream,
                    window: ((1280, 720), 1.0),
                    waiting: None,
                    shape: None,
                    keys_down: Vec::new(),
                    buttons_down: Vec::new(),
                });
            }
            Event::Closed { conn, why } => {
                tracing::info!("remote: connection {conn} closed ({why})");
                self.remote_close(conn);
            }
            Event::Message { conn, msg } => self.remote_message(conn, msg),
        }
    }

    fn remote_message(&mut self, conn: u32, msg: ToHost) {
        let Some(c) = self.remote.conns.iter().position(|c| c.id == conn) else { return };
        // Said before Hello, and only kept here: nothing comes of it until then.
        if let ToHost::Desktop { width, height } = msg {
            self.remote.conns[c].desktop = Some((width.clamp(640, 8192), height.clamp(400, 8192)));
            return;
        }
        if msg == ToHost::Sharp {
            self.remote.conns[c].sharp = true;
            return;
        }
        if msg == ToHost::Listen {
            return self.remote_listen(c);
        }
        if let ToHost::Files { ticket, gives } = msg {
            return self.remote_files(c, ticket, gives);
        }
        // Shown here already, near or far: it would be a picture in itself.
        if matches!(msg, ToHost::Hello { .. })
            && let Some((own, _)) = &self.remote.chain
            && self.remote.conns[c].from.contains(own)
        {
            tracing::info!("remote: connection {conn} comes from where this session is shown: refused");
            let writer = self.remote.conns[c].writer.clone();
            // Its viewer's own session comes first: opened in itself, by another name.
            let (text, reason) = if self.remote.conns[c].from.first() == Some(own) {
                ("This is the computer you are using".into(), "Showing it here would put its screen inside itself")
            } else {
                let text = format!("{} is viewing this computer", host_name());
                (text, "Showing it here would put each screen inside the other")
            };
            send(&writer, &ToViewer::Notice { text });
            send(&writer, &ToViewer::Bye { reason: reason.into() });
            return self.remote_close(conn);
        }
        // Not let in yet: its Hello waits for the person's answer; nothing
        // else counts until then.
        if !self.remote.conns[c].allowed {
            if let ToHost::Hello { name, .. } = &msg
                && self.remote.conns[c].waiting.is_none()
            {
                let program = self.remote.conns[c].program.clone();
                let shown = clean_name(name);
                self.remote.conns[c].waiting = Some(msg.clone());
                if !self.remote_ask(conn, program, shown) {
                    let writer = self.remote.conns[c].writer.clone();
                    send(&writer, &ToViewer::Bye { reason: "not allowed at this computer".into() });
                    self.remote_close(conn);
                }
            } else if matches!(msg, ToHost::Bye) {
                self.remote_close(conn);
            }
            return;
        }
        match msg {
            ToHost::Hello { name, width, height, screen, scale }
                if self.remote.conns[c].view.is_none()
                    && !self.remote.conns[c].listens
                    && self.remote.conns[c].carries.is_none() =>
            {
                // The tile's name: its own word, cleaned, and where it came from.
                let name = match &self.remote.conns[c].ssh {
                    Some(from) => format!("{} ({from})", clean_name(&name)),
                    None => format!("{} (a program here)", clean_name(&name)),
                };
                // No screen there, but one waiting for the screens to come on:
                // with nobody at the desk, only this viewer can wake them.
                if crate::drm::screen_waits(self, &screen) {
                    self.energy_activity();
                }
                let screens: Vec<(String, u32, u32)> = self
                    .space
                    .outputs()
                    .map(|o| {
                        let g = self.space.output_geometry(o).unwrap_or_default();
                        (o.name(), g.size.w.max(0) as u32, g.size.h.max(0) as u32)
                    })
                    .collect();
                // The main screen: the one at the layout's origin, else the first.
                let main = self
                    .space
                    .outputs()
                    .find(|o| self.space.output_geometry(o).is_some_and(|g| g.loc.x == 0 && g.loc.y == 0))
                    .or(self.space.outputs().next())
                    .map(|o| o.name())
                    .unwrap_or_default();
                let source = if screen.is_empty() { main } else { screen };
                let writer = self.remote.conns[c].writer.clone();
                self.remote.conns[c].window = ((width, height), scale);
                let sized = crate::monitorless() && self.remote.conns[c].desktop.is_some();
                match crate::drm::remote_start(self, &source, (width, height), &name, sized) {
                    Ok(id) => {
                        if let Some(c) = self.remote.conns.iter_mut().find(|c| c.id == conn) {
                            c.view = Some(id);
                        }
                        self.remote_chain();
                        tracing::info!("remote: connection {conn} is {name:?}, view {id} of {source}");
                        send(&writer, &ToViewer::Welcome { host: host_name(), screens });
                        let shape = crate::native::cursor_number(&self.pointer_image.status);
                        send(&writer, &ToViewer::Shape { shape });
                        if let Some(c) = self.remote.conns.iter().find(|c| c.id == conn) {
                            c.clip.greet();
                        }
                        self.remote_desktop();
                    }
                    Err(e) => {
                        send(&writer, &ToViewer::Bye { reason: e });
                        self.remote_close(conn);
                    }
                }
            }
            ToHost::Hello { .. }
            | ToHost::Desktop { .. }
            | ToHost::Listen
            | ToHost::Files { .. }
            | ToHost::LogOut
            | ToHost::Sharp => {}
            ToHost::Resize { width, height } => {
                self.remote.conns[c].window.0 = (width, height);
                if let Some(v) = self.remote.conns[c].view {
                    crate::drm::remote_resize(self, v, (width, height));
                    if crate::monitorless() && (self.remote.conns[c].desktop.is_none() || self.remote.conns[c].sharp) {
                        self.remote.screen_want = Some(((width, height), std::time::Instant::now()));
                    }
                }
            }
            ToHost::Ack { seq } => {
                let c = &mut self.remote.conns[c];
                c.flow.acked(seq, std::time::Instant::now());
                if let (Some(view), true) = (c.view, c.flow.room()) {
                    crate::drm::remote_hold(self, view, false);
                }
            }
            ToHost::Key { .. }
            | ToHost::Pointer { .. }
            | ToHost::Button { .. }
            | ToHost::Scroll { .. }
            | ToHost::Locks { .. } => {
                if self.remote_blind(c, &msg) {
                    return;
                }
                // What it holds down, kept (to let go of when it goes).
                let prompt = self.elevating();
                let cn = &mut self.remote.conns[c];
                if cn.takes(&msg, prompt)
                    && let Some(v) = cn.view
                {
                    self.remote_input(v, msg);
                }
            }
            // Blank the desk, or lift the curtain (version 2): the desk's
            // monitors locked while this viewer goes on; the answer says
            // whether the desk is blanked now.
            ToHost::Privacy { on } => {
                let writer = self.remote.conns[c].writer.clone();
                if on && !self.lock.on {
                    if !self.lock_curtain() {
                        send(&writer, &ToViewer::Notice { text: "The desk could not be blanked".into() });
                    }
                } else if on {
                    if !self.lock.curtain {
                        send(&writer, &ToViewer::Notice { text: "The desk is locked already".into() });
                    }
                } else {
                    self.lift_curtain();
                }
                send(&writer, &ToViewer::Privacy { on: self.lock.on && self.lock.curtain });
            }
            ToHost::Clip(m) => self.remote_clip(c, m),
            ToHost::OwnPointer => {
                if let Some(view) = self.remote.conns[c].view {
                    crate::drm::remote_own_pointer(self, view);
                    // (0: told at the next look, whatever it is by then.)
                    self.remote.conns[c].shape.get_or_insert(0);
                }
            }
            ToHost::Bye => self.remote_close(conn),
        }
    }

    /// The session ends as somebody asked: its viewers are told so, or a log out
    /// would look to them as a lost connection does. Only a session with no
    /// monitors says [`proto::LOGGED_OUT`], at which a viewer's window closes:
    /// at a desk it may be the person sitting there who logged out.
    pub fn remote_session_over(&mut self) {
        use vergence_dm::power::Power;
        if self.remote.conns.is_empty() {
            return;
        }
        let reason = match self.session_dialog.after_exit {
            _ if self.low_battery.shutting_down => "its battery is almost empty: it is shutting down",
            Some(Power::ShutDown) => "it is shutting down",
            Some(Power::Restart) => "it is restarting",
            _ if crate::monitorless() => proto::LOGGED_OUT,
            _ => "the session there was logged out of",
        };
        for c in &self.remote.conns {
            send(&c.writer, &ToViewer::Bye { reason: reason.into() });
        }
        // Written by threads of their own, which end with this program.
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    /// The session's sound asked for (`vergence-remote --sound`): let in as a
    /// viewer is, and only while one from the same place looks: the desk's tile
    /// then says who is there whenever its sound is heard elsewhere, and
    /// ending that viewer ends its sound. A program here is not asked
    /// about: it needs no leave of ours to hear what the computer plays.
    fn remote_listen(&mut self, c: usize) {
        let viewed = viewed_from(&self.remote.conns, &self.remote.conns[c].ssh);
        let c = &mut self.remote.conns[c];
        if c.view.is_some() || c.listens || c.carries.is_some() || c.waiting.is_some() {
            return;
        }
        let (conn, writer) = (c.id, c.writer.clone());
        c.listens = c.allowed && viewed;
        if c.listens {
            tracing::info!("remote: connection {conn} listens to the sound");
            return send(&writer, &ToViewer::Welcome { host: host_name(), screens: Vec::new() });
        }
        let reason = if c.allowed { "nobody there is viewing this session" } else { "not allowed at this computer" };
        send(&writer, &ToViewer::Bye { reason: reason.into() });
        self.remote_close(conn);
    }

    /// Files that somebody pastes, there or here (`vergence-remote --files`):
    /// the pipe to the program here handed to whoever brings the ticket given
    /// for that paste, from the same place as the viewer it was agreed on
    /// with (remote_clip.rs). The server passes none of it on itself.
    fn remote_files(&mut self, c: usize, ticket: u64, gives: bool) {
        let new = &self.remote.conns[c];
        if new.view.is_some() || new.listens || new.carries.is_some() || new.waiting.is_some() {
            return;
        }
        let (conn, ssh, allowed) = (new.id, new.ssh.clone(), new.allowed);
        let found = self
            .remote
            .conns
            .iter_mut()
            .filter(|o| allowed && o.view.is_some() && o.ssh == ssh)
            .find_map(|o| Some((o.id, o.clip.line(ticket, gives)?)));
        let new = &mut self.remote.conns[c];
        if let (Some((viewer, pipe)), Some(stream)) = (found, &new.stream) {
            use std::os::fd::AsRawFd;
            let mut b = Vec::new();
            let welcome = ToViewer::Welcome { host: host_name(), screens: Vec::new() };
            // Written here, not by the writer's thread, which has had nothing
            // to write yet on such a connection: a pipe goes beside it.
            if welcome.write(&mut b).is_ok()
                && vergence_protocol::sock::send_all(stream, &b, &[pipe.as_raw_fd()]).is_ok()
            {
                new.carries = Some(viewer);
                let way = if gives { "from" } else { "to" };
                return tracing::info!("remote: connection {conn} carries files {way} connection {viewer}'s viewer");
            }
        }
        send(&new.writer, &ToViewer::Bye { reason: "these files are not to be had any more".into() });
        self.remote_close(conn);
    }

    /// The files on their way for connection `viewer` stop where they are.
    pub fn remote_files_end(&mut self, viewer: u32, why: &str) {
        self.remote.conns.retain(|l| {
            let over = l.carries == Some(viewer);
            if over {
                send(&l.writer, &ToViewer::Bye { reason: why.into() });
                tracing::info!("remote: connection {} carries no more files: {why}", l.id);
            }
            !over
        });
    }

    /// While the screen a viewer looks at is away, its picture stands still:
    /// what it does then goes nowhere. It still wakes the screens, which may
    /// bring that one back.
    fn remote_blind(&mut self, conn: usize, msg: &ToHost) -> bool {
        let Some(view) = self.remote.conns[conn].view else { return false };
        if !crate::drm::view_live(self, view) && !self.elevating() {
            self.energy_activity();
        }
        let live = crate::drm::view_live(self, view);
        let c = &self.remote.conns[conn];
        !input_counts(msg, live, &c.keys_down, &c.buttons_down)
    }

    /// The viewer's keyboard, pointer, buttons and scrolling, as the
    /// machine's own (step 4): the same paths vctl's input takes, so the seat
    /// decides where each goes. Counts as activity (energy.rs).
    fn remote_input(&mut self, view: u32, msg: ToHost) {
        use smithay::backend::input::InputTime;
        self.energy_activity();
        let now = InputTime::now();
        // Behind the curtain the viewer's input passes, one event at a time:
        // the seat's lock set aside around it and set again (the desk's own
        // input meets the lock, lock.rs `locked_for_input`). A lock of any
        // other kind is met: the keys reach its password field.
        let curtain = self.lock.on && self.lock.curtain;
        if curtain {
            self.remote.passing = true;
            self.input.seat.set_locked_quietly(false);
        }
        self.remote_input_now(view, msg, now);
        if curtain {
            self.input.seat.set_locked_quietly(true);
            self.remote.passing = false;
        }
    }

    fn remote_input_now(&mut self, view: u32, msg: ToHost, now: smithay::backend::input::InputTime) {
        use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
        match msg {
            ToHost::Pointer { x, y } => {
                if let Some(p) = crate::drm::remote_to_logical(self, view, x, y) {
                    self.touch_mouse_back();
                    crate::drm::remote_put(self, view, p);
                    self.pointer_to(p, now);
                }
            }
            // Mouse buttons only (evdev BTN_LEFT .. BTN_TASK).
            ToHost::Button { code, pressed } if (0x110..=0x117).contains(&code) => {
                let state = if pressed { ButtonState::Pressed } else { ButtonState::Released };
                self.handle_button(code, state, now);
            }
            // Keyboard keys only (evdev codes below BTN_MISC), as the server's keycodes (+8).
            ToHost::Key { code, pressed } if code > 0 && code < 0x100 => {
                let state = if pressed { KeyState::Pressed } else { KeyState::Released };
                self.handle_key((code + 8).into(), state, now);
            }
            // The viewer's Caps Lock and Num Lock: this machine's own lock key
            // pressed where they differ (the lights say which are on), so every
            // keyboard state here (the seat's, Smithay's, the apps') follows.
            ToHost::Locks { caps, num } => {
                let Some((num_on, caps_on, _)) = self.input.keys.as_ref().map(|k| k.leds()) else { return };
                for (want, on, code) in [(caps, caps_on, 58u32), (num, num_on, 69u32)] {
                    if want != on {
                        self.handle_key((code + 8).into(), KeyState::Pressed, now);
                        self.handle_key((code + 8).into(), KeyState::Released, now);
                    }
                }
            }
            ToHost::Scroll { dx, dy } => {
                let (dx, dy) = (dx.clamp(-10_000.0, 10_000.0) as f64, dy.clamp(-10_000.0, 10_000.0) as f64);
                let mut frame = smithay::input::pointer::AxisFrame::new(now).source(AxisSource::Continuous);
                if dx != 0.0 {
                    frame = frame.value(Axis::Horizontal, dx);
                }
                if dy != 0.0 {
                    frame = frame.value(Axis::Vertical, dy);
                }
                self.pointer_axis(frame, 2, dx, dy, 0, 0, now);
            }
            _ => {}
        }
    }

    /// The person's answer about a connection not through SSH
    /// (portal_shot.rs's question).
    pub fn remote_answered(&mut self, conn: u32, yes: bool) {
        let Some(c) = self.remote.conns.iter_mut().find(|c| c.id == conn) else { return };
        if !yes {
            let writer = c.writer.clone();
            send(&writer, &ToViewer::Bye { reason: "not allowed at this computer".into() });
            return self.remote_close(conn);
        }
        c.allowed = true;
        if let Some(hello) = c.waiting.take() {
            self.remote_message(conn, hello);
        }
    }

    fn remote_close(&mut self, conn: u32) {
        self.remote_question_forget(conn);
        let Some(i) = self.remote.conns.iter().position(|c| c.id == conn) else { return };
        let c = self.remote.conns.remove(i);
        tracing::info!("remote: connection {} ({}) ended", c.id, c.program);
        self.remote_left(c);
    }

    /// This session's number and its viewers', for the Remote windows in it.
    fn remote_chain(&self) {
        let Some((own, file)) = &self.remote.chain else { return };
        let viewers: Vec<String> =
            self.remote.conns.iter().filter(|c| c.view.is_some()).flat_map(|c| c.from.iter().cloned()).collect();
        if let Err(e) = vergence_remote::chain::write(file, own, &viewers) {
            tracing::warn!("remote: {}: {e}", file.display());
        }
    }

    /// The screen view `view` shows went: its viewer is told, and the view goes
    /// on if it comes back in time (drm.rs, UNPLUGGED_AFTER).
    pub fn remote_screen_away(&mut self, view: u32) {
        if let Some(c) = self.remote.conns.iter().find(|c| c.view == Some(view)) {
            send(&c.writer, &ToViewer::Notice { text: "The screen went away; waiting for it".into() });
        }
    }

    /// The screen view `view` showed was unplugged: its viewer is told so and
    /// let go (connecting again, it gets a screen that is there).
    pub fn remote_screen_gone(&mut self, view: u32) {
        let Some(c) = self.remote.conns.iter().find(|c| c.view == Some(view)) else {
            // No viewer's (the control socket's).
            crate::drm::remote_stop(self, view);
            return;
        };
        let (conn, writer) = (c.id, c.writer.clone());
        send(&writer, &ToViewer::Notice { text: "The screen was unplugged".into() });
        send(&writer, &ToViewer::Bye { reason: "the screen was unplugged".into() });
        self.remote_close(conn);
    }

    /// What every end of a connection needs, whoever ended it (`c` is out of
    /// the list already).
    fn remote_left(&mut self, c: Conn) {
        self.remote_chain();
        self.remote_clip_let_go(c.id);
        // Every key and button it left down, let go (before its view goes:
        // the release is still a remote viewer's, passing the curtain).
        if let Some(v) = c.view {
            for code in c.keys_down.iter().rev() {
                self.remote_input(v, ToHost::Key { code: *code, pressed: false });
            }
            for code in &c.buttons_down {
                self.remote_input(v, ToHost::Button { code: *code, pressed: false });
            }
            if !c.keys_down.is_empty() || !c.buttons_down.is_empty() {
                tracing::info!(
                    "remote: connection {} left {} key(s), {} button(s) down: let go",
                    c.id,
                    c.keys_down.len(),
                    c.buttons_down.len()
                );
            }
            crate::drm::remote_stop(self, v);
        }
        self.remote_desktop();
        self.remote_files_end(c.id, "the viewer left");
        // Nobody there looks any more: nobody there listens either.
        if !viewed_from(&self.remote.conns, &c.ssh) {
            self.remote.conns.retain(|l| {
                let over = l.listens && l.ssh == c.ssh;
                if over {
                    send(&l.writer, &ToViewer::Bye { reason: "the viewer left".into() });
                    tracing::info!("remote: connection {} no longer listens", l.id);
                }
                !over
            });
        }
        // The last viewer gone behind the curtain: the desk stays locked, as
        // any lock (whoever comes back needs the password; no later viewer
        // passes it).
        if self.remote.conns.is_empty() && self.lock.curtain {
            self.curtain_to_lock();
            tracing::info!("remote: the curtain stays as a lock (its viewer left)");
        }
    }

    /// The desktop of a session with no monitors as its one viewer wants it: a
    /// size it chose, at scale 1 or drawn with its window's pixels; or its window's again, if the size there now
    /// was another's choice. A window's size already stays as it is until the
    /// window is resized. Decided when a viewer comes and when one goes; with
    /// two looking, neither changes it under the other.
    fn remote_desktop(&mut self) {
        if !crate::monitorless() || crate::drm::remote_count(self) != 1 {
            return;
        }
        let live = crate::drm::remote_ids(self);
        let Some(c) = self.remote.conns.iter().find(|c| c.view.is_some_and(|v| live.contains(&v))) else { return };
        let (px, scale) = match c.desktop {
            Some(size) if c.sharp => vergence_remote::looks_like(size, c.window.0),
            Some(px) => (px, 1.0),
            None if self.remote.chosen => {
                let ((w, h), scale) = c.window;
                ((w.clamp(640, 8192), h.clamp(400, 8192)), scale as f64)
            }
            None => return,
        };
        self.remote.chosen = c.desktop.is_some();
        self.remote.screen_want = None;
        let Some(screen) = crate::drm::memory_screens(self).into_iter().next() else { return };
        if let Err(e) = crate::drm::memory_screen_as(self, &screen, px, scale) {
            tracing::warn!("remote: the desktop could not take its size: {e}");
        }
    }

    /// Each connection that may take a frame gets what changed (a pull of
    /// its view), and one whose view was ended from the desk is told and
    /// closed. Called by the remote views' clock and after End.
    /// A session with no monitors follows its viewer's window: the screen
    /// takes the size asked for once it has held 400 ms, when one viewer
    /// alone is looking (two viewers of different sizes would fight).
    pub fn remote_follow_window(&mut self) {
        let Some((px, at)) = self.remote.screen_want else { return };
        if at.elapsed() < std::time::Duration::from_millis(400) {
            return;
        }
        self.remote.screen_want = None;
        if crate::drm::remote_count(self) != 1 {
            return;
        }
        // A desktop of a size chosen keeps its room: its scale follows instead.
        if self.remote.conns.iter().any(|c| c.view.is_some() && c.sharp && c.desktop.is_some()) {
            return self.remote_desktop();
        }
        let px = (px.0.clamp(640, 8192), px.1.clamp(400, 8192));
        let Some(screen) = crate::drm::memory_screens(self).into_iter().next() else { return };
        if let Err(e) = crate::drm::resize_memory_screen(self, &screen, px) {
            tracing::warn!("remote: the screen could not follow the window: {e}");
        }
    }

    pub fn remote_service(&mut self) {
        let live = crate::drm::remote_ids(self);
        let ended: Vec<u32> =
            self.remote.conns.iter().filter(|c| c.view.is_some_and(|v| !live.contains(&v))).map(|c| c.id).collect();
        for conn in ended {
            if let Some(c) = self.remote.conns.iter().find(|c| c.id == conn) {
                send(&c.writer, &ToViewer::Notice { text: "Ended from the desk".into() });
                send(&c.writer, &ToViewer::Bye { reason: "ended from the desk".into() });
            }
            if let Some(i) = self.remote.conns.iter().position(|c| c.id == conn) {
                let c = self.remote.conns.remove(i);
                tracing::info!("remote: connection {} ended from the desk", c.id);
                self.remote_left(c);
            }
        }
        // The pointer's shape, ahead of the pictures: a slow link has few of those.
        let shape = crate::native::cursor_number(&self.pointer_image.status);
        for c in self.remote.conns.iter_mut().filter(|c| c.shape.is_some_and(|s| s != shape)) {
            c.shape = Some(shape);
            send(&c.writer, &ToViewer::Shape { shape });
        }
        let ready: Vec<(u32, u32)> =
            self.remote.conns.iter().filter(|c| c.flow.room()).filter_map(|c| c.view.map(|v| (c.id, v))).collect();
        for (conn, view) in ready {
            let Some(Ok(frame)) = crate::drm::remote_pull(self, view) else { continue };
            if frame.rects.is_empty() {
                continue;
            }
            let Some(c) = self.remote.conns.iter_mut().find(|c| c.id == conn) else { continue };
            c.seq = c.seq.wrapping_add(1);
            let bytes = frame.rects.iter().map(|r| r.4.len()).sum();
            c.flow.sent(c.seq, bytes, std::time::Instant::now());
            let full = !c.flow.room();
            let rects = frame
                .rects
                .into_iter()
                .map(|(x, y, w, h, data)| Rect { x, y, w, h, encoding: Encoding::Raw, data })
                .collect();
            let m = ToViewer::Frame(Frame {
                seq: c.seq,
                width: frame.width,
                height: frame.height,
                scale: frame.scale as f32,
                rects,
            });
            send(&c.writer, &m);
            crate::drm::remote_hold(self, view, full);
        }
    }
}

/// Whether a viewer's input counts, its screen there (`live`) or not. A key or
/// button is let go of only if it is held: its press may not have counted.
fn input_counts(msg: &ToHost, live: bool, keys: &[u32], buttons: &[u32]) -> bool {
    match msg {
        ToHost::Key { code, pressed: false } => keys.contains(code),
        ToHost::Button { code, pressed: false } => buttons.contains(code),
        // The state of its keyboard, not something done to what it sees.
        ToHost::Locks { .. } => true,
        _ => live,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_viewer_whose_screen_is_away_only_lets_go() {
        let counts = |m: ToHost, live| input_counts(&m, live, &[42], &[0x110]);
        let done = [
            ToHost::Key { code: 30, pressed: true },
            ToHost::Button { code: 0x111, pressed: true },
            ToHost::Pointer { x: 1.0, y: 1.0 },
            ToHost::Scroll { dx: 0.0, dy: 1.0 },
        ];
        for m in done {
            assert!(counts(m.clone(), true) && !counts(m, false));
        }
        for live in [true, false] {
            assert!(counts(ToHost::Key { code: 42, pressed: false }, live));
            assert!(counts(ToHost::Button { code: 0x110, pressed: false }, live));
            // Pressed while the screen was away: nothing is held.
            assert!(!counts(ToHost::Key { code: 30, pressed: false }, live));
            assert!(!counts(ToHost::Button { code: 0x111, pressed: false }, live));
            assert!(counts(ToHost::Locks { caps: true, num: false }, live));
        }
    }

    fn conn(view: Option<u32>, ssh: Option<&str>) -> Conn {
        Conn {
            from: Vec::new(),
            desktop: None,
            sharp: false,
            listens: false,
            carries: None,
            stream: None,
            window: ((1280, 720), 1.0),
            id: 1,
            view,
            clip: crate::remote_clip::Clip::new(mpsc::channel().0, Default::default()),
            shape: None,
            writer: mpsc::channel().0,
            flow: Default::default(),
            seq: 0,
            program: String::new(),
            ssh: ssh.map(str::to_string),
            allowed: true,
            waiting: None,
            keys_down: Vec::new(),
            buttons_down: Vec::new(),
        }
    }

    #[test]
    fn sound_goes_only_where_a_viewer_is() {
        let conns = [conn(Some(1), Some("192.0.2.1")), conn(None, Some("192.0.2.2"))];
        assert!(viewed_from(&conns, &Some("192.0.2.1".into())));
        assert!(!viewed_from(&conns, &Some("192.0.2.2".into())), "let in, but looking at nothing");
        assert!(!viewed_from(&conns, &None));
    }

    #[test]
    fn what_was_held_is_let_go_during_the_elevation_prompt() {
        let mut c = conn(None, None);
        let key = |code, pressed| ToHost::Key { code, pressed };
        let button = |code, pressed| ToHost::Button { code, pressed };
        assert!(
            c.takes(&key(29, true), false) && c.takes(&key(42, true), false) && c.takes(&button(0x110, true), false)
        );
        // The prompt comes up: nothing new passes, nor is it noted as held.
        assert!(!c.takes(&key(30, true), true) && !c.takes(&button(0x111, true), true));
        assert!(!c.takes(&ToHost::Pointer { x: 1.0, y: 1.0 }, true));
        assert!(!c.takes(&key(30, false), true), "the release of a press that did not pass");
        assert_eq!((c.keys_down.as_slice(), c.buttons_down.as_slice()), (&[29, 42][..], &[0x110][..]));
        // What was down before it is let go.
        assert!(c.takes(&key(29, false), true) && c.takes(&button(0x110, false), true));
        assert_eq!((c.keys_down.as_slice(), c.buttons_down.as_slice()), (&[42][..], &[][..]));
        assert!(c.takes(&key(42, false), false) && c.takes(&ToHost::Pointer { x: 1.0, y: 1.0 }, false));
    }

    #[test]
    fn a_viewer_that_waited_past_turning_off_is_not_let_in() {
        let open = std::sync::atomic::AtomicBool::new(true);
        let (writer, sent) = mpsc::channel();
        let opened = || Event::Opened {
            conn: 1,
            writer: writer.clone(),
            program: String::new(),
            ssh: Some("SSH".into()),
            stream: None,
            clips: Default::default(),
            from: Vec::new(),
        };
        assert!(matches!(still_open(opened(), &open), Some(Event::Opened { conn: 1, .. })));
        assert!(sent.try_recv().is_err());
        open.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(still_open(opened(), &open).is_none());
        let told = ToViewer::read(&mut &sent.try_recv().unwrap()[..]).unwrap();
        assert!(matches!(told, ToViewer::Bye { reason } if reason == TURNED_OFF));
        // Nor is what it says after that another connection's.
        assert!(still_open(Event::Message { conn: 1, msg: ToHost::Bye }, &open).is_none());
        assert!(still_open(Event::Closed { conn: 1, why: String::new() }, &open).is_none());
    }

    #[test]
    fn only_root_s_sshd_counts() {
        // pid: (name, uid, parent)
        let under = |table: &[(u32, &str, u32, u32)]| {
            under_sshd(table[0].0, 7, |pid| {
                table.iter().find(|t| t.0 == pid).map(|&(_, name, uid, ppid)| Identity {
                    started: 0,
                    name: name.into(),
                    uid,
                    ppid,
                    kernel: false,
                })
            })
            .map(|(pid, _)| pid)
        };
        // As OpenSSH runs it: the user's own process, root's above it.
        for name in ["sshd-session", "sshd"] {
            let sshd = under(&[
                (50, "vergence-remote", 1000, 40),
                (40, name, 1000, 30),
                (30, name, 0, 20),
                (20, "sshd", 0, 1),
            ]);
            assert_eq!(sshd, Some(30));
        }
        // A shell copied to a file called sshd, started from the desktop.
        let posing = under(&[
            (50, "vergence-remote", 1000, 40),
            (40, "sshd", 1000, 30),
            (30, "vergence-server", 1000, 20),
            (20, "vdm", 0, 1),
        ]);
        assert_eq!(posing, None);
        // The session with no monitors that a login started: the login itself
        // is one, a program in the session (7 is the server) is not.
        let login = [(40, "vergence-remote", 1000, 30), (30, "sshd-session", 1000, 20), (20, "sshd-session", 0, 1)];
        assert_eq!(under(&login), Some(20));
        let inside = [(60, "vergence-remote", 1000, 7), (7, "vergence-server", 1000, 6), (6, "sh", 1000, 40)];
        assert_eq!(under(&[&inside[..], &login[..]].concat()), None);
        // A parent that cannot be read is no sshd.
        assert_eq!(under(&[(50, "vergence-remote", 1000, 40), (40, "sshd-session", 1000, 30)]), None);
    }

    #[test]
    fn a_viewers_name_cannot_pose() {
        assert_eq!(clean_name("Dave's MacBook"), "Dave's MacBook");
        // A bidi override and invisible characters go; control characters too.
        assert_eq!(clean_name("evil\u{202e}koobcaM\u{200b}"), "evilkoobcaM");
        assert_eq!(clean_name("a\nb\tc"), "abc");
        assert_eq!(clean_name("\u{200b}  "), "Remote viewer");
        assert_eq!(clean_name(&"x".repeat(100)).chars().count(), 40);
    }
}
