//! A backup's file, written and read. On a thread of its own: a stick is slow,
//! and a network drive may never answer.
//!
//! It is the store's own file, sealed as it is, so nothing here is secret.

use std::ffi::c_int;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use vergence_dm::keys::window::SEALED_MOST;

unsafe extern "C" {
    fn posix_fadvise(fd: c_int, offset: i64, len: i64, advice: c_int) -> c_int;
}
/// The same number on Linux and FreeBSD.
const DONT_NEED: c_int = 4;
const NONBLOCK: c_int = if cfg!(target_os = "linux") { 0o4000 } else { 4 };

/// A name to suggest, with today's date.
pub fn name() -> String {
    let today = vergence_widgets::files::local_stamp(std::time::SystemTime::now());
    format!("Passwords {}", today.get(..10).unwrap_or_default()).trim_end().to_string()
}

/// Written beside, and in its place only once it is on the disk and has been
/// read back from there: a backup that was there under this name stays till then.
///
/// The number is this backup's own: an earlier one may still be at its part.
/// The error is a sentence for the person.
pub fn write(path: &Path, bytes: &[u8], number: u32) -> Result<(), String> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err("No backup was made: the file has no name.".into());
    };
    let part = folder.join(format!(".{}.part-{}-{number}", name.to_string_lossy(), std::process::id()));
    let done = (|| {
        let _ = fs::remove_file(&part);
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        // Out of memory, so that what is compared comes from the disk.
        // SAFETY: plain numbers and an open file; it is advice alone.
        unsafe { posix_fadvise(file.as_raw_fd(), 0, 0, DONT_NEED) };
        drop(file);
        if fs::read(&part)? != bytes {
            return Err(io::Error::other("what was written did not read back"));
        }
        fs::rename(&part, path)
    })();
    if let Err(e) = done {
        let _ = fs::remove_file(&part);
        return Err(format!("No backup was made: {e}."));
    }
    match File::open(folder).and_then(|f| f.sync_all()) {
        // A file system that cannot do this to a folder, or one not to be looked into.
        Err(e) if !matches!(e.kind(), io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied) => {
            Err(format!("The backup was written, but the disk did not say it is safe there: {e}. Make another one."))
        }
        _ => Ok(()),
    }
}

/// No further than a backup can be long, and nothing that is not a plain file.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new().read(true).custom_flags(NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a file"));
    }
    let mut bytes = Vec::new();
    file.take(SEALED_MOST as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > SEALED_MOST {
        return Err(io::Error::other("not a backup of saved passwords"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("vergence-passwords-backup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        let at = dir.join(name());
        assert!(at.display().to_string().contains("Passwords 2"));
        for bytes in [&b"one"[..], &[7; 100_000]] {
            write(&at, bytes, 1).unwrap();
            assert_eq!(read(&at).unwrap(), bytes);
        }
        assert_eq!(fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o600);
        // What is in the way stays, and nothing is left beside it.
        let folder = dir.join("folder");
        fs::create_dir_all(folder.join("full")).unwrap();
        assert!(write(&folder, b"x", 1).is_err() && write(&dir.join("none/x"), b"x", 1).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        assert!(read(&folder).is_err() && read(&dir.join("none")).is_err());
        fs::write(&at, b"").unwrap();
        assert!(read(&at).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
