//! The shared clipboard (remote clipboard milestone 1): copied on one
//! computer, pasted on the other. The same on both sides, as each may be
//! where the copy was made.
//!
//! A copy sends only the news of itself ([`Msg::Offer`]: there is text, there
//! is a picture). The contents cross when a program on the other side pastes:
//! it is asked for ([`Msg::Ask`]) and comes in pieces, a few on their way at a
//! time, so that the picture they share the connection with goes on moving.
//! Contents are never written to a file or a log.
//!
//! Everything from the other side is untrusted: what is asked for is taken up
//! to its limit, from an answer to a question of ours, and nothing else.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::proto::{Error, Fields};

/// The most of the contents in one message.
pub const PIECE: usize = 32 << 10;
/// The most text, as the toolkit's own limit, and the largest picture.
pub const MAX_TEXT: usize = 16 << 20;
pub const MAX_PICTURE: usize = 64 << 20;
/// Pastes under way at a time, each way: past that one gets nothing.
const AT_ONCE: usize = 4;
/// The most pieces on their way at a time.
const MOST_AHEAD: usize = 32;
/// How long a program that was asked for what it copied may be silent.
const SILENT: Duration = Duration::from_secs(5);
/// How long a program that pastes may leave what came unread.
const UNREAD: Duration = Duration::from_secs(30);

/// What is shared: text, and pictures as PNG. Nothing else is passed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Text = 1,
    Picture = 2,
}

/// The names programs know text by, best first.
pub const TEXT_KINDS: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
pub const PICTURE_KIND: &str = "image/png";

impl What {
    pub fn of(kind: &str) -> Option<What> {
        if kind == PICTURE_KIND { Some(What::Picture) } else { TEXT_KINDS.contains(&kind).then_some(What::Text) }
    }

    pub fn limit(self) -> usize {
        match self {
            What::Text => MAX_TEXT,
            What::Picture => MAX_PICTURE,
        }
    }

    /// The best of `kinds` to ask a program for.
    pub fn best(self, kinds: &[String]) -> Option<&'static str> {
        let known: &'static [&'static str] = match self {
            What::Text => &TEXT_KINDS,
            What::Picture => &[PICTURE_KIND],
        };
        known.iter().find(|k| kinds.iter().any(|have| have == *k)).copied()
    }
}

/// The kinds a clipboard with these on it offers here.
pub fn kinds_of(text: bool, picture: bool) -> Vec<String> {
    let text = TEXT_KINDS.iter().filter(|_| text);
    text.copied().chain(picture.then_some(PICTURE_KIND)).map(String::from).collect()
}

/// How a paste ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Done = 0,
    TooLarge = 1,
    /// Not on the clipboard any more, or not to be had now.
    Gone = 2,
}

/// A clipboard message; the same both ways.
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// From the host, once, after Welcome: it shares its clipboard. From the
    /// viewer: whether it is to be shared, said again when that changes.
    /// Nothing else is sent before both have said so.
    Share {
        on: bool,
    },
    /// The clipboard changed there: what is on it now (neither: nothing).
    Offer {
        offer: u32,
        text: bool,
        picture: bool,
    },
    /// Someone pastes: the contents of offer `offer`, please, as `id`.
    Ask {
        id: u32,
        offer: u32,
        what: What,
    },
    /// The next of the contents asked for as `id`.
    Piece {
        id: u32,
        data: Vec<u8>,
    },
    /// One more piece of `id` was passed on.
    Heard {
        id: u32,
    },
    End {
        id: u32,
        why: Why,
    },
    /// Whoever asked for `id` no longer wants it.
    Stop {
        id: u32,
    },
}

