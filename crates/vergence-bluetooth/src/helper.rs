//! vdm-bluetooth: BlueZ asked on behalf of the people at the machine, and nobody else.
//!
//! BlueZ's D-Bus policy as shipped lets every local account call it: one logged in over the
//! network can pair a keyboard of its own, and a paired keyboard types into whatever session
//! is on the screen. So Vergence's own policy (tools/linux/vergence-bluetooth.conf) leaves
//! pairing, the pairing agent, looking for devices and forgetting them to root, and this root
//! program, started and kept by vdm, does them for whoever vdm says has a session at the
//! machine. (What sound needs of BlueZ, PipeWire's own calls, stays open to the session.)
//!
//! It offers one socket ([`vergence_dm::paths::BLUETOOTH_SOCKET`], any account may connect).
//! Who connected is the kernel's word ([`vergence_dm::sys::peer_uid`]), never a name sent; vdm
//! is asked whether that account is at the machine ([`vergence_dm::bluetooth::at_machine`]).
//! One that is gets a conversation with BlueZ of its own ([`crate::run`], with its own pairing
//! agent), driven by the lines of [`crate::wire`]: only those commands, only on a device's
//! path. The conversation lasts as long as the connection: the settings app's page closing
//! ends it, and with it the looking for devices and the agent.
//!
//! The other end is [`through`]: what the settings app runs in place of [`crate::run`].
//!
//! Start reading: [`serve`], then [`through`].

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use crate::wire::{self, LINE_MOST};
use crate::{Command, Event, Problem};

/// The most conversations at once (a settings window each): more are told the helper is busy.
pub const AT_ONCE: usize = 4;
/// How long a program is given to take a line before it is let go.
const WRITE_WAIT: Duration = Duration::from_secs(5);
/// How long [`through`] waits on the helper before looking for a command.
const WAIT: Duration = Duration::from_millis(250);

/// A conversation with BlueZ as [`serve`] is given it: [`crate::run`], or a test's stand-in.
type Converse = dyn Fn(Receiver<Command>, &mut dyn FnMut(Event) -> bool) + Sync;

/// Whole lines out of a stream, read as they come. A line longer than [`LINE_MOST`] is an error.
struct Lines {
    buf: Vec<u8>,
    ended: bool,
}

/// What [`Lines::next`] found.
enum Next {
    Line(String),
    /// Nothing whole yet (the wait ran out).
    Wait,
    /// The other end closed.
    End,
}

impl Lines {
    fn new() -> Lines {
        Lines { buf: Vec::new(), ended: false }
    }

    fn next(&mut self, from: &mut impl Read) -> io::Result<Next> {
        loop {
            if let Some(at) = self.buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=at).collect();
                return String::from_utf8(line[..at].to_vec())
                    .map(Next::Line)
                    .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a line that is not text"));
            }
            if self.buf.len() > LINE_MOST {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "a line too long"));
            }
            if self.ended {
                return Ok(Next::End);
            }
            let mut chunk = [0u8; 2048];
            match from.read(&mut chunk) {
                Ok(0) => self.ended = true,
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    return Ok(Next::Wait);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

fn write_lines(to: &mut impl Write, lines: &[String]) -> io::Result<()> {
    let mut all = String::new();
    for l in lines {
        all.push_str(l);
        all.push('\n');
    }
    to.write_all(all.as_bytes())
}

fn log(line: &str) {
    eprintln!("vdm-bluetooth: {line}");
}

/// The helper: every connection to `listener` that `allowed` says yes to (by the account that
/// connected) gets a conversation of its own, `converse` (in the program, [`crate::run`]), on a
/// thread of its own. Returns only when the socket fails.
pub fn serve<A, C>(listener: UnixListener, allowed: A, converse: C) -> io::Error
where
    A: Fn(u32) -> bool,
    C: Fn(Receiver<Command>, &mut dyn FnMut(Event) -> bool) + Send + Sync + 'static,
{
    let converse = Arc::new(converse);
    let talking = Arc::new(AtomicUsize::new(0));
    loop {
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return e,
        };
        let _ = stream.set_write_timeout(Some(WRITE_WAIT));
        let who = vergence_dm::sys::peer_uid(&stream);
        if !who.is_some_and(&allowed) {
            log(&format!("refused account {} (no session at this machine)", who.map_or("?".into(), |u| u.to_string())));
            let _ = write_lines(&mut stream, &wire::event_lines(&Event::Problem(Problem::Refused)));
            continue;
        }
        if talking.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
            talking.fetch_sub(1, Ordering::SeqCst);
            let _ = write_lines(&mut stream, &wire::event_lines(&Event::Problem(Problem::Busy)));
            continue;
        }
        let (converse, talking_here) = (converse.clone(), talking.clone());
        let uid = who.unwrap_or(u32::MAX);
        let started = std::thread::Builder::new().name("conversation".into()).spawn(move || {
            talk(stream, uid, &*converse);
            talking_here.fetch_sub(1, Ordering::SeqCst);
        });
        if let Err(e) = started {
            talking.fetch_sub(1, Ordering::SeqCst);
            log(&format!("no thread for a conversation: {e}"));
        }
    }
}

