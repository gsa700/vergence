//! The desk's word to the person's saved passwords (vergence_dm::keys): locked,
//! or not. The store may be used only while the desk says it is unlocked, and
//! the connection's end counts as locked; so nothing here needs an answer, and
//! what goes wrong here leaves the store closed.
//!
//! On a thread of its own: the service belongs to the person, who can stop it,
//! and neither the lock nor the screen may wait for it.

use crate::Server;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;
use vergence_dm::keys::{self, Ask};

/// How often the connection is looked at, and one that is not there tried
/// again: vdm starts the service anew when it ends.
const LOOK: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Desk {
    tell: Option<Sender<bool>>,
    told: Option<bool>,
    /// Idle, and it could not lock: closed until someone is back.
    pub away: bool,
}

fn talk(said: Receiver<bool>, socket: PathBuf) {
    let mut unlocked = false;
    let mut to: Option<UnixStream> = None;
    loop {
        // One by one, never only the last: a lock closes the store, also one
        // that was opened again at once.
        let mut news = match said.recv_timeout(LOOK) {
            Ok(u) => {
                unlocked = u;
                true
            }
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if to.as_ref().is_some_and(vergence_dm::sys::hung_up) {
            to = None;
        }
        if to.is_none() {
            to = UnixStream::connect(&socket).ok();
            if let Some(s) = &to {
                let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
                news = true;
            }
        }
        // One that cannot be told is left: the end of the connection closes the store.
        if news
            && let Some(s) = &to
            && keys::ask(s, if unlocked { Ask::Unlocked } else { Ask::Locked }).is_err()
        {
            to = None;
        }
    }
}

impl Server {
    /// The session on the machine's own screens only: vdm knows no other.
    pub fn start_passwords(&mut self) {
        if !std::env::args().any(|a| a == "--drm") || crate::greeter() || crate::headless() || crate::monitorless() {
            return;
        }
        let (tell, said) = channel();
        let socket = keys::socket(vergence_dm::sys::euid());
        match std::thread::Builder::new().name("passwords".into()).spawn(move || talk(said, socket)) {
            Ok(_) => self.lock.passwords.tell = Some(tell),
            Err(e) => tracing::warn!("passwords: {e}"),
        }
        self.passwords_tell();
    }

    /// Says whether the desk is unlocked, when that changed. Behind Vergence
    /// Remote's curtain it is: the person is using it from elsewhere.
    pub fn passwords_tell(&mut self) {
        let here = self.session.as_ref().is_none_or(smithay::backend::session::Session::is_active);
        let unlocked = here && !self.session_locked() && !self.lock.passwords.away;
        let p = &mut self.lock.passwords;
        if let Some(tell) = &p.tell
            && p.told != Some(unlocked)
        {
            p.told = Some(unlocked);
            let _ = tell.send(unlocked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixListener;

    #[test]
    fn every_lock_is_said_and_said_again_to_a_new_service() {
        let path = std::env::temp_dir().join(format!("vergence-desk-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let service = UnixListener::bind(&path).unwrap();
        let (tell, said) = channel();
        let to = path.clone();
        let thread = std::thread::spawn(move || talk(said, to));
        for u in [true, false, true] {
            tell.send(u).unwrap();
        }
        let hear = |s: &mut UnixStream, n: usize| {
            s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let mut b = vec![0; n * 2];
            s.read_exact(&mut b).unwrap();
            b.chunks(2).map(|c| Ask::from_bytes([c[0], c[1]]).unwrap()).collect::<Vec<_>>()
        };
        let (mut s, _) = service.accept().unwrap();
        assert_eq!(hear(&mut s, 3), [Ask::Unlocked, Ask::Locked, Ask::Unlocked]);
        // The service ends and another starts: told without being asked.
        drop(s);
        let (mut s, _) = service.accept().unwrap();
        assert_eq!(hear(&mut s, 1), [Ask::Unlocked]);
        // The server's end is the desk's end.
        drop(tell);
        thread.join().unwrap();
        assert_eq!(s.read(&mut [0; 2]).unwrap(), 0);
        std::fs::remove_file(&path).unwrap();
    }
}
