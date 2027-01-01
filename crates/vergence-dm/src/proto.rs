//! The unlock protocol: between a user's server (its lock screen) and vdm,
//! over vdm's unlock socket. vdm runs a PAM conversation for the caller's
//! own account (the kernel says who the caller is) and relays each of PAM's
//! messages; the client answers prompts. Fixed and small (threat model T13,
//! review "rules for the code"): a frame is a two-byte length (big-endian),
//! checked against [`MAX_FRAME`] before anything is read, a kind, its body.
//! Anything unknown ends the connection.
//!
//!   client -> vdm   Hello { version, service }   first, once
//!                   Answer { secret }            to a Prompt
//!                   Cancel                       the user gave up
//!   vdm -> client   Prompt { echo, text }        PAM asks (echo: show what is typed)
//!                   Info { text } / Error { text }
//!                   Done { ok, wait }            the end; wait: seconds before another try is taken
//!
//! On the session socket (step 2, review C4) a user's server stays connected;
//! the connection is the registration (vdm knows its uid from the kernel):
//!
//!   vdm -> server   LockNow                      the machine is about to sleep
//!                   PowerKey                     the power button was pressed (FreeBSD:
//!                                                devd's; menus milestone 1): ask about the session
//!   server -> vdm   Presented                    the lock is on every screen
//!                   CannotLock { text }          and why (it says so to the user too)
//!
//! Elevation (docs/elevation-milestone-1.md) has a socket of its own (review
//! M7). A program asks for a named action; vdm asks the person's own server,
//! over its session connection, to show the prompt; the server answers on
//! the elevate socket with the PAM conversation above:
//!
//!   program -> vdm  Hello { Elevate }, Act { words }   the action and its arguments
//!   vdm -> program  Error { why }?, Done { ok, wait }   the outcome
//!
//! An image to be written to a drive has more between the yes and the outcome
//! (disks/run.rs):
//!
//!   vdm -> program  HandOver                           the open file is wanted now
//!   program -> vdm  one byte (1), the file beside it   the only one that is no frame
//!   vdm -> program  Progress { step, done }            how far it is, in bytes
//!   program -> vdm  Cancel                             any time until the last step
//!
//! An install from a live session (install.rs), which goes on when the program
//! does not:
//!
//!   vdm -> program  At { step, of, part, words }       how far it is, in steps
//!
//! To the server meanwhile:
//!
//!   vdm -> server   Ask { id, what, who }              show the prompt
//!                   Ask { .., pages }                  the same, but vdm asks it all in pages of
//!                                                      its own: the server answers at once
//!                   Withdrawn { id }                   it ended (answered, timed out)
//!   server -> vdm   Hello { Elevate }, Answering { id }, then the conversation
//!                   Hello { Elevate }, Decline { id }  the person said no
//!
//! After its yes, a check that makes a store of passwords goes on in vdm's own words
//! (keys/run.rs), each page answered as a Prompt is:
//!
//!   vdm -> server   Page { title, words, label, echo, empty, key }   key: the recovery key, to be shown
//!                                                      empty: nothing typed is an answer too
//!
//! The elevate socket also takes a question of the server's (sshd.rs):
//!
//!   server -> vdm   Hello { Elevate }, IsSshd { .. }   is that process the system's sshd?
//!   vdm -> server   Sshd { yes }                       (an older vdm: Error { NOT_READ }, Done)

use std::io::{self, Read, Write};

use crate::secret::{self, Secret};

pub const VERSION: u8 = 1;
/// How long vdm gives the sessions to show the lock, in seconds, before the
/// machine sleeps anyway. A server gives up a little sooner, so its answer
/// does not come when vdm has stopped waiting.
pub const SLEEP_LIMIT: u64 = 5;
/// The largest frame either side sends or takes, kind and body.
pub const MAX_FRAME: usize = 2048;
/// How long the server waits for the answer to a Page: a key is written down
/// meanwhile.
pub const PAGE_SECONDS: u64 = 600;
/// The longest text in a Prompt, Info or Error (longer is cut at a character).
pub const MAX_TEXT: usize = 512;

/// What the conversation is for. Only Unlock in this milestone; elevation
/// will have a socket of its own (review M7), never this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Unlock,
    /// The login screen (step 4), on the greeter socket only.
    Login,
    /// Elevation, on the elevate socket only.
    Elevate,
}

pub enum ToVdm {
    Hello {
        version: u8,
        service: Service,
    },
    Answer(Secret),
    Cancel,
    Presented,
    CannotLock(String),
    /// The login screen: who logs in, and which session (an index into the
    /// list vdm and the greeter both read, the system's own files).
    Login {
        user: String,
        session: u8,
    },
    /// A named action and its arguments (elevation): 1 to 8 words of
    /// letters, digits, '.', '_' and '-', 256 bytes at most in all; a path or
    /// a volume's name where the action has one.
    Act(Vec<String>),
    /// The server answers prompt `id` (the conversation follows). A prompt's
    /// id is 128 random bits only vdm and the server it asked know (elevation
    /// review, finding 5: a sequential id could be answered by another).
    Answering(u128),
    /// The person said no to prompt `id`.
    Decline(u128),
    /// On the session socket: the session's main screen, by its monitor id
    /// (16 lowercase hex digits), for the login screen to start on.
    /// Sent at the start and when it changes.
    MainScreen(String),
    /// On the elevate socket: whether a process above another is the system's
    /// sshd (sshd.rs).
    IsSshd(crate::sshd::Question),
}

