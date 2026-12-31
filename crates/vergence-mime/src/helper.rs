//! Messages read apart, in a confined helper process, never in the program
//! that keeps or shows them (whitepaper §6.10; APP-16).
//!
//! The helper, `vergence-mime` (libexec, [`helper_main`]), confines itself
//! before it reads a byte of any message (`vergence_decode::confine`: no
//! file system, no network, no new descriptor, limits on time and memory),
//! then answers requests on its standard input until that closes: a message
//! read ([`Reader::read`]), or a part's contents decoded
//! ([`Reader::contents`], [`Reader::text`]). It holds nothing between
//! requests but its own memory, so one message cannot learn of another
//! except by taking the helper over, and for that the helper is replaced
//! after [`Reader::EACH`] requests and after anything that goes wrong.
//!
//! A program asks through a [`Reader`], which starts the helper when it is
//! first needed, gives each request [`TIMEOUT`], and checks every answer
//! (wire.rs). A crash, a hang or an answer that does not hold is an error
//! for that one message; the next request gets a new helper.
//!
//! Rule: a program that handles mail calls [`Reader`], never [`crate::parse`].

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::part::Part;
use crate::{Limits, Message, wire};

/// What a request may take. A message of the largest size reads in well
/// under a second; past this the helper is hung, or held by a message made
/// to hold it.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// The helper's processor time in all, seconds: beyond any honest use
/// between two replacements.
const CPU_SECONDS: u64 = 600;

#[derive(Debug)]
pub enum Error {
    /// The helper is not installed.
    NoHelper,
    /// It could not be started, or the pipe to it failed.
    Io(std::io::Error),
    /// The message is larger than [`wire::MOST_MESSAGE`]: not read into.
    TooLarge,
    /// The helper took too long and was stopped.
    TimedOut,
    /// The helper ended without an answer (crashed, or killed by its limits).
    Crashed,
    /// The helper's answer did not hold.
    Refused(wire::Bad),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoHelper => write!(f, "the mail reader's helper is not installed"),
            Error::Io(e) => write!(f, "the mail reader's helper could not be used: {e}"),
            Error::TooLarge => write!(f, "the message is too large to read into"),
            Error::TimedOut => write!(f, "reading the message took too long"),
            Error::Crashed => write!(f, "the message could not be read"),
            Error::Refused(b) => write!(f, "the message could not be read ({})", b.0),
        }
    }
}

impl std::error::Error for Error {}

