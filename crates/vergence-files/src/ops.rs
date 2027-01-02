//! FileView's file operations (files milestone 1, step 7): the
//! freedesktop Trash, names that do not clash, copying a tree with progress
//! and a way to stop, moving (a rename where it can be, a copy and a delete
//! where it cannot), and what undo needs to put things back. Plain functions
//! on paths; the window (main.rs) runs the long ones on a worker.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vergence_media::trash as drive_trash;
use vergence_media::trash::open_up;
pub use vergence_media::trash::remove_tree;

/// The freedesktop Trash in the user's data folder: its `files` and `info`.
pub fn trash_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("Trash"))
}

/// Where the drives plugged in are mounted. What is thrown away on one stays
/// on it, in a trash of its own ([`vergence_media::trash`]).
#[cfg(not(test))]
fn plugged() -> Vec<PathBuf> {
    use vergence_widgets::files::{DriveKind, drive_list};
    let drives = drive_list().into_iter().filter(|d| d.kind == DriveKind::Removable && d.mounted);
    drives.map(|d| PathBuf::from(d.path)).collect()
}

/// The tests' own, set under [`tests::own_trash`].
#[cfg(test)]
pub(crate) static PLUGGED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
#[cfg(test)]
fn plugged() -> Vec<PathBuf> {
    PLUGGED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The trashes on the drives plugged in.
pub fn drive_trashes() -> Vec<PathBuf> {
    plugged().iter().filter_map(|top| drive_trash::at(top)).collect()
}

/// Every trash there is: the person's own, then the drives'.
fn trashes() -> Vec<PathBuf> {
    trash_dir().into_iter().chain(drive_trashes()).collect()
}

/// Whether `p` is in a trash already, or is one. By the path alone.
pub fn in_a_trash(p: &Path) -> bool {
    trash_dir().is_some_and(|t| p.starts_with(t)) || plugged().iter().any(|top| p.starts_with(drive_trash::place(top)))
}

/// The drive `path` is on, by where it is mounted, and the path as it is
/// there (a link may lead to it).
fn on_a_drive(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let drives = plugged();
    if drives.is_empty() {
        return None;
    }
    let real = path.parent()?.canonicalize().ok()?.join(path.file_name()?);
    let top =
        drives.into_iter().filter(|t| real.starts_with(t) && real != *t).max_by_key(|t| t.components().count())?;
    Some((top, real))
}

/// Why a drive takes nothing into its trash, though what is on it may still be
/// deleted for good.
#[derive(Debug)]
pub struct NoTrash {
    pub drive: String,
    pub full: bool,
}

impl std::fmt::Display for NoTrash {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let why = if self.full { "is full" } else { "cannot hold a Trash" };
        write!(f, "the drive “{}” {why}", self.drive)
    }
}

impl std::error::Error for NoTrash {}

/// `e` as [`NoTrash`], if it is.
pub fn no_trash(e: &io::Error) -> Option<&NoTrash> {
    e.get_ref()?.downcast_ref()
}

/// An error at making the drive's trash or a note in it. A drive that can only
/// be read gives nothing up for good either.
fn drive_refuses(top: &Path, e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::ReadOnlyFilesystem {
        return io::Error::new(e.kind(), "the drive can only be read");
    }
    let drive = top.file_name().unwrap_or_default().to_string_lossy().into_owned();
    io::Error::new(e.kind(), NoTrash { drive, full: e.kind() == io::ErrorKind::StorageFull })
}

/// A path %-escaped as the Trash's info files write it (the spec's URL
/// path form: everything but unreserved characters and `/`).
pub fn escape(p: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The reverse of [`escape`].
pub fn unescape(s: &str) -> PathBuf {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (b.get(i + 1).and_then(|c| hex(*c)), b.get(i + 2).and_then(|c| hex(*c)))
        {
            out.push(h * 16 + l);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

/// The most bytes a name may have.
const NAME_MOST: usize = 255;

/// `name` with `tail` before its extension (a dot file's whole name is its
/// stem), in `most` bytes: the stem gives way, on a whole character. An
/// extension that is most of the name is no extension.
fn tailed(name: &str, tail: &str, most: usize) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let fits = name.len() + tail.len() <= most;
    let (stem, ext) = if fits || ext.len() <= 32 { (stem, ext) } else { (name, "") };
    let mut end = stem.len().min(most.saturating_sub(tail.len() + ext.len()));
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{tail}{ext}", &stem[..end])
}

/// `name` cut to what a name may have, its extension kept.
pub fn fitted(name: &str) -> String {
    tailed(name, "", NAME_MOST)
}

/// A name in `dir` not taken yet, from `name`: itself, then "name 2.ext",
/// "name 3.ext", and so on (the extension kept, a long stem shortened for the
/// number). `taken` says whether a name is in use.
pub fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    (2..10_000)
        .map(|n| tailed(name, &format!(" {n}"), NAME_MOST))
        .find(|n| !taken(n))
        .unwrap_or_else(|| tailed(name, " copy", NAME_MOST))
}

/// Where `name` goes in `dir`: itself, byte for byte, where that is free (a
/// name need not be text), else the free name made from it.
pub(crate) fn free_place(dir: &Path, name: &std::ffi::OsStr, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let own = dir.join(name);
    if !taken(&own) {
        return own;
    }
    // One that is not text grows as it is made into it.
    let name = fitted(&name.to_string_lossy());
    dir.join(free_name(&name, |n| n == name || taken(&dir.join(n))))
}

/// The name a copy gets in its own folder: "name copy.ext", then "name copy 2.ext".
pub fn copy_name(name: &str, dir: &Path) -> String {
    free_name(&tailed(name, " copy", NAME_MOST), |n| dir.join(n).symlink_metadata().is_ok())
}

/// `name` as the Trash keeps it: short enough for its info file's ending and a
/// number beside it. The info has it whole.
fn trash_name(name: &str) -> String {
    tailed(name, "", NAME_MOST - ".trashinfo".len() - " 9999".len())
}

/// One item in the Trash: where its info says it came from, its name there, when.
#[derive(Debug, Clone, PartialEq)]
pub struct Trashed {
    pub name: String,
    pub from: PathBuf,
    pub when: String,
}

/// Moves `path` to the Trash: an info file first (made new, so two never
/// share a name), then the file itself renamed in; across file systems it is
/// copied in and the original removed. Returns where it is there. An
/// error: it is where it was, and nothing of it in the Trash. An error beside
/// the place: all of it is in the Trash, and some of it also where it was.
/// What is on a drive people pull out goes to that drive's own.
pub fn trash(path: &Path, progress: &Progress) -> io::Result<(PathBuf, Option<io::Error>)> {
    let Some((top, path)) = on_a_drive(&std::path::absolute(path)?) else { return trash_at_home(path, progress) };
    let dir = drive_trash::make(&top).map_err(|e| drive_refuses(&top, e))?;
    trash_into(&dir, Some(&top), &path, progress)
}

/// The same into the person's own Trash, wherever `path` is: for what is
/// replaced, which on its own drive would take the room of what replaces it.
pub fn trash_at_home(path: &Path, progress: &Progress) -> io::Result<(PathBuf, Option<io::Error>)> {
    let dir = trash_dir().ok_or_else(|| io::Error::other("no Trash folder (no home)"))?;
    fs::create_dir_all(dir.join("files"))?;
    fs::create_dir_all(dir.join("info"))?;
    trash_into(&dir, None, path, progress)
}

/// `top`: `dir` is the trash of the drive mounted there, whose notes say where
/// things were from there on: it is mounted elsewhere on another computer.
fn trash_into(
    dir: &Path,
    top: Option<&Path>,
    path: &Path,
    progress: &Progress,
) -> io::Result<(PathBuf, Option<io::Error>)> {
    let (files, info) = (dir.join("files"), dir.join("info"));
    let refused = |e| match top {
        Some(top) => drive_refuses(top, e),
        None => e,
    };
    let name = trash_name(&path.file_name().ok_or_else(|| io::Error::other("no name"))?.to_string_lossy());
    let path = std::path::absolute(path)?;
    for _ in 0..50 {
        let n = free_name(&name, |n| {
            files.join(n).symlink_metadata().is_ok() || info.join(format!("{n}.trashinfo")).exists()
        });
        let info_path = info.join(format!("{n}.trashinfo"));
        let text = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            escape(top.and_then(|top| path.strip_prefix(top).ok()).unwrap_or(&path)),
            vergence_widgets::files::local_stamp(std::time::SystemTime::now())
        );
        let made = fs::OpenOptions::new().write(true).create_new(true).open(&info_path);
        let mut f = match made {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(refused(e)),
        };
        let dest = files.join(&n);
        let moved = f.write_all(text.as_bytes()).map_err(refused).and_then(|()| match fs::rename(&path, &dest) {
            Ok(()) => Ok(None),
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices && !progress.rename_only => {
                progress.total.fetch_add(tree_size(&path), Ordering::Relaxed);
                may_leave(&path)?;
                let mut moved = Move::default();
                synced(f.sync_all())?;
                copy_whole(&path, &dest, progress, Some(&mut moved))?;
                // Emptied meanwhile, the Trash has lost the info of a file
                // that was not there yet; without it nothing is put back.
                if !info_path.exists()
                    && let Err(e) = fs::write(&info_path, &text)
                {
                    let _ = remove_tree(&dest);
                    return Err(e);
                }
                Ok(let_go(&path, &dest, &moved, progress))
            }
            Err(e) => Err(e),
        });
        return match moved {
            Ok(left) => Ok((dest, left)),
            Err(e) => {
                let _ = fs::remove_file(&info_path);
                Err(e)
            }
        };
    }
    Err(io::Error::other("no free name in the Trash"))
}

/// Moves these to the Trash, after those in `done` that are there already:
/// one undo for all. Stops at the first error.
pub fn trash_all(paths: &[PathBuf], mut done: Vec<(PathBuf, PathBuf)>, progress: &Progress) -> (Done, Option<String>) {
    let mut error = None;
    for p in paths {
        let e = match trash(p, progress) {
            Ok((there, left)) => {
                done.push((p.clone(), there));
                left
            }
            Err(e) => Some(e),
        };
        if let Some(e) = e {
            error = Some(not_trashed(p, &e));
            break;
        }
    }
    (Done::Trashed(done), error)
}

/// Why `p` did not go to the Trash, or not all of it, in words.
pub fn not_trashed(p: &Path, e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::Interrupted {
        return "Stopped.".into();
    }
    format!("“{}” could not be moved to the Trash: {e}", p.file_name().unwrap_or_default().to_string_lossy())
}

/// What is in the person's own Trash, newest first.
#[cfg(test)]
pub fn trashed() -> Vec<Trashed> {
    trash_dir().map(|d| trashed_in(&d)).unwrap_or_default()
}

/// The top of the drive `dir` is the trash of.
fn top_of(dir: &Path) -> Option<&Path> {
    dir.parent().filter(|top| drive_trash::place(top) == dir)
}

/// Where a note on the drive at `top` says a thing was: on that drive, and
/// nowhere else, whoever wrote the note. One that says otherwise means the top.
fn from_on(top: &Path, said: &Path) -> PathBuf {
    let within = said.strip_prefix(top).unwrap_or(said);
    if within.components().all(|c| matches!(c, std::path::Component::Normal(_))) && within.file_name().is_some() {
        return top.join(within);
    }
    top.join(said.file_name().unwrap_or("Unnamed".as_ref()))
}

/// What is in the trash at `dir` (its `files` and `info`), newest first.
pub fn trashed_in(dir: &Path) -> Vec<Trashed> {
    let top = top_of(dir);
    let mut out: Vec<Trashed> = fs::read_dir(dir.join("info"))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let file = e.file_name().to_string_lossy().into_owned();
                    let name = file.strip_suffix(".trashinfo")?.to_string();
                    // Short, and a file: a drive's is as whoever had it left it.
                    let text = vergence_types::read_regular(&e.path(), 64 << 10).ok()?;
                    let text = String::from_utf8(text).ok()?;
                    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)).map(str::trim).map(str::to_string);
                    let from = unescape(&get("Path=")?);
                    Some(Trashed {
                        name,
                        from: top.map_or_else(|| from.clone(), |top| from_on(top, &from)),
                        when: get("DeletionDate=").unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.when.cmp(&a.when));
    out
}

/// The trash that `at` is an item of.
fn trash_of(at: &Path) -> Option<PathBuf> {
    let files = at.parent().filter(|d| d.file_name() == Some("files".as_ref()))?;
    trashes().into_iter().find(|t| files.parent() == Some(t))
}

/// Puts the item at `at` in a trash back where it came from (a free name there
/// if that one is taken); its info file goes. Returns where it went.
pub fn restore(at: &Path, progress: &Progress) -> io::Result<PathBuf> {
    let gone = || io::Error::other("not in the Trash");
    let dir = trash_of(at).ok_or_else(gone)?;
    let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let item = trashed_in(&dir).into_iter().find(|t| t.name == name).ok_or_else(gone)?;
    let parent = item.from.parent().ok_or_else(|| io::Error::other("no folder to go back to"))?.to_path_buf();
    // A drive's note cannot lead off it by a link there either.
    if let Some(top) = top_of(&dir) {
        let there = parent.ancestors().find(|p| p.symlink_metadata().is_ok()).unwrap_or(top);
        if !there.canonicalize()?.starts_with(top.canonicalize()?) {
            return Err(io::Error::other("the folder it was in is a link to another disk"));
        }
    }
    fs::create_dir_all(&parent)?;
    let want = item.from.file_name().unwrap_or(name.as_ref());
    let to = free_place(&parent, want, |p| p.symlink_metadata().is_ok());
    // Some of it still in the Trash: its info stays with it.
    if !progress.rename_only {
        progress.total.fetch_add(tree_size(at), Ordering::Relaxed);
    }
    if let Some(e) = move_item(at, &to, progress)? {
        return Err(e);
    }
    let _ = fs::remove_file(dir.join("info").join(format!("{name}.trashinfo")));
    Ok(to)
}

