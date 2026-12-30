//! A store made, opened, changed and saved.
//!
//! The list (names, places, user names) is open while the store is; each
//! secret stays sealed in memory until it is asked for.

use crate::Error;
use crate::body::{Body, ENTRIES_MOST, Entry, FIELD_MOST, Field, Id, tag};
use crate::crypto::{Key, Locked, TAG, Wiped, open, open_with_nonce, random_array, seal, seal_with_nonce, stretch};
use crate::disk::{Dir, Keep, LAST, LAST_NEWER, SPARE};
use crate::header::{Hardening, Header, LEN, WRAP};
use crate::recovery::RecoveryKey;
use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// What opens a store.
pub enum Unlock<'a> {
    /// The login password and the key this machine keeps for the account.
    Password {
        password: &'a [u8],
        account: &'a Key<32>,
    },
    Recovery(&'a RecoveryKey),
}

/// The recovery key after a change of keys.
pub enum Paper<'a> {
    /// The one the person has, typed in again.
    Same(&'a RecoveryKey),
    /// A new one ([`RecoveryKey::random`]), written down by the person before
    /// this: a machine that stops halfway must not leave a store whose
    /// recovery key nobody saw. The old one opens nothing written from now on.
    New(&'a RecoveryKey),
}

/// What a save keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Save {
    /// The store as it was becomes an older version.
    Change,
    /// Only a time of use was noted. No version is kept of it: a few uses would
    /// push out the version from before a mistaken deletion.
    Use,
}

/// One of the older versions. The places they are in move at every save, so it
/// is known by what is in it. Read from the file's header, which nothing has
/// checked before the version is opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Older {
    pub counter: u64,
    pub key_id: [u8; 16],
    pub saved_at: u64,
}

/// New keys for a store, made without it: that takes a while, and the store may
/// be changed meanwhile.
pub struct Fresh(Header, Key<32>);

/// What came of [`Store::add_missing`], in entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Added {
    pub added: u32,
    /// They were here already.
    pub here: u32,
    /// Not taken: a newer version made them, and this one would have to let
    /// the whole store be read only for them.
    pub left: u32,
}

/// What [`Fresh`] is made from.
#[derive(Clone)]
pub struct Blank(Header);

impl Blank {
    /// The recovery key was written down before, as for [`Paper::New`].
    pub fn fill(self, password: &[u8], account: &Key<32>, recovery: &RecoveryKey) -> Result<Fresh, Error> {
        new_keys(&self.0, password, account, recovery).map(|(h, k)| Fresh(h, k))
    }
}

/// An older version, or another file's store, that has not taken the store's
/// place yet.
#[derive(Clone, Copy)]
struct PutBack {
    /// What is to become of the file that is in that place.
    keep: Keep,
}

pub struct Store {
    dir: Dir,
    header: Header,
    key: Key<32>,
    body: Body,
    read_only: bool,
    put_back: Option<PutBack>,
}

impl Store {
    /// Makes the store. The recovery key was made and written down before.
    /// Never over another store, nor where an older version shows that there
    /// was one.
    pub fn create(
        folder: &Path,
        password: &[u8],
        account: &Key<32>,
        recovery: &RecoveryKey,
        hardening: Hardening,
    ) -> Result<Store, Error> {
        let (dir, blank) = Store::begin(folder, hardening, false)?;
        Store::first(dir, blank.fill(password, account, recovery)?)
    }

    /// The first part of [`Store::create`]: whether there is room for one. The
    /// second is [`Blank::fill`], which takes a while, and nothing is written
    /// before the third. `anew`: what is there will be put away then.
    pub fn begin(folder: &Path, hardening: Hardening, anew: bool) -> Result<(Dir, Blank), Error> {
        let dir = Dir::open(folder)?;
        match dir.any() {
            _ if anew => {}
            (true, _) => return Err(Error::Exists),
            (false, true) => return Err(Error::OnlyOlder),
            _ => {}
        }
        if !hardening.sane() {
            return Err(Error::TooBig("hardening"));
        }
        let header = Header {
            store_id: random_array()?,
            hardening,
            salt: [0; 16],
            password_wrap: [0; WRAP],
            recovery_wrap: [0; WRAP],
            counter: 0,
            saved_at: 0,
            body_len: 0,
            body_nonce: [0; 24],
            account_id: [0; 16],
            key_id: [0; 16],
        };
        Ok((dir, Blank(header)))
    }

