//! One mail account kept on this computer.
//!
//! An account's folder holds three things:
//!
//! ```text
//! <account>/
//!     account.db      where each message belongs, and what a list shows
//!     messages/       the messages themselves, as they came, never changed
//!     staging/        messages still arriving
//! ```
//!
//! **The files are the mail; the database is its order.** A message file
//! is the exact bytes a server gave, under a random name, written once.
//! The database says which folder each is in, its number on the server,
//! its flags, and the few fields a list of messages shows, so that opening
//! a folder opens no message. It also holds what exists nowhere else, so
//! it is not a cache: it is flushed at every commit (vergence-sqlite) and
//! belongs in every backup beside the files. Because the files never
//! change, a backup of them only ever takes the new ones.
//!
//! **A message is written before it is recorded** (files.rs): into
//! `staging/`, flushed, linked into `messages/` under its lasting name,
//! that folder flushed, and only then one transaction says it exists.
//! Stopped anywhere, the database never names a file that is not whole.
//! What can be left behind is a whole file the database does not know,
//! which is kept and reported ([`Store::check`]) and never removed by
//! itself: it may be the only copy of something.
//!
//! **A message's reference is its row's number** ([`MessageId`]), given
//! once and never used again. It stays the same when the message moves to
//! another folder or the server renumbers it, so that a task or a reply
//! may point at a message for good.
//!
//! The fields a list shows come from vergence-mime's confined helper
//! ([`Summarize`]); a message it cannot read is kept all the same, and
//! listed as one that cannot be read.
//!
//! Nothing here knows a mail server's language: a caller that does tells
//! the store what it learned. One [`Store`] per account writes.
//!
//! Start reading: [`Store::open`], [`Store::incoming`] and [`Store::keep`],
//! then [`Store::check`].
//!
//! Rule: a message file is never opened for writing after [`Store::keep`],
//! and never removed except with its row ([`Store::remove`]).

mod files;
mod schema;

use std::io::Read;
use std::path::{Path, PathBuf};

use vergence_mime::helper::Reading;
use vergence_sqlite::{Db, Value};
use vergence_types::sha256::sha256;

pub use files::Incoming;

/// How much of a message's text a list is given.
pub const PREVIEW: usize = 200;

#[derive(Debug)]
pub enum Error {
    Db(vergence_sqlite::Error),
    Io(std::io::Error),
    /// The account was last written by a newer Vergence than this one.
    Newer,
    /// No such folder or message.
    NotFound,
    /// A message file is not what the database says it is.
    Damaged(MessageId),
}

impl Error {
    /// The disk is full: nothing was half done; make room and try again.
    pub fn is_full(&self) -> bool {
        match self {
            Error::Db(e) => e.is_full(),
            // ENOSPC and EDQUOT.
            Error::Io(e) => matches!(e.raw_os_error(), Some(28 | 122)),
            _ => false,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Db(e) => write!(f, "the mail database: {e}"),
            Error::Io(e) => write!(f, "the mail folder: {e}"),
            Error::Newer => write!(f, "this mail was last used by a newer Vergence"),
            Error::NotFound => write!(f, "no such folder or message"),
            Error::Damaged(id) => write!(f, "message {} is damaged on the disk", id.0),
        }
    }
}

impl std::error::Error for Error {}

impl From<vergence_sqlite::Error> for Error {
    fn from(e: vergence_sqlite::Error) -> Error {
        Error::Db(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A folder of the account, by its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FolderId(pub i64);

/// A message's lasting reference on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MessageId(pub i64);

/// What a folder is for, where the server says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Plain,
    Inbox,
    Sent,
    Drafts,
    Trash,
    Junk,
    Archive,
}

const ROLES: [Role; 7] = [Role::Plain, Role::Inbox, Role::Sent, Role::Drafts, Role::Trash, Role::Junk, Role::Archive];

/// A message's standard flags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub seen: bool,
    pub answered: bool,
    pub flagged: bool,
    pub deleted: bool,
    pub draft: bool,
}

impl Flags {
    fn bits(self) -> i64 {
        [self.seen, self.answered, self.flagged, self.deleted, self.draft]
            .iter()
            .enumerate()
            .map(|(i, on)| (*on as i64) << i)
            .sum()
    }

