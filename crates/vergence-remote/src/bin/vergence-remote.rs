//! `vergence-remote`: the host's side of Vergence Remote, run by SSH for a
//! viewer (`ssh <host> vergence-remote`). Its standard input and output are
//! the channel to the viewer; it connects to the running session's remote
//! socket (crates/vergence-server/src/remote.rs) and relays between the two
//! in Vergence Remote's protocol (docs/remote-protocol.md), compressing
//! frames on their way out (the server sends them uncompressed on the local
//! leg, so its loop never spends time on that).
//!
//! It checks both sides' messages as it relays (each is decoded and written
//! again), so nothing the viewer sends reaches the server unchecked.
//!
//! With no session of this user's running, and Vergence Remote on in their
//! settings, it starts one with no monitors (remote milestone 1, step 6:
//! logged in remotely with no active session on the server side, as ssh can,
//! but with the desktop): `vergence-session --monitorless`, at the viewer's
//! size and scale, in a session of its own so it stays when the viewer goes
//! (a remote station's apps need to stay running). SSH has already said who the person is.
//!
//! `--desktop=1920x1080`: the desktop of a session with no monitors is that
//! size, at scale 1, instead of following the viewer's window, and its picture
//! is never drawn larger (the viewer enlarges it): less for a small graphics
//! chip to draw and for the network to carry. A session on monitors is as it is.
//! With `--sharp` beside it that size is the desktop's room, drawn with the
//! pixels of the viewer's window: a larger window has everything larger in it.
//!
//! `--clipboard`: the viewer shares its clipboard (clip.rs), so what the session
//! says about its own is passed on. A viewer that does not ask, an older one,
//! would end the connection at it.
//!
//! `--sound`: the session's sound in place of its picture, on a connection of
//! its own beside the picture's (sound.rs), only while a viewer is looking.
//!
//! `--files`: copied files one way or the other, for a paste asked for on the
//! picture's connection (files.rs). The session hands over the pipe to the
//! program here, so that what goes through it never passes through the server.
//!
//! `--session-age`: the viewer is told when the session is older than the
//! Vergence installed here now (age.rs), and may ask for its Log Out dialog.
//!
//! `--pointer`: the viewer is told the pointer's shape, for its own pointer to
//! take in place of one drawn in the picture.
//!
//! `--from=`: the sessions this viewer is in and is seen from, by number
//! (chain.rs). The server reads it from this program's command line.

