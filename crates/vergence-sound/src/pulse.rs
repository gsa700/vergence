//! A sound server's outputs, through the PulseAudio native protocol, which
//! PulseAudio and PipeWire (pipewire-pulse) both speak: Linux with a sound
//! server running (Fedora's standard). Our own client of the wire protocol
//! (sound milestone 1), as with ALSA's kernel interface: no
//! libpulse between.
//!
//! - **The socket** is `$PULSE_SERVER` when it names one (`unix:/path`),
//!   else `$XDG_RUNTIME_DIR/pulse/native`; the server checks our uid by the
//!   socket. The cookie (`~/.config/pulse/cookie`) is sent when there is
//!   one; pipewire-pulse does not ask for it.
//! - **Outputs** are the server's sinks: a sink's active port names it
//!   ("Speakers", "Headphones"), its description says the rest. A card
//!   plays through one profile at a time, so an output on another profile
//!   has no sink (optical S/PDIF while the card plays to HDMI): the cards'
//!   output ports not in their active profile are listed too, unless the
//!   port says nothing is plugged in (the clutter: unplugged jacks, a
//!   monitor's spare HDMI pins). A port that cannot tell (optical has no
//!   jack sense) is listed. Choosing one switches its card to the best
//!   profile that has it (`SET_CARD_PROFILE`), then makes the new sink the
//!   default; the server remembers both.
//! - **A locked sink** (`channelmix.lock-volumes`, set on digital outputs by
//!   the session's WirePlumber rule) plays at full volume whatever is asked
//!   of it; the level the server reports for it is stale, so it is shown
//!   as fixed and never set.
//! - **Volume** is the sink's, one value for every channel; 100 is the
//!   server's normal volume (no boost past it here). **Mute** and **the
//!   default** are the server's own (`SET_SINK_MUTE`, `SET_DEFAULT_SINK`),
//!   so every program's sound follows, and the server remembers them.
//! - **The test tone** is a playback stream to the sink, written as the
//!   server asks for it, drained, then deleted.
//!
//! The wire, as protocol-native.c and tagstruct.c have it: a packet is a
//! 20-byte header (length, channel, offset high and low, flags; big-endian)
//! and its payload. Commands go on channel 0xffffffff as a "tagstruct", a
//! run of values each led by its type's letter; sound goes on its stream's
//! channel as raw samples. We speak version 32 of it.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

use crate::{Output, Sound};

const VERSION: u32 = 32;
const CONTROL: u32 = 0xffff_ffff;
const INVALID: u32 = 0xffff_ffff;
/// The server's normal volume (PA_VOLUME_NORM).
const NORM: u32 = 0x1_0000;

// Commands (pulsecore/native-common.h).
const ERROR: u32 = 0;
const REPLY: u32 = 2;
const CREATE_PLAYBACK_STREAM: u32 = 3;
const DELETE_PLAYBACK_STREAM: u32 = 4;
const CREATE_RECORD_STREAM: u32 = 5;
const AUTH: u32 = 8;
const SET_CLIENT_NAME: u32 = 9;
const DRAIN_PLAYBACK_STREAM: u32 = 12;
const GET_SERVER_INFO: u32 = 20;
const GET_SINK_INFO: u32 = 21;
const GET_SINK_INFO_LIST: u32 = 22;
const SET_SINK_VOLUME: u32 = 36;
const SET_SINK_MUTE: u32 = 39;
const CORK_PLAYBACK_STREAM: u32 = 41;
const FLUSH_PLAYBACK_STREAM: u32 = 42;
const SET_DEFAULT_SINK: u32 = 44;
const REQUEST: u32 = 61;
const RECORD_STREAM_KILLED: u32 = 65;
const GET_CARD_INFO_LIST: u32 = 89;
const SET_CARD_PROFILE: u32 = 90;
const SET_SINK_PORT: u32 = 96;

/// A port's availability (pa_port_available_t): plugged in or not, or no
/// way to tell.
const PORT_NO: u32 = 1;
/// A port's direction (pa_direction_t).
const DIRECTION_OUTPUT: u8 = 1;
/// What an output on a card's other profile is called in an [`Output`]'s id:
/// `port:<card name>:<port name>`.
const PORT_ID: &str = "port:";

/// Signed 16-bit little-endian samples (PA_SAMPLE_S16LE).
const S16LE: u8 = 3;

// The tags (pulsecore/tagstruct.h).
const T_STRING: u8 = b't';
const T_NULL: u8 = b'N';
const T_U32: u8 = b'L';
const T_U8: u8 = b'B';
const T_U64: u8 = b'R';
const T_S64: u8 = b'r';
const T_SPEC: u8 = b'a';
const T_ARB: u8 = b'x';
const T_TRUE: u8 = b'1';
const T_FALSE: u8 = b'0';
const T_TIME: u8 = b'T';
const T_USEC: u8 = b'U';
const T_MAP: u8 = b'm';
const T_CVOL: u8 = b'v';
const T_PROPS: u8 = b'P';
const T_VOL: u8 = b'V';
const T_FORMAT: u8 = b'f';

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("sound server: {what}"))
}

/// A tagstruct being written.
#[derive(Default)]
pub(crate) struct Put(pub(crate) Vec<u8>);