/// The helper, installed beside the program's helpers: next to the program
/// (a build directory), `../libexec/vergence/`, or `/usr/local/libexec/vergence/`.
pub fn helper() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("VERGENCE_MIME_HELPER").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("vergence-mime"),
        dir.parent()?.join("vergence-mime"),
        dir.parent()?.join("libexec/vergence/vergence-mime"),
        PathBuf::from("/usr/local/libexec/vergence/vergence-mime"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// A running helper and its watchman.
struct Running {
    child: Arc<Mutex<Child>>,
    to: ChildStdin,
    from: ChildStdout,
    /// One word per request: when it began (true) and when it ended (false).
    watch: Sender<bool>,
    killed: Arc<Mutex<bool>>,
    asked: usize,
}

impl Running {
    fn start(helper: &PathBuf, timeout: Duration) -> Result<Running, Error> {
        let mut child = Command::new(helper)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(Error::Io)?;
        let (to, from) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"));
        let child = Arc::new(Mutex::new(child));
        let killed = Arc::new(Mutex::new(false));
        let (watch, begun) = channel::<bool>();
        let (c, k) = (child.clone(), killed.clone());
        // The watchman sleeps until a request begins, then until it ends or
        // its time is up: nothing wakes while nothing is asked.
        std::thread::spawn(move || {
            while let Ok(true) = begun.recv() {
                match begun.recv_timeout(timeout) {
                    Ok(false) => {}
                    Ok(true) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        *k.lock().unwrap_or_else(|e| e.into_inner()) = true;
                        // Not yet waited for (that is done under this lock,
                        // at the end), so the process is still this one.
                        let _ = c.lock().unwrap_or_else(|e| e.into_inner()).kill();
                        return;
                    }
                }
            }
        });
        Ok(Running { child, to, from, watch, killed, asked: 0 })
    }

    /// One request sent and its answer's bytes, at most `most`.
    fn ask(&mut self, head: &[u8], bytes: &[u8], most: usize) -> Result<Vec<u8>, Error> {
        self.asked += 1;
        let _ = self.watch.send(true);
        let answer: std::io::Result<Option<Vec<u8>>> = (|| {
            self.to.write_all(head)?;
            self.to.write_all(&(bytes.len() as u32).to_le_bytes())?;
            self.to.write_all(bytes)?;
            self.to.flush()?;
            let mut len = [0u8; 4];
            self.from.read_exact(&mut len)?;
            let len = u32::from_le_bytes(len) as usize;
            if len > most {
                return Ok(None);
            }
            let mut answer = vec![0u8; len];
            self.from.read_exact(&mut answer)?;
            Ok(Some(answer))
        })();
        let _ = self.watch.send(false);
        match answer {
            Ok(Some(a)) => Ok(a),
            Ok(None) => Err(Error::Refused(wire::Bad("an answer longer than any may be"))),
            Err(_) if *self.killed.lock().unwrap_or_else(|e| e.into_inner()) => Err(Error::TimedOut),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::BrokenPipe) => {
                Err(Error::Crashed)
            }
            Err(e) => Err(Error::Io(e)),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A message as the helper read it, and the start of its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub message: Message,
    pub preview: String,
}

/// The way to the helper for one thread of a program.
pub struct Reader {
    helper: PathBuf,
    running: Option<Running>,
    each: usize,
    timeout: Duration,
}

impl Reader {
    /// Requests one helper answers before it is replaced. A helper that a
    /// message took over could answer falsely for the messages after it, so
    /// many to one helper is for filling a store; a message a person opens
    /// is better given a helper of its own ([`Reader::replaced_after`] 1).
    pub const EACH: usize = 500;

    /// With the installed helper.
    pub fn new() -> Result<Reader, Error> {
        helper().map(Reader::with).ok_or(Error::NoHelper)
    }

    pub fn with(helper: PathBuf) -> Reader {
        Reader { helper, running: None, each: Reader::EACH, timeout: TIMEOUT }
    }

    /// `each` requests to a helper before it is replaced: 1 gives every
    /// message a helper of its own.
    pub fn replaced_after(mut self, each: usize) -> Reader {
        self.each = each.max(1);
        self
    }

    /// Another time for a request than [`TIMEOUT`].
    pub fn given(mut self, timeout: Duration) -> Reader {
        self.timeout = timeout;
        self
    }

    fn ask(&mut self, head: &[u8], bytes: &[u8], most: usize) -> Result<Vec<u8>, Error> {
        if bytes.len() > wire::MOST_MESSAGE {
            return Err(Error::TooLarge);
        }
        if self.running.as_ref().is_some_and(|r| r.asked >= self.each) {
            self.running = None;
        }
        let running = match &mut self.running {
            Some(r) => r,
            none => none.insert(Running::start(&self.helper, self.timeout)?),
        };
        let answer = running.ask(head, bytes, most);
        // Its time may run out just as its answer arrives: the answer is
        // good, and the helper is dead for the next message.
        let killed = *running.killed.lock().unwrap_or_else(|e| e.into_inner());
        if answer.is_err() || killed {
            // Whatever it was, the next message gets a helper that never
            // saw this one.
            self.running = None;
        }
        answer
    }

    /// Reads a message, with the start of its text for a list (at most
    /// `preview` characters). An error is this message's alone.
    pub fn read(&mut self, raw: &[u8], preview: usize) -> Result<Reading, Error> {
        let preview = preview.min(2000);
        let mut head = vec![wire::READ];
        head.extend_from_slice(&(preview as u32).to_le_bytes());
        let answer = self.ask(&head, raw, wire::MOST_ANSWER)?;
        match wire::message(&answer, raw.len(), &Limits::MAIL, preview) {
            Ok((message, preview)) => Ok(Reading { message, preview }),
            Err(bad) => {
                self.running = None;
                Err(Error::Refused(bad))
            }
        }
    }

    fn decode(&mut self, raw: &[u8], part: &Part, text: bool, most: usize) -> Result<Vec<u8>, Error> {
        let most = most.min(wire::MOST_MESSAGE);
        let set = part.charset.as_deref().unwrap_or_default();
        let mut head = vec![wire::CONTENTS, wire::encoding_byte(part.encoding), text as u8, set.len().min(40) as u8];
        head.extend_from_slice(&set.as_bytes()[..set.len().min(40)]);
        head.extend_from_slice(&(most as u32).to_le_bytes());
        // Text grows by its character set at most threefold.
        let limit = if text { most.saturating_mul(3) } else { most };
        let answer = self.ask(&head, &raw[crate::within(&part.body, raw.len())], limit);
        if matches!(answer, Err(Error::Refused(_))) {
            self.running = None;
        }
        answer
    }

    /// A part's contents with the transfer encoding undone, at most `most`
    /// bytes: what is saved as a file, or handed to whatever shows it (which
    /// confines its own reading of them).
    pub fn contents(&mut self, raw: &[u8], part: &Part, most: usize) -> Result<Vec<u8>, Error> {
        self.decode(raw, part, false, most)
    }

    /// A text part's contents as text, from at most `most` bytes of them.
    pub fn text(&mut self, raw: &[u8], part: &Part, most: usize) -> Result<String, Error> {
        let bytes = self.decode(raw, part, true, most)?;
        String::from_utf8(bytes).map_err(|_| {
            self.running = None;
            Error::Refused(wire::Bad("a text that is not UTF-8"))
        })
    }
}

// ---- the helper itself ----

fn read_u32(from: &mut impl Read) -> Option<usize> {
    let mut b = [0u8; 4];
    from.read_exact(&mut b).ok()?;
    Some(u32::from_le_bytes(b) as usize)
}

fn read_bytes(from: &mut impl Read, most: usize) -> Option<Vec<u8>> {
    let n = read_u32(from)?;
    if n > most {
        return None;
    }
    let mut bytes = vec![0u8; n];
    from.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// One request answered. None: the pipe closed, or said what no asker says.
fn answer(from: &mut impl Read) -> Option<Vec<u8>> {
    let mut kind = [0u8; 1];
    from.read_exact(&mut kind).ok()?;
    match kind[0] {
        wire::READ => {
            let preview = read_u32(from)?.min(2000);
            let raw = read_bytes(from, wire::MOST_MESSAGE)?;
            let m = crate::parse(&raw, &Limits::MAIL);
            let text = m.preview(&raw, preview);
            Some(wire::written(&m, &text))
        }
        wire::CONTENTS => {
            let mut head = [0u8; 3];
            from.read_exact(&mut head).ok()?;
            let encoding = wire::encoding_from(head[0])?;
            let mut set = vec![0u8; head[2].min(40) as usize];
            from.read_exact(&mut set).ok()?;
            let most = read_u32(from)?.min(wire::MOST_MESSAGE);
            let body = read_bytes(from, wire::MOST_MESSAGE)?;
            let part = Part {
                kind: "text".into(),
                sub: "plain".into(),
                charset: String::from_utf8(set).ok().filter(|s| !s.is_empty()),
                name: None,
                disposition: crate::Disposition::Unsaid,
                content_id: None,
                encoding,
                body: 0..body.len(),
                children: Vec::new(),
            };
            Some(match head[1] {
                0 => part.decoded(&body, most),
                _ => part.text(&body, most).unwrap_or_default().into_bytes(),
            })
        }
        _ => None,
    }
}

pub fn helper_main() -> ExitCode {
    if let Some(a) = std::env::args().nth(1) {
        if a == "--check-confined" {
            vergence_decode::confine(10);
            return match std::fs::File::open("/") {
                Ok(_) => {
                    eprintln!("vergence-mime: NOT confined: a file could be opened");
                    ExitCode::SUCCESS
                }
                Err(_) => ExitCode::from(4),
            };
        }
        eprintln!("vergence-mime: unknown argument {a:?}");
        return ExitCode::from(2);
    }
    vergence_decode::confine(CPU_SECONDS);
    let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
    let (mut from, mut to) = (stdin.lock(), stdout.lock());
    while let Some(a) = answer(&mut from) {
        let sent =
            to.write_all(&(a.len() as u32).to_le_bytes()).and_then(|_| to.write_all(&a)).and_then(|_| to.flush());
        if sent.is_err() {
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}
