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
//! Copied files are named here too, with the list of them; they themselves go
//! on a connection of their own (files.rs), which is agreed on here.
//!
//! Everything from the other side is untrusted: what is asked for is taken up
//! to its limit, from an answer to a question of ours, and nothing else.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::proto::{Error, Fields};
pub use vergence_protocol::window::COPY_SECRET as SECRET;
use vergence_protocol::window::{COPY_ELSEWHERE, COPY_FILES, COPY_FILES_CUT, COPY_FILES_LIST, COPY_MARK};

/// The most of the contents in one message.
pub const PIECE: usize = 32 << 10;
/// The most text, as the toolkit's own limit, and the largest picture.
pub const MAX_TEXT: usize = 16 << 20;
pub const MAX_PICTURE: usize = 64 << 20;
/// The longest list of copied files.
pub const MAX_LIST: usize = 16 << 20;
/// Pastes under way at a time, each way: past that one gets nothing.
const AT_ONCE: usize = 4;
/// The most pieces on their way at a time.
const MOST_AHEAD: usize = 32;
/// How long a program that was asked for what it copied may be silent, and
/// may take in all.
const SILENT: Duration = Duration::from_secs(5);
const COPYING: Duration = Duration::from_secs(60);
/// How long the other side may leave us without the next piece.
const UNSENT: Duration = Duration::from_secs(20);
/// How long a program that pastes may leave what came unread.
const UNREAD: Duration = Duration::from_secs(30);
/// How soon a thread that waits for a program sees that it is over.
pub(crate) const STEP: Duration = Duration::from_millis(100);

/// What is shared: text, pictures as PNG, and what files were copied. Nothing
/// else is passed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Text = 1,
    Picture = 2,
    /// The copied files' names and sizes (COPY_FILES_LIST).
    List = 3,
}

/// The names programs know text by, best first.
pub const TEXT_KINDS: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
pub const PICTURE_KIND: &str = "image/png";
pub const FILES_KIND: &str = COPY_FILES;

impl What {
    pub fn of(kind: &str) -> Option<What> {
        match kind {
            PICTURE_KIND => Some(What::Picture),
            COPY_FILES_LIST => Some(What::List),
            _ => TEXT_KINDS.contains(&kind).then_some(What::Text),
        }
    }

    pub fn limit(self) -> usize {
        match self {
            What::Text => MAX_TEXT,
            What::Picture => MAX_PICTURE,
            What::List => MAX_LIST,
        }
    }

    /// How long a program asked for it may be silent. Large folders are
    /// measured for a list, which takes as long as it takes.
    fn silent(self) -> Duration {
        if self == What::List { COPYING } else { SILENT }
    }

    /// The best of `kinds` to ask a program for.
    pub fn best(self, kinds: &[String]) -> Option<&'static str> {
        let known: &'static [&'static str] = match self {
            What::Text => &TEXT_KINDS,
            What::Picture => &[PICTURE_KIND],
            What::List => &[COPY_FILES_LIST],
        };
        known.iter().find(|k| kinds.iter().any(|have| have == *k)).copied()
    }
}

/// Whether files are on a clipboard, to be had themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Files {
    #[default]
    None = 0,
    Copied = 1,
    Cut = 2,
}

impl Files {
    pub fn of(kinds: &[String]) -> Files {
        let has = |k: &str| kinds.iter().any(|have| have == k);
        match has(COPY_FILES) && has(COPY_FILES_LIST) {
            true if has(COPY_FILES_CUT) => Files::Cut,
            true => Files::Copied,
            false => Files::None,
        }
    }
}

/// The mark among the kinds on a clipboard.
pub fn copy_mark(kinds: &[String]) -> Option<u64> {
    kinds.iter().find_map(|k| u64::from_str_radix(k.strip_prefix(COPY_MARK)?, 16).ok())
}

/// Whether what is copied is a secret, which stays on its own computer.
pub fn secret(kinds: &[String]) -> bool {
    kinds.iter().any(|k| k == SECRET)
}

