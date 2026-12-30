//! What the Passwords window and the service say to each other, on the socket
//! the display server speaks on too. The first byte tells them apart.
//!
//! A message is [MARK], a length (four bytes), then a kind, the number of the
//! request it is or answers (four bytes; 0 for news nobody asked for), and its
//! fields. It is read as hostile input: the length is looked at before any
//! memory is set aside, and what is left over is an error.
//!
//! No secret comes with the list. One comes alone, after the person's yes at
//! vdm's prompt, once.

use super::{Purpose, Refusal, State, cut};
use crate::secret::Wiping;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use vergence_protocol::sock;

/// Never a version of the display server's words.
pub const MARK: u8 = 0x57;
pub const VERSION: u8 = 3;
/// The longest message, kind and all.
pub const MOST: usize = 64 << 10;
/// How much of the list goes in one message, about.
const PAGE: usize = 32 << 10;

/// The longest of each, in bytes. The store's file can hold more: another
/// version may have written it, and it is shown cut.
pub const NAME_MOST: usize = 256;
pub const PLACE_MOST: usize = 1024;
pub const USER_MOST: usize = 256;
pub const PASSWORD_MOST: usize = 1024;
pub const NOTE_MOST: usize = 16 << 10;
/// Of a sealed file, in one message.
pub const PART_MOST: usize = 32 << 10;
/// A sealed file.
pub const SEALED_MOST: usize = 17 << 20;
/// Entries brought in together, at most: as many as a store holds.
pub const IMPORT_MOST: usize = 10_000;

pub type Id = [u8; 16];

/// What an entry is for. The numbers are in people's files.
pub mod kind {
    pub const WEB: u16 = 1;
    pub const MACHINE: u16 = 2;
    pub const KEY_PASSPHRASE: u16 = 3;
    pub const NOTE: u16 = 4;
}

/// One line of the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: Id,
    /// One of [kind]'s, or another version's.
    pub kind: u16,
    pub name: String,
    pub place: String,
    pub user: String,
    /// Seconds since 1970; 0 where it is not known.
    pub made: u64,
    pub changed: u64,
    pub used: u64,
    pub has_password: bool,
    pub has_note: bool,
}

/// An older version of the store, known by what is in its file's header.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Older {
    pub counter: u64,
    pub key_id: [u8; 16],
    /// Seconds since 1970.
    pub saved_at: u64,
}

/// What becomes of a secret when an entry is changed: the window never has the
/// old one, so it cannot send it back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Edit {
    #[default]
    Keep,
    Clear,
    Set(Wiping),
}

/// An entry to add, or to change where it has an id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Put {
    pub id: Option<Id>,
    /// When the entry was changed last, as the list had it: one that has been
    /// changed since is not written over. 0 for a new one.
    pub changed: u64,
    pub kind: u16,
    pub name: String,
    pub place: String,
    pub user: String,
    pub password: Edit,
    pub note: Edit,
}

/// Which secret of an entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    #[default]
    Password = 1,
    Note = 2,
    /// Both, for Show.
    Both = 3,
}

