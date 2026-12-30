//! The programs connected: display servers and whoever asks for the state, two
//! bytes at a time (vergence_dm::keys), and the Passwords window
//! (vergence_dm::keys::window), once vdm has said that it is the installed one.
//!
//! No client is waited for. One that does not read its answers is asked nothing
//! more until it has, and after a while it is let go.

use crate::export::Handed;
use crate::set_up::Source;
use crate::{READ, Service, WRITE};
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use vergence_dm::elevate::{HOST_MOST, entry_shown, host_of, place_shown};
use vergence_dm::keys::window::{self, Edit, Entry, FromService, Incoming, Part, Put, ToService, WithFiles};
use vergence_dm::keys::{self, About, Ask, Message, Purpose, Refusal, State, Want, now};
use vergence_dm::secret::Wiping;
use vergence_dm::sys;
use vergence_keys::requests::{Ended, To};
use vergence_keys::rules::Time;
use vergence_keys::{Dir, Error, Id, Older, Save, Store, tag};

/// Programs connected at once; more are turned away.
const CLIENTS: usize = 64;

const SECOND: u64 = 1_000_000_000;
/// How long one may leave its answers unread.
const UNREAD: u64 = 30 * SECOND;
/// A request's own end, past vdm's: the prompt's two minutes and the check's two.
pub const REQUEST: u64 = 300 * SECOND;
/// For writing a recovery key down and typing it back.
const SET_UP: u64 = 35 * 60 * SECOND;

/// What the window waits for a yes to.
pub enum What {
    /// An older version, or a backup, for that.
    From(Purpose, Source),
    Secret {
        id: Id,
        part: Part,
        /// As the prompt said it.
        name: String,
    },
    SetUp(Purpose),
    /// All of them, as they were at that count of saves, into that file.
    Export {
        file: Handed,
        counter: u64,
    },
    /// An entry's new name or address, where its secrets stay.
    Put(Put),
}

pub struct Client {
    stream: UnixStream,
    /// Which connection this is: a descriptor is used again, this is not.
    number: u64,
    process: Option<u32>,
    /// It spoke as a desk.
    pub desk: bool,
    speaks: Speaks,
}

enum Speaks {
    NotYet,
    /// Two bytes at a time; the first of the two.
    Short(Option<u8>),
    Window(Window),
}

struct Window {
    check: Check,
    incoming: Incoming,
    /// The open files that came beside the message being read.
    files: Vec<Handed>,
    out: VecDeque<Out>,
    /// Since when nothing of it was read.
    waits: Option<Time>,
    /// What it was told of the store last.
    told: Option<(State, bool, bool)>,
    /// The store's file as it was when this window began to read it for a
    /// backup, and the changes there were.
    sealed: Option<(Vec<u8>, u64)>,
    /// A backup, as far as it has come.
    coming: Vec<u8>,
    /// The entries to be brought in together, as far as they have come, and
    /// their size. Not past a close.
    batch: Vec<Put>,
    batch_size: usize,
}

#[derive(PartialEq)]
enum Check {
    /// It has not said hello.
    No,
    /// Its hello, by its number, is answered once vdm has looked.
    Waits(u32),
    Yes,
}

struct Out {
    bytes: Wiping,
    sent: usize,
    secret: bool,
}

impl Client {
    pub fn events(&self) -> i16 {
        match &self.speaks {
            Speaks::Window(w) if !w.out.is_empty() => WRITE,
            Speaks::Window(Window { check: Check::Waits(_), .. }) => 0,
            _ => READ,
        }
    }

    fn window(&mut self) -> Option<&mut Window> {
        if let Speaks::Window(w) = &mut self.speaks { Some(w) } else { None }
    }

    /// Writes what it takes now. An error: it is gone.
    fn flush(&mut self) -> io::Result<()> {
        let Speaks::Window(w) = &mut self.speaks else { return Ok(()) };
        while let Some(o) = w.out.front_mut() {
            match (&self.stream).write(&o.bytes[o.sent..]) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(n) => {
                    o.sent += n;
                    w.waits = None;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    w.waits.get_or_insert_with(now);
                    return Ok(());
                }
                Err(e) => return Err(e),
            }
            if o.sent == o.bytes.len() {
                w.out.pop_front();
            }
        }
        w.waits = None;
        Ok(())
    }
}

