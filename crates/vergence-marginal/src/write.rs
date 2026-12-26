//! The one place that writes to a music file: the Avalonia Marginal's
//! TagWriter pattern, Write and Undo.
//!
//!   1. The original is read; the changes are made in memory ([`apply`]) and
//!      checked there ([`verify`]).
//!   2. The new bytes go to a working copy beside the original (same folder,
//!      same volume), which is synced and READ BACK FROM DISK and checked
//!      again: what is on the disk is what gets swapped in.
//!   3. The backup (the original's head and tail, its hashes) is written and
//!      synced before the original is touched.
//!   4. The copy takes the original's place in one rename. A power cut
//!      leaves the old file or the new one, never half of one. The modified
//!      time moves, on purpose: backups, sync jobs, Navidrome and AlbumWall's
//!      index learn of the change that way.
//!   5. One line goes into the batch's manifest, synced, before the next
//!      file is touched: a crash part-way leaves Undo for what was done.
//!
//! Refused: a link, a pipe or a device (only plain files are written); a
//! file on a network share (a rename there is not always atomic, spec §9.6);
//! a file changed by something else while it was being written.
//!
//! A picture beside the tracks (cover.jpg, back.jpg: a [`Change`] with
//! [`change::Op::WriteFile`]) is saved first: the old one copied into the
//! backup (a picture is small), the new one written beside it, synced, and
//! swapped in. Undo puts the old one back, or removes a new one only while it
//! is still exactly what Marginal wrote.
//!
//! The manifest is data from disk: [`latest`] reads it line by line, and one
//! naming anything a Write could not have produced is not used at all.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::backup::{self, Cut};
use crate::change::{self, Change};
use crate::format::{self, Format};
use crate::hex_sha256;
use crate::verify::verify;

/// Working copies start with this, so a library scan never lists one.
pub const TEMP_PREFIX: &str = ".marginal-";
const MANIFEST: &str = "manifest.tsv";
const MANIFEST_UNDONE: &str = "manifest.undone.tsv";
const MANIFEST_SKIPPED: &str = "manifest.skipped.tsv";

/// One file's backup: where the original's head and tail are kept, the
/// hashes Undo checks against, and the list of pictures left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub original: PathBuf,
    pub head: PathBuf,
    pub tail: PathBuf,
    pub sha256: String,
    pub audio_sha256: String,
    pub pictures: Option<PathBuf>,
}

/// A file a write saved beside the tracks: where the old one is kept (None
/// when there was none) and the hash of what was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    pub path: PathBuf,
    pub old: Option<PathBuf>,
    pub sha256: String,
}

/// A write: its backup folder, each music file's backup and each file saved
/// beside the tracks. One Undo takes it all back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub folder: PathBuf,
    pub files: Vec<Entry>,
    pub sides: Vec<Side>,
}

impl Batch {
    /// Every file the write touched, music and beside it.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().map(|e| e.original.as_path()).chain(self.sides.iter().map(|s| s.path.as_path()))
    }
}

#[derive(Debug, Default)]
pub struct Written {
    pub batch: Option<Batch>,
    /// A file's name and why it was not written.
    pub problems: Vec<(String, String)>,
}

/// Where backups live: `$XDG_STATE_HOME/vergence/marginal/backups`, else
/// `~/.local/state/...`; never the library, never beside the program.
pub fn backup_root() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(state.join("vergence/marginal/backups"))
}

/// Why `path` may not be written, or None: only a plain file, never a link.
pub fn write_problem(path: &Path) -> Option<String> {
    match fs::symlink_metadata(path) {
        Err(e) => Some(format!("cannot be read: {e}")),
        Ok(m) if m.file_type().is_symlink() => Some("is a link: only plain files are written".into()),
        Ok(m) if !m.is_file() => Some("is not a plain file".into()),
        Ok(_) => None,
    }
}

