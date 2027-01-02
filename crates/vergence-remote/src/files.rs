//! Copied files on their way between two computers: a stream beside the
//! picture's, on an SSH connection of its own (`ssh HOST vergence-remote
//! --files`), which the viewer starts when somebody pastes and which ends with
//! the copy. On the picture's it would share the line for as long as it takes.
//!
//! What goes is what the program that copied writes (vergence-archive's
//! stream of entries), passed on unread: the program that pastes checks it, as
//! it would an archive from anywhere. Who may have it was settled on the
//! picture's connection, where a paste is asked for with a ticket
//! ([`crate::clip::Msg::AskFiles`]); here the ticket is shown.
//!
//! Each side begins with the 4 bytes `VRMF` and the version (u32, big-endian),
//! then messages as the picture's: a type byte, a length (u32, big-endian),
//! that many bytes. The pieces on their way are counted as the clipboard's
//! are, fewer as soon as a line forms: the picture waits in the same line,
//! though on another connection.
//!
//! A side with nothing to send says so now and then ([`Msg::Still`]), and one
//! that hears nothing at all gives up ([`Patient`]): a computer that is gone
//! closes no connection, and TCP waits many minutes for it.
//!
//! Everything from the other side is untrusted, as in proto.rs.

use std::io::{self, BufReader, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::clip::{Flow, POLLIN, STEP, ready};
use crate::proto::Error;

pub const MAGIC: &[u8; 4] = b"VRMF";
pub const VERSION: u32 = 1;
/// The most bytes in one piece, and in any message.
pub const PIECE: usize = 32 << 10;
/// How often a side says that it is still there, and how long one that hears
/// nothing waits: a few of those lost, or late behind a full line.
const STILL: Duration = Duration::from_secs(15);
const GONE: Duration = Duration::from_secs(60);
/// The most pieces on their way: 4 MiB, a fast link's worth at 30 ms.
const MOST_AHEAD: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// The viewer, first: what was asked for with this ticket. `gives`: the
    /// files go from the viewer to the host.
    Open { ticket: u64, gives: bool },
    /// The host's answer, or Bye: they may go now.
    Go,
    /// From the side that gives: the next 1 to [`PIECE`] bytes.
    Piece(Vec<u8>),
    /// From the other: one more piece was passed on.
    Heard,
    /// From the side that gives: that was all of it. From the other, in
    /// answer: all of it was passed on.
    End,
    /// Over before the end, and why.
    Bye { reason: String },
    /// Still there, with nothing to send.
    Still,
}

pub fn write_opening(w: &mut impl Write) -> io::Result<()> {
    w.write_all(MAGIC)?;
    w.write_all(&VERSION.to_be_bytes())?;
    w.flush()
}

pub fn read_opening(r: &mut impl Read) -> Result<(), Error> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    if &b[..4] != MAGIC {
        return Err(Error::Bad("not Vergence Remote's files"));
    }
    match u32::from_be_bytes([b[4], b[5], b[6], b[7]]) {
        VERSION => Ok(()),
        _ => Err(Error::Bad("another version of the files' stream")),
    }
}

impl Msg {
    /// One write for the whole message: each goes out at once, unbuffered.
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        let open;
        let (kind, body): (u8, &[u8]) = match self {
            Msg::Open { ticket, gives } => {
                let mut b = [0u8; 9];
                b[..8].copy_from_slice(&ticket.to_be_bytes());
                b[8] = *gives as u8;
                open = b;
                (1, &open)
            }
            Msg::Go => (2, &[]),
            Msg::Piece(data) => (3, data),
            Msg::Heard => (4, &[]),
            Msg::End => (5, &[]),
            Msg::Bye { reason } => (6, &reason.as_bytes()[..reason.len().min(PIECE)]),
            Msg::Still => (7, &[]),
        };
        let mut b = Vec::with_capacity(5 + body.len());
        b.push(kind);
        b.extend((body.len() as u32).to_be_bytes());
        b.extend(body);
        w.write_all(&b)?;
        w.flush()
    }

    pub fn read(r: &mut impl Read) -> Result<Msg, Error> {
        let mut head = [0u8; 5];
        r.read_exact(&mut head)?;
        let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if len > PIECE {
            return Err(Error::Bad("a message too long"));
        }
        let mut body = vec![0; len];
        r.read_exact(&mut body)?;
        match (head[0], len) {
            (1, 9) => {
                let ticket = body[..8].iter().fold(0, |t, b| t << 8 | *b as u64);
                Ok(Msg::Open { ticket, gives: body[8] != 0 })
            }
            (2, 0) => Ok(Msg::Go),
            (3, 1..) => Ok(Msg::Piece(body)),
            (4, 0) => Ok(Msg::Heard),
            (5, 0) => Ok(Msg::End),
            (6, _) => Ok(Msg::Bye { reason: vergence_types::plain(&String::from_utf8_lossy(&body), 200) }),
            (7, 0) => Ok(Msg::Still),
            _ => Err(Error::Bad("an unknown message, or one of the wrong length")),
        }
    }
}