/// A monitor id as vergence_profile makes them: 16 lowercase hex digits.
pub fn is_monitor_id(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromVdm {
    Prompt {
        echo: bool,
        text: String,
    },
    Info(String),
    Error(String),
    Done {
        ok: bool,
        wait: u16,
    },
    LockNow,
    /// Show the elevation prompt: what is asked, in vdm's words, and who
    /// asks (the program's name, from the kernel's pid).
    Ask {
        id: u128,
        what: String,
        who: String,
        /// Everything is asked in pages of vdm's own, and nothing before them:
        /// no password says yes to it.
        pages: bool,
    },
    /// Another page of the prompt that is up, and a question like a Prompt:
    /// what it says, what is to be typed, and whether that is shown. One with
    /// a key has nothing to type: it is read, and answered with nothing.
    Page {
        title: String,
        words: String,
        label: String,
        echo: bool,
        /// Nothing typed is an answer too.
        empty: bool,
        key: Option<ShownKey>,
    },
    /// Prompt `id` is over: close it.
    Withdrawn(u128),
    /// The power button was pressed where the server cannot see it as a key
    /// (FreeBSD: ACPI, through devd): the session dialog.
    PowerKey,
    /// The answer to IsSshd.
    Sshd(bool),
    /// The program is to send the image it asked to have written, open.
    HandOver,
    /// How far the writing of it is.
    Progress {
        step: crate::disks::Step,
        done: u64,
    },
    /// How far an install is.
    At {
        step: u8,
        of: u8,
        /// How much of this step is behind it, of a hundred.
        part: u8,
        words: String,
    },
}

/// A recovery key on its way to the screen.
#[derive(Clone)]
pub struct ShownKey {
    page: std::sync::Arc<crate::sys::LockedPage>,
    len: usize,
}

impl PartialEq for ShownKey {
    fn eq(&self, other: &ShownKey) -> bool {
        self.text() == other.text()
    }
}

impl Eq for ShownKey {}

impl ShownKey {
    /// Letters, digits and dashes alone.
    pub fn new(bytes: &[u8]) -> Option<ShownKey> {
        let fits = !bytes.is_empty()
            && bytes.len() <= 64
            && bytes.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'-');
        let mut page = crate::sys::LockedPage::new().filter(|_| fits)?;
        page.bytes_mut()[..bytes.len()].copy_from_slice(bytes);
        Some(ShownKey { page: std::sync::Arc::new(page), len: bytes.len() })
    }

    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.page.bytes()[..self.len]).unwrap_or_default()
    }
}

impl std::hash::Hash for ShownKey {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.text().hash(h);
    }
}

impl std::fmt::Debug for ShownKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a recovery key")
    }
}

#[derive(Debug)]
pub enum ProtoError {
    Io(io::Error),
    /// The other side broke the format: the connection ends.
    Bad(&'static str),
}

impl From<io::Error> for ProtoError {
    fn from(e: io::Error) -> Self {
        ProtoError::Io(e)
    }
}

impl std::fmt::Display for ProtoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProtoError::Io(e) => write!(f, "{e}"),
            ProtoError::Bad(why) => write!(f, "bad message: {why}"),
        }
    }
}

mod kind {
    pub const HELLO: u8 = 1;
    pub const ANSWER: u8 = 2;
    pub const CANCEL: u8 = 3;
    pub const PRESENTED: u8 = 4;
    pub const CANNOT_LOCK: u8 = 5;
    pub const LOGIN: u8 = 6;
    pub const ACT: u8 = 7;
    pub const ANSWERING: u8 = 8;
    pub const DECLINE: u8 = 9;
    pub const MAIN_SCREEN: u8 = 10;
    pub const IS_SSHD: u8 = 11;
    pub const PROMPT: u8 = 16;
    pub const INFO: u8 = 17;
    pub const ERROR: u8 = 18;
    pub const DONE: u8 = 19;
    pub const LOCK_NOW: u8 = 20;
    pub const ASK: u8 = 21;
    pub const WITHDRAWN: u8 = 22;
    pub const POWER_KEY: u8 = 23;
    pub const SSHD: u8 = 24;
    pub const HAND_OVER: u8 = 25;
    pub const PROGRESS: u8 = 26;
    pub const PAGE: u8 = 27;
    pub const AT: u8 = 28;
    pub const ASK_IN_PAGES: u8 = 29;
}

/// A Cancel as it is sent.
pub const CANCEL: [u8; 3] = [0, 1, kind::CANCEL];