    /// Writes the new store. Files that are there are put away first.
    pub fn first(dir: Dir, fresh: Fresh) -> Result<Store, Error> {
        let Fresh(header, key) = fresh;
        let mut body = Body::default();
        body.set_keys_since(1);
        let put_back = Some(PutBack { keep: Keep::Anew });
        let mut store = Store { dir, header, key, body, read_only: false, put_back };
        store.with(Save::Change, |_| Ok(()))?;
        Ok(store)
    }

    /// Opens the store.
    pub fn open(folder: &Path, unlock: Unlock) -> Result<Store, Error> {
        Store::open_in(Dir::open(folder)?, unlock)
    }

    pub fn open_in(dir: Dir, unlock: Unlock) -> Result<Store, Error> {
        let Some(file) = dir.read(0)? else {
            return Err(if dir.any().1 { Error::OnlyOlder } else { Error::Missing });
        };
        let store = Store::read(dir, &file, unlock)?;
        // What a change of keys that was cut short left: versions from before
        // this store's key was made. Others under another key stay: then this is
        // an old store that was put back. So does another store, whose count
        // says nothing here. A failure is not the person's concern.
        let own = &store.header;
        for v in 1..=LAST {
            let left =
                |h: Header| h.store_id == own.store_id && h.key_id != own.key_id && h.counter < store.body.keys_since();
            if other(&store.dir, v).is_some_and(left) {
                let _ = store.dir.remove(v);
            }
        }
        store.dir.remove_unfinished();
        Ok(store)
    }

    /// Opens an older version, to take the store's place at the next save,
    /// whichever kind that is. Nothing on the disk changes before.
    pub fn open_older(dir: &Dir, which: &Older, unlock: Unlock) -> Result<Store, Error> {
        let file = find(dir, which)?;
        let mut store = Store::read(dir.clone(), &file, unlock)?;
        store.puts_back();
        Ok(store)
    }

    /// When the file with these bytes was saved, by its own word.
    pub fn backup_saved_at(file: &[u8]) -> Result<u64, Error> {
        Header::parse(file).map(|h| h.saved_at)
    }

    /// Opens a backup's bytes, to take the store's place as an older version does.
    pub fn open_backup(dir: &Dir, file: &[u8], unlock: Unlock) -> Result<Store, Error> {
        let mut store = Store::read(dir.clone(), file, unlock)?;
        store.is_a_backup();
        Ok(store)
    }

    /// The same with this open store's own key. None: it is not under that one.
    pub fn open_own_backup(&self, file: &[u8]) -> Result<Option<Store>, Error> {
        let mut store = self.with_own_key(file)?;
        store.iter_mut().for_each(Store::is_a_backup);
        Ok(store)
    }

    fn is_a_backup(&mut self) {
        self.puts_back();
        // The file it came from is a backup of it. Putting it in place counts
        // as a change, and is none.
        self.body.set_backed_up(self.header.saved_at, self.body.changes() + 1);
    }

    fn puts_back(&mut self) {
        self.put_back = Some(PutBack { keep: self.for_the_file_there() });
        // Nothing is given up by this: no version under another key is to go.
        self.body.set_keys_since(0);
    }

    /// Before another store takes this open one's place: the file is to be this
    /// one, whole, so that it is kept. Whether it had to be written anew.
    pub fn keep_whole(&mut self) -> Result<bool, Error> {
        if self.read_only || self.sealed().is_ok() {
            return Ok(false);
        }
        self.put_back = Some(PutBack { keep: self.for_the_file_there() });
        self.save(Save::Change).map(|()| true)
    }

    /// The file in the place is a whole one now.
    pub fn replaces_whole(&mut self) {
        if let Some(p) = &mut self.put_back {
            p.keep = Keep::Version;
        }
    }

    /// The file in the place is known to be damaged, by whoever has its key.
    pub fn replaces_damaged(&mut self) {
        if let Some(p) = self.put_back.as_mut().filter(|p| p.keep == Keep::Version) {
            p.keep = Keep::Aside;
        }
    }

    /// The file in the place is one this version can only read.
    pub fn replaces_newer(&mut self) {
        if let Some(p) = &mut self.put_back {
            p.keep = Keep::Newer;
        }
    }