const BROKE: &str = "the other side broke the protocol";

/// The other side's stream, whose reads fail once nothing at all has come for
/// [`GONE`].
pub struct Patient(std::fs::File, Duration);

impl Patient {
    pub fn new(from: OwnedFd) -> Patient {
        Patient(from.into(), GONE)
    }
}

impl Read for Patient {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if !ready(self.0.as_raw_fd(), POLLIN, self.1) {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the other computer is gone"));
        }
        self.0.read(b)
    }
}

/// The way to the other side, on which it is told every [`STILL`] that this
/// one is there, until this is dropped.
pub struct Steady<W> {
    to: Arc<Mutex<W>>,
    /// Its thread ends with this.
    _going: std::sync::mpsc::Sender<()>,
}

impl<W: Write + Send + 'static> Steady<W> {
    pub fn new(w: W) -> Steady<W> {
        Steady::every(w, STILL)
    }

    fn every(w: W, often: Duration) -> Steady<W> {
        let (to, (going, over)) = (Arc::new(Mutex::new(w)), std::sync::mpsc::channel());
        let same = to.clone();
        std::thread::spawn(move || {
            while over.recv_timeout(often) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                if Msg::Still.write(&mut *same.lock().unwrap_or_else(|e| e.into_inner())).is_err() {
                    return;
                }
            }
        });
        Steady { to, _going: going }
    }
}

impl<W: Write> Write for Steady<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.to.lock().unwrap_or_else(|e| e.into_inner()).write(b)
    }

    /// A message whole, with no other in the middle of it.
    fn write_all(&mut self, b: &[u8]) -> io::Result<()> {
        self.to.lock().unwrap_or_else(|e| e.into_inner()).write_all(b)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.lock().unwrap_or_else(|e| e.into_inner()).flush()
    }
}

/// All a program writes to `pipe`, sent as fast as the other side hears it:
/// `sent` counts it. Ok once the other side has passed on all of it. (The
/// thread that listens to `r` ends with the connection.)
pub fn give(
    pipe: OwnedFd,
    mut r: impl Read + Send + 'static,
    w: &mut impl Write,
    sent: &AtomicU64,
) -> Result<(), String> {
    type Going = (Flow, Option<Result<(), String>>);
    let going: Arc<(Mutex<Going>, Condvar)> = Arc::new((Mutex::new((Flow::new(MOST_AHEAD), None)), Condvar::new()));
    let hears = going.clone();
    std::thread::spawn(move || {
        loop {
            let over = match Msg::read(&mut r) {
                Ok(Msg::Still) => continue,
                Ok(Msg::Heard) => None,
                Ok(Msg::End) => Some(Ok(())),
                Ok(Msg::Bye { reason }) => Some(Err(reason)),
                Ok(_) => Some(Err(BROKE.into())),
                Err(e) => Some(Err(e.to_string())),
            };
            let mut g = hears.0.lock().unwrap_or_else(|e| e.into_inner());
            if let (None, Some(at)) = (&over, g.0.ahead.pop_front()) {
                g.0.heard(at.elapsed());
            }
            g.1 = over;
            hears.1.notify_all();
            if g.1.is_some() {
                return;
            }
        }
    });
    let (going, more) = &*going;
    let lock = || going.lock().unwrap_or_else(|e| e.into_inner());
    // Over before we said that it is: whatever the other side calls it.
    let early = |g: &mut MutexGuard<Going>| g.1.take().map(|r| r.err().unwrap_or_else(|| BROKE.into()));
    let mut from = std::fs::File::from(pipe);
    let mut piece = vec![0u8; PIECE];
    loop {
        if let Some(why) = early(&mut lock()) {
            return Err(why);
        }
        if !ready(from.as_raw_fd(), POLLIN, STEP) {
            continue;
        }
        let n = match from.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = Msg::Bye { reason: e.to_string() }.write(w);
                return Err(e.to_string());
            }
        };
        let mut g = lock();
        loop {
            if let Some(why) = early(&mut g) {
                return Err(why);
            }
            if g.0.ahead.len() < g.0.room {
                break;
            }
            g = more.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        g.0.ahead.push_back(Instant::now());
        drop(g);
        Msg::Piece(piece[..n].to_vec()).write(w).map_err(|_| "the connection closed")?;
        sent.fetch_add(n as u64, Ordering::Relaxed);
    }
    Msg::End.write(w).map_err(|_| "the connection closed")?;
    let mut g = lock();
    loop {
        if let Some(over) = g.1.take() {
            return over;
        }
        g = more.wait(g).unwrap_or_else(|e| e.into_inner());
    }
}