/// A mark for a copy that has none yet; and a ticket, which nobody may guess
/// from the marks they were told.
pub fn new_mark() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut b = [0u8; 8];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_ok() {
        return u64::from_ne_bytes(b);
    }
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// The kinds a clipboard with these on it, on the other computer, offers here:
/// its mark among them, and that it was copied there ([`COPY_ELSEWHERE`]).
pub fn kinds_of(text: bool, picture: bool, files: Files, copy: u64) -> Vec<String> {
    let files = match files {
        Files::None => &[][..],
        Files::Copied => &[COPY_FILES, COPY_FILES_LIST],
        Files::Cut => &[COPY_FILES, COPY_FILES_LIST, COPY_FILES_CUT],
    };
    let text = TEXT_KINDS.iter().filter(|_| text);
    let mark = format!("{COPY_MARK}{copy:x}");
    text.copied()
        .chain(picture.then_some(PICTURE_KIND))
        .chain(files.iter().copied())
        .map(String::from)
        .chain([mark, COPY_ELSEWHERE.into()])
        .collect()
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
    /// Nothing else is sent before both have said so. `files`: it knows of
    /// files, and may be sent what an older one would end the connection at
    /// (files in an offer, What::List, AskFiles and Ready).
    Share {
        on: bool,
        files: bool,
    },
    /// The clipboard changed there: what is on it now (none: nothing).
    /// `copy` is that copy's mark wherever it goes ([`copy_mark`]), by which
    /// a computer knows its own coming back round.
    /// `seen` is the last offer heard from the other side: when both copied at
    /// once the host's copy stands, and it passes over the viewer's, made
    /// before that one was heard of.
    Offer {
        offer: u32,
        text: bool,
        picture: bool,
        files: Files,
        copy: u64,
        seen: u32,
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
    /// Someone pastes the files of offer `offer`: they are to go on a
    /// connection of their own, which the viewer opens with `ticket`
    /// (files.rs), whoever asked. End if they are not to be had, or it could
    /// not be opened.
    AskFiles {
        id: u32,
        offer: u32,
        ticket: u64,
    },
    /// The host has what the viewer asked for as `id` ready for it to fetch.
    Ready {
        id: u32,
    },
}

impl Msg {
    pub(crate) fn put(&self, b: &mut Vec<u8>) {
        let (kind, id) = match self {
            // (To one that knows of no files, 2 is as good as 1.)
            Msg::Share { on, files } => return b.extend([1, if *on { 1 + *files as u8 } else { 0 }]),
            Msg::Offer { offer, files: Files::None, .. } => (2, offer),
            Msg::Offer { offer, .. } => (8, offer),
            Msg::Ask { id, .. } => (3, id),
            Msg::Piece { id, .. } => (4, id),
            Msg::Heard { id } => (5, id),
            Msg::End { id, .. } => (6, id),
            Msg::Stop { id } => (7, id),
            Msg::AskFiles { id, .. } => (9, id),
            Msg::Ready { id } => (10, id),
        };
        b.push(kind);
        b.extend(id.to_be_bytes());
        match self {
            Msg::Offer { text, picture, files, copy, seen, .. } => {
                b.extend([*text as u8, *picture as u8]);
                b.extend(copy.to_be_bytes());
                b.extend(seen.to_be_bytes());
                b.extend((*files != Files::None).then_some(*files as u8));
            }
            Msg::AskFiles { offer, ticket, .. } => {
                b.extend(offer.to_be_bytes());
                b.extend(ticket.to_be_bytes());
            }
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
            let on = f.u8()?;
            return Ok(Msg::Share { on: on != 0, files: on == 2 });
        }
        let id = f.u32()?;
        let long = |f: &mut Fields| Ok::<_, Error>((f.u32()? as u64) << 32 | f.u32()? as u64);
        Ok(match kind {
            2 | 8 => Msg::Offer {
                offer: id,
                text: f.u8()? != 0,
                picture: f.u8()? != 0,
                copy: long(f)?,
                seen: f.u32()?,
                files: match kind == 8 {
                    false => Files::None,
                    true => match f.u8()? {
                        1 => Files::Copied,
                        2 => Files::Cut,
                        _ => return Err(Error::Bad("files copied in no known way")),
                    },
                },
            },
            3 => {
                let offer = f.u32()?;
                let what = match f.u8()? {
                    1 => What::Text,
                    2 => What::Picture,
                    3 => What::List,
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
            9 => Msg::AskFiles { id, offer: f.u32()?, ticket: long(f)? },
            10 => Msg::Ready { id },
            _ => return Err(Error::Bad("an unknown clipboard message")),
        })
    }
}

/// The clipboard's messages handed to a connection's writer and not written
/// yet. A side that asks and never reads would otherwise have all it asked
/// for kept here for it, again and again.
#[derive(Clone, Default)]
pub struct Queue(Arc<AtomicIsize>);

impl Queue {
    /// The connection's writer has written one.
    pub fn written(&self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }

    fn len(&self) -> usize {
        self.0.load(Ordering::Relaxed).max(0) as usize
    }
}

/// No more pieces are handed over past this many unwritten, and past the
/// second, nothing: a side that reads would have had them long ago.
const PIECES_UNWRITTEN: usize = 2 * MOST_AHEAD;
const MOST_UNWRITTEN: usize = 1024;

/// How many pieces of one paste are on their way, and may be.
pub(crate) struct Flow {
    pub(crate) ahead: VecDeque<Instant>,
    pub(crate) room: usize,
    most: usize,
    quickest: Duration,
    stopped: bool,
}

impl Flow {
    pub(crate) fn new(most: usize) -> Flow {
        Flow { ahead: VecDeque::new(), room: 2, most, quickest: Duration::MAX, stopped: false }
    }

    /// A piece arrived after `took`: more at a time while that stays near the
    /// quickest seen, fewer once a line forms (which the picture waits in).
    pub(crate) fn heard(&mut self, took: Duration) {
        self.quickest = self.quickest.min(took);
        if took <= self.quickest * 2 + Duration::from_millis(5) {
            self.room = (self.room + 1).min(self.most);
        } else {
            self.room = (self.room / 2).max(1);
        }
    }
}

/// A paste given: its flow, and a word when that changed. Held by its thread
/// too, for as long as that runs.
type Giving = Arc<(Mutex<Flow>, Condvar)>;

struct Taking {
    pieces: SyncSender<Vec<u8>>,
    what: What,
    came: usize,
    /// Set: what came and is not written out yet is dropped.
    cancel: Arc<AtomicBool>,
}

/// False: not sent, too much waits already.
type Send_ = Arc<dyn Fn(Msg) -> bool + Send + Sync>;

/// One side's pastes under way: what it gives the other and takes from it.
pub struct Traffic {
    send: Send_,
    queue: Queue,
    giving: HashMap<u32, Giving>,
    taking: HashMap<u32, Taking>,
    /// Held by each thread that reads a copy or writes a paste out, to count
    /// them: one may outlast its entry above.
    givers: Arc<()>,
    writers: Arc<()>,
    next: u32,
    listed: Option<Listed>,
}

/// Told of each list of copied files that passes: whether it was given, and
/// the list.
type Listed = Arc<dyn Fn(bool, &[u8]) + Send + Sync>;

impl Traffic {
    /// `send` hands a message to the connection's writer, which says to
    /// `queue` when it has written one.
    pub fn new(queue: Queue, send: impl Fn(Msg) + Send + Sync + 'static) -> Traffic {
        let count = queue.clone();
        let send = move |m| {
            let room = count.len() < MOST_UNWRITTEN;
            if room {
                count.0.fetch_add(1, Ordering::Relaxed);
                send(m);
            }
            room
        };
        Traffic {
            send: Arc::new(send),
            queue,
            giving: HashMap::new(),
            taking: HashMap::new(),
            givers: Arc::new(()),
            writers: Arc::new(()),
            next: 0,
            listed: None,
        }
    }

    /// `f` is told of each list of files that passes, before whoever asked for
    /// it has all of it: whether it was given, and the list.
    pub fn on_list(&mut self, f: impl Fn(bool, &[u8]) + Send + Sync + 'static) {
        self.listed = Some(Arc::new(f));
    }

    /// Whether it was sent: not while too much waits already.
    pub fn say(&self, m: Msg) -> bool {
        (self.send)(m)
    }

    /// The same from other threads.
    pub fn speaker(&self) -> impl Fn(Msg) + Send + Sync + 'static {
        let send = self.send.clone();
        move |m| {
            let _ = send(m);
        }
    }

    /// The files of the other side's offer `offer` asked for: as what, and
    /// the ticket for the connection they go on.
    pub fn ask_files(&mut self, offer: u32) -> (u32, u64) {
        self.next = self.next.wrapping_add(1);
        let ticket = new_mark();
        self.say(Msg::AskFiles { id: self.next, offer, ticket });
        (self.next, ticket)
    }

    /// Whether another paste may be given: asked before a program is.
    pub fn may_give(&self) -> bool {
        Arc::strong_count(&self.givers) <= AT_ONCE
    }

    /// The other side asked for `what` as `id`: what a program here writes to
    /// `from` goes over. `ended` is told how it went, on another thread. All
    /// of it is read before any is sent: one too large is then not pasted at
    /// all, rather than cut short.
    pub fn give(&mut self, id: u32, what: What, from: OwnedFd, ended: impl FnOnce(Why) + Send + 'static) {
        self.giving.retain(|_, f| Arc::strong_count(f) > 1);
        if !self.may_give() || self.giving.contains_key(&id) {
            self.say(Msg::End { id, why: Why::Gone });
            return;
        }
        let flow: Giving = Arc::new((Mutex::new(Flow::new(MOST_AHEAD)), Condvar::new()));
        let (send, queue, ours, one) = (self.send.clone(), self.queue.clone(), flow.clone(), self.givers.clone());
        let listed = self.listed.clone().filter(|_| what == What::List);
        let started = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
            let _one = one;
            let begun = Instant::now();
            let why = match read_all(from, what, &ours) {
                Ok(data) => {
                    if let Some(f) = listed {
                        f(true, &data);
                    }
                    match send_all(&send, &queue, id, &data, &ours) {
                        true => Why::Done,
                        false => return,
                    }
                }
                // Stopped before the program was done: it counts for as long
                // as one that never answers would, or asking and stopping
                // over and over would pile up pipes at a program that hangs.
                Err(_) if stopped(&ours) => {
                    return std::thread::sleep(SILENT.saturating_sub(begun.elapsed()));
                }
                Err(why) => why,
            };
            send(Msg::End { id, why });
            ended(why);
        });
        match started {
            Ok(_) => drop(self.giving.insert(id, flow)),
            Err(_) => {
                self.say(Msg::End { id, why: Why::Gone });
            }
        }
    }

    /// A program here pastes the other side's offer `offer`: it is asked for,
    /// and written to `to` as it comes. Closed with nothing in it if there is
    /// nothing to be had.
    pub fn take(&mut self, offer: u32, what: What, to: OwnedFd) {
        // One whose thread is gone (it waited too long) was not ended yet.
        self.taking.retain(|_, t| Arc::strong_count(&t.cancel) > 1);
        if Arc::strong_count(&self.writers) > AT_ONCE {
            return;
        }
        self.next = self.next.wrapping_add(1);
        let id = self.next;
        // Room for all that may be on their way: more is not waited for.
        let (pieces, come) = mpsc::sync_channel::<Vec<u8>>(MOST_AHEAD + 1);
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, one, off) = (self.send.clone(), self.writers.clone(), cancel.clone());
        let listed = self.listed.clone().filter(|_| what == What::List);
        let started = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
            let _one = one;
            let mut to = std::fs::File::from(to);
            let mut list = Vec::new();
            // (The other side first takes all of it from its program.)
            let mut wait = COPYING + UNSENT;
            loop {
                let data = match come.recv_timeout(std::mem::replace(&mut wait, UNSENT)) {
                    Ok(data) if !off.load(Ordering::Relaxed) => data,
                    Err(RecvTimeoutError::Timeout) => {
                        send(Msg::Stop { id });
                        return;
                    }
                    Err(RecvTimeoutError::Disconnected) if !off.load(Ordering::Relaxed) => {
                        if let Some(f) = listed {
                            f(false, &list);
                        }
                        return;
                    }
                    _ => return,
                };
                if listed.is_some() {
                    list.extend_from_slice(&data);
                }
                if write_out(&mut to, &data, &off).is_err() {
                    send(Msg::Stop { id });
                    return;
                }
                send(Msg::Heard { id });
            }
        });
        if started.is_ok() {
            self.taking.insert(id, Taking { pieces, what, came: 0, cancel });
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
                    t.cancel.store(true, Ordering::Relaxed);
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
            Msg::Share { .. } | Msg::Offer { .. } | Msg::Ask { .. } | Msg::AskFiles { .. } | Msg::Ready { .. } => None,
        }
    }

    /// Everything under way ends here and now: sharing was turned off, or the
    /// session locked.
    pub fn stop(&mut self) {
        for (id, t) in std::mem::take(&mut self.taking) {
            t.cancel.store(true, Ordering::Relaxed);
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
        for t in self.taking.values() {
            t.cancel.store(true, Ordering::Relaxed);
        }
        for f in self.giving.values() {
            stop(f);
        }
    }
}