/// Makes every change, file by file, into one batch under `root`.
pub fn write(changes: &[Change], root: &Path) -> Written {
    let mut out = Written::default();
    if changes.is_empty() {
        return out;
    }
    let (side_changes, music): (Vec<&Change>, Vec<&Change>) =
        changes.iter().partition(|c| c.op == change::Op::WriteFile);
    let mut sides_asked: Vec<&Change> = side_changes;
    let mut files: Vec<(&Path, Vec<Change>)> = Vec::new();
    for c in music {
        match files.iter_mut().find(|(p, _)| *p == c.path.as_path()) {
            Some((_, group)) => group.push(c.clone()),
            None => files.push((&c.path, vec![c.clone()])),
        }
    }
    let shares = NetworkShares::read();
    files.retain(|(path, _)| {
        let on_share = path.parent().is_some_and(|d| shares.holds(d));
        if on_share {
            out.problems.push((name_of(path), "is on a network share: Marginal writes only to local libraries".into()));
        }
        !on_share
    });
    sides_asked.retain(|c| {
        let on_share = c.path.parent().is_some_and(|d| shares.holds(d));
        if on_share {
            out.problems
                .push((name_of(&c.path), "is on a network share: Marginal writes only to local libraries".into()));
        }
        !on_share
    });
    if files.is_empty() && sides_asked.is_empty() {
        return out;
    }
    let folder = match make_batch_folder(root) {
        Ok(f) => f,
        Err(e) => {
            out.problems.push(("backup".into(), format!("its folder could not be made: {e}")));
            return out;
        }
    };
    let mut sides = Vec::new();
    for (n, c) in sides_asked.iter().enumerate() {
        match caught(|| write_side(c, &folder, &backup_name(n + 1, &c.path))) {
            Ok(side) => {
                if let Err(e) = append_manifest(&folder, &side_line(&side)) {
                    out.problems.push((name_of(&c.path), format!("written, but its Undo could not be saved: {e}")));
                }
                sides.push(side);
            }
            Err(e) => out.problems.push((name_of(&c.path), e)),
        }
    }
    let mut done = Vec::new();
    for (n, (path, group)) in files.iter().enumerate() {
        match caught(|| write_one(path, group, &folder, &backup_name(sides_asked.len() + n + 1, path))) {
            Ok(entry) => {
                // The manifest is read by Undo: its line is on disk before the next file.
                if let Err(e) = append_manifest(&folder, &entry_line(&entry)) {
                    out.problems.push((name_of(path), format!("written, but its Undo could not be saved: {e}")));
                }
                done.push(entry);
            }
            Err(e) => out.problems.push((name_of(path), e)),
        }
    }
    if done.is_empty() && sides.is_empty() {
        let _ = fs::remove_dir_all(&folder);
    } else {
        out.batch = Some(Batch { folder, files: done, sides });
    }
    out
}

/// What may be saved beside the tracks: a picture by its name, or a
/// track's .lrc; never a music file, never a working copy.
pub fn is_side_file(p: &Path) -> bool {
    let name = name_of(p).to_ascii_lowercase();
    p.is_absolute()
        && p.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
        && (matches!(name.as_str(), "cover.jpg" | "back.jpg" | "folder.jpg") || is_lrc(p))
        && !name.starts_with(TEMP_PREFIX)
}

/// A synced-lyrics file: "<name>.lrc", with a name before the dot.
fn is_lrc(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lrc")) && p.file_stem().is_some_and(|s| !s.is_empty())
}

/// Lyrics as a .lrc holds them: UTF-8 text, no NUL, at most 1 MB.
fn is_lyrics_text(b: &[u8]) -> bool {
    b.len() <= 1 << 20 && !b.contains(&0) && std::str::from_utf8(b).is_ok()
}

