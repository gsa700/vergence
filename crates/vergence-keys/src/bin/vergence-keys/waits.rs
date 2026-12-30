//! What the service does while the disk is at work: it listens for what makes it
//! close. A disk that does not answer would otherwise keep the key in memory
//! past a lock, for as long as it likes.

use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::io;
use std::os::fd::RawFd;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use vergence_dm::keys::{Ask, Channel, Message};
use vergence_keys::Waits;

/// How long the disk still has once the store is to be closed.
const THEN: Duration = Duration::from_secs(1);
/// And at most, whatever comes: other things close the store too, by their time.
const MOST: Duration = Duration::from_secs(30);

#[derive(Clone, Default)]
pub struct Early(Arc<Inner>);

type Said = io::Result<Option<Message>>;

/// One turn of the loop, however often it waits in it.
#[derive(Clone, Copy, Default)]
struct Turn {
    /// How long the disk has, from the first wait on.
    until: Option<Instant>,
    /// Since when the store is to close.
    pressed: Option<u64>,
    gave_up: bool,
}

#[derive(Default)]
struct Inner {
    /// What vdm said meanwhile and when, for the loop to hear in its turn.
    said: Mutex<VecDeque<(u64, Said)>>,
    desks: Mutex<Vec<RawFd>>,
    turn: Mutex<Turn>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Early {
    pub fn next(&self) -> Option<(u64, Said)> {
        held(&self.0.said).pop_front()
    }

    /// Whether something waits to be heard: no poll tells of it.
    pub fn is_empty(&self) -> bool {
        held(&self.0.said).is_empty()
    }

    pub fn new_turn(&self) {
        *held(&self.0.turn) = Turn::default();
    }

    /// Since when the store is to close, if that was heard in this turn.
    pub fn pressed(&self) -> Option<u64> {
        held(&self.0.turn).pressed
    }

    /// The desks' connections as they are now.
    pub fn desks(&self, fds: &[RawFd]) {
        *held(&self.0.desks) = fds.to_vec();
    }

    pub fn gave_up(&self) -> bool {
        held(&self.0.turn).gave_up
    }

    /// Hears vdm, and looks whether a desk locked. True: the store is to close.
    fn pressing(&self, vdm: &Channel) -> bool {
        let mut closes = false;
        loop {
            let m = match vdm.receive() {
                Ok(None) => break,
                m => m,
            };
            closes |= matches!(m, Ok(Some(Message::Close | Message::DeskGone(_))) | Err(_));
            let end = m.is_err();
            held(&self.0.said).push_back((crate::now(), m));
            if end {
                return true;
            }
        }
        closes || held(&self.0.desks).iter().any(|fd| locks(*fd))
    }
}

/// Whether that desk said that it locks, or left; what it said stays to be read.
fn locks(fd: RawFd) -> bool {
    unsafe extern "C" {
        fn recv(fd: c_int, into: *mut c_void, len: usize, flags: c_int) -> isize;
    }
    const PEEK: c_int = 2 | if cfg!(target_os = "linux") { 0x40 } else { 0x80 };
    let mut b = [0u8; 64];
    // SAFETY: a buffer we own, of that length.
    let n = unsafe { recv(fd, b.as_mut_ptr().cast(), b.len(), PEEK) };
    match n {
        0 => true,
        n if n < 0 => io::Error::last_os_error().kind() != io::ErrorKind::WouldBlock,
        // Wherever a pair begins: a lock too many costs an unlock, one too few the key.
        n => {
            b[..n as usize].windows(2).any(|p| matches!(Ask::from_bytes([p[0], p[1]]), Some(Ask::Locked | Ask::Close)))
        }
    }
}

pub fn while_it_works(vdm: Arc<Channel>, early: Early) -> Waits {
    Arc::new(move |ended| {
        loop {
            let mut turn = *held(&early.0.turn);
            let left = if turn.gave_up { 0 } else { 50 };
            let mut p = crate::PollFd { fd: ended, events: crate::READ, revents: 0 };
            // SAFETY: one pollfd we own.
            if unsafe { crate::poll(&mut p, 1, left) } > 0 {
                return true;
            }
            let mut until = turn.until.unwrap_or_else(|| Instant::now() + MOST);
            if early.pressing(&vdm) && turn.pressed.is_none() {
                turn.pressed = Some(crate::now());
                until = until.min(Instant::now() + THEN);
            }
            turn.until = Some(until);
            turn.gave_up |= Instant::now() >= until;
            *held(&early.0.turn) = turn;
            if turn.gave_up {
                return false;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_lock_is_heard_while_the_disk_is_silent() {
        let (vdm, ours) = vergence_dm::keys::channel().unwrap();
        let early = Early::default();
        let waits = while_it_works(Arc::new(ours), early.clone());
        let (ended, end) = io::pipe().unwrap();
        drop(end);
        assert!(waits(ended.as_raw_fd()) && !early.gave_up() && early.is_empty());

        let (ended, _end) = io::pipe().unwrap();
        vdm.send(&Message::Desk(7)).unwrap();
        vdm.send(&Message::Close).unwrap();
        let (start, began) = (Instant::now(), crate::now());
        assert!(!waits(ended.as_raw_fd()) && early.gave_up());
        // The next file of the same turn has no second of its own.
        assert!((0..20).all(|_| !waits(ended.as_raw_fd())));
        assert!(start.elapsed() < THEN * 2, "{:?}", start.elapsed());
        let at = early.pressed().unwrap();
        assert!(at >= began && at < began + 500_000_000);
        assert!(!early.is_empty() && matches!(early.next(), Some((_, Ok(Some(Message::Desk(7)))))));
        let Some((heard, Ok(Some(Message::Close)))) = early.next() else { panic!() };
        assert!(heard >= began && heard <= at && early.is_empty());
        early.new_turn();
        assert!(!early.gave_up() && early.pressed().is_none());

        let (desk, here) = UnixStream::pair().unwrap();
        here.set_nonblocking(true).unwrap();
        early.desks(&[here.as_raw_fd()]);
        assert!(!locks(here.as_raw_fd()));
        vergence_dm::keys::ask(&desk, Ask::State).unwrap();
        assert!(!locks(here.as_raw_fd()));
        vergence_dm::keys::ask(&desk, Ask::Locked).unwrap();
        let start = Instant::now();
        assert!(!waits(ended.as_raw_fd()) && start.elapsed() < THEN * 2 && early.pressed().is_some());
        drop(desk);
        assert!(locks(here.as_raw_fd()), "it stays to be read");
    }
}