fn stop((flow, more): &(Mutex<Flow>, Condvar)) {
    flow.lock().unwrap_or_else(|e| e.into_inner()).stopped = true;
    more.notify_all();
}

fn stopped((flow, _): &(Mutex<Flow>, Condvar)) -> bool {
    flow.lock().unwrap_or_else(|e| e.into_inner()).stopped
}

/// `data` in pieces, as fast as they are heard. False: stopped.
fn send_all(send: &Send_, queue: &Queue, id: u32, data: &[u8], (flow, more): &(Mutex<Flow>, Condvar)) -> bool {
    for piece in data.chunks(PIECE) {
        let mut f = flow.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if f.stopped {
                return false;
            }
            let written = queue.len() < PIECES_UNWRITTEN;
            if written && f.ahead.len() < f.room {
                break;
            }
            // (The writer wakes nobody: it is looked at again.)
            let most = if written { Duration::from_secs(1) } else { Duration::from_millis(10) };
            f = more.wait_timeout(f, most).unwrap_or_else(|e| e.into_inner()).0;
        }
        f.ahead.push_back(Instant::now());
        drop(f);
        send(Msg::Piece { id, data: piece.to_vec() });
    }
    true
}

/// All a program writes to `from`, up to the most of `what`, until it is stopped.
fn read_all(from: OwnedFd, what: What, flow: &(Mutex<Flow>, Condvar)) -> Result<Vec<u8>, Why> {
    let mut from = std::fs::File::from(from);
    let (mut data, mut piece) = (Vec::new(), vec![0u8; 64 << 10]);
    let begun = Instant::now();
    let mut last = begun;
    loop {
        if stopped(flow) || last.elapsed() > what.silent() || begun.elapsed() > COPYING {
            return Err(Why::Gone);
        }
        if !ready(from.as_raw_fd(), POLLIN, STEP) {
            continue;
        }
        match from.read(&mut piece) {
            Ok(0) => return Ok(data),
            Ok(n) if data.len() + n > what.limit() => return Err(Why::TooLarge),
            Ok(n) => data.extend_from_slice(&piece[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err(Why::Gone),
        }
        last = Instant::now();
    }
}

/// `data` to a program that may be slow to read it, or never read it. No more
/// at a time than a pipe that is ready takes without waiting (PIPE_BUF).
fn write_out(to: &mut std::fs::File, data: &[u8], cancel: &AtomicBool) -> std::io::Result<()> {
    let whole = if cfg!(target_os = "linux") { 4096 } else { 512 };
    for part in data.chunks(whole) {
        let begun = Instant::now();
        while !ready(to.as_raw_fd(), POLLOUT, STEP) {
            if begun.elapsed() > UNREAD || cancel.load(Ordering::Relaxed) {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        to.write_all(part)?;
    }
    Ok(())
}

pub(crate) const POLLIN: i16 = 1;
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
pub(crate) fn ready(fd: RawFd, events: i16, most: Duration) -> bool {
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

    /// How many bytes a pipe takes with nobody reading: 16 of the machine's
    /// pages, so 64 KB with pages of 4 KB and 256 KB with those of 16 KB.
    fn holds(pipe: &OwnedFd) -> usize {
        unsafe extern "C" {
            fn fcntl(fd: RawFd, cmd: i32, ...) -> i32;
        }
        const F_GETPIPE_SZ: i32 = 1032;
        // SAFETY: asks about a descriptor we own.
        let n = unsafe { fcntl(pipe.as_raw_fd(), F_GETPIPE_SZ) };
        usize::try_from(n).ok().filter(|n| *n > 0).unwrap_or(64 << 10)
    }

    /// Two sides, each with what the other said to it.
    struct Side {
        t: Traffic,
        said: mpsc::Receiver<Msg>,
    }

    fn side() -> Side {
        side_that(true)
    }

    /// With a connection that is read at the other end, or is not.
    fn side_that(reads: bool) -> Side {
        let (tx, said) = mpsc::channel();
        let (queue, written) = (Queue::default(), Queue::default());
        let written = if reads { queue.clone() } else { written };
        let send = move |m| {
            let _ = tx.send(m);
            written.written();
        };
        Side { t: Traffic::new(queue, send), said }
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
        let in_pipe = holds(&w) / PIECE;
        s.t.take(1, What::Text, w);
        let n = (0..200).position(|_| s.t.hear(Msg::Piece { id: 2, data: vec![0; PIECE] }).is_some());
        assert!(n.is_some_and(|n| n <= MOST_AHEAD + in_pipe + 3), "held: {n:?}");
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

    /// Asked for a large copy, over and over, by a side that reads nothing: it
    /// says that it heard, or that it wants no more, to have the next.
    #[test]
    fn a_side_that_never_reads_is_not_kept_everything_it_asks_for() {
        let mut s = side_that(false);
        let mut held = 0;
        for id in 0..40 {
            let (r, w) = pipe();
            std::thread::spawn(move || {
                let _ = std::fs::File::from(w).write_all(&png(4 << 20));
            });
            s.t.give(id, What::Picture, r, |_| {});
            for _ in 0..200 {
                s.t.hear(Msg::Heard { id });
            }
            std::thread::sleep(Duration::from_millis(20));
            s.t.hear(Msg::Stop { id });
            held += s.said.try_iter().filter(|m| matches!(m, Msg::Piece { .. })).count();
        }
        assert!(held <= PIECES_UNWRITTEN + AT_ONCE, "{held} pieces kept");
        for _ in 0..5000 {
            s.t.say(Msg::Share { on: true, files: false });
        }
        assert!(s.said.try_iter().count() <= MOST_UNWRITTEN);
    }

    #[test]
    fn a_paste_stopped_still_counts_until_its_thread_is_gone() {
        let mut s = side();
        let mut writers = Vec::new();
        for id in 0..20 {
            let (r, w) = pipe();
            s.t.give(id, What::Text, r, |_| {});
            s.t.hear(Msg::Stop { id });
            writers.push(w);
        }
        let refused = s.said.try_iter().filter(|m| matches!(m, Msg::End { .. })).count();
        assert!(refused >= 20 - AT_ONCE * 2, "{refused} refused");
        let begun = Instant::now();
        while !s.t.may_give() && begun.elapsed() < SILENT * 2 {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(s.t.may_give(), "and they end, though the program writes nothing");
    }

    #[test]
    fn stopped_what_came_is_not_written_out() {
        let mut s = side();
        let (r, w) = pipe();
        let holds = holds(&w);
        s.t.take(1, What::Text, w);
        // More than a pipe holds, to a program that reads only afterwards.
        for _ in 0..holds / PIECE + 6 {
            assert_eq!(s.t.hear(Msg::Piece { id: 1, data: vec![b'a'; PIECE] }), None);
        }
        std::thread::sleep(Duration::from_millis(50));
        s.t.stop();
        std::thread::sleep(STEP * 3);
        let mut out = Vec::new();
        std::fs::File::from(r).read_to_end(&mut out).unwrap();
        assert!(out.len() <= holds, "{} bytes", out.len());
    }

    #[test]
    fn fewer_pieces_at_a_time_once_a_line_forms() {
        let mut f = Flow::new(MOST_AHEAD);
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
