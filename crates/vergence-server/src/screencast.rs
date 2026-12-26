//! Screen sharing for other programs: the desktop portal's ScreenCast
//! (recording milestone 1, step 6), as a browser in a call or OBS asks it.
//!
//! org.freedesktop.portal.ScreenCast, version 4, on the D-Bus edge:
//! CreateSession, SelectSources (a screen: MONITOR; the pointer drawn in or
//! left out), Start (the person is asked, by the screenshot portal's
//! question and rules: portal_shot.rs), OpenPipeWireRemote (a connection to
//! the session's PipeWire, the descriptor handed back). A Session object
//! per share, closed by the program (Session.Close) or by us (the Closed
//! signal): Stop on the dock's tile, the screen locking, its screen going.
//!
//! The screen shared is the one the question was answered on (the
//! question shows on the screen under the pointer), or for a program
//! always allowed, the one under the pointer when it starts. It is taken
//! as a recording's is (a view of the screen at its own pixels, the
//! password prompt left out, nothing of the lock: drm.rs) and handed to a
//! helper, libexec/vergence/vergence-screencast, which publishes it as a
//! PipeWire video node; Start's answer names that node.

use std::process::{ChildStdin, Command, Stdio};

use smithay::reexports::calloop::channel;
use vergence_dbus::Value;
use vergence_protocol::shm::ShmFile;
use vergence_screencast::proto::{self, Ask, Told};

use crate::Server;
use crate::portal_shot::{Asked, Kind2};
use crate::recording::{copy_owed, take_into};

pub const SCREENCAST: &str = "org.freedesktop.portal.ScreenCast";
pub const SESSION: &str = "org.freedesktop.portal.Session";
pub const SESSION_PREFIX: &str = "/org/freedesktop/portal/desktop/session/";
/// The most sessions one connection may hold.
const SESSIONS_MAX: usize = 4;
/// SourceType MONITOR; CursorMode Hidden and Embedded.
const MONITOR: u32 = 1;
const CURSOR_HIDDEN: u32 = 1;
const CURSOR_EMBEDDED: u32 = 2;
const OWED_MAX: usize = 64;

type Part = (u32, u32, u32, u32);

/// A share's pictures while it runs.
struct Live {
    serial: u64,
    view: u32,
    source: String,
    size: (u32, u32),
    to: ChildStdin,
    shm: ShmFile,
    free: [bool; 2],
    owed: [Vec<Part>; 2],
    now: Vec<u8>,
    changed: bool,
    node: Option<u32>,
}

/// One program's session.
pub struct Cast {
    pub path: String,
    conn: u32,
    program: String,
    pub name: String,
    selected: bool,
    pointer: bool,
    /// Start's Request, while it is asked about or the helper starts.
    start: Option<String>,
    live: Option<Live>,
}

#[derive(Default)]
pub struct Casts {
    pub list: Vec<Cast>,
    serial: u64,
    sender: Option<channel::Sender<(u64, Option<Told>)>>,
}

fn helper_path() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("vergence-screencast"),
        dir.parent()?.join("libexec/vergence/vergence-screencast"),
        std::path::PathBuf::from("/usr/local/libexec/vergence/vergence-screencast"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

fn option<'a>(options: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    let Some(Value::Array(_, items)) = options else { return None };
    items.iter().find_map(|e| match e {
        Value::Entry(k, v) if k.as_str() == Some(key) => Some(match &**v {
            Value::Variant(inner) => &**inner,
            other => other,
        }),
        _ => None,
    })
}

fn entry(k: &str, v: Value) -> Value {
    Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::Variant(Box::new(v))))
}

fn empty() -> Value {
    Value::Array("{sv}".into(), Vec::new())
}

/// The session's path for a program's token, as Requests' are made.
pub fn session_path(unique: &str, token: &str) -> String {
    let sender = unique.trim_start_matches(':').replace('.', "_");
    let token: String = token.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
    format!("{SESSION_PREFIX}{sender}/{token}")
}

/// Where the session's PipeWire listens: PIPEWIRE_REMOTE if a path, else
/// the runtime directory's pipewire-0.
fn pipewire_socket() -> Option<std::path::PathBuf> {
    if let Some(r) = std::env::var_os("PIPEWIRE_REMOTE").map(std::path::PathBuf::from)
        && r.is_absolute()
    {
        return Some(r);
    }
    let dir = std::env::var_os("PIPEWIRE_RUNTIME_DIR").or_else(|| std::env::var_os("XDG_RUNTIME_DIR"))?;
    Some(std::path::PathBuf::from(dir).join("pipewire-0"))
}

