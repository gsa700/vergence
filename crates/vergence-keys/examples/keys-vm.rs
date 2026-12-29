//! For tools/lab/keys-vm: the login screen and the display server vdm meets
//! there, told line by line what to do, and a few looks from outside.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use vergence_dm::keys::{self, Ask};
use vergence_dm::proto::{self, FromVdm, Service, ToVdm};
use vergence_dm::secret::Secret;
use vergence_dm::{elevate, paths, sys};

/// A conversation, each prompt answered: "New" and "Retype" with the last
/// answer, others with the first.
fn converse(socket: &str, first: &[ToVdm], answers: &[&str]) -> String {
    let Ok(mut s) = UnixStream::connect(socket) else { return "no vdm".into() };
    if first.iter().any(|m| proto::send_to_vdm(&mut s, m).is_err()) {
        return "cut off".into();
    }
    let mut said = String::new();
    loop {
        match proto::read_from_vdm(&mut s) {
            Ok(FromVdm::Prompt { text, .. }) => {
                let new = text.starts_with("New") || text.starts_with("Retype");
                let a = if new { answers.last() } else { answers.first() };
                let mut secret = Secret::new().unwrap();
                secret.push_str(a.unwrap_or(&""));
                let _ = proto::send_to_vdm(&mut s, &ToVdm::Answer(secret));
            }
            Ok(FromVdm::Done { ok, .. }) => return format!("{} {said}", if ok { "yes" } else { "no" }),
            Ok(FromVdm::Info(t) | FromVdm::Error(t)) => said += &t,
            _ => return "cut off".into(),
        }
    }
}

/// Lines from /ctl/NAME, each answered on /ctl/NAME-said.
fn told(name: &str, mut each: impl FnMut(&[&str]) -> String) {
    let open = |n: String| std::fs::OpenOptions::new().read(true).write(true).open(Path::new("/ctl").join(n)).unwrap();
    let mut said = open(format!("{name}-said"));
    for line in BufReader::new(open(name.to_string())).lines().map_while(Result::ok) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let answer = each(&words).replace('\n', " ");
        let quit = words.first() == Some(&"quit") || words.first() == Some(&"login") && answer.starts_with("yes");
        writeln!(said, "{answer}").unwrap();
        if quit {
            return;
        }
    }
}

fn hello(service: Service) -> ToVdm {
    ToVdm::Hello { version: proto::VERSION, service }
}

/// Registered with vdm, as the display server is: locks when told, and
/// answers a prompt with the password it was given for that.
fn register(answer: Arc<Mutex<String>>) -> String {
    let Ok(mut s) = UnixStream::connect(paths::SESSION_SOCKET) else { return "no vdm".into() };
    std::thread::spawn(move || {
        while let Ok(m) = proto::read_from_vdm(&mut s) {
            match m {
                FromVdm::LockNow => drop(proto::send_to_vdm(&mut s, &ToVdm::Presented)),
                FromVdm::Ask { id, .. } => {
                    let a = answer.lock().unwrap().clone();
                    std::thread::spawn(move || {
                        converse(paths::ELEVATE_SOCKET, &[hello(Service::Elevate), ToVdm::Answering(id)], &[&a])
                    });
                }
                _ => {}
            }
        }
    });
    "registered".into()
}

fn desk() {
    let uid = sys::euid();
    let answer = Arc::new(Mutex::new(String::new()));
    let mut service: Option<UnixStream> = None;
    let mut held: Option<UnixStream> = None;
    register(answer.clone());
    told(&format!("desk-{uid}"), |w| match w {
        ["register"] => register(answer.clone()),
        [a @ ("locked" | "unlocked")] => {
            if service.as_ref().is_none_or(sys::hung_up) {
                service = UnixStream::connect(keys::socket(uid)).ok();
            }
            let a = if *a == "locked" { Ask::Locked } else { Ask::Unlocked };
            format!("{:?}", service.as_ref().map(|s| keys::ask(s, a).is_ok()))
        }
        ["gone"] => {
            service = None;
            "gone".into()
        }
        // A prompt nobody answers: its check waits.
        ["hold"] => {
            let mut s = UnixStream::connect(paths::UNLOCK_SOCKET).unwrap();
            proto::send_to_vdm(&mut s, &hello(Service::Unlock)).unwrap();
            let asked = matches!(proto::read_from_vdm(&mut s), Ok(FromVdm::Prompt { .. }));
            held = Some(s);
            format!("held {asked} {}", held.is_some())
        }
        ["unlock", password] => converse(paths::UNLOCK_SOCKET, &[hello(Service::Unlock)], &[password]),
        ["ask", password, words @ ..] => {
            *answer.lock().unwrap() = password.to_string();
            // From a program below this one, as vdm wants it.
            let o = std::process::Command::new("/proc/self/exe").arg("ask").args(words).output().unwrap();
            String::from_utf8_lossy(&o.stdout).into_owned()
        }
        ["quit"] => "bye".into(),
        _ => "what?".into(),
    });
}

/// Whether a process has the word in memory it can write.
fn search(pid: &str, word: &[u8]) -> bool {
    use std::os::unix::fs::FileExt;
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap();
    let mem = std::fs::File::open(format!("/proc/{pid}/mem")).unwrap();
    let mut read = 0;
    let found = maps.lines().filter(|l| l.contains(" rw")).any(|l| {
        let (from, to) = l.split_whitespace().next().unwrap().split_once('-').unwrap();
        let (from, to) = (u64::from_str_radix(from, 16).unwrap(), u64::from_str_radix(to, 16).unwrap());
        (from..to).step_by(4096).any(|at| {
            let mut page = [0; 4096 + 64];
            let n = mem.read_at(&mut page, at).unwrap_or(0);
            read += n;
            page[..n].windows(word.len()).any(|w| w == word)
        })
    });
    assert!(read > 100_000, "its memory was not read");
    found
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["--drm", "--greeter"] => {
            unsafe extern "C" {
                fn signal(sig: i32, handler: usize) -> usize;
            }
            // vdm ends it at a yes, which is still to be passed on: SIGTERM ignored.
            // SAFETY: plain numbers.
            unsafe { signal(15, 1) };
            told("greeter", |w| match w {
                ["login", user, answers @ ..] => {
                    let login = ToVdm::Login { user: user.to_string(), session: 0 };
                    converse(paths::GREETER_SOCKET, &[hello(Service::Login), login], answers)
                }
                _ => "here".into(),
            })
        }
        ["session"] => desk(),
        ["ask", words @ ..] => println!("{:?}", elevate::request(words)),
        ["state", uid] => println!("{:?}", keys::state(&keys::socket(uid.parse().unwrap()))),
        // The store step 3's window will make: as the person, with the machine's key.
        ["create", home, password] => {
            let key = std::fs::read(Path::new(paths::STATE_DIR).join("keys/1000")).unwrap();
            sys::drop_to(1000, 1000, &[1000]).unwrap();
            let folder = Path::new(home).join(".local/share/vergence/keys");
            let account = vergence_keys::Key::from_slice(&key).unwrap().unwrap();
            let paper = vergence_keys::RecoveryKey::random().unwrap();
            vergence_keys::Store::create(&folder, password.as_bytes(), &account, &paper, Default::default()).unwrap();
            println!("made");
        }
        // Not the word itself: it would be in this list of arguments.
        ["search", pid, reversed] => {
            let word: Vec<u8> = reversed.bytes().rev().collect();
            println!("{}", if search(pid, &word) { "found" } else { "not found" });
        }
        _ => std::process::exit(2),
    }
}