    fn with_own_key(&self, file: &[u8]) -> Result<Option<Store>, Error> {
        let header = Header::parse(file)?;
        if (header.key_id, header.store_id) != (self.header.key_id, self.header.store_id) {
            return Ok(None);
        }
        let key = Key::from_slice(self.key.bytes())?.ok_or(Error::Library("a key's length"))?;
        let body = open_body(&header, &key, &file[LEN..])?;
        let read_only = body.read_only();
        Ok(Some(Store { dir: self.dir.clone(), header, key, body, read_only, put_back: None }))
    }

    /// The file as it is on the disk, for a backup: sealed, so it gives nothing
    /// away. Only if it is the one that is open and is whole.
    pub fn sealed(&self) -> Result<Vec<u8>, Error> {
        let file = self.dir.read(0)?.ok_or(Error::Missing)?;
        if Header::parse(&file)? != self.header {
            return Err(Error::Damaged("the file is not the one that was written last"));
        }
        open_body(&self.header, &self.key, &file[LEN..])?;
        Ok(file)
    }

    /// How many times something was changed here.
    pub fn changes(&self) -> u64 {
        self.body.changes()
    }

    /// When the last backup was made (0: never), and the changes since.
    pub fn backed_up(&self) -> (u64, u64) {
        let [at, changes] = self.body.backed_up();
        (at, self.body.changes().saturating_sub(changes))
    }

    /// A backup was made then, of the store as it was after so many changes.
    pub fn set_backed_up(&mut self, at: u64, changes: u64) -> Result<(), Error> {
        self.writable()?;
        self.body.set_backed_up(at, changes);
        Ok(())
    }

    /// Takes in the other store's entries that are missing here. Nothing that
    /// is here is changed, and a password that differs is not spoken of.
    pub fn add_missing(&mut self, other: &Store) -> Result<Added, Error> {
        self.writable()?;
        let (from, to) = (secret_key(&other.header, &other.key)?, secret_key(&self.header, &self.key)?);
        let ids: HashSet<Id> = self.body.entries.iter().map(|e| e.id).collect();
        // One that is in the other store too stands for itself there, and not for
        // another with the same place and user name, which may have been removed.
        let theirs: HashSet<Id> = other.body.entries.iter().map(|e| e.id).collect();
        let places: HashSet<_> = self.body.entries.iter().filter(|e| !theirs.contains(&e.id)).map(same_place).collect();
        let mut done = Added::default();
        for e in &other.body.entries {
            if ids.contains(&e.id) || places.contains(&same_place(e)) {
                done.here += 1;
            } else if e.must_be_left() {
                done.left += 1;
            } else {
                let mut e = e.clone();
                reseal(&e.id, &mut e.fields, (&other.header, &from), (&self.header, &to))?;
                self.body.entries.push(e);
                done.added += 1;
            }
        }
        if self.body.entries.len() > ENTRIES_MOST {
            return Err(Error::TooBig("too many entries"));
        }
        Ok(done)
    }

    /// The same, saved. Where nothing was missing nothing is written: it would
    /// push out a version for no change.
    pub fn add_and_save(&mut self, other: &Store) -> Result<Added, Error> {
        let before = self.body.clone();
        let done = self.add_missing(other).and_then(|done| match done.added {
            0 => Ok(done),
            _ => self.with(Save::Change, |_| Ok(done)),
        });
        if done.is_err() {
            self.body = before;
        }
        done
    }

    /// The same with this open store's own key, where that is the version's too.
    /// None: it takes the password or the recovery key of its time.
    pub fn go_back(&self, which: &Older) -> Result<Option<Store>, Error> {
        if which.key_id != self.header.key_id || which.counter == self.header.counter {
            return Ok(None);
        }
        let mut store = self.with_own_key(&find(&self.dir, which)?)?;
        store.iter_mut().for_each(Store::puts_back);
        Ok(store)
    }

    /// What is to become of the file in the store's place when this one takes
    /// it. One under another key cannot be judged, and is taken for a whole one
    /// of this version: so is one whose key id is what was damaged.
    fn for_the_file_there(&self) -> Keep {
        let Ok(Some(file)) = self.dir.read(0) else { return Keep::Version };
        match Header::parse(&file) {
            Ok(h) if h.key_id == self.header.key_id => match open_body(&h, &self.key, &file[LEN..]) {
                Ok(b) if b.read_only() => Keep::Newer,
                Ok(_) => Keep::Version,
                Err(_) => Keep::Aside,
            },
            Err(Error::Damaged(_)) => Keep::Aside,
            Err(Error::TooNew) => Keep::Newer,
            _ => Keep::Version,
        }
    }