/// Whether `name` in the Trash is a copy into it not whole yet, or never to
/// be: no item, and not listed as one. One thrown there has its info.
fn unfinished(trash: &Path, name: &str) -> bool {
    name.starts_with(PART) && trash.join("info").join(format!("{name}.trashinfo")).symlink_metadata().is_err()
}

/// What the trash at `dir` holds, item by item.
fn trash_items(dir: &Path) -> impl Iterator<Item = fs::DirEntry> {
    let files = fs::read_dir(dir.join("files")).into_iter().flatten().flatten();
    files.filter(move |e| !unfinished(dir, &e.file_name().to_string_lossy()))
}

/// How many items the Trash holds, and how many of them each drive plugged in.
pub fn trash_count() -> (usize, Vec<(String, usize)>) {
    let mut all = trash_dir().map_or(0, |d| trash_items(&d).count());
    let mut drives = Vec::new();
    for dir in drive_trashes() {
        let n = trash_items(&dir).count();
        let name = top_of(&dir).and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
        all += n;
        drives.extend((n > 0).then_some((name, n)));
    }
    (all, drives)
}

/// Whether it holds any: the first found answers, for this is asked each time
/// the desktop is drawn. A drive that does not answer is taken as empty.
pub fn trash_full() -> bool {
    trash_dir().is_some_and(|d| trash_items(&d).next().is_some())
        || (!plugged().is_empty()
            && crate::tab::within(crate::tab::READ_WAIT, || drive_trashes().iter().any(|d| drive_trash::any(d)))
                .unwrap_or(false))
}

/// What the trash of the drive at `top` holds: how many items, and how much
/// if that is counted within `wait`. None if there is nothing.
pub fn drive_holds(top: &Path, wait: Duration) -> Option<(usize, Option<u64>)> {
    let dir = drive_trash::at(top)?;
    let n = trash_items(&dir).count();
    (n > 0).then(|| (n, drive_trash::size(&dir, Instant::now() + wait)))
}

/// Deletes one item for good; out of the Trash, its info goes too.
pub fn delete_forever(p: &Path) -> io::Result<()> {
    remove_tree(p)?;
    if let (Some(dir), Some(n)) = (trash_of(p), p.file_name()) {
        let _ = fs::remove_file(dir.join("info").join(format!("{}.trashinfo", n.to_string_lossy())));
    }
    Ok(())
}

/// Empties the Trash, and that of each drive plugged in: every file and its
/// info. One that cannot be deleted stays and the others still go; returns
/// which stayed and why, in words. Stopped between items, what is left keeps
/// its info and can still be put back.
pub fn empty_trash(progress: &Progress) -> Option<String> {
    let all = trashes();
    if all.is_empty() {
        return Some("There is no Trash folder.".into());
    }
    stayed(all.iter().flat_map(|dir| empty(dir, progress)).collect())
}

/// Empties the trash of the drive at `top` alone.
pub fn empty_drive(top: &Path, progress: &Progress) -> Option<String> {
    stayed(drive_trash::at(top).map(|dir| empty(&dir, progress)).unwrap_or_default())
}

/// What stayed as a trash was emptied, in words.
fn stayed(stay: Vec<(String, io::Error)>) -> Option<String> {
    let (name, e) = stay.first()?;
    let why = format!("“{name}” could not be deleted: {}", vergence_widgets::files::plain(e));
    Some(if stay.len() == 1 { why } else { format!("{} items are still in the Trash. {why}", stay.len()) })
}

fn empty(dir: &Path, progress: &Progress) -> Vec<(String, io::Error)> {
    let known = trashed_in(dir);
    let mut stay = Vec::new();
    for e in fs::read_dir(dir.join("files")).into_iter().flatten().flatten() {
        if progress.stops() {
            break;
        }
        let there = e.file_name().to_string_lossy().into_owned();
        if unfinished(dir, &there) {
            continue;
        }
        *progress.now.lock().unwrap_or_else(|e| e.into_inner()) = there.clone();
        if let Err(e) = delete_forever(&e.path()) {
            // By the name it had, as the Trash's window lists it.
            let had = known.iter().find(|t| t.name == there).and_then(|t| t.from.file_name());
            stay.push((had.map_or(there, |n| n.to_string_lossy().into_owned()), e));
        }
    }
    clear_parts(&dir.join("files"), progress);
    // Infos whose file is long gone.
    for e in fs::read_dir(dir.join("info")).into_iter().flatten().flatten() {
        let info = e.file_name().to_string_lossy().into_owned();
        let of = dir.join("files").join(info.strip_suffix(".trashinfo").unwrap_or(&info));
        if of.symlink_metadata().is_err() {
            let _ = remove_tree(&e.path());
        }
    }
    if top_of(dir).is_some() {
        drive_trash::tidy(dir);
    }
    stay
}

/// How a long job is doing: bytes done of all, the file now, and a flag to stop.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub now: Mutex<String>,
    pub stop: AtomicBool,
    /// Only what a rename does at once. What another file system holds is
    /// refused untouched (ErrorKind::CrossesDevices), for a worker to copy.
    pub rename_only: bool,
    /// The folders already cleared of what killed programs left there.
    cleared: Mutex<HashSet<PathBuf>>,
    /// Whether what is copied to is a drive people pull out ([`Flushed`]):
    /// None asks the system, once for each file system (`drives`).
    pub to_drive: Option<bool>,
    drives: Mutex<HashMap<u64, bool>>,
    /// Bytes copied to such a drive and not known to be on it: not in `done` yet.
    unwritten: AtomicU64,
    /// When the drive last had everything.
    written_at: Mutex<Option<Instant>>,
    /// Held between two pieces until this is false again.
    pub paused: AtomicBool,
    /// Not begun: another job writes to the same drive.
    pub waiting: AtomicBool,
    /// All is copied, and the drive is still writing.
    pub finishing: AtomicBool,
    /// It is in the session's list ([`crate::report`]), whose window has it
    /// when the one it began in is closed.
    pub listed: AtomicBool,
    /// That window is closed: nobody else says what goes wrong.
    pub alone: AtomicBool,
    /// The item of a paste it is at, and how many come after it.
    item: Mutex<String>,
    pub items_left: AtomicU32,
    /// Items in their place that a drive may not have all of yet, and how
    /// many it is known to have.
    placed: Mutex<Vec<PathBuf>>,
    on_drive: AtomicU32,
}

impl Progress {
    /// For the window's own thread, which must not wait for a copy.
    pub fn at_once() -> Progress {
        Progress { rename_only: true, ..Default::default() }
    }

    fn is_drive(&self, f: &fs::File) -> bool {
        use std::os::unix::fs::MetadataExt;
        if let Some(is) = self.to_drive {
            return is;
        }
        let Ok(m) = f.metadata() else { return false };
        let mut drives = self.drives.lock().unwrap_or_else(|e| e.into_inner());
        *drives.entry(m.dev()).or_insert_with(|| vergence_media::drives::removable_number(m.dev()))
    }

    /// Whether it is to stop. Paused, it is held here until it goes on or stops.
    pub fn stops(&self) -> bool {
        while self.paused.load(Ordering::Relaxed) && !self.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.stop.load(Ordering::Relaxed)
    }

    /// An item of a paste is in its place.
    fn placed(&self, at: &Path) {
        self.placed.lock().unwrap_or_else(|e| e.into_inner()).push(at.to_path_buf());
    }

    fn unsure(&self) -> Vec<PathBuf> {
        self.placed.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// What became of the items when their drive was pulled out: the one it was
    /// at, those the drive may not have all of, and those it has.
    pub fn cut_short(&self) -> String {
        // A folder is under its own name only when all of it is there.
        let mut at = self.item.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if at.is_empty() {
            at = self.now.lock().unwrap_or_else(|e| e.into_inner()).clone();
        }
        let at = if self.finishing.load(Ordering::Relaxed) { String::new() } else { at };
        let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let unsure: Vec<String> = self.unsure().iter().map(name).collect();
        cut_words(&at, &unsure, self.on_drive.load(Ordering::Relaxed))
    }

    /// All that was copied is on its disk.
    fn all_written(&self) {
        let placed = std::mem::take(&mut *self.placed.lock().unwrap_or_else(|e| e.into_inner()));
        self.on_drive.fetch_add(placed.len() as u32, Ordering::Relaxed);
        self.done.fetch_add(self.unwritten.swap(0, Ordering::Relaxed), Ordering::Relaxed);
        *self.written_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    /// Bytes copied, on the disk or not.
    fn copied(&self) -> u64 {
        self.done.load(Ordering::Relaxed) + self.unwritten.load(Ordering::Relaxed)
    }
}

fn cut_words(at: &str, unsure: &[String], whole: u32) -> String {
    let mut out = Vec::new();
    if !at.is_empty() {
        out.push(format!("“{at}” was not finished."));
    }
    match unsure {
        [] => {}
        [one] => out.push(format!("The drive may not have all of “{one}”.")),
        [first, more @ ..] => out.push(format!("The drive may not have all of “{first}” and {} more.", more.len())),
    }
    match whole {
        0 => {}
        1 => out.push("The item before is whole.".into()),
        n => out.push(format!("The {n} items before are whole.")),
    }
    out.join(" ")
}

/// A file being copied to a drive people pull out. The system takes writes
/// into memory, gigabytes of them, and a slow stick has them minutes later: a
/// copy that said it was done by then would lose files to whoever believed
/// it. So the drive is made to keep up, and only what it has is counted.
struct Flushed {
    /// Whether the disk can be synced whole; else each file is, as it goes.
    whole: bool,
    at: u64,
    start: u64,
    /// The piece on its way to the drive while the next is read.
    before: Option<u64>,
}

impl Flushed {
    const PIECE: u64 = 8 << 20;
    /// Of small files, and the ends of large ones: how much waits, how long.
    const MOST: u64 = 32 << 20;
    const LONGEST: Duration = Duration::from_secs(2);

    fn new(f: &fs::File) -> Flushed {
        Flushed { whole: syncs_whole(f), at: 0, start: 0, before: None }
    }

    fn wrote(&mut self, n: u64, f: &fs::File, progress: &Progress) -> io::Result<()> {
        self.at += n;
        progress.unwritten.fetch_add(n, Ordering::Relaxed);
        let len = self.at - self.start;
        if len < Self::PIECE {
            return Ok(());
        }
        let on_it = if self.whole {
            synced(vergence_media::drives::write_out(f, self.start, len, false))?;
            match self.before.replace(len) {
                Some(before) => {
                    synced(vergence_media::drives::write_out(f, self.start - before, before, true)).map(|()| before)?
                }
                None => 0,
            }
        } else {
            synced(f.sync_data()).map(|()| len)?
        };
        self.start = self.at;
        progress.unwritten.fetch_sub(on_it, Ordering::Relaxed);
        progress.done.fetch_add(on_it, Ordering::Relaxed);
        Ok(())
    }

    /// The file is whole.
    fn end(self, f: &fs::File, progress: &Progress) -> io::Result<()> {
        if !self.whole {
            synced(f.sync_all())?;
            progress.all_written();
            return Ok(());
        }
        let since = *progress.written_at.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Instant::now);
        if progress.unwritten.load(Ordering::Relaxed) >= Self::MOST || since.elapsed() >= Self::LONGEST {
            sync_disk(f)?;
            progress.all_written();
        }
        Ok(())
    }
}

/// Before work that wrote to a drive people pull out is called done: all of
/// it on the drive. What went wrong, in words.
pub fn settle(done: &Done, progress: &Progress) -> Option<String> {
    let made = match done {
        Done::Copied(v) | Done::Extracted(v) => v.first()?,
        Done::Made(p) => p,
        Done::Replaced(d, _) => return settle(d, progress),
        // Moved to another disk, it is on it already ([`Group`]).
        _ => return None,
    };
    let dir = to_sync(made.parent()?).ok()??;
    if !progress.is_drive(&dir) {
        return None;
    }
    progress.finishing.store(true, Ordering::Relaxed);
    *progress.now.lock().unwrap_or_else(|e| e.into_inner()) = "Finishing writing to the drive".into();
    match sync_disk(&dir) {
        Ok(()) => {
            progress.all_written();
            None
        }
        Err(e) => Some(format!("Not all of it may be on the drive: {}", vergence_widgets::files::plain(&e))),
    }
}

/// The bytes a tree holds (files only; links not followed).
pub fn tree_size(p: &Path) -> u64 {
    let Ok(m) = p.symlink_metadata() else { return 0 };
    if m.is_dir() {
        fs::read_dir(p).map(|rd| rd.flatten().map(|e| tree_size(&e.path())).sum()).unwrap_or(0)
    } else {
        m.len()
    }
}

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "stopped")
}

/// Which file or folder `p` is, whatever path leads to it (a link: the link).
fn id(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    p.symlink_metadata().ok().map(|m| (m.dev(), m.ino()))
}

/// Whether the folder `dir` is `of` or below it, links followed.
fn within(dir: &Path, of: &Path) -> bool {
    let Some(of) = id(of) else { return false };
    dir.canonicalize().is_ok_and(|d| d.ancestors().any(|a| id(a) == Some(of)))
}

/// How the name of what is not whole yet begins; then the machine, the
/// program's pid, and two numbers that make it one of a kind. That is the name
/// of a lock file ([`Parts`]); what is copied under it has a number more.
const PART: &str = ".vergence-part-";

