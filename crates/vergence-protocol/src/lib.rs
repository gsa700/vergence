//! Vergence's native protocol: the session bus and native windows, the messages and wire format
//! the server and its clients share.
//!
//! Whitepaper §6. The session bus (§6.8, [`bus`]) and native windows ([`window`]: pictures,
//! input, the clipboard, placement under Contract 2, meaning under Contract 3) share one
//! connection; [`agent`] is the agent interface, [`tile`] the dock's live tiles, [`commands`]
//! an app's menu commands by role, [`web`] the web protocol between a program and vergence-web
//! (its own socket, not the bus). Used by vergence-server (the other end), vergence-ui (the
//! toolkit), vergence-widgets, vergence-shell, vergence-media and the
//! apps that talk to the bus. Its own programs (src/bin): `vbus` (the bus from a shell),
//! `vagent` and `vergence-agent-mcp` (the agent interface), `vtile` (a live tile from a script),
//! `vergence-screenshot`.
//!
//! Our own code, with no dependencies (§8, "Our own parts").
//!
//! Start reading: [`wire`] (frames and field encoding), [`bus`] (the bus messages and the
//! version history), [`Client`] (connecting and the Hello), then [`window`] and [`sock`]
//! (descriptors beside the bytes).
//!
//! Rules: **the bus grows by addition** (since version 59): the server takes clients from
//! `bus::FLOOR` to `bus::VERSION`, Hello and Welcome agree on the version both speak, and a change
//! is a new message or a new field at a message's end (see [`bus`]'s notes). Every frame from a
//! peer is untrusted: decoding never panics (the fuzz tests run with `cargo test`).

pub mod agent;
pub mod bus;
pub mod commands;
pub mod record;
pub mod shm;
pub mod sock;
pub mod tile;
pub mod transfers;
pub mod web;
pub mod window;
pub mod wire;

use std::{os::unix::net::UnixStream, path::PathBuf};

use bus::{ClientMsg, ServerMsg, VERSION};
use wire::{FrameReader, WireError};

/// The environment variable that names the bus socket, set by the server for
/// everything it starts. Our programs find the session by it alone: a
/// Vergence session needs no Wayland (`WAYLAND_DISPLAY` is for programs of
/// other desktops).
pub const BUS_ENV: &str = "VERGENCE_BUS";

/// The render node the server draws the screens with ("/dev/dri/renderD129"),
/// in the environment of everything the session starts: apps and the web
/// view draw on that GPU, since a picture drawn on another (a laptop's NVIDIA
/// card listed before its Intel GPU) is shown empty.
pub const RENDER_NODE_ENV: &str = "VERGENCE_RENDER_NODE";

/// Render node numbers to try, in order: the session's own GPU first
/// (`RENDER_NODE_ENV`), then the rest from renderD128.
pub fn render_nodes() -> Vec<u32> {
    render_nodes_from(std::env::var(RENDER_NODE_ENV).ok().as_deref())
}

fn render_nodes_from(env: Option<&str>) -> Vec<u32> {
    let first = env.and_then(|p| p.strip_prefix("/dev/dri/renderD")).and_then(|n| n.parse::<u32>().ok());
    first.into_iter().chain((128..136).filter(|n| Some(*n) != first)).collect()
}

/// The bus socket for a server whose Wayland socket is `wayland_name`:
/// `$XDG_RUNTIME_DIR/vergence-bus-<wayland_name>`, so a nested server and the
/// session's own never share one.
pub fn bus_socket_for(runtime_dir: &std::path::Path, session: &str) -> PathBuf {
    runtime_dir.join(format!("vergence-bus-{session}"))
}

/// The session's name from the bus's path (`.../vergence-bus-1` -> `1`),
/// for what else is named by the session (Navigate's one-window socket).
pub fn session_of(bus: &std::path::Path) -> Option<String> {
    bus.file_name()?.to_str()?.strip_prefix("vergence-bus-").map(str::to_string)
}

/// Where a client finds the bus: `$VERGENCE_BUS` (a path, or a name inside
/// `$XDG_RUNTIME_DIR`), and nothing else.
pub fn socket_path() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os(BUS_ENV)?);
    if p.is_absolute() {
        return Some(p);
    }
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(p))
}

