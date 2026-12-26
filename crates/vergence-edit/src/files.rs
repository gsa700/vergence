//! Reading and writing the files the editor edits (editor milestone 1).
//!
//! - **Reading**: in the encoding its bytes say (encoding.rs: UTF-8, UTF-8
//!   or UTF-16 with a byte-order mark, else Western), or the one chosen in
//!   the status line. A file that is no text (zero bytes), or whose text is
//!   damaged in its encoding, opens read-only with a notice: its text shown
//!   as well as it can be, never written back.
//! - **Writing never leaves half a file**: the text goes to a new file
//!   beside the old one, is flushed to the disk, and is then renamed over
//!   it, so a crash or a full disk leaves the old file whole. The file's
//!   permissions are kept; a link is followed, so the link stays a link.
//!   Where the folder cannot take a new file but the file itself can be
//!   written (a file in a folder owned by someone else), it is written in
//!   place, as other editors do.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::encoding::{self, Detected, Encoding};

/// The largest file opened, in bytes.
pub const MAX_BYTES: u64 = 256 * 1024 * 1024;

/// A file read in.
#[derive(Debug, PartialEq)]
pub struct Loaded {
    pub text: String,
    /// What it was read as (written back the same way, mark and all).
    pub encoding: Encoding,
    /// Why it is open read-only, if it is.
    pub read_only: Option<String>,
    /// Something to say about how it was read (a guessed encoding).
    pub notice: Option<String>,
    /// The bytes it was read from; None: there was no file.
    pub content: Option<Content>,
}

/// What a file held, to tell another content from it: its length and a hash.
pub type Content = (u64, u64);

pub fn content(bytes: &[u8]) -> Content {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    (bytes.len() as u64, h.finish())
}

/// Whether the file at `path`, `len` bytes long, holds `what`: read only if
/// its length is the same.
pub fn holds(path: &Path, len: u64, what: Option<Content>) -> bool {
    what.is_some_and(|c| c.0 == len && vergence_types::read_regular(path, MAX_BYTES).is_ok_and(|b| content(&b) == c))
}

/// Reads `path`. A file that does not exist is an empty new one.
pub fn load(path: &Path) -> Result<Loaded, String> {
    load_as(path, None)
}

/// Reads `path` in `encoding`, or the one its bytes say (None).
pub fn load_as(path: &Path, encoding: Option<Encoding>) -> Result<Loaded, String> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Loaded {
                text: String::new(),
                encoding: encoding.unwrap_or_default(),
                read_only: None,
                notice: None,
                content: None,
            });
        }
        Err(e) => return Err(format!("{} could not be opened: {}", name(path), plain(&e))),
    };
    if meta.is_dir() {
        return Err(format!("{} is a folder.", name(path)));
    }
    if !meta.is_file() {
        return Err(format!("{} is not a file the editor can open (a pipe, a device or a socket).", name(path)));
    }
    let too_large = |len: u64| {
        format!(
            "{} is too large to open ({} MB; the most is {} MB).",
            name(path),
            len / (1024 * 1024),
            MAX_BYTES / (1024 * 1024)
        )
    };
    if meta.len() > MAX_BYTES {
        return Err(too_large(meta.len()));
    }
    // Checked again on what is opened: the path could have changed since.
    let bytes = match vergence_types::read_regular(path, MAX_BYTES) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => return Err(too_large(MAX_BYTES + 1)),
        Err(e) => return Err(format!("{} could not be read: {}", name(path), plain(&e))),
    };
    let content = Some(content(&bytes));
    let writable = !meta.permissions().readonly() && writable(path);
    let detected = match encoding {
        Some(e) => Detected::Text(e),
        None => encoding::detect(&bytes),
    };
    let not_mine = (!writable).then(|| "You can read this file but not change it.".to_string());
    Ok(match detected {
        Detected::NotText => Loaded {
            text: String::from_utf8_lossy(&bytes).into_owned(),
            encoding: Encoding::Utf8,
            read_only: Some("This file does not look like text (it holds zero bytes), so it is open read-only.".into()),
            notice: None,
            content,
        },
        Detected::Text(e) => {
            let (text, damaged) = e.decode(&bytes);
            let read_only = if damaged {
                Some(format!("This file is not whole {} text, so it is open read-only.", e.name()))
            } else {
                not_mine
            };
            // A guess is said, with where to choose another.
            let notice = (encoding.is_none() && e == Encoding::Windows1252).then(|| {
                format!(
                    "{} is not UTF-8: it is opened as {}. The status line can open it in another encoding.",
                    name(path),
                    e.name()
                )
            });
            Loaded { text, encoding: e, read_only, notice, content }
        }
    })
}

/// Whether the user may write `path` (access(2) with W_OK).
fn writable(path: &Path) -> bool {
    unsafe extern "C" {
        fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    }
    const W_OK: i32 = 2;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else { return false };
    // SAFETY: access(2) reads a NUL-terminated path that lives through the call.
    unsafe { access(c.as_ptr(), W_OK) == 0 }
}