impl Put {
    fn u32(&mut self, v: u32) -> &mut Self {
        self.0.push(T_U32);
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.extend_from_slice(&[T_U8, v]);
        self
    }
    fn bool(&mut self, v: bool) -> &mut Self {
        self.0.push(if v { T_TRUE } else { T_FALSE });
        self
    }
    fn str(&mut self, s: Option<&str>) -> &mut Self {
        match s {
            Some(s) => {
                self.0.push(T_STRING);
                self.0.extend(s.bytes().filter(|b| *b != 0));
                self.0.push(0);
            }
            None => self.0.push(T_NULL),
        }
        self
    }
    fn arbitrary(&mut self, b: &[u8]) -> &mut Self {
        self.0.push(T_ARB);
        self.0.extend_from_slice(&(b.len() as u32).to_be_bytes());
        self.0.extend_from_slice(b);
        self
    }
    fn spec(&mut self, channels: u8, rate: u32) -> &mut Self {
        self.0.extend_from_slice(&[T_SPEC, S16LE, channels]);
        self.0.extend_from_slice(&rate.to_be_bytes());
        self
    }
    /// The usual channel positions for a count (mono; front left and right; then aux).
    fn map(&mut self, channels: u8) -> &mut Self {
        self.0.extend_from_slice(&[T_MAP, channels]);
        for c in 0..channels {
            // PA_CHANNEL_POSITION_MONO 0, FRONT_LEFT 1, FRONT_RIGHT 2, AUX0 12...
            self.0.push(match (channels, c) {
                (1, _) => 0,
                (_, 0) => 1,
                (_, 1) => 2,
                (_, c) => 12 + (c - 2),
            });
        }
        self
    }
    fn cvolume(&mut self, channels: u8, v: u32) -> &mut Self {
        self.0.extend_from_slice(&[T_CVOL, channels]);
        for _ in 0..channels {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
        self
    }
    fn props(&mut self, pairs: &[(&str, &str)]) -> &mut Self {
        self.0.push(T_PROPS);
        for (k, v) in pairs {
            self.str(Some(k));
            let mut value = v.as_bytes().to_vec();
            value.push(0);
            self.u32(value.len() as u32);
            self.arbitrary(&value);
        }
        self.0.push(T_NULL);
        self
    }
}

/// A tagstruct being read.
pub(crate) struct Get<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Get<'a> {
    pub(crate) fn new(b: &'a [u8]) -> Get<'a> {
        Get { b, at: 0 }
    }
    fn done(&self) -> bool {
        self.at >= self.b.len()
    }
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let s = self.b.get(self.at..self.at + n).ok_or_else(|| bad("message cut short"))?;
        self.at += n;
        Ok(s)
    }
    fn tag(&mut self, want: u8) -> io::Result<()> {
        match self.take(1)?[0] {
            t if t == want => Ok(()),
            t => Err(bad(&format!("expected {:?}, found {:?}", want as char, t as char))),
        }
    }
    fn be32(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> io::Result<u32> {
        self.tag(T_U32)?;
        self.be32()
    }
    fn u8(&mut self) -> io::Result<u8> {
        self.tag(T_U8)?;
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> io::Result<bool> {
        match self.take(1)?[0] {
            T_TRUE => Ok(true),
            T_FALSE => Ok(false),
            t => Err(bad(&format!("expected a yes or no, found {:?}", t as char))),
        }
    }
    fn str(&mut self) -> io::Result<Option<String>> {
        match self.take(1)?[0] {
            T_NULL => Ok(None),
            T_STRING => {
                let rest = &self.b[self.at..];
                let end = rest.iter().position(|b| *b == 0).ok_or_else(|| bad("a string without its end"))?;
                let s = String::from_utf8_lossy(&rest[..end]).into_owned();
                self.at += end + 1;
                Ok(Some(s))
            }
            t => Err(bad(&format!("expected a string, found {:?}", t as char))),
        }
    }
    fn cvolume(&mut self) -> io::Result<Vec<u32>> {
        self.tag(T_CVOL)?;
        let n = self.take(1)?[0] as usize;
        (0..n).map(|_| self.be32()).collect()
    }
    fn props(&mut self) -> io::Result<Vec<(String, String)>> {
        self.tag(T_PROPS)?;
        let mut out = Vec::new();
        loop {
            let Some(key) = self.str()? else { return Ok(out) };
            let len = self.u32()? as usize;
            self.tag(T_ARB)?;
            let n = self.be32()? as usize;
            if n != len {
                return Err(bad("a property's length disagrees"));
            }
            let v = self.take(n)?;
            out.push((key, String::from_utf8_lossy(v.strip_suffix(&[0]).unwrap_or(v)).into_owned()));
        }
    }
    /// Any one value, not looked at.
    fn skip(&mut self) -> io::Result<()> {
        let t = *self.b.get(self.at).ok_or_else(|| bad("message cut short"))?;
        match t {
            T_STRING | T_NULL => {
                self.str()?;
            }
            T_PROPS => {
                self.props()?;
            }
            T_CVOL => {
                self.cvolume()?;
            }
            T_FORMAT => {
                self.at += 1;
                self.u8()?;
                self.props()?;
            }
            _ => {
                self.at += 1;
                let n = match t {
                    T_U32 | T_VOL => 4,
                    T_U8 => 1,
                    T_U64 | T_S64 | T_USEC => 8,
                    T_TIME => 8,
                    T_SPEC => 6,
                    T_TRUE | T_FALSE => 0,
                    T_MAP => self.b.get(self.at).map(|c| 1 + *c as usize).ok_or_else(|| bad("message cut short"))?,
                    T_ARB => {
                        4 + self
                            .b
                            .get(self.at..self.at + 4)
                            .map(|l| u32::from_be_bytes(l.try_into().unwrap()) as usize)
                            .ok_or_else(|| bad("message cut short"))?
                    }
                    other => return Err(bad(&format!("unknown tag {:?}", other as char))),
                };
                self.take(n)?;
            }
        }
        Ok(())
    }
    fn skip_n(&mut self, n: usize) -> io::Result<()> {
        (0..n).try_for_each(|_| self.skip())
    }
}

/// A sink as the list gives it (protocol version 32).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sink {
    pub(crate) index: u32,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) volume: Vec<u32>,
    pub(crate) muted: bool,
    /// The active port's description ("Speakers", "Headphones").
    pub(crate) port: Option<String>,
    /// The active port's name ("iec958-stereo-output").
    pub(crate) port_name: Option<String>,
    /// The card it plays on (INVALID for one on no card).
    pub(crate) card: u32,
    /// Volume and mute locked (`channelmix.lock-volumes`).
    pub(crate) locked: bool,
}