impl Part {
    pub fn from_byte(b: u8) -> Option<Part> {
        [Part::Password, Part::Note, Part::Both].into_iter().find(|p| *p as u8 == b)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToService {
    /// First, with this protocol's version.
    Hello(u8),
    /// The list from that place on.
    List(u32),
    Put(Put),
    Remove(Id),
    /// Asks the person, for [Purpose::Show] or [Purpose::Copy].
    Secret {
        id: Id,
        part: Part,
        purpose: Purpose,
    },
    /// What is set up in the prompt, but for [Purpose::Back].
    SetUp(Purpose),
    /// The request of this connection that waits for the person is given up.
    Cancel,
    /// Which older versions there are.
    Older,
    /// Puts that one in the store's place, once the person has said yes.
    Back(Older),
    /// The store's file from there on, for a backup. From 0: as it is now; the
    /// rest is of that same one.
    Sealed(u32),
    /// What was read that way is in a backup, and was looked at there.
    BackedUp,
    /// One of the entries brought in together, the number n of so many: each
    /// once the one before is answered. With the last one all are kept, in one
    /// save, or none.
    Import {
        n: u32,
        of: u32,
        put: Put,
    },
    /// Every entry with its secrets, into the open file that comes beside this:
    /// a new one, empty and the person's alone. Asks the person.
    Export,
    /// A part of a backup, one after the other, each once the one before is
    /// answered. The last one asks the person.
    Restore {
        from: u32,
        of: u32,
        bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromService {
    /// The service's version, to a Hello it takes: this process is the window.
    Hello(u8),
    /// How the store is: after Hello, and at every change.
    State {
        state: State,
        read_only: bool,
        /// It is an older one than was open here last, which nobody asked for.
        older: bool,
    },
    Page {
        /// Another at every change of the store: a list whose pages differ in
        /// it is begun again.
        counter: u64,
        from: u32,
        /// How many entries there are in all.
        of: u32,
        /// When the last backup was made (0: never), and the changes since.
        backed_up: (u64, u32),
        entries: Vec<Entry>,
    },
    /// Done, with the entry's id where one was put.
    Done(Option<Id>),
    Secret {
        password: Wiping,
        note: Wiping,
    },
    Refused {
        why: Refusal,
        wait: u16,
    },
    /// The newest first, and the key id of the store's own file, or zeros
    /// where that cannot be told: another one takes another recovery key.
    Older {
        now: [u8; 16],
        all: Vec<Older>,
    },
    Sealed {
        of: u32,
        bytes: Vec<u8>,
    },
    /// Entries added from a backup, here already, and left out because a newer
    /// version made them.
    Added {
        added: u32,
        here: u32,
        left: u32,
    },
    /// So many entries are in the file and on the disk; and of those, how many
    /// hold more than such a file can say.
    Exported {
        entries: u32,
        partly: u32,
    },
}

#[derive(Debug)]
pub enum Bad {
    Length,
    Kind,
    Text,
}

struct Writer(Wiping);

impl Writer {
    /// Its memory is set aside at once: one that grew would leave a copy.
    fn new(kind: u8, number: u32, room: usize) -> Writer {
        let mut w = Writer(Wiping(Vec::with_capacity(10 + room)));
        w.raw(&[MARK, 0, 0, 0, 0, kind]);
        w.raw(&number.to_le_bytes());
        w
    }

    fn raw(&mut self, b: &[u8]) {
        debug_assert!(self.0.0.capacity() - self.0.0.len() >= b.len());
        self.0.0.extend_from_slice(b);
    }

    fn bytes(&mut self, b: &[u8]) {
        self.raw(&(b.len() as u32).to_le_bytes());
        self.raw(b);
    }

    fn older(&mut self, o: &Older) {
        self.raw(&o.counter.to_le_bytes());
        self.raw(&o.key_id);
        self.raw(&o.saved_at.to_le_bytes());
    }

    fn done(mut self) -> Wiping {
        let len = (self.0.len() - 5) as u32;
        self.0.0[1..5].copy_from_slice(&len.to_le_bytes());
        self.0
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn raw(&mut self, len: usize) -> Result<&'a [u8], Bad> {
        let (head, tail) = self.0.split_at_checked(len).ok_or(Bad::Length)?;
        self.0 = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Bad> {
        Ok(self.raw(N)?.try_into().expect("N bytes"))
    }

    fn byte(&mut self) -> Result<u8, Bad> {
        Ok(self.array::<1>()?[0])
    }

    fn flag(&mut self) -> Result<bool, Bad> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Bad::Kind),
        }
    }

    fn bytes(&mut self, most: usize) -> Result<&'a [u8], Bad> {
        let len = u32::from_le_bytes(self.array()?) as usize;
        if len > most { Err(Bad::Length) } else { self.raw(len) }
    }

    fn text(&mut self, most: usize) -> Result<String, Bad> {
        let t = std::str::from_utf8(self.bytes(most)?).map_err(|_| Bad::Text)?;
        // Each is one line, in the list and in the prompt.
        if t.chars().any(char::is_control) { Err(Bad::Text) } else { Ok(t.to_string()) }
    }

    fn older(&mut self) -> Result<Older, Bad> {
        Ok(Older {
            counter: u64::from_le_bytes(self.array()?),
            key_id: self.array()?,
            saved_at: u64::from_le_bytes(self.array()?),
        })
    }

    fn end(self) -> Result<(), Bad> {
        if self.0.is_empty() { Ok(()) } else { Err(Bad::Length) }
    }
}

fn put_edit(w: &mut Writer, e: &Edit) {
    match e {
        Edit::Keep => w.raw(&[0]),
        Edit::Clear => w.raw(&[1]),
        Edit::Set(b) => {
            w.raw(&[2]);
            w.bytes(b);
        }
    }
}

fn read_edit(r: &mut Reader, most: usize) -> Result<Edit, Bad> {
    match r.byte()? {
        0 => Ok(Edit::Keep),
        1 => Ok(Edit::Clear),
        2 => {
            let b = r.bytes(most)?;
            // Text, as it will be shown.
            std::str::from_utf8(b).map_err(|_| Bad::Text)?;
            Ok(Edit::Set(Wiping(b.to_vec())))
        }
        _ => Err(Bad::Kind),
    }
}

/// An empty id is no entry's.
fn some(id: Id) -> Option<Id> {
    (id != Id::default()).then_some(id)
}

impl Entry {
    fn size(&self) -> usize {
        16 + 2 + 12 + self.name.len() + self.place.len() + self.user.len() + 24 + 2
    }

