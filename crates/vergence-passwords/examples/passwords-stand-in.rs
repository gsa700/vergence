//! The Passwords window over a service that is not one: invented entries, and a
//! yes to everything. For pictures and the display suite: the real service
//! takes only the installed window, and vdm.
//!
//!   passwords-stand-in SOCKET [state [seen]]
//!
//! With `seen` the window is no private one: it is in pictures.
//!
//! A word written to SOCKET.say changes how the store is: open, closed, none,
//! other, machine, damaged. What the window asks for is written to SOCKET.asked, a line each.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use vergence_dm::keys::window::{self, Edit, Entry, FromService, Id, Incoming, Older, Put, ToService, WithFiles, kind};
use vergence_dm::keys::{Purpose, State};
use vergence_dm::secret::Wiping;

const SEALED: &[u8] = &[0x5a; 40_000];

type Kept = Vec<(Entry, String, String)>;

fn beside(socket: &Path, end: &str) -> PathBuf {
    PathBuf::from(format!("{}.{end}", socket.display()))
}

fn seconds() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs()
}

fn entries() -> Kept {
    let day = 24 * 60 * 60;
    let e = |n: u8, kind, name: &str, place: &str, user: &str| Entry {
        id: [n; 16],
        kind,
        name: name.into(),
        place: place.into(),
        user: user.into(),
        made: seconds() - 300 * day,
        changed: seconds() - 41 * day,
        used: seconds() - 60,
        has_password: true,
        has_note: n == 4,
    };
    let note = "Customer number 40 118. The security question is the first pet.\nThe card on file ends in 0000.";
    [
        e(1, kind::WEB, "Example Bank", "https://bank.example", "pat.example"),
        e(2, kind::WEB, "Example Mail", "https://mail.example", "pat@mail.example"),
        e(3, kind::WEB, "Example Radio Club", "https://club.example", "W1AW"),
        e(4, kind::WEB, "Example Shop", "https://shop.example", "pat@mail.example"),
        e(5, kind::MACHINE, "Office computer", "office.example", "pat"),
        e(6, kind::MACHINE, "Web server", "192.0.2.7", "admin"),
        e(7, kind::NOTE, "Wi-Fi at the cabin", "", ""),
    ]
    .map(|e| (e.clone(), "tulip-Harbor-52-quiet".into(), if e.has_note { note.into() } else { String::new() }))
    .to_vec()
}

fn older() -> Vec<Older> {
    let at = |counter, key, hours: u64| Older { counter, key_id: [key; 16], saved_at: seconds() - hours * 60 * 60 };
    vec![at(9, 1, 0), at(8, 1, 24), at(7, 2, 17 * 24)]
}

fn put(kept: &mut Kept, p: Put) -> Id {
    let id = p.id.unwrap_or([kept.len() as u8 + 1; 16]);
    let old = kept.iter().position(|(e, ..)| e.id == id).map(|i| kept.remove(i));
    let (old, mut password, mut note) = old.unwrap_or_default();
    for (edit, to) in [(p.password, &mut password), (p.note, &mut note)] {
        match edit {
            Edit::Keep => {}
            Edit::Clear => to.clear(),
            Edit::Set(b) => *to = String::from_utf8_lossy(&b).into_owned(),
        }
    }
    let made = if old.made == 0 { seconds() } else { old.made };
    let (has_password, has_note) = (!password.is_empty(), !note.is_empty());
    let (kind, name, place, user) = (p.kind, p.name, p.place, p.user);
    let e = Entry { id, kind, name, place, user, made, changed: seconds(), used: old.used, has_password, has_note };
    kept.push((e, password, note));
    id
}