/// This machine, as the names of parts have it (a share may be used by two),
/// and where programs have pids of their own (a container) that place too.
/// None where nothing tells it: then no part is known to be left over.
fn machine() -> Option<&'static str> {
    static MARK: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    MARK.get_or_init(|| {
        let ids = ["/etc/machine-id", "/var/lib/dbus/machine-id", "/var/db/dbus/machine-id", "/etc/hostid"];
        let id = ids.iter().filter_map(|p| fs::read_to_string(p).ok()).find(|s| !s.trim().is_empty())?;
        let pids = fs::read_link("/proc/self/ns/pid").unwrap_or_default();
        // FNV-1a: the id itself is not for others to read on a share.
        let of = format!("{}{}", id.trim(), pids.display());
        let hash = of.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        Some(format!("{hash:016x}"))
    })
    .as_deref()
}

/// A name in `dir` for what is not whole yet: hidden, and never one there
/// already (an earlier program's, ended before it could clean up).
fn part_name(dir: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let p = dir.join(format!("{PART}{}-{}-{n}-{now}", machine().unwrap_or("0"), std::process::id()));
        if p.symlink_metadata().is_err() {
            return p;
        }
    }
}

/// Hidden names in a folder for what is not whole yet, and a lock file held
/// as long as one of them is in use: what another program finds there is left
/// over only if it can have the lock. Whatever is still under such a name
/// when this is dropped goes, and the lock after it.
struct Parts {
    dir: PathBuf,
    /// The lock file's name.
    name: String,
    /// None where the file system has no locks: nobody then takes them away.
    lock: Option<fs::File>,
    given: usize,
}

impl Parts {
    fn new(dir: &Path) -> io::Result<Parts> {
        for _ in 0..50 {
            let p = part_name(dir);
            let f = match fs::OpenOptions::new().write(true).create_new(true).open(&p) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                f => f?,
            };
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let lock = match lock(&f) {
                // Another may have found it before it was locked.
                Ok(true) if same_file(&f, &p) => Some(f),
                Ok(_) => continue,
                Err(_) => {
                    let _ = fs::remove_file(&p);
                    None
                }
            };
            return Ok(Parts { dir: dir.to_path_buf(), name, lock, given: 0 });
        }
        Err(io::Error::other("no name for the copy while it is made"))
    }

    fn next(&mut self) -> PathBuf {
        self.given += 1;
        self.dir.join(format!("{}-{}", self.name, self.given - 1))
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        let parts = (0..self.given).map(|i| self.dir.join(format!("{}-{i}", self.name)));
        let stay = parts.filter(|p| p.symlink_metadata().is_ok() && remove_tree(p).is_err()).count();
        // One that could not be removed is for a later job to find.
        if self.lock.is_some() && stay == 0 {
            let _ = fs::remove_file(self.dir.join(&self.name));
        }
    }
}

/// Takes the lock on `f`, without waiting: false if another has it, an error
/// if the file system has none. It goes with `f`, however the program ends.
fn lock(f: &fs::File) -> io::Result<bool> {
    match f.try_lock() {
        Ok(()) => Ok(true),
        Err(fs::TryLockError::WouldBlock) => Ok(false),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Whether `f` is what is at `p`.
fn same_file(f: &fs::File, p: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let of = |m: fs::Metadata| (m.dev(), m.ino());
    f.metadata().is_ok_and(|a| p.symlink_metadata().is_ok_and(|b| of(a) == of(b)))
}

/// Whether `name` is the lock of a program that is gone: one of this machine,
/// for the pids of another say nothing here.
fn left_over(name: &str) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let Some(rest) = name.strip_prefix(PART) else { return false };
    let f: Vec<&str> = rest.split('-').collect();
    let [of, pid, n, nanos] = f[..] else { return false };
    let (Ok(pid), Ok(_), Ok(_)) = (pid.parse::<i32>(), n.parse::<u64>(), nanos.parse::<u32>()) else { return false };
    if machine() != Some(of) || pid <= 0 || pid as u32 == std::process::id() {
        return false;
    }
    // SAFETY: signal 0 is sent to no one; only whether the pid is there is said.
    let there = unsafe { kill(pid, 0) } == 0;
    // Another user's program is there too, though it may not be asked.
    !there && !matches!(io::Error::last_os_error().kind(), io::ErrorKind::PermissionDenied)
}

/// Removes what a program that was killed left half done in `dir`, once in a
/// job. What cannot be removed is no reason to stop it.
fn clear_parts(dir: &Path, progress: &Progress) {
    if !progress.cleared.lock().unwrap_or_else(|e| e.into_inner()).insert(dir.to_path_buf()) {
        return;
    }
    let there: Vec<String> = (fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(PART))
        .collect();
    for name in there.iter().filter(|n| left_over(n)) {
        // The pid is not enough: a container may have the machine's id and
        // pids of its own, and a share the same from two machines.
        let at = dir.join(name);
        let Ok(m) = at.symlink_metadata() else { continue };
        // Left by [`may_leave`]: nothing is ever in it, so only an empty one.
        if m.is_dir() {
            let _ = fs::remove_dir(&at);
        }
        // To write as well: NFS gives no such lock on what is only read.
        let open = || fs::OpenOptions::new().read(true).write(true).open(&at);
        let Some(f) = m.is_file().then(open).and_then(Result::ok) else { continue };
        if !matches!(lock(&f), Ok(true)) || !same_file(&f, &at) {
            continue;
        }
        let of = |n: &&String| {
            let n = n.strip_prefix(name.as_str()).and_then(|n| n.strip_prefix('-'));
            n.is_some_and(|n| n.parse::<usize>().is_ok())
        };
        if there.iter().filter(of).all(|n| remove_tree(&dir.join(n)).is_ok()) {
            let _ = fs::remove_file(&at);
        }
    }
}

/// A sync's answer, where the file system can do one at all.
fn synced(r: io::Result<()>) -> io::Result<()> {
    match r {
        Err(e) if matches!(e.kind(), io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported) => Ok(()),
        r => r,
    }
}

/// Everything written so far to the disk `f` is on put there, and whether any
/// of it could not be since `f` was opened (so: opened before the writing).
#[cfg(target_os = "linux")]
fn sync_disk(f: &fs::File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn syncfs(fd: i32) -> i32;
    }
    // SAFETY: syncfs(2) on a descriptor held open here; no memory passed.
    if unsafe { syncfs(f.as_raw_fd()) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// No such call: each file is synced as it is written ([`Move::each`]).
#[cfg(not(target_os = "linux"))]
fn sync_disk(f: &fs::File) -> io::Result<()> {
    synced(f.sync_all())
}

/// What kind of file system `f` is on, as statfs(2) numbers them.
#[cfg(target_os = "linux")]
fn fs_kind(f: &fs::File) -> Option<i64> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn fstatfs(fd: i32, buf: *mut std::ffi::c_long) -> i32;
    }
    // The kind is the first word of the answer, which is some 15 words.
    let mut buf: [std::ffi::c_long; 64] = [0; 64];
    // SAFETY: a descriptor held open here, and more room than the answer takes.
    let r = unsafe { fstatfs(f.as_raw_fd(), buf.as_mut_ptr()) };
    (r == 0).then_some(buf[0] as i64)
}

/// Whether [`sync_disk`] reaches the disk `f` is on: a program behind a FUSE
/// mount is told of a file's sync, not of the whole disk's.
#[cfg(target_os = "linux")]
fn syncs_whole(f: &fs::File) -> bool {
    const FUSE: i64 = 0x6573_5546;
    fs_kind(f).is_some_and(|k| k != FUSE)
}

#[cfg(not(target_os = "linux"))]
fn syncs_whole(_: &fs::File) -> bool {
    false
}

/// `p` opened to be synced; None if it may not be read, which is no failure
/// of the disk.
fn to_sync(p: &Path) -> io::Result<Option<fs::File>> {
    match fs::File::open(p) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(None),
        f => f.map(Some),
    }
}

/// Copies a file, a folder with all in it, or a link (as a link), to `to`,
/// which must not exist. Progress counts bytes; `stop` ends it between
/// pieces. `to` is there only once it is whole: until then the copy has a
/// hidden name beside it, so one cut short, even by the program ending, never
/// passes for the real thing. One that fails or is stopped is removed.
pub fn copy_tree(from: &Path, to: &Path, progress: &Progress) -> io::Result<()> {
    copy_whole(from, to, progress, None)
}

/// A move made by copying: done only when all of it is on the disk, for the
/// original is to be removed after it.
#[derive(Default)]
struct Move {
    /// What was copied, as it was then, for only that is removed.
    seen: HashMap<PathBuf, Seen>,
    /// Each file synced as it is written, where the whole disk cannot be at
    /// the end: a wait for every small file.
    each: bool,
}

/// A file as it was when it was copied: any change to it, and another saved
/// in its place, shows in one of these.
#[derive(Clone, PartialEq)]
struct Seen {
    dev: u64,
    ino: u64,
    len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Seen {
    fn of(m: &fs::Metadata) -> Seen {
        use std::os::unix::fs::MetadataExt;
        Seen {
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }

    /// The bytes may still be the same: a file with two names changes as the
    /// first is removed, and FAT numbers its files anew as it goes.
    fn like(&self, now: &Seen) -> bool {
        (self.dev, self.len, self.modified) == (now.dev, now.len, now.modified)
    }
}

/// Whether two files hold the same bytes; an error if told to stop.
fn same_bytes(a: &Path, b: &Path, progress: &Progress) -> io::Result<bool> {
    let (mut a, mut b) = (vergence_types::open_regular(a)?, vergence_types::open_regular(b)?);
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        if progress.stops() {
            return Err(stopped());
        }
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(b.read(&mut y)? == 0);
        }
        match b.read_exact(&mut y[..n]) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            r => r?,
        }
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

/// Whether a file of this name is a launcher, which the desktop starts at a
/// double click if it may run.
fn is_launcher(p: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    const END: &[u8] = b".desktop";
    p.file_name().is_some_and(|n| n.len() >= END.len() && n.as_bytes()[n.len() - END.len()..].eq_ignore_ascii_case(END))
}

/// Before `from` is copied to `to`: whether it can be, and what killed
/// programs left there cleared.
fn ready(from: &Path, to: &Path, progress: &Progress) -> io::Result<()> {
    let dir = to.parent().ok_or_else(|| io::Error::other("no folder to copy into"))?;
    if to.starts_with(from) || within(dir, from) {
        return Err(io::Error::other("a folder cannot be copied into itself"));
    }
    clear_parts(dir, progress);
    Ok(())
}

/// Gives `part`, now whole, its name; removed if it cannot have it.
pub(crate) fn named(part: &Path, to: &Path) -> io::Result<()> {
    let r = match to.symlink_metadata() {
        Ok(_) => Err(io::Error::new(io::ErrorKind::AlreadyExists, "something of that name is there")),
        Err(_) => fs::rename(part, to),
    };
    if r.is_err() {
        let _ = remove_tree(part);
    }
    r
}

/// [`copy_tree`], or the copy a move is made by.
fn copy_whole(from: &Path, to: &Path, progress: &Progress, moved: Option<&mut Move>) -> io::Result<()> {
    let dir = to.parent().ok_or_else(|| io::Error::other("no folder to copy into"))?;
    if let Some(moved) = moved {
        let mut one = Group::open(dir)?;
        one.hold(from, to, progress)?;
        return one.place(progress).pop().map_or(Ok(()), |(held, r)| {
            *moved = held.moved;
            r
        });
    }
    ready(from, to, progress)?;
    // Whatever of it is not named goes with `parts`.
    let mut parts = Parts::new(dir)?;
    let part = parts.next();
    copy_part(from, &part, progress, None)?;
    named(&part, to)
}

/// Items on their way to a folder on another disk, copied there under hidden
/// names: the disk is synced once for all of them, for that takes as long for
/// a small file as for a thousand.
struct Group {
    parts: Parts,
    /// The folder, opened before anything is written to it, so that every
    /// error since is told. None where it may not be read.
    disk: Option<fs::File>,
    began: Instant,
    bytes: u64,
    files: usize,
    held: Vec<Held>,
}

struct Held {
    from: PathBuf,
    to: PathBuf,
    part: PathBuf,
    moved: Move,
}

impl Group {
    /// The most a group holds, of each: no original stays much longer than
    /// its copy takes, and a stop does not take back much.
    const BYTES: u64 = 256 << 20;
    const FILES: usize = 1000;
    /// (Not in tests, where a busy machine would decide how many groups there are.)
    const TIME: Duration = Duration::from_secs(if cfg!(test) { 600 } else { 2 });

    fn open(dir: &Path) -> io::Result<Group> {
        let disk = to_sync(dir)?;
        Ok(Group { parts: Parts::new(dir)?, disk, began: Instant::now(), bytes: 0, files: 0, held: Vec::new() })
    }

    /// Copies one more, under a hidden name. One that fails leaves nothing,
    /// and the others as they are.
    fn hold(&mut self, from: &Path, to: &Path, progress: &Progress) -> io::Result<()> {
        ready(from, to, progress)?;
        if let Some(from) = from.parent() {
            clear_parts(from, progress);
        }
        let each = !self.disk.as_ref().is_some_and(syncs_whole);
        let mut moved = Move { each, ..Default::default() };
        let part = self.parts.next();
        let before = progress.copied();
        if let Err(e) = copy_part(from, &part, progress, Some(&mut moved)) {
            let _ = remove_tree(&part);
            return Err(e);
        }
        self.bytes += progress.copied().saturating_sub(before);
        self.files += moved.seen.len().max(1);
        self.held.push(Held { from: from.to_path_buf(), to: to.to_path_buf(), part, moved });
        Ok(())
    }

    /// Whether `more` bytes are too many beside what it holds.
    fn full(&self, more: u64) -> bool {
        self.disk.is_none()
            || self.bytes + more >= Self::BYTES
            || self.files >= Self::FILES
            || self.began.elapsed() >= Self::TIME
    }

