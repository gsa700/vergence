//! Where a file came from: the "mark of the web" (security fixes milestone 1,
//! step 4). A download is marked when it is saved (vergence-web); the mark
//! is carried to what is extracted from it and to its copies (Files); the
//! desktop asks before it runs a marked launcher, saying where it came from,
//! and Get Info shows it.
//!
//! The mark is extended attributes on the file itself, as the freedesktop
//! convention names them: `user.xdg.origin.url` (the address it came from),
//! `user.xdg.referrer.url` (the page that led to it) and
//! `user.vergence.quarantine` (`1;<unix seconds>;<program>`), whose presence
//! is the mark. On FreeBSD the same names, without `user.`, in the USER
//! namespace (extattr). Never through a symbolic link.
//!
//! What it cannot do: a file system without them (FAT and exFAT sticks, many
//! network shares) keeps no mark, and a copy made by other tools may leave
//! it behind. Any program running as the person may remove it: the mark is
//! for the person's sake, not a lock.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// A file's origin.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mark {
    /// The address it came from (empty if not known).
    pub url: String,
    /// The page that led to it (empty if none).
    pub referrer: String,
    /// When it was marked, Unix seconds.
    pub when: u64,
    /// The program that marked it ("navigate").
    pub by: String,
}

impl Mark {
    /// The address's host, for a sentence ("example.com"); the address if it
    /// has none.
    pub fn host(&self) -> &str {
        let after = self.url.split_once("://").map_or(self.url.as_str(), |(_, r)| r);
        let host = after.split(['/', '?', '#']).next().unwrap_or(after);
        let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
        if host.is_empty() { &self.url } else { host }
    }
}

/// Whether a file by this name is a program: a list of
/// downloads shows where it is, and does not open it (there is no warning
/// before running one yet).
pub fn is_program(name: &str) -> bool {
    const PROGRAMS: [&str; 20] = [
        "sh", "bash", "zsh", "run", "bin", "appimage", "exe", "msi", "bat", "cmd", "com", "desktop", "jar", "py", "pl",
        "rb", "xbps", "deb", "rpm", "ps1",
    ];
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => PROGRAMS.contains(&ext.to_ascii_lowercase().as_str()),
        // No ending at all: could be anything; a program is the careful guess.
        _ => true,
    }
}

/// The longest value kept or read (an address).
const MAX_VALUE: usize = 4096;

#[cfg(target_os = "linux")]
const NAMES: [&str; 3] = ["user.xdg.origin.url", "user.xdg.referrer.url", "user.vergence.quarantine"];
#[cfg(not(target_os = "linux"))]
const NAMES: [&str; 3] = ["xdg.origin.url", "xdg.referrer.url", "vergence.quarantine"];

#[cfg(target_os = "linux")]
mod sys {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        pub fn lgetxattr(path: *const c_char, name: *const c_char, value: *mut c_void, size: usize) -> isize;
        pub fn lsetxattr(
            path: *const c_char,
            name: *const c_char,
            value: *const c_void,
            size: usize,
            flags: c_int,
        ) -> c_int;
        pub fn lremovexattr(path: *const c_char, name: *const c_char) -> c_int;
    }
}

#[cfg(target_os = "freebsd")]
mod sys {
    use std::ffi::{c_char, c_int, c_void};
    pub const USER: c_int = 1;
    unsafe extern "C" {
        pub fn extattr_get_link(
            path: *const c_char,
            namespace: c_int,
            name: *const c_char,
            data: *mut c_void,
            nbytes: usize,
        ) -> isize;
        pub fn extattr_set_link(
            path: *const c_char,
            namespace: c_int,
            name: *const c_char,
            data: *const c_void,
            nbytes: usize,
        ) -> isize;
        pub fn extattr_delete_link(path: *const c_char, namespace: c_int, name: *const c_char) -> c_int;
    }
}

