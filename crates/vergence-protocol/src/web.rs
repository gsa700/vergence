//! The web protocol (web milestone 2, steps 2 and 3): between a program
//! that shows web pages and vergence-web, the session's one web service.
//!
//! Engine-neutral: nothing here names WebKit, so a program never links it and
//! the engine behind the service could change without the programs knowing.
//! The page's pixels never pass through the program either: the program asks
//! the server for a region of its window (`WinRequest::Embed`, bus v49),
//! hands the region's token to vergence-web in [`WebRequest::Open`], and
//! vergence-web fills the region (`EmbedJoin`) on its own connection to the
//! server, which composites it and sends it the input over it.
//!
//! The road: vergence-web's own socket, owner-only, in the runtime directory
//! ([`socket_path`]); the first program that wants a view starts the service
//! ([`Connection::open`]), which goes away a while after the last view closes
//! (Dave's answers 2 and 3, 2026-11-28).
//!
//! Versions (packaging milestone 2, question 4): unlike the bus, this protocol
//! has a window of versions from its first release. The program says the
//! oldest and newest it speaks in [`WebRequest::Hello`]; the service answers
//! with the newest both speak ([`WebEvent::Welcome`]) or refuses. Inside the
//! window changes are additive: new messages, new fields at the end of a
//! message (the wire format ignores trailing bytes), nothing changed in
//! meaning. Version 1 (2026-11-28): open, load, navigate, zoom, close; told the
//! title, address, progress, history, the link under the pointer, a crash.
//!
//! Frames are the bus's ([`crate::wire`]); every frame from the peer is
//! untrusted and decoding never panics (tests/fuzz.rs).

use std::io;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::sock;
use crate::wire::{Decoder, Encoder, Frame, FrameReader, WireError};

/// The newest version this side speaks, and the oldest it still accepts.
pub const VERSION: u32 = 1;
pub const OLDEST: u32 = 1;

/// The service's socket: `$XDG_RUNTIME_DIR/vergence-web.sock`.
pub fn socket_path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("vergence-web.sock"))
}

/// The newest version both sides speak, if their windows meet.
pub fn agree(min: u32, max: u32) -> Option<u32> {
    let v = max.min(VERSION);
    (v >= min.max(OLDEST) && min <= max).then_some(v)
}

/// What a view may do, fixed when it opens.
#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    /// JavaScript runs (a mail message's view says no).
    pub scripts: bool,
}

impl Default for Policy {
    fn default() -> Policy {
        Policy { scripts: true }
    }
}

/// From the program to vergence-web. `view` is the program's own number for
/// a view, unique on its connection.
#[derive(Debug, Clone, PartialEq)]
pub enum WebRequest {
    /// First, once: the versions the program speaks and who it is.
    Hello {
        min: u32,
        max: u32,
        app_id: String,
    },
    /// A view filling the region whose token is `token` (from the server's
    /// `EmbedToken`). Answered `Opened`, or `Refused` with the view's number.
    Open {
        view: u32,
        token: String,
        policy: Policy,
    },
    /// Go to an address.
    Load {
        view: u32,
        uri: String,
    },
    /// Show `html` as a page at `base` (what its relative links mean).
    LoadHtml {
        view: u32,
        html: String,
        base: String,
    },
    Back {
        view: u32,
    },
    Forward {
        view: u32,
    },
    Reload {
        view: u32,
    },
    Stop {
        view: u32,
    },
    /// The page's zoom, 1.0 its own size.
    Zoom {
        view: u32,
        level: f64,
    },
    /// The view is done with; answered `Closed`.
    Close {
        view: u32,
    },
}