    /// Makes a store that the recovery key opened this person's here: a new
    /// store key, this login password and this machine's key, hardened as new
    /// stores are. The recovery key stays the same.
    ///
    /// In memory alone: the next save writes it, once, and keeps the file it
    /// replaces. Not [`Store::change_keys`], which gives the old keys up and so
    /// removes every older version; here one of those may be all there is.
    pub fn adopt(
        &mut self,
        password: &[u8],
        account: &Key<32>,
        recovery: &RecoveryKey,
        hardening: Hardening,
    ) -> Result<(), Error> {
        self.writable()?;
        if !hardening.sane() {
            return Err(Error::TooBig("hardening"));
        }
        self.is_ours(recovery)?;
        let keep = self.put_back.map_or(Keep::Version, |p| p.keep);
        let (header, key) = new_keys(&Header { hardening, ..self.header.clone() }, password, account, recovery)?;
        let mut body = resealed(&self.body, (&self.header, &self.key), (&header, &key))?;
        // Nothing was given up: no older version is to go because of this.
        body.set_keys_since(0);
        (self.header, self.key, self.body) = (header, key, body);
        self.put_back = Some(PutBack { keep });
        Ok(())
    }

    fn is_ours(&self, recovery: &RecoveryKey) -> Result<(), Error> {
        let wrap = recovery_wrap_key(&self.header, recovery)?;
        unwrap(&wrap, &self.header.recovery_bound(), &self.header.recovery_wrap)?.ok_or(Error::WrongRecoveryKey)?;
        Ok(())
    }

    /// Whether there is a store, or an older version of one, whatever is in it.
    pub fn exists(folder: &Path) -> bool {
        Dir::any_in(folder)
    }

    /// The folder, for what is done beside this open store.
    pub fn dir(&self) -> &Dir {
        &self.dir
    }

    /// See [`Dir::set_waits`].
    pub fn set_waits(&mut self, waits: crate::Waits) {
        self.dir.set_waits(Some(waits));
    }

    /// The highest counter there is, so that the count never goes back. One
    /// absurdly far ahead was planted, and would leave no room to count on.
    fn highest(&self) -> u64 {
        let own = self.header.counter;
        let others = (0..=LAST_NEWER).filter_map(|v| other(&self.dir, v)).map(|h| h.counter);
        others.filter(|c| *c < own + (1 << 32)).fold(own, u64::max)
    }

    fn read(dir: Dir, file: &[u8], unlock: Unlock) -> Result<Store, Error> {
        let header = Header::parse(file)?;
        let key = match unlock {
            Unlock::Password { password, account } => {
                if header.account_id != Header::account_id_of(account)? {
                    return Err(Error::OtherMachine);
                }
                let wrap = password_wrap_key(&header, password, account)?;
                unwrap(&wrap, &header.password_bound(), &header.password_wrap)?.ok_or(Error::WrongPassword)?
            }
            Unlock::Recovery(key) => {
                let wrap = recovery_wrap_key(&header, key)?;
                unwrap(&wrap, &header.recovery_bound(), &header.recovery_wrap)?.ok_or(Error::WrongRecoveryKey)?
            }
        };
        let body = open_body(&header, &key, &file[LEN..])?;
        let read_only = body.read_only();
        Ok(Store { dir, header, key, body, read_only, put_back: None })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.body.entries
    }

    /// Whether this version can only show it.
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// One more at every save, for a caller that remembers the last it saw.
    pub fn counter(&self) -> u64 {
        self.header.counter
    }

    /// The same for as long as the store lives, whatever its keys.
    pub fn id(&self) -> [u8; 16] {
        self.header.store_id
    }

    pub fn saved_at(&self) -> u64 {
        self.header.saved_at
    }

    /// One secret, opened.
    pub fn secret(&self, id: &Id, tag: u16) -> Result<Option<Locked>, Error> {
        let entry = self.body.entries.iter().find(|e| e.id == *id);
        let Some(field) = entry.and_then(|e| e.fields.iter().find(|f| f.tag == tag && tag & tag::SEALED != 0)) else {
            return Ok(None);
        };
        let key = secret_key(&self.header, &self.key)?;
        let bound = secret_bound(&self.header, id, tag);
        open_with_nonce(&key, &bound, &field.bytes)?.map(Some).ok_or(Error::Damaged("a secret"))
    }