/// One sink's entry, from where it starts in a reply.
pub(crate) fn read_sink(g: &mut Get) -> io::Result<Sink> {
    let index = g.u32()?;
    let name = g.str()?.unwrap_or_default();
    let description = g.str()?.unwrap_or_default();
    g.skip_n(3)?; // sample spec, channel map, owner module
    let volume = g.cvolume()?;
    let muted = g.bool()?;
    g.skip_n(5)?; // monitor source and its name, latency, driver, flags
    let props = g.props()?; // (13)
    let locked = props.iter().any(|(k, v)| k == "channelmix.lock-volumes" && v == "true");
    g.skip_n(4)?; // configured latency, (15) base volume, state, volume steps
    let card = g.u32()?;
    // (16) ports: name, description, priority, (24) available; the active one's name.
    let ports = g.u32()?;
    let mut list = Vec::new();
    for _ in 0..ports {
        let pname = g.str()?.unwrap_or_default();
        let pdesc = g.str()?.unwrap_or_default();
        g.skip_n(2)?;
        list.push((pname, pdesc));
    }
    let active = g.str()?;
    let port =
        active.as_ref().and_then(|a| list.into_iter().find(|(n, _)| n == a).map(|(_, d)| d)).filter(|d| !d.is_empty());
    // (21) formats.
    let formats = g.u8()?;
    g.skip_n(formats as usize)?;
    Ok(Sink { index, name, description, volume, muted, port, port_name: active, card, locked })
}

/// A card's profile, as the card list gives it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Profile {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) priority: u32,
    pub(crate) available: bool,
}

/// A card's port.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Port {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) available: u32,
    pub(crate) output: bool,
    /// The profiles that have it, by name.
    pub(crate) profiles: Vec<String>,
}

/// A card as the list gives it (protocol version 32).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Card {
    pub(crate) index: u32,
    pub(crate) name: String,
    /// What people call it ("Built-in Audio").
    pub(crate) description: String,
    pub(crate) profiles: Vec<Profile>,
    pub(crate) active: String,
    pub(crate) ports: Vec<Port>,
}

/// One card's entry, from where it starts in a reply.
pub(crate) fn read_card(g: &mut Get) -> io::Result<Card> {
    let index = g.u32()?;
    let name = g.str()?.unwrap_or_default();
    g.skip_n(2)?; // owner module, driver
    let n = g.u32()?;
    let mut profiles = Vec::new();
    for _ in 0..n {
        let pname = g.str()?.unwrap_or_default();
        let description = g.str()?.unwrap_or_default();
        g.skip_n(2)?; // sinks, sources
        let priority = g.u32()?;
        let available = g.u32()? != 0; // (29)
        profiles.push(Profile { name: pname, description, priority, available });
    }
    let active = g.str()?.unwrap_or_default();
    let props = g.props()?;
    let description = props.iter().find(|(k, _)| k == "device.description").map(|(_, v)| v.clone()).unwrap_or_default();
    // (26) ports.
    let n = g.u32()?;
    let mut ports = Vec::new();
    for _ in 0..n {
        let pname = g.str()?.unwrap_or_default();
        let pdesc = g.str()?.unwrap_or_default();
        g.skip()?; // priority
        let available = g.u32()?;
        let output = g.u8()? == DIRECTION_OUTPUT;
        g.skip()?; // properties
        let m = g.u32()?;
        let names = (0..m).map(|_| g.str().map(Option::unwrap_or_default)).collect::<io::Result<Vec<_>>>()?;
        g.skip()?; // (27) latency offset
        ports.push(Port { name: pname, description: pdesc, available, output, profiles: names });
    }
    Ok(Card { index, name, description, profiles, active, ports })
}

/// The outputs a card offers beyond its active profile: (port, the profile
/// to switch to), the port's best available profile by priority. Ports
/// that say nothing is plugged in are left out; so is the profile in use
/// (its outputs are sinks already).
pub(crate) fn other_outputs(card: &Card) -> Vec<(&Port, &Profile)> {
    card.ports
        .iter()
        .filter(|p| p.output && p.available != PORT_NO && !p.profiles.contains(&card.active))
        .filter_map(|p| {
            let best = card
                .profiles
                .iter()
                .filter(|f| f.available && f.name != card.active && p.profiles.contains(&f.name))
                .max_by_key(|f| f.priority)?;
            Some((p, best))
        })
        .collect()
}

/// A locked output's refusal.
fn fixed() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "this output's volume is fixed; set it on the receiving device")
}

/// 0..100 from a sink's channel volumes (their mean against the normal).
pub(crate) fn percent(v: &[u32]) -> u8 {
    if v.is_empty() {
        return 0;
    }
    let mean = v.iter().map(|x| *x as u64).sum::<u64>() / v.len() as u64;
    ((mean * 100 + NORM as u64 / 2) / NORM as u64).min(100) as u8
}

pub struct Pulse {
    sock: UnixStream,
    tag: u32,
    /// What the server called itself ("PulseAudio (on PipeWire 1.6.11)").
    pub server: String,
}

fn socket_path() -> Option<PathBuf> {
    if let Some(s) = std::env::var_os("PULSE_SERVER") {
        let s = s.to_string_lossy().into_owned();
        // Only a local socket: never a network server.
        return s.strip_prefix("unix:").map(PathBuf::from);
    }
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("pulse/native"))
}

fn cookie() -> Vec<u8> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let places = [
        std::env::var_os("PULSE_COOKIE").map(PathBuf::from),
        home.as_ref().map(|h| h.join(".config/pulse/cookie")),
        home.as_ref().map(|h| h.join(".pulse-cookie")),
    ];
    places
        .into_iter()
        .flatten()
        .find_map(|p| std::fs::read(p).ok().filter(|c| c.len() == 256))
        .unwrap_or_else(|| vec![0; 256])
}

