//! A download on its way to a drive people pull out.
//!
//! It cannot wait for its turn to write there, nor go slower: the site sends
//! as it sends, and two writers at once make a stick many times slower. So it
//! is kept on the computer while it comes, and copied to the drive when its
//! turn is there. With no room for that it goes straight to the drive.
//!
//! Either way it is there only once the drive has it, not when the system has
//! taken it to write later.
//!
//! Nothing here knows of WebKit or of the list: files, and a thread.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vergence_media::drives;

/// What stays free on the computer when a download is kept there on its way.
const SPARE: u64 = 1 << 30;
/// What a download whose length the site does not say is taken to need.
const UNSAID: u64 = 4 << 30;
/// How much is sent to the drive at a time.
const PIECE: u64 = 8 << 20;

/// A drive people pull out: the whole disk as the system names it ("sdb"),
/// and its name for them.
#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub disk: String,
    pub name: String,
}

/// The drive people pull out that a file saved at `to` is on, if it is one.
pub fn drive_of(to: &Path) -> Option<Drive> {
    use std::os::unix::fs::MetadataExt;
    let dir = to.parent()?;
    let disk = drives::removable_disk(dir.metadata().ok()?.dev())?;
    let all = drives::scan();
    let on = all.iter().filter(|d| dir.starts_with(&d.path)).max_by_key(|d| d.path.len());
    let name = on.map_or_else(|| disk.clone(), |d| d.name.clone());
    Some(Drive { disk, name })
}

/// Where in `dir` a download is kept on its way, if there is room for it
/// (`length`: 0 where the site does not say).
pub fn place(dir: &Path, number: u32, length: u64) -> Option<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).ok()?;
    let needs = if length == 0 { UNSAID } else { length };
    let room = drives::room(dir)?;
    (room >= needs.saturating_add(SPARE)).then(|| dir.join(format!("{}-{number}", std::process::id())))
}

/// What services that ended left in `dir` removed. Another session's may be
/// at work there.
pub fn clear_left(dir: &Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let pid = name.to_str().and_then(|n| n.split_once('-')).and_then(|(pid, _)| pid.parse::<u32>().ok());
        let Some(pid) = pid else { continue };
        if pid == std::process::id() || !Path::new("/proc").join(pid.to_string()).exists() {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Whether less came than the site said it would send (`length`; 0: it did
/// not say): WebKit takes a connection that breaks off for the end of the
/// file. Sent packed, a file may be a little shorter than what was sent.
pub fn cut_off(at: &Path, length: u64) -> bool {
    let came = at.metadata().map_or(0, |m| m.len());
    came.saturating_add(1024 + length / 1000) < length
}

/// How far the work on the drive is, shared with its thread.
#[derive(Debug, Default)]
pub struct Work {
    pub stop: AtomicBool,
    pub done: AtomicU64,
    pub total: AtomicU64,
    /// All is copied, and the drive is still writing.
    pub finishing: AtomicBool,
    pub end: Mutex<Option<End>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// On the drive, at this path.
    There(PathBuf),
    Stopped,
    /// Why, as the end of a sentence; or the drive is gone.
    Failed(String),
    PulledOut,
}

/// Puts a download on its drive, on a thread of its own: `held` copied to
/// `to`, or, saved there already, what is still to be written. `ours` is
/// given the file before it is called whole. `replaces`: the person chose to
/// put it in the place of what is there.
pub fn start(
    held: Option<PathBuf>,
    to: PathBuf,
    replaces: bool,
    disk: String,
    work: Arc<Work>,
    ours: impl Fn(&Path) + Send + 'static,
) -> io::Result<()> {
    std::thread::Builder::new().name("landing".into()).spawn(move || {
        let end = match match &held {
            Some(from) => copy(from, &to, replaces, &work, ours),
            None => settle(&to, &work).map(|()| to.clone()),
        } {
            Ok(at) => End::There(at),
            Err(_) if work.stop.load(Relaxed) => End::Stopped,
            Err(_) if goes(&disk) => End::PulledOut,
            Err(e) => End::Failed(words(&e)),
        };
        *work.end.lock().unwrap_or_else(|e| e.into_inner()) = Some(end);
    })?;
    Ok(())
}

/// Whether the drive is gone. Pulled out, its writes fail a moment before the
/// system takes it away.
pub fn goes(disk: &str) -> bool {
    (0..20).any(|_| {
        let gone = !drives::is_there(disk);
        if !gone {
            std::thread::sleep(Duration::from_millis(50));
        }
        gone
    })
}

fn words(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "there is not enough room".into(),
        io::ErrorKind::ReadOnlyFilesystem => "nothing can be written there".into(),
        io::ErrorKind::PermissionDenied => "you may not write there".into(),
        io::ErrorKind::FileTooLarge => "it cannot hold a file this large".into(),
        _ => format!("the drive said: {e}"),
    }
}

fn copy(from: &Path, to: &Path, replaces: bool, work: &Work, ours: impl Fn(&Path)) -> io::Result<PathBuf> {
    let mut src = File::open(from)?;
    let total = src.metadata()?.len();
    work.total.store(total, Relaxed);
    let dir = to.parent().ok_or(io::ErrorKind::InvalidInput)?;
    if drives::room(dir).is_some_and(|r| r < total) {
        return Err(io::ErrorKind::StorageFull.into());
    }
    // Under another name until it is whole, one a person who finds it there
    // knows for what it is.
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let part = free(&to.with_file_name(name));
    let copied = (|| {
        let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&part)?;
        write_all(&mut src, &mut out, work)?;
        ours(&part);
        work.finishing.store(true, Relaxed);
        out.sync_all()?;
        // Another file may have come there since the name was chosen.
        let at = if replaces { to.to_path_buf() } else { free(to) };
        fs::rename(&part, &at)?;
        File::open(dir)?.sync_all()?;
        Ok(at)
    })();
    if copied.is_err() {
        let _ = fs::remove_file(&part);
    }
    copied
}

/// Copied a piece at a time, each on its way to the drive while the next is
/// read, and counted once the drive has it: the system would take a stick's
/// worth into memory in a second, and then stand still.
fn write_all(src: &mut File, out: &mut File, work: &Work) -> io::Result<()> {
    let mut buf = vec![0u8; 1 << 20];
    let (mut at, mut start, mut before) = (0u64, 0u64, 0u64);
    loop {
        if work.stop.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = match src.read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            n => n?,
        };
        out.write_all(&buf[..n])?;
        at += n as u64;
        if at - start >= PIECE {
            drives::write_out(out, start, at - start, false)?;
            if start > before {
                drives::write_out(out, before, start - before, true)?;
                work.done.store(start, Relaxed);
            }
            (before, start) = (start, at);
        }
        if n == 0 {
            return Ok(());
        }
    }
}