/// Writes `bytes` (the text in its encoding: encoding.rs) to `path`, whole
/// or not at all.
pub fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    // A link: write what it points at, so the link stays.
    let target: PathBuf = match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            fs::canonicalize(path).map_err(|e| format!("{} points nowhere: {}", name(path), plain(&e)))?
        }
        _ => path.to_path_buf(),
    };
    let old = fs::metadata(&target).ok();
    if old.as_ref().is_some_and(|m| m.is_dir()) {
        return Err(format!("{} is a folder.", name(path)));
    }
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // Named without the file's own name, which may be as long as a name can
    // be already; one a crash left behind is passed over.
    let tmp_name = |n: u32| dir.join(format!(".vergence-edit-{}-{n}.tmp", std::process::id()));
    let tmp = (0..100).map(tmp_name).find(|p| fs::symlink_metadata(p).is_err()).unwrap_or_else(|| tmp_name(100));
    // New files get the usual 0666 less the umask; old ones keep their mode.
    let mode = old.as_ref().map_or(0o666, |m| m.permissions().mode() & 0o7777);
    let made = OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp);
    let mut f = match made {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && old.is_some() && writable(&target) => {
            return in_place(&target, bytes).map_err(|e| format!("{} could not be saved: {}", name(path), plain(&e)));
        }
        Err(e) => return Err(format!("{} could not be saved: {}", name(path), plain(&e))),
    };
    let written = f.write_all(bytes).and_then(|_| f.sync_all()).and_then(|_| {
        // The mode exactly (the umask took bits off at creation).
        if old.is_some() { fs::set_permissions(&tmp, fs::Permissions::from_mode(mode)) } else { Ok(()) }
    });
    drop(f);
    if let Err(e) = written.and_then(|_| fs::rename(&tmp, &target)) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("{} could not be saved: {}", name(path), plain(&e)));
    }
    // The rename itself to the disk.
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Writes over the file itself, where its folder takes no new file.
fn in_place(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = OpenOptions::new().write(true).truncate(true).open(target)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// Into the desktop's recent files (while they are kept), by its real path.
/// A test's files are no one's recent files, and the list is the person's own.
pub fn note_recent(path: &Path) {
    if !cfg!(test)
        && let Ok(full) = fs::canonicalize(path)
    {
        vergence_widgets::files::note_recent(&full);
    }
}

/// A file's name as shown: its last part.
pub fn name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

/// An error in words, without the "(os error 13)".
fn plain(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "you do not have permission.".into(),
        std::io::ErrorKind::NotFound => "its folder does not exist.".into(),
        std::io::ErrorKind::StorageFull => "the disk is full.".into(),
        std::io::ErrorKind::ReadOnlyFilesystem => "the disk is read-only.".into(),
        _ => {
            let s = e.to_string();
            let s = s.split(" (os error").next().unwrap_or(&s).to_string();
            format!("{}.", s.trim_end_matches('.'))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-edit-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("a scratch folder");
        d
    }

    #[test]
    fn text_is_read_and_written_back_with_its_mark_and_mode() {
        let d = scratch("roundtrip");
        let p = d.join("a.txt");
        fs::write(&p, "\u{feff}one\r\ntwo\r\n").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        let l = load(&p).unwrap();
        assert_eq!((l.text.as_str(), l.encoding, l.read_only.is_none()), ("one\r\ntwo\r\n", Encoding::Utf8Bom, true));
        save(&p, &l.encoding.encode("changed\r\n").unwrap()).unwrap();
        assert_eq!(fs::read(&p).unwrap(), "\u{feff}changed\r\n".as_bytes());
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640, "the mode is kept");
        // Nothing left beside it.
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_name_as_long_as_a_name_can_be_is_saved() {
        let d = scratch("long");
        let p = d.join("\u{6587}".repeat(85));
        assert_eq!(name(&p).len(), 255);
        fs::write(&p, "old").unwrap();
        save(&p, b"new").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "new");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_link_stays_a_link() {
        let d = scratch("link");
        let real = d.join("real.txt");
        fs::write(&real, "old").unwrap();
        let link = d.join("link.txt");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        save(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "new");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_new_file_a_folder_and_text_that_is_not_utf8() {
        let d = scratch("odd");
        let new = d.join("new.txt");
        assert_eq!(
            load(&new).unwrap(),
            Loaded { text: String::new(), encoding: Encoding::Utf8, read_only: None, notice: None, content: None }
        );
        save(&new, b"hello").unwrap();
        assert_eq!(fs::read_to_string(&new).unwrap(), "hello");
        assert!(load(&d).unwrap_err().contains("is a folder"));
        let latin = d.join("latin1.txt");
        fs::write(&latin, b"caf\xe9").unwrap();
        let l = load(&latin).unwrap();
        // Not UTF-8: read as Western, editable, and said so.
        assert_eq!((l.text.as_str(), l.encoding, l.read_only), ("caf\u{e9}", Encoding::Windows1252, None));
        assert!(l.notice.unwrap().contains("not UTF-8"));
        // Chosen: ISO-8859-15 reads 0xA4 as the euro sign.
        fs::write(&latin, b"\xa4").unwrap();
        assert_eq!(load_as(&latin, Some(Encoding::Latin9)).unwrap().text, "\u{20ac}");
        // UTF-16 by its mark; cut short, it is read-only.
        let wide = d.join("wide.txt");
        fs::write(&wide, b"\xff\xfeh\0i\0").unwrap();
        assert_eq!(load(&wide).unwrap().text, "hi");
        fs::write(&wide, b"\xff\xfeh\0i").unwrap();
        assert!(load(&wide).unwrap().read_only.unwrap().contains("not whole UTF-16 LE"));
        // Zero bytes: no text.
        let bin = d.join("bin");
        fs::write(&bin, b"ELF\0\x02").unwrap();
        assert!(load(&bin).unwrap().read_only.unwrap().contains("does not look like text"));
        assert!(save(&d.join("missing/x.txt"), b"x").unwrap_err().contains("folder does not exist"));
        fs::remove_dir_all(&d).unwrap();
    }
}
