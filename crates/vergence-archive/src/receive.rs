//! Files another computer sends (send.rs), made here. What comes is as
//! untrusted as an archive, and made by the same rules ([`Maker`]): each
//! item in a hidden folder where it goes, its links last and only inside it,
//! and given its name once it is whole. When the stream ends early, those
//! that were whole stay and the rest goes.
//!
//! Names are taken as they are: unlike an archive's, a backslash in one is a
//! letter, and a name that would need cleaning is refused.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use crate::stream::{self, Header, Kind, Message};
use crate::unpack::{Error, MAX_DEPTH, MAX_PART, Maker, Parts, Progress, hidden_folder, path_of, recheck_links};

/// The most items named as left out, and the most entries in one copy: both
/// are kept in memory, and the other side says how many there are.
const MOST_LEFT: usize = 1000;
const MOST_ENTRIES: u64 = 10_000_000;

/// Where the items go, decided by whoever asked for them.
pub trait Places {
    /// Whether the item of this name is wanted (a name taken may be skipped).
    fn wanted(&mut self, name: &OsStr) -> bool;
    /// `whole` moved to where it goes; where that is.
    fn place(&mut self, whole: &Path, name: &OsStr) -> io::Result<PathBuf>;
}

/// What came of it.
#[derive(Debug, Default)]
pub struct Received {
    pub made: Vec<PathBuf>,
    /// What was not made, or not whole, and why.
    pub left: Vec<(OsString, String)>,
    /// How many those were (no more than some are named).
    pub left_count: u64,
    /// Why it ended before the end; what is in `made` is whole.
    pub error: Option<Error>,
}

impl Received {
    fn leave(&mut self, name: &[u8], why: &str) {
        self.left_count += 1;
        if self.left.len() < MOST_LEFT {
            self.left.push((OsString::from_vec(name.to_vec()), why.into()));
        }
    }
}

/// A name's parts as they are, or None where one may not be made.
fn exact(name: &[u8]) -> Option<Parts> {
    let parts: Parts = name.split(|&b| b == b'/').map(<[u8]>::to_vec).collect();
    let bad = |p: &Vec<u8>| p.is_empty() || p == b"." || p == b".." || p.len() > MAX_PART || p.contains(&0);
    (parts.len() <= MAX_DEPTH && !parts.iter().any(bad)).then_some(parts)
}

/// The item coming in now.
struct Item {
    name: Vec<u8>,
    /// None: not wanted, read and dropped.
    make: Option<Maker>,
    /// The folders' modes, set once nothing more is made in them.
    dirs: Vec<(Parts, u32)>,
}

/// Makes what comes from `r` in `into`. At most `most` bytes of contents are
/// taken. `r` is to give up by itself when `progress.stop` is set.
pub fn receive(r: &mut impl Read, into: &Path, most: u64, places: &mut dyn Places, progress: &Progress) -> Received {
    let mut got = Received::default();
    let hidden = match hidden_folder(into) {
        Ok(h) => h,
        Err(e) => {
            got.error = Some(e);
            return got;
        }
    };
    if let Err(e) = take(r, &hidden, most, places, progress, &mut got) {
        got.error = Some(if progress.stop.load(Ordering::Relaxed) { Error::Stopped } else { e });
    }
    let _ = fs::remove_dir_all(&hidden);
    got
}