#[derive(Debug)]
pub enum ClientError {
    Io(std::io::Error),
    Wire(WireError),
    /// The server said no (its error code and message).
    Refused(bus::ErrorCode, String),
    /// The server answered with something that doesn't fit the request.
    Unexpected(ServerMsg),
    /// No bus socket could be found from the environment.
    NoSocket,
    /// The message came in bus version .0; the server speaks .1 with this
    /// client (bus version 59): a newer program on an older server.
    NotSpoken(u32, u32),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::Io(e) => write!(f, "{e}"),
            ClientError::Wire(e) => write!(f, "protocol: {e}"),
            ClientError::Refused(code, msg) => write!(f, "refused ({code:?}): {msg}"),
            ClientError::Unexpected(m) => write!(f, "unexpected reply {m:?}"),
            ClientError::NoSocket => write!(f, "no bus: set {BUS_ENV} (a path, or a name in XDG_RUNTIME_DIR)"),
            ClientError::NotSpoken(needs, speaks) => {
                write!(f, "this needs bus version {needs}; the server speaks {speaks} (a newer Vergence has it)")
            }
        }
    }
}

impl std::error::Error for ClientError {}

impl From<std::io::Error> for ClientError {
    fn from(e: std::io::Error) -> Self {
        ClientError::Io(e)
    }
}

impl From<WireError> for ClientError {
    fn from(e: WireError) -> Self {
        ClientError::Wire(e)
    }
}

/// A simple blocking bus client, for tools and tests. Events that arrive
/// while waiting for a reply are kept and returned by [`Client::next_event`].
pub struct Client {
    stream: UnixStream,
    reader: FrameReader,
    /// Descriptors that came with what has been read, not yet claimed.
    fds: std::collections::VecDeque<std::os::fd::OwnedFd>,
    serial: u32,
    events: std::collections::VecDeque<ServerMsg>,
    pub client_id: u32,
    /// The bus version this client and the server speak (Welcome's, bus
    /// version 59): what newer than it is not asked of the server.
    pub version: u32,
}

impl Client {
    /// Connect to the bus named by the environment and say hello.
    pub fn connect(app_id: &str) -> Result<Client, ClientError> {
        Self::connect_needing(app_id, bus::OLDEST_SERVER)
    }

    /// Connect, needing a server that speaks at least bus version `oldest`:
    /// the one number a program's package asks of the core (app packages
    /// milestone 1). A program that only uses newer messages where
    /// [`Client::speaks`] says so needs no more than [`bus::OLDEST_SERVER`].
    pub fn connect_needing(app_id: &str, oldest: u32) -> Result<Client, ClientError> {
        let path = socket_path().ok_or(ClientError::NoSocket)?;
        Self::connect_to_needing(&path, app_id, oldest)
    }

    pub fn connect_to(path: &std::path::Path, app_id: &str) -> Result<Client, ClientError> {
        Self::connect_to_needing(path, app_id, bus::OLDEST_SERVER)
    }

    pub fn connect_to_needing(path: &std::path::Path, app_id: &str, oldest: u32) -> Result<Client, ClientError> {
        let stream = UnixStream::connect(path)?;
        let mut c = Client {
            stream,
            reader: FrameReader::new(),
            fds: Default::default(),
            serial: 0,
            events: Default::default(),
            client_id: 0,
            version: 0,
        };
        c.send(&ClientMsg::Hello { version: VERSION, app_id: app_id.into(), oldest: oldest.max(bus::OLDEST_SERVER) })?;
        match c.read()? {
            ServerMsg::Welcome { client_id, version } => (c.client_id, c.version) = (client_id, version),
            ServerMsg::Error { code, message, .. } => return Err(ClientError::Refused(code, message)),
            other => return Err(ClientError::Unexpected(other)),
        }
        Ok(c)
    }

    /// Whether the server speaks bus version `v` with this client: a
    /// message or field that came in `v` may be used (bus version 59).
    pub fn speaks(&self, v: u32) -> bool {
        self.version >= v
    }