    pub fn add(&mut self, kind: u16) -> Result<Id, Error> {
        self.writable()?;
        if self.body.entries.len() >= ENTRIES_MOST {
            return Err(Error::TooBig("too many entries"));
        }
        let id = random_array()?;
        self.body.entries.push(Entry { id, kind, fields: Vec::new() });
        Ok(id)
    }

    /// What an entry is for. False when there is no such entry.
    pub fn set_kind(&mut self, id: &Id, kind: u16) -> Result<bool, Error> {
        self.writable()?;
        let Some(entry) = self.body.entries.iter_mut().find(|e| e.id == *id) else { return Ok(false) };
        entry.kind = kind;
        Ok(true)
    }

    /// Sets a field; one whose tag says so is sealed. False when there is no
    /// such entry.
    pub fn set(&mut self, id: &Id, tag: u16, value: &[u8]) -> Result<bool, Error> {
        self.writable()?;
        if value.len() > FIELD_MOST {
            return Err(Error::TooBig("one field"));
        }
        let bytes = Wiped(if tag & tag::SEALED != 0 {
            let key = secret_key(&self.header, &self.key)?;
            seal_with_nonce(&key, &secret_bound(&self.header, id, tag), value)?
        } else {
            value.to_vec()
        });
        let Some(entry) = self.body.entries.iter_mut().find(|e| e.id == *id) else { return Ok(false) };
        match entry.fields.iter_mut().find(|f| f.tag == tag) {
            Some(f) => f.bytes = bytes,
            None => entry.fields.push(Field { tag, bytes }),
        }
        Ok(true)
    }

    /// Takes a field away. False when it was not there.
    pub fn clear(&mut self, id: &Id, tag: u16) -> Result<bool, Error> {
        self.writable()?;
        let Some(entry) = self.body.entries.iter_mut().find(|e| e.id == *id) else { return Ok(false) };
        let before = entry.fields.len();
        entry.fields.retain(|f| f.tag != tag);
        Ok(entry.fields.len() != before)
    }

    /// Takes an entry out. It stays in the older versions until three more
    /// changes were saved.
    pub fn remove(&mut self, id: &Id) -> Result<bool, Error> {
        self.writable()?;
        let before = self.body.entries.len();
        self.body.entries.retain(|e| e.id != *id);
        Ok(self.body.entries.len() != before)
    }

    /// Changes the store and saves it, or leaves it as it was: what the file does
    /// not have, the open store does not show.
    pub fn with<T>(&mut self, what: Save, change: impl FnOnce(&mut Store) -> Result<T, Error>) -> Result<T, Error> {
        let (before, counter) = (self.body.clone(), self.header.counter);
        let result = change(self).and_then(|t| match self.save(what) {
            // Written; only the last flush failed.
            Err(e) if self.header.counter != counter => {
                eprintln!("vergence-keys: written, but perhaps not to the disk yet: {e}");
                Ok(t)
            }
            r => r.map(|()| t),
        });
        if result.is_err() {
            self.body = before;
        }
        result
    }

    /// Writes the store. After an error the file is the old one or, when only
    /// the last flush failed or the disk did not answer ([`Error::NotKnown`]), the
    /// new one; both are whole.
    pub fn save(&mut self, what: Save) -> Result<(), Error> {
        self.writable()?;
        let keep = match (self.put_back, what) {
            // It pushes out the store of now, so that is kept.
            (Some(PutBack { keep }), _) => keep,
            (None, Save::Change) => Keep::Version,
            (None, Save::Use) => Keep::Nothing,
        };
        let counter = match keep {
            Keep::Anew => 0,
            _ if self.put_back.is_some() => self.highest(),
            _ => self.header.counter,
        };
        let mut body = self.body.clone();
        if what == Save::Change {
            body.changed();
        }
        let (header, file) = sealed_file(&Header { counter, ..self.header.clone() }, &self.key, &body)?;
        let after = self.dir.save(&file, keep)?;
        (self.header, self.body, self.put_back) = (header, body, None);
        after
    }

