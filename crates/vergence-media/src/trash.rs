//! The trash on a drive people pull out: what was thrown away there stays there,
//! in the folder the freedesktop standard names (`.Trash-1000` at the drive's
//! top, by the person's number), as other Linux desktops keep it. It is not
//! hidden from Windows and macOS on purpose: it takes up room there, and seen
//! it can be deleted there.
//!
//! Used by FileView, which throws away, puts back and empties, and by the server,
//! which says what is left on a drive that is ejected. What a drive holds may
//! come from anyone: a link in the folder's place is not followed.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn me() -> u32 {
    unsafe extern "C" {
        fn getuid() -> u32;
    }
    // SAFETY: getuid has no arguments and cannot fail.
    unsafe { getuid() }
}

/// Where the person's trash is, or would be, on the drive mounted at `top`.
pub fn place(top: &Path) -> PathBuf {
    top.join(format!(".Trash-{}", me()))
}

/// A folder, not a link to one, and ours. A file system that keeps no owners
/// gives everything on it the same one.
fn ours(dir: &Path, top: &Path) -> bool {
    let (Ok(m), Ok(t)) = (dir.symlink_metadata(), top.metadata()) else { return false };
    m.is_dir() && (m.uid() == me() || m.uid() == t.uid())
}

/// The person's trash on the drive mounted at `top`, if it has one.
pub fn at(top: &Path) -> Option<PathBuf> {
    let dir = place(top);
    [dir.clone(), dir.join("files"), dir.join("info")].iter().all(|d| ours(d, top)).then_some(dir)
}

/// The same, made if it was not there.
pub fn make(top: &Path) -> io::Result<PathBuf> {
    let dir = place(top);
    for d in [dir.clone(), dir.join("files"), dir.join("info")] {
        match fs::DirBuilder::new().mode(0o700).create(&d) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ if !ours(&d, top) => return Err(io::Error::other(format!("{} is not a folder of yours", d.display()))),
            _ => {}
        }
    }
    Ok(dir)
}

/// Whether the trash at `dir` holds anything.
pub fn any(dir: &Path) -> bool {
    fs::read_dir(dir.join("files")).is_ok_and(|mut all| all.next().is_some())
}

/// The bytes the trash at `dir` holds; None if they are not counted by `until`.
pub fn size(dir: &Path, until: Instant) -> Option<u64> {
    fn add(dir: &Path, until: Instant, sum: &mut u64) -> bool {
        fs::read_dir(dir).into_iter().flatten().flatten().all(|e| {
            let Ok(m) = e.path().symlink_metadata() else { return true };
            if m.is_dir() {
                return add(&e.path(), until, sum);
            }
            *sum += m.len();
            Instant::now() < until
        })
    }
    let mut sum = 0;
    add(&dir.join("files"), until, &mut sum).then_some(sum)
}

/// Empties the trash at `dir`: how many of its items could not be deleted.
pub fn empty(dir: &Path) -> usize {
    let mut stay = 0;
    for e in fs::read_dir(dir.join("files")).into_iter().flatten().flatten() {
        let mut info = e.file_name();
        info.push(".trashinfo");
        match remove_tree(&e.path()) {
            Ok(()) => drop(fs::remove_file(dir.join("info").join(info))),
            Err(_) => stay += 1,
        }
    }
    tidy(dir);
    stay
}

/// An empty trash taken off its drive, with what is left of others' notes in it.
pub fn tidy(dir: &Path) {
    if any(dir) {
        return;
    }
    let _ = remove_tree(&dir.join("info"));
    let _ = fs::remove_file(dir.join("directorysizes"));
    let _ = fs::remove_dir(dir.join("files"));
    let _ = fs::remove_dir(dir);
}

/// Removes a file, a link, or a folder and all in it, the person's own
/// read-only folders in it too (a package cache's: nothing can be taken out
/// of one as it is).
pub fn remove_tree(p: &Path) -> io::Result<()> {
    fn open_all(dir: &Path) {
        let Ok(m) = dir.symlink_metadata() else { return };
        if m.is_dir() {
            open_up(dir, &m);
            fs::read_dir(dir).into_iter().flatten().flatten().for_each(|e| open_all(&e.path()));
        }
    }
    let m = p.symlink_metadata()?;
    if !m.is_dir() {
        return fs::remove_file(p);
    }
    match fs::remove_dir_all(p) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            open_all(p);
            fs::remove_dir_all(p)
        }
        r => r,
    }
}

/// A folder of the person's own made one they can take things out of.
/// Refused for someone else's: what follows then says why.
pub fn open_up(dir: &Path, m: &fs::Metadata) {
    let mode = m.permissions().mode();
    if mode & 0o700 != 0o700 {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(mode | 0o700));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn drive(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-media-trash-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_trash_is_made_measured_and_emptied_off_the_drive() {
        let top = drive("whole");
        assert_eq!(at(&top), None);
        let dir = make(&top).unwrap();
        assert_eq!((at(&top), make(&top).unwrap()), (Some(dir.clone()), dir.clone()));
        assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        assert!(!any(&dir));
        fs::create_dir_all(dir.join("files/film/ro")).unwrap();
        fs::write(dir.join("files/film/ro/a"), [0; 700]).unwrap();
        fs::write(dir.join("files/b"), [0; 300]).unwrap();
        fs::write(dir.join("info/b.trashinfo"), "x").unwrap();
        fs::set_permissions(dir.join("files/film/ro"), fs::Permissions::from_mode(0o555)).unwrap();
        assert!(any(&dir));
        assert_eq!(size(&dir, Instant::now() + Duration::from_secs(60)), Some(1000));
        assert_eq!(size(&dir, Instant::now()), None, "no time to count");
        assert_eq!(empty(&dir), 0);
        assert_eq!(fs::read_dir(&top).unwrap().count(), 0, "nothing of it is left");
        fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_link_in_its_place_is_not_followed() {
        let (top, other) = (drive("link"), drive("other"));
        make(&other).unwrap();
        std::os::unix::fs::symlink(place(&other), place(&top)).unwrap();
        assert_eq!(at(&top), None);
        assert!(make(&top).is_err());
        fs::remove_file(place(&top)).unwrap();
        fs::create_dir(place(&top)).unwrap();
        std::os::unix::fs::symlink(place(&other).join("files"), place(&top).join("files")).unwrap();
        assert!(make(&top).is_err() && at(&top).is_none());
        fs::remove_dir_all(&top).unwrap();
        fs::remove_dir_all(&other).unwrap();
    }
}