/// One program's conversation: its lines in as commands (on a thread of their own, so a
/// question's answer is taken while BlueZ is waited on), the events out as lines.
fn talk(stream: UnixStream, uid: u32, converse: &Converse) {
    let (Ok(mut reading), Ok(mut writing)) = (stream.try_clone(), stream.try_clone()) else { return };
    let (tx, rx) = channel();
    let reader = std::thread::Builder::new().name("commands".into()).spawn(move || {
        let mut lines = Lines::new();
        loop {
            match lines.next(&mut reading) {
                Ok(Next::Line(l)) => match wire::command(&l) {
                    Some(c) => {
                        if tx.send(c).is_err() {
                            return;
                        }
                    }
                    None => {
                        // Not a line Vergence writes: whoever sent it is not let go on.
                        let word: String = l.chars().take_while(|c| c.is_ascii_alphanumeric()).take(16).collect();
                        log(&format!("account {uid}: refused {word:?}; let go"));
                        let _ = reading.shutdown(std::net::Shutdown::Both);
                        return;
                    }
                },
                Ok(Next::Wait) => {}
                Ok(Next::End) => return,
                Err(e) => {
                    log(&format!("account {uid}: {e}; let go"));
                    let _ = reading.shutdown(std::net::Shutdown::Both);
                    return;
                }
            }
        }
    });
    if reader.is_err() {
        return;
    }
    converse(rx, &mut |e| write_lines(&mut writing, &wire::event_lines(&e)).is_ok());
    // Over (BlueZ is not there, or the program went): the reader's thread ends with the socket.
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

/// A program's side: [`Command`]s to the helper at `socket`, its [`Event`]s back, on the
/// calling thread until `events` returns false or the commands' sender is dropped; the same
/// shape as [`crate::run`], which the helper runs at the other end.
pub fn through(socket: &Path, commands: Receiver<Command>, mut events: impl FnMut(Event) -> bool) {
    let mut stream = match UnixStream::connect(socket) {
        Ok(s) => s,
        Err(e) => {
            events(Event::Problem(Problem::NoHelper(e.to_string())));
            return;
        }
    };
    let _ = stream.set_read_timeout(Some(WAIT));
    let _ = stream.set_write_timeout(Some(WRITE_WAIT));
    let mut lines = Lines::new();
    let mut reader = wire::Reader::default();
    let mut told_why = false;
    loop {
        loop {
            match commands.try_recv() {
                // One that cannot be sent (wire.rs) is not one the page makes: dropped.
                Ok(c) => {
                    if let Some(line) = wire::command_line(&c)
                        && write_lines(&mut stream, &[line]).is_err()
                    {
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        let event = match lines.next(&mut stream) {
            Ok(Next::Wait) => continue,
            Ok(Next::Line(l)) => match reader.line(&l) {
                Ok(None) => continue,
                Ok(Some(e)) => e,
                Err(e) => Event::Problem(Problem::Lost(e)),
            },
            Ok(Next::End) if told_why => return,
            Ok(Next::End) => Event::Problem(Problem::Lost("The Bluetooth helper ended".into())),
            Err(e) => Event::Problem(Problem::Lost(e.to_string())),
        };
        let last = matches!(event, Event::Problem(_));
        told_why |= last;
        // A problem is the helper's last word, or ours about it: nothing follows either way.
        if !events(event) || last {
            return;
        }
    }
}

/// [`through`] the helper vdm keeps.
pub fn through_vdm(commands: Receiver<Command>, events: impl FnMut(Event) -> bool) {
    through(Path::new(vergence_dm::paths::BLUETOOTH_SOCKET), commands, events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Answer, Prompt};
    use crate::{Op, State};
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::Sender;

    const DEV: &str = "/org/bluez/hci0/dev_AA_BB_CC_00_11_22";

    fn socket() -> std::path::PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "vergence-bluetooth-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    /// A stand-in for BlueZ's conversation: a state at once, then for each command what the
    /// real one would say of it, and every command noted in `seen`.
    fn stand_in(seen: Sender<Command>) -> impl Fn(Receiver<Command>, &mut dyn FnMut(Event) -> bool) + Send + Sync {
        let seen = std::sync::Mutex::new(seen);
        move |rx, events| {
            let seen = seen.lock().unwrap().clone();
            if !events(Event::State(State::default())) {
                return;
            }
            while let Ok(c) = rx.recv() {
                let _ = seen.send(c.clone());
                let go_on = match c {
                    Command::Pair(d) => events(Event::Ask(Prompt::Confirm { device: d, code: "004821".into() })),
                    Command::Answer(_) => {
                        events(Event::AskOver)
                            && events(Event::Done { op: Op::Pair, device: DEV.into(), result: Ok(()) })
                    }
                    Command::Forget(d) => {
                        events(Event::Done { op: Op::Forget, device: d, result: Err("It did not work.".into()) })
                    }
                    _ => true,
                };
                if !go_on {
                    return;
                }
            }
        }
    }

    fn start(allowed: bool) -> (std::path::PathBuf, Receiver<Command>) {
        let path = socket();
        let listener = UnixListener::bind(&path).unwrap();
        let (seen_tx, seen) = channel();
        std::thread::spawn(move || serve(listener, move |_| allowed, stand_in(seen_tx)));
        (path, seen)
    }

    #[test]
    fn a_pairing_from_the_page_to_the_helper_and_back() {
        let (path, seen) = start(true);
        let (tx, rx) = channel();
        let (got_tx, got) = channel();
        let page = std::thread::spawn(move || through(&path, rx, |e| got_tx.send(e).is_ok()));
        let wait = Duration::from_secs(10);
        assert_eq!(got.recv_timeout(wait).unwrap(), Event::State(State::default()));
        tx.send(Command::Pair(DEV.into())).unwrap();
        assert_eq!(
            got.recv_timeout(wait).unwrap(),
            Event::Ask(Prompt::Confirm { device: DEV.into(), code: "004821".into() })
        );
        tx.send(Command::Answer(Answer::Yes)).unwrap();
        assert_eq!(got.recv_timeout(wait).unwrap(), Event::AskOver);
        assert_eq!(got.recv_timeout(wait).unwrap(), Event::Done { op: Op::Pair, device: DEV.into(), result: Ok(()) });
        tx.send(Command::Forget(DEV.into())).unwrap();
        assert_eq!(
            got.recv_timeout(wait).unwrap(),
            Event::Done { op: Op::Forget, device: DEV.into(), result: Err("It did not work.".into()) }
        );
        // A path that is not a device's never leaves the page's side.
        tx.send(Command::Connect("/org/bluez/hci0".into())).unwrap();
        tx.send(Command::Scan(false)).unwrap();
        let all: Vec<Command> = (0..4).map(|_| seen.recv_timeout(wait).unwrap()).collect();
        assert_eq!(
            all,
            vec![
                Command::Pair(DEV.into()),
                Command::Answer(Answer::Yes),
                Command::Forget(DEV.into()),
                Command::Scan(false)
            ]
        );
        // The page closes: its side ends, and no problem is told for it.
        drop(tx);
        page.join().unwrap();
        assert!(got.try_recv().is_err());
    }

    #[test]
    fn an_account_not_at_the_machine_is_refused() {
        let (path, seen) = start(false);
        let (tx, rx) = channel::<Command>();
        let mut got = Vec::new();
        through(&path, rx, |e| {
            got.push(e);
            true
        });
        assert_eq!(got, vec![Event::Problem(Problem::Refused)]);
        assert!(seen.try_recv().is_err());
        drop(tx);
    }

    #[test]
    fn a_line_that_is_not_vergences_ends_the_conversation() {
        let (path, seen) = start(true);
        let mut s = UnixStream::connect(&path).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut first = [0u8; 6];
        s.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"state\n");
        s.write_all(b"scan\ton\nSetProperty\t/org/bluez/hci0\tDiscoverable\ttrue\nscan\toff\n").unwrap();
        // Then the end: nothing after the bad line is acted on, and nothing more is said.
        let mut rest = String::new();
        s.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "");
        assert_eq!(seen.recv_timeout(Duration::from_secs(10)).unwrap(), Command::Scan(true));
        assert!(seen.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn no_helper_is_said_so() {
        let (_tx, rx) = channel::<Command>();
        let mut got = Vec::new();
        through(&socket(), rx, |e| {
            got.push(e);
            true
        });
        assert!(matches!(got.as_slice(), [Event::Problem(Problem::NoHelper(_))]));
    }

    #[test]
    fn lines_whole_and_in_pieces() {
        let mut l = Lines::new();
        let mut from: &[u8] = b"one\ntwo\nthr";
        assert!(matches!(l.next(&mut from), Ok(Next::Line(s)) if s == "one"));
        assert!(matches!(l.next(&mut from), Ok(Next::Line(s)) if s == "two"));
        // The end with a line not finished: the end.
        assert!(matches!(l.next(&mut from), Ok(Next::End)));
        let long = vec![b'x'; LINE_MOST + 2];
        assert!(Lines::new().next(&mut long.as_slice()).is_err());
        assert!(Lines::new().next(&mut [0xffu8, b'\n'].as_slice()).is_err());
    }
}
