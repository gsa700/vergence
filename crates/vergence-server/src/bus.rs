// The session bus, core side (whitepaper §6.8; bus milestone 1).
//
// $XDG_RUNTIME_DIR/vergence-bus-<wayland socket>, a Unix socket in the user's
// private runtime directory, mode 0600, every connection's peer uid checked
// against ours. The server exports its path as VERGENCE_BUS to everything it
// starts. Messages and wire format: crates/vergence-protocol (bus.rs, wire.rs).
//
// Each connection is a calloop source: readable -> read every whole frame and
// answer it. Replies and events go into the connection's outbox and are
// written at once; what the socket won't take yet waits for a write source
// that is removed as soon as the outbox is empty. A client that lets more than
// OUTBOX_MAX pile up is cut off (shutdown; its read source then sees EOF and
// cleans up), so one stuck client can't grow the server's memory.

use std::{
    collections::{HashMap, HashSet},
    io::{ErrorKind, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
};

use crate::wake::InsertMarked;
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken, generic::Generic};
use vergence_protocol::{
    bus::{ClientMsg, ErrorCode, OutputInfo, ServerMsg, Topic, VERSION},
    wire::FrameReader,
};

use crate::Server;

/// Most bytes a client may leave unread before it is disconnected.
const OUTBOX_MAX: usize = 1 << 20;
/// Descriptors kept for a client's messages to claim; past these, more are closed.
const MAX_WAITING_FDS: usize = 64;

#[derive(Default)]
pub struct Bus {
    clients: HashMap<u32, Conn>,
    /// Frames kept for the compatibility test when VERGENCE_BUS_RECORD names a
    /// folder (vergence_protocol::record); looked for once.
    recorder: Option<vergence_protocol::record::Recorder>,
    recorder_looked: bool,
    next_id: u32,
    /// The monitors as last sent, so unchanged layouts aren't re-sent.
    last_outputs: Option<Vec<OutputInfo>>,
    pub path: Option<PathBuf>,
    /// Agents told this session that agents are off (one notification per
    /// name, so a program asking again and again cannot nag).
    agents_off_told: HashSet<String>,
}

struct Conn {
    stream: UnixStream,
    reader: FrameReader,
    /// Descriptors that came with what has been read, not yet claimed by a
    /// message (native windows' pictures, the clipboard's pipes).
    fds: std::collections::VecDeque<std::os::fd::OwnedFd>,
    /// Set by Hello: the app id the client gave (recorded, not trusted, §7.4).
    app_id: Option<String>,
    /// Set by Hello: the bus version it and the server speak (version 59's
    /// window); nothing newer is sent to it. 0 before Hello.
    version: u32,
    /// Set by the agent interface's Hello: the name the agent gave (cleaned)
    /// and the program the server saw run it (agents.rs); once only.
    agent: Option<crate::agents::Who>,
    uid: u32,
    /// The client's process id, from the socket's peer credentials.
    pid: Option<u32>,
    /// One of Vergence's own confined helpers (HELPERS), known by the
    /// program the kernel says it runs: it may only join the window that
    /// started it and draw there (`helper_may`), so a decoder taken over by
    /// a crafted file cannot ask the desktop to open links or start programs.
    helper: bool,
    /// Agent requests allowed now (a bucket refilled at AGENT_RATE a
    /// second, up to AGENT_BURST) and when it was last filled.
    agent_tokens: (f64, std::time::Instant),
    topics: HashSet<Topic>,
    /// What is waiting to be written: each message's bytes with the
    /// descriptors it carries (a native window's keymap, the clipboard's
    /// pipes), which go out with the write of its first byte (SCM_RIGHTS), so
    /// the client's reader has them when it reads the message.
    outbox: std::collections::VecDeque<Outgoing>,
    /// Bytes waiting in the outbox, for OUTBOX_MAX.
    outbox_len: usize,
    write_source: Option<RegistrationToken>,
    /// Shut down after a protocol error or overflow; its read source removes it.
    closing: bool,
}

struct Outgoing {
    bytes: Vec<u8>,
    /// Bytes of it already written.
    sent: usize,
    /// Sent with the first write of it; empty after that.
    fds: Vec<std::os::fd::OwnedFd>,
}

/// Is something answering on this socket path (a live server)?
pub fn socket_is_live(path: &std::path::Path) -> bool {
    UnixStream::connect(path).is_ok()
}

/// The session's name: the first number whose bus no running server holds
/// (as Wayland numbers its sockets), so a session nested in another, or a
/// test session beside one, names its sockets apart.
pub fn free_session_name(runtime: &std::path::Path) -> String {
    (1..)
        .map(|n: u32| n.to_string())
        .find(|n| !socket_is_live(&vergence_protocol::bus_socket_for(runtime, n)))
        .unwrap_or_default()
}