    /// Changes the password, the machine's key or the recovery key, and saves.
    /// All the keys are new afterwards, and the older versions are gone, so
    /// nobody who once opened an old copy can open what is written from now on.
    ///
    /// The recovery key is not kept anywhere, so keeping it takes the person's:
    /// a copy of it in here would open every later store for whoever once
    /// opened this one.
    ///
    /// An error means nothing changed, but for [`Error::NotKnown`]. False means it changed, but older
    /// versions that open with the old keys could not all be removed: opening
    /// the store again tries once more.
    pub fn change_keys(&mut self, password: &[u8], account: &Key<32>, paper: Paper) -> Result<bool, Error> {
        let recovery = match paper {
            Paper::New(key) => key,
            Paper::Same(key) => {
                self.is_ours(key)?;
                key
            }
        };
        let fresh = self.blank().fill(password, account, recovery)?;
        self.take(fresh)
    }

    /// The first half of [`Store::change_keys`], for another thread.
    pub fn blank(&self) -> Blank {
        Blank(self.header.clone())
    }

    /// The second half, with the store as it is by now.
    pub fn take(&mut self, fresh: Fresh) -> Result<bool, Error> {
        self.writable()?;
        if self.put_back.is_some() {
            return Err(Error::NotSaved);
        }
        let Fresh(mut header, key) = fresh;
        if header.store_id != self.header.store_id {
            return Err(Error::Missing);
        }
        header.counter = self.highest();
        let mut body = resealed(&self.body, (&self.header, &self.key), (&header, &key))?;
        body.set_keys_since(header.counter + 1);
        body.changed();
        let (header, file) = sealed_file(&header, &key, &body)?;
        let after = self.dir.save_alone(&file)?;
        (self.header, self.key, self.body) = (header, key, body);
        Ok(after.is_ok())
    }

    fn writable(&self) -> Result<(), Error> {
        if self.read_only { Err(Error::ReadOnly) } else { Ok(()) }
    }
}

impl Dir {
    /// The key id of the file in the store's place, if there is a header.
    pub fn key_id(&self) -> Option<[u8; 16]> {
        other(self, 0).map(|h| h.key_id)
    }

    /// The older versions, the newest first. Not one that is the store of now
    /// over again: a change of keys leaves a copy there.
    pub fn older(&self) -> Vec<Older> {
        let now = other(self, 0).map(|h| older(&h));
        (1..=SPARE).filter_map(|v| other(self, v)).map(|h| older(&h)).filter(|o| Some(*o) != now).collect()
    }
}

fn older(h: &Header) -> Older {
    Older { counter: h.counter, key_id: h.key_id, saved_at: h.saved_at }
}

/// Another file's header, whatever it is worth: nothing has checked it.
fn other(dir: &Dir, version: u8) -> Option<Header> {
    Header::parse(&dir.read(version).ok()??).ok()
}

/// That version's bytes, wherever it is by now.
fn find(dir: &Dir, which: &Older) -> Result<Vec<u8>, Error> {
    let bytes = |v| dir.read(v).ok()?.filter(|b| Header::parse(b).is_ok_and(|h| older(&h) == *which));
    (1..=SPARE).find_map(bytes).ok_or(Error::Missing)
}

/// The key the password wrap is sealed with: from the password made slow to
/// guess, and the machine's key, without which there is nothing to guess at.
fn password_wrap_key(header: &Header, password: &[u8], account: &Key<32>) -> Result<Key<32>, Error> {
    let stretched = stretch(password, &header.salt, header.hardening.passes, header.hardening.memory_kib)?;
    account.derive("vergence-keys 1 password wrap", &[&header.store_id, stretched.bytes()])
}

fn recovery_wrap_key(header: &Header, key: &RecoveryKey) -> Result<Key<32>, Error> {
    key.0.derive("vergence-keys 1 recovery wrap", &[&header.store_id])
}

fn secret_key(header: &Header, key: &Key<32>) -> Result<Key<32>, Error> {
    key.derive("vergence-keys 1 secret", &[&header.store_id])
}

/// A secret opens only as the field of the entry it was sealed for.
fn secret_bound(header: &Header, id: &Id, tag: u16) -> Vec<u8> {
    [&header.store_id[..], id, &tag.to_le_bytes()].concat()
}

fn unwrap(wrap: &Key<32>, bound: &[u8], sealed: &[u8; WRAP]) -> Result<Option<Key<32>>, Error> {
    match open_with_nonce(wrap, bound, sealed)? {
        Some(key) => Key::from_slice(&key),
        None => Ok(None),
    }
}