use std::io::{BufReader, BufWriter, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vergence_remote::age;
use vergence_remote::proto::{self, Rect, ToHost, ToViewer};
use vergence_remote::sound::{self, FromHost, FromViewer};

/// Bye to a viewer that has had the opening already.
fn bye(out: &mut impl Write, why: &str) -> ExitCode {
    let _ = ToViewer::Bye { reason: why.to_string() }.write(out);
    let _ = out.flush();
    eprintln!("vergence-remote: {why}");
    ExitCode::from(1)
}

/// Vergence Remote is on in this person's settings (Privacy > Remote; off by
/// default): the same switch the running server listens by.
fn enabled() -> bool {
    vergence_config::effective()
        .get("remote")
        .and_then(|r| r.get("enabled"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false)
}

/// A session with no monitors started for this viewer, `px` pixels at
/// `scale`, then its remote socket once it answers.
fn start_session(px: (u32, u32), scale: f32, chosen: bool) -> Result<std::path::PathBuf, String> {
    // vergence-session beside this program (installed together), never one
    // found elsewhere, and only one that knows --monitorless: an older one
    // ignores the option and starts on the real monitors (beside a running
    // session: six failed tries and its log rotated away). VERGENCE_SESSION for the tests.
    let session = match std::env::var_os("VERGENCE_SESSION") {
        Some(s) => std::path::PathBuf::from(s),
        None => std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("vergence-session")))
            .ok_or("no vergence-session beside vergence-remote")?,
    };
    let knows = std::fs::read_to_string(&session).is_ok_and(|t| t.contains("--monitorless)"));
    if !knows {
        return Err(format!("{} cannot start a session with no monitors (an older Vergence?)", session.display()));
    }
    // A nominal physical size for that scale (its monitor identity); the
    // scale itself is given outright.
    let mm = |p: u32| ((p as f32 * 25.4 / (96.0 * scale)).round() as u32).max(1);
    let spec = format!("{}x{} {}x{}@60 scale={:.4}", px.0, px.1, mm(px.0), mm(px.1), scale);
    let mut cmd = Command::new(&session);
    cmd.arg("--monitorless").arg(&spec).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its own runtime directory, owner-only (not the SSH login's: that goes
    // when the login does, and the session stays). One that is not ours (made
    // first by another account, or a link) is refused, as vergence-session
    // and the server refuse one.
    let run = vergence_remote::monitorless_dir();
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        let _ = std::fs::DirBuilder::new().mode(0o700).create(&run);
        let m = std::fs::symlink_metadata(&run).map_err(|e| format!("{}: {e}", run.display()))?;
        let ours = m.is_dir() && !m.file_type().is_symlink() && m.uid() == vergence_remote::uid();
        if !ours || std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).is_err() {
            return Err(format!("{} is not this account's own folder", run.display()));
        }
    }
    if chosen {
        // For each start of its server: the size is not a window's (remote.rs).
        cmd.env("VERGENCE_DESKTOP_CHOSEN", "1");
    }
    cmd.env("XDG_RUNTIME_DIR", &run).env_remove("WAYLAND_DISPLAY").env_remove("DISPLAY");
    // Its own session (no controlling terminal, out of SSH's process group),
    // so the SSH connection ending does not end it.
    unsafe {
        cmd.pre_exec(|| {
            unsafe extern "C" {
                fn setsid() -> i32;
            }
            setsid();
            Ok(())
        });
    }
    cmd.spawn().map_err(|e| format!("{}: {e}", session.display()))?;
    eprintln!("vergence-remote: started a session with no monitors ({spec})");
    let until = Instant::now() + Duration::from_secs(30);
    while Instant::now() < until {
        if let Ok(p) = vergence_remote::find_socket() {
            return Ok(p);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("the session started here did not answer within 30 seconds".into())
}

/// The session's side: what it says, and where to write to it.
type Local = (BufReader<UnixStream>, BufWriter<UnixStream>);

/// The session's socket at `path`, greeted with the viewer's Hello, the
/// desktop's size said before it if there is one, and whether it is sharp.
fn greet(path: &std::path::Path, hello: &ToHost, desktop: Option<((u32, u32), bool)>) -> Result<Local, String> {
    let r = vergence_remote::connect(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let w = r.try_clone().map_err(|e| format!("no second handle on the socket: {e}"))?;
    let (mut r, mut w) = (BufReader::with_capacity(1 << 20, r), BufWriter::new(w));
    let said = |e: proto::Error| format!("the session: {e}");
    proto::write_opening(&mut w).map_err(|e| said(e.into()))?;
    proto::read_opening(&mut r).map_err(said)?;
    if let Some(((width, height), sharp)) = desktop {
        ToHost::Desktop { width, height }.write(&mut w).map_err(|e| said(e.into()))?;
        if sharp {
            ToHost::Sharp.write(&mut w).map_err(|e| said(e.into()))?;
        }
    }
    hello.write(&mut w).and_then(|_| w.flush()).map_err(|e| said(e.into()))?;
    Ok((r, w))
}

/// How long a session's sound server is waited for: one just started takes a
/// few seconds, and one started again as long.
const SOUND_COMES: Duration = Duration::from_secs(15);

/// `--sound`: what the session plays, sent to the viewer until it goes or the
/// session says that nobody looks any more (sound.rs, and remote.rs in the
/// server). The threads end the program: each may be waiting when it is over.
fn sound() -> ExitCode {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let say = |m: &FromHost| m.write(&mut *out.lock().unwrap_or_else(|e| e.into_inner()));
    let no = |why: &str| {
        let _ = say(&FromHost::Bye { reason: why.to_string() });
        eprintln!("vergence-remote: {why}");
        ExitCode::from(1)
    };
    let mut viewer = BufReader::new(std::io::stdin());
    if sound::write_opening(&mut *out.lock().unwrap_or_else(|e| e.into_inner())).is_err() {
        return ExitCode::from(1);
    }
    if let Err(e) = sound::read_opening(&mut viewer) {
        eprintln!("vergence-remote: the viewer: {e}");
        return ExitCode::from(1);
    }
    let path = match vergence_remote::find_socket() {
        Ok(p) => p,
        Err(e) => return no(&e),
    };
    let asked = greet(&path, &ToHost::Listen, None).and_then(|(mut r, w)| match ToViewer::read(&mut r) {
        Ok(ToViewer::Welcome { .. }) => Ok((r, w)),
        Ok(ToViewer::Bye { reason }) => Err(reason),
        // A server from before there was sound hangs up at the question.
        _ => Err("the session there is an older one, which sends no sound until it is started again".into()),
    });
    let (mut session, _asked) = match asked {
        Ok(s) => s,
        Err(e) => return no(&e),
    };
    let heard = Arc::new(AtomicU32::new(0));
    let up = heard.clone();
    std::thread::spawn(move || {
        while let Ok(FromViewer::Heard { seq }) = FromViewer::read(&mut viewer) {
            up.store(seq, Ordering::Relaxed);
        }
        std::process::exit(0);
    });
    let last = out.clone();
    std::thread::spawn(move || {
        let reason = loop {
            match ToViewer::read(&mut session) {
                Ok(ToViewer::Bye { reason }) => break reason,
                Ok(_) => {}
                Err(_) => break "the session ended".into(),
            }
        };
        let _ = FromHost::Bye { reason }.write(&mut *last.lock().unwrap_or_else(|e| e.into_inner()));
        std::process::exit(0);
    });
    let Some(runtime) = path.parent() else { return no("the session has no folder") };
    let piece = Duration::from_millis(10);
    let (mut seq, mut silent, mut held) = (0u32, u32::MAX, Vec::new());
    let mut since = Instant::now();
    loop {
        let mut from =
            match vergence_sound::capture(runtime, sound::RATE, sound::CHANNELS as u32, piece, "Vergence Remote") {
                Ok(c) => c,
                Err(e) if since.elapsed() > SOUND_COMES => return no(&format!("no sound to send: {e}")),
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }
            };
        while let Ok(samples) = from.read() {
            held.extend(samples);
            while held.len() >= sound::BLOCK * sound::CHANNELS {
                let rest = held.split_off(sound::BLOCK * sound::CHANNELS);
                let samples = std::mem::replace(&mut held, rest);
                // A fifth of a second of silence, and it is said once.
                silent = if samples.iter().all(|s| *s == 0) { silent.saturating_add(1) } else { 0 };
                let sent = match silent {
                    0..20 if seq.wrapping_sub(heard.load(Ordering::Relaxed)) >= sound::FLIGHT => Ok(()),
                    0..20 => {
                        seq = seq.wrapping_add(1);
                        say(&FromHost::Block { seq, samples })
                    }
                    20 => say(&FromHost::Quiet),
                    _ => Ok(()),
                };
                if sent.is_err() {
                    return ExitCode::from(1);
                }
            }
        }
        since = Instant::now();
    }
}

/// The viewer's side of the files' stream. With its computer gone the whole
/// program ends: what it was to write may be stuck on its way there for good.
struct OrOut(vergence_remote::files::Patient);

impl std::io::Read for OrOut {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(b).inspect_err(|e| {
            if e.kind() == std::io::ErrorKind::TimedOut {
                eprintln!("vergence-remote: the files: {e}");
                std::process::exit(1);
            }
        })
    }
}