    fn from_bits(b: i64) -> Flags {
        let on = |i: u32| b >> i & 1 == 1;
        Flags { seen: on(0), answered: on(1), flagged: on(2), deleted: on(3), draft: on(4) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: FolderId,
    /// Its whole name on the server, as text.
    pub name: String,
    /// What divides the levels of its name there ("/" or "."), if anything.
    pub delimiter: String,
    pub role: Role,
    /// The server's numbering of this folder; None until it has been asked.
    pub uidvalidity: Option<u32>,
    pub uidnext: Option<u32>,
    pub highestmodseq: Option<u64>,
}

/// Where and as what a message is recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival<'a> {
    pub folder: FolderId,
    /// Its number in that folder on the server; None for one only here.
    pub uid: Option<u32>,
    pub flags: Flags,
    /// The server's other flags for it, separated by spaces.
    pub keywords: &'a str,
    /// When the server received it, seconds since 1970.
    pub internal_date: i64,
}

/// A message as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: MessageId,
    pub folder: FolderId,
    pub uid: Option<u32>,
    /// Its contents are here; false while only its headers are known.
    pub has_body: bool,
    pub size: u64,
    pub internal_date: i64,
    pub flags: Flags,
    pub keywords: String,
    /// False when the reader could make nothing of it.
    pub readable: bool,
    pub from_name: String,
    pub from_address: String,
    /// Those it was sent to, names or addresses, separated by ", ".
    pub recipients: String,
    pub subject: String,
    /// The date the message itself gives.
    pub date: Option<i64>,
    pub message_id: Option<String>,
    pub preview: String,
    pub attachments: u32,
}

const ROW: &str = "id, folder, uid, file IS NOT NULL, size, internal_date, flags, keywords, readable, from_name, \
                   from_address, recipients, subject, date, message_id, preview, attachments";

fn row(s: &vergence_sqlite::Statement) -> Row {
    Row {
        id: MessageId(s.int(0).unwrap_or_default()),
        folder: FolderId(s.int(1).unwrap_or_default()),
        uid: s.int(2).and_then(|u| u32::try_from(u).ok()),
        has_body: s.int(3) == Some(1),
        size: s.int(4).unwrap_or_default().max(0) as u64,
        internal_date: s.int(5).unwrap_or_default(),
        flags: Flags::from_bits(s.int(6).unwrap_or_default()),
        keywords: s.text(7).unwrap_or_default(),
        readable: s.int(8) == Some(1),
        from_name: s.text(9).unwrap_or_default(),
        from_address: s.text(10).unwrap_or_default(),
        recipients: s.text(11).unwrap_or_default(),
        subject: s.text(12).unwrap_or_default(),
        date: s.int(13),
        message_id: s.text(14),
        preview: s.text(15).unwrap_or_default(),
        attachments: s.int(16).unwrap_or_default().max(0) as u32,
    }
}

/// Whatever reads a message for its list fields. In a program this is
/// vergence-mime's confined helper; None when it could not read one.
pub trait Summarize {
    fn summarize(&mut self, raw: &[u8]) -> Option<Reading>;
}

impl Summarize for vergence_mime::helper::Reader {
    fn summarize(&mut self, raw: &[u8]) -> Option<Reading> {
        self.read(raw, PREVIEW).ok()
    }
}

/// The list's fields of a message, for its row.
struct Fields {
    readable: bool,
    from_name: String,
    from_address: String,
    recipients: String,
    subject: String,
    date: Option<i64>,
    message_id: Option<String>,
    in_reply_to: String,
    references: String,
    preview: String,
    attachments: i64,
}

impl Fields {
    fn of(reading: Option<Reading>) -> Fields {
        let Some(Reading { message, preview }) = reading else {
            return Fields {
                readable: false,
                from_name: String::new(),
                from_address: String::new(),
                recipients: String::new(),
                subject: String::new(),
                date: None,
                message_id: None,
                in_reply_to: String::new(),
                references: String::new(),
                preview: String::new(),
                attachments: 0,
            };
        };
        let s = &message.summary;
        let from = s.from.first().or(s.sender.first());
        let shown = |a: &vergence_mime::Address| if a.name.is_empty() { a.mailbox.clone() } else { a.name.clone() };
        // Enough for a list; the message itself has them all.
        let recipients = s.to.iter().chain(&s.cc).take(20).map(shown).collect::<Vec<_>>().join(", ");
        Fields {
            readable: true,
            from_name: from.map(|a| a.name.clone()).unwrap_or_default(),
            from_address: from.map(|a| a.mailbox.clone()).unwrap_or_default(),
            recipients,
            subject: s.subject.clone(),
            date: s.date.map(|d| d.secs),
            message_id: s.message_id.clone(),
            in_reply_to: s.in_reply_to.join(" "),
            references: s.references.join(" "),
            preview,
            attachments: message.attachments().len() as i64,
        }
    }