/// Text from PAM as it may be shown: no control characters, at most
/// [`MAX_TEXT`] bytes, cut at a character.
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let c = if c.is_control() { ' ' } else { c };
        if out.len() + c.len_utf8() > MAX_TEXT {
            break;
        }
        out.push(c);
    }
    out
}

fn header(w: &mut impl Write, kind: u8, len: usize) -> io::Result<()> {
    let n = (len + 1) as u16;
    w.write_all(&[(n >> 8) as u8, n as u8, kind])
}

/// Read a frame's header: its kind and body length, checked.
fn read_header(r: &mut impl Read) -> Result<(u8, usize), ProtoError> {
    let mut h = [0u8; 3];
    r.read_exact(&mut h)?;
    let n = u16::from_be_bytes([h[0], h[1]]) as usize;
    if n == 0 || n > MAX_FRAME {
        return Err(ProtoError::Bad("frame length"));
    }
    Ok((h[2], n - 1))
}

fn read_body(r: &mut impl Read, len: usize) -> Result<Vec<u8>, ProtoError> {
    let mut b = vec![0u8; len];
    r.read_exact(&mut b)?;
    Ok(b)
}

pub fn send_to_vdm(w: &mut impl Write, m: &ToVdm) -> io::Result<()> {
    match m {
        ToVdm::Hello { version, service } => {
            header(w, kind::HELLO, 2)?;
            w.write_all(&[
                *version,
                match service {
                    Service::Unlock => 1,
                    Service::Login => 2,
                    Service::Elevate => 3,
                },
            ])?;
        }
        ToVdm::Answer(s) => {
            header(w, kind::ANSWER, s.len())?;
            w.write_all(s.as_bytes())?;
        }
        ToVdm::Cancel => header(w, kind::CANCEL, 0)?,
        ToVdm::Presented => header(w, kind::PRESENTED, 0)?,
        ToVdm::Login { user, session } => {
            header(w, kind::LOGIN, 1 + user.len())?;
            w.write_all(&[*session])?;
            w.write_all(user.as_bytes())?;
        }
        ToVdm::CannotLock(t) => {
            let t = clean(t);
            header(w, kind::CANNOT_LOCK, t.len())?;
            w.write_all(t.as_bytes())?;
        }
        ToVdm::Act(words) => {
            let b = words.join("\t");
            header(w, kind::ACT, b.len())?;
            w.write_all(b.as_bytes())?;
        }
        ToVdm::Answering(id) => {
            header(w, kind::ANSWERING, 16)?;
            w.write_all(&id.to_be_bytes())?;
        }
        ToVdm::Decline(id) => {
            header(w, kind::DECLINE, 16)?;
            w.write_all(&id.to_be_bytes())?;
        }
        ToVdm::MainScreen(id) => {
            header(w, kind::MAIN_SCREEN, id.len())?;
            w.write_all(id.as_bytes())?;
        }
        ToVdm::IsSshd(q) => {
            header(w, kind::IS_SSHD, 24)?;
            for (pid, started) in [(q.pid, q.started), (q.above, q.above_started)] {
                w.write_all(&pid.to_be_bytes())?;
                w.write_all(&started.to_be_bytes())?;
            }
        }
    }
    w.flush()
}

