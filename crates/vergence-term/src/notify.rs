//! Desktop notifications for Terminal (terminal refinements milestone 1):
//! programs ask for them with OSC 9, 777 or 99 (grid.rs), and a long
//! command's end can make one (a setting). One connection to the session's
//! bus for the whole process, on a thread of its own: the notification is
//! sent there, and a click on it comes back as an event, which brings that
//! window and tab to the front (main.rs takes the clicks when woken).
//!
//! Text from a program is untrusted: plain text only (control characters
//! out), cut short, and at most one a tab every few seconds (main.rs), so a
//! file shown with `cat` cannot flood the desktop.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use vergence_protocol::bus::{ClientMsg, ServerMsg};
use vergence_ui::Waker;

/// A notification to show: its words, and the window (its key) and tab it
/// belongs to, which a click brings to the front.
struct Request {
    summary: String,
    body: String,
    window: u64,
    tab: u32,
}

struct Shared {
    tx: Sender<Request>,
    /// Clicked notifications' windows and tabs, until their window takes them.
    clicked: Vec<(u64, u32)>,
    waker: Option<Waker>,
}

static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();

fn shared() -> &'static Mutex<Shared> {
    SHARED.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("notify".into()).spawn(move || run(rx));
        Mutex::new(Shared { tx, clicked: Vec::new(), waker: None })
    })
}

fn lock() -> std::sync::MutexGuard<'static, Shared> {
    shared().lock().unwrap_or_else(|e| e.into_inner())
}

/// The waker that tells the windows a notification was clicked.
pub(crate) fn set_waker(waker: Waker) {
    lock().waker = Some(waker);
}

/// Shows a notification for window `window`'s tab `tab`. Without a Vergence
/// session's bus (another desktop) it goes nowhere.
pub(crate) fn send(summary: &str, body: &str, window: u64, tab: u32) {
    if std::env::var_os(vergence_protocol::BUS_ENV).is_none() {
        return;
    }
    let r = Request { summary: clean(summary, 80), body: clean(body, 200), window, tab };
    let _ = lock().tx.send(r);
}

/// The tabs of window `window` whose notification was clicked since last asked.
pub(crate) fn clicked(window: u64) -> Vec<u32> {
    let mut s = lock();
    let (mine, rest): (Vec<_>, Vec<_>) = s.clicked.drain(..).partition(|(w, _)| *w == window);
    s.clicked = rest;
    mine.into_iter().map(|(_, t)| t).collect()
}

/// Plain text: control characters become spaces, invisible format
/// characters go (direction overrides and isolates, zero-width ones: they
/// could make the words read otherwise than they are; security pass, Dec
/// 2026, finding 8), runs of space become one, cut at `most` characters.
pub(crate) fn clean(text: &str, most: usize) -> String {
    let flat: String = text.chars().filter(|c| !invisible(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = flat.split_whitespace().collect();
    let joined = words.join(" ");
    if joined.chars().count() > most {
        format!("{}…", joined.chars().take(most.saturating_sub(1)).collect::<String>())
    } else {
        joined
    }
}

/// Unicode's format characters that change how text reads without showing:
/// soft hyphen, Arabic letter mark, Mongolian vowel separator, zero-width
/// and direction marks, embeddings and overrides, invisible operators,
/// isolates, the byte order mark.
fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// The thread: connects when the first notification comes, sends each, and
/// listens for clicks while any it sent may still be on screen.
fn run(rx: Receiver<Request>) {
    let mut client: Option<vergence_protocol::Client> = None;
    // The server's id of each notification shown, and whose it is.
    let mut shown: HashMap<u32, (u64, u32)> = HashMap::new();
    loop {
        // Waiting: for good when nothing is showing, else a while, then the bus.
        let next = if shown.is_empty() {
            rx.recv().ok()
        } else {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(r) => Some(r),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        };
        if let Some(r) = next {
            if client.is_none() {
                client = vergence_protocol::Client::connect("vergence-term").ok();
            }
            let Some(c) = client.as_mut() else { continue };
            let reply = c.request(|serial| ClientMsg::Notify {
                serial,
                replaces: 0,
                summary: r.summary.clone(),
                body: r.body.clone(),
                urgency: 1,
                timeout_ms: -1,
                actions: vec![("default".into(), "Show".into())],
            });
            match reply {
                Ok(ServerMsg::Notified { id, .. }) => {
                    shown.insert(id, (r.window, r.tab));
                }
                Ok(_) => {}
                Err(_) => client = None,
            }
        }
        // Clicks and closes, without waiting.
        let Some(c) = client.as_mut() else {
            shown.clear();
            continue;
        };
        let readable = vergence_protocol::sock::poll_readable(&[Some(c.raw_fd())], Some(Duration::ZERO))
            .ok()
            .and_then(|r| r.first().copied())
            .unwrap_or(false);
        if readable && !matches!(c.read_ready(), Ok(true)) {
            client = None;
            shown.clear();
            continue;
        }
        while let Ok(Some(m)) = c.try_event() {
            match m {
                ServerMsg::ActionInvoked { id, .. } => {
                    if let Some(target) = shown.remove(&id) {
                        let waker = {
                            let mut s = lock();
                            s.clicked.push(target);
                            s.waker.clone()
                        };
                        if let Some(w) = waker {
                            w.wake();
                        }
                    }
                }
                ServerMsg::NotificationClosed { id, .. } => {
                    shown.remove(&id);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn program_text_is_made_plain_and_short() {
        assert_eq!(super::clean("build\x1b[31m done\n\tok", 80), "build [31m done ok");
        assert_eq!(super::clean(&"x".repeat(300), 10).chars().count(), 10);
        assert_eq!(super::clean("  spaced   out  ", 80), "spaced out");
        assert_eq!(super::clean("pay\u{202e}gnp.exe\u{200b}", 80), "paygnp.exe");
    }
}