    /// All of it on the disk, then each its name, and those on the disk too:
    /// only then may an original go. Those that could not be placed are where
    /// they were, and nothing of them here.
    /// Told to stop while the disk was synced, none is placed.
    fn place(self, progress: &Progress) -> Vec<(Held, io::Result<()>)> {
        // The same for each that it happened to.
        let again = |e: &io::Error| {
            e.raw_os_error().map_or_else(|| io::Error::new(e.kind(), e.to_string()), io::Error::from_raw_os_error)
        };
        let synced_all = self.disk.as_ref().map_or(Ok(()), sync_disk);
        let stop = progress.stop.load(Ordering::Relaxed);
        if let Err(e) = synced_all.and_then(|()| if stop { Err(stopped()) } else { Ok(()) }) {
            return self.held.into_iter().map(|h| (h, Err(again(&e)))).collect();
        }
        progress.all_written();
        let mut placed: Vec<_> = (self.held.into_iter())
            .map(|h| {
                let r = named(&h.part, &h.to);
                (h, r)
            })
            .collect();
        let whole = self.disk.as_ref().map(|d| synced(d.sync_all()));
        for (h, r) in placed.iter_mut().filter(|(_, r)| r.is_ok()) {
            let on_disk = match &whole {
                Some(r) => r.as_ref().map(|_| ()).map_err(again),
                // A folder that cannot be read: by what is in it (a link
                // leads elsewhere, and has nothing of its own to sync).
                None if h.to.is_symlink() => Ok(()),
                None => to_sync(&h.to).and_then(|f| f.map_or(Ok(()), |f| sync_disk(&f))),
            };
            if on_disk.is_err() {
                let _ = remove_tree(&h.to);
                *r = on_disk;
            }
        }
        placed
    }

    /// Places it and removes the originals; the moves done go into `moved`.
    /// Told to stop, nothing of it stays. Returns the first thing that went
    /// wrong, in words.
    fn finish(self, moved: &mut Vec<(PathBuf, PathBuf)>, progress: &Progress) -> Option<String> {
        if progress.stops() {
            return Some("Stopped.".into());
        }
        let mut wrong = Vec::new();
        for (h, r) in self.place(progress) {
            let e = match r {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => return Some("Stopped.".into()),
                Ok(()) => {
                    progress.on_drive.fetch_add(1, Ordering::Relaxed);
                    moved.push((h.from.clone(), h.to.clone()));
                    let_go(&h.from, &h.to, &h.moved, progress)
                }
                Err(e) => Some(e),
            };
            wrong.extend(e.map(|e| not_moved(&h.from, &e)));
        }
        let more = wrong.len().saturating_sub(1);
        wrong.into_iter().next().map(|e| if more == 0 { e } else { format!("{e} (and {more} more)") })
    }
}

/// Why `from` was not copied or moved, or not all of it, in words.
fn not_moved(from: &Path, e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::Interrupted {
        return "Stopped.".into();
    }
    let why = e.to_string();
    // The number is nothing to a person.
    let why = why.split(" (os error").next().unwrap_or(&why);
    format!("“{}”: {why}", from.file_name().unwrap_or_default().to_string_lossy())
}

fn copy_part(from: &Path, to: &Path, progress: &Progress, mut moved: Option<&mut Move>) -> io::Result<()> {
    if progress.stops() {
        return Err(stopped());
    }
    let m = from.symlink_metadata()?;
    if m.file_type().is_symlink() {
        if let Some(moved) = moved {
            moved.seen.insert(from.to_path_buf(), Seen::of(&m));
        }
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
    }
    if m.is_dir() {
        fs::create_dir(to)?;
        for e in fs::read_dir(from)? {
            // A folder that cannot be listed to its end is not copied whole.
            let e = e?;
            copy_part(&e.path(), &to.join(e.file_name()), progress, moved.as_deref_mut())?;
        }
        if moved.is_some_and(|m| m.each) {
            synced(fs::File::open(to).and_then(|d| d.sync_all()))?;
        }
        let _ = fs::set_permissions(to, m.permissions());
        return Ok(());
    }
    if let Some(n) = from.file_name() {
        *progress.now.lock().unwrap_or_else(|e| e.into_inner()) = n.to_string_lossy().into_owned();
    }
    if !m.is_file() {
        return Err(io::Error::other("only files, folders and links are copied (not a pipe, a device or a socket)"));
    }
    let mut src = vergence_types::open_regular(from)?;
    let before = src.metadata()?;
    let mut dst = fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut copied = 0;
    let mut drive = progress.is_drive(&dst).then(|| Flushed::new(&dst));
    loop {
        if progress.stops() {
            return Err(stopped());
        }
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
        copied += n as u64;
        match &mut drive {
            Some(d) => d.wrote(n as u64, &dst, progress)?,
            None => {
                progress.done.fetch_add(n as u64, Ordering::Relaxed);
            }
        }
    }
    if let Some(moved) = moved.as_deref_mut() {
        let (before, now) = (Seen::of(&before), Seen::of(&src.metadata()?));
        if copied < now.len || !before.like(&now) {
            return Err(io::Error::other("it was changed while it was copied"));
        }
        moved.seen.insert(from.to_path_buf(), before);
    }
    // The modes without setuid, setgid or sticky: a copy is the person's own
    // file, and a stick's setuid program must not become one here. Nor may a
    // launcher from another disk start without asking: its modes are whoever's
    // disk that is, or no one's (FAT shows every file as runnable). On one
    // disk the bit stays: whoever allowed the launcher there need not again.
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let asks = is_launcher(from) && dst.metadata()?.dev() != m.dev();
        let mask = if asks { 0o666 } else { 0o777 };
        dst.set_permissions(fs::Permissions::from_mode(m.permissions().mode() & mask))?;
    }
    if let Ok(t) = m.modified() {
        let _ = dst.set_modified(t);
    }
    // Where it came from goes with it (a download's mark: origin.rs).
    vergence_types::origin::copy(from, to);
    if let Some(d) = drive {
        d.end(&dst, progress)?;
    }
    if moved.is_some_and(|m| m.each) { synced(dst.sync_all()) } else { Ok(()) }
}

/// Whether what is in `from`'s folder may be taken out of it, asked before a
/// long copy that would end in a refusal. A full disk still gives things up.
fn may_leave(from: &Path) -> io::Result<()> {
    let Some(dir) = from.parent() else { return Ok(()) };
    let probe = part_name(dir);
    match fs::create_dir(&probe) {
        // Gone already if another program took it for left over.
        Ok(()) => fs::remove_dir(&probe).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        Err(e) if matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem) => Err(e),
        Err(_) => Ok(()),
    }
}

/// Removes `from` after it was moved by copying it to `copy`: only what was
/// copied and is still as it was then. What was put there or saved again
/// meanwhile stays, and so do the folders it is in; the rest goes, and the
/// first thing that stayed is said.
fn remove_moved(from: &Path, copy: &Path, moved: &Move, progress: &Progress) -> io::Result<()> {
    let m = match from.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        m => m?,
    };
    let still = if m.is_dir() {
        copy.symlink_metadata().is_ok_and(|c| c.is_dir())
    } else {
        let now = Seen::of(&m);
        match moved.seen.get(from) {
            // Of a copy that something was taken from, the original is all there is.
            Some(then)
                if !copy
                    .symlink_metadata()
                    .is_ok_and(|c| c.file_type() == m.file_type() && (m.is_symlink() || c.len() == then.len)) =>
            {
                false
            }
            Some(then) if *then == now => true,
            Some(then) if then.like(&now) && m.is_symlink() => fs::read_link(from)? == fs::read_link(copy)?,
            // Written to again while that was read, it is not what was compared.
            Some(then) if then.like(&now) => {
                same_bytes(from, copy, progress)? && Seen::of(&from.symlink_metadata()?) == now
            }
            _ => false,
        }
    };
    if !still {
        let name = from.file_name().unwrap_or_default().to_string_lossy();
        return Err(io::Error::other(format!("“{name}” is new, or it or its copy was changed meanwhile")));
    }
    if !m.is_dir() {
        return fs::remove_file(from);
    }
    open_up(from, &m);
    let mut stays = None;
    for e in fs::read_dir(from)? {
        if let Err(e) = e.and_then(|e| remove_moved(&e.path(), &copy.join(e.file_name()), moved, progress)) {
            stays.get_or_insert(e);
        }
    }
    let gone = stays.map_or_else(|| fs::remove_dir(from), Err);
    if gone.is_err() {
        let _ = fs::set_permissions(from, m.permissions());
    }
    gone
}

/// The original of what was copied to `copy` removed: nothing, or why some of
/// it is still there. The copy is whole either way.
fn let_go(from: &Path, copy: &Path, moved: &Move, progress: &Progress) -> Option<io::Error> {
    let e = remove_moved(from, copy, moved, progress).err()?;
    Some(io::Error::other(format!("all of it was copied, but the original could not all be removed: {e}")))
}

/// Moves `from` to `to` (which must not exist): renamed if both are on one
/// file system, else copied and the original removed. An error: nothing
/// changed. An error inside Ok: it is at `to`, and some of the original also
/// where it was.
pub fn move_item(from: &Path, to: &Path, progress: &Progress) -> io::Result<Option<io::Error>> {
    if to.starts_with(from) && from != to {
        return Err(io::Error::other("a folder cannot be moved into itself"));
    }
    // A rename would take the place of a file there without a word.
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "something of that name is there"));
    }
    match fs::rename(from, to) {
        Ok(()) => {
            if !progress.rename_only {
                progress.done.fetch_add(tree_size(to), Ordering::Relaxed);
            }
            Ok(None)
        }
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices && !progress.rename_only => {
            may_leave(from)?;
            let mut moved = Move::default();
            copy_whole(from, to, progress, Some(&mut moved))?;
            Ok(let_go(from, to, &moved, progress))
        }
        Err(e) => Err(e),
    }
}

/// What a name clash in a paste becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    Replace,
    KeepBoth,
    Skip,
}

/// A paste's plan: each source and where it goes, by the clash answer.
/// Pasting a copy into its own folder makes "name copy".
pub fn plan_paste(sources: &[PathBuf], dir: &Path, cut: bool, clash: Clash) -> Vec<(PathBuf, PathBuf)> {
    let mut out = Vec::new();
    let mut taken: Vec<PathBuf> = Vec::new();
    for s in sources {
        let Some(name) = s.file_name() else { continue };
        let same_folder = s.parent() == Some(dir);
        if same_folder && cut {
            continue;
        }
        let target = dir.join(name);
        let free = || free_place(dir, name, |p| p.symlink_metadata().is_ok() || taken.iter().any(|t| t == p));
        let to = if same_folder {
            dir.join(copy_name(&name.to_string_lossy(), dir))
        } else if taken.contains(&target) {
            // By another of this name in the same paste, whatever is answered
            // about those that were there.
            free()
        } else if target.symlink_metadata().is_ok() {
            match clash {
                Clash::Skip => continue,
                Clash::Replace => target,
                Clash::KeepBoth => free(),
            }
        } else {
            target
        };
        taken.push(to.clone());
        out.push((s.clone(), to));
    }
    out
}

/// The names in `dir` a paste of `sources` would clash with (a copy into
/// its own folder never does: it is named "copy").
pub fn clashes(sources: &[PathBuf], dir: &Path) -> Vec<String> {
    sources
        .iter()
        .filter(|s| s.parent() != Some(dir))
        .filter_map(|s| s.file_name())
        .filter(|n| dir.join(n).symlink_metadata().is_ok())
        .map(|n| n.to_string_lossy().into_owned())
        .collect()
}

/// A job's outcome, for undo: what was made or moved.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    /// Copies made (undo puts them in the Trash).
    Copied(Vec<PathBuf>),
    /// Items moved: (from, to) (undo moves them back).
    Moved(Vec<(PathBuf, PathBuf)>),
    /// Items put in the Trash: (where it was, where it is there).
    Trashed(Vec<(PathBuf, PathBuf)>),
    Renamed(PathBuf, PathBuf),
    NewFolder(PathBuf),
    /// Something new made from the menu (a file, a link, an archive): undo
    /// puts it in the Trash.
    Made(PathBuf),
    /// Folders an extract made (undo puts them in the Trash).
    Extracted(Vec<PathBuf>),
    /// A paste, and what it took the place of: (where that was, where it is
    /// in the Trash) (undo puts it back once its place is free again).
    Replaced(Box<Done>, Vec<(PathBuf, PathBuf)>),
}

impl Done {
    /// Nothing done: nothing to undo.
    pub fn nothing() -> Done {
        Done::Copied(Vec::new())
    }

    pub fn is_nothing(&self) -> bool {
        match self {
            Done::Copied(v) | Done::Extracted(v) => v.is_empty(),
            Done::Moved(v) => v.is_empty(),
            Done::Trashed(v) => v.is_empty(),
            Done::Replaced(done, old) => done.is_nothing() && old.is_empty(),
            Done::Renamed(..) | Done::NewFolder(_) | Done::Made(_) => false,
        }
    }
}

/// Why a paste cannot be done as planned, before anything is touched: a
/// target that is a source, or holds one, would take it along to the Trash,
/// and a folder cannot go into itself. By what the paths lead to: links and
/// mounts give one folder several.
fn refused(plan: &[(PathBuf, PathBuf)]) -> Option<String> {
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // The sources, and every folder they are in.
    let mut held = std::collections::HashSet::new();
    let mut seen = std::collections::HashSet::new();
    for (from, _) in plan {
        held.extend(id(from));
        let Some(dir) = from.parent().filter(|d| seen.insert(d.to_path_buf())) else { continue };
        for d in dir.canonicalize().iter().flat_map(|d| d.ancestors()) {
            held.extend(id(d));
        }
    }
    for (from, to) in plan {
        let there = id(to);
        if there.is_some() && there == id(from) {
            return Some(format!("“{}” is already there: it is the same one.", name(from)));
        }
        if there.is_some_and(|t| held.contains(&t)) {
            return Some(format!("“{}” cannot be replaced: it holds what is being pasted.", name(to)));
        }
        if to.parent().is_some_and(|d| within(d, from)) {
            return Some(format!("“{}” cannot go into itself.", name(from)));
        }
    }
    None
}