fn is_picture(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF]) || b.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// Saves a file beside the tracks: the old one copied into the backup first,
/// the new one written beside it, read back, and swapped in.
fn write_side(c: &Change, folder: &Path, name: &str) -> Result<Side, String> {
    let data = c.data.as_deref().filter(|d| !d.is_empty()).ok_or("nothing to write")?;
    if !is_side_file(&c.path) {
        return Err("is not a name Marginal saves beside the tracks".into());
    }
    if is_lrc(&c.path) {
        if !is_lyrics_text(data) {
            return Err("the new lyrics are not text of at most 1 MB".into());
        }
    } else if !is_picture(data) {
        return Err("the new picture is not a JPEG or a PNG".into());
    }
    let old = match fs::symlink_metadata(&c.path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("cannot be read: {e}")),
        // A link is refused: its target would be copied into the backup and
        // come back as a plain file on Undo.
        Ok(_) => {
            if let Some(p) = write_problem(&c.path) {
                return Err(p);
            }
            let kept = folder.join(format!("{name}.old"));
            let bytes = fs::read(&c.path).map_err(|e| format!("cannot be read: {e}"))?;
            put(&kept, &bytes, 0o600).map_err(|e| format!("its backup could not be written: {e}"))?;
            Some(kept)
        }
    };
    let mode = fs::metadata(&c.path).map(|m| m.permissions().mode() & 0o7777).unwrap_or(0o644);
    let temp = temp_beside(&c.path);
    let result = (|| {
        put(&temp, data, mode).map_err(|e| format!("could not be written: {e}"))?;
        if fs::read(&temp).map(|b| b == data).ok() != Some(true) {
            return Err("the written copy did not read back".to_string());
        }
        fs::rename(&temp, &c.path).map_err(|e| format!("could not be put in place: {e}"))?;
        sync_dir(&c.path);
        Ok(())
    })();
    result?;
    Ok(Side { path: c.path.clone(), old, sha256: hex_sha256(data) })
}

/// Puts back what was beside the tracks: the old file, or no file where
/// there was none. Only while the new one is still what was written: one
/// changed since is nowhere else.
fn undo_side(side: &Side) -> Result<(), Refused> {
    if let Some(folder) = side.path.parent()
        && drive_out(folder)
    {
        return Err(Refused::Gone("its folder is gone or empty".into()));
    }
    if let Ok(m) = fs::symlink_metadata(&side.path)
        && (m.file_type().is_symlink() || !m.is_file())
    {
        return Err(Refused::Changed("is no longer a plain file, so it is left as it is".into()));
    }
    let now = match fs::read(&side.path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string().into()),
    };
    let old = match &side.old {
        Some(old) => Some(fs::read(old).map_err(|_| "the backup is gone".to_string())?),
        None => None,
    };
    // As it was already (an Undo cut short before it was marked).
    if now == old {
        return Ok(());
    }
    if now.is_some_and(|b| hex_sha256(&b) != side.sha256) {
        return Err(Refused::Changed("it has changed since the write, so it is left as it is".into()));
    }
    match old {
        Some(bytes) => {
            let mode = fs::metadata(&side.path).map(|m| m.permissions().mode() & 0o7777).unwrap_or(0o644);
            let temp = temp_beside(&side.path);
            (|| {
                put(&temp, &bytes, mode).map_err(|e| e.to_string())?;
                fs::rename(&temp, &side.path).map_err(|e| format!("could not be put back: {e}"))?;
                sync_dir(&side.path);
                Ok(())
            })()
        }
        None => {
            fs::remove_file(&side.path).map_err(|e| format!("could not be removed: {e}"))?;
            sync_dir(&side.path);
            Ok(())
        }
    }
}

fn write_one(path: &Path, changes: &[Change], folder: &Path, name: &str) -> Result<Entry, String> {
    if let Some(p) = write_problem(path) {
        return Err(p);
    }
    let kind = format::format_of(path)?;
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let original = fs::read(path).map_err(|e| format!("cannot be read: {e}"))?;
    let new = change::apply(&original, changes)?;
    verify(&original, &new, changes)?;

    let temp = temp_beside(path);
    (|| {
        put(&temp, &new, meta.permissions().mode() & 0o7777)
            .map_err(|e| format!("its working copy could not be written: {e}"))?;
        let on_disk = fs::read(&temp).map_err(|e| format!("the written copy cannot be read: {e}"))?;
        verify(&original, &on_disk, changes).map_err(|e| format!("the written copy: {e}"))?;

        // Changed by something else since it was read: left alone.
        let now = fs::metadata(path).map_err(|e| e.to_string())?;
        if now.len() != meta.len() || now.mtime() != meta.mtime() || now.mtime_nsec() != meta.mtime_nsec() {
            return Err("it changed while it was being written, so it is left as it is".to_string());
        }

        // The backup is on disk before the original is touched.
        let kept = format::pictures(kind, &on_disk)?;
        let entry = save_backup(kind, path, &original, folder, name, &kept)?;
        fs::rename(&temp, path).map_err(|e| format!("could not be put in place: {e}"))?;
        sync_dir(path);
        Ok(entry)
    })()
}

