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

/// How long all of it may take: longer than vdm waits for the sessions to
/// lock before sleep, when it does nothing else.
const LIMIT: Duration = Duration::from_secs(8);
/// How long a vdm that is starting again has to be there.
const RESTART: Duration = Duration::from_secs(2);

/// Asks vdm.
///
/// Unknown gives the caller's older, weaker rule back, so only what a program
/// without root cannot bring about is Unknown, and only when it is so twice:
///
/// - An older vdm's exact words. One that knows the question says something
///   else of a request cut short, which any program of the person's can bring
///   about by stopping their server halfway.
/// - No vdm: its socket is not there, or nothing listens on it. The folder is
///   root's, and only root ends vdm. Asked again after a moment, for a vdm
///   that is starting again.
///
/// The rest is No: no answer in time or no room in vdm's queue (any account
/// can keep it busy), a connection closed with no answer twice (once is a vdm
/// that ended with the question waiting: asked again), and whatever this
/// process runs out of (descriptors, threads).
pub fn ask(q: Question) -> Said {
    ask_at(Path::new(crate::paths::ELEVATE_SOCKET), q, LIMIT, RESTART)
}

fn ask_at(socket: &Path, q: Question, limit: Duration, restart: Duration) -> Said {
    let until = Instant::now() + limit;
    let mut heard = ask_once(socket, q, until);
    if heard == Heard::Closed {
        heard = ask_once(socket, q, until);
    }
    let heard = match heard {
        Heard::None if !socket.parent().is_some_and(Path::exists) => return Said::Unknown,
        Heard::None if until.saturating_duration_since(Instant::now()) <= restart => return Said::No,
        Heard::None => {
            std::thread::sleep(restart);
            ask_once(socket, q, until)
        }
        Heard::Older => ask_once(socket, q, until),
        said => said,
    };
    match heard {
        Heard::Yes => Said::Yes,
        Heard::No | Heard::Closed => Said::No,
        Heard::Older | Heard::None => Said::Unknown,
    }
}

/// What came of asking once.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Yes,
    No,
    /// An older vdm: it does not know the question.
    Older,
    /// No vdm listens.
    None,
    /// The connection closed with no answer: vdm ended under the question.
    Closed,
}

fn ask_once(socket: &Path, q: Question, until: Instant) -> Heard {
    match connect(socket, until) {
        Ok(s) => ask_on(&s, q, until),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => Heard::None,
        Err(_) => Heard::No,
    }
}