/// `--files`: what a viewer or somebody here pastes, carried between the
/// viewer and the program here that the session names, until it is whole or
/// the session says that it is to stop.
fn files() -> ExitCode {
    use std::os::fd::AsFd;
    use vergence_remote::files::{self, Msg};
    // (Not standard output's own buffer, which looks for lines in it.)
    let ours = |fd: std::os::fd::BorrowedFd| fd.try_clone_to_owned().map(std::fs::File::from);
    let (Ok(r), Ok(mut w)) = (ours(std::io::stdin().as_fd()), ours(std::io::stdout().as_fd())) else {
        return ExitCode::from(1);
    };
    let mut r = BufReader::with_capacity(4 * files::PIECE, OrOut(files::Patient::new(r.into())));
    let asked = files::write_opening(&mut w)
        .map_err(proto::Error::Io)
        .and_then(|()| files::read_opening(&mut r))
        .and_then(|()| Msg::read(&mut r));
    let (ticket, gives) = match asked {
        Ok(Msg::Open { ticket, gives }) => (ticket, gives),
        Ok(_) => return ExitCode::from(1),
        Err(e) => {
            eprintln!("vergence-remote: the viewer: {e}");
            return ExitCode::from(1);
        }
    };
    let (session, pipe) = match fetch(ticket, gives) {
        Ok(got) => got,
        Err(why) => {
            eprintln!("vergence-remote: {why}");
            let _ = Msg::Bye { reason: why }.write(&mut w);
            return ExitCode::from(1);
        }
    };
    // It says no more than that it is over; the copy is then cut short at
    // both ends, as by a lost connection.
    std::thread::spawn(move || {
        while let Ok(m) = ToViewer::read(&mut &session) {
            if matches!(m, ToViewer::Bye { .. }) {
                break;
            }
        }
        std::process::exit(1);
    });
    if Msg::Go.write(&mut w).is_err() {
        return ExitCode::from(1);
    }
    let count = std::sync::atomic::AtomicU64::new(0);
    let mut w = files::Steady::new(w);
    let went = if gives { files::take(pipe, &mut r, &mut w, &count) } else { files::give(pipe, r, &mut w, &count) };
    match went {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("vergence-remote: the files: {why}");
            ExitCode::from(1)
        }
    }
}