    /// As it goes over the socket: within the limits, one line each.
    pub fn fitted(mut self) -> Entry {
        for (t, most) in [(&mut self.name, NAME_MOST), (&mut self.place, PLACE_MOST), (&mut self.user, USER_MOST)] {
            if t.len() > most || t.chars().any(char::is_control) {
                let clean: String = t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                *t = cut(&clean, most).to_string();
            }
        }
        self
    }
}

/// How many of these go in one page.
pub fn page(entries: impl Iterator<Item = Entry>) -> Vec<Entry> {
    let mut size = 0;
    entries
        .map(Entry::fitted)
        .take_while(|e| {
            let fits = size < PAGE;
            size += e.size();
            fits
        })
        .collect()
}

impl Put {
    /// As it goes over the socket, about; its text and its secrets.
    pub fn size(&self) -> usize {
        let edit = |e: &Edit| if let Edit::Set(b) = e { b.len() } else { 0 };
        48 + self.name.len() + self.place.len() + self.user.len() + edit(&self.password) + edit(&self.note)
    }

    fn write(&self, w: &mut Writer) {
        w.raw(&self.id.unwrap_or_default());
        w.raw(&self.changed.to_le_bytes());
        w.raw(&self.kind.to_le_bytes());
        for t in [&self.name, &self.place, &self.user] {
            w.bytes(t.as_bytes());
        }
        put_edit(w, &self.password);
        put_edit(w, &self.note);
    }

