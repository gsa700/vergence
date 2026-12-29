//! Drives and mounting in FileView's window: a disk's free space (`df -kP`),
//! whether the folder shown can be ejected, a drive let go of, a disk image
//! mounted. The drive list's changes are watched in watch.rs. The window
//! itself is in main.rs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vergence_ui::MenuLine;
use vergence_widgets::files;

use crate::{Showing, Viewer, home};

/// The free bytes of the file system `dir` is on, from `df -kP` (as
/// vergence-sysinfo reads file systems, on Linux and FreeBSD alike).
pub(crate) fn df_free(dir: &Path) -> Option<u64> {
    let out = std::process::Command::new("df").arg("-kP").arg(dir).stderr(std::process::Stdio::null()).output().ok()?;
    parse_df_free(&String::from_utf8_lossy(&out.stdout))
}

/// `df -kP`'s second line: Filesystem, 1024-blocks, Used, Available, ... ;
/// the Available column in bytes.
pub(crate) fn parse_df_free(text: &str) -> Option<u64> {
    let line = text.lines().nth(1)?;
    let kb: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
    Some(kb * 1024)
}

/// A drive being let go of on a worker, and the answer once it comes
/// (whether the server told the person itself, or why not).
pub(crate) struct Ejecting {
    path: PathBuf,
    name: String,
    image: bool,
    answer: Arc<Mutex<Option<Result<bool, String>>>>,
}

/// A drive's own line for its trash, with what it takes up; None if it holds
/// nothing, or does not answer in time.
pub(crate) fn empty_line(top: &Path) -> Option<MenuLine> {
    let (top, wait) = (top.to_path_buf(), crate::tab::READ_WAIT);
    // Less than is waited for: what is not all counted has no size.
    let (_, size) = crate::tab::within(wait, move || crate::ops::drive_holds(&top, wait / 2)).flatten()?;
    let size = size.map(|s| format!(" ({})", files::size_words(s))).unwrap_or_default();
    Some(MenuLine::item(crate::commands::cmd::EMPTY_DRIVE, &format!("Empty Trash on This Drive{size}…"), ""))
}

fn ejecting_words(name: &str) -> String {
    format!("Ejecting “{name}”…")
}

/// The free space of the disks, by disk, so that two folders on one agree.
#[derive(Default)]
pub(crate) struct Free {
    disks: HashMap<PathBuf, u64>,
    bytes: HashMap<u64, u64>,
    /// Being read now, and asked for again since.
    asked: HashSet<PathBuf>,
    again: HashSet<PathBuf>,
    /// It reads otherwise than the last time, and is not drawn yet.
    changed: bool,
}

/// How often it is read while files are written, and how long after the last
/// is told of. Never for a new number alone: on a disk in use there always is one.
pub(crate) const FREE_AGAIN: Duration = Duration::from_secs(3);

impl Free {
    fn of(&self, dir: &Path) -> Option<u64> {
        self.bytes.get(self.disks.get(dir)?).copied()
    }

    fn told(&mut self, dir: &Path, disk: Option<u64>, free: Option<u64>) {
        let (Some(disk), Some(free)) = (disk, free) else {
            self.changed |= self.disks.remove(dir).is_some();
            return;
        };
        let before = self.of(dir);
        self.disks.insert(dir.to_path_buf(), disk);
        self.bytes.insert(disk, free);
        self.changed |= before.map(files::size_words) != Some(files::size_words(free));
    }
}

impl Viewer {
    /// Mounts a disk image on a worker, as a USB drive is (files milestone 3);
    /// once mounted it shows under Locations, with no tab of its own (watch.rs).
    pub(crate) fn mount_image(&mut self, p: PathBuf) {
        if self.mounting.is_some() {
            return;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let answer: Arc<Mutex<Option<Result<PathBuf, String>>>> = Arc::default();
        let (a, waker) = (answer.clone(), self.thumb_waker.clone());
        std::thread::spawn(move || {
            let r = files::mount_image(&p);
            *a.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            if let Some(w) = waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                w.wake();
            }
        });
        // The desktop would say it in a window: its icon appearing is enough.
        if !self.on_desktop {
            self.notice = Some(format!("Mounting “{name}”…"));
        }
        self.mounting = Some((name, answer));
    }

