//! The message files: each written once, under a name of its own, and
//! never changed after.
//!
//! A message arrives in `staging/`, is flushed to the disk there, and is
//! then given its lasting name in `messages/` by a hard link, which never
//! takes the place of a file that is there. Only after that, and after the
//! folder that holds the new name is itself flushed, does the database
//! learn of it (lib.rs). So whatever stops the work, at any point, the
//! database never names a file that is not whole.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub(crate) const MESSAGES: &str = "messages";
pub(crate) const STAGING: &str = "staging";
/// What a message being written is called until it is whole.
pub(crate) const PART: &str = ".part";
pub(crate) const KEPT: &str = ".eml";

/// A folder made for its owner alone, with those above it; one that is
/// there is left as it is.
pub(crate) fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// A folder's own entry flushed: a name made or removed in it is not on the
/// disk until this is.
pub(crate) fn sync_dir(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

/// Everything the file system that `held` is on still holds in memory,
/// flushed: many new files and their names in one go, where a flush of each
/// file and each folder makes the disk wait as many times. It waits for
/// other programs' unwritten data on that file system too.
///
/// `held` has to have been open since before what is to be flushed was
/// written. The kernel tells a descriptor of a failed write only when the
/// failure came after it was opened, or when nobody was told of it yet: one
/// opened here and now hears nothing of a write that failed a moment ago
/// and that another program's flush was already told of. An old descriptor
/// also hears, once, of failures that were other files'; a batch is then
/// refused that may have been whole, and the next try goes through.
///
/// Linux only: elsewhere the flush of everything only starts the writing
/// and returns, so nothing could be recorded on the strength of it.
#[cfg(target_os = "linux")]
pub(crate) fn sync_all_of(held: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn syncfs(fd: i32) -> i32;
    }
    // SAFETY: an open file's number, for the length of the call.
    if unsafe { syncfs(held.as_raw_fd()) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Whether [`sync_all_of`] can be had here.
pub(crate) const FLUSHES_AT_ONCE: bool = cfg!(target_os = "linux");

#[cfg(not(target_os = "linux"))]
pub(crate) fn sync_all_of(_: &File) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// A new name for a message: 128 bits from the kernel, in hex. Nothing
/// about the message is in it.
pub(crate) fn new_name() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether `name` is one [`new_name`] makes: what is taken from the
/// database or from a folder's listing is checked before it is a path.
pub(crate) fn is_name(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Where a kept message is: messages/<its first two letters>/<name>.eml.
pub(crate) fn kept(dir: &Path, name: &str) -> PathBuf {
    dir.join(MESSAGES).join(&name[..2]).join(format!("{name}{KEPT}"))
}

/// A message on its way in: written here, then kept or dropped.
pub struct Incoming {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) file: Option<File>,
    pub(crate) bytes: u64,
}

impl Incoming {
    pub(crate) fn start(dir: &Path) -> io::Result<Incoming> {
        let name = new_name()?;
        let path = dir.join(STAGING).join(format!("{name}{PART}"));
        let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        Ok(Incoming { name, path, file: Some(file), bytes: 0 })
    }

    /// Bytes written so far.
    pub fn len(&self) -> u64 {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.bytes == 0
    }
}

impl Write for Incoming {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let n = self.file.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write(data)?;
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.flush()
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        // Not kept (a connection dropped, an error): nothing of it stays.
        // Once kept, the staging name is gone already and this finds nothing.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Every message file under `dir`, by name; what is there and is not one
/// (some other program's file) is given in `other`.
pub(crate) fn all_kept(dir: &Path, other: &mut Vec<PathBuf>) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    let top = dir.join(MESSAGES);
    for sub in std::fs::read_dir(&top)? {
        let sub = sub?.path();
        if !sub.is_dir() {
            other.push(sub);
            continue;
        }
        for e in std::fs::read_dir(&sub)? {
            let path = e?.path();
            let name = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(KEPT)).unwrap_or_default();
            let in_its_place =
                sub.file_name().and_then(|n| n.to_str()).is_some_and(|s| name.starts_with(s) && s.len() == 2);
            if is_name(name) && in_its_place {
                names.push(name.to_string());
            } else {
                other.push(path);
            }
        }
    }
    Ok(names)
}