impl Msg {
    pub(crate) fn put(&self, b: &mut Vec<u8>) {
        let (kind, id) = match self {
            Msg::Share { on } => return b.extend([1, *on as u8]),
            Msg::Offer { offer, .. } => (2, offer),
            Msg::Ask { id, .. } => (3, id),
            Msg::Piece { id, .. } => (4, id),
            Msg::Heard { id } => (5, id),
            Msg::End { id, .. } => (6, id),
            Msg::Stop { id } => (7, id),
        };
        b.push(kind);
        b.extend(id.to_be_bytes());
        match self {
            Msg::Offer { text, picture, .. } => b.extend([*text as u8, *picture as u8]),
            Msg::Ask { offer, what, .. } => {
                b.extend(offer.to_be_bytes());
                b.push(*what as u8);
            }
            Msg::Piece { data, .. } => b.extend(data),
            Msg::End { why, .. } => b.push(*why as u8),
            _ => {}
        }
    }

    pub(crate) fn get(f: &mut Fields) -> Result<Msg, Error> {
        let kind = f.u8()?;
        if kind == 1 {
            return Ok(Msg::Share { on: f.u8()? != 0 });
        }
        let id = f.u32()?;
        Ok(match kind {
            2 => Msg::Offer { offer: id, text: f.u8()? != 0, picture: f.u8()? != 0 },
            3 => {
                let offer = f.u32()?;
                let what = match f.u8()? {
                    1 => What::Text,
                    2 => What::Picture,
                    _ => return Err(Error::Bad("something unknown asked of the clipboard")),
                };
                Msg::Ask { id, offer, what }
            }
            4 => {
                let data = f.rest().to_vec();
                if data.is_empty() || data.len() > PIECE {
                    return Err(Error::Bad("a piece of the clipboard of the wrong size"));
                }
                Msg::Piece { id, data }
            }
            5 => Msg::Heard { id },
            6 => {
                let why = match f.u8()? {
                    0 => Why::Done,
                    1 => Why::TooLarge,
                    2 => Why::Gone,
                    _ => return Err(Error::Bad("a paste that ended for no known reason")),
                };
                Msg::End { id, why }
            }
            7 => Msg::Stop { id },
            _ => return Err(Error::Bad("an unknown clipboard message")),
        })
    }
}

/// How many pieces of one paste are on their way, and may be.
struct Flow {
    ahead: VecDeque<Instant>,
    room: usize,
    quickest: Duration,
    stopped: bool,
}

impl Flow {
    fn new() -> Flow {
        Flow { ahead: VecDeque::new(), room: 2, quickest: Duration::MAX, stopped: false }
    }

    /// A piece arrived after `took`: more at a time while that stays near the
    /// quickest seen, fewer once a line forms (which the picture waits in).
    fn heard(&mut self, took: Duration) {
        self.quickest = self.quickest.min(took);
        if took <= self.quickest * 2 + Duration::from_millis(5) {
            self.room = (self.room + 1).min(MOST_AHEAD);
        } else {
            self.room = (self.room / 2).max(1);
        }
    }
}

type Shared = Arc<(Mutex<Flow>, Condvar)>;

struct Taking {
    pieces: SyncSender<Vec<u8>>,
    what: What,
    came: usize,
}

/// One side's pastes under way: what it gives the other and takes from it.
pub struct Traffic {
    send: Arc<dyn Fn(Msg) + Send + Sync>,
    giving: HashMap<u32, Shared>,
    taking: HashMap<u32, Taking>,
    /// Held by each thread that writes a paste out, to count them.
    writers: Arc<()>,
    next: u32,
}

impl Traffic {
    pub fn new(send: impl Fn(Msg) + Send + Sync + 'static) -> Traffic {
        Traffic { send: Arc::new(send), giving: HashMap::new(), taking: HashMap::new(), writers: Arc::new(()), next: 0 }
    }

    pub fn say(&self, m: Msg) {
        (self.send)(m);
    }

