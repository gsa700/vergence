//! What the service does while the disk is at work: it listens for what makes it
//! close. A disk that does not answer would otherwise keep the key in memory
//! past a lock, for as long as it likes.

use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::io;
use std::os::fd::RawFd;
use std::sync::atomic::{AtomicBool, Ordering};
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

#[derive(Default)]
struct Inner {
    /// What vdm said meanwhile, for the loop to hear in its turn.
    said: Mutex<VecDeque<io::Result<Option<Message>>>>,
    desks: Mutex<Vec<RawFd>>,
    gave_up: AtomicBool,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Early {
    pub fn next(&self) -> Option<io::Result<Option<Message>>> {
        held(&self.0.said).pop_front()
    }

    /// The desks' connections as they are now.
    pub fn desks(&self, fds: &[RawFd]) {
        *held(&self.0.desks) = fds.to_vec();
    }

    /// Whether it gave up since this was asked last.
    pub fn gave_up(&self) -> bool {
        self.0.gave_up.swap(false, Ordering::Relaxed)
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
            held(&self.0.said).push_back(m);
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
        let start = Instant::now();
        let mut until = start + MOST;
        loop {
            let mut p = crate::PollFd { fd: ended, events: crate::READ, revents: 0 };
            // SAFETY: one pollfd we own.
            if unsafe { crate::poll(&mut p, 1, 50) } > 0 {
                return true;
            }
            if early.pressing(&vdm) {
                until = until.min(Instant::now() + THEN);
            }
            if Instant::now() >= until {
                early.0.gave_up.store(true, Ordering::Relaxed);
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
        assert!(waits(ended.as_raw_fd()) && !early.gave_up() && early.next().is_none());

        let (ended, _end) = io::pipe().unwrap();
        vdm.send(&Message::Desk(7)).unwrap();
        vdm.send(&Message::Close).unwrap();
        let start = Instant::now();
        assert!(!waits(ended.as_raw_fd()) && early.gave_up() && !early.gave_up());
        assert!(start.elapsed() < THEN * 2, "{:?}", start.elapsed());
        assert!(matches!(early.next(), Some(Ok(Some(Message::Desk(7))))));
        assert!(matches!(early.next(), Some(Ok(Some(Message::Close)))) && early.next().is_none());

        let (desk, here) = UnixStream::pair().unwrap();
        here.set_nonblocking(true).unwrap();
        early.desks(&[here.as_raw_fd()]);
        assert!(!locks(here.as_raw_fd()));
        vergence_dm::keys::ask(&desk, Ask::State).unwrap();
        assert!(!locks(here.as_raw_fd()));
        vergence_dm::keys::ask(&desk, Ask::Locked).unwrap();
        let start = Instant::now();
        assert!(!waits(ended.as_raw_fd()) && start.elapsed() < THEN * 2);
        drop(desk);
        assert!(locks(here.as_raw_fd()), "it stays to be read");
    }
}
