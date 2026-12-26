//! Where each window keeps its tabs for the next start.
//!
//! Every window has a place of its own among a person's state files: the
//! first one `navigate-tabs` (its tabs' histories beside it, in
//! `navigate-tabs.states`), another `navigate-tabs-1` and so on. A window
//! holds its place by a lock on a file beside it, which goes with the
//! process however it ends. So a start can tell what an open window is
//! keeping, which is that window's alone, from what a logout or a crash left,
//! which it gives back.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// The most places looked at.
const MOST: usize = 256;

/// A window's place. Another's may be taken once this is dropped.
#[derive(Debug)]
pub struct Kept {
    /// Its number: 0 for the first window's.
    number: usize,
    /// The session file: each tab's address (session_text).
    pub tabs: PathBuf,
    /// The folder of the tabs' histories.
    pub states: PathBuf,
    _lock: File,
}

impl Kept {
    fn paths(dir: &Path, number: usize) -> (PathBuf, PathBuf, PathBuf) {
        let name = if number == 0 { "navigate-tabs".to_string() } else { format!("navigate-tabs-{number}") };
        (dir.join(&name), dir.join(format!("{name}.states")), dir.join(format!("{name}.lock")))
    }

    /// The place `number`, unless a window holds it (then the session that
    /// window is in, as it wrote it).
    fn take(dir: &Path, number: usize, session: &str) -> Result<Kept, Option<String>> {
        let (tabs, states, lock) = Kept::paths(dir, number);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(lock)
            .map_err(|_| None)?;
        if file.try_lock().is_err() {
            let mut holder = String::new();
            let _ = file.take(200).read_to_string(&mut holder);
            return Err(Some(holder));
        }
        let _ = file.set_len(0).and_then(|()| file.rewind()).and_then(|()| file.write_all(session.as_bytes()));
        Ok(Kept { number, tabs, states, _lock: file })
    }

    /// A place for a window just started in `session`: the first, whose tabs
    /// it may give back; else, and for a `fresh` one (New Window), one that
    /// nothing is kept in. None: no place could be had (nothing is kept).
    pub fn claim(dir: &Path, session: &str, fresh: bool) -> Option<Kept> {
        std::fs::create_dir_all(dir).ok()?;
        if !fresh {
            // A session just ended may still be closing its windows: what
            // they keep is this start's to give back, so it waits a little.
            for _ in 0..50 {
                match Kept::take(dir, 0, session) {
                    Ok(k) => return Some(k),
                    Err(Some(holder)) if holder != session => {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    Err(_) => break,
                }
            }
        }
        (0..MOST).filter_map(|n| Kept::take(dir, n, session).ok()).find(|k| !k.tabs.exists())
    }

    /// Whether it is the first window's.
    pub fn first(&self) -> bool {
        self.number == 0
    }

    /// What windows no longer open left: ended with their session, or by a
    /// crash. Never what an open one keeps.
    pub fn left(dir: &Path, session: &str) -> Vec<Kept> {
        (1..MOST).filter(|n| Kept::paths(dir, *n).0.exists()).filter_map(|n| Kept::take(dir, n, session).ok()).collect()
    }

    /// Nothing is kept here any more.
    pub fn forget(&self) {
        let _ = std::fs::remove_file(&self.tabs);
        self.forget_states();
    }

    /// The tabs' histories go, their addresses stay.
    pub fn forget_states(&self) {
        let _ = std::fs::remove_dir_all(&self.states);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("navigate-kept-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn each_window_keeps_its_own() {
        let d = dir("own");
        let a = Kept::claim(&d, "s", false).unwrap();
        assert!(a.first());
        std::fs::write(&a.tabs, "front 0\nhttps://a/\n").unwrap();
        // New Window, and a second plain start: places of their own.
        let b = Kept::claim(&d, "s", true).unwrap();
        std::fs::write(&b.tabs, "front 0\nhttps://b/\n").unwrap();
        let c = Kept::claim(&d, "s", false).unwrap();
        assert!(!b.first() && !c.first() && b.tabs != c.tabs);
        assert!(Kept::left(&d, "s").is_empty(), "an open window's is not given away");
        b.forget();
        assert!(a.tabs.exists() && !b.tabs.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_a_crash_left_is_found_and_no_new_window_takes_its_place() {
        let d = dir("left");
        let (a, b) = (Kept::claim(&d, "s", false).unwrap(), Kept::claim(&d, "s", true).unwrap());
        std::fs::write(&a.tabs, "a").unwrap();
        std::fs::write(&b.tabs, "b").unwrap();
        let of_b = b.tabs.clone();
        drop((a, b));
        let fresh = Kept::claim(&d, "s", true).unwrap();
        assert!(!fresh.tabs.exists(), "a new window writes over nothing kept");
        let again = Kept::claim(&d, "s", false).unwrap();
        assert!(again.first() && again.tabs.exists());
        let left = Kept::left(&d, "s");
        assert_eq!(left.iter().map(|k| k.tabs.clone()).collect::<Vec<_>>(), [of_b]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_start_waits_for_the_last_sessions_window_to_go() {
        let d = dir("wait");
        let old = Kept::claim(&d, "last", false).unwrap();
        std::fs::write(&old.tabs, "kept").unwrap();
        let ending = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(old);
        });
        assert!(Kept::claim(&d, "new", false).unwrap().first());
        ending.join().unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }
}