    fn read(r: &mut Reader) -> Result<Put, Bad> {
        Ok(Put {
            id: some(r.array()?),
            changed: u64::from_le_bytes(r.array()?),
            kind: u16::from_le_bytes(r.array()?),
            name: r.text(NAME_MOST)?,
            place: r.text(PLACE_MOST)?,
            user: r.text(USER_MOST)?,
            password: read_edit(r, PASSWORD_MOST)?,
            note: read_edit(r, NOTE_MOST)?,
        })
    }
}

impl ToService {
    pub fn to_bytes(&self, number: u32) -> Wiping {
        match self {
            ToService::Hello(v) => {
                let mut w = Writer::new(1, number, 1);
                w.raw(&[*v]);
                w.done()
            }
            ToService::List(from) => {
                let mut w = Writer::new(2, number, 4);
                w.raw(&from.to_le_bytes());
                w.done()
            }
            ToService::Put(p) => {
                let mut w = Writer::new(3, number, p.size());
                p.write(&mut w);
                w.done()
            }
            ToService::Import { n, of, put } => {
                let mut w = Writer::new(13, number, 8 + put.size());
                w.raw(&n.to_le_bytes());
                w.raw(&of.to_le_bytes());
                put.write(&mut w);
                w.done()
            }
            ToService::Export => Writer::new(14, number, 0).done(),
            ToService::Remove(id) => {
                let mut w = Writer::new(4, number, 16);
                w.raw(id);
                w.done()
            }
            ToService::Secret { id, part, purpose } => {
                let mut w = Writer::new(5, number, 18);
                w.raw(id);
                w.raw(&[*part as u8, *purpose as u8]);
                w.done()
            }
            ToService::SetUp(purpose) => {
                let mut w = Writer::new(6, number, 1);
                w.raw(&[*purpose as u8]);
                w.done()
            }
            ToService::Cancel => Writer::new(7, number, 0).done(),
            ToService::Older => Writer::new(8, number, 0).done(),
            ToService::Sealed(from) => {
                let mut w = Writer::new(10, number, 4);
                w.raw(&from.to_le_bytes());
                w.done()
            }
            ToService::BackedUp => Writer::new(11, number, 0).done(),
            ToService::Restore { from, of, bytes } => {
                let mut w = Writer::new(12, number, 12 + bytes.len());
                w.raw(&from.to_le_bytes());
                w.raw(&of.to_le_bytes());
                w.bytes(bytes);
                w.done()
            }
            ToService::Back(o) => {
                let mut w = Writer::new(9, number, 32);
                w.older(o);
                w.done()
            }
        }
    }