    /// The other side asked for `what` as `id`: what a program here writes to
    /// `from` goes over. `ended` is told how it went, on another thread. All
    /// of it is read before any is sent: one too large is then not pasted at
    /// all, rather than cut short.
    pub fn give(&mut self, id: u32, what: What, from: OwnedFd, ended: impl FnOnce(Why) + Send + 'static) {
        self.giving.retain(|_, f| Arc::strong_count(f) > 1);
        if self.giving.len() >= AT_ONCE || self.giving.contains_key(&id) {
            return self.say(Msg::End { id, why: Why::Gone });
        }
        let flow: Shared = Arc::new((Mutex::new(Flow::new()), Condvar::new()));
        let (send, ours) = (self.send.clone(), flow.clone());
        let started = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
            let why = match read_all(from, what.limit()) {
                Ok(data) => match send_all(&*send, id, &data, &ours) {
                    true => Why::Done,
                    false => return,
                },
                Err(why) => why,
            };
            send(Msg::End { id, why });
            ended(why);
        });
        match started {
            Ok(_) => drop(self.giving.insert(id, flow)),
            Err(_) => self.say(Msg::End { id, why: Why::Gone }),
        }
    }

    /// A program here pastes the other side's offer `offer`: it is asked for,
    /// and written to `to` as it comes. Closed with nothing in it if there is
    /// nothing to be had.
    pub fn take(&mut self, offer: u32, what: What, to: OwnedFd) {
        if Arc::strong_count(&self.writers) > AT_ONCE {
            return;
        }
        self.next = self.next.wrapping_add(1);
        let id = self.next;
        // Room for all that may be on their way: more is not waited for.
        let (pieces, come) = mpsc::sync_channel::<Vec<u8>>(MOST_AHEAD + 1);
        let (send, one) = (self.send.clone(), self.writers.clone());
        let started = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
            let _one = one;
            let mut to = std::fs::File::from(to);
            for data in come {
                if write_out(&mut to, &data).is_err() {
                    return send(Msg::Stop { id });
                }
                send(Msg::Heard { id });
            }
        });
        if started.is_ok() {
            self.taking.insert(id, Taking { pieces, what, came: 0 });
            self.say(Msg::Ask { id, offer, what });
        }
    }

    /// A message about a paste under way. How one of ours ended, if it did.
    pub fn hear(&mut self, m: Msg) -> Option<Why> {
        match m {
            Msg::Piece { id, data } => {
                let t = self.taking.get_mut(&id)?;
                let first = t.came == 0;
                t.came += data.len();
                let fits = t.came <= t.what.limit();
                let png = t.what != What::Picture || !first || data.starts_with(b"\x89PNG\r\n\x1a\n");
                if !fits || !png || t.pieces.try_send(data).is_err() {
                    self.taking.remove(&id);
                    self.say(Msg::Stop { id });
                    return Some(if fits { Why::Gone } else { Why::TooLarge });
                }
                None
            }
            // What came is still written out; then its pipe closes.
            Msg::End { id, why } => self.taking.remove(&id).map(|_| why),
            Msg::Heard { id } => {
                let (flow, more) = &**self.giving.get(&id)?;
                let mut f = flow.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(at) = f.ahead.pop_front() {
                    f.heard(at.elapsed());
                }
                more.notify_all();
                None
            }
            Msg::Stop { id } => {
                if let Some(f) = self.giving.remove(&id) {
                    stop(&f);
                }
                None
            }
            Msg::Share { .. } | Msg::Offer { .. } | Msg::Ask { .. } => None,
        }
    }

    /// Everything under way ends: sharing was turned off.
    pub fn stop(&mut self) {
        for (id, _) in std::mem::take(&mut self.taking) {
            self.say(Msg::Stop { id });
        }
        for (id, f) in std::mem::take(&mut self.giving) {
            stop(&f);
            self.say(Msg::End { id, why: Why::Gone });
        }
    }
}

impl Drop for Traffic {
    fn drop(&mut self) {
        for f in self.giving.values() {
            stop(f);
        }
    }
}

fn stop((flow, more): &(Mutex<Flow>, Condvar)) {
    flow.lock().unwrap_or_else(|e| e.into_inner()).stopped = true;
    more.notify_all();
}