/// What comes, written to the program that pastes through `pipe`; `came`
/// counts it. Cut short, the pipe closes all the same: what goes through it
/// says itself where it ends.
pub fn take(pipe: OwnedFd, r: &mut impl Read, w: &mut impl Write, came: &AtomicU64) -> Result<(), String> {
    fn stopped(w: &mut impl Write) -> Result<(), String> {
        let reason = "it was stopped where it was pasted".to_string();
        let _ = Msg::Bye { reason: reason.clone() }.write(w);
        Err(reason)
    }
    let mut to = std::fs::File::from(pipe);
    loop {
        match Msg::read(r).map_err(|e| e.to_string())? {
            Msg::Piece(data) => {
                if to.write_all(&data).is_err() {
                    return stopped(w);
                }
                came.fetch_add(data.len() as u64, Ordering::Relaxed);
                Msg::Heard.write(w).map_err(|_| "the connection closed")?;
            }
            Msg::End => {
                drop(to);
                return Msg::End.write(w).map_err(|_| "the connection closed".into());
            }
            // Nothing to write that would show it: asked of the pipe instead
            // (with no event named, only that its reader is gone is one).
            Msg::Still => {
                if ready(to.as_raw_fd(), 0, Duration::ZERO) {
                    return stopped(w);
                }
            }
            Msg::Bye { reason } => return Err(reason),
            _ => return Err(BROKE.into()),
        }
    }
}

/// The viewer's side of one copy: the connection, and how far it is.
pub struct Carry {
    /// Bytes gone or come, of the stream.
    pub bytes: Arc<AtomicU64>,
    /// The files go from here to the host.
    pub gives: bool,
    child: Arc<Mutex<Slot>>,
}

#[derive(Default)]
struct Slot {
    child: Option<Child>,
    over: bool,
    /// All of it arrived.
    whole: bool,
}

impl Carry {
    /// `command` ([`command_for`]) run, and what was asked for with `ticket`
    /// carried from `pipe` or to it. `ended` is told how it went, on
    /// another thread, once.
    pub fn start(
        command: &[String],
        ticket: u64,
        pipe: OwnedFd,
        gives: bool,
        ended: impl FnOnce(Result<(), String>) + Send + 'static,
    ) -> Carry {
        let c = Carry { bytes: Arc::default(), gives, child: Arc::default() };
        let (command, bytes, slot) = (command.to_vec(), c.bytes.clone(), c.child.clone());
        std::thread::spawn(move || {
            let r = carry(&command, ticket, pipe, gives, &bytes, &slot);
            slot.lock().unwrap_or_else(|e| e.into_inner()).whole = r.is_ok();
            stop(&slot);
            ended(r);
        });
        c
    }

    pub fn over(&self) -> bool {
        self.child.lock().unwrap_or_else(|e| e.into_inner()).over
    }

