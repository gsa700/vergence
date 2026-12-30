//! No Remote back to where it started: a session shown inside itself, each
//! screen in the other without end, is refused.
//!
//! Every session has a number of its own, random and naming nothing. The
//! server keeps it, and the numbers of the sessions viewing it now, in a file
//! beside its sockets. A viewer hands all of those on when it connects
//! (`vergence-remote --from=`), and a session that finds its own among them is
//! being shown, near or far, where it would now be opened. An older
//! `vergence-remote` passes over the option, and an older viewer has none:
//! those connect as before.
//!
//! It keeps a person from a useless picture and guards nothing: what a viewer
//! says here is its own word.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const OPTION: &str = "--from=";
/// More sessions than anyone looks through, one in another.
const MOST: usize = 16;

/// Where the session named `session` keeps its numbers. Not called as the
/// sockets are, which are looked for by their names.
pub fn file(runtime: &Path, session: &str) -> PathBuf {
    runtime.join(format!("vergence-loop-{session}"))
}

/// The numbers in `s`, separated by commas: sixteen hex digits each, once.
pub fn ids(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in s.trim().split(',') {
        let whole = id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if whole && out.len() < MOST && !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    }
    out
}

/// The numbers that `vergence-remote` was started with.
pub fn from_args(args: &[String]) -> Vec<String> {
    args.iter().find_map(|a| a.strip_prefix(OPTION)).map(ids).unwrap_or_default()
}

/// The session's own number and its viewers', written for its programs: whole
/// or not at all, and for this user only.
pub fn write(file: &Path, own: &str, viewers: &[String]) -> std::io::Result<()> {
    let all = std::iter::once(own).chain(viewers.iter().map(String::as_str)).collect::<Vec<_>>().join(",");
    let new = file.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    f.write_all(ids(&all).join(",").as_bytes())?;
    std::fs::rename(&new, file)
}

/// What a viewer in this session adds to its command; None where Vergence
/// Remote is off here, for then nobody can come back to it.
pub fn option() -> Option<String> {
    said(&vergence_protocol::socket_path()?)
}

fn said(bus: &Path) -> Option<String> {
    let all = ids(&std::fs::read_to_string(file(bus.parent()?, &vergence_protocol::session_of(bus)?)).ok()?);
    (!all.is_empty()).then(|| format!("{OPTION}{}", all.join(",")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_s_numbers_reach_the_far_side() {
        let dir = std::env::temp_dir().join(format!("vergence-chain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = dir.join("vergence-bus-1");
        assert_eq!(said(&bus), None);
        let (own, other) = ("0123456789abcdef", "fedcba9876543210".to_string());
        write(&file(&dir, "1"), own, &[other.clone(), other.clone()]).unwrap();
        let option = said(&bus).unwrap();
        assert_eq!(from_args(&["vergence-remote".into(), "--pointer".into(), option]), [own.to_string(), other]);
        write(&file(&dir, "1"), own, &[]).unwrap();
        assert_eq!(said(&bus).as_deref(), Some("--from=0123456789abcdef"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_numbers_are_taken() {
        assert!(ids("").is_empty());
        assert!(ids("0123456789ABCDEF,short,0123456789abcdef0,$(id)").is_empty());
        let many = (0..40).map(|n| format!("{n:016x}")).collect::<Vec<_>>().join(",");
        assert_eq!(ids(&many).len(), MOST);
    }
}