    /// From what follows the length.
    pub fn parse(body: &[u8]) -> Result<(u32, ToService), Bad> {
        let mut r = Reader(body);
        let (kind, number) = (r.byte()?, u32::from_le_bytes(r.array()?));
        // Which version, or the backup, has to come with it.
        let alone = |p: &Purpose| p.sets_up() && !matches!(p, Purpose::Back | Purpose::Restore | Purpose::AddMissing);
        let m = match kind {
            1 => ToService::Hello(r.byte()?),
            2 => ToService::List(u32::from_le_bytes(r.array()?)),
            3 => ToService::Put(Put::read(&mut r)?),
            13 => ToService::Import {
                n: u32::from_le_bytes(r.array()?),
                of: u32::from_le_bytes(r.array()?),
                put: Put::read(&mut r)?,
            },
            4 => ToService::Remove(r.array()?),
            5 => {
                let id = r.array()?;
                let part = Part::from_byte(r.byte()?).ok_or(Bad::Kind)?;
                // A note is read in the window, not copied: a copy is one secret.
                let fits = |p: &Purpose| match p {
                    Purpose::Show => true,
                    Purpose::Copy => part == Part::Password,
                    _ => false,
                };
                ToService::Secret { id, part, purpose: Purpose::from_byte(r.byte()?).filter(fits).ok_or(Bad::Kind)? }
            }
            6 => ToService::SetUp(Purpose::from_byte(r.byte()?).filter(alone).ok_or(Bad::Kind)?),
            7 => ToService::Cancel,
            14 => ToService::Export,
            8 => ToService::Older,
            9 => ToService::Back(r.older()?),
            10 => ToService::Sealed(u32::from_le_bytes(r.array()?)),
            11 => ToService::BackedUp,
            12 => ToService::Restore {
                from: u32::from_le_bytes(r.array()?),
                of: u32::from_le_bytes(r.array()?),
                bytes: r.bytes(PART_MOST)?.to_vec(),
            },
            _ => return Err(Bad::Kind),
        };
        r.end()?;
        Ok((number, m))
    }
}

impl FromService {
    pub fn to_bytes(&self, number: u32) -> Wiping {
        match self {
            FromService::Hello(v) => {
                let mut w = Writer::new(1, number, 1);
                w.raw(&[*v]);
                w.done()
            }
            FromService::State { state, read_only, older } => {
                let mut w = Writer::new(2, number, 3);
                w.raw(&[*state as u8, u8::from(*read_only), u8::from(*older)]);
                w.done()
            }
            FromService::Sealed { of, bytes } => {
                let mut w = Writer::new(8, number, 8 + bytes.len());
                w.raw(&of.to_le_bytes());
                w.bytes(bytes);
                w.done()
            }
            FromService::Added { added, here, left } => {
                let mut w = Writer::new(9, number, 12);
                [added, here, left].iter().for_each(|n| w.raw(&n.to_le_bytes()));
                w.done()
            }
            FromService::Exported { entries, partly } => {
                let mut w = Writer::new(10, number, 8);
                [entries, partly].iter().for_each(|n| w.raw(&n.to_le_bytes()));
                w.done()
            }
            FromService::Page { counter, from, of, backed_up, entries } => {
                let mut w = Writer::new(3, number, 32 + entries.iter().map(Entry::size).sum::<usize>());
                w.raw(&counter.to_le_bytes());
                w.raw(&from.to_le_bytes());
                w.raw(&of.to_le_bytes());
                w.raw(&backed_up.0.to_le_bytes());
                w.raw(&backed_up.1.to_le_bytes());
                w.raw(&(entries.len() as u32).to_le_bytes());
                for e in entries {
                    w.raw(&e.id);
                    w.raw(&e.kind.to_le_bytes());
                    for t in [&e.name, &e.place, &e.user] {
                        w.bytes(t.as_bytes());
                    }
                    for t in [e.made, e.changed, e.used] {
                        w.raw(&t.to_le_bytes());
                    }
                    w.raw(&[u8::from(e.has_password), u8::from(e.has_note)]);
                }
                w.done()
            }
            FromService::Done(id) => {
                let mut w = Writer::new(4, number, 16);
                w.raw(&id.unwrap_or_default());
                w.done()
            }
            FromService::Secret { password, note } => {
                let mut w = Writer::new(5, number, 8 + password.len() + note.len());
                w.bytes(password);
                w.bytes(note);
                w.done()
            }
            FromService::Refused { why, wait } => {
                let mut w = Writer::new(6, number, 3);
                w.raw(&[*why as u8]);
                w.raw(&wait.to_le_bytes());
                w.done()
            }
            FromService::Older { now, all } => {
                let mut w = Writer::new(7, number, 17 + 32 * all.len());
                w.raw(now);
                w.raw(&[all.len() as u8]);
                all.iter().for_each(|o| w.older(o));
                w.done()
            }
        }
    }

