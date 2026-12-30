//! The store's files in their folder: store, and up to three older versions,
//! store.1 the newest.
//!
//! Every step below leaves a whole store in place, so a machine that stops at
//! any moment starts again with the old one or the new one.

use crate::Error;
use crate::header::FILE_MOST;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::{Relaxed, SeqCst};
use std::sync::atomic::{AtomicBool, AtomicU8};

unsafe extern "C" {
    safe fn geteuid() -> u32;
}

/// A pipe put in a file's place makes nobody wait.
const NONBLOCK: i32 = if cfg!(target_os = "linux") { 0o4000 } else { 4 };

/// How many older versions are kept.
pub(crate) const KEPT: u8 = 3;
/// Where the oldest waits until the save that pushes it out is done.
pub(crate) const SPARE: u8 = KEPT + 1;
/// A file in the store's place that could not be used, set aside.
pub(crate) const REFUSED: u8 = SPARE + 1;
/// There is room for eight of them.
pub(crate) const LAST: u8 = REFUSED + 7;
/// One this version could not write, or not even read: a newer version's. It is
/// kept until that one is there again, and never pushed out.
pub(crate) const NEWER: u8 = LAST + 1;
pub(crate) const LAST_NEWER: u8 = NEWER + 7;

/// What becomes of the file a save replaces.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keep {
    Nothing,
    /// It is the newest older version from now on.
    Version,
    /// It is damaged. It stays beside the versions, and pushes none of them out.
    Aside,
    /// A newer version made it. It stays, and is not among those to go back to.
    Newer,
    /// It and all others are put away: see [`Dir::put_away`].
    Anew,
}

/// Work that was handed to another thread: it goes on to change something, or
/// it was given up before that. Whichever comes first holds.
const CHANGES: u8 = 1;
const GIVEN_UP: u8 = 2;

/// Waits for work on the disk, whose end closes that pipe. False: it was given
/// up, and the work goes on by itself.
pub type Waits = Arc<dyn Fn(RawFd) -> bool + Send + Sync>;

/// The store's folder, and the lock on it. A clone shares the lock.
#[derive(Clone)]
pub struct Dir {
    path: PathBuf,
    /// Held while the store is open: two writers would undo each other.
    _lock: Arc<File>,
    /// Where set, the disk is worked on by another thread: one that does not
    /// answer must not keep this one from hearing a lock.
    waits: Option<Waits>,
    /// It did not answer once, and is not asked again.
    silent: Arc<AtomicBool>,
    /// Which of the two came first, in the thread that does the work.
    work: Option<Arc<AtomicU8>>,
    #[cfg(test)]
    pub(crate) stop_before: std::cell::Cell<Option<usize>>,
    /// Held by a test, the disk stands still before it changes something.
    #[cfg(test)]
    pub(crate) still: Arc<std::sync::Mutex<()>>,
}

/// The store itself (0), an older version (1 the newest), or one set aside.
pub(crate) fn name(version: u8) -> String {
    match version {
        0 => "store".into(),
        REFUSED => "store.refused".into(),
        NEWER => "store.newer".into(),
        v if v > NEWER => format!("store.newer.{}", v - NEWER + 1),
        v if v > REFUSED => format!("store.refused.{}", v - REFUSED + 1),
        v => format!("store.{v}"),
    }
}

/// Whether that is what became of it.
fn first(work: &AtomicU8, what: u8) -> bool {
    work.compare_exchange(0, what, SeqCst, SeqCst).map_or_else(|is| is == what, |_| true)
}

/// Work on another thread, waited for in that way; None once it was given up.
fn beside<T: Send + 'static>(waits: &Waits, work: impl FnOnce() -> T + Send + 'static) -> Result<Option<T>, Error> {
    let (tell, result) = std::sync::mpsc::channel();
    let (ended, end) = io::pipe()?;
    std::thread::Builder::new().spawn(move || {
        let _end = end;
        let _ = tell.send(work());
    })?;
    if !waits(ended.as_raw_fd()) {
        return Ok(None);
    }
    result.recv().map(Some).map_err(|_| Error::Library("the disk's thread ended"))
}

