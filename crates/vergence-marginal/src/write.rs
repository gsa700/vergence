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

/// A write: its backup folder and each file's backup. One Undo takes it all back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub folder: PathBuf,
    pub files: Vec<Entry>,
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
    let mut files: Vec<(&Path, Vec<Change>)> = Vec::new();
    for c in changes {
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
    if files.is_empty() {
        return out;
    }
    let folder = match make_batch_folder(root) {
        Ok(f) => f,
        Err(e) => {
            out.problems.push(("backup".into(), format!("its folder could not be made: {e}")));
            return out;
        }
    };
    let mut done = Vec::new();
    for (n, (path, group)) in files.iter().enumerate() {
        match write_one(path, group, &folder, &backup_name(n + 1, path)) {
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
    if done.is_empty() {
        let _ = fs::remove_dir_all(&folder);
    } else {
        out.batch = Some(Batch { folder, files: done });
    }
    out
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
    let result = (|| {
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
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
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
    let manifest = dir.join(MANIFEST);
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
    for line in lines {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let p: Vec<&str> = line.split('\t').collect();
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
    (!files.is_empty()).then(|| Batch { folder: dir.to_path_buf(), files })
}

/// Rebuilds every original of `batch` in place: its old head and tail around
/// the file's audio as it is now, checked against the original's hash
/// before it replaces anything. What fails stays in the manifest, so the
/// next Undo tries it again.
pub fn undo(batch: &Batch) -> Vec<(String, String)> {
    let mut problems = Vec::new();
    let mut failed = Vec::new();
    for entry in &batch.files {
        if let Err(e) = undo_one(entry) {
            problems.push((name_of(&entry.original), e));
            failed.push(entry.clone());
        }
    }
    let marked = if failed.is_empty() {
        fs::rename(batch.folder.join(MANIFEST), batch.folder.join(MANIFEST_UNDONE))
    } else if failed.len() < batch.files.len() {
        let text: String = failed.iter().map(|e| entry_line(e) + "\n").collect();
        let temp = batch.folder.join(format!("{MANIFEST}.new"));
        put(&temp, text.as_bytes(), 0o600).and_then(|_| fs::rename(&temp, batch.folder.join(MANIFEST)))
    } else {
        Ok(())
    };
    if let Err(e) = marked {
        problems.push(("backup".into(), format!("could not be marked: {e}")));
    }
    problems
}

fn undo_one(entry: &Entry) -> Result<(), String> {
    let path = &entry.original;
    if !path.exists() {
        return Err("the file is gone".into());
    }
    if let Some(p) = write_problem(path) {
        return Err(p);
    }
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let kind = format::format_of(path)?;
    let now = fs::read(path).map_err(|e| e.to_string())?;
    let audio = format::audio_range(kind, &now)?;
    if hex_sha256(&now[audio.clone()]) != entry.audio_sha256 {
        return Err("its audio has changed since the write, so there is nothing to go back to".into());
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
    let result = (|| {
        put(&temp, &rebuilt, meta.permissions().mode() & 0o7777).map_err(|e| e.to_string())?;
        if fs::read(&temp).map(|b| hex_sha256(&b)).ok().as_deref() != Some(entry.sha256.as_str()) {
            return Err("the rebuilt copy did not read back".to_string());
        }
        fs::rename(&temp, path).map_err(|e| format!("could not be put back: {e}"))?;
        sync_dir(path);
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

// ---- small parts ----------------------------------------------------------------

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

fn temp_beside(path: &Path) -> PathBuf {
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let tag: String = random_bytes::<4>().iter().map(|b| format!("{b:02x}")).collect();
    path.with_file_name(format!("{TEMP_PREFIX}{tag}{ext}"))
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
}