    pub fn parse(body: &[u8]) -> Result<(u32, FromService), Bad> {
        let mut r = Reader(body);
        let (kind, number) = (r.byte()?, u32::from_le_bytes(r.array()?));
        let m = match kind {
            1 => FromService::Hello(r.byte()?),
            2 => FromService::State {
                state: State::from_byte(r.byte()?).ok_or(Bad::Kind)?,
                read_only: r.flag()?,
                older: r.flag()?,
            },
            3 => {
                let counter = u64::from_le_bytes(r.array()?);
                let (from, of) = (u32::from_le_bytes(r.array()?), u32::from_le_bytes(r.array()?));
                let backed_up = (u64::from_le_bytes(r.array()?), u32::from_le_bytes(r.array()?));
                let count = u32::from_le_bytes(r.array()?);
                let mut entries = Vec::new();
                for _ in 0..count {
                    entries.push(Entry {
                        id: r.array()?,
                        kind: u16::from_le_bytes(r.array()?),
                        name: r.text(NAME_MOST)?,
                        place: r.text(PLACE_MOST)?,
                        user: r.text(USER_MOST)?,
                        made: u64::from_le_bytes(r.array()?),
                        changed: u64::from_le_bytes(r.array()?),
                        used: u64::from_le_bytes(r.array()?),
                        has_password: r.flag()?,
                        has_note: r.flag()?,
                    });
                }
                FromService::Page { counter, from, of, backed_up, entries }
            }
            4 => FromService::Done(some(r.array()?)),
            5 => {
                FromService::Secret { password: Wiping(r.bytes(MOST)?.to_vec()), note: Wiping(r.bytes(MOST)?.to_vec()) }
            }
            6 => FromService::Refused {
                why: Refusal::from_byte(r.byte()?).ok_or(Bad::Kind)?,
                wait: u16::from_le_bytes(r.array()?),
            },
            8 => FromService::Sealed { of: u32::from_le_bytes(r.array()?), bytes: r.bytes(PART_MOST)?.to_vec() },
            9 => FromService::Added {
                added: u32::from_le_bytes(r.array()?),
                here: u32::from_le_bytes(r.array()?),
                left: u32::from_le_bytes(r.array()?),
            },
            10 => FromService::Exported {
                entries: u32::from_le_bytes(r.array()?),
                partly: u32::from_le_bytes(r.array()?),
            },
            7 => FromService::Older {
                now: r.array()?,
                all: (0..r.byte()?).map(|_| r.older()).collect::<Result<_, _>>()?,
            },
            _ => return Err(Bad::Kind),
        };
        r.end()?;
        Ok((number, m))
    }
}

/// One message as it comes in, however it is cut up on the way.
#[derive(Default)]
pub struct Incoming {
    head: [u8; 5],
    got: usize,
    body: Wiping,
}

impl Incoming {
    /// With the [MARK] read already.
    pub fn marked() -> Incoming {
        Incoming { head: [MARK, 0, 0, 0, 0], got: 1, body: Wiping::default() }
    }

    /// Some of a message's body is here, and not all.
    pub fn partly(&self) -> bool {
        self.got > self.head.len()
    }

    /// Reads once from what has something to read. A whole message's body, or
    /// None while it is not whole. The end, or a length no message has: an error.
    pub fn read(&mut self, from: &mut impl Read) -> io::Result<Option<Wiping>> {
        let bad = |what| io::Error::new(io::ErrorKind::InvalidData, what);
        let head = self.head.len();
        let n = if self.got < head {
            from.read(&mut self.head[self.got..])?
        } else {
            from.read(&mut self.body.0[self.got - head..])?
        };
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.got += n;
        if self.head[0] != MARK {
            return Err(bad("not the window's"));
        }
        if self.got == head {
            let len = u32::from_le_bytes(self.head[1..].try_into().expect("4 bytes")) as usize;
            if !(5..=MOST).contains(&len) {
                return Err(bad("a message's length"));
            }
            self.body = Wiping(vec![0; len]);
        }
        if self.got < head || self.got < head + self.body.len() {
            return Ok(None);
        }
        self.got = 0;
        Ok(Some(std::mem::take(&mut self.body)))
    }
}

/// Reads a socket and keeps the open files that come beside the bytes.
pub struct WithFiles<'a> {
    pub from: &'a UnixStream,
    pub files: &'a mut VecDeque<OwnedFd>,
}

impl Read for WithFiles<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        sock::recv_with_fds(self.from, buf, self.files, sock::MAX_FDS)
    }
}

/// The window's end. Reading and writing wait; the socket is one to clone for
/// a thread that reads.
pub struct Link {
    stream: UnixStream,
    incoming: Incoming,
}

impl Link {
    /// Connects and says hello. What comes back is read with [Link::read].
    pub fn connect(socket: &std::path::Path) -> io::Result<Link> {
        let mut link = Link { stream: UnixStream::connect(socket)?, incoming: Incoming::default() };
        link.say(0, &ToService::Hello(VERSION))?;
        Ok(link)
    }

    pub fn stream(&self) -> &UnixStream {
        &self.stream
    }

    pub fn say(&mut self, number: u32, m: &ToService) -> io::Result<()> {
        self.stream.write_all(&m.to_bytes(number))
    }