fn take(
    r: &mut impl Read,
    hidden: &Path,
    most: u64,
    places: &mut dyn Places,
    progress: &Progress,
    got: &mut Received,
) -> Result<(), Error> {
    let mut item: Option<Item> = None;
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let (mut entries, mut written) = (0u64, 0u64);
    // The file whose contents come now: its name, and how much is to come.
    let mut file: Option<(Vec<u8>, u64)> = None;
    loop {
        let m = stream::read_message(r)?;
        if progress.stop.load(Ordering::Relaxed) {
            return Err(Error::Stopped);
        }
        // Whatever follows a file's contents ends it; one that is short
        // without a word of it is not whole either.
        if !matches!(m, Message::Data(_))
            && let Some((name, rest)) = file.take()
        {
            let told = matches!(&m, Message::Left { name: n, .. } if *n == name);
            if rest > 0 || told {
                if let Some(make) = item.as_mut().and_then(|i| i.make.as_mut()) {
                    make.drop_open();
                }
                if !told {
                    got.leave(&name, "not all of it came");
                }
            }
        }
        match m {
            Message::Entry(h) => {
                entries += 1;
                if entries > MOST_ENTRIES {
                    return Err(Error::Unreadable("too many items".into()));
                }
                let Some(parts) = exact(&h.name) else {
                    got.leave(&h.name, "its name cannot be used here");
                    continue;
                };
                if item.as_ref().is_none_or(|i| i.name != parts[0]) {
                    if let Some(done) = item.take() {
                        placed(done, hidden, places, got)?;
                    }
                    // (Come back to, it would take the place of the first.)
                    if !seen.insert(parts[0].clone()) {
                        return Err(Error::Unreadable("an item came twice".into()));
                    }
                    let wanted = places.wanted(OsStr::from_bytes(&parts[0]));
                    item = Some(Item {
                        name: parts[0].clone(),
                        make: wanted.then(|| Maker::new(hidden, None)),
                        dirs: Vec::new(),
                    });
                }
                if h.kind == Kind::File {
                    file = Some((h.name.clone(), h.size.unwrap_or(0)));
                }
                let Some(Item { make: Some(make), dirs, .. }) = &mut item else { continue };
                entry(make, dirs, parts, h, got)?;
            }
            Message::Data(d) => {
                let n = d.len() as u64;
                written = written.saturating_add(n);
                match &mut file {
                    Some((_, rest)) if *rest >= n && written <= most => *rest -= n,
                    _ => return Err(Error::Unreadable("more came than was said".into())),
                }
                if let Some(make) = item.as_mut().and_then(|i| i.make.as_mut()) {
                    make.data(&d)?;
                }
                progress.done.fetch_add(n, Ordering::Relaxed);
            }
            Message::Left { name, why } => got.leave(&name, &why),
            Message::NeedsPassword => return Err(Error::Unreadable("an answer that is not a copy's".into())),
            Message::Failed(why) => return Err(Error::Unreadable(why)),
            Message::End => break,
        }
    }
    if let Some(done) = item.take() {
        placed(done, hidden, places, got)?;
    }
    Ok(())
}

fn entry(
    make: &mut Maker,
    dirs: &mut Vec<(Parts, u32)>,
    parts: Parts,
    h: Header,
    got: &mut Received,
) -> Result<(), Error> {
    match h.kind {
        // By itself it leads to something beside it here, which is not what
        // it led to there.
        Kind::Symlink if parts.len() == 1 => {
            make.finish()?;
            got.leave(&h.name, "a link to something that was not copied");
            return Ok(());
        }
        // Never sent (send.rs).
        Kind::Hardlink | Kind::Other => return Err(Error::Unreadable("something that is not a file".into())),
        Kind::File if !h.link.is_empty() => return Err(Error::Unreadable("a file that is a link".into())),
        Kind::Dir => dirs.push((parts.clone(), h.perm)),
        _ => {}
    }
    Ok(make.entry(parts, h)?)
}