    fn values(&self) -> [Value<'_>; 11] {
        [
            self.readable.into(),
            self.from_name.as_str().into(),
            self.from_address.as_str().into(),
            self.recipients.as_str().into(),
            self.subject.as_str().into(),
            self.date.into(),
            self.message_id.as_deref().into(),
            self.in_reply_to.as_str().into(),
            self.references.as_str().into(),
            self.preview.as_str().into(),
            self.attachments.into(),
        ]
    }
}

const FIELDS: &str = "readable = ?, from_name = ?, from_address = ?, recipients = ?, subject = ?, date = ?, \
                      message_id = ?, in_reply_to = ?, refs = ?, preview = ?, attachments = ?";

/// What [`Store::check`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Messages whose file is gone: now waiting for their contents again.
    pub missing: Vec<MessageId>,
    /// Messages whose file is not what was written: likewise, and the file
    /// left where it is, among `unknown`.
    pub damaged: Vec<MessageId>,
    /// Whole message files the database does not know, by name: an arrival
    /// that was stopped before it was recorded, or a database that was
    /// lost. Kept; see [`Store::adopt`].
    pub unknown: Vec<String>,
    /// Anything else found among the message files: not ours, left alone.
    pub other: Vec<PathBuf>,
    /// Unfinished arrivals removed from staging.
    pub unfinished: usize,
}

impl Report {
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.damaged.is_empty() && self.unknown.is_empty() && self.other.is_empty()
    }
}

/// An account's mail on this computer, open for writing.
pub struct Store {
    dir: PathBuf,
    db: Db,
    reader: Box<dyn Summarize + Send>,
}

impl Store {
    /// The account kept in `dir`, made if it is not there: the folder and
    /// everything in it the person's alone. Arrivals a last run left
    /// unfinished are cleared away.
    pub fn open(dir: &Path, reader: Box<dyn Summarize + Send>) -> Result<Store> {
        files::private_dir(dir)?;
        files::private_dir(&dir.join(files::MESSAGES))?;
        files::private_dir(&dir.join(files::STAGING))?;
        let mut db = Db::open(&dir.join("account.db"))?;
        schema::bring_up_to_date(&mut db)?;
        let store = Store { dir: dir.to_path_buf(), db, reader };
        store.clear_staging()?;
        Ok(store)
    }