unsafe extern "C" {
    fn dup2(from: i32, to: i32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    fn close(fd: i32) -> i32;
}
const F_DUPFD: i32 = 0;

/// The portal's properties: (name, value).
pub fn properties() -> Vec<(&'static str, Value)> {
    vec![
        ("version", Value::U32(4)),
        ("AvailableSourceTypes", Value::U32(MONITOR)),
        ("AvailableCursorModes", Value::U32(CURSOR_HIDDEN | CURSOR_EMBEDDED)),
    ]
}

impl Server {
    /// CreateSession(options): the Request's path; answered at once with
    /// the session's.
    pub fn portal_cast_create(&mut self, conn: u32, unique: &str, args: &[Value]) -> Result<String, String> {
        let options = args.first();
        let token = option(options, "handle_token").and_then(Value::as_str).unwrap_or("vergence").to_string();
        let handle = crate::portal::request_path(unique, &token);
        let st = option(options, "session_handle_token").and_then(Value::as_str).unwrap_or("vergence").to_string();
        let path = session_path(unique, &st);
        if self.casts.list.iter().filter(|c| c.conn == conn).count() >= SESSIONS_MAX
            || self.casts.list.iter().any(|c| c.path == path)
        {
            return Err("too many sessions, or that one is taken".into());
        }
        let pid = self.dbus_conn_pid(conn);
        let program =
            pid.and_then(vergence_dm::elevate::program_path).map(|p| p.display().to_string()).unwrap_or_default();
        let name = pid
            .and_then(crate::portal::process_name)
            .unwrap_or_else(|| program.rsplit('/').next().unwrap_or("A program").to_string());
        tracing::info!("screencast: {name} ({program}) made a session {path}");
        self.casts.list.push(Cast {
            path: path.clone(),
            conn,
            program,
            name,
            selected: false,
            pointer: true,
            start: None,
            live: None,
        });
        let results = Value::Array("{sv}".into(), vec![entry("session_handle", Value::Str(path))]);
        self.dbus_request_response(conn, &handle, 0, results);
        Ok(handle)
    }

    /// SelectSources(session, options): a screen, the pointer as asked.
    pub fn portal_cast_select(&mut self, conn: u32, unique: &str, args: &[Value]) -> Result<String, String> {
        let session = args.first().and_then(Value::as_str).unwrap_or_default().to_string();
        let options = args.get(1);
        let token = option(options, "handle_token").and_then(Value::as_str).unwrap_or("vergence").to_string();
        let handle = crate::portal::request_path(unique, &token);
        let Some(c) = self.casts.list.iter_mut().find(|c| c.path == session && c.conn == conn) else {
            return Err("no such session".into());
        };
        let types = option(options, "types").and_then(Value::as_u32).unwrap_or(MONITOR);
        let cursor = option(options, "cursor_mode").and_then(Value::as_u32).unwrap_or(CURSOR_EMBEDDED);
        if types & MONITOR == 0 || c.live.is_some() {
            self.dbus_request_response(conn, &handle, 2, empty());
            return Ok(handle);
        }
        c.selected = true;
        c.pointer = cursor != CURSOR_HIDDEN;
        self.dbus_request_response(conn, &handle, 0, empty());
        Ok(handle)
    }

    /// Start(session, parent_window, options): the person asked; answered
    /// with the stream once the helper has published it.
    pub fn portal_cast_start(&mut self, conn: u32, unique: &str, args: &[Value]) -> Result<String, String> {
        let session = args.first().and_then(Value::as_str).unwrap_or_default().to_string();
        let options = args.get(2);
        let token = option(options, "handle_token").and_then(Value::as_str).unwrap_or("vergence").to_string();
        let handle = crate::portal::request_path(unique, &token);
        let Some(c) = self.casts.list.iter_mut().find(|c| c.path == session && c.conn == conn) else {
            return Err("no such session".into());
        };
        if !c.selected || c.live.is_some() || c.start.is_some() {
            self.dbus_request_response(conn, &handle, 2, empty());
            return Ok(handle);
        }
        c.start = Some(handle.clone());
        let asked = Asked {
            conn,
            handle: handle.clone(),
            program: c.program.clone(),
            name: c.name.clone(),
            kind: Kind2::ScreenCast,
        };
        self.portal_question(asked);
        Ok(handle)
    }

    /// OpenPipeWireRemote(session, options): a connection to the session's
    /// PipeWire, for a session that shares.
    pub fn portal_cast_remote(&mut self, conn: u32, args: &[Value]) -> Result<std::os::fd::OwnedFd, String> {
        let session = args.first().and_then(Value::as_str).unwrap_or_default();
        if !self.casts.list.iter().any(|c| c.path == session && c.conn == conn && c.live.is_some()) {
            return Err("the session shares nothing".into());
        }
        let path = pipewire_socket().ok_or("no runtime directory")?;
        let s = std::os::unix::net::UnixStream::connect(&path)
            .map_err(|e| format!("PipeWire is not running for this session ({}): {e}", path.display()))?;
        Ok(s.into())
    }

    /// Session.Close from the program: its share ends, no signal.
    pub fn portal_cast_close(&mut self, conn: u32, path: &str) {
        if let Some(i) = self.casts.list.iter().position(|c| c.path == path && c.conn == conn) {
            let c = self.casts.list.remove(i);
            tracing::info!("screencast: {} closed its session", c.name);
            self.cast_let_go(c);
        }
    }

    /// The connection went: its sessions with it.
    pub fn screencast_forget(&mut self, conn: u32) {
        let gone: Vec<Cast> = {
            let (gone, kept) = std::mem::take(&mut self.casts.list).into_iter().partition(|c| c.conn == conn);
            self.casts.list = kept;
            gone
        };
        for c in gone {
            self.cast_let_go(c);
        }
    }

    /// Allowed (asked, or always): the share starts on the screen under the
    /// pointer.
    pub fn screencast_allowed(&mut self, a: Asked) {
        let Some(i) = self.casts.list.iter().position(|c| c.conn == a.conn && c.start.as_deref() == Some(&a.handle))
        else {
            return;
        };
        let pointer = self.casts.list[i].pointer;
        let source = self
            .output_at_pointer()
            .and_then(|r| self.space.outputs().find(|o| self.space.output_geometry(o) == Some(r)).map(|o| o.name()));
        let started = source.ok_or_else(|| "no screen".to_string()).and_then(|s| self.cast_spawn(i, &s, pointer));
        if let Err(e) = started {
            tracing::warn!("screencast: {}: {e}", a.name);
            self.dbus_request_response(a.conn, &a.handle, 2, empty());
            if let Some(c) = self.casts.list.get_mut(i) {
                c.start = None;
            }
        }
    }

    /// The helper and the view for session `i`.
    fn cast_spawn(&mut self, i: usize, source: &str, pointer: bool) -> Result<(), String> {
        if self.backend.is_none() {
            return Err("only with --drm".into());
        }
        let program =
            helper_path().ok_or("the screen sharing helper (libexec/vergence/vergence-screencast) is not installed")?;
        let output = self.space.outputs().find(|o| o.name() == source).cloned().ok_or("no such screen")?;
        let geo = self.space.output_geometry(&output).ok_or("the screen has no place")?;
        let scale = output.current_scale().fractional_scale();
        // The size its view draws, which is less than the screen's own for a
        // screen larger than H.264 takes: the helper reads rows of this length.
        let (size, _) = crate::drm::record_px(geo.size, scale);
        let shm = ShmFile::new(proto::slot_len(size.0, size.1) * proto::SLOTS as usize).map_err(|e| e.to_string())?;
        let fd = shm.fd();
        let mut command = Command::new(&program);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        // SAFETY: between fork and exec only fcntl, dup2 and close (async-
        // signal-safe): the pictures become the helper's descriptor 3.
        unsafe {
            use std::os::unix::process::CommandExt;
            command.pre_exec(move || {
                let h = fcntl(fd, F_DUPFD, 10);
                if h < 0 || dup2(h, 3) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                close(h);
                Ok(())
            });
        }
        let mut child = command.spawn().map_err(|e| format!("the helper could not start: {e}"))?;
        let (Some(mut to), Some(mut from)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("the helper could not start".into());
        };
        self.casts.serial += 1;
        let serial = self.casts.serial;
        let sender = self.casts_sender();
        std::thread::Builder::new()
            .name("screencast-helper".into())
            .spawn(move || {
                while let Ok(Some((k, body))) = proto::read_frame(&mut from) {
                    if let Some(t) = Told::decode(k, &body) {
                        let _ = sender.send((serial, Some(t)));
                    }
                }
                let _ = child.wait();
                let _ = sender.send((serial, None));
            })
            .map_err(|e| e.to_string())?;
        proto::write(&mut to, &Ask::Start { width: size.0, height: size.1 }.encode()).map_err(|e| e.to_string())?;
        let (view, view_size) = crate::drm::record_view_start(self, source, pointer, false)?;
        tracing::info!("screencast {serial}: {source} {}x{} for {}", size.0, size.1, self.casts.list[i].name);
        self.casts.list[i].live = Some(Live {
            serial,
            view,
            source: source.to_string(),
            size: view_size,
            to,
            shm,
            free: [true, true],
            owed: [vec![(0, 0, view_size.0, view_size.1)], vec![(0, 0, view_size.0, view_size.1)]],
            now: vec![0; proto::slot_len(view_size.0, view_size.1)],
            changed: false,
            node: None,
        });
        Ok(())
    }

    fn casts_sender(&mut self) -> channel::Sender<(u64, Option<Told>)> {
        if let Some(s) = &self.casts.sender {
            return s.clone();
        }
        let (tx, rx) = channel::channel::<(u64, Option<Told>)>();
        let _ = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg((serial, told)) = event {
                state.cast_heard(serial, told);
            }
        });
        self.casts.sender = Some(tx.clone());
        tx
    }

    /// What a helper said (None: it went).
    fn cast_heard(&mut self, serial: u64, told: Option<Told>) {
        let Some(i) = self.casts.list.iter().position(|c| c.live.as_ref().is_some_and(|l| l.serial == serial)) else {
            return;
        };
        match told {
            Some(Told::Ready { node }) => {
                let c = &mut self.casts.list[i];
                let Some(l) = c.live.as_mut() else { return };
                l.node = Some(node);
                tracing::info!("screencast {serial}: {} reads node {node}", c.name);
                let (w, h) = l.size;
                let stream = Value::Struct(vec![
                    Value::U32(node),
                    Value::Array(
                        "{sv}".into(),
                        vec![
                            entry("source_type", Value::U32(MONITOR)),
                            entry("size", Value::Struct(vec![Value::I32(w as i32), Value::I32(h as i32)])),
                            entry("position", Value::Struct(vec![Value::I32(0), Value::I32(0)])),
                        ],
                    ),
                ]);
                let results =
                    Value::Array("{sv}".into(), vec![entry("streams", Value::Array("(ua{sv})".into(), vec![stream]))]);
                if let Some(h) = c.start.take() {
                    let conn = c.conn;
                    self.dbus_request_response(conn, &h, 0, results);
                }
                self.screencast_tile();
            }
            Some(Told::Taken { slot }) => {
                if let Some(l) = self.casts.list[i].live.as_mut()
                    && let Some(f) = l.free.get_mut(slot as usize)
                {
                    *f = true;
                }
            }
            Some(Told::Missing(what)) => {
                tracing::warn!("screencast {serial}: this system has no {what}");
                self.cast_end(i, &format!("this system has no {what}"));
            }
            Some(Told::Failed(why)) => {
                tracing::warn!("screencast {serial}: {why}");
                self.cast_end(i, &why);
            }
            None => self.cast_end(i, "the screen sharing helper ended"),
        }
    }

    /// Ended by us: a waiting Start is told it failed, a share the Closed
    /// signal; the session goes.
    fn cast_end(&mut self, i: usize, why: &str) {
        let c = self.casts.list.remove(i);
        tracing::info!("screencast: {}'s share ended: {why}", c.name);
        if let Some(h) = &c.start {
            self.dbus_request_response(c.conn, h, 2, empty());
        } else {
            self.dbus_session_closed(c.conn, &c.path);
        }
        self.cast_let_go(c);
    }

    /// Its helper told to go, its view stopped, the tile brought up to date.
    fn cast_let_go(&mut self, c: Cast) {
        if let Some(mut l) = c.live {
            let _ = proto::write(&mut l.to, &Ask::Quit.encode());
            crate::drm::remote_stop(self, l.view);
        }
        self.screencast_tile();
    }

    /// Every share ended by us (Stop on the tile, the lock).
    pub fn screencast_end_all(&mut self, why: &str) {
        while let Some(i) = (!self.casts.list.is_empty()).then_some(self.casts.list.len() - 1) {
            self.cast_end(i, why);
        }
    }

    /// On Remote's clock: each share's changes to its helper, when a slot is free.
    pub fn screencast_service(&mut self) {
        for i in 0..self.casts.list.len() {
            let Some(l) = self.casts.list[i].live.as_ref() else { continue };
            if l.node.is_none() {
                continue;
            }
            let view = l.view;
            let replaced = crate::drm::screen_replaced(self, view);
            match crate::drm::view_size(self, view) {
                None => {
                    self.cast_end(i, "its screen went away");
                    return;
                }
                Some(s) if replaced || (s != (0, 0) && s != l.size) => {
                    self.cast_end(i, "its screen changed size");
                    return;
                }
                _ => {}
            }
            let Some(slot) = l.free.iter().position(|f| *f) else { continue };
            let Some(Ok(frame)) = crate::drm::remote_pull(self, view) else { continue };
            let Some(l) = self.casts.list[i].live.as_mut() else { continue };
            let part = (0, 0, l.size.0, l.size.1);
            for (x, y, w, h, px) in &frame.rects {
                if let Some(p) = take_into(&mut l.now, part, *x, *y, *w, *h, px) {
                    l.changed = true;
                    for o in l.owed.iter_mut() {
                        if o.len() >= OWED_MAX {
                            *o = vec![(0, 0, part.2, part.3)];
                        } else {
                            o.push(p);
                        }
                    }
                }
            }
            if !l.changed {
                continue;
            }
            let len = proto::slot_len(part.2, part.3);
            let at = proto::slot_offset(part.2, part.3, slot as u8);
            let owed = std::mem::take(&mut l.owed[slot]);
            copy_owed(&mut l.shm.bytes()[at..at + len], &l.now, part.2, &owed);
            if proto::write(&mut l.to, &Ask::Frame { slot: slot as u8 }.encode()).is_ok() {
                l.free[slot] = false;
                l.changed = false;
            }
        }
    }

    /// Once a second: the lock ends every share.
    pub fn screencast_tick(&mut self) {
        if !self.casts.list.is_empty() && (self.session_locked() || crate::greeter()) {
            self.screencast_end_all("the screen locked");
        }
    }

    /// The dock's tile while any program shares a screen, with Stop.
    fn screencast_tile(&mut self) {
        use vergence_protocol::tile::{Card, Control, ControlKind, Tile, TileState};
        let sharing: Vec<(String, String)> = self
            .casts
            .list
            .iter()
            .filter_map(|c| c.live.as_ref().filter(|l| l.node.is_some()).map(|l| (c.name.clone(), l.source.clone())))
            .collect();
        if sharing.is_empty() {
            self.tile_remove(crate::tiles::Owner::Desktop, "screencast");
            return;
        }
        let title = match sharing.as_slice() {
            [(name, _)] => format!("\u{201c}{name}\u{201d} is sharing your screen"),
            more => format!("{} programs are sharing your screen", more.len()),
        };
        let tile = Tile {
            id: "screencast".into(),
            value: "\u{25CF} Sharing".into(),
            label: sharing[0].0.clone(),
            state: TileState::Problem,
            group: "System".into(),
            icon: String::new(),
            badge: None,
            card: Card {
                title,
                big: String::new(),
                rows: sharing.iter().map(|(n, s)| (n.clone(), s.clone())).collect(),
                chart: Vec::new(),
                controls: vec![Control { id: "stop".into(), label: "Stop sharing".into(), kind: ControlKind::Button }],
                note: "The program sees this screen until you stop it.".into(),
                picture: None,
            },
            page: String::new(),
        };
        self.tile_set(crate::tiles::Owner::Desktop, tile);
    }

    /// `vctl screencast`: the sessions.
    pub fn screencast_report(&self) -> String {
        if self.casts.list.is_empty() {
            return "no sessions".into();
        }
        self.casts
            .list
            .iter()
            .map(|c| {
                let state = match (&c.live, &c.start) {
                    (Some(l), _) => match l.node {
                        Some(n) => format!("sharing {} {}x{} node {n}", l.source, l.size.0, l.size.1),
                        None => format!("starting {}", l.source),
                    },
                    (None, Some(_)) => "asked".into(),
                    (None, None) if c.selected => "selected".into(),
                    _ => "made".into(),
                };
                format!("{} {} {state}", c.name, c.path)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_the_programs_and_its_token() {
        assert_eq!(session_path(":1.42", "s1"), "/org/freedesktop/portal/desktop/session/1_42/s1");
        assert_eq!(session_path(":1.7", "a/b c"), "/org/freedesktop/portal/desktop/session/1_7/abc");
    }
}