/// A connection by `until`. While the queue is full connect waits, with no
/// limit of its own: on a thread, which ends once there is room.
fn connect(socket: &Path, until: Instant) -> io::Result<UnixStream> {
    let (tx, rx) = std::sync::mpsc::channel();
    let socket = socket.to_path_buf();
    std::thread::Builder::new().name("ask-vdm".into()).spawn(move || tx.send(UnixStream::connect(socket)))?;
    rx.recv_timeout(until.saturating_duration_since(Instant::now()))
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

fn ask_on(s: &UnixStream, q: Question, until: Instant) -> Heard {
    // In one write: vdm reads both within a second of the connection.
    let mut b = Vec::new();
    let _ = proto::send_to_vdm(&mut b, &ToVdm::Hello { version: proto::VERSION, service: Service::Elevate });
    let _ = proto::send_to_vdm(&mut b, &ToVdm::IsSshd(q));
    let ended = |e: &io::Error| {
        matches!(e.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe)
    };
    if let Err(e) = (&*s).write_all(&b) {
        return if ended(&e) { Heard::Closed } else { Heard::No };
    }
    match proto::read_from_vdm(&mut crate::sys::Deadline { stream: s, until }) {
        Ok(FromVdm::Sshd(true)) => Heard::Yes,
        Ok(FromVdm::Error(why)) if why == proto::NOT_READ => Heard::Older,
        Err(ProtoError::Io(e)) if ended(&e) => Heard::Closed,
        _ => Heard::No,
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
    fn over_a_pair(vdm: impl FnOnce(UnixStream) + Send + 'static) -> Heard {
        let (server, theirs) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            let mut r = crate::sys::Deadline { stream: &theirs, until: Instant::now() + Duration::from_secs(5) };
            assert!(matches!(proto::read_request(&mut r).unwrap(), ToVdm::IsSshd(a) if a == q(50, 30)));
            vdm(theirs);
        });
        let heard = ask_on(&server, q(50, 30), Instant::now() + Duration::from_millis(300));
        t.join().unwrap();
        heard
    }

    fn refuse(mut s: UnixStream, why: &str) {
        proto::send_from_vdm(&mut s, &FromVdm::Error(why.into())).unwrap();
        let _ = proto::send_from_vdm(&mut s, &FromVdm::Done { ok: false, wait: 0 });
    }

    #[test]
    fn what_vdm_says() {
        for (sshd, said) in [("/usr/bin/sshd", Heard::Yes), ("/usr/bin/sudo", Heard::No)] {
            let vdm = move |mut s: UnixStream| {
                let yes = asked(&login("sshd", sshd), q(50, 30), 1000);
                proto::send_from_vdm(&mut s, &FromVdm::Sshd(yes)).unwrap();
            };
            assert_eq!(over_a_pair(vdm), said);
        }
    }

    #[test]
    fn only_an_older_vdm_s_own_words_are_an_older_vdm() {
        assert_eq!(over_a_pair(|s| refuse(s, "vdm could not read the request")), Heard::Older);
        assert_eq!(over_a_pair(|s| refuse(s, proto::CUT_SHORT)), Heard::No);
        assert_eq!(over_a_pair(drop), Heard::Closed);
        let silent = |s| {
            std::thread::sleep(Duration::from_millis(600));
            drop(s)
        };
        assert_eq!(over_a_pair(silent), Heard::No);
    }

    /// A folder for a stand-in vdm's socket, gone when dropped.
    struct Place(PathBuf);
    impl Place {
        fn new(name: &str) -> Place {
            let dir = std::env::temp_dir().join(format!("vergence-sshd-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Place(dir)
        }
        fn socket(&self) -> PathBuf {
            self.0.join("elevate")
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const SHORT: Duration = Duration::from_millis(500);

    #[test]
    fn an_older_vdm_is_believed_the_second_time() {
        let place = Place::new("older");
        let listener = std::os::unix::net::UnixListener::bind(place.socket()).unwrap();
        // Each answer in turn: None for an older vdm's.
        let answers = [None, None, None, Some(false), None, Some(true)];
        let t = std::thread::spawn(move || {
            for a in answers {
                let (mut s, _) = listener.accept().unwrap();
                proto::read_request(&mut &s).unwrap();
                match a {
                    None => refuse(s, proto::NOT_READ),
                    Some(yes) => proto::send_from_vdm(&mut s, &FromVdm::Sshd(yes)).unwrap(),
                }
            }
        });
        for said in [Said::Unknown, Said::No, Said::Yes] {
            assert_eq!(ask_at(&place.socket(), q(50, 30), SHORT * 10, Duration::ZERO), said);
        }
        t.join().unwrap();
    }

    #[test]
    fn a_vdm_that_starts_again_is_waited_for() {
        let place = Place::new("again");
        let ask = |restart| ask_at(&place.socket(), q(50, 30), SHORT * 10, restart);
        assert_eq!(ask(Duration::ZERO), Said::Unknown, "none");
        assert_eq!(
            ask_at(&place.0.join("no/elevate"), q(50, 30), SHORT, SHORT * 100),
            Said::Unknown,
            "not even a folder"
        );
        // One that ended leaves a socket nothing listens on; then it is back.
        drop(std::os::unix::net::UnixListener::bind(place.socket()).unwrap());
        assert_eq!(ask(Duration::ZERO), Said::Unknown, "ended");
        let socket = place.socket();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            std::fs::remove_file(&socket).unwrap();
            let (mut s, _) = std::os::unix::net::UnixListener::bind(&socket).unwrap().accept().unwrap();
            proto::read_request(&mut &s).unwrap();
            proto::send_from_vdm(&mut s, &FromVdm::Sshd(false)).unwrap();
        });
        assert_eq!(ask(SHORT), Said::No);
        t.join().unwrap();
    }

    /// A vdm that ends with the question waiting closes the connection.
    #[test]
    fn a_vdm_that_ends_under_the_question_is_asked_again() {
        let place = Place::new("ends");
        let socket = place.socket();
        let bind = || {
            let _ = std::fs::remove_file(&socket);
            std::os::unix::net::UnixListener::bind(&socket).unwrap()
        };
        // Closed so many times, the socket gone meanwhile (it is back after
        // a moment) or not; then yes.
        for (closes, gone, said) in [(1, false, Said::Yes), (1, true, Said::Yes), (2, false, Said::No)] {
            let mut listener = bind();
            std::thread::scope(|t| {
                t.spawn(|| {
                    for _ in 0..closes {
                        let (s, _) = listener.accept().unwrap();
                        proto::read_request(&mut &s).unwrap();
                        if gone {
                            std::fs::remove_file(&socket).unwrap();
                        }
                    }
                    if gone {
                        std::thread::sleep(Duration::from_millis(100));
                        listener = bind();
                    }
                    if said == Said::Yes {
                        listener.set_nonblocking(true).unwrap();
                        let until = Instant::now() + SHORT * 4;
                        while Instant::now() < until {
                            if let Ok((mut s, _)) = listener.accept() {
                                s.set_nonblocking(false).unwrap();
                                proto::read_request(&mut &s).unwrap();
                                proto::send_from_vdm(&mut s, &FromVdm::Sshd(true)).unwrap();
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    }
                });
                assert_eq!(ask_at(&socket, q(50, 30), SHORT * 10, SHORT), said, "{closes} {gone}");
            });
        }
        // Not past the limit: with no time to wait for one, no.
        let listener = bind();
        std::thread::scope(|t| {
            t.spawn(|| {
                let (s, _) = listener.accept().unwrap();
                std::fs::remove_file(&socket).unwrap();
                proto::read_request(&mut &s).unwrap();
            });
            let since = Instant::now();
            assert_eq!(ask_at(&socket, q(50, 30), SHORT, SHORT * 4), Said::No);
            assert!(since.elapsed() < SHORT * 3, "{:?}", since.elapsed());
        });
    }

    /// Connections nobody takes fill the queue: a no within the limit.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_full_queue_is_no_in_time() {
        unsafe extern "C" {
            fn listen(fd: i32, backlog: i32) -> i32;
        }
        let place = Place::new("full");
        let listener = std::os::unix::net::UnixListener::bind(place.socket()).unwrap();
        // SAFETY: our own listening socket; its queue made one long.
        assert_eq!(unsafe { listen(std::os::fd::AsRawFd::as_raw_fd(&listener), 0) }, 0);
        let _first = UnixStream::connect(place.socket()).unwrap();
        let since = Instant::now();
        assert_eq!(ask_at(&place.socket(), q(50, 30), SHORT, Duration::ZERO), Said::No);
        assert!(since.elapsed() < SHORT * 4, "{:?}", since.elapsed());
    }
}
