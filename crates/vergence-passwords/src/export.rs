//! The file every password is written to: made here, written by the service
//! through the open file it is handed. On a thread of its own, as a drive may
//! not answer.

use crate::import::Source;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// A name to suggest, with today's date.
pub fn name() -> String {
    let today = vergence_widgets::files::local_stamp(std::time::SystemTime::now());
    format!("Passwords for another program {}", today.get(..10).unwrap_or_default()).trim_end().to_string() + ".csv"
}

/// A new file, the person's alone; never one that is there already: what is in
/// it would be gone before the person has said yes.
pub fn make(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists {
            "Nothing was exported: there is a file with that name already. Choose another name.".to_string()
        } else {
            format!("Nothing was exported: the file could not be made: {e}.")
        }
    })?;
    let own = file.metadata().is_ok_and(|m| m.uid() == vergence_dm::sys::euid() && m.mode() & 0o077 == 0);
    if !own {
        discard(path, &file);
        return Err("Nothing was exported: other people on this computer could read a file there, as on most USB \
                    sticks. Choose a folder of your own."
            .into());
    }
    Ok(file)
}

/// Written: the file as it is now, to be known again when it is to be deleted.
pub fn written(path: &Path, file: &File) -> Option<Source> {
    let (at, open) = (fs::symlink_metadata(path).ok()?, file.metadata().ok()?);
    ((at.dev(), at.ino()) == (open.dev(), open.ino())).then(|| Source::of(path, &open))
}

/// Takes the file away again, if it is still that one.
pub fn discard(path: &Path, file: &File) {
    if let (Ok(at), Ok(open)) = (fs::symlink_metadata(path), file.metadata())
        && (at.dev(), at.ino()) == (open.dev(), open.ino())
    {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_or_none() {
        let dir = std::env::temp_dir().join(format!("vergence-passwords-export-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        let at = dir.join(name());
        let f = make(&at).unwrap();
        assert_eq!(fs::metadata(&at).unwrap().mode() & 0o777, 0o600);
        assert!(make(&at).unwrap_err().contains("already"));
        assert!(make(&dir.join("none/x")).is_err());
        let source = written(&at, &f).unwrap();
        // Another one under that name stays.
        fs::rename(&at, dir.join("moved")).unwrap();
        fs::write(&at, "mine").unwrap();
        discard(&at, &f);
        assert!(written(&at, &f).is_none() && source.delete().is_err() && at.exists());
        fs::rename(dir.join("moved"), &at).unwrap();
        discard(&at, &f);
        assert!(!at.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
