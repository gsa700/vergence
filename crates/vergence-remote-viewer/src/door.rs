//! One window for a computer: while a session's window is open it listens on a
//! socket of its own (owner-only, in the runtime directory), and another start
//! for that computer, from the list or a shortcut, asks it to come forward
//! instead of opening a second one.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vergence_ui::Waker;

const LIMIT: Duration = Duration::from_secs(2);

/// (A destination may be longer than a socket's path. And never a name beginning
/// as a session's, `vergence-remote::socket_for`: this computer would seem to
/// have one more.)
fn name(host: &str) -> String {
    let hash = vergence_types::sha256::hex(&vergence_types::sha256::sha256(host.as_bytes()));
    format!("vergence-viewer-{}", &hash[..32])
}

fn path(host: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(name(host)))
}

/// Asks `host`'s window to come forward. True if there is one, and it will.
pub fn knock(host: &str) -> bool {
    let Some(mut s) = path(host).and_then(|p| UnixStream::connect(p).ok()) else { return false };
    let _ = (s.set_read_timeout(Some(LIMIT)), s.set_write_timeout(Some(LIMIT)));
    let mut said = String::new();
    s.write_all(b"forward\n").is_ok() && BufReader::new(s).read_line(&mut said).is_ok() && said == "ok\n"
}

#[derive(Default)]
struct Shared {
    wanted: AtomicBool,
    over: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

/// A window's own, for as long as it is open.
pub struct Door {
    path: PathBuf,
    shared: Arc<Shared>,
}

impl Door {
    pub fn open(host: &str) -> Option<Door> {
        let path = path(host)?;
        // Nobody answers on one left by a window that went away without a word.
        if UnixStream::connect(&path).is_err() {
            let _ = std::fs::remove_file(&path);
        }
        let listener = UnixListener::bind(&path).ok()?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let shared = Arc::new(Shared::default());
        let here = shared.clone();
        std::thread::Builder::new()
            .name("door".into())
            .spawn(move || {
                for mut s in listener.incoming().flatten() {
                    if here.over.load(Ordering::SeqCst) {
                        return;
                    }
                    let _ = (s.set_read_timeout(Some(LIMIT)), s.set_write_timeout(Some(LIMIT)));
                    let mut line = String::new();
                    let read = std::io::Read::take(&s, 64);
                    if BufReader::new(read).read_line(&mut line).is_ok() && line == "forward\n" {
                        here.wanted.store(true, Ordering::SeqCst);
                        let _ = s.write_all(b"ok\n");
                        if let Some(w) = here.waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                            w.wake();
                        }
                    }
                }
            })
            .ok()?;
        Some(Door { path, shared })
    }

    pub fn waker(&self, waker: Waker) {
        *self.shared.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    }

    /// Whether it was asked for since it was last looked at.
    pub fn wanted(&self) -> bool {
        self.shared.wanted.swap(false, Ordering::SeqCst)
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.shared.over.store(true, Ordering::SeqCst);
        // Its thread waits for the next one to come: this.
        let _ = UnixStream::connect(&self.path);
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_socket_is_not_taken_for_a_session_s() {
        let session = vergence_remote::socket_for(std::path::Path::new("/run"), "");
        let own = PathBuf::from("/run").join(name("localhost"));
        assert!(!own.to_string_lossy().starts_with(&*session.to_string_lossy()));
    }
}