/// Saved on the drive already: all of it there.
fn settle(at: &Path, work: &Work) -> io::Result<()> {
    work.finishing.store(true, Relaxed);
    File::open(at)?.sync_all()?;
    File::open(at.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()
}

/// `path`, or with a number before its ending where that is taken.
pub fn free(path: &Path) -> PathBuf {
    let taken = |p: &Path| p.symlink_metadata().is_ok();
    if !taken(path) {
        return path.to_path_buf();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2u32..).map(|n| path.with_file_name(format!("{stem} ({n}){ext}"))).find(|p| !taken(p)).unwrap_or(path.into())
}

/// The drive would not have it: the download is whole on the computer, and is
/// put in the person's Downloads instead (or their home folder). Where.
pub fn keep(held: &Path, name: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    [home.join("Downloads"), home].iter().find_map(|dir| {
        fs::create_dir_all(dir).ok()?;
        let at = free(&dir.join(name));
        fs::rename(held, &at).ok().map(|()| at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-landing-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn copied_whole_and_never_over_another_file() {
        let d = folder("copy");
        let bytes: Vec<u8> = (0..20_000_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(d.join("held"), &bytes).unwrap();
        fs::write(d.join("a.iso"), b"theirs").unwrap();
        let work = Work::default();
        let seen = std::cell::Cell::new(false);
        let ours = |p: &Path| seen.set(p.to_string_lossy().ends_with(".part"));
        let at = copy(&d.join("held"), &d.join("a.iso"), false, &work, ours).unwrap();
        assert_eq!(at, d.join("a (2).iso"));
        assert!(fs::read(&at).unwrap() == bytes && seen.get());
        assert_eq!(fs::read(d.join("a.iso")).unwrap(), b"theirs");
        assert!(work.done.load(Relaxed) >= PIECE && work.finishing.load(Relaxed));
        // In its place, where that was chosen.
        assert_eq!(copy(&d.join("held"), &d.join("a.iso"), true, &work, |_| ()).unwrap(), d.join("a.iso"));
        assert!(fs::read(d.join("a.iso")).unwrap() == bytes);
        // Stopped, it leaves nothing.
        work.stop.store(true, Relaxed);
        assert!(copy(&d.join("held"), &d.join("b.iso"), false, &work, |_| ()).is_err());
        let mut left: Vec<_> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["a (2).iso", "a.iso", "held"]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn half_a_file_is_not_a_whole_one() {
        let d = folder("cut");
        fs::write(d.join("a"), vec![0; 1_500_000]).unwrap();
        assert!(cut_off(&d.join("a"), 3_000_000) && cut_off(&d.join("none"), 3_000_000));
        assert!(!cut_off(&d.join("a"), 1_500_000) && !cut_off(&d.join("a"), 0), "whole, or nobody knows");
        fs::write(d.join("b"), "tiny").unwrap();
        assert!(!cut_off(&d.join("b"), 24), "sent packed");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn kept_on_the_computer_only_with_room_to_spare() {
        let d = folder("place");
        let at = place(&d, 7, u64::MAX / 2);
        assert_eq!(at, None);
        let gone = d.join(format!("{}-1", u32::MAX));
        for p in [&gone, &d.join("1-2"), &d.join("notes")] {
            fs::write(p, b"x").unwrap();
        }
        clear_left(&d);
        assert!(!gone.exists() && d.join("notes").exists());
        assert!(d.join("1-2").exists() || !Path::new("/proc/1").exists(), "that process runs");
        let _ = fs::remove_dir_all(&d);
    }
}