/// The original's head and tail (pictures still in the new file left out),
/// and its hashes.
fn save_backup(
    kind: Format,
    path: &Path,
    original: &[u8],
    folder: &Path,
    name: &str,
    kept: &[Vec<u8>],
) -> Result<Entry, String> {
    let audio = format::audio_range(kind, original)?;
    let mut cuts: Vec<Cut> = Vec::new();
    let head = backup::leave_out(&original[..audio.start], false, kept, &mut cuts);
    let tail = backup::leave_out(&original[audio.end..], true, kept, &mut cuts);
    let at = |ext: &str| folder.join(format!("{name}.{ext}"));
    let fail = |e: io::Error| format!("its backup could not be written: {e}");
    put(&at("head"), &head, 0o600).map_err(fail)?;
    put(&at("tail"), &tail, 0o600).map_err(fail)?;
    let pictures = if cuts.is_empty() {
        None
    } else {
        put(&at("pics"), backup::cuts_text(&cuts).as_bytes(), 0o600).map_err(fail)?;
        Some(at("pics"))
    };
    Ok(Entry {
        original: path.to_path_buf(),
        head: at("head"),
        tail: at("tail"),
        sha256: hex_sha256(original),
        audio_sha256: hex_sha256(&original[audio]),
        pictures,
    })
}

/// The newest write not yet undone, for the Undo button. Older ones come
/// after it, one Undo at a time.
pub fn latest(root: &Path) -> Option<Batch> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(root).ok()?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    dirs.sort();
    dirs.into_iter().rev().find_map(|d| read_batch(&d))
}

/// A batch folder's manifest, checked line by line.
pub fn read_batch(dir: &Path) -> Option<Batch> {
    read_manifest(dir, MANIFEST)
}

fn read_manifest(dir: &Path, name: &str) -> Option<Batch> {
    let manifest = dir.join(name);
    if is_link(dir) || is_link(&manifest) {
        return None;
    }
    let text = fs::read_to_string(&manifest).ok()?;
    let mut lines: Vec<&str> = text.split('\n').collect();
    // The last line is always cut: after a final "\n" it is empty, and
    // without one it was cut short by a crash mid-write (its file was not
    // swapped yet), so it is left out either way.
    lines.pop();
    let mut files = Vec::new();
    let mut sides = Vec::new();
    for line in lines {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split('\t').collect();
        if p[0] == SIDE {
            let ok = p.len() == 4
                && is_side_file(Path::new(p[1]))
                && (p[2].is_empty() || in_batch(dir, p[2]))
                && backup::is_hash(p[3]);
            if !ok {
                return None;
            }
            sides.push(Side {
                path: PathBuf::from(p[1]),
                old: (!p[2].is_empty()).then(|| dir.join(p[2])),
                sha256: p[3].into(),
            });
            continue;
        }
        let ok = matches!(p.len(), 5 | 6)
            && is_target(Path::new(p[0]))
            && in_batch(dir, p[1])
            && in_batch(dir, p[2])
            && backup::is_hash(p[3])
            && backup::is_hash(p[4])
            && (p.len() == 5 || in_batch(dir, p[5]));
        if !ok {
            return None;
        }
        files.push(Entry {
            original: PathBuf::from(p[0]),
            head: dir.join(p[1]),
            tail: dir.join(p[2]),
            sha256: p[3].into(),
            audio_sha256: p[4].into(),
            pictures: p.get(5).map(|n| dir.join(n)),
        });
    }
    (!files.is_empty() || !sides.is_empty()).then(|| Batch { folder: dir.to_path_buf(), files, sides })
}

/// Rebuilds every original of `batch` in place: its old head and tail around
/// the file's audio as it is now, checked against the original's hash
/// before it replaces anything. What fails stays in the manifest, so the
/// next Undo tries it again, unless it is skipped ([`skip`]).
pub fn undo(batch: &Batch) -> Vec<(String, String)> {
    undo_and_changed(batch).0
}