/// A new store key and everything in the header that hangs on it.
fn new_keys(
    old: &Header,
    password: &[u8],
    account: &Key<32>,
    recovery: &RecoveryKey,
) -> Result<(Header, Key<32>), Error> {
    let key = Key::random()?;
    let mut header = Header {
        salt: random_array()?,
        key_id: random_array()?,
        account_id: Header::account_id_of(account)?,
        ..old.clone()
    };
    let wrap = |with: Key<32>, bound: Vec<u8>| -> Result<[u8; WRAP], Error> {
        let sealed = seal_with_nonce(&with, &bound, key.bytes())?;
        sealed.try_into().map_err(|_| Error::Library("a wrap's length"))
    };
    header.password_wrap = wrap(password_wrap_key(&header, password, account)?, header.password_bound())?;
    header.recovery_wrap = wrap(recovery_wrap_key(&header, recovery)?, header.recovery_bound())?;
    Ok((header, key))
}

/// Every sealed field under the new key, those this version does not know too:
/// left under the old one they would never open again.
fn resealed(body: &Body, old: (&Header, &Key<32>), new: (&Header, &Key<32>)) -> Result<Body, Error> {
    let (from, to) = (secret_key(old.0, old.1)?, secret_key(new.0, new.1)?);
    let mut body = body.clone();
    // The store's own fields are bound to an id of zeros.
    let mut own = [([0; 16], &mut body.fields)];
    let entries = body.entries.iter_mut().map(|e| (e.id, &mut e.fields));
    for (id, fields) in own.iter_mut().map(|(id, f)| (*id, &mut **f)).chain(entries) {
        reseal(&id, fields, (old.0, &from), (new.0, &to))?;
    }
    Ok(body)
}

/// One entry's sealed fields; the keys are the stores' secret keys.
fn reseal(id: &Id, fields: &mut [Field], old: (&Header, &Key<32>), new: (&Header, &Key<32>)) -> Result<(), Error> {
    for f in fields.iter_mut().filter(|f| f.tag & tag::SEALED != 0) {
        let plain = open_with_nonce(old.1, &secret_bound(old.0, id, f.tag), &f.bytes)?;
        let plain = plain.ok_or(Error::Damaged("a secret"))?;
        f.bytes = Wiped(seal_with_nonce(new.1, &secret_bound(new.0, id, f.tag), &plain)?);
    }
    Ok(())
}

/// What tells whether an entry is here already under another id: what it is for,
/// the place and the user name, and the name where there is no place.
fn same_place(e: &Entry) -> (u16, String, String, String) {
    let text = |t| e.text(t).unwrap_or_default().trim().to_string();
    let place = text(tag::PLACE).trim_end_matches('/').to_lowercase();
    let name = if place.is_empty() { text(tag::NAME).to_lowercase() } else { String::new() };
    (e.kind, place, text(tag::USER), name)
}

/// The whole file for the next save, and its header.
fn sealed_file(header: &Header, key: &Key<32>, body: &Body) -> Result<(Header, Vec<u8>), Error> {
    let plain = body.to_bytes()?;
    let header = Header {
        counter: header.counter + 1,
        saved_at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        body_len: (plain.len() + TAG) as u64,
        body_nonce: random_array()?,
        ..header.clone()
    };
    let head = header.to_bytes();
    let body_key = key.derive("vergence-keys 1 body", &[&header.store_id])?;
    let file = [&head[..], &seal(&body_key, &header.body_nonce, &head, &plain)?].concat();
    // Read as it will be read, before anything on the disk is touched.
    if Header::parse(&file)? != header || open_body(&header, key, &file[LEN..])? != *body {
        return Err(Error::Library("the sealed store did not open again"));
    }
    Ok((header, file))
}

fn open_body(header: &Header, key: &Key<32>, sealed: &[u8]) -> Result<Body, Error> {
    let len = sealed.len().checked_sub(TAG).ok_or(Error::Damaged("cut short"))?;
    let body_key = key.derive("vergence-keys 1 body", &[&header.store_id])?;
    let mut plain = Wiped(vec![0u8; len]);
    if !open(&body_key, &header.body_nonce, &header.to_bytes(), sealed, &mut plain.0) {
        return Err(Error::Damaged("the seal does not hold"));
    }
    Body::parse(&plain)
}

#[cfg(test)]
mod tests;