    pub fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
    }

    pub fn send(&mut self, m: &ClientMsg) -> Result<(), ClientError> {
        // Nothing newer than the server speaks with us (bus version 59): said
        // here, where the program can do without it, rather than the server
        // closing the connection.
        if self.version != 0 && m.since() > self.version {
            return Err(ClientError::NotSpoken(m.since(), self.version));
        }
        let (bytes, fds) = m.encode_with_fds()?;
        sock::send_all(&self.stream, &bytes, &fds)?;
        Ok(())
    }

    fn read(&mut self) -> Result<ServerMsg, ClientError> {
        loop {
            if let Some(f) = self.reader.next_frame()? {
                return Ok(ServerMsg::decode_with_fds(&f, &mut self.fds)?);
            }
            let mut buf = [0u8; 4096];
            let n = sock::recv_with_fds(&self.stream, &mut buf, &mut self.fds, 64)?;
            if n == 0 {
                return Err(ClientError::Io(std::io::ErrorKind::UnexpectedEof.into()));
            }
            self.reader.push(&buf[..n]);
        }
    }

    /// Send a request and wait for the reply with its serial.
    pub fn request(&mut self, make: impl FnOnce(u32) -> ClientMsg) -> Result<ServerMsg, ClientError> {
        let serial = self.next_serial();
        self.send(&make(serial))?;
        loop {
            let m = self.read()?;
            match reply_serial(&m) {
                Some(s) if s == serial => {
                    return match m {
                        ServerMsg::Error { code, message, .. } => Err(ClientError::Refused(code, message)),
                        m => Ok(m),
                    };
                }
                _ => self.events.push_back(m),
            }
        }
    }

    /// The next event (serial 0), waiting for one if none is queued.
    pub fn next_event(&mut self) -> Result<ServerMsg, ClientError> {
        if let Some(m) = self.events.pop_front() {
            return Ok(m);
        }
        self.read()
    }

    // For a client with an event loop of its own (the toolkit's native road):
    // poll `raw_fd`, call `read_ready` when it is readable, then take what
    // `try_event` has, none of which blocks.

    /// The connection's descriptor, to poll.
    pub fn raw_fd(&self) -> std::os::fd::RawFd {
        std::os::fd::AsRawFd::as_raw_fd(&self.stream)
    }

    /// Whether messages are already here, read and not yet taken (poll would
    /// not say so).
    pub fn has_buffered(&mut self) -> bool {
        !self.events.is_empty() || self.reader.has_frame()
    }

    /// One read, after poll said the connection is readable. Ok(false): the
    /// server closed it.
    pub fn read_ready(&mut self) -> Result<bool, ClientError> {
        let mut buf = [0u8; 16 * 1024];
        let n = sock::recv_with_fds(&self.stream, &mut buf, &mut self.fds, 64)?;
        self.reader.push(&buf[..n]);
        Ok(n > 0)
    }

    /// The next message already read, if there is one; never waits.
    pub fn try_event(&mut self) -> Result<Option<ServerMsg>, ClientError> {
        if let Some(m) = self.events.pop_front() {
            return Ok(Some(m));
        }
        match self.reader.next_frame()? {
            Some(f) => Ok(Some(ServerMsg::decode_with_fds(&f, &mut self.fds)?)),
            None => Ok(None),
        }
    }
}

/// The serial a server message answers, if it is a reply (events have 0).
pub fn reply_serial(m: &ServerMsg) -> Option<u32> {
    let s = match m {
        ServerMsg::Welcome { .. }
        | ServerMsg::NotificationClosed { .. }
        | ServerMsg::ActionInvoked { .. }
        | ServerMsg::DesktopChanged
        | ServerMsg::MeasureEnded { .. }
        | ServerMsg::TransferAsk { .. }
        | ServerMsg::Alive { .. } => return None,
        ServerMsg::CardOpened { .. }
        | ServerMsg::CardClosed { .. }
        | ServerMsg::TileClicked { .. }
        | ServerMsg::TileAction { .. } => return None,
        ServerMsg::Pong { serial } | ServerMsg::Done { serial } | ServerMsg::Notified { serial, .. } => *serial,
        ServerMsg::Error { serial, .. }
        | ServerMsg::Outputs { serial, .. }
        | ServerMsg::Settings { serial, .. }
        | ServerMsg::Inputs { serial, .. }
        | ServerMsg::Places { serial, .. }
        | ServerMsg::Apps { serial, .. }
        | ServerMsg::ServerGpu { serial, .. }
        | ServerMsg::Grants { serial, .. }
        | ServerMsg::Transfers { serial, .. }
        | ServerMsg::LitFor { serial, .. } => *serial,
        ServerMsg::Drives { serial, .. } | ServerMsg::DriveDone { serial, .. } | ServerMsg::Holds { serial, .. } => {
            *serial
        }
        ServerMsg::Window(w) => return w.reply_serial(),
        ServerMsg::Agent(a) => a.serial(),
    };
    (s != 0).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sessions_gpu_comes_first() {
        assert_eq!(render_nodes_from(None), (128..136).collect::<Vec<_>>());
        let v = render_nodes_from(Some("/dev/dri/renderD129"));
        assert_eq!(v[0], 129);
        assert_eq!(v.len(), 8);
        assert_eq!(v.iter().filter(|n| **n == 129).count(), 1);
        assert_eq!(render_nodes_from(Some("nonsense")), (128..136).collect::<Vec<_>>());
    }
    #[test]
    fn the_session_is_named_by_its_bus_not_by_wayland() {
        let bus = bus_socket_for(std::path::Path::new("/run/user/1000"), "2");
        assert_eq!(bus, PathBuf::from("/run/user/1000/vergence-bus-2"));
        assert_eq!(session_of(&bus).as_deref(), Some("2"));
        assert_eq!(session_of(std::path::Path::new("/tmp/other")), None);
    }
}