/// [`undo`], and which of the files not undone were changed since the write,
/// and which are gone: trying again changes nothing for those.
pub fn undo_and_changed(batch: &Batch) -> (Vec<(String, String)>, Vec<PathBuf>, Vec<PathBuf>) {
    let (mut changed, mut gone) = (Vec::new(), Vec::new());
    let skipped = skipped_after(&batch.folder);
    let mut problems = Vec::new();
    let mut failed = Vec::new();
    for entry in &batch.files {
        if let Err(e) = caught(|| undo_one(entry, skipped.as_deref())) {
            problems.push((name_of(&entry.original), e.told(&entry.original, &mut changed, &mut gone)));
            failed.push(entry.clone());
        }
    }
    let mut failed_sides = Vec::new();
    for side in &batch.sides {
        if let Err(e) = caught(|| undo_side(side)) {
            problems.push((name_of(&side.path), e.told(&side.path, &mut changed, &mut gone)));
            failed_sides.push(side.clone());
        }
    }
    let marked = if failed.is_empty() && failed_sides.is_empty() {
        fs::rename(batch.folder.join(MANIFEST), batch.folder.join(MANIFEST_UNDONE))
    } else if failed.len() + failed_sides.len() < batch.files.len() + batch.sides.len() {
        replace_manifest(&batch.folder, MANIFEST, &failed, &failed_sides)
    } else {
        Ok(())
    };
    if let Err(e) = marked {
        problems.push(("backup".into(), format!("could not be marked: {e}")));
    }
    (problems, changed, gone)
}

/// Gives up undoing `paths` of the write in `folder`: they leave its manifest,
/// and with nothing left in it the write before it is the next to undo. They
/// are listed as skipped instead, for the Undo of an older write to know that
/// this one may still be in them. No file but these lists changes; the backup
/// stays.
pub fn skip(folder: &Path, paths: &[PathBuf]) -> io::Result<()> {
    let Some(batch) = read_batch(folder) else { return Err(io::ErrorKind::NotFound.into()) };
    let (mut files, mut sides) = match read_manifest(folder, MANIFEST_SKIPPED) {
        Some(before) => (before.files, before.sides),
        None if gone(&folder.join(MANIFEST_SKIPPED)) => (Vec::new(), Vec::new()),
        None => return Err(io::ErrorKind::InvalidData.into()),
    };
    let (skipped, left): (Vec<Entry>, Vec<Entry>) = batch.files.into_iter().partition(|e| paths.contains(&e.original));
    let (skipped_sides, left_sides): (Vec<Side>, Vec<Side>) =
        batch.sides.into_iter().partition(|s| paths.contains(&s.path));
    // In both lists after a crash between the two: listed once.
    files.retain(|e| !skipped.contains(e));
    sides.retain(|s| !skipped_sides.contains(s));
    files.extend(skipped);
    sides.extend(skipped_sides);
    // Listed as skipped first: cut short here, it is still there to undo.
    replace_manifest(folder, MANIFEST_SKIPPED, &files, &sides)?;
    if left.is_empty() && left_sides.is_empty() {
        fs::remove_file(folder.join(MANIFEST))
    } else {
        replace_manifest(folder, MANIFEST, &left, &left_sides)
    }
}

/// The music files skipped of the writes made after the one in `folder`, the
/// oldest write's first; None: a list of them cannot be read.
fn skipped_after(folder: &Path) -> Option<Vec<Entry>> {
    let dirs = fs::read_dir(folder.parent()?).ok()?;
    let mut newer: Vec<PathBuf> = dirs.flatten().map(|e| e.path()).filter(|d| d.as_path() > folder).collect();
    newer.sort();
    newer.retain(|d| !gone(&d.join(MANIFEST_SKIPPED)));
    let lists: Option<Vec<Batch>> = newer.iter().map(|d| read_manifest(d, MANIFEST_SKIPPED)).collect();
    Some(lists?.into_iter().flat_map(|b| b.files).collect())
}

/// Whether a write made before the one in `folder` can be undone.
pub fn older(root: &Path, folder: &Path) -> bool {
    fs::read_dir(root)
        .is_ok_and(|d| d.flatten().any(|e| e.path().as_path() < folder && read_batch(&e.path()).is_some()))
}