/// From vergence-web to the program.
#[derive(Debug, Clone, PartialEq)]
pub enum WebEvent {
    /// The answer to Hello: the version spoken from now on.
    Welcome { version: u32 },
    /// The view is open and fills its region.
    Opened { view: u32 },
    /// The view could not open (or a request named a view that is not open).
    Refused { view: u32, reason: String },
    /// The page's title (empty: none).
    Title { view: u32, title: String },
    /// The address shown (changes as a page redirects or its history moves).
    Address { view: u32, uri: String },
    /// Loading: how far, 0 to 1, and whether it still is.
    Progress { view: u32, fraction: f64, loading: bool },
    /// Whether Back and Forward can go anywhere.
    History { view: u32, back: bool, forward: bool },
    /// The link under the pointer (empty: none), for the program's overlay.
    HoveredLink { view: u32, uri: String },
    /// The page's process ended unasked; the view shows nothing until a load.
    Crashed { view: u32 },
    /// The view is gone: closed by the program, or its region went away.
    Closed { view: u32 },
}

mod op {
    pub const HELLO: u16 = 1;
    pub const OPEN: u16 = 2;
    pub const LOAD: u16 = 3;
    pub const LOAD_HTML: u16 = 4;
    pub const BACK: u16 = 5;
    pub const FORWARD: u16 = 6;
    pub const RELOAD: u16 = 7;
    pub const STOP: u16 = 8;
    pub const ZOOM: u16 = 9;
    pub const CLOSE: u16 = 10;

    pub const WELCOME: u16 = 100;
    pub const OPENED: u16 = 101;
    pub const REFUSED: u16 = 102;
    pub const TITLE: u16 = 103;
    pub const ADDRESS: u16 = 104;
    pub const PROGRESS: u16 = 105;
    pub const HISTORY: u16 = 106;
    pub const HOVERED_LINK: u16 = 107;
    pub const CRASHED: u16 = 108;
    pub const CLOSED: u16 = 109;
}

impl WebRequest {
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let e = match self {
            WebRequest::Hello { min, max, app_id } => {
                let mut e = Encoder::frame(op::HELLO);
                e.u32(*min).u32(*max).str(app_id);
                e
            }
            WebRequest::Open { view, token, policy } => {
                let mut e = Encoder::frame(op::OPEN);
                e.u32(*view).str(token).bool(policy.scripts);
                e
            }
            WebRequest::Load { view, uri } => {
                let mut e = Encoder::frame(op::LOAD);
                e.u32(*view).str(uri);
                e
            }
            WebRequest::LoadHtml { view, html, base } => {
                let mut e = Encoder::frame(op::LOAD_HTML);
                e.u32(*view).str(html).str(base);
                e
            }
            WebRequest::Back { view } => view_only(op::BACK, *view),
            WebRequest::Forward { view } => view_only(op::FORWARD, *view),
            WebRequest::Reload { view } => view_only(op::RELOAD, *view),
            WebRequest::Stop { view } => view_only(op::STOP, *view),
            WebRequest::Zoom { view, level } => {
                let mut e = Encoder::frame(op::ZOOM);
                e.u32(*view).f64(*level);
                e
            }
            WebRequest::Close { view } => view_only(op::CLOSE, *view),
        };
        e.finish()
    }

    pub fn decode(frame: &Frame) -> Result<WebRequest, WireError> {
        let mut d = Decoder::new(&frame.payload);
        Ok(match frame.opcode {
            op::HELLO => WebRequest::Hello { min: d.u32()?, max: d.u32()?, app_id: d.str()? },
            op::OPEN => WebRequest::Open { view: d.u32()?, token: d.str()?, policy: Policy { scripts: d.bool()? } },
            op::LOAD => WebRequest::Load { view: d.u32()?, uri: d.str()? },
            op::LOAD_HTML => WebRequest::LoadHtml { view: d.u32()?, html: d.str()?, base: d.str()? },
            op::BACK => WebRequest::Back { view: d.u32()? },
            op::FORWARD => WebRequest::Forward { view: d.u32()? },
            op::RELOAD => WebRequest::Reload { view: d.u32()? },
            op::STOP => WebRequest::Stop { view: d.u32()? },
            op::ZOOM => WebRequest::Zoom { view: d.u32()?, level: finite(d.f64()?, "zoom")? },
            op::CLOSE => WebRequest::Close { view: d.u32()? },
            other => return Err(WireError::UnknownOpcode(other)),
        })
    }
}