fn why(e: &Error) -> Refusal {
    match e {
        Error::Missing => Refusal::Gone,
        Error::ReadOnly => Refusal::ReadOnly,
        Error::TooBig(_) => Refusal::TooBig,
        Error::Exists | Error::OnlyOlder => Refusal::Exists,
        Error::Damaged(_) => Refusal::Damaged,
        Error::TooNew => Refusal::TooNew,
        // The other thread is at work on the store.
        Error::Busy => Refusal::Busy,
        Error::Hangs => Refusal::Closed,
        Error::NotKnown => Refusal::NotKnown,
        Error::Io(_) | Error::NotSaved | Error::NotPrivate(_) => Refusal::NotSaved,
        _ => Refusal::Trouble,
    }
}

/// A refusal's reason; one the person can do nothing about is said in the log.
pub fn refusal(e: &Error) -> Refusal {
    let why = why(e);
    if matches!(why, Refusal::Trouble | Refusal::NotSaved) || matches!(e, Error::Hangs | Error::NotKnown) {
        eprintln!("vergence-keys: {e}");
    }
    why
}

fn seconds() -> [u8; 8] {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()).to_le_bytes()
}

fn told(o: &Older) -> window::Older {
    window::Older { counter: o.counter, key_id: o.key_id, saved_at: o.saved_at }
}

fn line(e: &vergence_keys::Entry) -> Entry {
    let text = |t| e.text(t).unwrap_or_default().to_string();
    let time = |t| e.time(t).unwrap_or(0);
    Entry {
        id: e.id,
        kind: e.kind,
        name: text(tag::NAME),
        place: text(tag::PLACE),
        user: text(tag::USER),
        made: time(tag::MADE),
        changed: time(tag::CHANGED),
        used: time(tag::USED),
        has_password: e.has(tag::PASSWORD),
        has_note: e.has(tag::NOTE),
    }
}

/// What the prompt calls an entry: with more than its name where another would
/// be shown by the same one.
fn about(store: &Store, e: &vergence_keys::Entry) -> About {
    let shown = |e: &vergence_keys::Entry, t: u16| {
        // As the eye tells them apart: a space more is none.
        let text = e.text(t).unwrap_or_default();
        let shown = if t == tag::PLACE { place_shown(text) } else { entry_shown(text) };
        shown.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
    };
    let text = |t| e.text(t).unwrap_or_default().to_string();
    let same = |o: &&vergence_keys::Entry, t| shown(o, t) == shown(e, t);
    let twins: Vec<_> = store.entries().iter().filter(|o| o.id != e.id && same(o, tag::NAME)).collect();
    // The prompt has words for a missing user name, and none for a missing address.
    let place = twins.iter().any(|o| same(o, tag::USER)) && e.has(tag::PLACE);
    let more = if place { tag::PLACE } else { tag::USER };
    About { name: text(tag::NAME), user: (!twins.is_empty()).then(|| text(more)), ..About::default() }
}

/// The entry as the window saw it when it made this change: gone, or changed
/// since, it is not that one.
fn meant<'a>(store: &'a Store, id: &Id, p: &Put) -> Option<&'a vergence_keys::Entry> {
    store.entries().iter().find(|e| e.id == *id && e.time(tag::CHANGED).unwrap_or(0) == p.changed)
}

fn put(store: &mut Store, p: &Put) -> Result<Id, Error> {
    let old = match &p.id {
        Some(id) => Some(line(meant(store, id, p).ok_or(Error::Missing)?).fitted()),
        None => None,
    };
    let id = match p.id {
        Some(id) if store.set_kind(&id, p.kind)? => id,
        Some(_) => return Err(Error::Missing),
        None => {
            let id = store.add(p.kind)?;
            store.set(&id, tag::MADE, &seconds())?;
            id
        }
    };
    store.set(&id, tag::CHANGED, &seconds())?;
    let had = |f: fn(&Entry) -> &String| old.as_ref().map(f);
    for (t, text, had) in [
        (tag::NAME, &p.name, had(|e| &e.name)),
        (tag::PLACE, &p.place, had(|e| &e.place)),
        (tag::USER, &p.user, had(|e| &e.user)),
    ] {
        if had == Some(text) {
            // As the window was told it, which may be cut short: the whole stays.
        } else if text.is_empty() {
            store.clear(&id, t)?;
        } else {
            store.set(&id, t, text.as_bytes())?;
        }
    }
    for (t, edit) in [(tag::PASSWORD, &p.password), (tag::NOTE, &p.note)] {
        match edit {
            Edit::Keep => {}
            Edit::Set(b) if !b.is_empty() => {
                store.set(&id, t, b)?;
            }
            Edit::Clear | Edit::Set(_) => {
                store.clear(&id, t)?;
            }
        }
    }
    Ok(id)
}