pub fn listen(state: &mut Server) {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        return tracing::warn!("bus: no XDG_RUNTIME_DIR");
    };
    state.session_name = free_session_name(&runtime);
    let path = vergence_protocol::bus_socket_for(&runtime, &state.session_name);
    if socket_is_live(&path) {
        return tracing::warn!("bus: {} belongs to a running server; no bus here", path.display());
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => return tracing::warn!("bus: {}: {e}", path.display()),
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    let _ = listener.set_nonblocking(true);
    let res = state.loop_handle.insert_marked(Generic::new(listener, Interest::READ, Mode::Level), |_, l, state| {
        while let Ok((stream, _)) = l.accept() {
            state.bus_accept(stream);
        }
        Ok(PostAction::Continue)
    });
    match res {
        Ok(_) => {
            tracing::info!("bus {}", path.display());
            // Everything the server starts from now on finds the bus.
            unsafe { std::env::set_var(vergence_protocol::BUS_ENV, &path) };
            state.bus.path = Some(path);
        }
        Err(e) => tracing::warn!("bus: {e}"),
    }
}

/// Vergence's confined helpers that join a window on the bus: the program
/// names they run as (the kernel's, not what they say).
const HELPERS: [&str; 1] = ["vergence-play"];

/// Whether process `pid` runs one of HELPERS.
fn is_helper(pid: u32) -> bool {
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .and_then(|p| p.file_name().map(|n| HELPERS.iter().any(|h| n == *h)))
        .unwrap_or(false)
}

/// What a helper may ask: its Hello and Ping, and to join its window and
/// draw there; nothing that reaches past that window.
fn helper_may(m: &ClientMsg) -> bool {
    use vergence_protocol::window::WinRequest as W;
    matches!(
        m,
        ClientMsg::Hello { .. }
            | ClientMsg::Ping { .. }
            | ClientMsg::Window(W::EmbedJoin { .. } | W::AckConfigure { .. } | W::Attach { .. })
    )
}

/// Agent requests a second, and how many may come at once.
const AGENT_RATE: f64 = 40.0;
const AGENT_BURST: f64 = 80.0;

impl Server {
    fn bus_accept(&mut self, stream: UnixStream) {
        let ours = crate::control::our_uid();
        let uid = match crate::control::peer_uid(&stream) {
            Some(uid) if uid == ours => uid,
            other => return tracing::warn!("bus: refused a connection from uid {other:?}"),
        };
        if stream.set_nonblocking(true).is_err() {
            return;
        }
        let Ok(write_half) = stream.try_clone() else { return };
        self.bus.next_id = self.bus.next_id.wrapping_add(1).max(1);
        let id = self.bus.next_id;
        let res =
            self.loop_handle.insert_marked(Generic::new(stream, Interest::READ, Mode::Level), move |_, s, state| {
                Ok(if state.bus_readable(id, s) { PostAction::Continue } else { PostAction::Remove })
            });
        if let Err(e) = res {
            return tracing::warn!("bus: {e}");
        }
        let pid = crate::control::peer_pid(&write_half);
        let helper = pid.is_some_and(is_helper);
        self.bus.clients.insert(
            id,
            Conn {
                stream: write_half,
                reader: FrameReader::new(),
                fds: Default::default(),
                app_id: None,
                version: 0,
                agent: None,
                agent_tokens: (AGENT_BURST, std::time::Instant::now()),
                uid,
                pid,
                helper,
                topics: HashSet::new(),
                outbox: Default::default(),
                outbox_len: 0,
                write_source: None,
                closing: false,
            },
        );
        tracing::debug!("bus: client {id} connected");
    }

