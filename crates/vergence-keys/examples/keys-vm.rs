//! For tools/lab/keys-vm: the login screen and the display server vdm meets
//! there, told line by line what to do, and a few looks from outside.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::OpenOptionsExt;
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
                FromVdm::Ask { id, what, who, .. } => {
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
        // Another program under the window's path, in a file system view of its own.
        ["posing", answers, words @ ..] => {
            *answer.lock().unwrap() = answers.to_string();
            let line =
                "mount --bind /usr/bin/another /usr/bin/vergence-passwords && exec vergence-passwords window \"$@\"";
            unshared(&["-c", "--keep-caps", "-m", "bash", "-c", line, "bash"], words)
        }
        // Among processes of its own, as a confined program is.
        ["apart", answers, words @ ..] => {
            *answer.lock().unwrap() = answers.to_string();
            unshared(&["-c", "-pf", "/usr/bin/another", "window"], words)
        }
        // Not waited for: the desk goes on meanwhile.
        ["window-behind", program, answers, words @ ..] => {
            *answer.lock().unwrap() = answers.to_string();
            let said = std::fs::File::create("/tmp/behind").unwrap();
            std::process::Command::new(program).arg("window").args(words).stdout(said).spawn().unwrap();
            "started".into()
        }
        ["quit"] => "bye".into(),
        _ => "what?".into(),
    });
}

fn unshared(how: &[&str], words: &[&str]) -> String {
    let o = std::process::Command::new("unshare").args(how).args(words).output().unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr)
}

/// The window's words to the service, one after the other; the last answer.
fn window(words: &[&str]) -> std::io::Result<String> {
    if let ["attack", pid] = words {
        return Ok(attack(pid));
    }
    if let ["slip-in", pid, words @ ..] = words {
        return slip_in(pid, words);
    }
    talk(Link::connect(&keys::socket(sys::euid()))?, words)
}