    /// With an open file beside it.
    pub fn hand(&mut self, number: u32, m: &ToService, file: &impl AsRawFd) -> io::Result<()> {
        sock::send_all(&self.stream, &m.to_bytes(number), &[file.as_raw_fd()])
    }

    pub fn read(&mut self) -> io::Result<(u32, FromService)> {
        loop {
            match self.incoming.read(&mut self.stream) {
                Ok(Some(body)) => {
                    return FromService::parse(&body)
                        .map_err(|b| io::Error::new(io::ErrorKind::InvalidData, format!("{b:?}")));
                }
                Ok(None) => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put() -> Put {
        Put {
            id: Some([3; 16]),
            changed: 1_800_000_000,
            kind: 1,
            name: "Example Shop".into(),
            place: "https://shop.example".into(),
            user: "émile".into(),
            password: Edit::Set(Wiping(b"secret".to_vec())),
            note: Edit::Clear,
        }
    }

    fn entry(n: usize) -> Entry {
        Entry {
            id: (n as u128 + 1).to_le_bytes(),
            kind: 2,
            name: format!("name {n}"),
            place: "p".repeat(500),
            user: "u".into(),
            made: 1,
            changed: 2,
            used: 3,
            has_password: true,
            has_note: n.is_multiple_of(2),
        }
    }

    fn older(n: u64) -> Older {
        Older { counter: n, key_id: [n as u8; 16], saved_at: 1 << 33 }
    }

    fn asks() -> Vec<ToService> {
        vec![
            ToService::Hello(1),
            ToService::List(7),
            ToService::Put(put()),
            ToService::Put(Put::default()),
            ToService::Remove([9; 16]),
            ToService::Secret { id: [1; 16], part: Part::Both, purpose: Purpose::Show },
            ToService::Secret { id: [1; 16], part: Part::Password, purpose: Purpose::Copy },
            ToService::SetUp(Purpose::Make),
            ToService::SetUp(Purpose::Change),
            ToService::SetUp(Purpose::Recover),
            ToService::SetUp(Purpose::NewKey),
            ToService::Cancel,
            ToService::Older,
            ToService::Back(older(1)),
            ToService::Sealed(70_000),
            ToService::BackedUp,
            ToService::Restore { from: 0, of: 3, bytes: vec![1, 2, 3] },
            ToService::Import { n: 1, of: 2, put: Put { id: None, ..put() } },
            ToService::Export,
        ]
    }

    fn answers() -> Vec<FromService> {
        vec![
            FromService::Hello(1),
            FromService::State { state: State::Open, read_only: true, older: false },
            FromService::Page { counter: 5, from: 1, of: 3, backed_up: (9, 2), entries: vec![entry(1), entry(2)] },
            FromService::Done(None),
            FromService::Done(Some([4; 16])),
            FromService::Secret { password: Wiping(b"p".to_vec()), note: Wiping::default() },
            FromService::Refused { why: Refusal::Wait, wait: 300 },
            FromService::Sealed { of: 3, bytes: vec![1, 2, 3] },
            FromService::Added { added: 1, here: 2, left: 3 },
            FromService::Exported { entries: 212, partly: 1 },
            FromService::Older { now: [0; 16], all: vec![] },
            FromService::Older { now: [3; 16], all: vec![older(3), older(2)] },
        ]
    }

    #[test]
    fn comes_back() {
        for (n, m) in asks().into_iter().enumerate() {
            let b = m.to_bytes(n as u32);
            assert_eq!(ToService::parse(&b[5..]).unwrap(), (n as u32, m));
        }
        for (n, m) in answers().into_iter().enumerate() {
            let b = m.to_bytes(n as u32);
            assert_eq!(FromService::parse(&b[5..]).unwrap(), (n as u32, m));
        }
    }

    #[test]
    fn however_it_is_cut_up() {
        let all: Vec<u8> = asks().iter().flat_map(|m| m.to_bytes(1).to_vec()).collect();
        for step in [1, 3, 7, 1000] {
            let (mut i, mut got) = (Incoming::default(), Vec::new());
            for part in all.chunks(step) {
                let mut part = part;
                while !part.is_empty() {
                    got.extend(i.read(&mut part).unwrap().map(|b| ToService::parse(&b).unwrap().1));
                }
            }
            assert_eq!(got, asks());
        }
    }

    #[test]
    fn a_length_is_looked_at_first() {
        for len in [0, 4, MOST as u32 + 1, u32::MAX] {
            let head = [&[MARK][..], &len.to_le_bytes()].concat();
            assert!(Incoming::default().read(&mut &head[..]).is_err(), "{len}");
        }
        assert!(Incoming::default().read(&mut &[1u8, 1][..]).is_err(), "the display server's words");
        assert!(Incoming::default().read(&mut &[][..]).is_err());
    }

    #[test]
    fn what_is_not_one_line_is_refused_or_made_one() {
        for bad in ["two\nlines", "a\u{1b}[31m"] {
            let b = ToService::Put(Put { name: bad.into(), ..put() }).to_bytes(1);
            assert!(ToService::parse(&b[5..]).is_err());
        }
        let e = Entry { name: "a\nb".into(), user: "é".repeat(300), ..entry(1) }.fitted();
        assert_eq!((e.name.as_str(), e.user.len()), ("a b", USER_MOST));
        let long = ToService::Put(Put { name: "x".repeat(NAME_MOST + 1), ..put() }).to_bytes(1);
        assert!(ToService::parse(&long[5..]).is_err());
    }

    #[test]
    fn a_page_fits_a_message() {
        let widest = Entry {
            name: "n".repeat(NAME_MOST),
            place: "p".repeat(PLACE_MOST),
            user: "u".repeat(USER_MOST),
            ..entry(1)
        };
        for entries in [page((0..10_000).map(entry)), page(std::iter::repeat_n(widest, 1000))] {
            assert!(entries.len() > 10);
            let b = FromService::Page { counter: 1, from: 0, of: 10_000, backed_up: (0, 0), entries: entries.clone() }
                .to_bytes(1);
            assert!(b.len() - 5 <= MOST);
            assert!(
                matches!(FromService::parse(&b[5..]), Ok((1, FromService::Page { entries: e, .. })) if e == entries)
            );
        }
        let bytes = vec![1; PART_MOST];
        assert!(ToService::Restore { from: 0, of: 1, bytes: bytes.clone() }.to_bytes(1).len() - 5 <= MOST);
        assert!(FromService::Sealed { of: 1, bytes }.to_bytes(1).len() - 5 <= MOST);
        // The longest secret and the longest entry too.
        let set = |n| Edit::Set(Wiping(vec![b'x'; n]));
        let p = Put { password: set(PASSWORD_MOST), note: set(NOTE_MOST), ..put() };
        assert!(ToService::Put(p).to_bytes(1).len() - 5 <= MOST);
    }

    #[test]
    fn fuzz_window() {
        let mut rng = vergence_fuzz::Rng::new(0x7769_6e64);
        let good: Vec<Wiping> =
            asks().iter().map(|m| m.to_bytes(1)).chain(answers().iter().map(|m| m.to_bytes(1))).collect();
        for _ in 0..vergence_fuzz::iters(30_000) {
            let mut data = good[rng.below(good.len())][5..].to_vec();
            for _ in 0..=rng.below(3) {
                vergence_fuzz::mutate_once(&mut rng, &mut data);
            }
            vergence_fuzz::trying("keys-window", &data);
            if let Ok((n, m)) = ToService::parse(&data) {
                assert_eq!(ToService::parse(&m.to_bytes(n)[5..]).unwrap(), (n, m));
            }
            if let Ok((n, m)) = FromService::parse(&data) {
                assert_eq!(FromService::parse(&m.to_bytes(n)[5..]).unwrap(), (n, m));
            }
        }
    }
}
