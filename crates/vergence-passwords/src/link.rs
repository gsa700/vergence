//! The connection to the service. A thread of its own reads it and makes it
//! again when it ends; the window writes to it.

use crate::import::{Found, Source};
use std::collections::VecDeque;
use std::fs::File;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vergence_dm::keys::Refusal;
use vergence_dm::keys::window::{self, FromService, Link};
use vergence_widgets::Waker;

pub enum News {
    /// Connected: where to write.
    Up(UnixStream),
    Said(u32, FromService),
    /// Not connected, or no more.
    Down,
    /// It hangs up at the first word, each time: it is from before an update.
    Old,
    /// A backup is in its place, or why not.
    Written(u32, PathBuf, Result<(), String>),
    /// A backup as it was read.
    Read(Result<Vec<u8>, String>),
    /// Another program's file, as it was read; or what is wrong with it.
    ToImport(Result<(Source, Found), String>),
    /// That file is deleted; or why not.
    Deleted(Source, Result<(), String>),
    /// The file of an export that came to nothing is gone.
    Discarded,
    /// The new file for an export; or why there is none.
    FileMade(PathBuf, Result<File, String>),
    /// An export is in its file: so many entries, and so many not whole. None:
    /// the file is not where it was made.
    Exported(PathBuf, Option<Source>, u32, u32),
    /// vdm's prompt to open the store is over; and what went wrong.
    Unlocked(Option<String>),
}

#[derive(Clone, Default)]
pub struct Queue(Arc<Mutex<VecDeque<News>>>);

impl Queue {
    pub fn push(&self, n: News) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push_back(n);
    }

    pub fn take(&self) -> VecDeque<News> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

pub fn start(socket: PathBuf, news: Queue, waker: Waker) {
    std::thread::spawn(move || keep(&socket, &news, &|| waker.wake(), Duration::from_secs(1)));
}

/// Connects, again and again, `second` being a second but in a test.
fn keep(socket: &Path, news: &Queue, wake: &dyn Fn(), second: Duration) {
    let say = |n| {
        news.push(n);
        wake();
    };
    let (mut wait, mut mute, mut first) = (1, 0, true);
    loop {
        let (mut up, mut heard) = (false, false);
        let last = connection(socket, |n| {
            up = true;
            heard |= matches!(n, News::Said(..));
            say(n);
        });
        if up || first {
            say(News::Down);
        }
        if last {
            return;
        }
        // Once may be one that was just being stopped.
        mute = if up && !heard { mute + 1 } else { 0 };
        if mute == 2 {
            say(News::Old);
        }
        // Soon at first (a service that starts again), then seldom: a window left
        // open on a machine that has none is at rest.
        wait = if heard { 1 } else { (wait * 2).min(16) };
        first = false;
        std::thread::sleep(second * wait);
    }
}

/// One connection, to its end. True: another would end the same way.
fn connection(socket: &Path, mut tell: impl FnMut(News)) -> bool {
    let Ok(mut link) = Link::connect(socket) else { return false };
    let Ok(ours) = link.stream().try_clone() else { return false };
    // The window writes, and must not wait long for a service that hangs.
    let _ = ours.set_write_timeout(Some(Duration::from_secs(2)));
    tell(News::Up(ours));
    while let Ok((number, m)) = link.read() {
        let last = match &m {
            FromService::Hello(v) => *v != window::VERSION,
            FromService::Refused { why: Refusal::NotHere, .. } => number == 0,
            _ => false,
        };
        tell(News::Said(number, m));
        if last {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// The service from before hangs up on this window's first byte; the new
    /// one, started later, is found.
    #[test]
    fn an_old_service_and_then_a_new_one() {
        let socket = std::env::temp_dir().join(format!("vergence-passwords-link-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let news = Queue::default();
        let (at, theirs) = (socket.clone(), news.clone());
        let window = std::thread::spawn(move || keep(&at, &theirs, &|| {}, Duration::from_millis(1)));
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().unwrap();
            std::io::Read::read_exact(&mut stream, &mut [0]).unwrap();
        }
        let (stream, _) = listener.accept().unwrap();
        let old = news.take().into_iter().filter(|n| matches!(n, News::Old)).count();
        assert_eq!(old, 1, "said once");
        // Another version yet: that is the end of it.
        let mut stream = stream;
        std::io::Write::write_all(&mut stream, &FromService::Hello(window::VERSION + 1).to_bytes(1)).unwrap();
        window.join().unwrap();
        assert!(news.take().iter().any(|n| matches!(n, News::Said(1, FromService::Hello(_)))));
        let _ = std::fs::remove_file(&socket);
    }
}