fn serve(mut c: UnixStream, state: Arc<Mutex<State>>, asked: PathBuf) {
    let mut kept = entries();
    let (mut counter, mut backed_up) = (1, (seconds() - 17 * 24 * 60 * 60, 3));
    let (mut incoming, mut files) = (Incoming::default(), VecDeque::new());
    let mut told = None;
    let _ = c.set_read_timeout(Some(Duration::from_millis(50)));
    let mut log = std::fs::File::create(asked).unwrap();
    loop {
        let now = *state.lock().unwrap();
        if told.is_some_and(|t| t != now) {
            told = Some(now);
            let _ = c.write_all(&FromService::State { state: now, read_only: false, older: false }.to_bytes(0));
        }
        let body = match incoming.read(&mut WithFiles { from: &c, files: &mut files }) {
            Ok(Some(b)) => b,
            Ok(None) => continue,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(_) => return,
        };
        let Ok((n, m)) = ToService::parse(&body) else { return };
        // Never the words of a secret.
        let _ = match &m {
            ToService::Put(p) => writeln!(log, "put {}", p.name),
            ToService::Import { n, of, put } => writeln!(log, "import {n} {of} {}", put.name),
            ToService::Restore { from, of, bytes } => writeln!(log, "restore {from} {of} {}", bytes.len()),
            m => writeln!(log, "{m:?}"),
        };
        counter += u64::from(matches!(m, ToService::Put(_) | ToService::Remove(_) | ToService::Import { .. }));
        let answer = match m {
            ToService::Hello(_) => {
                told = Some(now);
                let _ = c.write_all(&FromService::Hello(window::VERSION).to_bytes(n));
                FromService::State { state: now, read_only: false, older: false }
            }
            ToService::List(from) => FromService::Page {
                counter,
                from,
                of: kept.len() as u32,
                backed_up,
                entries: window::page(kept.iter().skip(from as usize).map(|(e, ..)| e.clone())),
            },
            ToService::Put(p) => FromService::Done(Some(put(&mut kept, p))),
            ToService::Import { put: p, .. } => {
                put(&mut kept, p);
                FromService::Done(None)
            }
            ToService::Remove(id) => {
                kept.retain(|(e, ..)| e.id != id);
                FromService::Done(None)
            }
            ToService::Secret { id, .. } => {
                // As long as a person takes, about.
                std::thread::sleep(Duration::from_millis(700));
                let (_, password, note) = kept.iter().find(|(e, ..)| e.id == id).cloned().unwrap();
                FromService::Secret { password: Wiping(password.into()), note: Wiping(note.into()) }
            }
            // What a sealed file looks like from here: bytes, more than one part of them.
            ToService::Sealed(from) => {
                let rest = &SEALED[from as usize..];
                let bytes = rest[..rest.len().min(window::PART_MOST)].to_vec();
                FromService::Sealed { of: SEALED.len() as u32, bytes }
            }
            ToService::BackedUp => {
                backed_up = (seconds(), 0);
                FromService::Done(None)
            }
            ToService::Restore { from, of, bytes } if from as usize + bytes.len() < of as usize => {
                FromService::Done(None)
            }
            ToService::Restore { .. } => {
                std::thread::sleep(Duration::from_millis(700));
                if now == State::Open {
                    FromService::Added { added: 2, here: 7, left: 0 }
                } else {
                    kept = entries();
                    *state.lock().unwrap() = State::Open;
                    FromService::Done(None)
                }
            }
            ToService::Export => {
                std::thread::sleep(Duration::from_millis(700));
                let mut file = std::fs::File::from(files.pop_front().unwrap());
                writeln!(file, "not every password").unwrap();
                FromService::Exported { entries: kept.len() as u32, partly: 0 }
            }
            ToService::Older => FromService::Older { now: [1; 16], all: older() },
            ToService::Back(_) => {
                std::thread::sleep(Duration::from_millis(700));
                kept = entries();
                kept.truncate(3);
                *state.lock().unwrap() = State::Open;
                FromService::Done(None)
            }
            ToService::SetUp(p) => {
                if p == Purpose::Make {
                    kept.clear();
                }
                *state.lock().unwrap() = State::Open;
                FromService::Done(None)
            }
            ToService::Cancel => FromService::Done(None),
        };
        let number = if matches!(answer, FromService::State { .. }) { 0 } else { n };
        if c.write_all(&answer.to_bytes(number)).is_err() {
            return;
        }
    }
}

fn state(word: &str) -> Option<State> {
    Some(match word.trim() {
        "open" => State::Open,
        "closed" => State::Closed,
        "none" => State::None,
        "other" => State::OtherPassword,
        "machine" => State::OtherMachine,
        "damaged" => State::Damaged,
        _ => return None,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let socket = PathBuf::from(args.first().expect("a socket's path"));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let now = Arc::new(Mutex::new(args.get(1).and_then(|w| state(w)).unwrap_or(State::Open)));
    let (word, at) = (beside(&socket, "say"), now.clone());
    std::thread::spawn(move || {
        loop {
            let mut said = String::new();
            if std::fs::File::open(&word).and_then(|mut f| f.read_to_string(&mut said)).is_ok()
                && let Some(s) = state(&said)
            {
                let _ = std::fs::remove_file(&word);
                *at.lock().unwrap() = s;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let asked = beside(&socket, "asked");
    std::thread::spawn(move || {
        for c in listener.incoming().flatten() {
            serve(c, now.clone(), asked.clone());
        }
    });
    vergence_passwords::run(socket, args.get(2).is_none_or(|a| a != "seen")).unwrap();
}