/// `data` in pieces, as fast as they are heard. False: stopped.
fn send_all(send: &(dyn Fn(Msg) + Send + Sync), id: u32, data: &[u8], (flow, more): &(Mutex<Flow>, Condvar)) -> bool {
    for piece in data.chunks(PIECE) {
        let mut f = flow.lock().unwrap_or_else(|e| e.into_inner());
        while f.ahead.len() >= f.room && !f.stopped {
            f = more.wait(f).unwrap_or_else(|e| e.into_inner());
        }
        if f.stopped {
            return false;
        }
        f.ahead.push_back(Instant::now());
        drop(f);
        send(Msg::Piece { id, data: piece.to_vec() });
    }
    true
}

/// All a program writes to `from`, up to `most`.
fn read_all(from: OwnedFd, most: usize) -> Result<Vec<u8>, Why> {
    let mut from = std::fs::File::from(from);
    let (mut data, mut piece) = (Vec::new(), vec![0u8; 64 << 10]);
    loop {
        if !ready(from.as_raw_fd(), POLLIN, SILENT) {
            return Err(Why::Gone);
        }
        match from.read(&mut piece) {
            Ok(0) => return Ok(data),
            Ok(n) if data.len() + n > most => return Err(Why::TooLarge),
            Ok(n) => data.extend_from_slice(&piece[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err(Why::Gone),
        }
    }
}

/// `data` to a program that may be slow to read it, or never read it. No more
/// at a time than a pipe that is ready takes without waiting (PIPE_BUF).
fn write_out(to: &mut std::fs::File, data: &[u8]) -> std::io::Result<()> {
    const AT_A_TIME: usize = 512;
    let whole = 4096.max(AT_A_TIME);
    for part in data.chunks(if cfg!(target_os = "linux") { whole } else { AT_A_TIME }) {
        if !ready(to.as_raw_fd(), POLLOUT, UNREAD) {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        to.write_all(part)?;
    }
    Ok(())
}

const POLLIN: i16 = 1;
const POLLOUT: i16 = 4;

#[repr(C)]
struct PollFd {
    fd: RawFd,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn poll(fds: *mut PollFd, n: std::ffi::c_ulong, ms: i32) -> i32;
}

/// Whether `fd` can be read or written without waiting, within `most`.
fn ready(fd: RawFd, events: i16, most: Duration) -> bool {
    let until = Instant::now() + most;
    loop {
        let left = until.saturating_duration_since(Instant::now()).as_millis() as i32;
        let mut p = PollFd { fd, events, revents: 0 };
        // SAFETY: one valid pollfd, for the call.
        match unsafe { poll(&mut p, 1, left) } {
            0 => return false,
            n if n > 0 => return true,
            _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipe() -> (OwnedFd, OwnedFd) {
        vergence_protocol::sock::pipe().unwrap()
    }

    /// Two sides, each with what the other said to it.
    struct Side {
        t: Traffic,
        said: mpsc::Receiver<Msg>,
    }

    fn side() -> Side {
        let (tx, said) = mpsc::channel();
        Side { t: Traffic::new(move |m| drop(tx.send(m))), said }
    }

    fn png(n: usize) -> Vec<u8> {
        b"\x89PNG\r\n\x1a\n".iter().copied().chain((0..n).map(|i| (i * 7 + i / 251) as u8)).collect()
    }

    /// `data` copied on one side and pasted on the other: what came out, how
    /// it ended, and the most pieces on their way at a time.
    fn across(what: What, data: Vec<u8>) -> (Vec<u8>, Why, usize) {
        let (mut giver, mut taker) = (side(), side());
        let (copy_r, copy_w) = pipe();
        let (paste_r, paste_w) = pipe();
        std::thread::spawn(move || {
            let _ = std::fs::File::from(copy_w).write_all(&data);
        });
        let read = std::thread::spawn(move || {
            let mut out = Vec::new();
            std::fs::File::from(paste_r).read_to_end(&mut out).unwrap();
            out
        });
        taker.t.take(9, what, paste_w);
        let Msg::Ask { id, offer: 9, .. } = taker.said.recv().unwrap() else { panic!("no question") };
        giver.t.give(id, what, copy_r, |_| {});
        let (mut ahead, mut most) = (0usize, 0);
        let why = loop {
            while let Ok(m) = taker.said.try_recv() {
                ahead -= matches!(m, Msg::Heard { .. }) as usize;
                giver.t.hear(m);
            }
            if let Ok(m) = giver.said.recv_timeout(Duration::from_millis(5)) {
                ahead += matches!(m, Msg::Piece { .. }) as usize;
                most = most.max(ahead);
                if let Some(why) = taker.t.hear(m) {
                    break why;
                }
            }
        };
        (read.join().unwrap(), why, most)
    }

    #[test]
    fn what_is_copied_is_pasted_byte_for_byte() {
        for n in [0, 1, PIECE - 8, PIECE, PIECE * 3 + 1, 5 << 20] {
            let data = png(n);
            let (out, why, most) = across(What::Picture, data.clone());
            assert_eq!(why, Why::Done);
            assert!(out == data, "{n} bytes");
            assert!(most <= MOST_AHEAD);
        }
        assert_eq!(across(What::Text, Vec::new()).0, b"");
        let text = "caf\u{e9} \u{65e5}\u{672c}\n".as_bytes().to_vec();
        assert_eq!(across(What::Text, text.clone()).0, text);
    }

    #[test]
    fn what_is_too_large_is_not_pasted_at_all() {
        let (out, why, _) = across(What::Text, vec![b'a'; MAX_TEXT + 1]);
        assert_eq!((out.len(), why), (0, Why::TooLarge));
        assert_eq!(across(What::Text, vec![b'a'; MAX_TEXT]).0.len(), MAX_TEXT);
    }

    #[test]
    fn a_side_that_sends_what_was_not_asked_for_gets_nowhere() {
        let mut s = side();
        assert_eq!(s.t.hear(Msg::Piece { id: 5, data: vec![1] }), None);
        assert_eq!(s.t.hear(Msg::End { id: 5, why: Why::Done }), None);
        assert_eq!(s.t.hear(Msg::Heard { id: 5 }), None);
        s.t.hear(Msg::Stop { id: 5 });
        assert!(s.said.try_recv().is_err(), "and is not answered");
        // Not a picture, though asked for as one.
        let (r, w) = pipe();
        s.t.take(1, What::Picture, w);
        assert_eq!(s.t.hear(Msg::Piece { id: 1, data: b"<html>".to_vec() }), Some(Why::Gone));
        let mut out = Vec::new();
        std::fs::File::from(r).read_to_end(&mut out).unwrap();
        assert!(out.is_empty());
        // Pieces past what may be on their way, to a program that reads none.
        let (_unread, w) = pipe();
        s.t.take(1, What::Text, w);
        let n = (0..200).position(|_| s.t.hear(Msg::Piece { id: 2, data: vec![0; PIECE] }).is_some());
        assert!(n.is_some_and(|n| n <= MOST_AHEAD + 5), "held: {n:?}");
    }

    #[test]
    fn only_so_many_pastes_at_a_time() {
        let mut s = side();
        let mut ends = Vec::new();
        for _ in 0..AT_ONCE + 2 {
            let (r, w) = pipe();
            s.t.take(1, What::Text, w);
            ends.push(r);
        }
        assert_eq!(s.said.try_iter().filter(|m| matches!(m, Msg::Ask { .. })).count(), AT_ONCE);
        // And as many asked of us, from programs that write nothing.
        let mut writers = Vec::new();
        for id in 0..AT_ONCE as u32 + 2 {
            let (r, w) = pipe();
            s.t.give(id, What::Text, r, |_| {});
            writers.push(w);
        }
        let refused = s.said.try_iter().filter(|m| matches!(m, Msg::End { why: Why::Gone, .. })).count();
        assert_eq!(refused, 2);
    }

    #[test]
    fn fewer_pieces_at_a_time_once_a_line_forms() {
        let mut f = Flow::new();
        for _ in 0..100 {
            f.heard(Duration::from_millis(20));
        }
        assert_eq!(f.room, MOST_AHEAD);
        for _ in 0..6 {
            f.heard(Duration::from_millis(200));
        }
        assert_eq!(f.room, 1);
    }
}