fn replace_manifest(folder: &Path, name: &str, files: &[Entry], sides: &[Side]) -> io::Result<()> {
    let text: String =
        sides.iter().map(|s| side_line(s) + "\n").chain(files.iter().map(|e| entry_line(e) + "\n")).collect();
    let temp = folder.join(format!("{name}.new"));
    // One a crash left behind.
    let _ = fs::remove_file(&temp);
    put(&temp, text.as_bytes(), 0o600)?;
    let list = folder.join(name);
    fs::rename(&temp, &list)?;
    sync_dir(&list);
    Ok(())
}

/// Why a file was not undone.
enum Refused {
    /// It was changed since the write: it stays as it is.
    Changed(String),
    /// It is not there: moved, deleted, or on a drive that is not connected.
    Gone(String),
    Other(String),
}

impl Refused {
    /// The words, the file noted in `changed` or `gone` if that is why.
    fn told(self, path: &Path, changed: &mut Vec<PathBuf>, gone: &mut Vec<PathBuf>) -> String {
        match self {
            Refused::Changed(why) => {
                changed.push(path.to_path_buf());
                why
            }
            Refused::Gone(why) => {
                gone.push(path.to_path_buf());
                why
            }
            Refused::Other(why) => why,
        }
    }
}

impl From<String> for Refused {
    fn from(why: String) -> Refused {
        Refused::Other(why)
    }
}

impl From<&str> for Refused {
    fn from(why: &str) -> Refused {
        Refused::Other(why.into())
    }
}

/// Whether nothing is at `path`, for certain: one that cannot be looked at (no
/// permission, a disk that fails) is not gone.
fn gone(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_err_and(|e| matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory))
}

/// Whether `folder` is as one on a drive that is not connected: not there, a
/// link that leads nowhere, or empty (where the drive goes). What is missing in
/// it was not removed then, and nothing is to be put there.
fn drive_out(folder: &Path) -> bool {
    match fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(e) => matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory),
    }
}

/// `skipped`: the files skipped of newer writes ([`skipped_after`]).
fn undo_one(entry: &Entry, skipped: Option<&[Entry]>) -> Result<(), Refused> {
    let path = &entry.original;
    if gone(path) {
        return Err(Refused::Gone("the file is gone".into()));
    }
    // There, but not to be looked at now: tried again at the next Undo.
    fs::symlink_metadata(path).map_err(|e| format!("cannot be read: {e}"))?;
    if let Some(p) = write_problem(path) {
        return Err(Refused::Changed(p));
    }
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let kind = format::format_of(path)?;
    let now = fs::read(path).map_err(|e| e.to_string())?;
    // A newer write was not taken back in it: only as it was before that one is
    // there nothing of it to lose.
    // The library may have been opened by another path then (through a link).
    let real = fs::canonicalize(path).ok();
    let same = |p: &Path| p == path || p.file_name() == path.file_name() && fs::canonicalize(p).ok() == real;
    let newer = skipped.map(|s| s.iter().find(|e| same(&e.original)));
    if newer.is_none_or(|e| e.is_some_and(|e| hex_sha256(&now) != e.sha256)) {
        return Err(Refused::Changed("a newer write to it was skipped, so it is left as it is".into()));
    }
    let audio = format::audio_range(kind, &now).map_err(Refused::Changed)?;
    if hex_sha256(&now[audio.clone()]) != entry.audio_sha256 {
        return Err(Refused::Changed(
            "its audio has changed since the write, so there is nothing to go back to".into(),
        ));
    }
    let read = |p: &Path| fs::read(p).map_err(|_| "the backup is gone".to_string());
    let (mut head, mut tail) = (read(&entry.head)?, read(&entry.tail)?);
    if let Some(pics) = &entry.pictures {
        let cuts = backup::parse_cuts(&fs::read_to_string(pics).map_err(|_| "the backup is gone".to_string())?)?;
        let pictures = format::pictures(kind, &now)?;
        head = backup::put_back(&head, false, &cuts, &pictures)?;
        tail = backup::put_back(&tail, true, &cuts, &pictures)?;
    }
    let mut rebuilt = head;
    rebuilt.extend_from_slice(&now[audio]);
    rebuilt.extend_from_slice(&tail);
    if hex_sha256(&rebuilt) != entry.sha256 {
        return Err("the rebuilt file does not match the original".into());
    }
    let temp = temp_beside(path);
    (|| {
        put(&temp, &rebuilt, meta.permissions().mode() & 0o7777).map_err(|e| e.to_string())?;
        if fs::read(&temp).map(|b| hex_sha256(&b)).ok().as_deref() != Some(entry.sha256.as_str()) {
            return Err("the rebuilt copy did not read back".into());
        }
        fs::rename(&temp, path).map_err(|e| format!("could not be put back: {e}"))?;
        sync_dir(path);
        Ok(())
    })()
}

