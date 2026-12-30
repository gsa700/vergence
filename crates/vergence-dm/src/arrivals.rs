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
    /// The display server's: a prompt's answer goes before anything else, and
    /// never makes room.
    first: bool,
    since: Instant,
}

pub struct Arrivals {
    waiting: Vec<Waiting>,
    /// Whether these bytes are all of the first words.
    whole: fn(&[u8]) -> bool,
    /// Whether that program goes first.
    first: fn(u32) -> bool,
    /// Another could be read already.
    more: bool,
}

/// Whether enough is there to be read without waiting: all of it by this
/// rule's word, or the end of the connection. None: that, with nothing said.
pub fn ready(stream: &UnixStream, whole: fn(&[u8]) -> bool) -> Option<bool> {
    // A wrong request is as long as it likes; what counts is at its start.
    let mut b = [0u8; 4096];
    // SAFETY: a buffer we own, of that length.
    let n = unsafe { recv(stream.as_raw_fd(), b.as_mut_ptr().cast(), b.len(), MSG_PEEK | MSG_DONTWAIT) };
    if n == 0 {
        return None;
    }
    let n = n.max(0) as usize;
    Some(n == b.len() || whole(&b[..n]))
}

/// A request on the elevate socket.
pub fn request(b: &[u8]) -> bool {
    !matches!(proto::read_request(&mut &b[..]), Err(proto::CUT_SHORT))
}

/// A line, or more than a line may have.
pub fn line(b: &[u8]) -> bool {
    b.contains(&b'\n') || b.len() >= 64
}

/// What a registered display server says unasked.
pub fn said(b: &[u8]) -> bool {
    !matches!(proto::read_to_vdm(&mut &b[..]), Err(proto::ProtoError::Io(_)))
}

impl Arrivals {
    pub fn new(whole: fn(&[u8]) -> bool, first: fn(u32) -> bool) -> Arrivals {
        Arrivals { waiting: Vec::new(), whole, first, more: false }
    }

    /// How soon to look again, in milliseconds, where that is before `wait`.
    pub fn look_again(&self, wait: c_int) -> c_int {
        match () {
            () if self.more => 0,
            () if self.waiting.is_empty() => wait,
            () => wait.min(LOOK_AGAIN),
        }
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
            let first = crate::sys::peer_pid(&stream).is_some_and(self.first);
            self.waiting.push(Waiting { stream, uid, first, since: Instant::now() });
        }
        // Which can be read; those that left without a word go.
        let whole = self.whole;
        let mut can = Vec::new();
        self.waiting.retain(|w| {
            let r = ready(&w.stream, whole);
            can.extend(r);
            r.is_some()
        });
        self.make_room(&mut can);
        let is = |i: &usize| can[*i];
        let all = 0..self.waiting.len();
        let ready = all.clone().find(|i| is(i) && self.waiting[*i].first).or(all.clone().find(is));
        let late = all.clone().find(|i| self.waiting[*i].since.elapsed() >= LIMIT);
        self.more = all.filter(is).count() > 1;
        let until = Instant::now() + if ready.is_some() { Duration::from_millis(100) } else { Duration::ZERO };
        let stream = self.waiting.remove(ready.or(late)?).stream;
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        Some((stream, until))
    }

    /// The oldest of an account's silent ones go where it has too many; where
    /// there are too many in all, the oldest of the account that has the most.
    fn make_room(&mut self, can: &mut Vec<bool>) {
        let of = |w: &[Waiting], uid, silent: bool, can: &[bool]| {
            w.iter().zip(can).filter(|(w, c)| w.uid == uid && !w.first && !(silent && **c)).count()
        };
        let mut i = 0;
        while i < self.waiting.len() {
            let w = &self.waiting[i];
            if !w.first && !can[i] && of(&self.waiting, w.uid, true, can) > OF_ONE {
                self.waiting.remove(i);
                can.remove(i);
            } else {
                i += 1;
            }
        }
        while self.waiting.len() > ALL {
            let most = self.waiting.iter().map(|w| w.uid).max_by_key(|uid| of(&self.waiting, *uid, false, can));
            let Some(i) = self.waiting.iter().position(|w| Some(w.uid) == most && !w.first) else { return };
            self.waiting.remove(i);
            can.remove(i);
        }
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
        let mut a = Arrivals::new(line, |_| false);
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
        assert!(until <= Instant::now() && a.waiting.is_empty() && a.look_again(50) == 50);
        // More than may wait: the newest are there.
        let many: Vec<_> = (0..OF_ONE + 3).map(|_| connect()).collect();
        assert!(a.next(&listener).is_none() && a.waiting.len() == OF_ONE);
        (&many[OF_ONE + 2]).write_all(b"x\n").unwrap();
        assert!(a.next(&listener).is_some());
        // One that has spoken is served, however many come after it.
        let mut spoke = connect();
        spoke.write_all(b"off\n").unwrap();
        let many: Vec<_> = (0..OF_ONE + 6).map(|_| connect()).collect();
        let (mut s, _) = a.next(&listener).unwrap();
        s.read_exact(&mut b[..4]).unwrap();
        assert!(&b[..4] == b"off\n" && many.len() > a.waiting.len());
        a.waiting.clear();
        // The display server before those that were there earlier.
        a.first = |_| true;
        let mut server = connect();
        assert!(a.next(&listener).is_none());
        a.first = |_| false;
        let mut others: Vec<_> = (0..ALL + 9).map(|_| connect()).collect();
        others.iter_mut().for_each(|s| s.write_all(b"x\n").unwrap());
        for _ in 0..8 {
            a.next(&listener).unwrap();
        }
        assert!(a.waiting.len() <= ALL && a.look_again(50) == 0);
        server.write_all(b"yes\n").unwrap();
        let (mut s, _) = a.next(&listener).unwrap();
        s.read_exact(&mut b[..4]).unwrap();
        assert_eq!(&b[..4], b"yes\n");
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