impl WebEvent {
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let e = match self {
            WebEvent::Welcome { version } => {
                let mut e = Encoder::frame(op::WELCOME);
                e.u32(*version);
                e
            }
            WebEvent::Opened { view } => view_only(op::OPENED, *view),
            WebEvent::Refused { view, reason } => view_str(op::REFUSED, *view, reason),
            WebEvent::Title { view, title } => view_str(op::TITLE, *view, title),
            WebEvent::Address { view, uri } => view_str(op::ADDRESS, *view, uri),
            WebEvent::Progress { view, fraction, loading } => {
                let mut e = Encoder::frame(op::PROGRESS);
                e.u32(*view).f64(*fraction).bool(*loading);
                e
            }
            WebEvent::History { view, back, forward } => {
                let mut e = Encoder::frame(op::HISTORY);
                e.u32(*view).bool(*back).bool(*forward);
                e
            }
            WebEvent::HoveredLink { view, uri } => view_str(op::HOVERED_LINK, *view, uri),
            WebEvent::Crashed { view } => view_only(op::CRASHED, *view),
            WebEvent::Closed { view } => view_only(op::CLOSED, *view),
        };
        e.finish()
    }

    pub fn decode(frame: &Frame) -> Result<WebEvent, WireError> {
        let mut d = Decoder::new(&frame.payload);
        Ok(match frame.opcode {
            op::WELCOME => WebEvent::Welcome { version: d.u32()? },
            op::OPENED => WebEvent::Opened { view: d.u32()? },
            op::REFUSED => WebEvent::Refused { view: d.u32()?, reason: d.str()? },
            op::TITLE => WebEvent::Title { view: d.u32()?, title: d.str()? },
            op::ADDRESS => WebEvent::Address { view: d.u32()?, uri: d.str()? },
            op::PROGRESS => {
                WebEvent::Progress { view: d.u32()?, fraction: finite(d.f64()?, "progress")?, loading: d.bool()? }
            }
            op::HISTORY => WebEvent::History { view: d.u32()?, back: d.bool()?, forward: d.bool()? },
            op::HOVERED_LINK => WebEvent::HoveredLink { view: d.u32()?, uri: d.str()? },
            op::CRASHED => WebEvent::Crashed { view: d.u32()? },
            op::CLOSED => WebEvent::Closed { view: d.u32()? },
            other => return Err(WireError::UnknownOpcode(other)),
        })
    }

    /// The view an event is about (None: Welcome).
    pub fn view(&self) -> Option<u32> {
        match self {
            WebEvent::Welcome { .. } => None,
            WebEvent::Opened { view }
            | WebEvent::Refused { view, .. }
            | WebEvent::Title { view, .. }
            | WebEvent::Address { view, .. }
            | WebEvent::Progress { view, .. }
            | WebEvent::History { view, .. }
            | WebEvent::HoveredLink { view, .. }
            | WebEvent::Crashed { view }
            | WebEvent::Closed { view } => Some(*view),
        }
    }
}

fn view_only(opcode: u16, view: u32) -> Encoder {
    let mut e = Encoder::frame(opcode);
    e.u32(view);
    e
}

fn view_str(opcode: u16, view: u32, s: &str) -> Encoder {
    let mut e = Encoder::frame(opcode);
    e.u32(view).str(s);
    e
}

fn finite(v: f64, what: &'static str) -> Result<f64, WireError> {
    if v.is_finite() { Ok(v) } else { Err(WireError::BadValue(what)) }
}

#[derive(Debug)]
pub enum WebError {
    Io(io::Error),
    Wire(WireError),
    /// No runtime directory, so no socket.
    NoSocket,
    /// The service could not be started, or never answered.
    NoService(String),
    /// The service speaks no version this program does.
    Refused,
    /// Something other than Welcome came first.
    Unexpected,
}