// ---- small parts ----------------------------------------------------------------

/// `work` on one file, a fault in it (a panic) said as that file's problem: the
/// other files are still done, and the window that waits gets its answer.
fn caught<T, E: From<&'static str>>(work: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err("Marginal met a fault of its own in it".into()))
}

fn entry_line(e: &Entry) -> String {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut parts = vec![
        e.original.to_string_lossy().into_owned(),
        name(&e.head),
        name(&e.tail),
        e.sha256.clone(),
        e.audio_sha256.clone(),
    ];
    if let Some(p) = &e.pictures {
        parts.push(name(p));
    }
    parts.join("\t")
}

/// A side file's manifest line: `SIDE`, its path, the old copy's name in
/// the batch (empty when there was none), the hash of what was written.
const SIDE: &str = "SIDE";

fn side_line(s: &Side) -> String {
    let old = s.old.as_deref().map(name_of).unwrap_or_default();
    format!("{SIDE}\t{}\t{old}\t{}", s.path.to_string_lossy(), s.sha256)
}

fn append_manifest(folder: &Path, line: &str) -> io::Result<()> {
    let mut f = OpenOptions::new().append(true).create(true).mode(0o600).open(folder.join(MANIFEST))?;
    f.write_all(format!("{line}\n").as_bytes())?;
    f.sync_all()
}

/// `bytes` written to a new file at `path` with `mode`, synced. Never over
/// a file already there.
fn put(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).mode(mode).open(path)?;
    // The mode given is cut by the umask: set as asked.
    f.set_permissions(fs::Permissions::from_mode(mode))?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// The folder's own entry synced, so a rename in it survives a power cut.
fn sync_dir(path: &Path) {
    if let Some(dir) = path.parent()
        && let Ok(d) = File::open(dir)
    {
        let _ = d.sync_all();
    }
}

/// A working copy beside the file it is for, removed when this goes unless it
/// was put in place by then: after a failure and after a panic.
struct Working(PathBuf);

