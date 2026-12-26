//! Whether a process above another is the system's sshd: the server asks
//! before it lets a Vergence Remote connection in as an SSH login (its
//! remote.rs). Only root may read which program a process of root's runs, and
//! the name anyone may read is the caller's to choose: sudo run through a
//! link called sshd is a process of root's named sshd. So vdm looks. It
//! answers yes or no, only about a process of the account that asks and one
//! above it.
//!
//! The question goes over the elevate socket, on a connection of its own. The
//! server's standing connection on the session socket is its registration for
//! the lock before sleep, and an older vdm ends that at a message it does not
//! know; it has none at all from a session with no monitors. On the elevate
//! socket an older vdm says it could not read the request.

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use vergence_sysinfo::procs::Identity;

use crate::proto::{self, FromVdm, ProtoError, Service, ToVdm};

/// The question: is `above`, a process above `pid`, the system's sshd? Each
/// with its start (procs::Identity's), so that a number used again since is
/// not taken for the process meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Question {
    pub pid: u32,
    pub started: u64,
    pub above: u32,
    pub above_started: u64,
}

/// What vdm said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    Yes,
    No,
    /// No vdm runs here, or it is an older one that has no answer.
    Unknown,
}

/// How long vdm may take: longer than it waits for the sessions to lock
/// before sleep, when it does nothing else.
const LIMIT: Duration = Duration::from_secs(8);

/// Asks vdm.
pub fn ask(q: Question) -> Said {
    match UnixStream::connect(crate::paths::ELEVATE_SOCKET) {
        Ok(s) => ask_on(&s, q, LIMIT),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => Said::Unknown,
        Err(_) => Said::No,
    }
}

/// A vdm that is there but does not answer in time says No, not Unknown: any
/// account can keep it busy.
fn ask_on(s: &UnixStream, q: Question, limit: Duration) -> Said {
    // In one write: vdm reads both within a second of the connection.
    let mut b = Vec::new();
    let _ = proto::send_to_vdm(&mut b, &ToVdm::Hello { version: proto::VERSION, service: Service::Elevate });
    let _ = proto::send_to_vdm(&mut b, &ToVdm::IsSshd(q));
    let gone = |e: &io::Error| {
        matches!(e.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe)
    };
    if let Err(e) = (&*s).write_all(&b) {
        return if gone(&e) { Said::Unknown } else { Said::No };
    }
    match proto::read_from_vdm(&mut crate::sys::Deadline { stream: s, until: Instant::now() + limit }) {
        Ok(FromVdm::Sshd(true)) => Said::Yes,
        // An older vdm: it could not read the request, or just closed.
        Ok(FromVdm::Error(_)) => Said::Unknown,
        Err(ProtoError::Io(e)) if gone(&e) => Said::Unknown,
        _ => Said::No,
    }
}

/// vdm's answer to `uid`, the account that asks.
pub fn answer(q: &Question, uid: u32) -> bool {
    let program = |pid| crate::elevate::program_path(pid).filter(|p| crate::elevate::installed_by_root(p));
    check(q, uid, vergence_sysinfo::procs::identity, program)
}

/// `program`: the file a process runs, if root installed it.
fn check(
    q: &Question,
    uid: u32,
    identity: impl Fn(u32) -> Option<Identity>,
    program: impl Fn(u32) -> Option<PathBuf>,
) -> bool {
    // A start is counted from the clock, which may be set right between the
    // server's look and this one: a second either way is the same start.
    let same = |id: &Identity, started: u64| id.started.abs_diff(started) <= 1;
    let sshd = || identity(q.above).is_some_and(|id| id.uid == 0 && same(&id, q.above_started));
    let Some(id) = identity(q.pid).filter(|id| id.uid == uid && same(id, q.started)) else { return false };
    let mut p = id.ppid;
    for _ in 0..16 {
        if p == q.above {
            // Its start again after the look at its program: still that process.
            return sshd() && program(q.above).is_some_and(|f| is_sshd(&f)) && sshd();
        }
        if p <= 1 {
            return false;
        }
        let Some(id) = identity(p) else { return false };
        p = id.ppid;
    }
    false
}