/// The same for a look at the store's folder.
pub fn look<T: Send + 'static>(waits: &Waits, work: impl FnOnce() -> T + Send + 'static) -> Result<T, Error> {
    beside(waits, work)?.ok_or(Error::Hangs)
}

impl Dir {
    /// The folder, made when it is not there, and the lock on it.
    pub fn open(path: &Path) -> Result<Dir, Error> {
        if let Err(e) = DirBuilder::new().recursive(true).mode(0o700).create(path)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() || meta.uid() != geteuid() {
            return Err(Error::NotPrivate("the folder"));
        }
        if meta.mode() & 0o077 != 0 {
            fs::set_permissions(path, Permissions::from_mode(0o700))?;
        }
        let at = path.join("lock");
        // A link or a pipe there is not ours.
        if fs::symlink_metadata(&at).is_ok_and(|m| !m.is_file()) {
            return Err(Error::NotPrivate("the lock file"));
        }
        let mut how = OpenOptions::new();
        how.write(true).create(true).truncate(false).mode(0o600).custom_flags(NONBLOCK);
        let lock = match how.open(&at) {
            // Nothing can be written there, and what is there can still be read.
            Err(e) if e.kind() == io::ErrorKind::ReadOnlyFilesystem => {
                OpenOptions::new().read(true).custom_flags(NONBLOCK).open(&at)?
            }
            lock => lock?,
        };
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Error::Busy),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        Ok(Dir {
            path: path.to_path_buf(),
            _lock: Arc::new(lock),
            waits: None,
            silent: Default::default(),
            work: None,
            #[cfg(test)]
            stop_before: std::cell::Cell::new(None),
            #[cfg(test)]
            still: Default::default(),
        })
    }

    /// From now on the disk is waited for in this way, or on this thread.
    pub fn set_waits(&mut self, waits: Option<Waits>) {
        self.waits = waits;
    }

    /// Does this where the disk is waited for. [`Error::Hangs`]: it was given
    /// up, and nothing will be changed. [`Error::NotKnown`]: it was changing
    /// something by then, and may yet be done.
    fn away<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Dir) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let Some(waits) = &self.waits else { return work(self) };
        if self.silent.load(Relaxed) {
            return Err(Error::Hangs);
        }
        // It has the lock too: nobody else writes there before it is done.
        let state = Arc::new(AtomicU8::new(0));
        let dir = Dir { waits: None, work: Some(state.clone()), ..self.clone() };
        let result = beside(waits, move || work(&dir))?;
        result.unwrap_or_else(|| {
            self.silent.store(true, Relaxed);
            Err(if first(&state, GIVEN_UP) { Error::Hangs } else { Error::NotKnown })
        })
    }

    /// Comes before the first change that counts: not after it was given up.
    fn changes(&self) -> Result<(), Error> {
        #[cfg(test)]
        drop(self.still.lock());
        if self.work.as_ref().is_none_or(|w| first(w, CHANGES)) { Ok(()) } else { Err(Error::Hangs) }
    }

    fn name(&self, version: u8) -> PathBuf {
        self.path.join(name(version))
    }

    fn there(&self, version: u8) -> bool {
        fs::symlink_metadata(self.name(version)).is_ok()
    }

    /// A version's bytes, or None when there is none.
    pub(crate) fn read(&self, version: u8) -> Result<Option<Vec<u8>>, Error> {
        self.away(move |d| d.read_here(version))
    }

    fn read_here(&self, version: u8) -> Result<Option<Vec<u8>>, Error> {
        let path = self.name(version);
        // Looked at before it is opened, so a link is not followed and a pipe
        // does not make us wait; then the opened file is compared with it.
        let seen = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if !seen.is_file() {
            return Err(Error::NotPrivate("not a plain file"));
        }
        let file = OpenOptions::new().read(true).custom_flags(NONBLOCK).open(&path)?;
        let meta = file.metadata()?;
        if (meta.dev(), meta.ino()) != (seen.dev(), seen.ino()) || !meta.is_file() {
            return Err(Error::NotPrivate("the file was exchanged"));
        }
        // The one set aside is there because of this; only its header is looked at.
        let private = meta.uid() == geteuid() && meta.nlink() == 1 && meta.mode() & 0o022 == 0;
        if !private && version < REFUSED {
            return Err(Error::NotPrivate("the file"));
        }
        let mut bytes = Vec::new();
        file.take(FILE_MOST as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > FILE_MOST {
            return Err(Error::Damaged("too long"));
        }
        Ok(Some(bytes))
    }

    /// Whether any version is in a folder that is not opened.
    pub(crate) fn any_in(path: &Path) -> bool {
        (0..=LAST_NEWER).any(|v| fs::symlink_metadata(path.join(name(v))).is_ok())
    }

    /// Whether the store is there, and whether an older version is.
    pub(crate) fn any(&self) -> (bool, bool) {
        (self.there(0), (1..=LAST_NEWER).any(|v| self.there(v)))
    }

    /// Puts bytes in the store's place. An error means the old store is still there,
    /// but for [`Error::NotKnown`]; one inside the answer came after the new one took
    /// its place.
    ///
    /// The oldest version goes last, and nothing is written over another:
    /// stopped anywhere, everything that was there still is.
    pub(crate) fn save(&self, bytes: &[u8], keep: Keep) -> Result<Result<(), Error>, Error> {
        let bytes = bytes.to_vec();
        self.away(move |d| d.save_here(&bytes, keep))
    }

    fn save_here(&self, bytes: &[u8], keep: Keep) -> Result<Result<(), Error>, Error> {
        let new = self.path.join("store.new");
        if keep == Keep::Anew {
            // Not before the new one is on the disk, where there may be no room.
            self.write_new(&new, bytes)?;
            self.changes()?;
            self.put_away()?;
            self.rename(&new, 0)?;
            return Ok(self.sync());
        }
        let old = self.read(0);
        // Where the file of now goes, if it is to be moved as it is.
        let place = match (&old, keep) {
            (Ok(None), _) => None,
            (_, Keep::Newer) => match (NEWER..=LAST_NEWER).find(|v| !self.there(*v)) {
                Some(v) => Some(v),
                // None of these is ever given up for another.
                None => return Err(Error::TooBig("newer versions' files kept")),
            },
            // Damaged, not a file of ours, or one that cannot be read: moving it
            // needs none of that, and a disk's bad spot must not end all saving.
            // The last place is used again when all are taken.
            (Err(_), _) | (_, Keep::Aside) => Some((REFUSED..LAST).find(|v| !self.there(*v)).unwrap_or(LAST)),
            _ => None,
        };
        self.write_new(&new, bytes)?;
        // The same in the first place already: a save that was cut short put it there.
        if keep == Keep::Version
            && let Ok(Some(old)) = old
            && !self.read(1).is_ok_and(|v| v.as_ref() == Some(&old))
        {
            let copy = self.path.join("copy.new");
            self.write_new(&copy, &old)?;
            self.changes()?;
            let free = match (1..=SPARE).find(|v| !self.there(*v)) {
                Some(v) => v,
                // Left by a save that was done but for this.
                None => {
                    self.remove(SPARE)?;
                    SPARE
                }
            };
            for v in (1..free).rev() {
                self.rename(&self.name(v), v + 1)?;
            }
            self.rename(&copy, 1)?;
            self.sync()?;
        }
        self.changes()?;
        if let Some(place) = place {
            self.rename(&self.name(0), place)?;
        }
        self.rename(&new, 0)?;
        let after = self.sync().and_then(|()| if keep == Keep::Version { self.remove(SPARE) } else { Ok(()) });
        Ok(after)
    }

    /// Puts bytes in the store's place and in the newest version's, and removes
    /// the others: they open with a key that was given up. Not those of a newer
    /// version, which nobody here has read. Errors as in save.
    pub(crate) fn save_alone(&self, bytes: &[u8]) -> Result<Result<(), Error>, Error> {
        let bytes = bytes.to_vec();
        self.away(move |d| d.save_alone_here(&bytes))
    }

    fn save_alone_here(&self, bytes: &[u8]) -> Result<Result<(), Error>, Error> {
        let placed = self.save_here(bytes, Keep::Nothing)?;
        Ok(placed.and_then(|()| {
            let copy = self.path.join("copy.new");
            self.write_new(&copy, bytes)?;
            self.rename(&copy, 1)?;
            (2..=LAST).try_for_each(|v| self.remove(v))?;
            self.sync()
        }))
    }

    /// Puts every file there is out of the way, whole, for a store begun anew:
    /// nothing looks at them again but a person. The store itself goes last, so
    /// that one stopped halfway is still seen, and this is done once more.
    fn put_away(&self) -> Result<(), Error> {
        if self.any() == (false, false) {
            return Ok(());
        }
        let before = |n: u32, v| self.path.join(format!("before.{n}.{}", name(v)));
        let taken = |n: &u32| (0..=LAST_NEWER).any(|v| fs::symlink_metadata(before(*n, v)).is_ok());
        let n = (1..=1000).find(|n| !taken(n)).ok_or(Error::TooBig("stores put away"))?;
        for v in (0..=LAST_NEWER).rev().filter(|v| self.there(*v)) {
            self.step()?;
            fs::rename(self.name(v), before(n, v))?;
        }
        self.sync()
    }

    /// Removes what a save that was cut short was still writing.
    pub(crate) fn remove_unfinished(&self) {
        for name in ["store.new", "copy.new"] {
            let _ = fs::remove_file(self.path.join(name));
        }
    }

    fn rename(&self, from: &Path, to: u8) -> Result<(), Error> {
        self.step()?;
        Ok(fs::rename(from, self.name(to))?)
    }

    pub(crate) fn remove(&self, version: u8) -> Result<(), Error> {
        self.step()?;
        match fs::remove_file(self.name(version)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// A new file with bytes in it, on the disk and read back.
    fn write_new(&self, path: &Path, bytes: &[u8]) -> Result<(), Error> {
        self.step()?;
        // What a run that was cut short left here.
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        self.step()?;
        let mut file = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(path)?;
        let done = (|| {
            let (half, rest) = bytes.split_at(bytes.len() / 2);
            file.write_all(half)?;
            self.step()?;
            file.write_all(rest)?;
            self.step()?;
            file.sync_all()?;
            let mut back = Vec::new();
            file.rewind()?;
            file.read_to_end(&mut back)?;
            if back != bytes { Err(io::Error::other("what was written did not read back")) } else { Ok(()) }
        })();
        if done.is_err() && !self.stopped() {
            // A full disk gets its room back.
            let _ = fs::remove_file(path);
        }
        Ok(done?)
    }

    fn sync(&self) -> Result<(), Error> {
        self.step()?;
        Ok(File::open(&self.path)?.sync_all()?)
    }

    /// Before each change on the disk: where a test stops the machine.
    #[cfg(test)]
    fn step(&self) -> io::Result<()> {
        match self.stop_before.get() {
            Some(0) => Err(io::Error::other("stopped here")),
            Some(n) => {
                self.stop_before.set(Some(n - 1));
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// A machine that stopped tidies nothing up.
    #[cfg(test)]
    fn stopped(&self) -> bool {
        self.stop_before.get() == Some(0)
    }

    #[cfg(not(test))]
    fn stopped(&self) -> bool {
        false
    }

    #[cfg(not(test))]
    fn step(&self) -> io::Result<()> {
        Ok(())
    }
}
