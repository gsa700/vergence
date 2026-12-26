//! Being told when files or folders change, instead of looking on a timer:
//! a program left alone wakes for nothing (app-check's APP-5). Edit and
//! Reader watch the files they show, FileView the folder it shows.
//!
//! On Linux, inotify, on each folder named and on the folder of each file
//! named (an editor that saves by writing a new file and renaming it over
//! the old one leaves a watch on the file itself watching nothing), and,
//! for a link, on the folder of the file it leads to. Where
//! nothing can tell (a network file system, where changes made on other
//! machines go untold; a system without inotify, FreeBSD for now: kqueue
//! needs a descriptor per file), [`Watch::start`] gives None, and the
//! program looks on a slow timer ([`LOOK_EVERY`]) instead.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How often a program looks for itself at what no watch covers.
pub const LOOK_EVERY: Duration = Duration::from_secs(60);

/// Files and folders watched: `wake` is called when one of them changes,
/// and [`Watch::take_changed`] says so once. Dropped, the watching stops.
pub struct Watch {
    changed: Arc<AtomicBool>,
    /// Written to when dropped: the thread waits on it beside the watch,
    /// so it ends at once without waking now and then to ask.
    stop: Option<std::fs::File>,
    /// Each path named, and the file or folder it led to at the start.
    led: Vec<(PathBuf, Option<PathBuf>)>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        // Closing the write end is what the thread hears.
        self.stop.take();
    }
}

impl Watch {
    /// Watches `paths`: each a folder (a name in it made, gone, renamed or
    /// written) or a file (written, replaced, gone). None where they cannot
    /// all be watched (see the module's notes): the caller looks every
    /// [`LOOK_EVERY`].
    pub fn start(paths: &[PathBuf], wake: impl Fn() + Send + 'static) -> Option<Watch> {
        if paths.is_empty() || paths.iter().any(|p| is_network(p)) {
            return None;
        }
        let led = paths.iter().map(|p| (p.clone(), p.canonicalize().ok())).collect();
        // A linked file is written where it is kept: nothing changes beside the link.
        let linked = paths.iter().filter(|p| p.is_symlink() && !p.is_dir()).filter_map(|p| p.canonicalize().ok());
        let paths: Vec<PathBuf> = paths.iter().cloned().chain(linked).collect();
        let mut watch = imp::start(&paths, Box::new(wake))?;
        watch.led = led;
        Some(watch)
    }

    /// Whether a path leads to another file now than when this was started (a
    /// link pointed elsewhere): what is written there is not told of, so the
    /// watch is to be started again. One that leads nowhere for now is not.
    pub fn leads_elsewhere(&self) -> bool {
        self.led.iter().any(|(p, was)| p.canonicalize().is_ok_and(|now| Some(&now) != was.as_ref()))
    }

    /// Whether something watched changed since this was last asked.
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::SeqCst)
    }
}