fn c(s: &[u8]) -> io::Result<CString> {
    CString::new(s).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

fn get(path: &Path, name: &str) -> Option<String> {
    let (p, n) = (c(path.as_os_str().as_bytes()).ok()?, c(name.as_bytes()).ok()?);
    let mut buf = vec![0u8; MAX_VALUE];
    #[cfg(target_os = "linux")]
    // SAFETY: valid C strings and a buffer of the length given.
    let got = unsafe { sys::lgetxattr(p.as_ptr(), n.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    #[cfg(target_os = "freebsd")]
    // SAFETY: as above.
    let got = unsafe { sys::extattr_get_link(p.as_ptr(), sys::USER, n.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let got: isize = {
        let _ = (&p, &n);
        -1
    };
    if got < 0 {
        return None;
    }
    buf.truncate(got as usize);
    Some(String::from_utf8_lossy(&buf).chars().filter(|c| !c.is_control()).collect())
}

fn set(path: &Path, name: &str, value: &str) -> io::Result<()> {
    let value: String = value.chars().filter(|c| !c.is_control()).collect();
    let value = &value.as_bytes()[..value.len().min(MAX_VALUE)];
    let (p, n) = (c(path.as_os_str().as_bytes())?, c(name.as_bytes())?);
    #[cfg(target_os = "linux")]
    // SAFETY: valid C strings and a value of the length given.
    let r = unsafe { sys::lsetxattr(p.as_ptr(), n.as_ptr(), value.as_ptr().cast(), value.len(), 0) } as isize;
    #[cfg(target_os = "freebsd")]
    // SAFETY: as above.
    let r = unsafe { sys::extattr_set_link(p.as_ptr(), sys::USER, n.as_ptr(), value.as_ptr().cast(), value.len()) };
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let r: isize = {
        let _ = (&p, &n, value);
        -1
    };
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn remove(path: &Path, name: &str) -> io::Result<()> {
    let (p, n) = (c(path.as_os_str().as_bytes())?, c(name.as_bytes())?);
    #[cfg(target_os = "linux")]
    // SAFETY: valid C strings.
    let r = unsafe { sys::lremovexattr(p.as_ptr(), n.as_ptr()) };
    #[cfg(target_os = "freebsd")]
    // SAFETY: valid C strings.
    let r = unsafe { sys::extattr_delete_link(p.as_ptr(), sys::USER, n.as_ptr()) };
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let r = {
        let _ = (&p, &n);
        -1
    };
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The file's mark, if it has one.
pub fn read(path: &Path) -> Option<Mark> {
    let q = get(path, NAMES[2])?;
    let mut f = q.splitn(3, ';');
    let _version = f.next();
    let when = f.next().and_then(|t| t.parse().ok()).unwrap_or(0);
    let by = f.next().unwrap_or("").to_string();
    Some(Mark {
        url: get(path, NAMES[0]).unwrap_or_default(),
        referrer: get(path, NAMES[1]).unwrap_or_default(),
        when,
        by,
    })
}

/// Mark the file. An error if its file system keeps no attributes.
pub fn write(path: &Path, mark: &Mark) -> io::Result<()> {
    if !mark.url.is_empty() {
        set(path, NAMES[0], &mark.url)?;
    }
    if !mark.referrer.is_empty() {
        set(path, NAMES[1], &mark.referrer)?;
    }
    let by: String = mark.by.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(32).collect();
    set(path, NAMES[2], &format!("1;{};{by}", mark.when))
}

/// The mark taken away (the person said the file may run).
pub fn clear(path: &Path) -> io::Result<()> {
    let mut first = None;
    for n in NAMES {
        if let Err(e) = remove(path, n)
            && !matches!(e.raw_os_error(), Some(61) | Some(87) | Some(2))
        {
            // ENODATA (Linux 61), ENOATTR (FreeBSD 87), gone: nothing to take.
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// `from`'s mark put on `to`, if `from` has one (a copy, or what was taken
/// out of a marked archive). Quietly nothing where `to` keeps no marks.
pub fn copy(from: &Path, to: &Path) {
    if let Some(m) = read(from) {
        let _ = write(to, &m);
    }
}

/// The time now, Unix seconds, for a new mark.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_shown_not_run() {
        for p in ["setup.exe", "install.sh", "Tool.AppImage", "thing.desktop", "noending", "x.deb"] {
            assert!(is_program(p), "{p}");
        }
        for f in ["photo.jpg", "paper.pdf", "music.flac", "archive.tar.gz", "notes.txt"] {
            assert!(!is_program(f), "{f}");
        }
    }

    #[test]
    fn a_mark_is_written_read_copied_and_cleared() {
        // In the build's own target directory: /tmp may be a tmpfs without
        // user attributes.
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target-check/mark-test")
            .join(std::process::id().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.zip"), dir.join("b.desktop"));
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"y").unwrap();
        let m = Mark {
            url: "https://example.com/files/a.zip".into(),
            referrer: "https://example.com/".into(),
            when: 1_764_700_000,
            by: "navigate".into(),
        };
        if write(&a, &m).is_err() {
            // A file system that keeps no attributes: nothing more to test here.
            eprintln!("no user attributes where the tests build; skipped");
            std::fs::remove_dir_all(&dir).unwrap();
            return;
        }
        assert_eq!(read(&a), Some(m.clone()));
        assert_eq!(read(&a).unwrap().host(), "example.com");
        assert_eq!(read(&b), None);
        copy(&a, &b);
        assert_eq!(read(&b), Some(m));
        clear(&b).unwrap();
        assert_eq!(read(&b), None);
        clear(&b).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hosts_for_sentences() {
        let m = |u: &str| Mark { url: u.into(), ..Default::default() };
        assert_eq!(m("https://user@files.example.org:443/x?y").host(), "files.example.org:443");
        assert_eq!(m("blob:x").host(), "blob:x");
        assert_eq!(m("").host(), "");
    }
}