    fn clear_staging(&self) -> Result<usize> {
        let mut removed = 0;
        for e in std::fs::read_dir(self.dir.join(files::STAGING))? {
            let path = e?.path();
            // Only what this wrote: anything else there is not ours to remove.
            let ours = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(files::PART));
            if ours.is_some_and(files::is_name) {
                std::fs::remove_file(&path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    // ---- folders ----

    /// The folder of this name, made if the account has none, with what the
    /// server says of it now.
    pub fn folder_named(&mut self, name: &str, delimiter: &str, role: Role) -> Result<FolderId> {
        let role = ROLES.iter().position(|r| *r == role).unwrap_or(0) as i64;
        self.db.run(
            "INSERT INTO folder (name, delimiter, role) VALUES (?, ?, ?) \
             ON CONFLICT (name) DO UPDATE SET delimiter = excluded.delimiter, role = excluded.role",
            &[name.into(), delimiter.into(), role.into()],
        )?;
        let id = self.db.one_int("SELECT id FROM folder WHERE name = ?", &[name.into()])?;
        id.map(FolderId).ok_or(Error::NotFound)
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut s = self.db.prepare(
            "SELECT id, name, delimiter, role, uidvalidity, uidnext, highestmodseq FROM folder ORDER BY name",
        )?;
        let mut out = Vec::new();
        while s.step()? {
            out.push(Folder {
                id: FolderId(s.int(0).unwrap_or_default()),
                name: s.text(1).unwrap_or_default(),
                delimiter: s.text(2).unwrap_or_default(),
                role: ROLES.get(s.int(3).unwrap_or_default() as usize).copied().unwrap_or(Role::Plain),
                uidvalidity: s.int(4).and_then(|v| u32::try_from(v).ok()),
                uidnext: s.int(5).and_then(|v| u32::try_from(v).ok()),
                highestmodseq: s.int(6).map(|v| v as u64),
            });
        }
        Ok(out)
    }

    pub fn folder(&self, id: FolderId) -> Result<Folder> {
        self.folders()?.into_iter().find(|f| f.id == id).ok_or(Error::NotFound)
    }

    /// What the server says of a folder's numbering now. If it has given
    /// the folder a new numbering (its UIDVALIDITY changed), every number
    /// this computer holds for the folder means nothing any more: they are
    /// forgotten in the same step, the messages kept, so that no old number
    /// can ever be used on the server again. True when that happened; the
    /// caller then matches the messages to the server's afresh
    /// ([`Store::unnumbered`]).
    pub fn numbering(
        &mut self,
        folder: FolderId,
        uidvalidity: u32,
        uidnext: Option<u32>,
        highestmodseq: Option<u64>,
    ) -> Result<bool> {
        self.db.transaction(|db| {
            let mut s = db.prepare("SELECT uidvalidity FROM folder WHERE id = ?")?;
            s.bind(&[folder.0.into()])?;
            if !s.step()? {
                return Err(Error::NotFound);
            }
            let renumbered = s.int(0).is_some_and(|old| old != uidvalidity as i64);
            drop(s);
            if renumbered {
                db.run("UPDATE message SET uid = NULL WHERE folder = ?", &[folder.0.into()])?;
            }
            db.run(
                "UPDATE folder SET uidvalidity = ?, uidnext = ?, highestmodseq = ? WHERE id = ?",
                &[
                    (uidvalidity as i64).into(),
                    uidnext.map(|v| v as i64).into(),
                    highestmodseq.map(|v| v as i64).into(),
                    folder.0.into(),
                ],
            )?;
            Ok(renumbered)
        })
    }

    /// A folder and every message in it removed (the server no longer has
    /// the folder).
    pub fn remove_folder(&mut self, folder: FolderId) -> Result<()> {
        let ids = self.ids_where("folder = ?", folder.0)?;
        self.remove(&ids)?;
        self.db.run("DELETE FROM folder WHERE id = ?", &[folder.0.into()])?;
        Ok(())
    }

    // ---- messages coming in ----

    /// A place to write a message's bytes as they arrive. Dropped without
    /// [`Store::keep`], nothing of it stays.
    pub fn incoming(&self) -> Result<Incoming> {
        Ok(Incoming::start(&self.dir)?)
    }

    /// The message written to `incoming` is kept, and recorded as `arrival`
    /// says. If the folder already has a message of that number with its
    /// contents, this one is dropped and that one's reference given: asking
    /// the server twice changes nothing.
    pub fn keep(&mut self, mut incoming: Incoming, arrival: &Arrival) -> Result<MessageId> {
        // 1. On the disk, under its staging name.
        let file = incoming.file.take().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
        file.sync_all()?;
        drop(file);
        self.stop_point("written");

        // What was written, read back: its sum is of what the disk has.
        let mut raw = Vec::with_capacity(incoming.bytes as usize);
        std::fs::File::open(&incoming.path)?.read_to_end(&mut raw)?;
        let sum = sha256(&raw);
        let fields =
            Fields::of((raw.len() <= vergence_mime::wire::MOST_MESSAGE).then(|| self.reader.summarize(&raw)).flatten());

        // 2. Under its lasting name. A link never replaces what is there.
        let kept = files::kept(&self.dir, &incoming.name);
        let sub = kept.parent().expect("a folder above it");
        if !sub.is_dir() {
            files::private_dir(sub)?;
            files::sync_dir(&self.dir.join(files::MESSAGES))?;
        }
        std::fs::hard_link(&incoming.path, &kept)?;
        self.stop_point("linked");
        std::fs::remove_file(&incoming.path)?;
        files::sync_dir(sub)?;
        self.stop_point("named");

        // 3. Recorded, in one step.
        let name = incoming.name.clone();
        let size = raw.len() as i64;
        let recorded = self.db.transaction(|db| -> Result<(MessageId, bool)> {
            let existing = match arrival.uid {
                Some(uid) => {
                    let mut s = db.prepare("SELECT id, file IS NOT NULL FROM message WHERE folder = ? AND uid = ?")?;
                    s.bind(&[arrival.folder.0.into(), (uid as i64).into()])?;
                    s.step()?.then(|| (MessageId(s.int(0).unwrap_or_default()), s.int(1) == Some(1)))
                }
                None => None,
            };
            let mut values: Vec<Value> = vec![
                name.as_str().into(),
                size.into(),
                sum[..].into(),
                arrival.internal_date.into(),
                arrival.flags.bits().into(),
                arrival.keywords.into(),
            ];
            values.extend(fields.values());
            match existing {
                // Here already, whole: the new copy is not needed.
                Some((id, true)) => Ok((id, false)),
                // Its headers were known; now its contents are.
                Some((id, false)) => {
                    values.push(id.0.into());
                    db.run(
                        &format!(
                            "UPDATE message SET file = ?, size = ?, sha256 = ?, internal_date = ?, flags = ?, \
                             keywords = ?, {FIELDS} WHERE id = ?"
                        ),
                        &values,
                    )?;
                    Ok((id, true))
                }
                None => {
                    values.push(arrival.folder.0.into());
                    values.push(arrival.uid.map(|u| u as i64).into());
                    db.run(
                        "INSERT INTO message (file, size, sha256, internal_date, flags, keywords, readable, from_name, \
                         from_address, recipients, subject, date, message_id, in_reply_to, refs, preview, \
                         attachments, folder, uid) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                        &values,
                    )?;
                    Ok((MessageId(db.last_insert_rowid()), true))
                }
            }
        });
        self.stop_point("recorded");
        match recorded {
            Ok((id, true)) => Ok(id),
            Ok((id, false)) => {
                let _ = std::fs::remove_file(&kept);
                Ok(id)
            }
            Err(e) => {
                // Not recorded, and we are still here to say so: the caller
                // has the error and will ask the server again, so this copy
                // would only be one the database never knows.
                let _ = std::fs::remove_file(&kept);
                Err(e)
            }
        }
    }

    /// A message whose headers have come and whose contents have not yet:
    /// recorded so that a list can show it at once. `headers` is its header
    /// block as the server gave it, `size` what the server says the whole
    /// message is. One of that number already recorded is left as it is.
    pub fn expect(&mut self, arrival: &Arrival, size: u64, headers: &[u8]) -> Result<MessageId> {
        let uid = arrival.uid.ok_or(Error::NotFound)? as i64;
        if let Some(id) = self
            .db
            .one_int("SELECT id FROM message WHERE folder = ? AND uid = ?", &[arrival.folder.0.into(), uid.into()])?
        {
            return Ok(MessageId(id));
        }
        let fields = Fields::of(self.reader.summarize(headers));
        let mut values: Vec<Value> = vec![
            (size as i64).into(),
            arrival.internal_date.into(),
            arrival.flags.bits().into(),
            arrival.keywords.into(),
        ];
        values.extend(fields.values());
        values.push(arrival.folder.0.into());
        values.push(uid.into());
        self.db.run(
            "INSERT INTO message (size, internal_date, flags, keywords, readable, from_name, from_address, recipients, \
             subject, date, message_id, in_reply_to, refs, preview, attachments, folder, uid) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            &values,
        )?;
        Ok(MessageId(self.db.last_insert_rowid()))
    }

    // ---- what the server says changed ----

    pub fn set_flags(&mut self, id: MessageId, flags: Flags, keywords: &str) -> Result<()> {
        match self.db.run(
            "UPDATE message SET flags = ?, keywords = ? WHERE id = ?",
            &[flags.bits().into(), keywords.into(), id.0.into()],
        )? {
            0 => Err(Error::NotFound),
            _ => Ok(()),
        }
    }

    /// A message is in another folder now, under a new number there (None
    /// until the server has said it). Its reference and its file stay.
    pub fn moved(&mut self, id: MessageId, to: FolderId, uid: Option<u32>) -> Result<()> {
        match self.db.run(
            "UPDATE message SET folder = ?, uid = ? WHERE id = ?",
            &[to.0.into(), uid.map(|u| u as i64).into(), id.0.into()],
        )? {
            0 => Err(Error::NotFound),
            _ => Ok(()),
        }
    }

    /// A message this computer holds is the server's number `uid` in its
    /// folder: said after a folder was renumbered, for each one matched.
    pub fn numbered(&mut self, id: MessageId, uid: u32) -> Result<()> {
        match self.db.run("UPDATE message SET uid = ? WHERE id = ?", &[(uid as i64).into(), id.0.into()])? {
            0 => Err(Error::NotFound),
            _ => Ok(()),
        }
    }

    /// Messages removed for good (the server no longer has them): their
    /// rows in one step, then their files. Stopped between the two, the
    /// files are ones the database does not know, which [`Store::check`]
    /// reports.
    pub fn remove(&mut self, ids: &[MessageId]) -> Result<()> {
        let names = self.db.transaction(|db| -> Result<Vec<String>> {
            let mut names = Vec::new();
            let mut ask = db.prepare("SELECT file FROM message WHERE id = ?")?;
            let mut del = db.prepare("DELETE FROM message WHERE id = ?")?;
            for id in ids {
                ask.bind(&[id.0.into()])?;
                if ask.step()? {
                    names.extend(ask.text(0));
                }
                del.bind(&[id.0.into()])?;
                del.step()?;
            }
            Ok(names)
        })?;
        self.stop_point("unrecorded");
        for name in names.iter().filter(|n| files::is_name(n)) {
            let _ = std::fs::remove_file(files::kept(&self.dir, name));
        }
        Ok(())
    }

    // ---- reading ----

    fn ids_where(&self, condition: &str, value: i64) -> Result<Vec<MessageId>> {
        let mut s = self.db.prepare(&format!("SELECT id FROM message WHERE {condition} ORDER BY id"))?;
        s.bind(&[value.into()])?;
        let mut out = Vec::new();
        while s.step()? {
            out.extend(s.int(0).map(MessageId));
        }
        Ok(out)
    }

    pub fn row(&self, id: MessageId) -> Result<Row> {
        let mut s = self.db.prepare(&format!("SELECT {ROW} FROM message WHERE id = ?"))?;
        s.bind(&[id.0.into()])?;
        if s.step()? { Ok(row(&s)) } else { Err(Error::NotFound) }
    }

    /// A folder's messages, newest first by when the server received them:
    /// `limit` of them after the first `offset`.
    pub fn list(&self, folder: FolderId, offset: usize, limit: usize) -> Result<Vec<Row>> {
        let mut s = self.db.prepare(&format!(
            "SELECT {ROW} FROM message WHERE folder = ? ORDER BY internal_date DESC, id DESC LIMIT ? OFFSET ?"
        ))?;
        s.bind(&[folder.0.into(), (limit as i64).into(), (offset as i64).into()])?;
        let mut out = Vec::new();
        while s.step()? {
            out.push(row(&s));
        }
        Ok(out)
    }

    /// How many messages a folder has, and how many of them are not read.
    pub fn counts(&self, folder: FolderId) -> Result<(usize, usize)> {
        let mut s =
            self.db.prepare("SELECT count(*), coalesce(sum(flags & 1 = 0), 0) FROM message WHERE folder = ?")?;
        s.bind(&[folder.0.into()])?;
        s.step()?;
        Ok((s.int(0).unwrap_or_default() as usize, s.int(1).unwrap_or_default() as usize))
    }

    /// The message of this number in a folder, if this computer has it.
    pub fn by_uid(&self, folder: FolderId, uid: u32) -> Result<Option<MessageId>> {
        Ok(self
            .db
            .one_int("SELECT id FROM message WHERE folder = ? AND uid = ?", &[folder.0.into(), (uid as i64).into()])?
            .map(MessageId))
    }

    /// Every number this computer holds for a folder, with the message's
    /// reference and flags, lowest first: what is compared with the
    /// server's list.
    pub fn numbers(&self, folder: FolderId) -> Result<Vec<(u32, MessageId, Flags)>> {
        let mut s =
            self.db.prepare("SELECT uid, id, flags FROM message WHERE folder = ? AND uid IS NOT NULL ORDER BY uid")?;
        s.bind(&[folder.0.into()])?;
        let mut out = Vec::new();
        while s.step()? {
            out.push((
                s.int(0).unwrap_or_default() as u32,
                MessageId(s.int(1).unwrap_or_default()),
                Flags::from_bits(s.int(2).unwrap_or_default()),
            ));
        }
        Ok(out)
    }

    /// A folder's messages that have no number on the server: only here, or
    /// waiting to be matched after the folder was renumbered.
    pub fn unnumbered(&self, folder: FolderId) -> Result<Vec<MessageId>> {
        self.ids_where("uid IS NULL AND folder = ?", folder.0)
    }

    /// A folder's messages whose contents have not come yet, newest first.
    pub fn awaited(&self, folder: FolderId, limit: usize) -> Result<Vec<(MessageId, u32)>> {
        let mut s = self.db.prepare(
            "SELECT id, uid FROM message WHERE folder = ? AND file IS NULL AND uid IS NOT NULL \
             ORDER BY internal_date DESC, id DESC LIMIT ?",
        )?;
        s.bind(&[folder.0.into(), (limit as i64).into()])?;
        let mut out = Vec::new();
        while s.step()? {
            out.push((MessageId(s.int(0).unwrap_or_default()), s.int(1).unwrap_or_default() as u32));
        }
        Ok(out)
    }

    fn file_of(&self, id: MessageId) -> Result<(Option<String>, Option<Vec<u8>>)> {
        let mut s = self.db.prepare("SELECT file, sha256 FROM message WHERE id = ?")?;
        s.bind(&[id.0.into()])?;
        if !s.step()? {
            return Err(Error::NotFound);
        }
        // A name is checked before it is a path, whoever wrote the database.
        Ok((s.text(0).filter(|n| files::is_name(n)), s.blob(1)))
    }

    /// Where a message's file is, for a program that reads it itself (a
    /// viewer, an export): never to be written to. None while its contents
    /// have not come.
    pub fn path(&self, id: MessageId) -> Result<Option<PathBuf>> {
        Ok(self.file_of(id)?.0.map(|n| files::kept(&self.dir, &n)))
    }

    /// A message's bytes, exactly as they came, checked against the sum
    /// taken when it was kept. None while its contents have not come.
    pub fn read(&self, id: MessageId) -> Result<Option<Vec<u8>>> {
        let (Some(name), sum) = self.file_of(id)? else { return Ok(None) };
        let raw = std::fs::read(files::kept(&self.dir, &name))?;
        if sum.as_deref() != Some(&sha256(&raw)[..]) {
            return Err(Error::Damaged(id));
        }
        Ok(Some(raw))
    }

    // ---- looking after it ----

    /// The files and the database compared, every file read. A message
    /// whose file is gone or is not what was written is set to wait for its
    /// contents again; nothing is removed but unfinished arrivals. Slow: for
    /// after an unclean end or a restore, and now and then.
    pub fn check(&mut self) -> Result<Report> {
        let mut report = Report { unfinished: self.clear_staging()?, ..Report::default() };
        let mut on_disk: std::collections::BTreeSet<String> =
            files::all_kept(&self.dir, &mut report.other)?.into_iter().collect();
        let mut known = Vec::new();
        {
            let mut s = self.db.prepare("SELECT id, file, sha256 FROM message WHERE file IS NOT NULL ORDER BY id")?;
            while s.step()? {
                known.push((MessageId(s.int(0).unwrap_or_default()), s.text(1).unwrap_or_default(), s.blob(2)));
            }
        }
        for (id, name, sum) in known {
            if !files::is_name(&name) || !on_disk.contains(&name) {
                report.missing.push(id);
                continue;
            }
            match std::fs::read(files::kept(&self.dir, &name)) {
                Ok(raw) if sum.as_deref() == Some(&sha256(&raw)[..]) => {
                    on_disk.remove(&name);
                }
                // Left on the disk, and now unknown to the database: it
                // may still hold most of a message that is gone elsewhere.
                _ => report.damaged.push(id),
            }
        }
        let lost: Vec<MessageId> = report.missing.iter().chain(&report.damaged).copied().collect();
        if !lost.is_empty() {
            self.db.transaction(|db| -> Result<()> {
                let mut s = db.prepare("UPDATE message SET file = NULL, sha256 = NULL WHERE id = ?")?;
                for id in &lost {
                    s.bind(&[id.0.into()])?;
                    s.step()?;
                }
                Ok(())
            })?;
        }
        report.unknown = on_disk.into_iter().collect();
        Ok(report)
    }

    /// Message files the database does not know ([`Report::unknown`]) made
    /// messages of `folder`, with no number on the server and marked read:
    /// how what was on the disk is given back to the person after a
    /// database was lost. Returns how many were taken in.
    pub fn adopt(&mut self, names: &[String], folder: FolderId) -> Result<usize> {
        let mut taken = 0;
        for name in names.iter().filter(|n| files::is_name(n)) {
            let path = files::kept(&self.dir, name);
            let Ok(raw) = std::fs::read(&path) else { continue };
            let when = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            let sum = sha256(&raw);
            let fields = Fields::of(
                (raw.len() <= vergence_mime::wire::MOST_MESSAGE).then(|| self.reader.summarize(&raw)).flatten(),
            );
            let mut values: Vec<Value> = vec![
                name.as_str().into(),
                (raw.len() as i64).into(),
                sum[..].into(),
                // The message's own date if it has one: the file's time is
                // only when it was downloaded.
                fields.date.unwrap_or(when).into(),
                Flags { seen: true, ..Flags::default() }.bits().into(),
            ];
            values.extend(fields.values());
            values.push(folder.0.into());
            let done = self.db.run(
                "INSERT OR IGNORE INTO message (file, size, sha256, internal_date, flags, readable, from_name, \
                 from_address, recipients, subject, date, message_id, in_reply_to, refs, preview, attachments, folder) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                &values,
            )?;
            taken += done;
        }
        Ok(taken)
    }

    /// Every kept message read again for its list fields: for when the
    /// reader has learned to read more than it could. Returns how many.
    pub fn reindex(&mut self) -> Result<usize> {
        let ids = self.ids_where("file IS NOT NULL AND id > ?", 0)?;
        let mut done = 0;
        for id in ids {
            let Ok(Some(raw)) = self.read(id) else { continue };
            let fields = Fields::of(
                (raw.len() <= vergence_mime::wire::MOST_MESSAGE).then(|| self.reader.summarize(&raw)).flatten(),
            );
            let mut values: Vec<Value> = fields.values().into();
            values.push(id.0.into());
            done += self.db.run(&format!("UPDATE message SET {FIELDS} WHERE id = ?"), &values)?;
        }
        Ok(done)
    }

    /// The log folded into the database file, at a clean end. An error
    /// while something else still reads the database; nothing is lost by it.
    pub fn settle(&self) -> Result<()> {
        Ok(self.db.fold_log()?)
    }

    /// A sound copy of the database in a new file at `to`, for a backup,
    /// made while the account is in use. The message files beside it never
    /// change and are copied as they are; the database must not be copied
    /// by hand from under a program that has it open.
    pub fn copy_database(&self, to: &Path) -> Result<()> {
        Ok(self.db.copy_to(to)?)
    }

    /// Where a test asks to be stopped dead, by name; nothing otherwise.
    #[cfg(not(test))]
    fn stop_point(&self, _point: &str) {}

    #[cfg(test)]
    fn stop_point(&self, point: &str) {
        if STOP_AT.lock().unwrap().as_deref() == Some(point) {
            // No unwinding, nothing tidied: as a power cut leaves a process.
            std::process::abort();
        }
    }
}

#[cfg(test)]
static STOP_AT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[cfg(test)]
mod tests;