/// An item of a paste that failed, still to be done.
#[derive(Debug, Clone, PartialEq)]
pub struct Left {
    pub from: PathBuf,
    pub to: PathBuf,
    /// What is at `to` is replaced: that was the answer about what was there.
    over: bool,
    /// We put it there, on a drive that may not have all of it.
    ours: bool,
}

/// A paste's plan as it begins, before anything of it is there.
pub fn all_left(plan: Vec<(PathBuf, PathBuf)>) -> Vec<Left> {
    let over = |to: &Path| to.symlink_metadata().is_ok();
    plan.into_iter().map(|(from, to)| Left { over: over(&to), ours: false, from, to }).collect()
}

/// What is left of it once it failed, having `done` that much. What moved is
/// on its disk before it is gone where it was ([`Group`]); of what was
/// copied, a drive pulled out may lack some.
pub fn still_left(all: &[Left], done: &Done, progress: &Progress) -> Vec<Left> {
    let unsure = progress.unsure();
    let done = if let Done::Replaced(d, _) = done { d } else { done };
    let made = |to: &PathBuf| match done {
        Done::Copied(v) => Some(unsure.contains(to)).filter(|_| v.contains(to)),
        Done::Moved(v) => v.iter().any(|(_, at)| at == to).then_some(false),
        _ => None,
    };
    let left = all.iter().filter_map(|l| match made(&l.to) {
        Some(false) => None,
        Some(true) => Some(Left { ours: true, ..l.clone() }),
        None => Some(Left { ours: false, ..l.clone() }),
    });
    left.collect()
}

/// Those done anew: what is whole there already is left out, and what somebody
/// put there meanwhile is not replaced. (What is ours and not whole goes to
/// the Trash as anything replaced does: it may have been worked on since.)
pub fn done_anew(left: &[Left], progress: &Progress) -> io::Result<Vec<Left>> {
    let mut out: Vec<Left> = Vec::new();
    for l in left {
        let there = |p: &Path| p.symlink_metadata().is_ok();
        let mut l = l.clone();
        if l.ours && there(&l.to) {
            let file = |p: &Path| p.symlink_metadata().ok().filter(|m| m.is_file()).map(|m| m.len());
            if file(&l.from).is_some() && file(&l.from) == file(&l.to) && same_bytes(&l.from, &l.to, progress)? {
                continue;
            }
        } else if there(&l.to) && !l.over {
            let taken = |p: &Path| there(p) || out.iter().any(|o| o.to == p);
            let (dir, name) = (l.to.parent().unwrap_or(Path::new("/")), l.to.file_name().unwrap_or_default());
            l.to = free_place(dir, name, taken);
        }
        out.push(l);
    }
    Ok(out)
}

/// Runs a paste's plan: each copied or moved, a replaced target first put
/// in the Trash (so Replace can be undone too), and back if nothing took its
/// place. What moves to another disk goes in groups ([`Group`]). Stops at the
/// first error, once those on their way before it are in place.
pub fn run_paste(plan: &[(PathBuf, PathBuf)], cut: bool, progress: &Arc<Progress>) -> (Done, Option<String>) {
    if let Some(why) = refused(plan) {
        return (Done::nothing(), Some(why));
    }
    let total: u64 = plan.iter().map(|(s, _)| tree_size(s)).sum();
    progress.total.store(total.max(1), Ordering::Relaxed);
    let (mut copied, mut moved, mut replaced) = (Vec::new(), Vec::new(), Vec::new());
    let mut error = None;
    let mut group: Option<Group> = None;
    for (n, (from, to)) in plan.iter().enumerate() {
        progress.items_left.store((plan.len() - n - 1) as u32, Ordering::Relaxed);
        *progress.item.lock().unwrap_or_else(|e| e.into_inner()) =
            from.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut old = None;
        let mut at_once = None;
        if cut && to.symlink_metadata().is_err() {
            match move_item(from, to, &Progress::at_once()) {
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
                    // A large one is a group of its own.
                    let size = tree_size(from);
                    if let Some(g) = group.take_if(|g| g.full(size) || to.parent() != Some(&g.parts.dir)) {
                        error = g.finish(&mut moved, progress);
                        if error.is_some() {
                            break;
                        }
                    }
                    let held = may_leave(from).and_then(|()| {
                        if group.is_none() {
                            group = Some(Group::open(to.parent().unwrap_or(Path::new("/")))?);
                        }
                        group.as_mut().map_or(Ok(()), |g| g.hold(from, to, progress))
                    });
                    if let Err(e) = held {
                        error = Some(not_moved(from, &e));
                        break;
                    }
                    continue;
                }
                r => {
                    progress.done.fetch_add(tree_size(to), Ordering::Relaxed);
                    at_once = Some(r);
                }
            }
        } else if let Some(g) = group.take() {
            // What is replaced goes to the Trash with nothing else under way.
            error = g.finish(&mut moved, progress);
            if error.is_some() {
                break;
            }
        }
        if at_once.is_none() && to.symlink_metadata().is_ok() {
            let left = match trash_at_home(to, progress) {
                Ok((there, left)) => {
                    old = Some((to.clone(), there));
                    left
                }
                Err(e) => Some(e),
            };
            if let Some(e) = left {
                replaced.extend(old);
                error = Some(if e.kind() == io::ErrorKind::Interrupted {
                    "Stopped.".into()
                } else {
                    format!("“{}” could not be replaced: {e}", to.display())
                });
                break;
            }
        }
        let r = match at_once {
            Some(r) => r,
            None if cut => move_item(from, to, progress),
            None => copy_tree(from, to, progress).map(|()| None),
        };
        let failed = r.is_err();
        if !failed {
            progress.placed(to);
            if cut { moved.push((from.clone(), to.clone())) } else { copied.push(to.clone()) }
        }
        if let Ok(Some(e)) | Err(e) = r {
            let mut said = not_moved(from, &e);
            // Nothing took its place: back it goes, whatever was stopped.
            if failed && let Some((_, there)) = &old {
                match restore(there, &Progress::default()) {
                    Ok(_) => old = None,
                    Err(e) => said.push_str(&format!(" What it was to replace is still in the Trash: {e}")),
                }
            }
            error = Some(said);
        }
        replaced.extend(old);
        if error.is_some() {
            break;
        }
    }
    if let Some(g) = group
        && let Some(e) = g.finish(&mut moved, progress)
        && error.as_ref().is_none_or(|said| *said != e)
    {
        error = Some(error.map_or(e.clone(), |said| format!("{said} {e}")));
    }
    let done = if cut { Done::Moved(moved) } else { Done::Copied(copied) };
    (if replaced.is_empty() { done } else { Done::Replaced(Box::new(done), replaced) }, error)
}

/// Each of `items` undone, on its own: one that cannot be stays as it is and
/// the others still go. Returns those not come to (stopped, or for a worker:
/// [`Progress::rename_only`]), and why others could not be.
fn undo_each<T: Clone>(
    items: &[T],
    name: impl Fn(&T) -> &Path,
    progress: &Progress,
    mut one: impl FnMut(&T) -> io::Result<()>,
) -> (Vec<T>, Option<String>) {
    let (mut rest, mut stay) = (Vec::new(), Vec::new());
    for i in items {
        if progress.stops() {
            rest.push(i.clone());
            continue;
        }
        let Err(e) = one(i) else { continue };
        let name = name(i).file_name().unwrap_or_default().to_string_lossy();
        match e.kind() {
            io::ErrorKind::CrossesDevices | io::ErrorKind::Interrupted => rest.push(i.clone()),
            io::ErrorKind::AlreadyExists => stay.push(format!("there is another “{name}” in its old place")),
            _ => stay.push(format!("“{name}”: {e}")),
        }
    }
    let why = match stay.len() {
        0 => None,
        1 => Some(format!("{}.", stay[0])),
        n => Some(format!("{n} of {} stay as they are: {}.", items.len(), stay[0])),
    };
    (rest, why)
}

