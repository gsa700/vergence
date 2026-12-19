//! A notification when a download ends (downloads.rs says when: Navigate
//! not in front, or a long one). One connection to the session's bus for
//! the whole process, on a thread of its own: the notification is sent
//! there, and what the person chooses on it comes back as an event: the
//! file opened, or shown in FileView. Without a Vergence session's bus
//! (another desktop) it goes nowhere.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use vergence_protocol::bus::{ClientMsg, ServerMsg};

/// A notification to show: its words, the file it is about (none: nothing
/// to do with it), and whether the file may be opened from it (a program
/// is only shown).
struct Request {
    summary: String,
    body: String,
    path: String,
    open: bool,
}

static TX: OnceLock<Mutex<Sender<Request>>> = OnceLock::new();

/// Shows it. The body is a file's name, already without control and
/// invisible characters (vergence_browser::download_path); cut short here.
pub(crate) fn send(summary: &str, body: &str, path: &str, open: bool) {
    if std::env::var_os(vergence_protocol::BUS_ENV).is_none() {
        return;
    }
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("notify".into()).spawn(move || run(rx));
        Mutex::new(tx)
    });
    let body: String = if body.chars().count() > 200 {
        format!("{}…", body.chars().take(199).collect::<String>())
    } else {
        body.to_string()
    };
    let r = Request { summary: summary.into(), body, path: path.into(), open };
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(r);
}

/// The thread: connects when the first notification comes, sends each, and
/// listens for what is chosen while any it sent may still be on screen.
fn run(rx: Receiver<Request>) {
    let mut client: Option<vergence_protocol::Client> = None;
    // The server's id of each notification shown, and its file.
    let mut shown: HashMap<u32, (String, bool)> = HashMap::new();
    loop {
        // Waiting: for good when nothing is showing, else a while, then the bus.
        let next = if shown.is_empty() {
            match rx.recv() {
                Ok(r) => Some(r),
                Err(_) => return,
            }
        } else {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(r) => Some(r),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        };
        if let Some(r) = next {
            if client.is_none() {
                client = vergence_protocol::Client::connect(crate::APP_ID).ok();
            }
            let Some(c) = client.as_mut() else { continue };
            let actions = match (r.path.is_empty(), r.open) {
                (true, _) => Vec::new(),
                (false, true) => {
                    vec![("default".into(), "Open".into()), ("show".into(), "Show in FileView".into())]
                }
                (false, false) => vec![("default".into(), "Show in FileView".into())],
            };
            let reply = c.request(|serial| ClientMsg::Notify {
                serial,
                replaces: 0,
                summary: r.summary.clone(),
                body: r.body.clone(),
                urgency: 1,
                timeout_ms: -1,
                actions,
            });
            match reply {
                Ok(ServerMsg::Notified { id, .. }) if !r.path.is_empty() => {
                    shown.insert(id, (r.path, r.open));
                }
                Ok(_) => {}
                Err(_) => client = None,
            }
        }
        // What was chosen, and what closed, without waiting.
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
                ServerMsg::ActionInvoked { id, key } => {
                    if let Some((path, open)) = shown.remove(&id) {
                        // Opened by its own app, or shown where it is.
                        let program = if open && key != "show" { "vergence-open" } else { "vergence-files" };
                        let _ = std::process::Command::new(program).arg(&path).spawn();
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