/// The pipe to the program here for `ticket`, from the session, and the
/// connection to that, open for as long as the copy goes on.
fn fetch(ticket: u64, gives: bool) -> Result<(UnixStream, std::os::fd::OwnedFd), String> {
    let path = vergence_remote::find_socket()?;
    let s = vergence_remote::connect(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let said = |e: proto::Error| format!("the session: {e}");
    proto::write_opening(&mut &s).map_err(|e| said(e.into()))?;
    proto::read_opening(&mut &s).map_err(said)?;
    ToHost::Files { ticket, gives }.write(&mut &s).map_err(|e| said(e.into()))?;
    // Not read as other messages are: a plain read would lose the pipe.
    let (mut came, mut fds) = (Vec::new(), std::collections::VecDeque::new());
    loop {
        let mut b = [0u8; 4096];
        let n = vergence_protocol::sock::recv_with_fds(&s, &mut b, &mut fds, 1).map_err(|e| said(e.into()))?;
        came.extend_from_slice(&b[..n]);
        match ToViewer::read(&mut came.as_slice()) {
            Ok(ToViewer::Welcome { .. }) => break,
            Ok(ToViewer::Bye { reason }) => return Err(reason),
            Err(proto::Error::Io(_)) if n > 0 && came.len() < 1 << 16 => {}
            _ => return Err("the session does not answer about files".into()),
        }
    }
    Ok((s, fds.pop_front().ok_or("the session handed over no files")?))
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("vergence-remote, protocol version {}", proto::VERSION);
        return ExitCode::SUCCESS;
    }
    if std::env::args().skip(1).any(|a| a == "--sound") {
        return sound();
    }
    if std::env::args().skip(1).any(|a| a == "--files") {
        return files();
    }
    let desktop = std::env::args().skip(1).find_map(|a| vergence_remote::desktop_size(a.strip_prefix("--desktop=")?));
    let clipboard = std::env::args().skip(1).any(|a| a == "--clipboard");
    let sharp = std::env::args().skip(1).any(|a| a == "--sharp");
    let ages = std::env::args().skip(1).any(|a| a == "--session-age");
    let pointer = std::env::args().skip(1).any(|a| a == "--pointer");
    // The viewer first: its Hello says the size and scale a session started
    // for it should have.
    let mut viewer_r = BufReader::new(std::io::stdin());
    let mut viewer_w = BufWriter::with_capacity(1 << 20, std::io::stdout());
    if proto::write_opening(&mut viewer_w).and_then(|_| viewer_w.flush()).is_err() {
        return ExitCode::from(1);
    }
    if let Err(e) = proto::read_opening(&mut viewer_r) {
        eprintln!("vergence-remote: the viewer: {e}");
        return ExitCode::from(1);
    }
    let hello = match ToHost::read(&mut viewer_r) {
        Ok(h @ ToHost::Hello { .. }) => h,
        Ok(_) => return bye(&mut viewer_w, "the viewer did not begin with Hello"),
        Err(e) => return bye(&mut viewer_w, &format!("the viewer: {e}")),
    };
    let path = match vergence_remote::live_sockets().len() {
        1 => vergence_remote::find_socket(),
        0 if !enabled() => Err("Vergence Remote is off on this computer (Settings, Privacy, Remote)".into()),
        0 => {
            let ToHost::Hello { width, height, scale, .. } = hello else { unreachable!() };
            match desktop {
                Some(size) if sharp => {
                    let (px, scale) = vergence_remote::looks_like(size, (width, height));
                    start_session(px, scale as f32, true)
                }
                Some(px) => start_session(px, 1.0, true),
                None => start_session((width, height), scale, false),
            }
        }
        _ => vergence_remote::find_socket(),
    };
    let path = match path {
        Ok(p) => p,
        Err(e) => return bye(&mut viewer_w, &e),
    };
    // Only a session with no monitors has a desktop to size. One started before
    // an option was known hangs up at it: greeted again without. (Its first
    // word is waited for here: such a session asks nobody, so it comes at once.)
    let desktop = desktop.filter(|_| path.starts_with(vergence_remote::monitorless_dir()));
    let as_sized = |sharp: bool| {
        let (mut r, w) = greet(&path, &hello, Some((desktop?, sharp))).ok()?;
        let first = ToViewer::read(&mut r).ok()?;
        Some((r, w, Some(first)))
    };
    let sized = sharp.then(|| as_sized(true)).flatten().or_else(|| as_sized(false));
    let greeted = match sized {
        Some(s) => Ok(s),
        None => greet(&path, &hello, None).map(|(r, w)| (r, w, None)),
    };
    let (mut local_r, mut local_w, mut first) = match greeted {
        Ok(g) => g,
        Err(e) => return bye(&mut viewer_w, &e),
    };
    let server = vergence_protocol::sock::peer_pid(local_r.get_ref());
    let bus = age::bus_of(&path);
    // A session on the monitors is logged out of at them: from here its desk
    // would be left at the login screen, and no viewer could come back to it.
    let can_log_out = path.starts_with(vergence_remote::monitorless_dir());
    let out = Arc::new(Mutex::new(viewer_w));
    let say = |out: &Mutex<BufWriter<std::io::Stdout>>, m: &ToViewer| {
        let mut w = out.lock().unwrap_or_else(|e| e.into_inner());
        m.write(&mut *w).and_then(|_| w.flush())
    };
    // The dialog may be asked for (the viewer was told so), and was.
    let (may_ask, asked) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    // Viewer to session, on a thread of its own.
    let (up_bus, up_out, up_may, up_asked) = (bus.clone(), out.clone(), may_ask.clone(), asked.clone());
    let up = std::thread::spawn(move || {
        while let Ok(m) = ToHost::read(&mut viewer_r) {
            if m == ToHost::LogOut {
                if up_may.load(Ordering::Relaxed)
                    && let Some(bus) = up_bus.clone()
                {
                    let (out, asked) = (up_out.clone(), up_asked.clone());
                    // Beside the input, which goes on whatever the session does.
                    std::thread::spawn(move || match age::ask_log_out(&bus) {
                        Ok(()) => asked.store(true, Ordering::Relaxed),
                        Err(e) => {
                            eprintln!("vergence-remote: the Log Out dialog: {e}");
                            let _ = say(&out, &ToViewer::Outdated { log_out: false });
                        }
                    });
                }
                continue;
            }
            let bye = m == ToHost::Bye;
            if m.write(&mut local_w).and_then(|_| local_w.flush()).is_err() || bye {
                break;
            }
        }
        let _ = local_w.flush();
        if let Ok(s) = local_w.into_inner() {
            let _ = s.shutdown(std::net::Shutdown::Write);
        }
    });
    // Whether the session was logged out of as the viewer asked. The viewer
    // connects again at once, so not before the old one is out of the way.
    let logged_out = || {
        if asked.load(Ordering::Relaxed) && age::gone(server, &path) {
            let _ = say(&out, &ToViewer::LoggedOut);
        }
    };
    // Session to viewer: frames compressed on the way.
    let code = loop {
        let m = match first.take().map_or_else(|| ToViewer::read(&mut local_r), Ok) {
            Ok(m) => m,
            Err(_) => {
                logged_out();
                break ExitCode::SUCCESS;
            }
        };
        let welcome = matches!(m, ToViewer::Welcome { .. });
        let m = match m {
            ToViewer::Clip(_) if !clipboard => continue,
            ToViewer::Shape { .. } if !pointer => continue,
            ToViewer::Frame(mut f) => {
                f.rects = f.rects.into_iter().map(|r| Rect::new(r.x, r.y, r.w, r.h, &r.data)).collect();
                ToViewer::Frame(f)
            }
            other => other,
        };
        let bye = matches!(m, ToViewer::Bye { .. });
        if bye {
            logged_out();
        }
        // Connected to again right after, it would be the old session that is
        // found, on its way out.
        if matches!(&m, ToViewer::Bye { reason } if reason == vergence_remote::proto::LOGGED_OUT) {
            age::gone(server, &path);
        }
        if say(&out, &m).is_err() {
            break ExitCode::from(1);
        }
        if welcome
            && ages
            && let (Some(bus), Some(installed)) = (&bus, age::installed_server())
            && age::outdated(server, bus, &installed)
        {
            may_ask.store(can_log_out, Ordering::Relaxed);
            if say(&out, &ToViewer::Outdated { log_out: can_log_out }).is_err() {
                break ExitCode::from(1);
            }
        }
        if bye {
            break ExitCode::SUCCESS;
        }
    };
    drop(up);
    code
}