    /// Lets go of a drive on a worker: what was copied to it is written first,
    /// which on a slow stick is minutes. The answer is taken in
    /// [`Viewer::ejects_answered`].
    pub(crate) fn eject(&mut self, p: PathBuf, name: String) {
        if self.ejecting.iter().any(|e| e.path == p) {
            return;
        }
        // Tabs on it go home first: on FreeBSD a look into the folder after
        // the eject would have the automounter mount it again.
        for t in self.tabs.iter_mut().filter(|t| t.dir().is_some_and(|d| d.starts_with(&p))) {
            t.go(Showing::Folder(home()));
        }
        let image = files::is_image_mount(&p);
        let answer: Arc<Mutex<Option<Result<bool, String>>>> = Arc::default();
        let (a, waker, path) = (answer.clone(), self.thumb_waker.clone(), p.clone());
        std::thread::spawn(move || {
            let r = files::eject(&path);
            *a.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            if let Some(w) = waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                w.wake();
            }
        });
        self.notice = (!self.on_desktop).then(|| ejecting_words(&name));
        self.ejecting.push(Ejecting { path: p, name, image, answer });
    }

    /// Whether this drive is being let go of: the system has it no more, and
    /// what was copied to it is still being written.
    pub(crate) fn finishing(&self, p: &Path) -> bool {
        self.ejecting.iter().any(|e| e.path == p)
    }

    /// Those of the drives being let go of that are in no list by now. They
    /// stay where they were until they can be pulled out: gone from the
    /// sidebar, they would seem ready for that.
    pub(crate) fn still_finishing(&self, listed: &[files::Place]) -> Vec<files::Place> {
        let here = |p: &Path| listed.iter().any(|x| x.path.as_deref() == Some(p));
        let left = self.ejecting.iter().filter(|e| !here(&e.path));
        left.map(|e| files::Place { name: e.name.clone(), path: Some(e.path.clone()), network: false }).collect()
    }

    /// The ejects that have ended: those done go into `ejected`, for the
    /// desktop; one that could not be is said. True if any ended.
    pub(crate) fn ejects_answered(&mut self) -> bool {
        let mut ended = Vec::new();
        self.ejecting.retain(|e| match e.answer.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(r) => {
                ended.push((e.path.clone(), e.name.clone(), e.image, r));
                false
            }
            None => true,
        });
        let any = !ended.is_empty();
        for (path, name, image, r) in ended {
            match r {
                Ok(told) => {
                    // A drive: safe to pull out (the server says so itself when it
                    // ejected); a disk image: put away, nothing to say.
                    if !image && !told {
                        crate::notify(&format!("Safe to remove “{name}”"), "The drive can be pulled out now.");
                    }
                    if self.notice.as_ref() == Some(&ejecting_words(&name)) {
                        self.notice = None;
                    }
                    *self.ejectable.borrow_mut() = None;
                    self.ejected.push(path);
                }
                Err(why) => self.notice = Some(format!("“{name}” could not be ejected: {why}")),
            }
        }
        any
    }

    /// The free space of the disk the front folder is on, as last read; read
    /// again when another folder comes to the front.
    pub(crate) fn free_here(&self) -> Option<u64> {
        let dir = self.here()?;
        if self.free_for.borrow().as_ref() != Some(&dir) {
            *self.free_for.borrow_mut() = Some(dir.clone());
            self.free_again();
        }
        self.free.lock().unwrap_or_else(|e| e.into_inner()).of(&dir)
    }

    /// Reads it again, on a worker: something was written or removed. Not
    /// while a disk has yet to answer the last time, which may be never.
    pub(crate) fn free_again(&self) {
        let Some(dir) = self.here().filter(|_| !self.trash_window && !self.on_desktop) else { return };
        self.free_at.set(Some(Instant::now()));
        {
            let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
            if !free.asked.insert(dir.clone()) {
                free.again.insert(dir);
                return;
            }
        }
        let (free, waker) = (self.free.clone(), self.thumb_waker.clone());
        std::thread::spawn(move || {
            loop {
                let disk = std::fs::metadata(&dir).ok().map(|m| std::os::unix::fs::MetadataExt::dev(&m));
                let n = df_free(&dir);
                let mut f = free.lock().unwrap_or_else(|e| e.into_inner());
                f.told(&dir, disk, n);
                // Asked meanwhile: what it said may be from before that.
                if !f.again.remove(&dir) {
                    f.asked.remove(&dir);
                    break;
                }
            }
            if let Some(w) = waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                w.wake();
            }
        });
    }

    /// The same while a job runs, every few seconds.
    pub(crate) fn free_while_working(&self) {
        if self.free_at.get().is_none_or(|at| at.elapsed() >= FREE_AGAIN) {
            self.free_again();
        }
    }

    /// Whether another number has come, to be drawn.
    pub(crate) fn free_changed(&self) -> bool {
        std::mem::take(&mut self.free.lock().unwrap_or_else(|e| e.into_inner()).changed)
    }

    /// Whether the folder shown can be ejected (asked of the mount table
    /// once per folder).
    pub(crate) fn here_ejectable(&self) -> bool {
        let Some(here) = self.here() else { return false };
        if let Some((p, e)) = self.ejectable.borrow().as_ref()
            && *p == here
        {
            return *e;
        }
        let e = files::ejectable(&here);
        *self.ejectable.borrow_mut() = Some((here, e));
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_folders_on_one_disk_have_the_same_free_space() {
        let (a, b, c) = (Path::new("/stick/a"), Path::new("/stick/b"), Path::new("/home"));
        let mut f = Free::default();
        f.told(a, Some(1), Some(500));
        f.told(b, Some(1), Some(400));
        f.told(c, Some(2), Some(9));
        assert!(std::mem::take(&mut f.changed));
        f.told(b, Some(1), Some(400));
        assert!(!f.changed, "the same again");
        f.told(b, Some(1), Some(400_000_000));
        assert!(std::mem::take(&mut f.changed));
        f.told(b, Some(1), Some(400_004_096));
        assert!(!f.changed, "it reads the same");
        f.told(b, Some(1), Some(400));
        assert_eq!((f.of(a), f.of(b), f.of(c)), (Some(400), Some(400), Some(9)));
        // Another stick in its place, and one that is gone.
        f.told(a, Some(3), Some(700));
        assert_eq!((f.of(a), f.of(b)), (Some(700), Some(400)));
        f.told(b, None, None);
        assert_eq!(f.of(b), None);
    }
}