/// vdm's side: the next message, an Answer read straight into a [`Secret`].
pub fn read_to_vdm(r: &mut impl Read) -> Result<ToVdm, ProtoError> {
    let (k, len) = read_header(r)?;
    match k {
        kind::HELLO => {
            let b = read_body(r, len)?;
            match b.as_slice() {
                [version, 1] => Ok(ToVdm::Hello { version: *version, service: Service::Unlock }),
                [version, 2] => Ok(ToVdm::Hello { version: *version, service: Service::Login }),
                [version, 3] => Ok(ToVdm::Hello { version: *version, service: Service::Elevate }),
                [_, _] => Err(ProtoError::Bad("service")),
                _ => Err(ProtoError::Bad("hello")),
            }
        }
        kind::ANSWER => {
            if len > secret::MAX {
                return Err(ProtoError::Bad("answer too long"));
            }
            let mut s = Secret::new().ok_or(ProtoError::Bad("no memory for the answer"))?;
            r.read_exact(&mut s.room()[..len])?;
            s.set_len(len);
            Ok(ToVdm::Answer(s))
        }
        kind::CANCEL if len == 0 => Ok(ToVdm::Cancel),
        kind::PRESENTED if len == 0 => Ok(ToVdm::Presented),
        // A user name: 1 to 64 bytes of letters, digits, '.', '_' and '-' (no other byte reaches PAM).
        kind::LOGIN if (2..=65).contains(&len) => {
            let b = read_body(r, len)?;
            let user = std::str::from_utf8(&b[1..]).map_err(|_| ProtoError::Bad("user"))?;
            if !user.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
                || user.starts_with('-')
            {
                return Err(ProtoError::Bad("user"));
            }
            Ok(ToVdm::Login { user: user.to_string(), session: b[0] })
        }
        kind::ACT if (1..MAX_FRAME).contains(&len) => {
            let b = read_body(r, len)?;
            let t = std::str::from_utf8(&b).map_err(|_| ProtoError::Bad("act"))?;
            let words: Vec<String> = t.split('\t').map(str::to_string).collect();
            let ok = |w: &String| {
                !w.is_empty()
                    && !w.starts_with('-')
                    && w.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
            };
            // The actions that name a file (the login screen's picture, a
            // VPN's settings): its path may hold any character a file name
            // can; elevate::Action::parse checks it as a path (absolute, no
            // control, invisible or reordering characters), as it is shown
            // at the prompt and logged.
            let names_a_file = words.len() == 2
                && matches!(words[0].as_str(), "login-wallpaper.set" | "vpn.add")
                && words[1].starts_with('/');
            // A time zone's name has slashes ("America/Chicago");
            // elevate::Action::parse takes only one of the system's list.
            let zone = words.len() == 2
                && words[0] == "time-zone.set"
                && len <= 128
                && words[1].split('/').all(|p| ok(&p.to_string()) && !p.contains('.'));
            // An erase ends with the new volume's name, which may be empty or
            // have spaces and letters of any alphabet, and an image with its
            // file's; Erase::parse and WriteImage::parse check them.
            let image = words[0] == crate::disks::WRITE;
            let named =
                (image || words[0] == crate::disks::ERASE) && words.len() == 6 && !words[5].contains(char::is_control);
            let checked = if named { &words[..5] } else { &words[..] };
            let most = if image { 512 } else { 256 };
            // An install's are a plan's lines, one of them with the person's
            // name; Plan::parse checks every one.
            let plan = words[0] == crate::install::INSTALL
                && len <= 1024
                && words.len() <= 16
                && !words.iter().any(|w| w.contains(char::is_control));
            let fits = if names_a_file || zone || plan {
                ok(&words[0])
            } else {
                len <= most && words.len() <= 8 && checked.iter().all(ok)
            };
            if !fits {
                return Err(ProtoError::Bad("act"));
            }
            Ok(ToVdm::Act(words))
        }
        kind::ANSWERING | kind::DECLINE if len == 16 => {
            let b = read_body(r, len)?;
            let id = u128::from_be_bytes(b.as_slice().try_into().map_err(|_| ProtoError::Bad("id"))?);
            Ok(if k == kind::ANSWERING { ToVdm::Answering(id) } else { ToVdm::Decline(id) })
        }
        kind::MAIN_SCREEN if len == 16 => {
            let b = read_body(r, len)?;
            let id = std::str::from_utf8(&b).map_err(|_| ProtoError::Bad("main screen"))?;
            if !is_monitor_id(id) {
                return Err(ProtoError::Bad("main screen"));
            }
            Ok(ToVdm::MainScreen(id.to_string()))
        }
        kind::IS_SSHD if len == 24 => {
            let b = read_body(r, len)?;
            let pid = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
            let started = |i: usize| b[i..i + 8].iter().fold(0, |n, x| n << 8 | *x as u64);
            Ok(ToVdm::IsSshd(crate::sshd::Question {
                pid: pid(0),
                started: started(4),
                above: pid(12),
                above_started: started(16),
            }))
        }
        kind::CANNOT_LOCK if len <= MAX_TEXT => {
            let b = read_body(r, len)?;
            std::str::from_utf8(&b).map(|t| ToVdm::CannotLock(clean(t))).map_err(|_| ProtoError::Bad("text"))
        }
        _ => Err(ProtoError::Bad("kind")),
    }
}

/// vdm's words on the elevate socket for a request it does not know. The
/// server takes them for an older vdm's (sshd.rs), so they are said for
/// nothing else, and never change.
pub const NOT_READ: &str = "vdm could not read the request";
/// Its words for a request that did not come whole in time.
pub const CUT_SHORT: &str = "the request did not come in time";

/// vdm's side of the elevate socket: Hello, then the request; or what to say
/// of one that cannot be taken.
pub fn read_request(r: &mut impl Read) -> Result<ToVdm, &'static str> {
    let why = |e| match e {
        ProtoError::Io(_) => CUT_SHORT,
        ProtoError::Bad(_) => NOT_READ,
    };
    match read_to_vdm(r).map_err(why)? {
        ToVdm::Hello { version: VERSION, service: Service::Elevate } => read_to_vdm(r).map_err(why),
        _ => Err(NOT_READ),
    }
}