fn talk(mut link: Link, words: &[&str]) -> std::io::Result<String> {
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
            // To a new file; or to one on the drive below that answers no write.
            "export" | "hang" => {
                let new = *word == "export";
                let at = if new { "/tmp/export" } else { "/tmp/drive/file" };
                let mut how = std::fs::OpenOptions::new();
                let file = how.write(true).create_new(new).mode(0o600).open(at)?;
                link.hand(2, &ToService::Export, &file)?;
                said = read(&mut link)?;
                continue;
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

/// A drive with one file, 'file', that takes a write and never answers it, nor
/// anything after it. As root: mounts itself (FUSE's own words, by their numbers).
fn drive(at: &str) -> std::io::Result<()> {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn mount(what: *const i8, at: *const i8, kind: *const i8, flags: u64, data: *const i8) -> i32;
    }
    const FILE: u64 = 2;
    let mut device = std::fs::OpenOptions::new().read(true).write(true).open("/dev/fuse")?;
    let fd = device.as_raw_fd();
    let text = |t: &str| std::ffi::CString::new(t).unwrap();
    let data = text(&format!("fd={fd},rootmode=40000,user_id=1000,group_id=1000,allow_other"));
    let (name, at) = (text("drive"), text(at));
    // SAFETY: strings that live across the call.
    if unsafe { mount(name.as_ptr().cast(), at.as_ptr().cast(), c"fuse".as_ptr().cast(), 0, data.as_ptr().cast()) } != 0
    {
        return Err(std::io::Error::last_os_error());
    }
    let attributes = |node: u64| {
        let (mode, links) = if node == FILE { (0o100600u32, 1u32) } else { (0o040755, 2) };
        let mut b = [node, 0, 0, 0, 0, 0].map(u64::to_le_bytes).concat();
        b.extend([0, 0, 0, mode, links, 1000, 1000, 0, 4096, 0].map(u32::to_le_bytes).concat());
        b
    };
    let mut room = vec![0; 1 << 20];
    let mut silent = false;
    loop {
        let n = device.read(&mut room)?;
        let word = |at: usize| u32::from_le_bytes(room[at..at + 4].try_into().unwrap());
        let (what, node) = (word(4), u64::from_le_bytes(room[16..24].try_into().unwrap()));
        let answer = match what {
            // Forget, interrupt, and many to forget: no answer is due.
            2 | 36 | 42 => continue,
            16 => {
                std::fs::write("/tmp/hangs", "")?;
                silent = true;
                continue;
            }
            _ if silent => continue,
            26 => {
                let mut b = [7u32, 31, 1 << 16, 0, 0, 1 << 16, 1].map(u32::to_le_bytes).concat();
                b.resize(64, 0);
                Some(b)
            }
            1 if &room[40..n] == b"file\0" => {
                let mut b = [FILE, 0, 0, 0, 0].map(u64::to_le_bytes).concat();
                b.extend(attributes(FILE));
                Some(b)
            }
            3 | 4 => {
                let mut b = [0u64; 2].map(u64::to_le_bytes).concat();
                b.extend(attributes(node));
                Some(b)
            }
            14 => Some(vec![0; 16]),
            _ => None,
        };
        // Not there, or not known here.
        let error = if answer.is_some() {
            0
        } else if what == 1 {
            -2i32
        } else {
            -38
        };
        let answer = answer.unwrap_or_default();
        let head = [&(16 + answer.len() as u32).to_le_bytes()[..], &error.to_le_bytes(), &room[8..16]].concat();
        device.write_all(&[head, answer].concat())?;
    }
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
    assert!(found || read > 100_000, "its memory was not read");
    found
}

/// What a program of the person's tries on the service itself. Each that worked
/// is named; a machine where none does says "nothing".
fn attack(pid: &str) -> String {
    use std::os::unix::fs::FileExt;
    unsafe extern "C" {
        fn syscall(number: i64, ...) -> i64;
    }
    let n: i64 = pid.parse().unwrap();
    let mut worked = Vec::new();
    let mut tried = |what: &'static str, done: bool| {
        if done {
            worked.push(what);
        }
    };
    for f in ["mem", "maps", "environ", "auxv", "stack", "syscall", "io"] {
        let read = std::fs::File::open(format!("/proc/{pid}/{f}"));
        // An open one is not yet a read one.
        tried(f, read.is_ok_and(|r| f == "mem" || r.read_at(&mut [0; 64], 0).is_ok_and(|n| n > 0)));
    }
    tried("its open files", std::fs::read_dir(format!("/proc/{pid}/fd")).is_ok_and(|mut d| d.next().is_some()));
    tried("its program", std::fs::read("/usr/libexec/vergence/vergence-keys").is_ok());
    let mut room = [0u8; 64];
    let at = [room.as_mut_ptr() as usize, room.len()];
    let from = [0x1000usize, 64];
    // SAFETY: plain numbers, and two lists of one place each. Of the last two,
    // only a refusal says that it was not allowed; a wrong address is another error.
    unsafe {
        tried("attach", syscall(101, 16i64, n, 0i64, 0i64) == 0);
        tried("seize", syscall(101, 0x4206i64, n, 0i64, 0i64) == 0);
        let read = syscall(310, n, at.as_ptr(), 1i64, from.as_ptr(), 1i64, 0i64);
        let why = std::io::Error::last_os_error().raw_os_error();
        tried("read across", read >= 0 || why != Some(1));
        let handle = syscall(434, n, 0i64);
        tried("take its files", (0..8i64).any(|fd| syscall(438, handle, fd, 0i64) >= 0));
    }
    // Root could, and there would be nothing left to test.
    if sys::euid() == 0 {
        return worked.join(", ");
    }
    let socket = keys::socket(sys::euid());
    let beside = socket.with_file_name("mine");
    tried("a file beside its socket", std::fs::write(&beside, "").is_ok());
    tried("its socket moved", std::fs::rename(&socket, &beside).is_ok());
    tried("its socket removed", std::fs::remove_file(&socket).is_ok());
    tried("the folder moved", std::fs::rename(socket.parent().unwrap(), "/run/vdm/other").is_ok());
    tried("the machine's keys", std::fs::read_dir("/var/lib/vdm/keys").is_ok());
    tried("vdm's own folder", std::fs::read_dir("/var/lib/vdm").is_ok());
    if worked.is_empty() { "nothing".into() } else { worked.join(", ") }
}

/// Connects while the service is stopped, and is the installed window by the
/// time it looks; another program keeps the connection and speaks on it.
fn slip_in(pid: &str, words: &[&str]) -> std::io::Result<String> {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
        fn fork() -> i32;
    }
    let n: i32 = pid.parse().unwrap();
    // SAFETY: plain numbers; the child of a program with one thread.
    unsafe {
        kill(n, 19);
        let link = Link::connect(&keys::socket(sys::euid()))?;
        fcntl(link.stream().as_raw_fd(), 2, 0);
        if fork() != 0 {
            return Err(std::process::Command::new("/usr/bin/vergence-passwords").arg("wait").exec());
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        kill(n, 18);
        talk(link, words)
    }
}

/// Everything at once: more connections than anyone needs, some silent, some with
/// half a message, some with nonsense, until told to stop.
fn flood(socket: &Path) {
    let mut open = Vec::new();
    for n in 0u32.. {
        if Path::new("/tmp/enough").exists() {
            return;
        }
        let Ok(mut s) = UnixStream::connect(socket) else {
            open.clear();
            continue;
        };
        let _ = s.set_nonblocking(true);
        let _ = match n % 4 {
            0 => Ok(()),
            1 => s.write_all(&ToService::Hello(1).to_bytes(0)[..5]),
            2 => s.write_all(&[n as u8; 4096]),
            _ => s.write_all(&vec![0xff; 1 << 20]),
        };
        open.push(s);
        if open.len() > 900 {
            open.drain(..450);
        }
    }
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
        ["wait"] => std::thread::sleep(std::time::Duration::from_secs(20)),
        ["attack", pid] => println!("{}", attack(pid)),
        ["flood", socket] => flood(Path::new(socket)),
        ["drive", at] => println!("{:?}", drive(at)),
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