/// OpenSSH's program above a login. Before 9.8 it is sshd (/usr/bin on Void,
/// /usr/sbin on Debian and FreeBSD), since then sshd-session, which sshd
/// starts for each connection (/usr/libexec on Void and FreeBSD,
/// /usr/lib/openssh on Debian). Its third, sshd-auth, only checks who logs in:
/// it is never above what they run. The folder is not looked at, for each
/// system has its own: that root installed the file is (elevate.rs
/// installed_by_root), and no one else can put one in such a folder.
fn is_sshd(program: &Path) -> bool {
    program.file_name().is_some_and(|n| n == "sshd" || n == "sshd-session")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// pid, name, uid, parent, the program root installed it runs; each
    /// started at 1000 + its pid.
    type Row = (u32, &'static str, u32, u32, &'static str);

    fn asked(table: &[Row], q: Question, uid: u32) -> bool {
        let row = |pid: u32| table.iter().find(|r| r.0 == pid);
        check(
            &q,
            uid,
            |pid| {
                row(pid).map(|&(pid, name, uid, ppid, _)| Identity {
                    started: 1000 + pid as u64,
                    name: name.into(),
                    uid,
                    ppid,
                    kernel: false,
                })
            },
            |pid| row(pid).filter(|r| !r.4.is_empty()).map(|r| r.4.into()),
        )
    }

    fn q(pid: u32, above: u32) -> Question {
        Question { pid, started: 1000 + pid as u64, above, above_started: 1000 + above as u64 }
    }

    /// A login as OpenSSH runs it, `sshd` its program above the login.
    fn login(name: &'static str, sshd: &'static str) -> Vec<Row> {
        vec![
            (50, "vergence-remote", 1000, 45, "/usr/bin/vergence-remote"),
            (45, "bash", 1000, 40, "/usr/bin/bash"),
            (40, name, 1000, 30, sshd),
            (30, name, 0, 20, sshd),
            (20, "sshd", 0, 1, "/usr/sbin/sshd"),
        ]
    }

    #[test]
    fn a_login_before_and_after_the_split() {
        for (name, sshd) in [
            ("sshd", "/usr/bin/sshd"),
            ("sshd", "/usr/sbin/sshd"),
            ("sshd-session", "/usr/libexec/sshd-session"),
            ("sshd-session", "/usr/lib/openssh/sshd-session"),
        ] {
            assert!(asked(&login(name, sshd), q(50, 30), 1000), "{sshd}");
        }
    }

    #[test]
    fn a_name_alone_is_no_sshd() {
        // sudo through a link called sshd, running the person's script.
        let posing = login("sshd", "/usr/bin/sudo");
        assert!(!asked(&posing, q(50, 30), 1000));
        // Called sshd, but root did not install it.
        assert!(!asked(&login("sshd", ""), q(50, 30), 1000));
        // The login's own process, not root's.
        assert!(!asked(&login("sshd-session", "/usr/libexec/sshd-session"), q(50, 40), 1000));
        assert!(!is_sshd(Path::new("/usr/libexec/sshd-auth")));
    }

    #[test]
    fn only_what_is_above_a_process_of_the_asker_s_own() {
        let mut t = login("sshd-session", "/usr/libexec/sshd-session");
        t.push((60, "vergence-remote", 1000, 1, "/usr/bin/vergence-remote"));
        assert!(!asked(&t, q(60, 30), 1000), "an sshd that is not above it");
        assert!(!asked(&t, q(50, 30), 1001), "another account's process");
        assert!(!asked(&t, q(51, 30), 1000), "no such process");
        // A number used again: another start.
        assert!(!asked(&t, Question { started: 1040, ..q(50, 30) }, 1000));
        assert!(!asked(&t, Question { above_started: 1020, ..q(50, 30) }, 1000));
        assert!(asked(&t, Question { above_started: 1031, ..q(50, 30) }, 1000), "the clock set right by a second");
    }

    /// The question over a socket pair, vdm's end played by `vdm`, which has
    /// read the request.
    fn over_a_pair(vdm: impl FnOnce(UnixStream) + Send + 'static) -> Said {
        let (server, theirs) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            let mut r = crate::sys::Deadline { stream: &theirs, until: Instant::now() + Duration::from_secs(5) };
            assert!(matches!(proto::read_to_vdm(&mut r).unwrap(), ToVdm::Hello { service: Service::Elevate, .. }));
            assert!(matches!(proto::read_to_vdm(&mut r).unwrap(), ToVdm::IsSshd(a) if a == q(50, 30)));
            vdm(theirs);
        });
        let said = ask_on(&server, q(50, 30), Duration::from_millis(300));
        t.join().unwrap();
        said
    }

    #[test]
    fn what_vdm_says() {
        for (sshd, said) in [("/usr/bin/sshd", Said::Yes), ("/usr/bin/sudo", Said::No)] {
            let vdm = move |mut s: UnixStream| {
                let yes = asked(&login("sshd", sshd), q(50, 30), 1000);
                proto::send_from_vdm(&mut s, &FromVdm::Sshd(yes)).unwrap();
            };
            assert_eq!(over_a_pair(vdm), said);
        }
    }

    #[test]
    fn an_older_vdm_is_unknown_and_a_silent_one_is_no() {
        let could_not_read = |mut s: UnixStream| {
            proto::send_from_vdm(&mut s, &FromVdm::Error("vdm could not read the request".into())).unwrap();
            proto::send_from_vdm(&mut s, &FromVdm::Done { ok: false, wait: 0 }).unwrap();
        };
        assert_eq!(over_a_pair(could_not_read), Said::Unknown);
        assert_eq!(over_a_pair(drop), Said::Unknown, "one that just closes");
        assert_eq!(
            over_a_pair(|s| {
                std::thread::sleep(Duration::from_millis(600));
                drop(s)
            }),
            Said::No
        );
    }
}