    /// Whether all of it arrived, once it is over.
    pub fn whole(&self) -> bool {
        self.child.lock().unwrap_or_else(|e| e.into_inner()).whole
    }

    /// Ends it here and now; the program at each end finds it cut short.
    pub fn stop(&self) {
        stop(&self.child);
    }
}

impl Drop for Carry {
    fn drop(&mut self) {
        self.stop();
    }
}

fn stop(slot: &Mutex<Slot>) {
    let child = {
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        s.over = true;
        s.child.take()
    };
    crate::ear::end(child);
}

fn carry(
    command: &[String],
    ticket: u64,
    pipe: OwnedFd,
    gives: bool,
    bytes: &AtomicU64,
    slot: &Mutex<Slot>,
) -> Result<(), String> {
    let (prog, args) = command.split_first().ok_or("no command")?;
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    let (Some(mut w), Some(r)) = (child.stdin.take(), child.stdout.take()) else { return Err("no pipes".into()) };
    {
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        let stopped = s.over;
        s.child = Some(child);
        if stopped {
            return Err("stopped".into());
        }
    }
    let mut r = BufReader::with_capacity(4 * PIECE, r);
    write_opening(&mut w).map_err(Error::Io).and_then(|()| read_opening(&mut r)).map_err(|e| e.to_string())?;
    Msg::Open { ticket, gives }.write(&mut w).map_err(|_| "the connection closed")?;
    match Msg::read(&mut r).map_err(|e| e.to_string())? {
        Msg::Go => {}
        Msg::Bye { reason } => return Err(reason),
        _ => return Err(BROKE.into()),
    }
    let mut w = Steady::new(w);
    if gives { give(pipe, r, &mut w, bytes) } else { take(pipe, &mut r, &mut w, bytes) }
}

