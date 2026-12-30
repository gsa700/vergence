//! The connection to the service. A thread of its own reads it and makes it
//! again when it ends; the window writes to it.

use std::collections::VecDeque;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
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
    std::thread::spawn(move || {
        let mut wait = 1;
        let mut first = true;
        loop {
            let mut up = false;
            let last = connection(&socket, |n| {
                up = true;
                news.push(n);
                waker.wake();
            });
            if up || first {
                news.push(News::Down);
                waker.wake();
            }
            if last {
                return;
            }
            // Soon at first (a service that starts again), then seldom: a
            // window left open on a machine that has none is at rest.
            wait = if up { 1 } else { (wait * 2).min(16) };
            first = false;
            std::thread::sleep(Duration::from_secs(wait));
        }
    });
}

/// One connection, to its end. True: another would end the same way.
fn connection(socket: &std::path::Path, mut tell: impl FnMut(News)) -> bool {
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