impl Pulse {
    pub fn open() -> Option<Pulse> {
        match Pulse::connect() {
            Ok(p) => Some(p),
            Err(e) => {
                eprintln!("vergence-sound: {e}");
                None
            }
        }
    }

    fn connect() -> io::Result<Pulse> {
        Pulse::connect_as("Vergence", "vergence")
    }

    /// Connected as the program `name` (`id` its app id): what the sound
    /// server's lists and mixers call its streams ("AlbumWall", not "Vergence").
    fn connect_as(name: &str, id: &str) -> io::Result<Pulse> {
        let path = socket_path().ok_or_else(|| bad("no socket named"))?;
        Pulse::connect_at(&path, name, id)
    }

    fn connect_at(path: &std::path::Path, name: &str, id: &str) -> io::Result<Pulse> {
        let sock = UnixStream::connect(path)?;
        sock.set_read_timeout(Some(Duration::from_secs(3)))?;
        sock.set_write_timeout(Some(Duration::from_secs(3)))?;
        let mut p = Pulse { sock, tag: 0, server: String::new() };
        let r = p.ask(AUTH, |t| {
            t.u32(VERSION).arbitrary(&cookie());
        })?;
        let theirs = Get::new(&r).u32()? & 0xffff;
        if theirs < VERSION {
            return Err(bad(&format!("the server speaks version {theirs}, older than ours")));
        }
        p.ask(SET_CLIENT_NAME, |t| {
            t.props(&[("application.name", name), ("application.id", id)]);
        })?;
        let (name, version, _) = p.server_info()?;
        p.server = format!("{name} {version}");
        Ok(p)
    }

    fn send(&mut self, channel: u32, payload: &[u8]) -> io::Result<()> {
        let mut head = [0u8; 20];
        head[..4].copy_from_slice(&(payload.len() as u32).to_be_bytes());
        head[4..8].copy_from_slice(&channel.to_be_bytes());
        let mut all = head.to_vec();
        all.extend_from_slice(payload);
        self.sock.write_all(&all)
    }

    /// The next packet: its channel and payload.
    fn read_packet(&mut self) -> io::Result<(u32, Vec<u8>)> {
        let mut head = [0u8; 20];
        self.sock.read_exact(&mut head)?;
        let len = u32::from_be_bytes(head[..4].try_into().unwrap()) as usize;
        let channel = u32::from_be_bytes(head[4..8].try_into().unwrap());
        if len > 16 << 20 {
            return Err(bad("a packet too large"));
        }
        let mut body = vec![0; len];
        self.sock.read_exact(&mut body)?;
        Ok((channel, body))
    }

    /// The next control packet's payload (sound sent to us meanwhile, a
    /// [`PulseCapture`]'s first, is read and dropped).
    fn read_control(&mut self) -> io::Result<Vec<u8>> {
        loop {
            let (channel, body) = self.read_packet()?;
            if channel == CONTROL {
                return Ok(body);
            }
        }
    }

    /// A command and its reply's values (after the command and tag); the
    /// server's own messages in between (requests, events) go to `other`.
    fn ask_with(
        &mut self,
        command: u32,
        args: impl FnOnce(&mut Put),
        mut other: impl FnMut(&mut Pulse, u32, &[u8]) -> io::Result<()>,
    ) -> io::Result<Vec<u8>> {
        self.tag = self.tag.wrapping_add(1) & 0x7fff_ffff;
        let tag = self.tag;
        let mut t = Put::default();
        t.u32(command).u32(tag);
        args(&mut t);
        self.send(CONTROL, &t.0)?;
        loop {
            let body = self.read_control()?;
            let mut g = Get::new(&body);
            let cmd = g.u32()?;
            let their = g.u32()?;
            let rest = body[g.at..].to_vec();
            match cmd {
                REPLY if their == tag => return Ok(rest),
                ERROR if their == tag => {
                    let code = Get::new(&rest).u32().unwrap_or(0);
                    return Err(io::Error::other(format!("sound server refused (error {code})")));
                }
                _ => other(self, cmd, &rest)?,
            }
        }
    }

    fn ask(&mut self, command: u32, args: impl FnOnce(&mut Put)) -> io::Result<Vec<u8>> {
        self.ask_with(command, args, |_, _, _| Ok(()))
    }

    /// The server's name, version and default sink's name.
    fn server_info(&mut self) -> io::Result<(String, String, String)> {
        let r = self.ask(GET_SERVER_INFO, |_| {})?;
        let mut g = Get::new(&r);
        let name = g.str()?.unwrap_or_default();
        let version = g.str()?.unwrap_or_default();
        g.skip_n(3)?; // user, host, sample spec
        let default = g.str()?.unwrap_or_default();
        Ok((name, version, default))
    }

    pub(crate) fn sinks(&mut self) -> io::Result<Vec<Sink>> {
        let r = self.ask(GET_SINK_INFO_LIST, |_| {})?;
        let mut g = Get::new(&r);
        let mut out = Vec::new();
        while !g.done() {
            out.push(read_sink(&mut g)?);
        }
        Ok(out)
    }

    pub(crate) fn cards(&mut self) -> io::Result<Vec<Card>> {
        let r = self.ask(GET_CARD_INFO_LIST, |_| {})?;
        let mut g = Get::new(&r);
        let mut out = Vec::new();
        while !g.done() {
            out.push(read_card(&mut g)?);
        }
        Ok(out)
    }