impl std::ops::Deref for Working {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Working {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn temp_beside(path: &Path) -> Working {
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let tag: String = random_bytes::<4>().iter().map(|b| format!("{b:02x}")).collect();
    Working(path.with_file_name(format!("{TEMP_PREFIX}{tag}{ext}")))
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    if let Ok(mut f) = File::open("/dev/urandom") {
        let _ = io::Read::read_exact(&mut f, &mut b);
    }
    if b == [0; N] {
        // No /dev/urandom: the time's nanoseconds and the pid still differ per copy.
        let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()) ^ std::process::id() as u128;
        for (i, x) in b.iter_mut().enumerate() {
            *x = (t >> (i * 8)) as u8;
        }
    }
    b
}

/// A backup's name: its number and the file's name, cut to 100 bytes.
fn backup_name(n: usize, path: &Path) -> String {
    let name = name_of(path);
    let mut cut = name.len().min(100);
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{n:04} {}", name[..cut].trim_end())
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A new batch folder, named by the time (UTC) so the newest sorts last.
fn make_batch_folder(root: &Path) -> io::Result<PathBuf> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(root)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let (secs, ms) = (now.as_secs() as i64, now.subsec_millis());
    let (y, m, d) = civil(secs.div_euclid(86400));
    let t = secs.rem_euclid(86400);
    let base = format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}-{ms:03}", t / 3600, t / 60 % 60, t % 60);
    for i in 0.. {
        let dir = root.join(if i == 0 { base.clone() } else { format!("{base}-{i}") });
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// Days since 1970-01-01 as a year, month and day (Howard Hinnant's civil_from_days).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn is_link(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// A full path with nothing to resolve, of a music file, not a working copy.
fn is_target(p: &Path) -> bool {
    p.is_absolute()
        && p.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
        && Format::of(p).is_some()
        && !name_of(p).starts_with(TEMP_PREFIX)
}

/// A plain name of a plain file in the batch folder.
fn in_batch(dir: &Path, name: &str) -> bool {
    !name.is_empty()
        && Path::new(name).components().count() == 1
        && matches!(Path::new(name).components().next(), Some(Component::Normal(_)))
        && fs::symlink_metadata(dir.join(name)).is_ok_and(|m| m.is_file())
}

/// Whether `dir` is on a network share (SMB, NFS, SSHFS and the like): such
/// a library opens read only, since a rename there is not always atomic.
pub fn on_network_share(dir: &Path) -> bool {
    NetworkShares::read().holds(dir)
}

/// The mounts of network file systems, to keep writes off them.
struct NetworkShares(Vec<PathBuf>);

const NETWORK_TYPES: [&str; 11] =
    ["nfs", "nfs4", "cifs", "smb3", "smbfs", "fuse.sshfs", "9p", "afs", "ceph", "glusterfs", "davfs"];

impl NetworkShares {
    fn read() -> NetworkShares {
        let mut shares = Vec::new();
        if let Ok(text) = fs::read_to_string("/proc/self/mountinfo") {
            // "id parent major:minor root mountpoint options ... - fstype source options"
            for line in text.lines() {
                let fields: Vec<&str> = line.split(' ').collect();
                let Some(dash) = fields.iter().position(|f| *f == "-") else { continue };
                if let (Some(point), Some(kind)) = (fields.get(4), fields.get(dash + 1))
                    && NETWORK_TYPES.contains(kind)
                {
                    shares.push(PathBuf::from(unescape(point)));
                }
            }
        } else if let Ok(out) = std::process::Command::new("mount").arg("-p").output() {
            // BSD fstab form: "device mountpoint fstype options dump pass".
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if let (Some(point), Some(kind)) = (fields.get(1), fields.get(2))
                    && NETWORK_TYPES.contains(kind)
                {
                    shares.push(PathBuf::from(unescape(point)));
                }
            }
        }
        NetworkShares(shares)
    }

    fn holds(&self, dir: &Path) -> bool {
        let dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.0.iter().any(|m| dir.starts_with(m))
    }
}

/// mountinfo's octal escapes ("\040" a space) undone.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_become_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_431), (2025, 12, 9));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn mount_points_are_unescaped() {
        assert_eq!(unescape("/mnt/My\\040Music"), "/mnt/My Music");
        assert_eq!(unescape("/plain"), "/plain");
    }

    #[test]
    fn backup_names_are_cut_on_a_character() {
        let long = format!("/m/{}.flac", "é".repeat(80));
        let n = backup_name(3, Path::new(&long));
        assert!(n.starts_with("0003 "));
        assert!(n.len() <= 105);
    }

    #[test]
    fn only_plain_absolute_music_paths_are_targets() {
        assert!(is_target(Path::new("/music/a/01.flac")));
        assert!(!is_target(Path::new("music/01.flac")));
        assert!(!is_target(Path::new("/music/../etc/01.flac")));
        assert!(!is_target(Path::new("/music/.marginal-1234.flac")));
        assert!(!is_target(Path::new("/music/notes.txt")));
    }

    #[test]
    fn a_fault_in_one_file_is_its_problem() {
        assert_eq!(caught(|| Ok::<_, String>(1)), Ok(1));
        assert!(caught(|| -> Result<(), String> { panic!("a fault") }).unwrap_err().contains("fault"));
    }

    #[test]
    fn a_fault_after_the_working_copy_is_made_leaves_none() {
        let d = std::env::temp_dir().join(format!("marginal-guard-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let r: Result<(), String> = caught(|| {
            let temp = temp_beside(&d.join("cover.jpg"));
            put(&temp, b"half", 0o600).unwrap();
            panic!("a fault");
        });
        assert!(r.is_err());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
        fs::remove_dir_all(&d).unwrap();
    }
}