pub fn send_from_vdm(w: &mut impl Write, m: &FromVdm) -> io::Result<()> {
    let text = |w: &mut dyn Write, k: u8, prefix: &[u8], t: &str| -> io::Result<()> {
        let t = clean(t);
        let n = (prefix.len() + t.len() + 1) as u16;
        w.write_all(&[(n >> 8) as u8, n as u8, k])?;
        w.write_all(prefix)?;
        w.write_all(t.as_bytes())
    };
    match m {
        FromVdm::Prompt { echo, text: t } => text(w, kind::PROMPT, &[u8::from(*echo)], t)?,
        FromVdm::Info(t) => text(w, kind::INFO, &[], t)?,
        FromVdm::Error(t) => text(w, kind::ERROR, &[], t)?,
        FromVdm::Done { ok, wait } => {
            header(w, kind::DONE, 3)?;
            w.write_all(&[u8::from(*ok), (*wait >> 8) as u8, *wait as u8])?;
        }
        FromVdm::LockNow => header(w, kind::LOCK_NOW, 0)?,
        FromVdm::PowerKey => header(w, kind::POWER_KEY, 0)?,
        FromVdm::HandOver => header(w, kind::HAND_OVER, 0)?,
        FromVdm::Progress { step, done } => {
            header(w, kind::PROGRESS, 9)?;
            w.write_all(&[*step as u8])?;
            w.write_all(&done.to_be_bytes())?;
        }
        FromVdm::Sshd(yes) => {
            header(w, kind::SSHD, 1)?;
            w.write_all(&[u8::from(*yes)])?;
        }
        FromVdm::At { step, of, part, words } => text(w, kind::AT, &[*step, *of, *part], words)?,
        FromVdm::Ask { id, what, who, pages } => {
            let (what, who) = (clean(what), clean(who));
            header(w, if *pages { kind::ASK_IN_PAGES } else { kind::ASK }, 18 + what.len() + who.len())?;
            w.write_all(&id.to_be_bytes())?;
            w.write_all(&(what.len() as u16).to_be_bytes())?;
            w.write_all(what.as_bytes())?;
            w.write_all(who.as_bytes())?;
        }
        FromVdm::Page { title, words, label, echo, empty, key } => {
            let texts = [clean(title), clean(words), clean(label)];
            let key: &[u8] = key.as_ref().map_or(&[], |k| k.text().as_bytes());
            header(w, kind::PAGE, 1 + texts.iter().map(|t| 2 + t.len()).sum::<usize>() + key.len())?;
            w.write_all(&[u8::from(*echo) | u8::from(*empty) << 1])?;
            for t in &texts {
                w.write_all(&(t.len() as u16).to_be_bytes())?;
                w.write_all(t.as_bytes())?;
            }
            w.write_all(key)?;
        }
        FromVdm::Withdrawn(id) => {
            header(w, kind::WITHDRAWN, 16)?;
            w.write_all(&id.to_be_bytes())?;
        }
    }
    w.flush()
}

