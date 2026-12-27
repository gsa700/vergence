//! Files given to another program as the stream of entries (stream.rs):
//! what FileView writes when what it copied is pasted on another computer.
//! The other side makes them by the rules an archive's are made by, and
//! trusts nothing said here.
//!
//! Each item goes under its own name, a folder before what is in it. Links
//! are sent as links, never followed. A file that cannot be read, or changes
//! while it is, is named ([`Message::Left`](crate::stream::Message::Left))
//! and the rest still goes.

use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use crate::stream::{self, Header, Kind};
use crate::unpack::MAX_DEPTH;

/// Writes `items` and all in them to `w`, to the end mark. An error is the
/// reader's (it went away) or a stop: what cannot be read is said in the stream.
pub fn send(items: &[PathBuf], w: &mut impl Write, stop: &AtomicBool) -> io::Result<()> {
    for p in items {
        if let Some(name) = p.file_name() {
            one(p, name.as_bytes(), w, stop)?;
        }
    }
    stream::write_end(w)
}

/// The way to what is in `dir`, opened at `path`: through the open folder
/// where the system has that, so that a link put in its place by someone else
/// who may write there is not followed while the copy goes on.
fn held(dir: &fs::File, path: &Path) -> PathBuf {
    let at = PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()));
    if at.is_dir() { at } else { path.to_path_buf() }
}

fn one(path: &Path, name: &[u8], w: &mut impl Write, stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
    }
    if name.iter().filter(|b| **b == b'/').count() >= MAX_DEPTH {
        return stream::write_left(w, name, "it is inside too many folders");
    }
    let m = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) => return stream::write_left(w, name, &e.to_string()),
    };
    let mtime = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
    let head = |kind, size, link| Header {
        kind,
        perm: m.permissions().mode() & 0o777,
        mtime,
        size: Some(size),
        name: name.to_vec(),
        link,
    };
    if m.is_symlink() {
        return match fs::read_link(path) {
            Ok(to) => stream::write_entry(w, &head(Kind::Symlink, 0, to.as_os_str().as_bytes().to_vec())),
            Err(e) => stream::write_left(w, name, &e.to_string()),
        };
    }
    if m.is_dir() {
        let (dir, list) = match vergence_types::open_same(path, &m)
            .map(|(f, _)| (held(&f, path), f))
            .and_then(|(at, f)| Ok((fs::read_dir(&at)?, at, f)))
        {
            Ok((list, at, f)) => ((at, f), list),
            Err(e) => return stream::write_left(w, name, &e.to_string()),
        };
        stream::write_entry(w, &head(Kind::Dir, 0, Vec::new()))?;
        for e in list {
            match e {
                Ok(e) => one(&dir.0.join(e.file_name()), &[name, b"/", e.file_name().as_bytes()].concat(), w, stop)?,
                Err(e) => stream::write_left(w, name, &e.to_string())?,
            }
        }
        return Ok(());
    }
    // (A pipe or a device is not opened: that alone can wait for ever.)
    if !m.is_file() {
        return stream::write_left(w, name, "it is not a file or a folder");
    }
    let (mut f, now) = match vergence_types::open_same(path, &m) {
        Ok(f) => f,
        Err(e) => return stream::write_left(w, name, &e.to_string()),
    };
    stream::write_entry(w, &head(Kind::File, now.len(), Vec::new()))?;
    let (mut left, mut buf) = (now.len(), vec![0; stream::MAX_CHUNK]);
    while left > 0 {
        if stop.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
        }
        let most = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        match f.read(&mut buf[..most]) {
            Ok(0) => break,
            Ok(n) => {
                stream::write_data(w, &buf[..n])?;
                left -= n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return stream::write_left(w, name, &e.to_string()),
        }
    }
    let same = f.metadata().is_ok_and(|m| m.len() == now.len() && m.modified().ok() == now.modified().ok());
    if left > 0 || !same {
        return stream::write_left(w, name, "it was changed while it was copied");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::{Message, read_message};

    #[test]
    fn a_link_put_in_a_files_place_is_not_followed() {
        let d = std::env::temp_dir().join(format!("vergence-send-swap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("other")).unwrap();
        fs::write(d.join("a"), "a").unwrap();
        fs::write(d.join("secret"), "s").unwrap();
        fs::create_dir(d.join("in")).unwrap();
        for (name, to) in [("a", "secret"), ("in", "other")] {
            let was = d.join(name).symlink_metadata().unwrap();
            assert!(vergence_types::open_same(&d.join(name), &was).is_ok());
            fs::rename(d.join(name), d.join(format!("{name}.old"))).unwrap();
            std::os::unix::fs::symlink(to, d.join(name)).unwrap();
            assert!(vergence_types::open_same(&d.join(name), &was).is_err(), "the link");
            fs::remove_file(d.join(name)).unwrap();
            fs::rename(d.join(to), d.join(name)).unwrap();
            assert!(vergence_types::open_same(&d.join(name), &was).is_err(), "another in its place");
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_tree_goes_with_its_links_and_what_is_missing_is_named() {
        let d = std::env::temp_dir().join(format!("vergence-send-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("top")).unwrap();
        fs::write(d.join("top/a"), "words").unwrap();
        std::os::unix::fs::symlink("a", d.join("top/l")).unwrap();
        let mut out = Vec::new();
        send(&[d.join("top"), d.join("gone")], &mut out, &AtomicBool::new(false)).unwrap();
        let (mut r, mut all) = (out.as_slice(), Vec::new());
        loop {
            match read_message(&mut r).unwrap() {
                Message::End => break,
                m => all.push(m),
            }
        }
        let entry = |n: &[u8]| {
            all.iter().find_map(|m| match m {
                Message::Entry(h) if h.name == n => Some(h.clone()),
                _ => None,
            })
        };
        assert!(matches!(&all[0], Message::Entry(h) if h.name == b"top" && h.kind == Kind::Dir), "the folder first");
        assert_eq!(entry(b"top/a").unwrap().size, Some(5));
        assert!(all.contains(&Message::Data(b"words".to_vec())));
        assert_eq!(entry(b"top/l").unwrap().link, b"a");
        assert!(matches!(all.last(), Some(Message::Left { name, .. }) if name == b"gone"));
        assert!(send(&[d.join("top")], &mut Vec::new(), &AtomicBool::new(true)).is_err(), "stopped");
        fs::remove_dir_all(&d).unwrap();
    }
}