    /// Read what has arrived and answer it; false when the connection is
    /// finished (its source is then removed).
    fn bus_readable(&mut self, id: u32, stream: &UnixStream) -> bool {
        let mut buf = [0u8; 8192];
        let mut eof = false;
        loop {
            let Some(c) = self.bus.clients.get_mut(&id) else { return false };
            match vergence_protocol::sock::recv_with_fds(stream, &mut buf, &mut c.fds, MAX_WAITING_FDS) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(n) => {
                    c.reader.push(&buf[..n]);
                    if c.reader.pending() > OUTBOX_MAX {
                        tracing::warn!("bus: client {id} sent an oversized burst");
                        eof = true;
                        break;
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    eof = true;
                    break;
                }
            }
        }
        // Answer every whole frame, even when the client has already hung up.
        loop {
            let Some(c) = self.bus.clients.get_mut(&id) else { return false };
            if c.closing {
                break;
            }
            match c.reader.next_frame() {
                Ok(Some(frame)) => match {
                    let had = c.fds.len();
                    ClientMsg::decode_with_fds(&frame, &mut c.fds).map(|m| (m, had == c.fds.len()))
                } {
                    Ok((m, no_fds)) => {
                        // Kept for the compatibility test (none that carry descriptors).
                        if no_fds && let Some(r) = self.bus_recorder() {
                            r.record(vergence_protocol::record::Dir::FromClient, frame.opcode, &frame.payload);
                        }
                        self.bus_handle(id, m)
                    }
                    // A window message that does not add up (its descriptors may
                    // be out of step with its frames): the connection ends.
                    Err(u) if vergence_protocol::window::is_window_opcode(frame.opcode) => {
                        tracing::warn!("bus: client {id}: window message {}: {}; disconnecting", frame.opcode, u.error);
                        eof = true;
                        break;
                    }
                    Err(u) => {
                        let hello = self.bus.clients.get(&id).is_some_and(|c| c.app_id.is_some());
                        let code = if hello { u.code } else { ErrorCode::NoHello };
                        self.bus_send(id, ServerMsg::Error { serial: u.serial, code, message: u.error.to_string() });
                        if !hello {
                            self.bus_close(id);
                        }
                    }
                },
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!("bus: client {id}: {e}; disconnecting");
                    eof = true;
                    break;
                }
            }
        }
        if eof {
            self.bus_forget(id);
            return false;
        }
        true
    }

    fn bus_handle(&mut self, id: u32, m: ClientMsg) {
        let Some(c) = self.bus.clients.get_mut(&id) else { return };
        if c.helper && !helper_may(&m) {
            tracing::warn!(
                "bus: client {id}, a confined helper (pid {:?}), asked for more than drawing its part: closed",
                c.pid
            );
            return self.bus_close(id);
        }
        let hello = c.app_id.is_some();
        match m {
            ClientMsg::Hello { version, app_id, oldest } => {
                if hello {
                    return self.bus_send(
                        id,
                        ServerMsg::Error { serial: 0, code: ErrorCode::BadMessage, message: "second Hello".into() },
                    );
                }
                // The version both speak (bus version 59): from the floor up to ours,
                // a newer client taken at ours when it can work with it.
                let Some(agreed) = vergence_protocol::bus::agreed(version, oldest) else {
                    let floor = vergence_protocol::bus::FLOOR;
                    self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial: 0,
                            code: ErrorCode::Version,
                            message: if oldest > VERSION {
                                format!(
                                    "this program needs a newer Vergence (bus version {oldest}; this one speaks up to {VERSION})"
                                )
                            } else {
                                format!(
                                    "this program is too old for this Vergence (bus version {version}; it speaks {floor} to {VERSION})"
                                )
                            },
                        },
                    );
                    return self.bus_close(id);
                };
                tracing::info!("bus: client {id} is {app_id:?} (uid {}, bus version {agreed})", c.uid);
                c.app_id = Some(app_id);
                c.version = agreed;
                self.bus_send(id, ServerMsg::Welcome { version: agreed, client_id: id });
            }
            _ if !hello => {
                self.bus_send(
                    id,
                    ServerMsg::Error { serial: 0, code: ErrorCode::NoHello, message: "say Hello first".into() },
                );
                self.bus_close(id);
            }
            ClientMsg::Ping { serial } => self.bus_send(id, ServerMsg::Pong { serial }),
            ClientMsg::GetOutputs { serial } => {
                let outputs = self.bus_outputs();
                self.bus_send(id, ServerMsg::Outputs { serial, outputs, setup: self.memory.setup.clone() });
            }
            ClientMsg::Notify { serial, replaces, summary, body, urgency, timeout_ms, actions } => {
                let app = c.app_id.clone().unwrap_or_default();
                let req = crate::notify::Request { app, replaces, summary, body, urgency, timeout_ms, actions };
                let nid = self.notify(crate::notify::Origin::Bus(id), req);
                self.bus_send(id, ServerMsg::Notified { serial, id: nid });
            }
            ClientMsg::CloseNotification { serial, id: nid } => {
                if self.notify_close(crate::notify::Origin::Bus(id), nid) {
                    self.bus_send(id, ServerMsg::Done { serial });
                } else {
                    self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial,
                            code: ErrorCode::Denied,
                            message: format!("no notification {nid} of yours"),
                        },
                    );
                }
            }
            // Live tiles (tiles.rs).
            ClientMsg::SetTile { serial, tile } => match self.tile_from_client(id, tile) {
                Ok(()) => self.bus_send(id, ServerMsg::Done { serial }),
                Err(message) => self.bus_send(id, ServerMsg::Error { serial, code: ErrorCode::Denied, message }),
            },
            ClientMsg::RemoveTile { serial, id: tile } => {
                if self.tile_remove(crate::tiles::Owner::Client(id), &tile) {
                    self.bus_send(id, ServerMsg::Done { serial });
                } else {
                    self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial,
                            code: ErrorCode::Denied,
                            message: format!("no tile {tile:?} of yours"),
                        },
                    );
                }
            }
            // Privacy > Agents (agents.rs; bus v27).
            // Not for agents: they neither read nor change who may do what.
            ClientMsg::ListGrants { serial } | ClientMsg::RevokeGrants { serial, .. } if c.agent.is_some() => {
                self.bus_send(
                    id,
                    ServerMsg::Error {
                        serial,
                        code: ErrorCode::Denied,
                        message: "agents do not see or change grants".into(),
                    },
                );
            }
            ClientMsg::ListGrants { serial } => {
                let grants = self.agents_grants();
                self.bus_send(id, ServerMsg::Grants { serial, grants });
            }
            ClientMsg::RevokeGrants { serial, agent, program, app } => {
                self.agents_revoke(&agent, &program, &app);
                self.bus_send(id, ServerMsg::Done { serial });
            }
            ClientMsg::ListPlaces { serial } => {
                let apps = self.places_apps();
                self.bus_send(id, ServerMsg::Places { serial, apps });
            }
            ClientMsg::ForgetPlaces { serial, app } => {
                self.forget_places(&app);
                self.bus_send(id, ServerMsg::Done { serial });
            }
            // Force Quit (forcequit.rs).
            // Its loop answered (forcequit.rs's "not responding").
            ClientMsg::Alive { .. } => {
                self.alive_asked.remove(&id);
            }
            ClientMsg::ListApps { serial } => {
                let apps = self.running_apps();
                let m = ServerMsg::Apps { serial, apps };
                // Past the frame limit bus_send could only log it, and the
                // asking app would wait for ever: it hears why instead.
                if let Err(e) = m.encode_with_fds() {
                    tracing::warn!("bus: the apps list does not fit a frame: {e}");
                    self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial,
                            code: ErrorCode::Failed,
                            message: "the list of running apps is too large to send".into(),
                        },
                    );
                } else {
                    self.bus_send(id, m);
                }
            }
            ClientMsg::ServerGpu { serial } => {
                let clients = self.own_gpu();
                self.bus_send(id, ServerMsg::ServerGpu { serial, pid: std::process::id(), clients });
            }
            ClientMsg::ForceQuit { serial, app } => match self.force_quit(&app) {
                Ok(_) => self.bus_send(id, ServerMsg::Done { serial }),
                Err(message) => self.bus_send(
                    id,
                    ServerMsg::Error { serial, code: vergence_protocol::bus::ErrorCode::Denied, message },
                ),
            },
            // A screen filled for a meter to read (measure.rs; bus v75).
            ClientMsg::Measure { serial, screen, color } => self.measure_asked(id, serial, screen, color),
            ClientMsg::LitFor { serial, screen } => self.lit_for_asked(id, serial, &screen),
            // Its colors corrected by its profile, or not (color.rs; bus v76).
            ClientMsg::Correct { serial, screen, on, filled } => {
                self.correct_asked(id, serial, &screen, on, filled);
            }
            // An app opens the Log Out dialog (session_dialog.rs; bus v60):
            // Settings after a login shell change. The person answers it.
            ClientMsg::LogOutDialog { serial } => {
                if self.session_locked() || crate::greeter() {
                    self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial,
                            code: vergence_protocol::bus::ErrorCode::Denied,
                            message: "the screen is locked".into(),
                        },
                    );
                } else {
                    tracing::info!("session: the log out dialog, asked for by client {id}");
                    self.session_dialog_open();
                    self.bus_send(id, ServerMsg::Done { serial });
                }
            }
            // The Screenshot app opens the bar (capture.rs; bus v32).
            ClientMsg::ScreenshotBar { serial } => {
                if self.session_locked() || crate::greeter() {
                    self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial,
                            code: vergence_protocol::bus::ErrorCode::Denied,
                            message: "the screen is locked".into(),
                        },
                    );
                } else {
                    self.bar_open(false);
                    self.bus_send(id, ServerMsg::Done { serial });
                }
            }
            // Files and links opened by type (files milestone 1; shelf.rs).
            ClientMsg::Open { serial, items, app } => match self.open_items(&items, &app) {
                Ok(()) => self.bus_send(id, ServerMsg::Done { serial }),
                Err(message) => {
                    tracing::info!("open: {message}");
                    self.bus_send(id, ServerMsg::Error { serial, code: ErrorCode::Failed, message })
                }
            },
            ClientMsg::GetSettings { serial } => {
                let settings = crate::settings::all(&self.settings.current);
                self.bus_send(id, ServerMsg::Settings { serial, complete: true, settings });
            }
            // Copies and downloads (transfers.rs; bus v78). Not for agents, who
            // see the window that shows them where they are let to.
            ClientMsg::Subscribe { serial, topic: Topic::Transfers }
            | ClientMsg::Transfer { serial, .. }
            | ClientMsg::TransferAct { serial, .. }
                if c.agent.is_some() =>
            {
                let message = "agents do not see or change the list of transfers".into();
                self.bus_send(id, ServerMsg::Error { serial, code: ErrorCode::Denied, message });
            }
            ClientMsg::Transfer { serial, job, say } => self.transfer_said(id, serial, job, say),
            ClientMsg::TransferAct { serial, id: job, act } => self.transfer_act(id, serial, job, act),
            ClientMsg::Subscribe { serial, topic } => {
                c.topics.insert(topic);
                self.bus_send(id, ServerMsg::Done { serial });
                // The topic's state now, so the client never has to ask separately.
                match topic {
                    Topic::Outputs => {
                        let outputs = self.bus_outputs();
                        self.bus_send(id, ServerMsg::Outputs { serial: 0, outputs, setup: self.memory.setup.clone() });
                    }
                    Topic::Settings => {
                        let settings = crate::settings::all(&self.settings.current);
                        self.bus_send(id, ServerMsg::Settings { serial: 0, complete: true, settings });
                    }
                    Topic::Inputs => {
                        let m = self.bus_inputs();
                        self.bus_send(id, m);
                    }
                    Topic::Drives => {
                        let m = self.bus_drives();
                        self.bus_send(id, m);
                    }
                    Topic::Holds => {
                        let m = self.bus_holds();
                        self.bus_send(id, m);
                    }
                    Topic::Transfers => {
                        let m = self.bus_transfers();
                        self.bus_send(id, m);
                    }
                }
            }
            ClientMsg::Unsubscribe { serial, topic } => {
                c.topics.remove(&topic);
                self.bus_send(id, ServerMsg::Done { serial });
            }
            // A drive ejected or mounted, a disk image mounted (drives.rs, bus v34).
            ClientMsg::Drive { serial, action, path } => self.drive_action(id, serial, action, path),
            // Windows on the native protocol (native milestone 1, native.rs).
            ClientMsg::Window(req) => self.native_request(id, req),
            // The agent interface (meaning milestone 1, step 3; meaning.rs).
            ClientMsg::Agent(vergence_protocol::agent::AgentRequest::Hello { serial, name, key }) => {
                let name = crate::agents::clean_agent_name(&name);
                if !crate::meaning::agents_allowed() {
                    // Off by default (defaults milestone 1):
                    // the person is told once that an agent asked, and where
                    // to turn agents on, rather than the agent failing unseen.
                    if self.bus.agents_off_told.insert(name.clone()) {
                        let shown =
                            if name.is_empty() { "An agent".to_string() } else { format!("\u{201c}{name}\u{201d}") };
                        self.notify(
                            crate::notify::Origin::Server,
                            crate::notify::Request {
                                app: "Agents".into(),
                                replaces: 0,
                                summary: format!("{shown} asked to use your apps"),
                                body: "Agents are off. Settings > Privacy > Agents turns them on; each app is still asked about first.".into(),
                                urgency: 1,
                                timeout_ms: -1,
                                actions: Vec::new(),
                            },
                        );
                    }
                    return self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial,
                            code: ErrorCode::Denied,
                            message: "agents are turned off (Settings > Privacy > Agents)".into(),
                        },
                    );
                }
                if name.is_empty() {
                    return self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial,
                            code: ErrorCode::BadMessage,
                            message: "an agent needs a name".into(),
                        },
                    );
                }
                if self.bus.clients.get(&id).is_some_and(|c| c.agent.is_some()) {
                    return self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial,
                            code: ErrorCode::BadMessage,
                            message: "an agent says who it is once".into(),
                        },
                    );
                }
                if let Some(c) = self.bus.clients.get_mut(&id) {
                    let program = c
                        .pid
                        .and_then(vergence_dm::elevate::program_path)
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    // Only the key's hash is kept (agents.tsv too): the key stays the agent's.
                    let key = key.trim();
                    let key = if key.len() >= 32 && key.bytes().all(|b| b.is_ascii_graphic()) {
                        vergence_types::sha256::hex(&vergence_types::sha256::sha256(key.as_bytes()))
                    } else {
                        String::new()
                    };
                    tracing::info!(
                        "bus: client {id} is the agent {name:?} ({program}, {})",
                        if key.is_empty() { "no key: short grants only" } else { "with a key" }
                    );
                    c.agent = Some(crate::agents::Who { name, program, key });
                }
                self.bus_send(id, ServerMsg::Done { serial });
            }
            ClientMsg::Agent(r) => {
                if !crate::meaning::agents_allowed() {
                    return self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial: r.serial(),
                            code: ErrorCode::Denied,
                            message: "agents are turned off (Settings > Privacy > Agents)".into(),
                        },
                    );
                }
                if self.bus.clients.get(&id).is_none_or(|c| c.agent.is_none()) {
                    return self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial: r.serial(),
                            code: ErrorCode::Denied,
                            message: "say who the agent is first (the agent interface's Hello)".into(),
                        },
                    );
                }
                // Bounded (Fable's review): a looping agent cannot hold the server.
                if let Some(c) = self.bus.clients.get_mut(&id) {
                    let (tokens, at) = c.agent_tokens;
                    let tokens = (tokens + at.elapsed().as_secs_f64() * AGENT_RATE).min(AGENT_BURST);
                    if tokens < 1.0 {
                        c.agent_tokens = (tokens, std::time::Instant::now());
                        return self.bus_send(
                            id,
                            ServerMsg::Error {
                                serial: r.serial(),
                                code: ErrorCode::Failed,
                                message: "too many requests; slow down".into(),
                            },
                        );
                    }
                    c.agent_tokens = (tokens - 1.0, std::time::Instant::now());
                }
                // Nothing is read or done while the screen is locked.
                if self.lock.on {
                    return self.bus_send(
                        id,
                        ServerMsg::Error {
                            serial: r.serial(),
                            code: ErrorCode::Denied,
                            message: "the screen is locked".into(),
                        },
                    );
                }
                self.agent_request(id, r);
            }
        }
    }

    /// Queue a message for a client and write what the socket takes now.
    /// The frame recorder, if VERGENCE_BUS_RECORD asked for one.
    fn bus_recorder(&mut self) -> Option<&mut vergence_protocol::record::Recorder> {
        if !self.bus.recorder_looked {
            self.bus.recorder_looked = true;
            self.bus.recorder = vergence_protocol::record::Recorder::from_env();
        }
        self.bus.recorder.as_mut()
    }

    /// Whether bus client `id` speaks bus version `v` (0, a version not
    /// agreed yet, speaks none newer than the oldest taken).
    pub(crate) fn client_speaks(&self, id: u32, v: u32) -> bool {
        self.bus.clients.get(&id).is_some_and(|c| c.version >= v)
    }

    pub(crate) fn bus_send(&mut self, id: u32, m: ServerMsg) {
        // Nothing newer than the version agreed with the client (bus version 59).
        if let Some(c) = self.bus.clients.get(&id)
            && c.version != 0
            && m.since() > c.version
        {
            return tracing::debug!("bus: not sent to client {id} (bus version {}): {m:?}", c.version);
        }
        // A window's input, counted and timed (latency.rs).
        if let ServerMsg::Window(ev) = &m
            && ev.input_window().is_some()
        {
            let app = self.bus_app_id(id);
            self.latency.sent(id, ev, || app);
        }
        let (bytes, raw) = match m.encode_with_fds() {
            Ok(b) => b,
            Err(e) => return tracing::warn!("bus: can't encode {m:?}: {e}"),
        };
        // Kept for the compatibility test: the frame's opcode and payload past its header.
        if raw.is_empty()
            && bytes.len() >= 6
            && let Some(r) = self.bus_recorder()
        {
            r.record(vergence_protocol::record::Dir::ToClient, u16::from_le_bytes([bytes[4], bytes[5]]), &bytes[6..]);
        }
        // Our own copies of the message's descriptors, kept until written:
        // the message (and the files it names) may be dropped before then.
        // SAFETY: each raw descriptor belongs to `m`, alive for this statement.
        let fds = match raw
            .iter()
            .map(|fd| unsafe { std::os::fd::BorrowedFd::borrow_raw(*fd) }.try_clone_to_owned())
            .collect::<std::io::Result<Vec<_>>>()
        {
            Ok(f) => f,
            Err(e) => return tracing::warn!("bus: can't keep the descriptors of {m:?}: {e}"),
        };
        let Some(c) = self.bus.clients.get_mut(&id) else { return };
        if c.closing {
            return;
        }
        if c.outbox_len + bytes.len() > OUTBOX_MAX {
            tracing::warn!("bus: client {id} ({:?}) isn't reading; disconnecting", c.app_id);
            return self.bus_close(id);
        }
        c.outbox_len += bytes.len();
        c.outbox.push_back(Outgoing { bytes, sent: 0, fds });
        if !self.bus_flush(id) {
            self.bus_watch_writable(id);
        }
    }

    /// Write as much of the outbox as the socket takes; true when it is empty.
    fn bus_flush(&mut self, id: u32) -> bool {
        let Some(c) = self.bus.clients.get_mut(&id) else { return true };
        while let Some(o) = c.outbox.front_mut() {
            let rest = &o.bytes[o.sent..];
            let res = if o.fds.is_empty() {
                (&c.stream).write(rest)
            } else {
                use std::os::fd::AsRawFd;
                let raw: Vec<std::os::fd::RawFd> = o.fds.iter().map(|f| f.as_raw_fd()).collect();
                vergence_protocol::sock::send_with_fds(&c.stream, rest, &raw)
            };
            match res {
                Ok(0) => break,
                Ok(n) => {
                    // The descriptors went with these bytes; the kernel holds its own copies.
                    o.fds.clear();
                    o.sent += n;
                    c.outbox_len -= n;
                    if o.sent == o.bytes.len() {
                        c.outbox.pop_front();
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => {
                    // The client is gone; its read source sees EOF and cleans up.
                    c.outbox.clear();
                    c.outbox_len = 0;
                    c.closing = true;
                    break;
                }
            }
        }
        c.outbox.is_empty()
    }

    fn bus_watch_writable(&mut self, id: u32) {
        let Some(c) = self.bus.clients.get_mut(&id) else { return };
        if c.write_source.is_some() {
            return;
        }
        let Ok(half) = c.stream.try_clone() else { return self.bus_close(id) };
        let res =
            self.loop_handle.insert_marked(Generic::new(half, Interest::WRITE, Mode::Level), move |_, _, state| {
                if state.bus_flush(id) {
                    if let Some(c) = state.bus.clients.get_mut(&id) {
                        c.write_source = None;
                    }
                    Ok(PostAction::Remove)
                } else {
                    Ok(PostAction::Continue)
                }
            });
        match res {
            Ok(token) => c.write_source = Some(token),
            Err(e) => {
                tracing::warn!("bus: {e}");
                self.bus_close(id);
            }
        }
    }

    /// A client's process id, from its socket (for `vctl windows`).
    pub(crate) fn bus_pid(&self, id: u32) -> Option<u32> {
        self.bus.clients.get(&id).and_then(|c| c.pid)
    }

    /// The application id a client gave in its Hello (recorded, not trusted, §7.4).
    /// Whether a program that calls itself `app` is connected.
    pub(crate) fn bus_has(&self, app: &str) -> bool {
        self.bus.clients.values().any(|c| c.app_id.as_deref() == Some(app))
    }

    pub(crate) fn bus_app_id(&self, id: u32) -> String {
        self.bus.clients.get(&id).and_then(|c| c.app_id.clone()).unwrap_or_default()
    }

    /// A process's clients that said Hello (an app's), lowest first.
    pub(crate) fn bus_apps_of_pid(&self, pid: u32) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .bus
            .clients
            .iter()
            .filter(|(_, c)| c.pid == Some(pid) && c.app_id.is_some())
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// End a client's connection (a native window message that did not add up).
    pub(crate) fn bus_end(&mut self, id: u32) {
        self.bus_close(id);
    }

    /// End a connection after its last queued message: shut it down so its
    /// read source sees EOF and removes it.
    fn bus_close(&mut self, id: u32) {
        let _ = self.bus_flush(id);
        if let Some(c) = self.bus.clients.get_mut(&id) {
            c.closing = true;
            let _ = c.stream.shutdown(std::net::Shutdown::Both);
        }
    }

    /// The connection is finished: drop its state and its write source.
    /// The name an agent gave (agents.rs), if this client is one.
    pub fn bus_agent_name(&self, id: u32) -> Option<String> {
        self.bus.clients.get(&id).and_then(|c| c.agent.as_ref().map(|w| w.name.clone()))
    }

    /// Who an agent is: its name and the program the server saw run it.
    pub fn bus_agent_who(&self, id: u32) -> Option<crate::agents::Who> {
        self.bus.clients.get(&id).and_then(|c| c.agent.clone())
    }

    /// Every agent connected now (the stop keys stop each in that tab).
    pub fn bus_agents_connected(&self) -> Vec<crate::agents::Who> {
        let mut out: Vec<crate::agents::Who> = self.bus.clients.values().filter_map(|c| c.agent.clone()).collect();
        out.dedup();
        out
    }

    fn bus_forget(&mut self, id: u32) {
        if let Some(c) = self.bus.clients.remove(&id) {
            if let Some(t) = c.write_source {
                self.loop_handle.remove(t);
            }
            tracing::debug!("bus: client {id} ({:?}) left", c.app_id);
        }
        // Its native windows go with it (native.rs), and its tiles (tiles.rs).
        self.native_forget(id);
        self.measure_forget(id);
        self.holds_changed();
        self.latency.client_gone(id);
        self.tiles_forget(id);
        self.agents_forget(id);
        self.transfers_forget(id);
    }

    /// The monitors as the bus describes them, left to right.
    pub fn bus_outputs(&self) -> Vec<OutputInfo> {
        let mut out: Vec<OutputInfo> = self
            .space
            .outputs()
            .filter_map(|o| {
                let g = self.space.output_geometry(o)?;
                Some(OutputInfo {
                    id: self.monitor_id(&o.name()),
                    name: o.name(),
                    description: o.physical_properties().model,
                    x: g.loc.x,
                    y: g.loc.y,
                    width: g.size.w,
                    height: g.size.h,
                    scale: o.current_scale().fractional_scale(),
                    note: self.scale_notes.get(&o.name()).map(|s| s.how.clone()).unwrap_or_default(),
                    default_scale: self.scale_notes.get(&o.name()).map(|s| s.default).unwrap_or(1.0),
                    base_scale: self.scale_notes.get(&o.name()).map(|s| s.base).unwrap_or(1.0),
                    shown_by: self.gpu_words(&o.name(), false),
                    drawn_by: self.gpu_words(&o.name(), true),
                    modes: self.backend.as_ref().map(|b| b.modes_of(&o.name()).0).unwrap_or_default(),
                    mode: self.backend.as_ref().map_or(u32::MAX, |b| b.modes_of(&o.name()).1),
                    text_ratio: self.scale_notes.get(&o.name()).map_or(1.0, |s| s.text_ratio),
                    vrr: self.backend.as_ref().is_some_and(|b| b.vrr_capable(&o.name())),
                })
            })
            .collect();
        out.sort_by_key(|o| (o.x, o.y));
        out
    }

    pub fn bus_notification_closed(&mut self, client: u32, id: u32, reason: u32) {
        self.bus_send(client, ServerMsg::NotificationClosed { id, reason });
    }

    pub fn bus_action_invoked(&mut self, client: u32, id: u32, key: &str) {
        self.bus_send(client, ServerMsg::ActionInvoked { id, key: key.into() });
    }

    /// The settings files were written (settings.rs): every program is
    /// told (one that speaks an older bus is sent nothing).
    pub fn bus_desktop_changed(&mut self) {
        let ids: Vec<u32> = self.bus.clients.keys().copied().collect();
        for id in ids {
            self.bus_send(id, ServerMsg::DesktopChanged);
        }
    }

    /// Settings changed (settings.rs): subscribers get the changed ones.
    pub fn bus_settings_changed(&mut self, changed: &[vergence_protocol::bus::Setting]) {
        let ids: Vec<u32> =
            self.bus.clients.iter().filter(|(_, c)| c.topics.contains(&Topic::Settings)).map(|(id, _)| *id).collect();
        for id in ids {
            self.bus_send(id, ServerMsg::Settings { serial: 0, complete: false, settings: changed.to_vec() });
        }
    }

    /// The clients subscribed to a topic.
    pub fn bus_subscribers(&self, topic: Topic) -> Vec<u32> {
        self.bus.clients.iter().filter(|(_, c)| c.topics.contains(&topic)).map(|(id, _)| *id).collect()
    }

    /// Call after monitors were added, removed, moved or rescaled: subscribers
    /// get the new list (once, and only if it changed).
    pub fn bus_outputs_changed(&mut self) {
        self.meter_screens();
        // The shelf stands on one of the screens (shelf.rs).
        self.shelf_moved();
        let outputs = self.bus_outputs();
        if self.bus.last_outputs.as_ref() == Some(&outputs) {
            return;
        }
        self.bus.last_outputs = Some(outputs.clone());
        let ids: Vec<u32> =
            self.bus.clients.iter().filter(|(_, c)| c.topics.contains(&Topic::Outputs)).map(|(id, _)| *id).collect();
        for id in ids {
            self.bus_send(
                id,
                ServerMsg::Outputs { serial: 0, outputs: outputs.clone(), setup: self.memory.setup.clone() },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_protocol::window::WinRequest as W;

    #[test]
    fn a_helper_may_only_join_and_draw() {
        assert!(helper_may(&ClientMsg::Ping { serial: 1 }));
        assert!(helper_may(&ClientMsg::Window(W::AckConfigure { window: 1, serial: 2 })));
        assert!(!helper_may(&ClientMsg::Open {
            serial: 1,
            items: vec!["https://example.com".into()],
            app: String::new()
        }));
        assert!(!helper_may(&ClientMsg::GetSettings { serial: 1 }));
    }

    #[test]
    fn this_test_is_no_helper() {
        assert!(!is_helper(std::process::id()));
    }
}