/// The client's side: the next message from vdm.
pub fn read_from_vdm(r: &mut impl Read) -> Result<FromVdm, ProtoError> {
    let (k, len) = read_header(r)?;
    // A page may have a key in it.
    let b = crate::secret::Wiping(read_body(r, len)?);
    let text = |b: &[u8]| -> Result<String, ProtoError> {
        if b.len() > MAX_TEXT {
            return Err(ProtoError::Bad("text too long"));
        }
        std::str::from_utf8(b).map(clean).map_err(|_| ProtoError::Bad("text"))
    };
    match (k, &b[..]) {
        (kind::PROMPT, [echo @ (0 | 1), rest @ ..]) => Ok(FromVdm::Prompt { echo: *echo == 1, text: text(rest)? }),
        (kind::INFO, rest) => Ok(FromVdm::Info(text(rest)?)),
        (kind::ERROR, rest) => Ok(FromVdm::Error(text(rest)?)),
        (kind::DONE, [ok @ (0 | 1), hi, lo]) => {
            Ok(FromVdm::Done { ok: *ok == 1, wait: u16::from_be_bytes([*hi, *lo]) })
        }
        (kind::LOCK_NOW, []) => Ok(FromVdm::LockNow),
        (kind::POWER_KEY, []) => Ok(FromVdm::PowerKey),
        (kind::HAND_OVER, []) => Ok(FromVdm::HandOver),
        (kind::PROGRESS, [step, done @ ..]) if done.len() == 8 => Ok(FromVdm::Progress {
            step: crate::disks::Step::from_number(*step).ok_or(ProtoError::Bad("step"))?,
            done: done.iter().fold(0, |n, x| n << 8 | u64::from(*x)),
        }),
        (kind::SSHD, [yes @ (0 | 1)]) => Ok(FromVdm::Sshd(*yes == 1)),
        (kind::AT, [step, of, part, rest @ ..]) => {
            Ok(FromVdm::At { step: *step, of: *of, part: *part, words: text(rest)? })
        }
        (kind::ASK | kind::ASK_IN_PAGES, b) if b.len() >= 18 => {
            let id = u128::from_be_bytes(b[..16].try_into().map_err(|_| ProtoError::Bad("ask"))?);
            let n = u16::from_be_bytes([b[16], b[17]]) as usize;
            let rest = &b[18..];
            if n > rest.len() {
                return Err(ProtoError::Bad("ask"));
            }
            Ok(FromVdm::Ask { id, what: text(&rest[..n])?, who: text(&rest[n..])?, pages: k == kind::ASK_IN_PAGES })
        }
        (kind::PAGE, [how @ 0..=3, rest @ ..]) => {
            let mut rest = rest;
            let mut part = || {
                let (len, tail) = rest.split_first_chunk::<2>().ok_or(ProtoError::Bad("page"))?;
                let (t, tail) =
                    tail.split_at_checked(u16::from_be_bytes(*len).into()).ok_or(ProtoError::Bad("page"))?;
                rest = tail;
                text(t)
            };
            let (title, words, label) = (part()?, part()?, part()?);
            let key = match rest {
                [] => None,
                k => Some(ShownKey::new(k).ok_or(ProtoError::Bad("key"))?),
            };
            Ok(FromVdm::Page { title, words, label, echo: how & 1 != 0, empty: how & 2 != 0, key })
        }
        (kind::WITHDRAWN, b) if b.len() == 16 => {
            Ok(FromVdm::Withdrawn(u128::from_be_bytes(b.try_into().map_err(|_| ProtoError::Bad("withdrawn"))?)))
        }
        _ => Err(ProtoError::Bad("kind")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// What Settings sends, as vdm reads it: each half can be right by itself
    /// and the words still not get through.
    #[test]
    fn every_zone_and_layout_offered_gets_through() {
        let through = |words: &[&str]| {
            let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
            let mut b = Vec::new();
            send_to_vdm(&mut b, &ToVdm::Act(words.clone())).unwrap();
            matches!(read_to_vdm(&mut &b[..]), Ok(ToVdm::Act(got)) if got == words)
        };
        for z in vergence_types::zone::list() {
            assert!(through(&["time-zone.set", &z.name]), "{}", z.name);
        }
        assert!(through(&["time-zone.set", "America/Argentina/Buenos_Aires"]));
        for bad in ["/etc/passwd", "../x", "America//Chicago", "America/", "a b/c"] {
            assert!(!through(&["time-zone.set", bad]), "{bad}");
        }
        assert!(!through(&["login-shell.set", "bin/zsh"]), "slashes for a zone alone");
        for c in crate::keyboard::LAYOUTS {
            let mut words = vec!["keyboard-layout.set", c.layout];
            words.extend(Some(c.variant).filter(|v| !v.is_empty()));
            assert!(through(&words), "{}", c.name);
            assert!(crate::elevate::Action::parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>()).is_ok());
        }
    }

    #[test]
    fn messages_from_vdm_round_trip() {
        for m in [
            FromVdm::Prompt { echo: false, text: "Password: ".into() },
            FromVdm::Prompt { echo: true, text: "One-time code:".into() },
            FromVdm::Info("Touch your security key".into()),
            FromVdm::Error("Sorry".into()),
            FromVdm::Done { ok: true, wait: 0 },
            FromVdm::Done { ok: false, wait: 64 },
            FromVdm::LockNow,
            FromVdm::Page {
                title: "One more".into(),
                words: "Type it".into(),
                label: "Password".into(),
                echo: false,
                empty: true,
                key: None,
            },
            FromVdm::Page {
                title: "The key".into(),
                words: "Write this down".into(),
                label: String::new(),
                echo: true,
                empty: false,
                key: ShownKey::new(b"7K2QF-9XWMB-31HTD"),
            },
            FromVdm::Ask {
                id: 0x0123_4567_89ab_cdef_0011_2233_4455_6677,
                what: "Turn on automatic login for alice".into(),
                who: "System Settings".into(),
                pages: false,
            },
            FromVdm::Ask { id: 1, what: "Install".into(), who: "Install Vergence".into(), pages: true },
            FromVdm::At { step: 5, of: 9, part: 40, words: "Copying the system".into() },
            FromVdm::Withdrawn(u128::MAX - 7),
            FromVdm::PowerKey,
            FromVdm::Sshd(true),
            FromVdm::Sshd(false),
        ] {
            let mut b = Vec::new();
            send_from_vdm(&mut b, &m).unwrap();
            assert_eq!(read_from_vdm(&mut Cursor::new(b)).unwrap(), m);
        }
    }

    #[test]
    fn messages_to_vdm_round_trip() {
        let mut b = Vec::new();
        send_to_vdm(&mut b, &ToVdm::Hello { version: VERSION, service: Service::Unlock }).unwrap();
        let mut s = Secret::new().unwrap();
        s.push_str("hunter2");
        send_to_vdm(&mut b, &ToVdm::Answer(s)).unwrap();
        send_to_vdm(&mut b, &ToVdm::Cancel).unwrap();
        send_to_vdm(&mut b, &ToVdm::Presented).unwrap();
        send_to_vdm(&mut b, &ToVdm::CannotLock("no shell\nhere".into())).unwrap();
        send_to_vdm(&mut b, &ToVdm::Login { user: "alice".into(), session: 2 }).unwrap();
        send_to_vdm(&mut b, &ToVdm::Hello { version: VERSION, service: Service::Elevate }).unwrap();
        send_to_vdm(&mut b, &ToVdm::Act(vec!["autologin.on".into(), "alice".into()])).unwrap();
        send_to_vdm(&mut b, &ToVdm::Answering(9)).unwrap();
        send_to_vdm(&mut b, &ToVdm::Decline(9)).unwrap();
        send_to_vdm(&mut b, &ToVdm::MainScreen("7955bc13189b466b".into())).unwrap();
        let mut r = Cursor::new(b);
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::Hello { version: VERSION, service: Service::Unlock }));
        match read_to_vdm(&mut r).unwrap() {
            ToVdm::Answer(s) => assert_eq!(s.as_bytes(), b"hunter2"),
            _ => panic!("an answer"),
        }
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::Cancel));
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::Presented));
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::CannotLock(t) if t == "no shell here"));
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::Login { user, session: 2 } if user == "alice"));
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::Hello { version: VERSION, service: Service::Elevate }));
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::Act(w) if w == ["autologin.on", "alice"]));
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::Answering(9)));
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::Decline(9)));
        assert!(matches!(read_to_vdm(&mut r).unwrap(), ToVdm::MainScreen(id) if id == "7955bc13189b466b"));
        let q = crate::sshd::Question { pid: 70_000, started: 1 << 33, above: 7, above_started: u64::MAX - 1 };
        let mut b = Vec::new();
        send_to_vdm(&mut b, &ToVdm::IsSshd(q)).unwrap();
        assert!(matches!(read_to_vdm(&mut &b[..]).unwrap(), ToVdm::IsSshd(a) if a == q));
        // Anything but a monitor id is refused.
        for bad in ["7955BC13189B466B", "7955bc13189b466", "../../etc/passw", "7955bc13189b466g"] {
            let mut b = Vec::new();
            header(&mut b, kind::MAIN_SCREEN, bad.len()).unwrap();
            b.extend_from_slice(bad.as_bytes());
            assert!(read_to_vdm(&mut &b[..]).is_err(), "{bad}");
        }
        // An action's words: nothing a shell or a path could take.
        for bad in
            [vec!["a b".to_string()], vec!["-rf".into()], vec!["x/y".into()], vec![String::new()], vec!["w".into(); 9]]
        {
            let mut b = Vec::new();
            send_to_vdm(&mut b, &ToVdm::Act(bad.clone())).unwrap();
            assert!(read_to_vdm(&mut Cursor::new(b)).is_err(), "{bad:?}");
        }
        // A picture's path for the login screen gets through (Action::parse
        // checks it as a path); a path anywhere else does not.
        let path = "/usr/share/backgrounds/vergence-wallpapers-1/desert flash.webp".to_string();
        let mut b = Vec::new();
        send_to_vdm(&mut b, &ToVdm::Act(vec!["login-wallpaper.set".into(), path.clone()])).unwrap();
        assert!(matches!(read_to_vdm(&mut Cursor::new(b)).unwrap(), ToVdm::Act(w) if w[1] == path));
        // A VPN's settings file the same, as the settings app sends it, and on
        // to the action it asks for.
        let conf = "/home/someone/Downloads/Lab WG (home).conf".to_string();
        let mut b = Vec::new();
        send_to_vdm(&mut b, &ToVdm::Act(vec!["vpn.add".into(), conf.clone()])).unwrap();
        let ToVdm::Act(words) = read_to_vdm(&mut Cursor::new(b)).unwrap() else { panic!("not an action") };
        assert_eq!(
            crate::elevate::Action::parse(&words),
            Ok(crate::elevate::Action::VpnAdd { path: conf.clone(), read: None })
        );
        let mut b = Vec::new();
        send_to_vdm(&mut b, &ToVdm::Act(vec!["vpn.remove".into(), "Lab-WG".into()])).unwrap();
        assert!(matches!(read_to_vdm(&mut Cursor::new(b)).unwrap(), ToVdm::Act(w) if w[1] == "Lab-WG"));
        // A drive's new name, as people write one; nothing else in the request.
        for name in ["MY PHOTOS", "Été 日本", "", "-x"] {
            let words: Vec<String> =
                ["disks.erase", "sdb", "41", "32010928128", "exfat", name].map(String::from).into();
            let mut b = Vec::new();
            send_to_vdm(&mut b, &ToVdm::Act(words.clone())).unwrap();
            let ToVdm::Act(read) = read_to_vdm(&mut Cursor::new(b)).unwrap() else { panic!("not an action") };
            assert_eq!(read, words);
            assert!(crate::elevate::Action::parse(&read).is_ok(), "{name}");
        }
        // An install's: a plan's lines, the person's name among them; the
        // names of actions stay as they are, and no line is broken in two.
        let act = |words: &[&str]| {
            let mut b = Vec::new();
            send_to_vdm(&mut b, &ToVdm::Act(words.iter().map(|w| w.to_string()).collect())).unwrap();
            read_to_vdm(&mut Cursor::new(b)).is_ok()
        };
        assert!(act(&["system.install", "disk=vdb", "name=Élodie d'Été", "keyboard=us dvorak"]));
        assert!(!act(&["system.install", "name=a\nb"]) && !act(&["system.other", "name=A B"]));
        assert!(!act(&["system.install", &"x".repeat(1100)]) && !act(&["system.install"; 17]));
        // An image's: as long as a file's name can be.
        let long = "é".repeat(127);
        let words: Vec<String> =
            ["disks.write", "sdb", "41", "32010928128", "1200000000", &long].map(String::from).into();
        let mut b = Vec::new();
        send_to_vdm(&mut b, &ToVdm::Act(words.clone())).unwrap();
        assert!(matches!(read_to_vdm(&mut Cursor::new(b)).unwrap(), ToVdm::Act(w) if w == words));
        for m in [FromVdm::HandOver, FromVdm::Progress { step: crate::disks::Step::Checking, done: 1 << 40 }] {
            let mut b = Vec::new();
            send_from_vdm(&mut b, &m).unwrap();
            assert_eq!(read_from_vdm(&mut Cursor::new(b)).unwrap(), m);
        }
        let mut b = Vec::new();
        send_to_vdm(&mut b, &ToVdm::Cancel).unwrap();
        assert_eq!(b, CANCEL);
        for bad in [
            ["disks.erase", "s db", "41", "32010928128", "exfat", "A"],
            ["disks.erase", "sdb", "41", "32010928128", "", "A"],
            ["disks.erase", "sdb", "41", "32010928128", "exfat", "a\nb"],
            ["disks.other", "sdb", "41", "32010928128", "exfat", "A B"],
            ["disks.write", "sdb", "41", "32010928128", "9 9", "a.iso"],
            ["disks.write", "sdb", "41", "32010928128", "99", "a\nb.iso"],
        ] {
            let mut b = Vec::new();
            send_to_vdm(&mut b, &ToVdm::Act(bad.map(String::from).into())).unwrap();
            assert!(read_to_vdm(&mut Cursor::new(b)).is_err(), "{bad:?}");
        }
        for bad in [
            vec!["autologin.on".to_string(), path.clone()],
            vec!["login-wallpaper.set".into(), "rel/a.png".into()],
            vec!["vpn.add".into(), "Lab WG.conf".into()],
            vec!["vpn.remove".into(), conf.clone()],
            vec!["vpn.add".into(), conf.clone(), "extra".into()],
        ] {
            let mut b = Vec::new();
            send_to_vdm(&mut b, &ToVdm::Act(bad.clone())).unwrap();
            assert!(read_to_vdm(&mut Cursor::new(b)).is_err(), "{bad:?}");
        }
        // A name that could be read as an option, or with other bytes, is refused.
        for bad in ["-root", "a b", "x\n", ""] {
            let mut b = Vec::new();
            send_to_vdm(&mut b, &ToVdm::Login { user: bad.into(), session: 0 }).unwrap();
            assert!(read_to_vdm(&mut Cursor::new(b)).is_err(), "{bad:?}");
        }
    }

    /// A request cut short is never said to be one vdm does not know: any
    /// program of the person's can stop their server halfway through asking.
    #[test]
    fn a_request_cut_short_is_not_an_unknown_one() {
        let mut b = Vec::new();
        send_to_vdm(&mut b, &ToVdm::Hello { version: VERSION, service: Service::Elevate }).unwrap();
        let hello = b.len();
        send_to_vdm(&mut b, &ToVdm::Decline(9)).unwrap();
        assert!(matches!(read_request(&mut &b[..]), Ok(ToVdm::Decline(9))));
        for n in 0..b.len() {
            assert_eq!(read_request(&mut &b[..n]).err(), Some(CUT_SHORT), "{n} bytes");
        }
        b[hello + 2] = 200; // a kind no vdm knows
        assert_eq!(read_request(&mut &b[..]).err(), Some(NOT_READ));
        // The same over a socket whose other end says nothing.
        let (vdm, _silent) = std::os::unix::net::UnixStream::pair().unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_millis(50);
        assert_eq!(read_request(&mut crate::sys::Deadline { stream: &vdm, until }).err(), Some(CUT_SHORT));
    }

    #[test]
    fn text_is_cleaned() {
        assert_eq!(clean("a\x1b[2Jb\n"), "a [2Jb ");
        assert_eq!(clean(&"é".repeat(400)).len(), MAX_TEXT, "cut at a character");
    }

    #[test]
    fn bad_frames_are_refused() {
        // Length 0, longer than allowed, an unknown kind, a short Done, an answer too long.
        for bytes in
            [vec![0, 0, 1], vec![0x10, 0, 1], vec![0, 1, 99], vec![0, 2, kind::DONE, 1], vec![0x07, 0xff, kind::ANSWER]]
        {
            assert!(read_from_vdm(&mut Cursor::new(bytes.clone())).is_err());
            assert!(read_to_vdm(&mut Cursor::new(bytes)).is_err());
        }
    }

    /// Random bytes never panic either reader (threat model T13).
    #[test]
    fn fuzz_the_readers() {
        let iters: usize = std::env::var("FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for _ in 0..iters {
            let len = (next() % 64) as usize;
            let mut b: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            if b.len() >= 2 && next() % 2 == 0 {
                // A plausible length now and then, so bodies get read too.
                let n = (b.len() - 2) as u16;
                b[0] = (n >> 8) as u8;
                b[1] = n as u8;
            }
            let _ = read_from_vdm(&mut Cursor::new(b.clone()));
            let _ = read_to_vdm(&mut Cursor::new(b));
        }
    }
}
