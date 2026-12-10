//! Whether a program's window is seen, for its own threads to wait on.
//!
//! An app that reads something on a timer (a monitor's samples, a list of disks) has a thread
//! that sleeps and wakes the window. While the window is not seen (minimized, or the session
//! locked: `Program::seen`) nobody is looking at what it would read, and the thread must not
//! run: CONTRIBUTING.md, Mind the battery. [`Seen`] is the one way to do that: the window
//! tells it ([`Seen::set`], from `seen`), the thread waits on it at the top of its loop
//! ([`Seen::wait`]), asleep without waking until the window is seen again.
//!
//! ```ignore
//! fn waker(&mut self, waker: Waker) {
//!     let seen = self.seen.clone();           // an Arc<Seen>
//!     std::thread::spawn(move || loop {
//!         seen.wait();
//!         /* read */
//!         waker.wake();
//!         std::thread::sleep(EVERY);
//!     });
//! }
//! fn seen(&mut self, seen: bool, _: &mut Window) { self.seen.set(seen); }
//! ```

use std::sync::{Condvar, Mutex};

/// A window starts seen.
#[derive(Default)]
pub struct Seen {
    unseen: Mutex<bool>,
    again: Condvar,
}

impl Seen {
    /// Told by the window, from `Program::seen`.
    pub fn set(&self, seen: bool) {
        *self.unseen.lock().unwrap_or_else(|e| e.into_inner()) = !seen;
        if seen {
            self.again.notify_all();
        }
    }

    /// Whether the window is seen now.
    pub fn is_seen(&self) -> bool {
        !*self.unseen.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns at once while the window is seen; otherwise when it next is.
    pub fn wait(&self) {
        let mut unseen = self.unseen.lock().unwrap_or_else(|e| e.into_inner());
        while *unseen {
            unseen = self.again.wait(unseen).unwrap_or_else(|e| e.into_inner());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    #[test]
    fn a_thread_waits_while_the_window_is_not_seen() {
        let seen = Arc::new(Seen::default());
        let reads = Arc::new(AtomicU32::new(0));
        // Seen from the start: straight through.
        assert!(seen.is_seen());
        seen.wait();
        seen.set(false);
        assert!(!seen.is_seen());
        let (s, r) = (seen.clone(), reads.clone());
        let reader = std::thread::spawn(move || {
            for _ in 0..3 {
                s.wait();
                r.fetch_add(1, Ordering::SeqCst);
            }
        });
        // Not seen: nothing is read, however long.
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        // Seen again: it goes on at once.
        seen.set(true);
        reader.join().unwrap();
        assert_eq!(reads.load(Ordering::SeqCst), 3);
    }
}