    /// An output on a card's other profile made the default: the card
    /// switched to the profile, the port chosen on its new sink if the sink
    /// has others, the sink made the default.
    fn open_port(&mut self, id: &str) -> io::Result<()> {
        let unknown = || io::Error::new(io::ErrorKind::NotFound, format!("no output {id}"));
        let (card_name, port) = id.strip_prefix(PORT_ID).and_then(|r| r.split_once(':')).ok_or_else(unknown)?;
        let card = self.cards()?.into_iter().find(|c| c.name == card_name).ok_or_else(unknown)?;
        let profile = other_outputs(&card)
            .into_iter()
            .find(|(p, _)| p.name == port)
            .map(|(_, f)| f.name.clone())
            .ok_or_else(unknown)?;
        // The card's sinks before: the old one may linger a moment after
        // the switch, and must not be taken for the new one.
        let before: Vec<u32> = self.sinks()?.into_iter().filter(|s| s.card == card.index).map(|s| s.index).collect();
        self.ask(SET_CARD_PROFILE, |t| {
            t.u32(card.index).str(None).str(Some(&profile));
        })?;
        // The new sink comes as the server builds it: a moment. The one
        // with the chosen port, else any new one on the card.
        let start = std::time::Instant::now();
        let sink = loop {
            let fresh: Vec<Sink> =
                self.sinks()?.into_iter().filter(|s| s.card == card.index && !before.contains(&s.index)).collect();
            let found = fresh.iter().find(|s| s.port_name.as_deref() == Some(port)).or_else(|| fresh.first()).cloned();
            match found {
                Some(s) => break s,
                None if start.elapsed() > Duration::from_secs(3) => {
                    return Err(io::Error::other(format!("{card_name} took profile {profile} but made no output")));
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        if sink.port_name.as_deref() != Some(port) {
            self.ask(SET_SINK_PORT, |t| {
                t.u32(sink.index).str(None).str(Some(port));
            })?;
        }
        self.ask(SET_DEFAULT_SINK, |t| {
            t.str(Some(&sink.name));
        })?;
        Ok(())
    }

    fn sink(&mut self, name: &str) -> io::Result<Sink> {
        let r = self.ask(GET_SINK_INFO, |t| {
            t.u32(INVALID).str(Some(name));
        })?;
        read_sink(&mut Get::new(&r))
    }
}

impl Sound for Pulse {
    fn system(&self) -> &'static str {
        "PulseAudio protocol"
    }

    fn outputs(&mut self) -> io::Result<Vec<Output>> {
        let (_, _, default) = self.server_info()?;
        let mut out: Vec<Output> = self
            .sinks()?
            .into_iter()
            .map(|s| Output {
                name: s.port.clone().unwrap_or_else(|| s.description.clone()),
                detail: s.description.clone(),
                // A locked sink plays at full; what the server says of it is stale.
                volume: if s.locked { 100 } else { percent(&s.volume) },
                adjustable: !s.locked,
                muted: s.muted && !s.locked,
                locked: s.locked,
                default: s.name == default,
                id: s.name,
            })
            .collect();
        // A server without cards to list (PulseAudio's null sink only) is no error.
        for card in self.cards().unwrap_or_default() {
            for (port, profile) in other_outputs(&card) {
                out.push(Output {
                    id: format!("{PORT_ID}{}:{}", card.name, port.name),
                    name: port.description.clone(),
                    detail: format!("{} {}", card.description, profile.description).trim().to_string(),
                    volume: 0,
                    adjustable: false,
                    muted: false,
                    locked: false,
                    default: false,
                });
            }
        }
        Ok(out)
    }

    fn set_volume(&mut self, id: &str, volume: u8) -> io::Result<()> {
        let s = self.sink(id)?;
        if s.locked {
            return Err(fixed());
        }
        let v = (volume.min(100) as u64 * NORM as u64 / 100) as u32;
        let channels = s.volume.len().clamp(1, 32) as u8;
        self.ask(SET_SINK_VOLUME, |t| {
            t.u32(s.index).str(None).cvolume(channels, v);
        })?;
        Ok(())
    }

    fn set_muted(&mut self, id: &str, muted: bool) -> io::Result<()> {
        let s = self.sink(id)?;
        if s.locked {
            return Err(fixed());
        }
        self.ask(SET_SINK_MUTE, |t| {
            t.u32(s.index).str(None).bool(muted);
        })?;
        Ok(())
    }

    fn set_default(&mut self, id: &str) -> io::Result<()> {
        if id.starts_with(PORT_ID) {
            return self.open_port(id);
        }
        self.ask(SET_DEFAULT_SINK, |t| {
            t.str(Some(id));
        })?;
        Ok(())
    }

    fn tone(&mut self, id: &str, channels: u32, on: &[u32]) -> io::Result<String> {
        let s = self.sink(id)?;
        let channels = channels.clamp(1, 8) as u8;
        let rate = 48_000;
        let samples = crate::tone_samples(channels as u32, on, rate);
        let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
        let r = self.ask(CREATE_PLAYBACK_STREAM, |t| {
            t.spec(channels, rate).map(channels).u32(s.index).str(None);
            // Buffer sizes left to the server; started at once; no sync group.
            t.u32(INVALID).bool(false).u32(INVALID).u32(INVALID).u32(INVALID).u32(0);
            t.cvolume(channels, NORM);
            // (12) no remap, no remix, fix format, rate, channels, no move, variable rate.
            for _ in 0..7 {
                t.bool(false);
            }
            // (13) muted, adjust latency, properties.
            t.bool(false).bool(false).props(&[("media.name", "Test tone"), ("media.role", "event")]);
            // (14) volume set, early requests; (15) muted set, don't inhibit
            // suspend, fail on suspend; (17) relative volume; (18) passthrough.
            for _ in 0..7 {
                t.bool(false);
            }
            // (21) no formats: the sample spec says it.
            t.u8(0);
        })?;
        let mut g = Get::new(&r);
        let channel = g.u32()?;
        g.u32()?; // its sink input
        let mut missing = g.u32()? as usize;
        let mut sent = 0;
        let frame = channels as usize * 2;
        while sent < bytes.len() {
            if missing == 0 {
                // Wait for the server to ask for more.
                let body = self.read_control()?;
                let mut g = Get::new(&body);
                if g.u32()? == REQUEST {
                    g.u32()?;
                    if g.u32()? == channel {
                        missing += g.u32()? as usize;
                    }
                }
                continue;
            }
            let n = (missing.min(bytes.len() - sent).min(64 * 1024) / frame * frame).max(frame.min(bytes.len() - sent));
            self.send(channel, &bytes[sent..sent + n])?;
            sent += n;
            missing = missing.saturating_sub(n);
        }
        self.sock.set_read_timeout(Some(Duration::from_secs(5)))?;
        let drained = self.ask_with(
            DRAIN_PLAYBACK_STREAM,
            |t| {
                t.u32(channel);
            },
            |_, _, _| Ok(()),
        );
        let _ = self.ask(DELETE_PLAYBACK_STREAM, |t| {
            t.u32(channel);
        });
        self.sock.set_read_timeout(Some(Duration::from_secs(3)))?;
        drained?;
        Ok(format!("{channels} channels at {rate} Hz, through {}", self.server))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sink entry as pipewire-pulse sends it at version 32.
    fn sink_bytes() -> Vec<u8> {
        let mut t = Put::default();
        t.u32(53).str(Some("alsa_output.pci.analog-stereo")).str(Some("Built-in Audio Analog Stereo"));
        t.spec(2, 48_000).map(2).u32(INVALID);
        t.cvolume(2, NORM * 2 / 5).bool(false);
        t.u32(54).str(Some("alsa_output.pci.analog-stereo.monitor"));
        t.0.push(T_USEC);
        t.0.extend_from_slice(&0u64.to_be_bytes());
        t.str(Some("PipeWire")).u32(0x1);
        t.props(&[("device.class", "sound")]);
        t.0.push(T_USEC);
        t.0.extend_from_slice(&0u64.to_be_bytes());
        t.0.push(T_VOL);
        t.0.extend_from_slice(&NORM.to_be_bytes());
        t.u32(0).u32(65537).u32(57);
        t.u32(2);
        t.str(Some("analog-output-speaker")).str(Some("Speakers")).u32(100).u32(0);
        t.str(Some("analog-output-headphones")).str(Some("Headphones")).u32(200).u32(1);
        t.str(Some("analog-output-speaker"));
        t.u8(1);
        t.0.push(T_FORMAT);
        t.u8(1).props(&[]);
        t.0
    }

    #[test]
    fn a_sink_is_read() {
        let b = sink_bytes();
        let mut g = Get::new(&b);
        let s = read_sink(&mut g).unwrap();
        assert!(g.done(), "the whole entry read");
        assert_eq!(s.index, 53);
        assert_eq!(s.port.as_deref(), Some("Speakers"), "named by its active port");
        assert_eq!(percent(&s.volume), 40);
        assert!(!s.muted);
        // Two in a row, as the list sends them.
        let two = [b.clone(), b].concat();
        let mut g = Get::new(&two);
        read_sink(&mut g).unwrap();
        read_sink(&mut g).unwrap();
        assert!(g.done());
    }

    #[test]
    fn values_round_trip() {
        let mut t = Put::default();
        t.u32(7).str(Some("é")).str(None).bool(true).cvolume(2, 5).props(&[("a", "b")]).u8(9);
        let mut g = Get::new(&t.0);
        assert_eq!(g.u32().unwrap(), 7);
        assert_eq!(g.str().unwrap().as_deref(), Some("é"));
        assert_eq!(g.str().unwrap(), None);
        assert!(g.bool().unwrap());
        assert_eq!(g.cvolume().unwrap(), vec![5, 5]);
        assert_eq!(g.props().unwrap(), vec![("a".to_string(), "b".to_string())]);
        assert_eq!(g.u8().unwrap(), 9);
        assert!(g.done());
    }

    #[test]
    fn short_or_strange_messages_are_errors_not_panics() {
        let b = sink_bytes();
        for cut in 0..b.len() {
            let _ = read_sink(&mut Get::new(&b[..cut]));
        }
        let mut junk = 0x9e37_79b9u32;
        for _ in 0..2000 {
            let bytes: Vec<u8> = (0..64)
                .map(|_| {
                    junk ^= junk << 13;
                    junk ^= junk >> 17;
                    junk ^= junk << 5;
                    junk as u8
                })
                .collect();
            let _ = read_sink(&mut Get::new(&bytes));
            let mut g = Get::new(&bytes);
            while g.skip().is_ok() && !g.done() {}
        }
    }

    /// A card entry as pipewire-pulse sends it at version 32: a desktop board's
    /// Realtek ALC897, playing to HDMI, with the optical out unplugged as
    /// far as it can tell (no jack sense) and the analog jacks empty.
    fn card_bytes(active: &str) -> Vec<u8> {
        let mut t = Put::default();
        t.u32(2).str(Some("alsa_card.pci-0000_00_1f.3")).u32(INVALID).str(Some("alsa"));
        let profiles = [
            ("off", "Off", 0, true),
            ("output:analog-stereo", "Analog Stereo Output", 6500, false),
            (
                "output:hdmi-stereo+input:analog-stereo",
                "Digital Stereo (HDMI) Output + Analog Stereo Input",
                5965,
                true,
            ),
            ("output:hdmi-stereo", "Digital Stereo (HDMI) Output", 5900, true),
            ("output:hdmi-stereo-extra1", "Digital Stereo (HDMI 2) Output", 5700, false),
            (
                "output:iec958-stereo+input:analog-stereo",
                "Digital Stereo (IEC958) Output + Analog Stereo Input",
                5565,
                true,
            ),
            ("output:iec958-stereo", "Digital Stereo (IEC958) Output", 5500, true),
            ("pro-audio", "Pro Audio", 1, true),
        ];
        t.u32(profiles.len() as u32);
        for (name, desc, prio, avail) in profiles {
            t.str(Some(name)).str(Some(desc)).u32(1).u32(0).u32(prio).u32(avail as u32);
        }
        t.str(Some(active)).props(&[("device.description", "Built-in Audio")]);
        let ports: [(&str, &str, u32, u8, &[&str]); 5] = [
            ("analog-input-front-mic", "Front Microphone", 1, 2, &["output:hdmi-stereo+input:analog-stereo"]),
            ("analog-output-lineout", "Line Out", 1, 1, &["output:analog-stereo"]),
            (
                "iec958-stereo-output",
                "Digital Output (S/PDIF)",
                0,
                1,
                &["output:iec958-stereo", "output:iec958-stereo+input:analog-stereo"],
            ),
            (
                "hdmi-output-0",
                "HDMI / DisplayPort",
                2,
                1,
                &["output:hdmi-stereo", "output:hdmi-stereo+input:analog-stereo"],
            ),
            ("hdmi-output-1", "HDMI / DisplayPort 2", 1, 1, &["output:hdmi-stereo-extra1"]),
        ];
        t.u32(ports.len() as u32);
        for (name, desc, avail, dir, profiles) in ports {
            t.str(Some(name)).str(Some(desc)).u32(100).u32(avail).u8(dir).props(&[("port.type", "x")]);
            t.u32(profiles.len() as u32);
            for p in profiles {
                t.str(Some(p));
            }
            t.0.push(T_S64);
            t.0.extend_from_slice(&0i64.to_be_bytes());
        }
        t.0
    }

    #[test]
    fn a_card_is_read_and_its_other_outputs_offered() {
        let b = card_bytes("output:hdmi-stereo+input:analog-stereo");
        let mut g = Get::new(&b);
        let c = read_card(&mut g).unwrap();
        assert!(g.done(), "the whole entry read");
        assert_eq!((c.index, c.description.as_str(), c.profiles.len(), c.ports.len()), (2, "Built-in Audio", 8, 5));
        // Playing to HDMI: the optical out is offered (it cannot tell whether
        // a cable is in), on its best profile, the one that keeps the input.
        // Not the HDMI in use (a sink already), nor the empty jacks, nor the
        // microphone.
        let other: Vec<_> = other_outputs(&c).into_iter().map(|(p, f)| (p.name.as_str(), f.name.as_str())).collect();
        assert_eq!(other, vec![("iec958-stereo-output", "output:iec958-stereo+input:analog-stereo")]);
        // Playing to optical: HDMI is offered back.
        let c = read_card(&mut Get::new(&card_bytes("output:iec958-stereo+input:analog-stereo"))).unwrap();
        let other: Vec<_> = other_outputs(&c).into_iter().map(|(p, f)| (p.name.as_str(), f.name.as_str())).collect();
        assert_eq!(other, vec![("hdmi-output-0", "output:hdmi-stereo+input:analog-stereo")]);
        // Off: both.
        let c = read_card(&mut Get::new(&card_bytes("off"))).unwrap();
        assert_eq!(other_outputs(&c).len(), 2);
        // Cut short anywhere: an error, never a panic.
        for cut in 0..b.len() {
            let _ = read_card(&mut Get::new(&b[..cut]));
        }
    }

    #[test]
    fn a_locked_sink_is_read_as_locked() {
        let b = sink_bytes();
        let s = read_sink(&mut Get::new(&b)).unwrap();
        assert!(!s.locked);
        assert_eq!((s.card, s.port_name.as_deref()), (57, Some("analog-output-speaker")));
        let locked = b.windows(5).position(|w| w == b"sound").unwrap();
        let mut t = Put::default();
        t.props(&[("device.class", "sound"), ("channelmix.lock-volumes", "true")]);
        // The same entry with the lock among its properties.
        let start = b[..locked].iter().rposition(|x| *x == T_PROPS).unwrap();
        let end = start + Put::default().props(&[("device.class", "sound")]).0.len();
        let with = [&b[..start], &t.0[..], &b[end..]].concat();
        assert!(read_sink(&mut Get::new(&with)).unwrap().locked);
    }

    #[test]
    fn volume_as_percent() {
        assert_eq!(percent(&[NORM, NORM]), 100);
        assert_eq!(percent(&[NORM * 3]), 100, "past normal shows as 100");
        assert_eq!(percent(&[0]), 0);
        assert_eq!(percent(&[]), 0);
    }
}

/// Sound to the default sink, on a connection of its own: written as the
/// server asks for more (its REQUEST packets), so writing paces the playing.
pub struct PulseStream {
    p: Pulse,
    channel: u32,
    missing: usize,
    rate: u32,
    channels: u32,
    /// What the server buffers (the target length asked for).
    latency: Duration,
}

pub fn stream(rate: u32, channels: u32) -> io::Result<Box<dyn crate::Stream>> {
    stream_as(rate, channels, "Preview", None)
}

/// A playback stream named `name`, buffering about `buffer` (the server's
/// own default, about two seconds, when None).
pub fn stream_as(rate: u32, channels: u32, name: &str, buffer: Option<Duration>) -> io::Result<Box<dyn crate::Stream>> {
    // A stream named for a program connects as that program, so the sound
    // server lists it by its name (otherwise pw-top showed
    // "+ Vergence" for AlbumWall).
    let mut p = if name == "Preview" {
        Pulse::connect()?
    } else {
        Pulse::connect_as(name, &format!("vergence-{}", name.to_lowercase()))?
    };
    let sink = p.sink("@DEFAULT_SINK@")?;
    let ch = channels.clamp(1, 8) as u8;
    let frame = ch as u32 * 2;
    // The target length, whole frames (tlength): how far ahead the server buffers.
    let target = buffer.map_or(INVALID, |b| ((rate as f64 * b.as_secs_f64()) as u32).max(1) * frame);
    let r = p.ask(CREATE_PLAYBACK_STREAM, |t| {
        t.spec(ch, rate).map(ch).u32(sink.index).str(None);
        t.u32(INVALID).bool(false).u32(target).u32(INVALID).u32(INVALID).u32(0);
        t.cvolume(ch, NORM);
        for _ in 0..7 {
            t.bool(false);
        }
        t.bool(false).bool(false).props(&[("media.name", name), ("media.role", "music")]);
        for _ in 0..7 {
            t.bool(false);
        }
        t.u8(0);
    })?;
    let mut g = Get::new(&r);
    let channel = g.u32()?;
    g.u32()?; // its sink input
    let missing = g.u32()? as usize;
    let latency = buffer.unwrap_or(Duration::from_secs(2));
    Ok(Box::new(PulseStream { p, channel, missing, rate, channels: ch as u32, latency }))
}

impl PulseStream {
    /// A command about this stream; the server's requests for more that
    /// come meanwhile are counted, not lost.
    fn command(&mut self, command: u32, args: impl FnOnce(&mut Put)) -> io::Result<()> {
        let channel = self.channel;
        let mut more = 0usize;
        self.p.ask_with(command, args, |_, cmd, rest| {
            if cmd == REQUEST {
                let mut g = Get::new(rest);
                if g.u32()? == channel {
                    more += g.u32()? as usize;
                }
            }
            Ok(())
        })?;
        self.missing += more;
        Ok(())
    }
}

impl crate::Stream for PulseStream {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u32 {
        self.channels
    }
    fn write(&mut self, samples: &[i16]) -> io::Result<()> {
        let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
        let frame = self.channels as usize * 2;
        let mut sent = 0;
        while sent < bytes.len() {
            if self.missing == 0 {
                // Wait for the server to ask for more.
                let body = self.p.read_control()?;
                let mut g = Get::new(&body);
                if g.u32()? == REQUEST {
                    g.u32()?;
                    if g.u32()? == self.channel {
                        self.missing += g.u32()? as usize;
                    }
                }
                continue;
            }
            let n = (self.missing.min(bytes.len() - sent).min(64 * 1024) / frame * frame)
                .max(frame.min(bytes.len() - sent));
            self.p.send(self.channel, &bytes[sent..sent + n])?;
            sent += n;
            self.missing = self.missing.saturating_sub(n);
        }
        Ok(())
    }

    /// Corked: the server holds the stream where it is.
    fn pause(&mut self, on: bool) -> io::Result<()> {
        let channel = self.channel;
        self.command(CORK_PLAYBACK_STREAM, |t| {
            t.u32(channel).bool(on);
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        let channel = self.channel;
        self.command(FLUSH_PLAYBACK_STREAM, |t| {
            t.u32(channel);
        })
    }

    fn latency(&self) -> Duration {
        self.latency
    }
}

impl Drop for PulseStream {
    fn drop(&mut self) {
        let channel = self.channel;
        let _ = self.p.ask(DELETE_PLAYBACK_STREAM, |t| {
            t.u32(channel);
        });
    }
}

/// A sound server answers where this session's would be.
pub(crate) fn answers() -> bool {
    socket_path().is_some_and(|p| UnixStream::connect(p).is_ok())
}

/// What the default output plays (its monitor), on a connection of its own.
struct PulseCapture {
    p: Pulse,
    channel: u32,
    frame: usize,
    /// Bytes of a frame whose rest is in the next packet.
    part: Vec<u8>,
}

pub(crate) fn capture(
    runtime: &std::path::Path,
    rate: u32,
    channels: u32,
    piece: Duration,
    name: &str,
) -> io::Result<Box<dyn crate::Capture>> {
    let id = name.to_lowercase().replace(' ', "-");
    let mut p = Pulse::connect_at(&runtime.join("pulse/native"), name, &id)?;
    let ch = channels.clamp(1, 8) as u8;
    let frame = ch as usize * 2;
    let bytes = ((rate as f64 * piece.as_secs_f64()) as u32).max(1) * frame as u32;
    let r = p.ask(CREATE_RECORD_STREAM, |t| {
        t.spec(ch, rate).map(ch).u32(INVALID).str(Some("@DEFAULT_MONITOR@"));
        // The most it keeps for us (a quarter of a second: older sound is of
        // no use), started at once, how much at a time.
        t.u32(rate / 4 * frame as u32).bool(false).u32(bytes);
        // (12) no remap, no remix, fix format, rate, channels, no move, variable rate.
        for _ in 0..7 {
            t.bool(false);
        }
        // (13) peaks only, adjust latency, properties; of no one stream.
        t.bool(false).bool(true).props(&[("media.name", name)]).u32(INVALID);
        // (14) early requests; (15) no auto suspend, fail on suspend.
        t.bool(false).bool(false).bool(false);
        // (22) formats, volume, muted, volume set, muted set, relative, passthrough.
        t.u8(0).cvolume(ch, NORM);
        for _ in 0..5 {
            t.bool(false);
        }
    })?;
    let channel = Get::new(&r).u32()?;
    // Silence may be no packets at all, for as long as it lasts.
    p.sock.set_read_timeout(None)?;
    Ok(Box::new(PulseCapture { p, channel, frame, part: Vec::new() }))
}

impl crate::Capture for PulseCapture {
    fn read(&mut self) -> io::Result<Vec<i16>> {
        loop {
            let (channel, body) = self.p.read_packet()?;
            if channel == CONTROL {
                let mut g = Get::new(&body);
                let (command, _) = (g.u32()?, g.u32()?);
                if command == RECORD_STREAM_KILLED && g.u32()? == self.channel {
                    return Err(io::Error::other("the sound server ended the recording"));
                }
                continue;
            }
            if channel != self.channel {
                continue;
            }
            self.part.extend(body);
            let whole = self.part.len() / self.frame * self.frame;
            if whole > 0 {
                let rest = self.part.split_off(whole);
                let samples = self.part.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
                self.part = rest;
                return Ok(samples);
            }
        }
    }
}
