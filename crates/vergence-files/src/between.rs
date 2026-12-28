//! Dragging between disks copies, as the Mac and Windows do: what comes off a
//! stick stays on it. On one disk a drag moves. Ctrl copies and Shift moves,
//! wherever it goes.
//!
//! Where the files are is known to the window they are dragged from, and what
//! a drop would do is asked of the one below the pointer, which sees only the
//! drag's kinds until the drop: so the disk goes along as a kind of its own.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use vergence_media::drives::{Mount, mounts};
use vergence_ui::{DROP_COPY, DROP_MOVE, DragKeys};

/// The kind that names a disk the files are on; no data.
const DISK_KIND: &str = "x-vergence/disk;";

/// The kinds that go along with `paths`: each disk they are on, once.
pub fn marks(paths: &[PathBuf]) -> Vec<(String, Vec<u8>)> {
    let table = mounts();
    let mut folders: Vec<&Path> = paths.iter().filter_map(|p| p.parent()).collect();
    folders.sort();
    folders.dedup();
    let mut disks: Vec<String> = folders.into_iter().filter_map(|f| disk_of(&table, f)).collect();
    disks.sort();
    disks.dedup();
    disks.into_iter().map(|d| (format!("{DISK_KIND}{d}"), Vec::new())).collect()
}

/// What dropping a drag of these kinds into `folder` does.
pub fn action(kinds: &[String], folder: &Path, keys: DragKeys) -> u8 {
    match keys {
        DragKeys { ctrl: true, .. } => DROP_COPY,
        DragKeys { shift: true, .. } => DROP_MOVE,
        _ => {
            let mut from = kinds.iter().filter_map(|k| k.strip_prefix(DISK_KIND)).peekable();
            // From a program that does not say where: as on one disk.
            let there = from.peek().and_then(|_| disk_lately(folder));
            if there.is_some_and(|there| from.any(|f| f != there)) { DROP_COPY } else { DROP_MOVE }
        }
    }
}

/// [`disk_of`], kept for a second: a drag asks at every move of the pointer.
fn disk_lately(folder: &Path) -> Option<String> {
    type Asked = (PathBuf, Instant, Option<String>);
    thread_local!(static LAST: RefCell<Option<Asked>> = const { RefCell::new(None) });
    LAST.with_borrow_mut(|last| match last {
        Some((f, at, disk)) if f == folder && at.elapsed() < Duration::from_secs(1) => disk.clone(),
        _ => {
            let disk = disk_of(&mounts(), folder);
            *last = Some((folder.to_path_buf(), Instant::now(), disk.clone()));
            disk
        }
    })
}

/// The disk a folder is on, by what is mounted there. Not by the number the
/// kernel gives a file system: the parts of one Btrfs or one ZFS pool have a
/// number each, and to the person they are one disk.
fn disk_of(table: &[Mount], folder: &Path) -> Option<String> {
    let folder = folder.canonicalize().ok()?;
    // The last of two at one place is the one seen.
    let m = table.iter().filter(|m| folder.starts_with(&m.at)).max_by_key(|m| m.at.components().count())?;
    Some(match m.kind.as_str() {
        "zfs" => m.what.split('/').next().unwrap_or_default().to_string(),
        _ if m.what.contains('/') => m.what.clone(),
        // "tmpfs" and its like are named alike wherever they are.
        _ => format!("{} {}", m.what, m.at.display()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(root: &Path, lines: &[(&str, &str, &str)]) -> Vec<Mount> {
        let mount = |(what, at, kind): &(&str, &str, &str)| {
            let at = if at.is_empty() { PathBuf::from("/") } else { root.join(at) };
            std::fs::create_dir_all(&at).unwrap();
            Mount { what: what.to_string(), at, kind: kind.to_string() }
        };
        lines.iter().map(mount).collect()
    }

    #[test]
    fn the_disk_a_folder_is_on() {
        let root = std::env::temp_dir().join(format!("vergence-between-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let t = table(
            &root,
            &[
                ("/dev/a2", "", "btrfs"),
                ("/dev/a2", "home", "btrfs"),
                ("pool/data", "data", "zfs"),
                ("pool/data/films", "data/films", "zfs"),
                ("/dev/b1", "media/STICK", "exfat"),
                ("nas:/share", "nas", "nfs4"),
                ("tmpfs", "tmp", "tmpfs"),
                ("tmpfs", "run", "tmpfs"),
            ],
        );
        std::fs::create_dir_all(root.join("media/STICK 2")).unwrap();
        let disk = |p: &str| disk_of(&t, &root.join(p)).unwrap();
        assert_eq!(disk("home"), disk("media"), "two parts of one Btrfs");
        assert_eq!(disk("data"), disk("data/films"), "two of one pool");
        assert_ne!(disk("home"), disk("media/STICK"));
        assert_eq!(disk("media/STICK 2"), "/dev/a2", "a name that begins the same");
        assert_eq!(disk("nas"), "nas:/share");
        assert_ne!(disk("tmp"), disk("run"));
        assert_eq!(disk_of(&t, &root.join("not there")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_drag_between_disks_copies() {
        let here = std::env::temp_dir();
        let same: Vec<String> = marks(&[here.join("a"), here.join("b")]).into_iter().map(|(k, _)| k).collect();
        assert_eq!(same.len(), 1, "one disk, said once");
        let other = vec!["text/uri-list".to_string(), format!("{DISK_KIND}/dev/another")];
        let both = [same.clone(), other.clone()].concat();
        let none = DragKeys::default();
        assert_eq!(action(&same, &here, none), DROP_MOVE);
        assert_eq!(action(&other, &here, none), DROP_COPY);
        assert_eq!(action(&both, &here, none), DROP_COPY, "some of them from another");
        assert_eq!(action(&["text/uri-list".into()], &here, none), DROP_MOVE, "not said");
        assert_eq!(action(&other, &here, DragKeys { shift: true, ctrl: false }), DROP_MOVE);
        assert_eq!(action(&same, &here, DragKeys { shift: false, ctrl: true }), DROP_COPY);
    }
}
