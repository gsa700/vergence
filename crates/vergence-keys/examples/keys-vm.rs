//! For tools/lab/keys-vm: the login screen and the display server vdm meets
//! there, told line by line what to do, and a few looks from outside.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use vergence_dm::keys::window::{Edit, FromService, Link, Part, Put, ToService};
use vergence_dm::keys::{self, Ask, Purpose};
use vergence_dm::proto::{self, FromVdm, Service, ToVdm};
use vergence_dm::secret::{Secret, Wiping};
use vergence_dm::{elevate, paths, sys};

/// A conversation, each prompt answered: "New" and "Retype" with the last
/// answer, others with the first. vdm's own pages: the login password with the
/// second where there is one, the old one or the recovery key there was with the
/// third, and a new recovery key as it was shown, or "slip" where the last answer
/// says so, once.
fn converse(socket: &str, first: &[ToVdm], answers: &[&str]) -> String {
    let Ok(mut s) = UnixStream::connect(socket) else { return "no vdm".into() };
    if first.iter().any(|m| proto::send_to_vdm(&mut s, m).is_err()) {
        return "cut off".into();
    }
    let mut said = String::new();
    let (mut paper, mut slips) = (String::new(), answers.last() == Some(&"slip"));
    let secret = |t: &str| {
        let mut secret = Secret::new().unwrap();
        secret.push_str(t);
        ToVdm::Answer(secret)
    };
    loop {
        match proto::read_from_vdm(&mut s) {
            Ok(FromVdm::Page { key: Some(key), .. }) => {
                if answers.last() == Some(&"give-up") {
                    let _ = proto::send_to_vdm(&mut s, &ToVdm::Cancel);
                    continue;
                }
                // Read here, never by the window.
                paper = key.text().to_string();
                std::fs::write("/tmp/paper", &paper).unwrap();
                let _ = proto::send_to_vdm(&mut s, &secret(""));
            }
            Ok(FromVdm::Page { title, words, .. }) => {
                let a = match title.as_str() {
                    "Your recovery key" if words.starts_with("That does not") && answers.last() == Some(&"give-up") => {
                        let _ = proto::send_to_vdm(&mut s, &ToVdm::Cancel);
                        continue;
                    }
                    "Type your recovery key" if std::mem::take(&mut slips) => "00000-00000",
                    "Type your recovery key" => &paper,
                    "Your old login password" | "Your recovery key" => answers.get(2).unwrap_or(&""),
                    _ => answers.get(1).or(answers.first()).unwrap_or(&""),
                };
                let _ = proto::send_to_vdm(&mut s, &secret(a));
            }
            Ok(FromVdm::Prompt { text, .. }) => {
                // Closed with Escape while the password is checked: vdm hears it first.
                if answers.last() == Some(&"escape")
                    && let Some(ToVdm::Answering(id)) = first.last()
                {
                    let mut s = UnixStream::connect(socket).unwrap();
                    for m in [hello(Service::Elevate), ToVdm::Decline(*id)] {
                        proto::send_to_vdm(&mut s, &m).unwrap();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
                let new = text.starts_with("New") || text.starts_with("Retype");
                let a = if new { answers.last() } else { answers.first() };
                let _ = proto::send_to_vdm(&mut s, &secret(a.unwrap_or(&"")));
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
/// answers a prompt with what it was given for that: words with commas between, or
/// "decline", or "wait" to leave it unanswered. What was asked is kept in /tmp/asked.
fn register(answer: Arc<Mutex<String>>) -> String {
    let Ok(mut s) = UnixStream::connect(paths::SESSION_SOCKET) else { return "no vdm".into() };
    std::thread::spawn(move || {
        while let Ok(m) = proto::read_from_vdm(&mut s) {
            match m {
                FromVdm::LockNow => drop(proto::send_to_vdm(&mut s, &ToVdm::Presented)),
                FromVdm::Ask { id, what, who } => {
                    let a = answer.lock().unwrap().clone();
                    std::fs::write(format!("/tmp/asked-{}", sys::euid()), format!("{who}: {what}")).unwrap();
                    std::thread::spawn(move || match a.as_str() {
                        "wait" => {}
                        "decline" => {
                            let mut s = UnixStream::connect(paths::ELEVATE_SOCKET).unwrap();
                            for m in [hello(Service::Elevate), ToVdm::Decline(id)] {
                                proto::send_to_vdm(&mut s, &m).unwrap();
                            }
                        }
                        a => {
                            let a: Vec<&str> = a.split(',').collect();
                            converse(paths::ELEVATE_SOCKET, &[hello(Service::Elevate), ToVdm::Answering(id)], &a);
                        }
                    });
                }
                FromVdm::Withdrawn(_) => {
                    let _ = std::fs::write(format!("/tmp/withdrawn-{}", sys::euid()), "");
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
        // The Passwords window, below this one too: PROGRAM is it, or is not.
        ["window", program, answers, words @ ..] => {
            *answer.lock().unwrap() = answers.to_string();
            let o = std::process::Command::new(program).arg("window").args(words).output().unwrap();
            String::from_utf8_lossy(&o.stdout).into_owned()
        }
        ["quit"] => "bye".into(),
        _ => "what?".into(),
    });
}

/// The window's words to the service, one after the other; the last answer.
fn window(words: &[&str]) -> std::io::Result<String> {
    let mut link = Link::connect(&keys::socket(sys::euid()))?;
    link.stream().set_read_timeout(Some(std::time::Duration::from_secs(60)))?;
    let read = |link: &mut Link| {
        loop {
            match link.read()? {
                (0, FromService::State { .. }) => {}
                (_, FromService::Secret { password, .. }) => {
                    return Ok(format!("secret {}", String::from_utf8_lossy(&password)));
                }
                (_, m) => return std::io::Result::Ok(format!("{m:?}")),
            }
        }
    };
    let mut said = read(&mut link)?;
    if said.starts_with("Refused") {
        return Ok(said);
    }
    for word in words {
        let first = |link: &mut Link| -> std::io::Result<_> {
            link.say(1, &ToService::List(0))?;
            loop {
                if let (1, FromService::Page { entries, .. }) = link.read()? {
                    return Ok(entries.first().map_or(([9; 16], 0), |e| (e.id, e.changed)));
                }
            }
        };
        let named = word.strip_prefix("name=");
        let there = named.is_some() || matches!(*word, "show" | "copy");
        let (part, (id, changed)) = (Part::Password, if there { first(&mut link)? } else { ([0; 16], 0) });
        let m = match *word {
            "make" => ToService::SetUp(Purpose::Make),
            "change" => ToService::SetUp(Purpose::Change),
            "recover" => ToService::SetUp(Purpose::Recover),
            "new-key" => ToService::SetUp(Purpose::NewKey),
            "older" => ToService::Older,
            // The store's file to /tmp/backup, and from there; one part is enough here.
            "back-up" => {
                link.say(1, &ToService::Sealed(0))?;
                loop {
                    match link.read()? {
                        (1, FromService::Sealed { bytes, of }) if bytes.len() == of as usize => {
                            std::fs::write("/tmp/backup", bytes)?;
                            break ToService::BackedUp;
                        }
                        (1, m) => return Ok(format!("{m:?}")),
                        _ => {}
                    }
                }
            }
            "restore" => {
                let bytes = std::fs::read("/tmp/backup")?;
                ToService::Restore { from: 0, of: bytes.len() as u32, bytes }
            }
            // To the newest of the older copies.
            "back" => {
                link.say(1, &ToService::Older)?;
                loop {
                    match link.read()? {
                        (1, FromService::Older { all, .. }) => {
                            break ToService::Back(all.first().copied().unwrap_or_default());
                        }
                        (1, m) => return Ok(format!("{m:?}")),
                        _ => {}
                    }
                }
            }
            "list" => ToService::List(0),
            "show" => ToService::Secret { id, part, purpose: Purpose::Show },
            "copy" => ToService::Secret { id, part, purpose: Purpose::Copy },
            _ if named.is_some() => ToService::Put(Put {
                id: Some(id),
                changed,
                kind: 1,
                name: named.unwrap_or_default().into(),
                ..Put::default()
            }),
            // Backwards: what it is told is in its arguments, which others can read.
            word => ToService::Put(Put {
                kind: 1,
                name: "Example Shop".into(),
                password: Edit::Set(Wiping(word.bytes().rev().collect())),
                ..Put::default()
            }),
        };
        link.say(2, &m)?;
        said = read(&mut link)?;
    }
    Ok(said)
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
        ["window", words @ ..] => println!("{}", window(words).unwrap_or_else(|e| format!("cut off: {e}"))),
        ["ask", words @ ..] => println!("{:?}", elevate::request(words)),
        ["state", uid] => println!("{:?}", keys::state(&keys::socket(uid.parse().unwrap()))),
        // Not the word itself: it would be in this list of arguments.
        ["search", pid, reversed] => {
            let word: Vec<u8> = reversed.bytes().rev().collect();
            println!("{}", if search(pid, &word) { "found" } else { "not found" });
        }
        _ => std::process::exit(2),
    }
}