impl Service {
    pub fn connected(&mut self, stream: UnixStream) {
        if sys::peer_uid(&stream) != Some(self.uid)
            || self.clients.len() >= CLIENTS
            || stream.set_nonblocking(true).is_err()
        {
            return;
        }
        let process = sys::peer_pid(&stream);
        self.connections += 1;
        let client = Client { number: self.connections, process, desk: false, speaks: Speaks::NotYet, stream };
        self.clients.insert(client.stream.as_raw_fd(), client);
    }

    pub fn client_ready(&mut self, fd: RawFd, what: i16) {
        let Some(c) = self.clients.get_mut(&fd) else { return };
        if what & WRITE != 0 && c.flush().is_err() {
            return self.gone(fd);
        }
        if what & READ != 0 {
            self.client_said(fd);
        } else if what & !(READ | WRITE) != 0 {
            // Hung up while it was not listened to.
            self.gone(fd);
        }
    }

    fn client_said(&mut self, fd: RawFd) {
        let Some(c) = self.clients.get_mut(&fd) else { return };
        if matches!(c.speaks, Speaks::NotYet) {
            // The first byte says which way it speaks.
            let mut first = [0];
            match c.stream.read(&mut first) {
                Ok(1) if first[0] == window::MARK => {
                    c.speaks = Speaks::Window(Window {
                        check: Check::No,
                        incoming: Incoming::marked(),
                        files: Vec::new(),
                        out: VecDeque::new(),
                        waits: None,
                        told: None,
                        sealed: None,
                        coming: Vec::new(),
                        batch: Vec::new(),
                        batch_size: 0,
                    });
                }
                Ok(1) => c.speaks = Speaks::Short(Some(first[0])),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => return,
                _ => return self.gone(fd),
            }
        }
        if let Speaks::Window(w) = &mut c.speaks {
            // One message each time round: the others have their turn.
            // Only the installed window hands files over; from others they are not taken.
            let read = if w.check == Check::Yes {
                let mut came = VecDeque::new();
                let read = w.incoming.read(&mut WithFiles { from: &c.stream, files: &mut came });
                w.files.extend(came.into_iter().map(Handed::from));
                read
            } else {
                w.incoming.read(&mut c.stream)
            };
            return match read {
                Ok(None) if w.files.len() > 1 => self.gone(fd),
                Ok(None) => {}
                Ok(Some(body)) => {
                    let mut files = std::mem::take(&mut w.files);
                    match ToService::parse(&body) {
                        Ok((n, m)) if files.len() == usize::from(m == ToService::Export) => {
                            self.window_said(fd, n, m, files.pop());
                        }
                        _ => self.gone(fd),
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(_) => self.gone(fd),
            };
        }
        let mut room = [0u8; 64];
        let got = match c.stream.read(&mut room) {
            Ok(0) => return self.gone(fd),
            Ok(n) => n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => return,
            Err(_) => return self.gone(fd),
        };
        for b in &room[..got] {
            let Some(Client { speaks: Speaks::Short(half), .. }) = self.clients.get_mut(&fd) else { return };
            let Some(version) = half.take() else {
                *half = Some(*b);
                continue;
            };
            match Ask::from_bytes([version, *b]) {
                Some(a) => self.asked(fd, a),
                None => return self.gone(fd),
            }
        }
    }

    fn asked(&mut self, fd: RawFd, a: Ask) {
        let state = self.state();
        let Some(c) = self.clients.get_mut(&fd) else { return };
        match (a, c.process) {
            (Ask::State, _) => {
                // One that does not read its answers is let go.
                if (&c.stream).write_all(&[keys::VERSION, state as u8]).is_err() {
                    self.gone(fd);
                }
            }
            (Ask::Locked | Ask::Unlocked, Some(process)) => {
                c.desk = true;
                let close = self.rules.desk_said(process, a == Ask::Unlocked);
                self.close_if(close);
            }
            (Ask::Locked | Ask::Unlocked, None) => self.gone(fd),
            (Ask::Close, _) => self.close(),
        }
    }

    fn gone(&mut self, fd: RawFd) {
        let Some(c) = self.clients.remove(&fd) else { return };
        // The last connection of that desk, or it has another.
        if let Some(p) = c.process.filter(|_| c.desk)
            && !self.clients.values().any(|o| o.desk && o.process == Some(p))
        {
            let close = self.rules.desk_silent(p);
            self.close_if(close);
        }
        if let Some(e) = self.requests.given_up(c.number) {
            self.given_up(e, Refusal::Closed);
        }
        self.stop_export(Some(c.number), Refusal::Closed);
    }

    // The window.

    fn window_said(&mut self, fd: RawFd, n: u32, m: ToService, file: Option<Handed>) {
        let Some(c) = self.clients.get_mut(&fd) else { return };
        let (number, process) = (c.number, c.process);
        let Some(w) = c.window() else { return };
        let to = To { client: number, reply: n };
        match (m, &w.check) {
            (ToService::Hello(window::VERSION), Check::No) if process.is_some() => {
                w.check = Check::Waits(n);
                self.look();
                self.look_at_the_next();
            }
            // Another version: told which this is, by the answer.
            (ToService::Hello(_), Check::No) => {
                self.answer(to, &FromService::Hello(window::VERSION));
                self.gone(fd);
            }
            (m, Check::Yes) => {
                let said = match m {
                    ToService::List(from) => self.list(from),
                    ToService::Put(p) => self.put(to, process, p),
                    ToService::Import { n, of, put } => self.import(fd, n, of, put),
                    ToService::Remove(id) => {
                        let removed = |s: &mut Store| if s.remove(&id)? { Ok(()) } else { Err(Error::Missing) };
                        self.change(removed).map(|()| Some(FromService::Done(None)))
                    }
                    ToService::Secret { id, part, purpose } => self.ask_secret(to, process, id, part, purpose),
                    ToService::SetUp(purpose) => self.ask_set_up(to, process, purpose),
                    ToService::Export => match file {
                        Some(f) => self.ask_export(to, process, f),
                        None => return self.gone(fd),
                    },
                    ToService::Cancel => {
                        self.stop_export(Some(number), Refusal::Declined);
                        if let Some(e) = self.requests.given_up(number) {
                            if self.set_up.as_ref().is_some_and(|s| s.number == e.number) {
                                self.set_up = None;
                            }
                            self.given_up(e, Refusal::Declined);
                        }
                        Ok(Some(FromService::Done(None)))
                    }
                    ToService::Older => self
                        .with_dir(|d| FromService::Older {
                            now: d.key_id().unwrap_or_default(),
                            all: d.older().iter().map(told).collect(),
                        })
                        .map(Some),
                    ToService::Back(o) => self.ask_back(to, process, &o),
                    ToService::Sealed(from) => self.sealed(fd, from),
                    ToService::BackedUp => self.backed_up(fd),
                    ToService::Restore { from, of, bytes } => self.restore(to, fd, from, of, &bytes),
                    ToService::Hello(_) => return self.gone(fd),
                };
                match said {
                    Ok(Some(m)) => self.answer(to, &m),
                    // It waits for the person.
                    Ok(None) => {}
                    Err(why) => self.answer(to, &FromService::Refused { why, wait: 0 }),
                }
            }
            _ => self.gone(fd),
        }
    }

    /// vdm is asked about one process at a time, however many connect.
    fn look_at_the_next(&mut self) {
        if self.looking.is_some() {
            return;
        }
        let waits = |c: &&Client| matches!(&c.speaks, Speaks::Window(Window { check: Check::Waits(_), .. }));
        let Some(c) = self.clients.values().filter(waits).min_by_key(|c| c.number) else { return };
        let (client, Some(process)) = (c.number, c.process) else { return };
        self.looks += 1;
        if self.vdm.send(&Message::Look { number: self.looks, process }).is_ok() {
            self.looking = Some((self.looks, client));
        }
    }

    pub fn looked(&mut self, number: u64, is_window: bool) {
        let Some((_, client)) = self.looking.take_if(|(n, _)| *n == number) else { return };
        if let Some((fd, c)) = self.clients.iter_mut().find(|(_, c)| c.number == client)
            && let Speaks::Window(w) = &mut c.speaks
            && let Check::Waits(reply) = w.check
        {
            let (fd, to) = (*fd, To { client, reply });
            if is_window {
                w.check = Check::Yes;
                self.answer(to, &FromService::Hello(window::VERSION));
            } else {
                self.answer(to, &FromService::Refused { why: Refusal::NotHere, wait: 0 });
                self.gone(fd);
            }
        }
        self.look_at_the_next();
    }

    pub fn open_store(&mut self) -> Result<&mut Store, Refusal> {
        self.store.as_mut().filter(|_| self.rules.usable()).ok_or(Refusal::Closed)
    }

    fn open_store_seen(&self) -> Result<&Store, Refusal> {
        self.store.as_ref().filter(|_| self.rules.usable()).ok_or(Refusal::Closed)
    }

    fn with_dir<T: Send + 'static>(&self, look: impl FnOnce(&Dir) -> T + Send + 'static) -> Result<T, Refusal> {
        if !self.rules.desk_unlocked() {
            return Err(Refusal::Closed);
        }
        match &self.store {
            Some(s) => Ok(look(s.dir())),
            None => {
                let folder = self.folder.clone();
                let looked = vergence_keys::look(&self.waits, move || Dir::open(&folder).map(|d| look(&d)));
                looked.and_then(|r| r).map_err(|e| refusal(&e))
            }
        }
    }

    fn ask_back(
        &mut self,
        to: To,
        process: Option<u32>,
        which: &window::Older,
    ) -> Result<Option<FromService>, Refusal> {
        self.may_set_up(Purpose::Back)?;
        let which = self.with_dir(Dir::older)?.into_iter().find(|o| told(o) == *which).ok_or(Refusal::Gone)?;
        let about = About { at: which.saved_at, ..About::default() };
        self.want(to, process, Purpose::Back, about, What::From(Purpose::Back, Source::Older(which)), SET_UP)
    }

    /// The file as it is, in parts, all of one save.
    fn sealed(&mut self, fd: RawFd, from: u32) -> Result<Option<FromService>, Refusal> {
        let store = self.open_store_seen()?;
        let new = if from == 0 { Some((store.sealed().map_err(|e| refusal(&e))?, store.changes())) } else { None };
        let w = self.clients.get_mut(&fd).and_then(Client::window).ok_or(Refusal::Gone)?;
        if new.is_some() {
            w.sealed = new;
        }
        let (file, _) = w.sealed.as_ref().ok_or(Refusal::Gone)?;
        let rest = file.get(from as usize..).ok_or(Refusal::Gone)?;
        let bytes = rest[..rest.len().min(window::PART_MOST)].to_vec();
        Ok(Some(FromService::Sealed { of: file.len() as u32, bytes }))
    }

    fn backed_up(&mut self, fd: RawFd) -> Result<Option<FromService>, Refusal> {
        let w = self.clients.get_mut(&fd).and_then(Client::window).ok_or(Refusal::Gone)?;
        let (_, changes) = w.sealed.take().ok_or(Refusal::Gone)?;
        let at = u64::from_le_bytes(seconds());
        let noted = self.open_store()?.with(Save::Use, |s| s.set_backed_up(at, changes));
        noted.map(|()| Some(FromService::Done(None))).map_err(|e| refusal(&e))
    }

    /// One more part of a backup; with the last one the person is asked.
    fn restore(&mut self, to: To, fd: RawFd, from: u32, of: u32, bytes: &[u8]) -> Result<Option<FromService>, Refusal> {
        let purpose = if self.store.is_some() { Purpose::AddMissing } else { Purpose::Restore };
        self.may_set_up(purpose)?;
        let c = self.clients.get_mut(&fd).ok_or(Refusal::Gone)?;
        let process = c.process;
        let w = c.window().ok_or(Refusal::Gone)?;
        if from == 0 {
            w.coming.clear();
        }
        let fits = of as usize <= window::SEALED_MOST && w.coming.len() + bytes.len() <= of as usize;
        if from as usize != w.coming.len() || bytes.is_empty() || !fits {
            w.coming = Vec::new();
            return Err(Refusal::Damaged);
        }
        w.coming.extend_from_slice(bytes);
        if w.coming.len() < of as usize {
            return Ok(Some(FromService::Done(None)));
        }
        let file = std::mem::take(&mut w.coming);
        let at = Store::backup_saved_at(&file).map_err(|e| refusal(&e))?;
        let what = What::From(purpose, Source::Backup(Arc::new(file)));
        self.want(to, process, purpose, About { at, ..About::default() }, what, SET_UP)
    }

    /// One more of the entries brought in together. Like one that is added by
    /// hand, they take no yes: nothing that is here is changed.
    fn import(&mut self, fd: RawFd, n: u32, of: u32, p: Put) -> Result<Option<FromService>, Refusal> {
        if self.open_store()?.read_only() {
            return Err(Refusal::ReadOnly);
        }
        let w = self.clients.get_mut(&fd).and_then(Client::window).ok_or(Refusal::Gone)?;
        if n == 0 {
            (w.batch, w.batch_size) = (Vec::new(), 0);
        }
        w.batch_size += p.size();
        let fits = of as usize <= window::IMPORT_MOST && w.batch_size <= window::SEALED_MOST;
        if !fits || p.id.is_some() || n as usize != w.batch.len() || n >= of {
            w.batch = Vec::new();
            return Err(if fits { Refusal::Trouble } else { Refusal::TooBig });
        }
        w.batch.push(p);
        if n + 1 < of {
            return Ok(Some(FromService::Done(None)));
        }
        let batch = std::mem::take(&mut w.batch);
        self.change(|s| batch.iter().try_for_each(|p| put(s, p).map(|_| ())))?;
        Ok(Some(FromService::Done(None)))
    }

    fn change<T>(&mut self, change: impl FnOnce(&mut Store) -> Result<T, Error>) -> Result<T, Refusal> {
        self.open_store()?.with(Save::Change, change).map_err(|e| refusal(&e))
    }

    fn list(&mut self, from: u32) -> Result<Option<FromService>, Refusal> {
        let store = self.open_store()?;
        let entries = window::page(store.entries().iter().skip(from as usize).map(line));
        let (at, since) = store.backed_up();
        let backed_up = (at, u32::try_from(since).unwrap_or(u32::MAX));
        Ok(Some(FromService::Page {
            counter: store.counter(),
            from,
            of: store.entries().len() as u32,
            backed_up,
            entries,
        }))
    }

    fn ask_secret(
        &mut self,
        to: To,
        process: Option<u32>,
        id: Id,
        part: Part,
        purpose: Purpose,
    ) -> Result<Option<FromService>, Refusal> {
        let store = self.open_store()?;
        let entry = store.entries().iter().find(|e| e.id == id).ok_or(Refusal::Gone)?;
        let there = match part {
            Part::Password => entry.has(tag::PASSWORD),
            Part::Note => entry.has(tag::NOTE),
            Part::Both => entry.has(tag::PASSWORD) || entry.has(tag::NOTE),
        };
        if !there {
            return Err(Refusal::Gone);
        }
        let name = entry.text(tag::NAME).unwrap_or_default().to_string();
        let about = About { part, ..about(store, entry) };
        self.want(to, process, purpose, about, What::Secret { id, part, name }, REQUEST)
    }

    /// A change takes no yes, but for one: a secret under another name, address
    /// or user name. The prompt names an entry by these, and they have to be the
    /// ones the person gave it, whatever program speaks for the window.
    fn put(&mut self, to: To, process: Option<u32>, p: Put) -> Result<Option<FromService>, Refusal> {
        if let Some(id) = &p.id {
            let store = self.open_store()?;
            let entry = meant(store, id, &p).ok_or(Refusal::Gone)?;
            let stays = |edit: &Edit, t| *edit == Edit::Keep && entry.has(t);
            let part = match (stays(&p.password, tag::PASSWORD), stays(&p.note, tag::NOTE)) {
                (true, true) => Some(Part::Both),
                (true, false) => Some(Part::Password),
                (false, true) => Some(Part::Note),
                (false, false) => None,
            };
            let old = line(entry).fitted();
            let new = [(&old.name, &p.name), (&old.place, &p.place), (&old.user, &p.user)]
                .map(|(old, new)| (old != new).then(|| new.clone()));
            if let Some(part) = part.filter(|_| new.iter().any(Option::is_some)) {
                if store.read_only() {
                    return Err(Refusal::ReadOnly);
                }
                // The prompt says which computer it goes to, whole, or does not ask.
                if new[1].as_ref().is_some_and(|p| host_of(p).len() > HOST_MOST) {
                    return Err(Refusal::TooLong);
                }
                let about = About { part, new, ..about(store, entry) };
                return self.want(to, process, Purpose::Alter, about, What::Put(p), REQUEST);
            }
        }
        self.change(|s| put(s, &p)).map(|id| Some(FromService::Done(Some(id))))
    }

    fn ask_set_up(&mut self, to: To, process: Option<u32>, purpose: Purpose) -> Result<Option<FromService>, Refusal> {
        self.may_set_up(purpose)?;
        self.want(to, process, purpose, About::default(), What::SetUp(purpose), SET_UP)
    }

    /// Whether there is something to make or change now, with someone at the desk.
    pub fn may_set_up(&self, purpose: Purpose) -> Result<(), Refusal> {
        match (purpose, self.state()) {
            _ if !self.rules.desk_unlocked() => Err(Refusal::Closed),
            (Purpose::Make, State::None)
            | (Purpose::Change, State::OtherPassword)
            | (Purpose::Recover, State::OtherMachine) => Ok(()),
            // Nothing is lost by it: the files are put away. Not a newer version's,
            // which that one opens.
            (Purpose::StartAgain, State::Damaged | State::OtherPassword | State::OtherMachine) => Ok(()),
            (Purpose::Make, _) => Err(Refusal::Exists),
            (Purpose::NewKey, _) => match self.open_store_seen()? {
                s if s.read_only() => Err(Refusal::ReadOnly),
                _ => Ok(()),
            },
            (Purpose::AddMissing, _) => match self.open_store_seen()? {
                s if s.read_only() => Err(Refusal::ReadOnly),
                _ => Ok(()),
            },
            // One that opens with the next login password is not in need of it.
            (Purpose::Restore, State::Closed | State::Open) => Err(Refusal::Exists),
            (Purpose::Restore, _) => Ok(()),
            // Whether that version is there is looked at with the version.
            (Purpose::Back, state) if state != State::None => Ok(()),
            _ => Err(Refusal::Gone),
        }
    }

    pub fn want(
        &mut self,
        to: To,
        process: Option<u32>,
        purpose: Purpose,
        about: About,
        what: What,
        most: u64,
    ) -> Result<Option<FromService>, Refusal> {
        let process = process.ok_or(Refusal::NotHere)?;
        let number = self.requests.ask(to, what, now() + most).ok_or(Refusal::Busy)?;
        if self.vdm.send(&Message::Want(Want { number, purpose, process, about })).is_err() {
            let _ = self.requests.refused(number);
            return Err(Refusal::Trouble);
        }
        Ok(None)
    }

    /// One that nobody waits for now: vdm closes its prompt, and the window,
    /// where it is still there, is told why.
    pub fn given_up(&mut self, e: Ended, why: Refusal) {
        let _ = self.vdm.send(&Message::Drop(e.number));
        self.answer(e.to, &FromService::Refused { why, wait: 0 });
    }

    /// Locked between the end of a set-up and vdm's word: it was done, and a
    /// refusal would have the person trust the old recovery key.
    pub fn done_all_the_same(&mut self, e: Ended) {
        let _ = self.vdm.send(&Message::Drop(e.number));
        let answer = self.set_up_answer();
        self.answer(e.to, &answer);
    }

    fn set_up_answer(&mut self) -> FromService {
        match self.added.take() {
            Some(a) => FromService::Added { added: a.added, here: a.here, left: a.left },
            None => FromService::Done(None),
        }
    }

    pub fn granted(&mut self, number: u64) {
        let Some((to, what)) = self.requests.granted(number) else { return };
        let answer = match what {
            What::SetUp(_) | What::From(..) => Ok(self.set_up_answer()),
            What::Secret { id, part, name } => self.secret(&id, part, &name),
            What::Put(p) => self.change(|s| put(s, &p)).map(|id| FromService::Done(Some(id))),
            What::Export { file, counter } => match self.export_granted(to, file, counter) {
                // Its answer comes once it is written.
                Ok(()) => return,
                Err(why) => Err(why),
            },
        };
        self.answer(to, &answer.unwrap_or_else(|why| FromService::Refused { why, wait: 0 }));
    }

    pub fn refused(&mut self, number: u64, why: Refusal, wait: u16) {
        // What went wrong where the store was made says more than that it did.
        let known = self.refused.take_if(|(n, _)| *n == number);
        if let Some(to) = self.requests.refused(number) {
            let why = known.map_or(why, |(_, w)| w);
            self.answer(to, &FromService::Refused { why, wait });
        }
    }

    fn secret(&mut self, id: &Id, part: Part, name: &str) -> Result<FromService, Refusal> {
        let store = self.open_store()?;
        // The entry the prompt named, not one that has its place since.
        let same = |e: &&vergence_keys::Entry| e.id == *id && e.text(tag::NAME).unwrap_or_default() == name;
        store.entries().iter().find(same).ok_or(Refusal::Gone)?;
        let get = |wanted: bool, t| -> Result<Wiping, Refusal> {
            if !wanted {
                return Ok(Wiping::default());
            }
            let secret = store.secret(id, t).map_err(|e| refusal(&e))?;
            Ok(Wiping(secret.map_or(Vec::new(), |s| s.to_vec())))
        };
        let answer = FromService::Secret {
            password: get(part != Part::Note, tag::PASSWORD)?,
            note: get(part != Part::Password, tag::NOTE)?,
        };
        // A time that could not be noted is no reason to refuse; a lock that came
        // while the disk did not answer is.
        match store.with(Save::Use, |s| s.set(id, tag::USED, &seconds())) {
            Err(e @ (Error::Hangs | Error::NotKnown)) => {
                refusal(&e);
                return Err(Refusal::Closed);
            }
            Err(e) if !matches!(e, Error::ReadOnly) => {
                eprintln!("vergence-keys: the time of use was not saved: {e}");
            }
            _ => {}
        }
        // A lock that was heard meanwhile is handled next, and comes before this.
        if self.early.pressed().is_some() { Err(Refusal::Closed) } else { Ok(answer) }
    }

    pub fn answer(&mut self, to: To, m: &FromService) {
        let Some((fd, c)) = self.clients.iter_mut().find(|(_, c)| c.number == to.client) else { return };
        let fd = *fd;
        let Some(w) = c.window() else { return };
        let secret = matches!(m, FromService::Secret { .. });
        w.out.push_back(Out { bytes: m.to_bytes(to.reply), sent: 0, secret });
        if c.flush().is_err() {
            self.gone(fd);
        }
    }

    /// The windows are told when the store is another way than they know.
    pub fn tell_state(&mut self) {
        let checked = |c: &Client| match &c.speaks {
            Speaks::Window(w) if w.check == Check::Yes => Some(w.told),
            _ => None,
        };
        if !self.clients.values().any(|c| checked(c).is_some()) {
            return;
        }
        let now = (self.state(), self.store.as_ref().is_some_and(Store::read_only), self.older);
        let old = self.clients.values().filter(|c| checked(c).is_some_and(|t| t != Some(now)));
        for client in old.map(|c| c.number).collect::<Vec<_>>() {
            if let Some(w) = self.clients.values_mut().find(|c| c.number == client).and_then(Client::window) {
                w.told = Some(now);
            }
            self.answer(To { client, reply: 0 }, &FromService::State { state: now.0, read_only: now.1, older: now.2 });
        }
    }

    /// Secrets nobody has read yet, when the store closes. One already half
    /// sent goes with its connection, and so does half a message to here.
    pub fn wipe_answers(&mut self) {
        let mut cut = Vec::new();
        for (fd, c) in &mut self.clients {
            if let Some(w) = c.window() {
                if w.out.front().is_some_and(|o| o.secret && o.sent > 0) || w.incoming.partly() {
                    cut.push(*fd);
                }
                w.out.retain(|o| !o.secret);
                w.batch = Vec::new();
            }
        }
        cut.into_iter().for_each(|fd| self.gone(fd));
    }

    /// When the first of those that do not read is to be let go.
    pub fn slowest(&self) -> Option<Time> {
        let waits = |c: &Client| if let Speaks::Window(w) = &c.speaks { w.waits } else { None };
        self.clients.values().filter_map(waits).min().map(|t| t + UNREAD)
    }

    pub fn let_go_of_the_slow(&mut self) {
        let late = |c: &Client| matches!(&c.speaks, Speaks::Window(w) if w.waits.is_some_and(|t| now() >= t + UNREAD));
        let slow: Vec<RawFd> = self.clients.iter().filter(|(_, c)| late(c)).map(|(fd, _)| *fd).collect();
        slow.into_iter().for_each(|fd| self.gone(fd));
    }
}
