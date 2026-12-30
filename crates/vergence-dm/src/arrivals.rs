//! Connections whose first words are not here yet. vdm does one thing at a time:
//! waiting for a program that connects and says nothing would keep everyone
//! else waiting too, a person at the lock screen among them.

use crate::proto;
use std::os::fd::AsRawFd;
use std::os::raw::{c_int, c_void};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn recv(fd: c_int, into: *mut c_void, len: usize, flags: c_int) -> isize;
}
const MSG_PEEK: c_int = 2;
const MSG_DONTWAIT: c_int = if cfg!(target_os = "linux") { 0x40 } else { 0x80 };

/// How long the first words may take.
const LIMIT: Duration = Duration::from_secs(1);
/// How many may wait: of one account, and in all. The oldest makes room.
const OF_ONE: usize = 8;
const ALL: usize = 64;
/// How many are taken in one turn of vdm's loop.
const A_TURN: usize = 16;

/// How soon to look again while some wait, in milliseconds.
pub const LOOK_AGAIN: c_int = 20;

struct Waiting {
    stream: UnixStream,
    uid: u32,
    since: Instant,
}

pub struct Arrivals {
    waiting: Vec<Waiting>,
    /// Whether these bytes are all of the first words.
    whole: fn(&[u8]) -> bool,
}

/// A request on the elevate socket.
pub fn request(b: &[u8]) -> bool {
    !matches!(proto::read_request(&mut &b[..]), Err(proto::CUT_SHORT))
}

/// A line, or more than a line may have.
pub fn line(b: &[u8]) -> bool {
    b.contains(&b'\n') || b.len() >= 64
}

impl Arrivals {
    pub fn new(whole: fn(&[u8]) -> bool) -> Arrivals {
        Arrivals { waiting: Vec::new(), whole }
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub fn fds(&self) -> impl Iterator<Item = c_int> + '_ {
        self.waiting.iter().map(|w| w.stream.as_raw_fd())
    }

    /// Takes those that connected (the listener does not wait), and gives one
    /// that can be read without waiting, with the time that may take. One that
    /// took too long comes too, with none.
    pub fn next(&mut self, listener: &UnixListener) -> Option<(UnixStream, Instant)> {
        for _ in 0..A_TURN {
            let Ok((stream, _)) = listener.accept() else { break };
            let Some(uid) = crate::sys::peer_uid(&stream) else { continue };
            let of_one = self.waiting.iter().filter(|w| w.uid == uid).count() >= OF_ONE;
            if (of_one || self.waiting.len() >= ALL)
                && let Some(i) = self.waiting.iter().position(|w| !of_one || w.uid == uid)
            {
                self.waiting.remove(i);
            }
            self.waiting.push(Waiting { stream, uid, since: Instant::now() });
        }
        let mut late = None;
        let mut ready = None;
        let mut i = 0;
        while i < self.waiting.len() && ready.is_none() {
            let w = &self.waiting[i];
            // A wrong request is as long as it likes; what counts is at its start.
            let mut b = [0u8; 4096];
            // SAFETY: a buffer we own, of that length.
            let n = unsafe { recv(w.stream.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), MSG_PEEK | MSG_DONTWAIT) };
            if n == 0 {
                // Gone without a word.
                self.waiting.remove(i);
                continue;
            }
            let n = n.max(0) as usize;
            if n == b.len() || (self.whole)(&b[..n]) {
                ready = Some(i);
            } else if w.since.elapsed() >= LIMIT {
                late.get_or_insert(i);
            }
            i += 1;
        }
        let until = Instant::now() + if ready.is_some() { Duration::from_millis(100) } else { Duration::ZERO };
        let stream = self.waiting.remove(ready.or(late)?).stream;
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        Some((stream, until))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn the_silent_keep_nobody_waiting() {
        let at = std::env::temp_dir().join(format!("vergence-arrivals-{}", std::process::id()));
        let _ = std::fs::remove_file(&at);
        let listener = UnixListener::bind(&at).unwrap();
        listener.set_nonblocking(true).unwrap();
        let connect = || UnixStream::connect(&at).unwrap();
        let mut a = Arrivals::new(line);
        let silent = connect();
        let mut half = connect();
        half.write_all(b"sle").unwrap();
        drop(connect());
        assert!(a.next(&listener).is_none() && a.waiting.len() == 2, "one is gone already");
        let mut whole = connect();
        whole.write_all(b"sleep\n").unwrap();
        let start = Instant::now();
        let (mut s, until) = a.next(&listener).unwrap();
        let mut b = [0; 6];
        s.read_exact(&mut b).unwrap();
        assert!(&b == b"sleep\n" && until > start && start.elapsed() < Duration::from_millis(100));
        half.write_all(b"ep\n").unwrap();
        assert!(a.next(&listener).is_some() && a.next(&listener).is_none());
        // The silent one, once its time is up.
        a.waiting[0].since = start - LIMIT;
        let (_, until) = a.next(&listener).unwrap();
        assert!(until <= Instant::now() && a.is_empty());
        // More than may wait: the newest are there.
        let many: Vec<_> = (0..OF_ONE + 3).map(|_| connect()).collect();
        assert!(a.next(&listener).is_none() && a.waiting.len() == OF_ONE);
        (&many[OF_ONE + 2]).write_all(b"x\n").unwrap();
        assert!(a.next(&listener).is_some());
        drop(silent);
        let _ = std::fs::remove_file(&at);
    }

    #[test]
    fn a_request_is_whole_when_it_can_be_read() {
        let mut b = Vec::new();
        let hello = proto::ToVdm::Hello { version: proto::VERSION, service: proto::Service::Elevate };
        proto::send_to_vdm(&mut b, &hello).unwrap();
        proto::send_to_vdm(&mut b, &proto::ToVdm::Decline(9)).unwrap();
        assert!((0..b.len()).all(|n| !request(&b[..n])) && request(&b));
        assert!(request(&[0xff; 64]), "nonsense is not waited for");
    }
}
