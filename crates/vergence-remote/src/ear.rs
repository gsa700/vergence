//! The viewer's side of the far computer's sound, with no platform code: a
//! command that reaches `vergence-remote --sound`, and what it sends held for
//! the shell to play ([`Ear::next`]).

use std::io::BufReader;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::sound::{self, FromHost, FromViewer, Held};

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Connecting,
    Live,
    /// Why, in words.
    Ended(String),
}

struct Inner {
    state: State,
    held: Held,
    child: Option<Child>,
}

struct Shared {
    inner: Mutex<Inner>,
    came: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What [`Ear::next`] has.
pub enum Next {
    Play(Vec<i16>),
    /// Nothing for as long as was waited.
    Nothing,
    Over,
}

/// Dropped, or closed, the connection ends.
#[derive(Clone)]
pub struct Ear(Arc<Shared>);

impl Ear {
    /// `output`: what the shell's own output buffers. `wake` is called when
    /// the state changes.
    pub fn connect(command: &[String], output: Duration, wake: impl Fn() + Send + 'static) -> Ear {
        let inner = Inner { state: State::Connecting, held: Held::new(output), child: None };
        let ear = Ear(Arc::new(Shared { inner: Mutex::new(inner), came: Condvar::new() }));
        let (shared, command) = (ear.0.clone(), command.to_vec());
        std::thread::spawn(move || {
            let why = run(&command, &shared, &wake);
            let child = {
                let mut i = shared.lock();
                if !matches!(i.state, State::Ended(_)) {
                    i.state = State::Ended(why);
                }
                i.child.take()
            };
            shared.came.notify_all();
            end(child);
            wake();
        });
        ear
    }

    pub fn state(&self) -> State {
        self.0.lock().state.clone()
    }

    /// Times it ran dry, and frames thrown away for being late.
    pub fn troubles(&self) -> (u32, u64) {
        let i = self.0.lock();
        (i.held.dry, i.held.late)
    }

    /// The next block (10 ms) to play, waited for at most `wait`.
    pub fn next(&self, wait: Duration) -> Next {
        let until = std::time::Instant::now() + wait;
        let mut i = self.0.lock();
        loop {
            if matches!(i.state, State::Ended(_)) {
                return Next::Over;
            }
            if let Some(b) = i.held.take() {
                return Next::Play(b);
            }
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Next::Nothing;
            }
            i = self.0.came.wait_timeout(i, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    pub fn close(&self) {
        let child = {
            let mut i = self.0.lock();
            i.state = State::Ended("closed".into());
            i.child.take()
        };
        self.0.came.notify_all();
        end(child);
    }
}

pub(crate) fn end(child: Option<Child>) {
    if let Some(mut c) = child {
        let _ = c.kill();
        // Waited for apart: this may be the shell's own thread.
        std::thread::spawn(move || c.wait());
    }
}

/// The connection's whole life; what ended it, in words.
fn run(command: &[String], shared: &Shared, wake: &impl Fn()) -> String {
    let Some((prog, args)) = command.split_first() else { return "no command".into() };
    let mut child = match Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return format!("{prog}: {e}"),
    };
    let (Some(mut w), Some(r)) = (child.stdin.take(), child.stdout.take()) else { return "no pipes".into() };
    {
        // Closed before it had begun.
        let mut i = shared.lock();
        let closed = matches!(i.state, State::Ended(_));
        i.child = Some(child);
        if closed {
            return "closed".into();
        }
    }
    let mut r = BufReader::new(r);
    let opened = sound::write_opening(&mut w).map_err(sound::Error::Io).and_then(|_| sound::read_opening(&mut r));
    if let Err(e) = opened {
        return e.to_string();
    }
    shared.lock().state = State::Live;
    wake();
    loop {
        match FromHost::read(&mut r) {
            Ok(FromHost::Block { seq, samples }) => {
                shared.lock().held.put(&samples);
                shared.came.notify_all();
                if (FromViewer::Heard { seq }).write(&mut w).is_err() {
                    return "the connection closed".into();
                }
            }
            Ok(FromHost::Quiet) => {
                shared.lock().held.quiet();
                shared.came.notify_all();
            }
            Ok(FromHost::Bye { reason }) => return reason,
            Err(e) => return e.to_string(),
        }
    }
}

/// The command for the sound of the host that `command` reaches for its
/// picture; None if it is not a `vergence-remote`'s.
pub fn command_for(command: &[String]) -> Option<Vec<String>> {
    beside(command, "--sound")
}

/// `vergence-remote` with `option` in place of its others, on the host that
/// `command` reaches.
pub(crate) fn beside(command: &[String], option: &str) -> Option<Vec<String>> {
    let at = command.iter().position(|a| a.rsplit('/').next() == Some("vergence-remote"))?;
    let mut c = command[..=at].to_vec();
    if at > 0 && c[0] == "ssh" {
        // A connection of its own even where the person's ssh configuration
        // shares one: on a shared one it would wait behind the picture.
        c.splice(1..1, ["-o", "ControlMaster=no", "-o", "ControlPath=none"].map(String::from));
    }
    c.push(option.into());
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_is_asked_for_on_a_connection_of_its_own() {
        let c = command_for(&crate::client::command_for("desk", Some((1920, 1080)), true)).unwrap();
        assert_eq!(c[..5], ["ssh", "-o", "ControlMaster=no", "-o", "ControlPath=none"].map(String::from));
        assert_eq!(c[c.len() - 4..], ["--", "desk", "vergence-remote", "--sound"].map(String::from));
        assert_eq!(command_for(&["/x/vergence-remote".into()]).unwrap(), ["/x/vergence-remote", "--sound"]);
        assert_eq!(command_for(&["cat".into()]), None);
    }

    #[test]
    fn a_host_without_sound_says_so() {
        let old = "printf 'VRMT\\000\\000\\000\\004'; sleep 5";
        let ear = Ear::connect(&["sh".into(), "-c".into(), old.into()], Duration::from_millis(30), || {});
        assert!(matches!(ear.next(Duration::from_secs(4)), Next::Over));
        assert!(matches!(ear.state(), State::Ended(why) if why.contains("older one")));
    }
}