/// An item whose last entry has come, given its place.
fn placed(item: Item, hidden: &Path, places: &mut dyn Places, got: &mut Received) -> Result<(), Error> {
    let Some(make) = item.make else { return Ok(()) };
    let made = make.done()?;
    let at = path_of(hidden, std::slice::from_ref(&item.name));
    let mut out = made.skipped;
    if at.symlink_metadata().is_ok() {
        let to = places.place(&at, OsStr::from_bytes(&item.name))?;
        got.made.push(to.clone());
        out += recheck_links(&to, &made.links);
        // The deepest first: one that may not be entered hides those in it.
        for (parts, perm) in item.dirs.iter().rev() {
            use std::os::unix::fs::PermissionsExt;
            let dir = path_of(&to, &parts[1..]);
            if dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(perm & 0o755 | 0o700));
            }
        }
    }
    if out > 0 {
        got.leave(&item.name, "links in it that lead out of it, or names that cannot be used here, were left out");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::send::send;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::atomic::AtomicBool;

    struct Into_(PathBuf, Vec<&'static str>);

    impl Places for Into_ {
        fn wanted(&mut self, name: &OsStr) -> bool {
            !self.1.iter().any(|n| *n == name)
        }
        fn place(&mut self, whole: &Path, name: &OsStr) -> io::Result<PathBuf> {
            let to = self.0.join(name);
            fs::rename(whole, &to).map(|()| to)
        }
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-receive-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("to")).unwrap();
        d
    }

    fn get(d: &Path, bytes: &[u8], skip: Vec<&'static str>) -> Received {
        let to = d.join("to");
        let got = receive(&mut &bytes[..], &to, u64::MAX, &mut Into_(to.clone(), skip), &Progress::default());
        let hidden = |e: fs::DirEntry| e.file_name().as_bytes().starts_with(b".vergence");
        assert!(!fs::read_dir(&to).unwrap().flatten().any(hidden), "nothing half done stays");
        got
    }

    fn head(kind: Kind, name: &str, size: u64, link: &str) -> Header {
        Header { kind, perm: 0o7777, mtime: 5, size: Some(size), name: name.into(), link: link.into() }
    }

    #[test]
    fn what_is_sent_arrives_as_it_was() {
        let d = tmp("whole");
        let top = d.join("top");
        fs::create_dir_all(top.join("in")).unwrap();
        fs::write(top.join("in/a\\b"), "words").unwrap();
        fs::write(top.join("run.desktop"), "x").unwrap();
        fs::set_permissions(top.join("run.desktop"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(top.join("in"), fs::Permissions::from_mode(0o700)).unwrap();
        symlink("in/a\\b", top.join("good")).unwrap();
        symlink("/etc/passwd", top.join("out")).unwrap();
        fs::write(d.join("one"), "1").unwrap();
        fs::write(d.join("no"), "2").unwrap();
        let mut b = Vec::new();
        send(&[top, d.join("one"), d.join("no")], &mut b, &AtomicBool::new(false)).unwrap();
        let got = get(&d, &b, vec!["no"]);
        assert!(got.error.is_none(), "{:?}", got.error);
        let to = d.join("to");
        assert_eq!(got.made, vec![to.join("top"), to.join("one")]);
        assert_eq!(fs::read(to.join("top/in/a\\b")).unwrap(), b"words", "a backslash is a letter");
        let mode = |p: &str| to.join(p).metadata().unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode("top/in"), 0o700, "a closed folder stays closed");
        assert_eq!(mode("top/run.desktop") & 0o111, 0, "a launcher asks before it starts");
        assert!(!to.join("no").exists());
        assert!(to.join("top/out").symlink_metadata().is_err() && got.left_count == 1, "a link out is left out");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn whole_items_stay_when_it_ends_early() {
        let d = tmp("early");
        let mut b = Vec::new();
        stream::write_entry(&mut b, &head(Kind::File, "a", 2, "")).unwrap();
        stream::write_data(&mut b, b"ok").unwrap();
        stream::write_entry(&mut b, &head(Kind::File, "b", 9, "")).unwrap();
        stream::write_data(&mut b, b"half").unwrap();
        let got = get(&d, &b, vec![]);
        assert!(got.error.is_some());
        assert_eq!(got.made, vec![d.join("to/a")]);
        // Short, but the rest came: named, and not there.
        stream::write_entry(&mut b, &head(Kind::File, "c", 0, "")).unwrap();
        stream::write_end(&mut b).unwrap();
        fs::remove_file(d.join("to/a")).unwrap();
        let got = get(&d, &b, vec![]);
        assert!(got.error.is_none() && got.left[0].0 == "b" && !d.join("to/b").exists() && d.join("to/c").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn nothing_hostile_gets_out() {
        let d = tmp("hostile");
        for name in ["../x", "/x", "a/../../x", "", ".", "a//b", "a/\0"] {
            let mut b = Vec::new();
            stream::write_entry(&mut b, &head(Kind::File, name, 1, "")).unwrap();
            stream::write_data(&mut b, b"x").unwrap();
            stream::write_end(&mut b).unwrap();
            let got = get(&d, &b, vec![]);
            assert!(got.made.is_empty(), "{name:?}");
        }
        assert!(!d.join("x").exists());
        // Through a link, more than was said, an item twice, a device.
        let cases: [&[(Header, &[u8])]; 4] = [
            &[
                (head(Kind::Dir, "t", 0, ""), b""),
                (head(Kind::Symlink, "t/l", 0, "../.."), b""),
                (head(Kind::File, "t/l/x", 1, ""), b"x"),
            ],
            &[(head(Kind::File, "m", 1, ""), b"xx")],
            &[
                (head(Kind::File, "p", 0, ""), b""),
                (head(Kind::File, "q", 0, ""), b""),
                (head(Kind::File, "p", 0, ""), b""),
            ],
            &[(head(Kind::Other, "dev", 0, ""), b"")],
        ];
        for (i, case) in cases.iter().enumerate() {
            let mut b = Vec::new();
            for (h, data) in *case {
                stream::write_entry(&mut b, h).unwrap();
                stream::write_data(&mut b, data).unwrap();
            }
            stream::write_end(&mut b).unwrap();
            let got = get(&d, &b, vec![]);
            assert_eq!(got.error.is_some(), i > 0, "case {i}: {:?}", got.error);
        }
        assert!(!d.join("x").exists() && !d.join("to/x").exists());
        assert!(fs::symlink_metadata(d.join("to/t/l")).is_ok_and(|m| m.is_dir()), "a folder, not the link");
        assert!(!d.join("to/m").exists());
        fs::remove_dir_all(&d).unwrap();
    }
}