/// Undoes a job. Returns what of it is still to be undone (stopped, or for a
/// worker: [`Progress::rename_only`]), and why some of it could not be.
pub fn undo(d: &Done, progress: &Progress) -> (Done, Option<String>) {
    let away = |p: &PathBuf| trash(p, progress).and_then(|(_, left)| left.map_or(Ok(()), Err));
    match d {
        Done::Copied(made) | Done::Extracted(made) => {
            let (rest, why) = undo_each(made, |p| p, progress, away);
            (Done::Copied(rest), why)
        }
        Done::Made(p) => {
            let (rest, why) = undo_each(std::slice::from_ref(p), |p| p, progress, away);
            (Done::Copied(rest), why)
        }
        Done::Moved(moves) => {
            // The last moved first, and what is left in the order it was in.
            let back: Vec<_> = moves.iter().rev().cloned().collect();
            let (mut rest, why) = undo_each(
                &back,
                |(from, _)| from,
                progress,
                |(from, to)| {
                    if !progress.rename_only {
                        progress.total.fetch_add(tree_size(to), Ordering::Relaxed);
                    }
                    move_item(to, from, progress)?.map_or(Ok(()), Err)
                },
            );
            rest.reverse();
            (Done::Moved(rest), why)
        }
        Done::Trashed(items) => {
            let (rest, why) =
                undo_each(items, |(from, _)| from, progress, |(_, there)| restore(there, progress).map(|_| ()));
            (Done::Trashed(rest), why)
        }
        Done::Replaced(done, old) => {
            let (rest, why) = undo(done, progress);
            if !rest.is_nothing() {
                return (Done::Replaced(Box::new(rest), old.clone()), why);
            }
            // Where what replaced it could not be taken away, it stays in the Trash.
            let free: Vec<_> = old.iter().filter(|(place, _)| place.symlink_metadata().is_err()).cloned().collect();
            let (rest, not_back) = undo(&Done::Trashed(free), progress);
            (rest, why.or(not_back))
        }
        Done::Renamed(from, to) => {
            let why = if from.symlink_metadata().is_ok() {
                Some(format!("“{}” is there again.", from.display()))
            } else {
                fs::rename(to, from).err().map(|e| e.to_string())
            };
            (Done::nothing(), why)
        }
        Done::NewFolder(p) => {
            (Done::nothing(), fs::remove_dir(p).err().map(|_| "The new folder is not empty any more.".to_string()))
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-ops-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn what_a_pulled_drive_has() {
        let v = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(cut_words("reel", &[], 0), "“reel” was not finished.");
        assert_eq!(
            cut_words("c", &v(&["b"]), 1),
            "“c” was not finished. The drive may not have all of “b”. The item before is whole."
        );
        assert_eq!(
            cut_words("", &v(&["a", "b", "c"]), 7),
            "The drive may not have all of “a” and 2 more. The 7 items before are whole."
        );
    }

    #[test]
    fn names_do_not_clash() {
        let taken = ["a.txt", "a 2.txt", "b", ".rc"];
        let t = |n: &str| taken.contains(&n);
        assert_eq!(free_name("c.txt", t), "c.txt");
        assert_eq!(free_name("a.txt", t), "a 3.txt");
        assert_eq!(free_name("b", t), "b 2");
        assert_eq!(free_name(".rc", t), ".rc 2", "a dot file's name is its stem");
        assert_eq!(unescape(&escape(Path::new("/home/u/a b%#é.txt"))), PathBuf::from("/home/u/a b%#é.txt"));
        assert_eq!(escape(Path::new("/x/a b")), "/x/a%20b");
    }

    #[test]
    fn a_tree_copies_moves_and_stops() {
        let d = tmp("copy");
        let src = d.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("one.txt"), "hello").unwrap();
        fs::write(src.join("sub/two.txt"), "world!").unwrap();
        std::os::unix::fs::symlink("one.txt", src.join("link")).unwrap();
        let p = Progress::default();
        copy_tree(&src, &d.join("copy"), &p).unwrap();
        assert_eq!(fs::read_to_string(d.join("copy/sub/two.txt")).unwrap(), "world!");
        assert_eq!(fs::read_link(d.join("copy/link")).unwrap(), PathBuf::from("one.txt"), "a link stays a link");
        assert_eq!(p.done.load(Ordering::Relaxed), 11);
        assert!(copy_tree(&src, &src.join("sub/inside"), &p).is_err(), "not into itself");
        move_item(&d.join("copy"), &d.join("moved"), &p).unwrap();
        assert!(d.join("moved/one.txt").exists() && !d.join("copy").exists());
        let stop = Progress::default();
        stop.stop.store(true, Ordering::Relaxed);
        assert!(copy_tree(&src, &d.join("never"), &stop).is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn undoing_a_move_never_takes_a_newer_files_place() {
        let d = tmp("undo-move");
        let (a, b) = (d.join("a"), d.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(b.join("one.txt"), "old").unwrap();
        fs::write(b.join("two.txt"), "two").unwrap();
        // One of that name was made in the old place since.
        fs::write(a.join("one.txt"), "new").unwrap();
        let moved = Done::Moved(vec![(a.join("one.txt"), b.join("one.txt")), (a.join("two.txt"), b.join("two.txt"))]);
        let why = undone(&moved).unwrap();
        assert!(why.contains("one.txt"), "{why}");
        assert_eq!(fs::read_to_string(a.join("one.txt")).unwrap(), "new");
        assert_eq!(fs::read_to_string(b.join("one.txt")).unwrap(), "old", "and the old one is where it was");
        assert_eq!(fs::read_to_string(a.join("two.txt")).unwrap(), "two", "the other went back");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_paste_plans_clashes_and_copies_in_place() {
        let d = tmp("paste");
        let (a, b) = (d.join("a"), d.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("x.txt"), "1").unwrap();
        fs::write(b.join("x.txt"), "2").unwrap();
        let src = vec![a.join("x.txt")];
        assert_eq!(clashes(&src, &b), vec!["x.txt"]);
        assert_eq!(plan_paste(&src, &b, false, Clash::KeepBoth), vec![(a.join("x.txt"), b.join("x 2.txt"))]);
        assert!(plan_paste(&src, &b, false, Clash::Skip).is_empty());
        assert_eq!(
            plan_paste(&src, &a, false, Clash::Skip),
            vec![(a.join("x.txt"), a.join("x copy.txt"))],
            "a copy in its own folder"
        );
        assert!(plan_paste(&src, &a, true, Clash::Skip).is_empty(), "a cut pasted where it is: nothing");
        let progress = Arc::new(Progress::default());
        let (done, err) = run_paste(&plan_paste(&src, &b, false, Clash::KeepBoth), false, &progress);
        assert_eq!(err, None);
        assert_eq!(done, Done::Copied(vec![b.join("x 2.txt")]));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_trash_takes_gives_back_and_undoes() {
        let d = tmp("trash");
        let data = d.join("data");
        let _own = own_trash(&d);
        let f = d.join("doc.txt");
        fs::write(&f, "keep me").unwrap();
        let name = throw(&f).unwrap();
        assert!(!f.exists());
        let t = trashed();
        assert_eq!(t.len(), 1);
        assert_eq!((data.join("Trash/files").join(&t[0].name), t[0].from.as_path()), (name.clone(), f.as_path()));
        assert!(
            fs::read_to_string(data.join("Trash/info").join(format!("{}.trashinfo", t[0].name)))
                .unwrap()
                .starts_with("[Trash Info]\nPath=/")
        );
        // A second file of the same name gets its own name in the Trash.
        fs::write(&f, "second").unwrap();
        let name2 = throw(&f).unwrap();
        assert_ne!(name, name2);
        assert_eq!(back(&name).unwrap(), f);
        assert_eq!(fs::read_to_string(&f).unwrap(), "keep me");
        // Undo of a trashing restores; of a rename renames back.
        assert_eq!(undone(&Done::Trashed(vec![(f.clone(), name2.clone())])), None);
        assert!(d.join("doc 2.txt").exists(), "back beside the first, under a free name");
        fs::rename(&f, d.join("renamed.txt")).unwrap();
        assert_eq!(undone(&Done::Renamed(f.clone(), d.join("renamed.txt"))), None);
        assert!(f.exists());
        assert_eq!(emptied(), None);
        assert!(trashed().is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    /// A Trash of the test's own, one test at a time: the setting is the
    /// process's. Never unset, so no test can reach the person's Trash.
    pub(crate) fn own_trash(d: &Path) -> std::sync::MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        let held = ONE.lock().unwrap_or_else(|e| e.into_inner());
        PLUGGED.lock().unwrap_or_else(|e| e.into_inner()).clear();
        // SAFETY: the tests' only write to the environment, made under the lock.
        unsafe { std::env::set_var("XDG_DATA_HOME", d.join("data")) };
        held
    }

    /// A folder on another file system than the temporary one, where the
    /// machine has one to offer (the build's own, else shared memory).
    pub(crate) fn other_disk(tag: &str) -> Option<PathBuf> {
        use std::os::unix::fs::MetadataExt;
        let here = std::env::temp_dir().metadata().ok()?.dev();
        let build = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target-check");
        let at = [build, "/dev/shm".into()].into_iter().find(|p| p.metadata().is_ok_and(|m| m.dev() != here));
        let Some(at) = at else {
            eprintln!("one file system only; skipped");
            return None;
        };
        let d = at.join(format!("vergence-ops-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Some(d)
    }

    fn mode_if_there(p: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o644));
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d)
            .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    fn mode(p: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// A folder whose copy fails partway: one file in it cannot be read.
    /// False for root, who reads it all the same.
    fn half_readable(p: &Path) -> bool {
        fs::create_dir_all(p.join("sub")).unwrap();
        for n in ["1", "2", "sub/3"] {
            fs::write(p.join(n), n).unwrap();
        }
        fs::write(p.join("sub/shut"), "shut").unwrap();
        mode(&p.join("sub/shut"), 0o000);
        fs::File::open(p.join("sub/shut")).is_err()
    }

    /// Two folders in `p`, a large file and a small one ("note") in each, and
    /// a thread that does `act` to the folder copied first once the second is
    /// on its way. Gives that folder.
    fn meanwhile(
        p: &Path,
        progress: &Arc<Progress>,
        act: impl FnOnce(&Path) + Send + 'static,
    ) -> std::thread::JoinHandle<PathBuf> {
        for n in ["a", "b"] {
            fs::create_dir_all(p.join(n)).unwrap();
            fs::write(p.join(n).join("note"), "old").unwrap();
            fs::write(p.join(n).join(format!("big-{n}")), vec![7u8; 96 << 20]).unwrap();
        }
        let (p, progress) = (p.to_path_buf(), progress.clone());
        std::thread::spawn(move || {
            let (began, mut first) = (std::time::Instant::now(), None);
            while began.elapsed() < std::time::Duration::from_secs(60) {
                let now = progress.now.lock().unwrap().clone();
                if let Some(n) = now.strip_prefix("big-") {
                    let first = first.get_or_insert_with(|| n.to_string());
                    if *first != n {
                        let dir = p.join(&*first);
                        act(&dir);
                        return dir;
                    }
                }
                std::thread::yield_now();
            }
            panic!("the copy was over before anything could be done to it");
        })
    }

    #[test]
    fn a_failed_copy_or_move_to_another_disk_leaves_nothing_there() {
        let (d, Some(o)) = (tmp("half"), other_disk("half")) else { return };
        let src = d.join("src");
        if half_readable(&src) {
            for cut in [true, false] {
                let (done, error) = run_paste(&[(src.clone(), o.join("src"))], cut, &Arc::default());
                assert!(error.is_some_and(|e| e.contains("src")), "it is said");
                assert_eq!(names(&o), [] as [&str; 0], "cut: {cut}");
                assert!(matches!(done, Done::Moved(v) if v.is_empty()) || !cut);
                assert_eq!((names(&src).len(), names(&src.join("sub")).len()), (3, 2), "the original is whole");
            }
        }
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn a_file_put_there_during_a_move_is_not_deleted_uncopied() {
        let (d, Some(o)) = (tmp("late"), other_disk("late")) else { return };
        let (src, to, p) = (d.join("src"), o.join("src"), Arc::new(Progress::default()));
        let late = meanwhile(&src, &p, |dir| fs::write(dir.join("late"), "late").unwrap());
        let _ = move_item(&src, &to, &p);
        let late = late.join().unwrap().join("late");
        assert_eq!(fs::read_to_string(&late).unwrap_or_default(), "late");
        assert_eq!(names(&src).len(), 1, "what was copied is gone from the old place");
        assert!(to.join("a/big-a").exists() && to.join("b/big-b").exists());
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn a_copy_has_its_name_only_once_it_is_whole() {
        let d = tmp("whole");
        let (from, to) = (d.join("film"), d.join("copy"));
        fs::write(&from, vec![7u8; 96 << 20]).unwrap();
        let p = Arc::new(Progress::default());
        let (f, t, q) = (from.clone(), to.clone(), p.clone());
        let copying = std::thread::spawn(move || copy_tree(&f, &t, &q));
        while !copying.is_finished() {
            let named = to.exists();
            assert!(!named || p.done.load(Ordering::Relaxed) == 96 << 20, "a cut-off copy under the real name");
        }
        copying.join().unwrap().unwrap();
        assert_eq!(names(&d), ["copy", "film"]);
        fs::remove_dir_all(&d).unwrap();
    }

    fn throw(p: &Path) -> io::Result<PathBuf> {
        trash(p, &Progress::default()).map(|(there, _)| there)
    }
    fn back(there: &Path) -> io::Result<PathBuf> {
        restore(there, &Progress::default())
    }
    fn undone(d: &Done) -> Option<String> {
        undo(d, &Progress::default()).1
    }

    #[test]
    fn trashing_from_another_disk_keeps_the_whole_of_it_somewhere() {
        let (d, Some(o)) = (tmp("far"), other_disk("far")) else { return };
        let _own = own_trash(&d);
        let trash_of = |n: &str| names(&d.join("data/Trash").join(n));
        // The copy fails: nothing of it stays in the Trash.
        let half = o.join("half");
        if half_readable(&half) {
            assert!(throw(&half).is_err());
            assert_eq!((trash_of("files").len(), trash_of("info").len()), (0, 0));
            assert_eq!(names(&half.join("sub")).len(), 2);
        }
        // A read-only folder in it: trashed like any other, and put back.
        let src = o.join("src");
        fs::create_dir_all(src.join("ro")).unwrap();
        fs::write(src.join("ro/one"), "one").unwrap();
        fs::write(src.join("two"), "two").unwrap();
        mode(&src.join("ro"), 0o555);
        let _ = throw(&src);
        assert_eq!(trashed().len(), 1, "what is in the Trash can be put back");
        let home = back(&d.join("data/Trash/files").join(&trashed()[0].name)).unwrap();
        assert_eq!(fs::read_to_string(home.join("ro/one")).unwrap(), "one");
        assert_eq!(fs::read_to_string(home.join("two")).unwrap(), "two");
        mode(&home.join("ro"), 0o755);
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn replace_never_trashes_what_is_to_take_the_place() {
        let d = tmp("inside");
        let _own = own_trash(&d);
        let p = d.join("p");
        fs::create_dir_all(p.join("foo/foo")).unwrap();
        fs::write(p.join("foo/foo/deep.txt"), "deep").unwrap();
        std::os::unix::fs::symlink(&p, d.join("link")).unwrap();
        fs::write(p.join("one.txt"), "one").unwrap();
        fs::create_dir_all(d.join("q/foo")).unwrap();
        for cut in [true, false] {
            for plan in [
                vec![(p.join("foo/foo"), p.join("foo"))],
                vec![(d.join("link/one.txt"), p.join("one.txt"))],
                vec![(p.join("foo"), d.join("link/foo"))],
                // The first takes the place of what holds the second.
                vec![(d.join("q/foo"), p.join("foo")), (p.join("foo/foo/deep.txt"), p.join("deep.txt"))],
            ] {
                let (_, error) = run_paste(&plan, cut, &Arc::default());
                assert!(error.is_some(), "{plan:?}");
                assert_eq!(fs::read_to_string(p.join("foo/foo/deep.txt")).unwrap_or_default(), "deep", "{plan:?}");
                assert_eq!(fs::read_to_string(p.join("one.txt")).unwrap_or_default(), "one");
                assert!(d.join("q/foo").exists() && trashed().is_empty());
            }
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_paste_tried_again_does_what_is_left_and_no_more() {
        let d = tmp("tried-again");
        let (a, b) = (d.join("a"), d.join("b"));
        for dir in [&a, &b] {
            fs::create_dir_all(dir).unwrap();
        }
        for n in ["1", "2", "3", "4", "5"] {
            fs::write(a.join(n), format!("new {n}")).unwrap();
        }
        fs::write(b.join("5"), "old").unwrap();
        let from: Vec<PathBuf> = ["1", "2", "3", "4", "5"].iter().map(|n| a.join(n)).collect();
        let all = all_left(plan_paste(&from, &b, false, Clash::Replace));
        // The drive was pulled out at 4: it has 1, and may lack some of 2 and 3.
        let p = Progress::default();
        p.placed(&b.join("1"));
        p.all_written();
        p.placed(&b.join("2"));
        p.placed(&b.join("3"));
        let left = still_left(&all, &Done::Copied(vec![b.join("1"), b.join("2"), b.join("3")]), &p);
        assert_eq!(left.iter().map(|l| l.from.clone()).collect::<Vec<_>>(), from[1..]);
        // Back in, 2 is whole and 3 is not; somebody put a 4 there.
        fs::write(b.join("2"), "new 2").unwrap();
        fs::write(b.join("3"), "new").unwrap();
        fs::write(b.join("4"), "theirs").unwrap();
        let anew = done_anew(&left, &p).unwrap();
        let to: Vec<PathBuf> = anew.iter().map(|l| l.to.clone()).collect();
        assert_eq!(to, [b.join("3"), b.join("4 2"), b.join("5")]);
        // What moved is where it was to go before it is gone where it was.
        let moved = Done::Moved(vec![(a.join("2"), b.join("2"))]);
        assert_eq!(still_left(&all, &moved, &p).len(), 4);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn what_was_replaced_comes_back_when_the_paste_fails_and_with_undo() {
        let d = tmp("replaced");
        let _own = own_trash(&d);
        let (a, b) = (d.join("a"), d.join("b"));
        fs::create_dir_all(&b).unwrap();
        if half_readable(&a.join("x")) {
            fs::write(b.join("x"), "old").unwrap();
            let (_, error) = run_paste(&[(a.join("x"), b.join("x"))], false, &Arc::default());
            assert!(error.is_some());
            assert_eq!(fs::read_to_string(b.join("x")).unwrap_or_default(), "old", "put back");
            assert!(trashed().is_empty());
        }
        for cut in [false, true] {
            fs::write(a.join("y"), "new").unwrap();
            fs::write(b.join("y"), "old").unwrap();
            let (done, error) = run_paste(&[(a.join("y"), b.join("y"))], cut, &Arc::default());
            assert_eq!((error, fs::read_to_string(b.join("y")).unwrap().as_str()), (None, "new"));
            assert_eq!(undone(&done), None);
            assert_eq!(fs::read_to_string(b.join("y")).unwrap_or_default(), "old");
            assert_eq!(fs::read_to_string(a.join("y")).unwrap(), "new");
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_is_thrown_away_on_a_drive_stays_on_it() {
        let d = tmp("stick");
        let _own = own_trash(&d);
        let (stick, other) = (d.join("STICK"), d.join("OTHER"));
        fs::create_dir_all(stick.join("trip")).unwrap();
        fs::create_dir_all(&other).unwrap();
        *PLUGGED.lock().unwrap() = vec![stick.clone(), other.clone()];
        let (photo, near) = (stick.join("trip/a b.jpg"), d.join("near.txt"));
        fs::write(&photo, "photo").unwrap();
        fs::write(&near, "near").unwrap();
        // By a link to the drive too.
        std::os::unix::fs::symlink(&stick, d.join("link")).unwrap();
        let there = throw(&d.join("link/trip/a b.jpg")).unwrap();
        let trash = drive_trash::place(&stick);
        assert_eq!(there, trash.join("files/a b.jpg"));
        let info = fs::read_to_string(trash.join("info/a b.jpg.trashinfo")).unwrap();
        assert!(info.starts_with("[Trash Info]\nPath=trip/a%20b.jpg\n"), "from the drive's top: {info}");
        assert_eq!(trashed_in(&trash)[0].from, photo);
        // A pipe where a record should be is not waited on.
        let pipe = trash.join("info/pipe.trashinfo");
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        assert_eq!(trashed_in(&trash).len(), 1);
        fs::remove_file(&pipe).unwrap();
        let home = throw(&near).unwrap();
        assert!(home.starts_with(trash_dir().unwrap()));
        assert_eq!((trash_count(), trash_full()), ((2, vec![("STICK".into(), 1)]), true));
        assert_eq!(drive_holds(&stick, Duration::from_secs(60)), Some((1, Some(5))));
        assert_eq!(drive_holds(&other, Duration::ZERO), None);
        assert!(in_a_trash(&there) && in_a_trash(&trash) && in_a_trash(&home) && !in_a_trash(&photo));
        // Undone, its folder gone meanwhile; thrown away again, then for good.
        fs::remove_dir(stick.join("trip")).unwrap();
        assert_eq!(undone(&Done::Trashed(vec![(photo.clone(), there.clone())])), None);
        assert_eq!(fs::read_to_string(&photo).unwrap(), "photo");
        delete_forever(&throw(&photo).unwrap()).unwrap();
        assert!(names(&trash.join("info")).is_empty());
        // What is replaced goes home, to leave the drive its room.
        fs::write(&photo, "old").unwrap();
        fs::write(d.join("a b.jpg"), "new").unwrap();
        let plan = [(d.join("a b.jpg"), photo.clone())];
        let (done, why) = run_paste(&plan, false, &Arc::new(Progress::default()));
        assert_eq!((why, names(&trash.join("files")).len()), (None, 0));
        assert_eq!(undone(&done), None);
        assert_eq!(fs::read_to_string(&photo).unwrap(), "old");
        // One drive's emptied, the rest stays; then all.
        fs::write(other.join("x"), "x").unwrap();
        throw(&photo).unwrap();
        throw(&other.join("x")).unwrap();
        assert_eq!(empty_drive(&stick, &Progress::default()), None);
        assert_eq!(names(&stick), ["trip"], "and nothing of the trash is left there");
        assert_eq!(trash_count().1, [("OTHER".to_string(), 1)]);
        assert_eq!(emptied(), None);
        assert_eq!((trash_count().0, names(&other).len()), (0, 0));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_drives_notes_lead_nowhere_else() {
        let d = tmp("notes");
        let _own = own_trash(&d);
        let (stick, home) = (d.join("STICK"), d.join("home"));
        fs::create_dir_all(&stick).unwrap();
        fs::create_dir_all(&home).unwrap();
        *PLUGGED.lock().unwrap() = vec![stick.clone()];
        let trash = drive_trash::make(&stick).unwrap();
        std::os::unix::fs::symlink(&home, stick.join("link")).unwrap();
        for (name, path) in
            [("a", format!("{}/a", home.display())), ("b", "../home/b".into()), ("c", "link/new/c".into())]
        {
            fs::write(trash.join("files").join(name), name).unwrap();
            let text = format!("[Trash Info]\nPath={path}\nDeletionDate=2026-01-01T10:00:00\n");
            fs::write(trash.join(format!("info/{name}.trashinfo")), text).unwrap();
        }
        assert_eq!(back(&trash.join("files/a")).unwrap(), stick.join("a"));
        assert_eq!(back(&trash.join("files/b")).unwrap(), stick.join("b"));
        assert!(back(&trash.join("files/c")).is_err());
        assert!(names(&home).is_empty() && trash.join("files/c").exists());
        assert!(back(&stick.join("a")).is_err(), "no item of a trash");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_drive_that_takes_no_trash_says_so() {
        let d = tmp("no-trash");
        let _own = own_trash(&d);
        let stick = d.join("STICK");
        fs::create_dir_all(&stick).unwrap();
        *PLUGGED.lock().unwrap() = vec![stick.clone()];
        fs::write(stick.join("x"), "x").unwrap();
        fs::write(drive_trash::place(&stick), "a file in its place").unwrap();
        let e = throw(&stick.join("x")).unwrap_err();
        assert_eq!(no_trash(&e).map(|n| (n.drive.as_str(), n.full)), Some(("STICK", false)));
        assert_eq!(names(&stick).len(), 2, "left as it was");
        let e = |kind: io::ErrorKind| drive_refuses(&stick, kind.into());
        assert!(no_trash(&e(io::ErrorKind::StorageFull)).is_some_and(|n| n.full));
        assert!(no_trash(&e(io::ErrorKind::ReadOnlyFilesystem)).is_none(), "nothing is deleted there either");
        fs::remove_dir_all(&d).unwrap();
    }

    fn emptied() -> Option<String> {
        empty_trash(&Progress::default())
    }

    #[test]
    fn emptying_the_trash_takes_read_only_folders_too() {
        let d = tmp("empty");
        let _own = own_trash(&d);
        for n in ["a", "b", "c"] {
            fs::create_dir_all(d.join(n).join("mod/deep")).unwrap();
            fs::write(d.join(n).join("mod/deep/file"), n).unwrap();
            mode(&d.join(n).join("mod/deep"), 0o555);
            mode(&d.join(n).join("mod"), 0o555);
            throw(&d.join(n)).unwrap();
        }
        assert_eq!(emptied(), None);
        assert_eq!((names(&d.join("data/Trash/files")).len(), trashed().len()), (0, 0));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_longest_names_go_to_the_trash_and_come_back() {
        let d = tmp("long");
        let _own = own_trash(&d);
        // 255 bytes, the most a name can have; 254 of three-byte letters.
        let long =
            [format!("{}.txt", "a".repeat(251)), format!("{}.md", "山".repeat(83)), format!("x.{}", "b".repeat(253))];
        for n in &long {
            let f = d.join(n);
            for what in ["first", "second"] {
                fs::write(&f, what).unwrap();
                throw(&f).unwrap();
            }
            for _ in 0..2 {
                let there = d.join("data/Trash/files").join(&trashed()[0].name);
                assert_eq!(back(&there).unwrap(), f);
                fs::remove_file(&f).unwrap();
            }
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_launcher_from_another_disk_is_not_runnable_until_allowed() {
        use std::os::unix::fs::PermissionsExt;
        let (d, Some(o)) = (tmp("launch"), other_disk("launch")) else { return };
        let bits = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
        let src = o.join("stick");
        fs::create_dir_all(&src).unwrap();
        for n in ["a.desktop", "b.DeskTop", ".desktop", "tool.sh"] {
            fs::write(src.join(n), n).unwrap();
            mode(&src.join(n), 0o755);
        }
        let p = Progress::default();
        // A copy to another disk, alone or in its folder.
        copy_tree(&src, &d.join("copy"), &p).unwrap();
        copy_tree(&src.join("a.desktop"), &d.join("a 2.desktop"), &p).unwrap();
        for n in ["copy/a.desktop", "copy/b.DeskTop", "copy/.desktop", "a 2.desktop"] {
            assert_eq!(bits(&d.join(n)), 0o644, "{n}");
        }
        assert_eq!(bits(&d.join("copy/tool.sh")), 0o755, "a program stays one");
        // On one disk the person's own answer goes with it.
        copy_tree(&src.join("a.desktop"), &o.join("mine.desktop"), &p).unwrap();
        assert_eq!(bits(&o.join("mine.desktop")), 0o755);
        // Moved from there it asks as well, and the try at the start of a
        // move leaves nothing.
        move_item(&src, &d.join("moved"), &p).unwrap();
        assert_eq!((bits(&d.join("moved/a.desktop")), bits(&d.join("moved/tool.sh"))), (0o644, 0o755));
        assert_eq!(names(&o), ["mine.desktop"]);
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn a_file_saved_again_during_a_move_is_not_deleted_with_the_old_one() {
        let act: [fn(&Path); 3] = [
            |dir| fs::write(dir.join("note"), "new").unwrap(),
            |dir| {
                fs::write(dir.join(".note.tmp"), "new").unwrap();
                fs::rename(dir.join(".note.tmp"), dir.join("note")).unwrap();
            },
            // By a program that puts the old time back.
            |dir| {
                let f = fs::OpenOptions::new().write(true).open(dir.join("note")).unwrap();
                let t = f.metadata().unwrap().modified().unwrap();
                (&f).write_all(b"new").unwrap();
                f.set_modified(t).unwrap();
            },
        ];
        for (i, act) in act.into_iter().enumerate() {
            let (d, Some(o)) = (tmp("again"), other_disk("again")) else { return };
            let (src, to, p) = (d.join("src"), o.join("src"), Arc::new(Progress::default()));
            let first = meanwhile(&src, &p, act);
            let left = move_item(&src, &to, &p).unwrap();
            let first = first.join().unwrap();
            assert_eq!(fs::read_to_string(first.join("note")).unwrap_or_default(), "new", "way {i}");
            assert!(left.is_some_and(|e| e.to_string().contains("note")), "and it is named");
            assert_eq!((names(&src).len(), names(&first)), (1, vec!["note".to_string()]), "the rest went");
            fs::remove_dir_all(&d).unwrap();
            fs::remove_dir_all(&o).unwrap();
        }
    }

    #[test]
    fn a_file_of_two_names_is_moved_whole() {
        let (d, Some(o)) = (tmp("names"), other_disk("names")) else { return };
        let src = d.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("one"), "same").unwrap();
        fs::hard_link(src.join("one"), src.join("two")).unwrap();
        assert!(move_item(&src, &o.join("src"), &Progress::default()).unwrap().is_none());
        assert_eq!((names(&o.join("src")).len(), src.exists()), (2, false));
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn a_folder_that_can_be_written_but_not_listed_takes_a_move() {
        let (d, Some(o)) = (tmp("blind"), other_disk("blind")) else { return };
        let (drop, src) = (o.join("drop"), d.join("src"));
        fs::create_dir_all(&drop).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("one"), "one").unwrap();
        mode(&drop, 0o333);
        let left = move_item(&src, &drop.join("src"), &Progress::default());
        mode(&drop, 0o755);
        assert!(left.unwrap().is_none());
        assert_eq!((names(&drop), src.exists()), (vec!["src".to_string()], false));
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn any_name_comes_back_from_the_trash_and_goes_where_it_is_pasted() {
        use std::os::unix::ffi::OsStringExt;
        let d = tmp("anyname");
        let _own = own_trash(&d);
        let (a, b) = (d.join("a"), d.join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let long = format!("{}.txt", "山".repeat(83));
        for n in [vec![0xff; 250], b"caf\xe9.txt".to_vec(), long.into_bytes(), vec![b'a'; 255]] {
            let f = a.join(std::ffi::OsString::from_vec(n));
            fs::write(&f, "first").unwrap();
            let name = throw(&f).unwrap();
            assert_eq!(back(&name).unwrap(), f, "its own name, byte for byte");
            // Its place taken: beside it, under a name that fits.
            let name = throw(&f).unwrap();
            fs::write(&f, "second").unwrap();
            let beside = back(&name).unwrap();
            assert_ne!(beside, f);
            assert!(beside.file_name().unwrap().len() <= 255 && beside.to_string_lossy().contains(" 2"));
            assert_eq!(fs::read_to_string(&beside).unwrap(), "first");
            // Pasted: its own name again, one that fits, and a copy beside it.
            let one = std::slice::from_ref(&f);
            for (dir, clash) in [(&b, Clash::KeepBoth), (&b, Clash::KeepBoth), (&a, Clash::KeepBoth)] {
                let plan = plan_paste(one, dir, false, clash);
                assert_eq!(run_paste(&plan, false, &Arc::default()).1, None);
            }
            assert_eq!(fs::read_to_string(b.join(f.file_name().unwrap())).unwrap(), "second");
            assert_eq!((names(&a).len(), names(&b).len()), (3, 2));
            for dir in [&a, &b] {
                fs::remove_dir_all(dir).unwrap();
                fs::create_dir_all(dir).unwrap();
            }
        }
        assert_eq!(free_name("a.txt", |n| n == "a.txt").as_bytes(), b"a 2.txt");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn two_of_one_name_in_one_paste_are_both_kept() {
        let d = tmp("twice");
        let _own = own_trash(&d);
        for n in ["a", "b", "c"] {
            fs::create_dir_all(d.join(n)).unwrap();
            fs::write(d.join(n).join("x.txt"), n).unwrap();
        }
        let two = [d.join("a/x.txt"), d.join("b/x.txt")];
        let plan = plan_paste(&two, &d.join("c"), false, Clash::Replace);
        assert_eq!(run_paste(&plan, false, &Arc::default()).1, None);
        let got = |n: &str| fs::read_to_string(d.join("c").join(n)).unwrap_or_default();
        assert_eq!((got("x.txt").as_str(), got("x 2.txt").as_str()), ("a", "b"));
        assert_eq!(trashed().len(), 1, "only what was there before");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_a_killed_copy_left_is_cleared_and_what_is_in_use_is_not() {
        let d = tmp("parts");
        let _own = own_trash(&d);
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let here = machine().unwrap();
        // The lock of a killed job, and what it had made.
        let dead = format!("{PART}{here}-{}-0-5", ended.id());
        // Of a program that runs (this one's parent, and one of another user),
        // of this program, of another machine, one whose lock is gone and so
        // not known to be left over, and no part at all. And one held, though
        // its pid is no one's here (a container's, of the same machine id).
        let kept = [
            format!("{PART}{here}-{}-0-5", std::os::unix::process::parent_id()),
            format!("{PART}{here}-1-0-5"),
            format!("{PART}{here}-{}-999-5", std::process::id()),
            format!("{PART}0123456789abcdef-{}-0-5", ended.id()),
            format!("{PART}{here}-{}-7-5-0", ended.id()),
            format!("{PART}mine"),
            format!("{PART}{here}-{}-8-5", ended.id()),
            format!("{PART}{here}-{}-8-5-0", ended.id()),
            format!("{PART}{here}-{}-4-5", ended.id()),
        ];
        let fill = |dir: &Path| {
            fs::write(dir.join(&dead), "").unwrap();
            fs::create_dir_all(dir.join(format!("{dead}-0/sub"))).unwrap();
            fs::write(dir.join(format!("{dead}-0/sub/x")), "x").unwrap();
            fs::write(dir.join(format!("{dead}-12")), "x").unwrap();
            // Of one killed while it tried whether something may leave: gone
            // if empty; with anything in it, it is not that.
            fs::create_dir(dir.join(format!("{PART}{here}-{}-3-5", ended.id()))).unwrap();
            fs::create_dir_all(dir.join(&kept[8]).join("full")).unwrap();
            kept[..8].iter().for_each(|n| fs::write(dir.join(n), "x").unwrap());
            let held = fs::File::open(dir.join(&kept[6])).unwrap();
            assert!(lock(&held).unwrap());
            held
        };
        let to = d.join("to");
        fs::create_dir_all(&to).unwrap();
        let _held = fill(&to);
        fs::write(d.join("a.txt"), "a").unwrap();
        let plan = [(d.join("a.txt"), to.join("a.txt"))];
        assert_eq!(run_paste(&plan, false, &Arc::default()).1, None);
        let mut want: Vec<String> = kept.to_vec();
        want.push("a.txt".into());
        want.sort();
        assert_eq!(names(&to), want);

        // In the Trash: not counted, cleared with it, and no word of those in
        // use. One thrown there by hand is an item as any other.
        throw(&d.join("a.txt")).unwrap();
        throw(&to.join(&kept[3])).unwrap();
        let files = trash_dir().unwrap().join("files");
        fs::remove_file(files.join("a.txt")).unwrap();
        fs::write(files.join("a.txt"), "a").unwrap();
        fs::write(files.join(&dead), "").unwrap();
        fs::create_dir_all(files.join(format!("{dead}-0"))).unwrap();
        fs::write(files.join(&kept[0]), "x").unwrap();
        assert_eq!((trash_count().0, trash_full()), (2, true));
        assert_eq!(empty_trash(&Progress::default()), None);
        assert_eq!(names(&files), [kept[0].clone()]);
        assert_eq!((trash_count().0, trash_full()), (0, false), "a part is no item");
        fs::remove_dir_all(&d).unwrap();
    }

    /// `n` small files ("0", "1"...) in `p` and a large one, the plan that
    /// moves them to `to` with the large one last, and a thread that does
    /// `act` once that one is on its way.
    fn loose(
        n: usize,
        p: &Path,
        to: &Path,
        progress: &Arc<Progress>,
        act: impl FnOnce() + Send + 'static,
    ) -> (Vec<(PathBuf, PathBuf)>, std::thread::JoinHandle<()>) {
        fs::create_dir_all(p).unwrap();
        fs::create_dir_all(to).unwrap();
        (0..n).for_each(|i| fs::write(p.join(i.to_string()), i.to_string()).unwrap());
        fs::write(p.join("large"), vec![7u8; 96 << 20]).unwrap();
        let names = (0..n).map(|i| i.to_string()).chain(["large".to_string()]);
        let plan = names.map(|n| (p.join(&n), to.join(&n))).collect();
        let progress = progress.clone();
        let then = std::thread::spawn(move || {
            let began = std::time::Instant::now();
            while *progress.now.lock().unwrap() != "large" {
                assert!(began.elapsed() < std::time::Duration::from_secs(60), "the large one never came");
                std::thread::yield_now();
            }
            act();
        });
        (plan, then)
    }

    #[test]
    fn a_stop_keeps_the_groups_that_are_done_and_takes_back_the_one_under_way() {
        let (d, Some(o)) = (tmp("groups"), other_disk("groups")) else { return };
        let (src, to, p) = (d.join("src"), o.join("to"), Arc::new(Progress::default()));
        let stop = p.clone();
        let (plan, then) = loose(1003, &src, &to, &p, move || stop.stop.store(true, Ordering::Relaxed));
        let (done, error) = run_paste(&plan, true, &p);
        then.join().unwrap();
        assert_eq!(error.as_deref(), Some("Stopped."));
        assert!(done == Done::Moved(plan[..1000].to_vec()));
        assert_eq!(
            (names(&to).len(), names(&src)),
            (1000, ["1000", "1001", "1002", "large"].map(String::from).to_vec())
        );
        assert_eq!(undone(&done), None);
        assert_eq!((names(&to).len(), names(&src).len()), (0, 1004));
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn one_of_a_group_that_cannot_be_moved_holds_up_no_other() {
        let (d, Some(o)) = (tmp("onebad"), other_disk("onebad")) else { return };
        let _own = own_trash(&d);
        let (src, to, p) = (d.join("src"), o.join("to"), Arc::new(Progress::default()));
        // One name taken while the group is on its way, and one that was
        // taken before, to be replaced.
        let theirs = to.join("1");
        let (mut plan, then) = loose(3, &src, &to, &p, move || fs::write(theirs, "theirs").unwrap());
        fs::write(to.join("0"), "before").unwrap();
        // One that cannot be copied ends it; those before it are moved.
        let socket = std::os::unix::net::UnixListener::bind(src.join("socket")).unwrap();
        fs::write(src.join("after"), "after").unwrap();
        let (done, error) = run_paste(&plan, true, &p);
        then.join().unwrap();
        let error = error.unwrap();
        assert!(error.contains("“1”") && error.contains("of that name is there"), "{error}");
        assert_eq!(names(&src), ["1", "after", "socket"]);
        let got = |n: &str| fs::read_to_string(to.join(n)).unwrap();
        assert_eq!((got("0"), got("1"), got("2")), ("0".into(), "theirs".into(), "2".into()));
        assert_eq!(undone(&done), None);
        assert_eq!((names(&src).len(), names(&to), got("0")), (6, vec!["0".into(), "1".into()], "before".into()));

        fs::remove_file(to.join("1")).unwrap();
        plan = ["1", "2", "socket", "after"].map(|n| (src.join(n), to.join(n))).to_vec();
        let (done, error) = run_paste(&plan, true, &Arc::default());
        assert!(error.unwrap().contains("“socket”"));
        assert_eq!(done, Done::Moved(plan[..2].to_vec()));
        assert_eq!(
            (names(&to), names(&src)),
            (["0", "1", "2"].map(String::from).to_vec(), ["0", "after", "large", "socket"].map(String::from).to_vec())
        );
        drop(socket);
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn what_vanished_from_the_copy_is_not_removed_from_the_original() {
        let (d, Some(o)) = (tmp("vanish"), other_disk("vanish")) else { return };
        let (src, p, at) = (d.join("src"), Arc::new(Progress::default()), o.clone());
        // From the hidden copy, while it is still being made: one file gone,
        // one cut short.
        let first = meanwhile(&src, &p, move |dir| {
            let part = fs::read_dir(at).unwrap().flatten().map(|e| e.path()).find(|p| p.is_dir()).unwrap();
            let there = part.join(dir.file_name().unwrap());
            fs::remove_file(there.join("note")).unwrap();
            let big = fs::read_dir(there).unwrap().flatten().next().unwrap().path();
            fs::OpenOptions::new().write(true).open(big).unwrap().set_len(10).unwrap();
        });
        let left = move_item(&src, &o.join("src"), &p).unwrap();
        let first = first.join().unwrap();
        assert!(left.is_some());
        assert_eq!((names(&src).len(), names(&first).len()), (1, 2), "both originals stay");
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn a_file_changed_while_it_is_compared_with_its_copy_stays() {
        let (d, Some(o)) = (tmp("compared"), other_disk("compared")) else { return };
        let (f, p) = (d.join("one"), Arc::new(Progress::default()));
        fs::write(&f, vec![1u8; 200 << 20]).unwrap();
        // Its change time alone goes on and on, so its bytes are compared.
        let (g, q) = (f.clone(), p.clone());
        let touched = std::thread::spawn(move || {
            while q.done.load(Ordering::Relaxed) == 0 {
                std::thread::yield_now();
            }
            while g.exists() && !q.stop.load(Ordering::Relaxed) {
                mode_if_there(&g);
            }
        });
        let left = move_item(&f, &o.join("one"), &p).unwrap();
        p.stop.store(true, Ordering::Relaxed);
        touched.join().unwrap();
        assert!(left.is_some() && f.exists() && o.join("one").exists());
        // Told to stop, the compare ends and the original stays.
        assert!(same_bytes(&f, &o.join("one"), &p).is_err());
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn a_link_goes_into_a_folder_that_cannot_be_listed() {
        let (d, Some(o)) = (tmp("blindlink"), other_disk("blindlink")) else { return };
        let to = o.join("drop");
        fs::create_dir_all(&to).unwrap();
        std::os::unix::fs::symlink("nowhere", d.join("link")).unwrap();
        mode(&to, 0o333);
        let left = move_item(&d.join("link"), &to.join("link"), &Progress::default());
        mode(&to, 0o755);
        assert!(left.unwrap().is_none());
        assert_eq!(names(&to), ["link"]);
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn a_stop_during_the_sync_takes_it_back() {
        let (d, Some(o)) = (tmp("syncstop"), other_disk("syncstop")) else { return };
        let (f, p) = (d.join("one"), Progress::default());
        fs::write(&f, "one").unwrap();
        let mut g = Group::open(&o).unwrap();
        g.hold(&f, &o.join("one"), &p).unwrap();
        p.stop.store(true, Ordering::Relaxed);
        let (_, r) = g.place(&p).pop().unwrap();
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!((names(&o).len(), f.exists()), (0, true));
        fs::remove_dir_all(&d).unwrap();
        fs::remove_dir_all(&o).unwrap();
    }

    /// A folder with a large file, small ones and an empty one, and its bytes.
    fn mixed(d: &Path, large: usize) -> (PathBuf, u64) {
        let from = d.join("from");
        fs::create_dir(&from).unwrap();
        let bytes: Vec<u8> = (0..large).map(|i| (i / 4096 + i) as u8).collect();
        fs::write(from.join("large"), bytes).unwrap();
        for i in 0..20 {
            fs::write(from.join(format!("small {i}")), vec![i as u8; 5000]).unwrap();
        }
        fs::write(from.join("empty"), "").unwrap();
        let size = tree_size(&from);
        (from, size)
    }

    #[test]
    fn a_copy_to_a_drive_counts_what_is_on_it() {
        for cut in [false, true] {
            let (d, Some(o)) = (tmp("drive"), other_disk("drive")) else { return };
            let (from, size) = mixed(&d, (27 << 20) + 5);
            let (keep, to) = (d.join("keep"), o.join("from"));
            copy_tree(&from, &keep, &Progress::default()).unwrap();
            let p = Arc::new(Progress { to_drive: Some(true), ..Default::default() });
            let (done, error) = run_paste(&[(from.clone(), to.clone())], cut, &p);
            assert_eq!(error, None);
            assert_eq!(p.copied(), size);
            assert_eq!(settle(&done, &p), None);
            assert_eq!((p.done.load(Ordering::Relaxed), p.unwritten.load(Ordering::Relaxed)), (size, 0), "cut: {cut}");
            for n in ["large", "small 7", "empty"] {
                assert!(same_bytes(&keep.join(n), &to.join(n), &Progress::default()).unwrap(), "{n}");
            }
            fs::remove_dir_all(&d).unwrap();
            fs::remove_dir_all(&o).unwrap();
        }
    }

    /// On a real drive, slow, mounted at VERGENCE_SLOW_DRIVE: tools/lab/erase-vm.
    #[test]
    #[ignore]
    fn a_slow_drive_keeps_up_with_a_copy() {
        let Some(drive) = std::env::var_os("VERGENCE_SLOW_DRIVE").map(PathBuf::from) else { return };
        let waiting = || -> u64 {
            let text = fs::read_to_string("/proc/meminfo").unwrap();
            let of =
                |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.split_whitespace().next()?.parse::<u64>().ok());
            (of("Dirty:").unwrap() + of("Writeback:").unwrap()) << 10
        };
        let (d, p) = (tmp("slow"), Arc::new(Progress::default()));
        let (from, size) = mixed(&d, 60 << 20);
        let (q, plan) = (p.clone(), vec![(from, drive.join("from"))]);
        let copying = std::thread::spawn(move || {
            let (done, error) = run_paste(&plan, false, &q);
            error.or(settle(&done, &q))
        });
        let mut most = 0;
        while !copying.is_finished() {
            most = most.max(waiting());
            std::thread::sleep(Duration::from_millis(50));
        }
        let left = waiting();
        assert_eq!(copying.join().unwrap(), None);
        println!("at most {} MB waited, {} KB at its end", most >> 20, left >> 10);
        assert_eq!(p.done.load(Ordering::Relaxed), size);
        assert!(most < 40 << 20, "{most} waited");
        assert!(left < 1 << 20, "{left} were not on the drive");
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_systems_kind_is_read() {
        assert_eq!(fs_kind(&fs::File::open("/proc").unwrap()), Some(0x9fa0));
    }
}