impl std::fmt::Display for WebError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebError::Io(e) => write!(f, "{e}"),
            WebError::Wire(e) => write!(f, "{e}"),
            WebError::NoSocket => write!(f, "no XDG_RUNTIME_DIR, so no web service socket"),
            WebError::NoService(why) => write!(f, "the web service did not start: {why}"),
            WebError::Refused => write!(f, "the web service speaks no version this program does"),
            WebError::Unexpected => write!(f, "the web service did not say hello"),
        }
    }
}

impl std::error::Error for WebError {}

impl From<io::Error> for WebError {
    fn from(e: io::Error) -> WebError {
        WebError::Io(e)
    }
}

impl From<WireError> for WebError {
    fn from(e: WireError) -> WebError {
        WebError::Wire(e)
    }
}

/// Where the service's program is: `VERGENCE_WEB_SERVICE`, else beside this
/// program (a build's target folder), else libexec/vergence beside this
/// program's prefix, else the system's.
fn service_program() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("VERGENCE_WEB_SERVICE") {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("vergence-web"),
        dir.parent()?.join("libexec/vergence/vergence-web"),
        PathBuf::from("/usr/local/libexec/vergence/vergence-web"),
        PathBuf::from("/usr/libexec/vergence/vergence-web"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// A program's connection to vergence-web. For a program with an event loop
/// of its own: poll [`Connection::raw_fd`], call [`Connection::read_ready`]
/// when it is readable, then take what [`Connection::try_event`] has.
pub struct Connection {
    stream: UnixStream,
    reader: FrameReader,
    pub version: u32,
}

impl Connection {
    /// Connects to the session's web service, starting it if none runs, and
    /// says hello.
    pub fn open(app_id: &str) -> Result<Connection, WebError> {
        let path = socket_path().ok_or(WebError::NoSocket)?;
        let stream = match UnixStream::connect(&path) {
            Ok(s) => s,
            Err(_) => {
                let program = service_program().ok_or_else(|| WebError::NoService("vergence-web not found".into()))?;
                let mut child = std::process::Command::new(&program)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| WebError::NoService(format!("{}: {e}", program.display())))?;
                // Reaped when it ends, whichever of us goes first.
                std::thread::spawn(move || child.wait());
                let deadline = Instant::now() + Duration::from_secs(10);
                loop {
                    match UnixStream::connect(&path) {
                        Ok(s) => break s,
                        Err(e) if Instant::now() > deadline => return Err(WebError::NoService(e.to_string())),
                        Err(_) => std::thread::sleep(Duration::from_millis(50)),
                    }
                }
            }
        };
        let mut c = Connection { stream, reader: FrameReader::new(), version: 0 };
        c.send(&WebRequest::Hello { min: OLDEST, max: VERSION, app_id: app_id.into() })?;
        c.stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        match c.read()? {
            Some(WebEvent::Welcome { version }) => c.version = version,
            Some(WebEvent::Refused { .. }) => return Err(WebError::Refused),
            _ => return Err(WebError::Unexpected),
        }
        c.stream.set_read_timeout(None)?;
        Ok(c)
    }

    pub fn send(&mut self, r: &WebRequest) -> Result<(), WebError> {
        sock::send_all(&self.stream, &r.encode()?, &[])?;
        Ok(())
    }

    /// The next event, waiting for one (None: the service went away).
    pub fn read(&mut self) -> Result<Option<WebEvent>, WebError> {
        loop {
            if let Some(f) = self.reader.next_frame()? {
                return Ok(Some(WebEvent::decode(&f)?));
            }
            let mut buf = [0u8; 4096];
            let n = io::Read::read(&mut &self.stream, &mut buf)?;
            if n == 0 {
                return Ok(None);
            }
            self.reader.push(&buf[..n]);
        }
    }

    pub fn raw_fd(&self) -> std::os::fd::RawFd {
        std::os::fd::AsRawFd::as_raw_fd(&self.stream)
    }

    /// Reads what the socket has without waiting; false: the service went away.
    pub fn read_ready(&mut self) -> Result<bool, WebError> {
        self.stream.set_nonblocking(true)?;
        let mut buf = [0u8; 4096];
        let r = loop {
            match io::Read::read(&mut &self.stream, &mut buf) {
                Ok(0) => break Ok(false),
                Ok(n) => self.reader.push(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break Ok(true),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(e.into()),
            }
        };
        self.stream.set_nonblocking(false)?;
        r
    }

    /// An event already read, if there is one; never waits.
    pub fn try_event(&mut self) -> Result<Option<WebEvent>, WebError> {
        Ok(match self.reader.next_frame()? {
            Some(f) => Some(WebEvent::decode(&f)?),
            None => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(bytes: &[u8]) -> Frame {
        let mut r = FrameReader::new();
        r.push(bytes);
        r.next_frame().unwrap().unwrap()
    }

    fn requests() -> Vec<WebRequest> {
        vec![
            WebRequest::Hello { min: 1, max: 1, app_id: "vergence-browser".into() },
            WebRequest::Open { view: 1, token: "0123456789abcdef0123456789abcdef".into(), policy: Policy::default() },
            WebRequest::Open { view: 2, token: String::new(), policy: Policy { scripts: false } },
            WebRequest::Load { view: 1, uri: "https://example.org/a b?c=d#é".into() },
            WebRequest::LoadHtml { view: 2, html: "<p>Hi</p>".into(), base: "about:blank".into() },
            WebRequest::Back { view: 1 },
            WebRequest::Forward { view: 1 },
            WebRequest::Reload { view: 1 },
            WebRequest::Stop { view: 1 },
            WebRequest::Zoom { view: 1, level: 1.25 },
            WebRequest::Close { view: 2 },
        ]
    }

    #[test]
    fn requests_round_trip() {
        for m in requests() {
            assert_eq!(WebRequest::decode(&frame(&m.encode().unwrap())).unwrap(), m);
        }
    }

    #[test]
    fn events_round_trip() {
        for m in [
            WebEvent::Welcome { version: 1 },
            WebEvent::Opened { view: 1 },
            WebEvent::Refused { view: 3, reason: "no region has that token".into() },
            WebEvent::Title { view: 1, title: "Example Domain".into() },
            WebEvent::Address { view: 1, uri: "https://example.org/".into() },
            WebEvent::Progress { view: 1, fraction: 0.4, loading: true },
            WebEvent::History { view: 1, back: true, forward: false },
            WebEvent::HoveredLink { view: 1, uri: String::new() },
            WebEvent::Crashed { view: 1 },
            WebEvent::Closed { view: 1 },
        ] {
            assert_eq!(WebEvent::decode(&frame(&m.encode().unwrap())).unwrap(), m);
        }
    }

    #[test]
    fn versions_meet_or_not() {
        assert_eq!(agree(1, 1), Some(1));
        assert_eq!(agree(1, 9), Some(VERSION));
        assert_eq!(agree(2, 9), None);
        assert_eq!(agree(0, 0), None);
        assert_eq!(agree(3, 1), None);
    }

    #[test]
    fn a_later_field_is_ignored() {
        // A newer program adds a field at the end of Open: this side still reads it.
        let mut bytes = WebRequest::Load { view: 4, uri: "about:blank".into() }.encode().unwrap();
        bytes.extend_from_slice(&[7, 7, 7]);
        let len = (bytes.len() - 4) as u32;
        bytes[..4].copy_from_slice(&len.to_le_bytes());
        assert_eq!(
            WebRequest::decode(&frame(&bytes)).unwrap(),
            WebRequest::Load { view: 4, uri: "about:blank".into() }
        );
    }

    #[test]
    fn a_zoom_that_is_not_a_number_is_refused() {
        let bytes = WebRequest::Zoom { view: 1, level: f64::NAN }.encode().unwrap();
        assert!(WebRequest::decode(&frame(&bytes)).is_err());
    }
}
