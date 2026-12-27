//! What Cut or Copy took, shared by every FileView window and the desktop's
//! icons, which are a process of their own: a file cut in one and pasted in
//! the other is moved, not copied. The clipboard itself holds only text (the
//! paths, for other programs), so whether it was a cut is kept beside it, in
//! the session's runtime folder.

use std::cell::RefCell;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The files, and whether they were cut.
pub(crate) type Clip = (Vec<PathBuf>, bool);

/// The most of it read back.
const MOST: u64 = 16 * 1024 * 1024;

thread_local! {
    /// Where there is no runtime folder: this process's own.
    static HERE: RefCell<Option<Clip>> = const { RefCell::new(None) };
}

fn path() -> Option<PathBuf> {
    // The tests keep to themselves.
    if cfg!(test) {
        return None;
    }
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|d| d.is_absolute())?;
    Some(dir.join("vergence-files-clip"))
}

pub(crate) fn get() -> Option<Clip> {
    match path() {
        Some(p) => vergence_types::read_regular(&p, MOST).ok().and_then(|b| parse(&b)),
        None => HERE.with(|h| h.borrow().clone()),
    }
}

pub(crate) fn set(clip: Option<Clip>) {
    let Some(p) = path() else { return HERE.with(|h| *h.borrow_mut() = clip) };
    let done = match &clip {
        Some(c) => vergence_config::write_private(&p, &bytes(c)),
        None => std::fs::remove_file(&p),
    };
    if let Err(e) = done
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("vergence-files: what was copied could not be kept: {e}");
    }
}

/// What Cut or Copy took, if the clipboard's text is still theirs: anything
/// copied since, in any program, is what a paste means now.
pub(crate) fn if_still(text: &str) -> Option<Clip> {
    get().filter(|(p, _)| self::text(p).trim_end() == text.trim_end())
}

/// Whether what is on the clipboard was copied on another computer (Vergence
/// Remote): the paths in it are not files here, whatever has their names.
pub(crate) fn elsewhere(kinds: &[String]) -> bool {
    kinds.iter().any(|k| k == vergence_protocol::window::COPY_ELSEWHERE)
}

/// What is said then.
pub(crate) const ELSEWHERE: &str =
    "This was copied on another computer, in a session too old to send files. Log out there and connect again.";

/// A paste waiting for the clipboard's text, to see whose it is: the folder
/// it goes to, when it was asked for, and the text once it is read.
pub(crate) struct Asked {
    pub(crate) dir: PathBuf,
    pub(crate) at: Instant,
    pub(crate) text: Arc<Mutex<Option<String>>>,
}

/// A clipboard slower than this is not waited for: files that move long after
/// the key was pressed would be a surprise.
pub(crate) const WAIT: Duration = Duration::from_secs(10);

/// The clipboard's text from `pipe`, on a thread (its program may be slow).
pub(crate) fn read(pipe: OwnedFd, into: Arc<Mutex<Option<String>>>, then: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
        let mut bytes = Vec::new();
        if std::fs::File::from(pipe).take(MOST).read_to_end(&mut bytes).is_ok() {
            *into.lock().unwrap_or_else(|e| e.into_inner()) = Some(String::from_utf8_lossy(&bytes).into_owned());
            then();
        }
    });
}

/// The files as the clipboard's text: a path a line.
pub(crate) fn text(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n")
}

/// "cut" or "copy", then the paths, each after a zero byte (a name may hold
/// anything else, a line's end too).
fn bytes((paths, cut): &Clip) -> Vec<u8> {
    let mut out = if *cut { b"cut".to_vec() } else { b"copy".to_vec() };
    for p in paths {
        out.push(0);
        out.extend(p.as_os_str().as_bytes());
    }
    out
}

fn parse(b: &[u8]) -> Option<Clip> {
    let mut parts = b.split(|c| *c == 0);
    let cut = match parts.next()? {
        b"cut" => true,
        b"copy" => false,
        _ => return None,
    };
    let paths: Vec<PathBuf> =
        parts.map(|p| PathBuf::from(std::ffi::OsString::from_vec(p.to_vec()))).filter(|p| p.is_absolute()).collect();
    (!paths.is_empty()).then_some((paths, cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_comes_back_as_it_was() {
        for cut in [true, false] {
            let c = (vec![PathBuf::from("/a/one two.txt"), PathBuf::from("/a/line\nend")], cut);
            assert_eq!(parse(&bytes(&c)), Some(c));
        }
        let odd = (vec![PathBuf::from(std::ffi::OsString::from_vec(b"/a/\xff".to_vec()))], false);
        assert_eq!(parse(&bytes(&odd)), Some(odd), "a name that is not UTF-8");
        assert_eq!(parse(b""), None);
        assert_eq!(parse(b"copy"), None, "nothing copied");
        assert_eq!(parse(b"cut\0relative"), None);
        assert_eq!(parse(b"/an/old/file"), None);
    }
}