/// Whether `path` (or, for a file not there, its folder) is on a network
/// file system (NFS, SMB/CIFS, a FUSE mount such as sshfs), where changes
/// made on other machines are not told.
pub fn is_network(path: &Path) -> bool {
    let at = if path.exists() { path } else { path.parent().unwrap_or(path) };
    imp::fs_type(at).is_some_and(|t| matches!(t, 0x6969 | 0xFF53_4D42 | 0xFE53_4D42 | 0x6573_5546 | 0x517B))
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::collections::HashMap;
    use std::ffi::{CString, OsString};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;

    unsafe extern "C" {
        fn inotify_init1(flags: i32) -> i32;
        fn inotify_add_watch(fd: i32, path: *const std::ffi::c_char, mask: u32) -> i32;
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
        fn pipe2(fds: *mut i32, flags: i32) -> i32;
        fn statfs(path: *const std::ffi::c_char, buf: *mut u8) -> i32;
    }

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    const CLOEXEC: i32 = 0o2000000;
    const IN_MODIFY: u32 = 0x2;
    const IN_ATTRIB: u32 = 0x4;
    const IN_CLOSE_WRITE: u32 = 0x8;
    const IN_MOVED_FROM: u32 = 0x40;
    const IN_MOVED_TO: u32 = 0x80;
    const IN_CREATE: u32 = 0x100;
    const IN_DELETE: u32 = 0x200;
    const IN_DELETE_SELF: u32 = 0x400;
    const IN_MOVE_SELF: u32 = 0x800;
    const IN_Q_OVERFLOW: u32 = 0x4000;
    const MASK: u32 = IN_MODIFY
        | IN_ATTRIB
        | IN_CLOSE_WRITE
        | IN_MOVED_FROM
        | IN_MOVED_TO
        | IN_CREATE
        | IN_DELETE
        | IN_DELETE_SELF
        | IN_MOVE_SELF;

    pub fn fs_type(path: &Path) -> Option<i64> {
        let c = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut buf = [0u8; 256];
        // SAFETY: statfs(2) fills at most sizeof(struct statfs) (120 bytes on
        // x86_64 and aarch64) of our 256; f_type is its first field, a long.
        (unsafe { statfs(c.as_ptr(), buf.as_mut_ptr()) } == 0)
            .then(|| i64::from_ne_bytes(buf[..8].try_into().unwrap_or([0; 8])))
    }

    /// What a watch on a folder is for: the whole folder, or some names in it.
    enum For {
        All,
        Names(Vec<OsString>),
    }

    pub fn start(paths: &[PathBuf], wake: Box<dyn Fn() + Send>) -> Option<Watch> {
        // SAFETY: inotify_init1(2), no memory passed.
        let raw = unsafe { inotify_init1(CLOEXEC) };
        if raw < 0 {
            return None;
        }
        // SAFETY: the descriptor is ours and handed to this File alone.
        let mut inotify = unsafe { std::fs::File::from_raw_fd(raw) };
        // Folders by what they are watched for: a folder named is watched
        // whole; a file, by its name in its folder.
        let mut wanted: Vec<(PathBuf, For)> = Vec::new();
        for p in paths {
            let (dir, name) = if p.is_dir() {
                (p.clone(), None)
            } else {
                (p.parent().filter(|d| !d.as_os_str().is_empty())?.to_path_buf(), Some(p.file_name()?.to_owned()))
            };
            match (wanted.iter_mut().find(|(d, _)| *d == dir), name) {
                (Some((_, f)), None) => *f = For::All,
                (Some((_, For::Names(n))), Some(name)) => n.push(name),
                (Some((_, For::All)), Some(_)) => {}
                (None, None) => wanted.push((dir, For::All)),
                (None, Some(name)) => wanted.push((dir, For::Names(vec![name]))),
            }
        }
        let mut watched: HashMap<i32, For> = HashMap::new();
        for (dir, f) in wanted {
            let c = CString::new(dir.as_os_str().as_bytes()).ok()?;
            // SAFETY: inotify_add_watch(2) on our descriptor with a valid C string.
            let wd = unsafe { inotify_add_watch(raw, c.as_ptr(), MASK) };
            if wd < 0 {
                return None;
            }
            // The same folder by another name has the same number.
            match (watched.remove(&wd), f) {
                (Some(For::Names(mut had)), For::Names(more)) => {
                    had.extend(more);
                    watched.insert(wd, For::Names(had));
                }
                (Some(For::All), _) => {
                    watched.insert(wd, For::All);
                }
                (_, f) => {
                    watched.insert(wd, f);
                }
            }
        }
        let mut ends = [-1i32; 2];
        // SAFETY: pipe2(2) writes two descriptors into our array.
        if unsafe { pipe2(ends.as_mut_ptr(), CLOEXEC) } != 0 {
            return None;
        }
        // SAFETY: both ends are new and ours, each handed to one File.
        let (stop_read, stop_write) =
            unsafe { (std::fs::File::from_raw_fd(ends[0]), std::fs::File::from_raw_fd(ends[1])) };
        let changed = Arc::new(AtomicBool::new(false));
        let c = changed.clone();
        std::thread::Builder::new()
            .name("watch".into())
            .spawn(move || {
                use std::io::Read;
                let mut buf = vec![0u8; 16 << 10];
                loop {
                    let mut fds = [
                        PollFd { fd: inotify.as_raw_fd(), events: 1, revents: 0 },
                        PollFd { fd: stop_read.as_raw_fd(), events: 1, revents: 0 },
                    ];
                    // SAFETY: poll(2) on two pollfds of ours, with no timeout:
                    // the stop pipe ends the wait.
                    let ready = unsafe { poll(fds.as_mut_ptr(), 2, -1) };
                    if ready < 0 {
                        if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                            continue;
                        }
                        return;
                    }
                    // The Watch dropped (its end closed) or anything else on the pipe.
                    if fds[1].revents != 0 {
                        return;
                    }
                    if fds[0].revents == 0 {
                        continue;
                    }
                    let n = match inotify.read(&mut buf) {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let mut told = false;
                    let mut at = 0usize;
                    while at + 16 <= n {
                        let field = |i: usize| u32::from_ne_bytes(buf[at + i..at + i + 4].try_into().unwrap_or([0; 4]));
                        let (wd, mask, len) = (field(0) as i32, field(4), field(12) as usize);
                        let name_bytes = &buf[at + 16..(at + 16 + len).min(n)];
                        let end = name_bytes.iter().position(|b| *b == 0).unwrap_or(name_bytes.len());
                        let name = std::ffi::OsStr::from_bytes(&name_bytes[..end]);
                        at += 16 + len;
                        told |= mask & (IN_Q_OVERFLOW | IN_DELETE_SELF | IN_MOVE_SELF) != 0
                            || match watched.get(&wd) {
                                Some(For::All) => true,
                                Some(For::Names(names)) => names.iter().any(|n| n == name),
                                None => false,
                            };
                    }
                    if told {
                        c.store(true, Ordering::SeqCst);
                        wake();
                    }
                }
            })
            .ok()?;
        Some(Watch { changed, stop: Some(stop_write), led: Vec::new() })
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;

    pub fn fs_type(_path: &Path) -> Option<i64> {
        None
    }

    pub fn start(_paths: &[PathBuf], _wake: Box<dyn Fn() + Send>) -> Option<Watch> {
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_file_written_or_replaced_is_told() {
        let d = dir("file");
        let f = d.join("notes.txt");
        std::fs::write(&f, "one").unwrap();
        let (tx, rx) = mpsc::channel();
        let w = Watch::start(std::slice::from_ref(&f), move || {
            let _ = tx.send(());
        })
        .expect("a watch");
        std::fs::write(d.join("other.txt"), "x").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "another file in its folder: nothing");
        assert!(!w.take_changed());
        std::fs::write(&f, "two").unwrap();
        rx.recv_timeout(Duration::from_secs(2)).expect("written: told");
        assert!(w.take_changed());
        assert!(!w.take_changed(), "told once");
        // Saved the way many editors save: a new file renamed over it.
        std::fs::write(d.join(".notes.tmp"), "three").unwrap();
        std::fs::rename(d.join(".notes.tmp"), &f).unwrap();
        rx.recv_timeout(Duration::from_secs(2)).expect("replaced: told");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_linked_file_written_where_it_is_kept_is_told() {
        let (d, kept) = (dir("link"), dir("link-kept"));
        std::fs::write(kept.join("notes.txt"), "one").unwrap();
        std::fs::write(kept.join("plain.txt"), "one").unwrap();
        std::os::unix::fs::symlink(kept.join("notes.txt"), d.join("shown.txt")).unwrap();
        // The folder it is kept in, by another name, for another file.
        std::os::unix::fs::symlink(&kept, d.join("folder")).unwrap();
        let (tx, rx) = mpsc::channel();
        let _w = Watch::start(&[d.join("folder/plain.txt"), d.join("shown.txt")], move || {
            let _ = tx.send(());
        })
        .expect("a watch");
        for name in ["notes.txt", "plain.txt"] {
            std::fs::write(kept.join(name), "two").unwrap();
            rx.recv_timeout(Duration::from_secs(2)).expect(name);
            while rx.recv_timeout(Duration::from_millis(100)).is_ok() {}
        }
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&kept);
    }

    #[test]
    fn a_link_led_elsewhere_is_told_from_one_as_it_was() {
        let d = dir("elsewhere");
        for n in ["one", "two"] {
            std::fs::write(d.join(n), n).unwrap();
        }
        let link = d.join("link");
        std::os::unix::fs::symlink("one", &link).unwrap();
        let w = Watch::start(&[link.clone(), d.join("two")], || {}).expect("a watch");
        std::fs::write(d.join("one"), "changed").unwrap();
        assert!(!w.leads_elsewhere());
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("two", &link).unwrap();
        assert!(w.leads_elsewhere());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_folder_s_names_changing_is_told() {
        let d = dir("folder");
        let (tx, rx) = mpsc::channel();
        let w = Watch::start(std::slice::from_ref(&d), move || {
            let _ = tx.send(());
        })
        .expect("a watch");
        std::fs::write(d.join("new.txt"), "x").unwrap();
        rx.recv_timeout(Duration::from_secs(2)).expect("a file made: told");
        assert!(w.take_changed());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn dropped_it_stops_at_once() {
        let d = dir("drop");
        let w = Watch::start(std::slice::from_ref(&d), || {}).expect("a watch");
        // The thread holds the other handle on `changed` until it ends.
        let changed = w.changed.clone();
        drop(w);
        let mut gone = false;
        for _ in 0..100 {
            if Arc::strong_count(&changed) == 1 {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(gone, "the watching thread ended");
        let _ = std::fs::remove_dir_all(&d);
    }
}