/// The command for files to and from the host that `command` reaches for its
/// picture; None if it is not a `vergence-remote`'s.
pub fn command_for(command: &[String]) -> Option<Vec<String>> {
    crate::ear::beside(command, "--files")
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_protocol::sock::pipe;

    fn bytes(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    #[test]
    fn what_goes_in_comes_out_and_both_ends_know_it() {
        for n in [0, 1, PIECE, PIECE * 3 + 1, 9 << 20] {
            let data = bytes(n);
            let ((copy_r, copy_w), (paste_r, paste_w)) = (pipe().unwrap(), pipe().unwrap());
            let ((down_r, down_w), (up_r, up_w)) = (pipe().unwrap(), pipe().unwrap());
            let copied = data.clone();
            std::thread::spawn(move || std::fs::File::from(copy_w).write_all(&copied));
            let pasted = std::thread::spawn(move || {
                let mut out = Vec::new();
                std::fs::File::from(paste_r).read_to_end(&mut out).unwrap();
                out
            });
            let taker = std::thread::spawn(move || {
                let came = AtomicU64::new(0);
                let r = take(paste_w, &mut std::fs::File::from(down_r), &mut std::fs::File::from(up_w), &came);
                (r, came.into_inner())
            });
            let sent = AtomicU64::new(0);
            let r = give(copy_r, std::fs::File::from(up_r), &mut std::fs::File::from(down_w), &sent);
            assert_eq!((r, sent.into_inner()), (Ok(()), n as u64));
            assert_eq!(taker.join().unwrap(), (Ok(()), n as u64));
            assert!(pasted.join().unwrap() == data, "{n} bytes");
        }
    }

    #[test]
    fn a_side_that_is_gone_is_given_up_and_a_quiet_one_is_not() {
        let quick = Duration::from_millis(400);
        // Quiet, but there: nothing to send for longer than that.
        let ((paste_r, paste_w), (down_r, down_w)) = (pipe().unwrap(), pipe().unwrap());
        let there = Steady::every(std::fs::File::from(down_w), quick / 8);
        let taker = std::thread::spawn(move || {
            let mut r = Patient(down_r.into(), quick);
            let begun = Instant::now();
            (take(paste_w, &mut r, &mut Vec::new(), &AtomicU64::new(0)), begun.elapsed())
        });
        std::thread::sleep(quick * 2);
        assert!(!taker.is_finished());
        // Stopped where it was pasted: known with nothing to write.
        drop(paste_r);
        let (r, _) = taker.join().unwrap();
        assert!(r.unwrap_err().contains("stopped"));
        drop(there);
        // Gone: nothing comes, and nothing says that it closed.
        let ((_paste_r, paste_w), (down_r, _down_w)) = (pipe().unwrap(), pipe().unwrap());
        let r = take(paste_w, &mut Patient(down_r.into(), quick), &mut Vec::new(), &AtomicU64::new(0));
        assert!(r.unwrap_err().contains("gone"));
        let ((copy_r, _copy_w), (up_r, _up_w)) = (pipe().unwrap(), pipe().unwrap());
        let r = give(copy_r, Patient(up_r.into(), quick), &mut Vec::new(), &AtomicU64::new(0));
        assert!(r.unwrap_err().contains("gone"));
    }

    #[test]
    fn a_paste_stopped_there_ends_it_here() {
        let ((copy_r, copy_w), (paste_r, paste_w)) = (pipe().unwrap(), pipe().unwrap());
        let ((down_r, down_w), (up_r, up_w)) = (pipe().unwrap(), pipe().unwrap());
        drop(paste_r);
        let writes = std::thread::spawn(move || std::fs::File::from(copy_w).write_all(&bytes(9 << 20)));
        std::thread::spawn(move || {
            let (mut r, mut w) = (std::fs::File::from(down_r), std::fs::File::from(up_w));
            take(paste_w, &mut r, &mut w, &AtomicU64::new(0))
        });
        let r = give(copy_r, std::fs::File::from(up_r), &mut std::fs::File::from(down_w), &AtomicU64::new(0));
        assert!(r.is_err());
        assert!(writes.join().unwrap().is_err(), "and the program that copied is let go");
    }

    #[test]
    fn a_side_that_never_hears_is_sent_no_more_than_may_be_on_its_way() {
        let (copy_r, copy_w) = pipe().unwrap();
        let ((down_r, down_w), (up_r, up_w)) = (pipe().unwrap(), pipe().unwrap());
        // Made before the other side begins to wait: in a debug build on a slow
        // machine this takes longer than it waits.
        let data = bytes(9 << 20);
        std::thread::spawn(move || std::fs::File::from(copy_w).write_all(&data));
        let reads = std::thread::spawn(move || {
            let mut r = std::fs::File::from(down_r);
            let mut n = 0;
            while ready(r.as_raw_fd(), POLLIN, STEP * 5) {
                n += matches!(Msg::read(&mut r), Ok(Msg::Piece(_))) as usize;
            }
            drop(up_w);
            n
        });
        let r = give(copy_r, std::fs::File::from(up_r), &mut std::fs::File::from(down_w), &AtomicU64::new(0));
        assert!(r.is_err());
        assert_eq!(reads.join().unwrap(), 2);
    }

    #[test]
    fn a_host_without_it_or_out_of_reach_is_the_end_of_it() {
        for old in ["printf 'VRMT\\000\\000\\000\\004'; sleep 5", "exit 255"] {
            let (paste_r, paste_w) = pipe().unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let c = Carry::start(&["sh".into(), "-c".into(), old.into()], 1, paste_w, false, move |r| {
                tx.send(r).unwrap();
            });
            assert!(rx.recv_timeout(std::time::Duration::from_secs(4)).unwrap().is_err());
            assert!(c.over());
            let mut out = Vec::new();
            std::fs::File::from(paste_r).read_to_end(&mut out).unwrap();
            assert!(out.is_empty());
        }
    }

    #[test]
    fn hostile_messages_are_refused() {
        for bad in [
            &[3u8, 0, 0, 0x80, 1][..],
            &[3, 0, 0, 0, 0],
            &[2, 0, 0, 0, 1, 0],
            &[1, 0, 0, 0, 2, 0, 0],
            &[9, 0, 0, 0, 0],
            &[7, 0, 0, 0, 1, 0],
        ] {
            assert!(matches!(Msg::read(&mut &bad[..]), Err(Error::Bad(_))), "{bad:?}");
        }
    }
}
