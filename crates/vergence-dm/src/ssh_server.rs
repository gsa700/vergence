//! The system's SSH server, on or off: Settings > Privacy > Remote. Vergence
//! Remote goes through it, and a new install has it off.
//!
//! - **On and off** is the service manager's: now, and at every start.
//! - **Passwords** are refused unless a person asks for them: one file of ours
//!   ([`OURS`]) among those sshd reads before its own settings. It is made the
//!   first time SSH is turned on here. Where SSH was on already nothing is
//!   written until its switch is used.
//! - What counts is what sshd itself says it will do ([`passwords`]), not what
//!   was written: where another file decides, the change is taken back.
//!
//! Which keys are let in is each account's own file, not vdm's (Settings'
//! ssh.rs).
//!
//! vdm starts itself anew for each of these ([`RUN`]): the tools take seconds,
//! and vdm goes on answering.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// vdm's first word for the process that does it, and the question on the
/// power socket.
pub const RUN: &str = "ssh-server";
/// Read before the others there, and all of them before sshd_config's own
/// lines: the first to name a setting decides.
pub const OURS: &str = "/etc/ssh/sshd_config.d/00-vergence.conf";

const SERVICE: &str = "/var/service/sshd";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    On,
    Off,
    /// Whether an account's password is enough to connect.
    Passwords(bool),
}

impl Change {
    pub fn word(self) -> &'static str {
        match self {
            Change::On => "on",
            Change::Off => "off",
            Change::Passwords(true) => "passwords",
            Change::Passwords(false) => "keys",
        }
    }

    pub fn from_word(word: &str) -> Option<Change> {
        [Change::On, Change::Off, Change::Passwords(true), Change::Passwords(false)]
            .into_iter()
            .find(|c| c.word() == word)
    }

    /// At the prompt.
    pub fn describe(self) -> &'static str {
        match self {
            Change::On => {
                "Let other computers connect to this one over SSH, now and whenever it is on. They need a key that an \
                 account here has let in, unless passwords are allowed too"
            }
            Change::Off => "Stop letting other computers connect to this one over SSH",
            Change::Passwords(true) => {
                "Let anyone who reaches this computer over the network, and knows or guesses an account's password, \
                 connect over SSH"
            }
            Change::Passwords(false) => "Let other computers connect over SSH with a key only, not with a password",
        }
    }
}

/// How it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// No SSH server is installed, or the system starts it in a way not known here.
    None,
    Off,
    /// `passwords`: None where sshd would not say.
    On {
        passwords: Option<bool>,
    },
}

impl State {
    fn words(self) -> &'static str {
        match self {
            State::None => "none",
            State::Off => "off",
            State::On { passwords: Some(true) } => "on passwords",
            State::On { passwords: Some(false) } => "on keys",
            State::On { passwords: None } => "on",
        }
    }

    pub fn from_words(words: &str) -> Option<State> {
        let on = [Some(true), Some(false), None].map(|passwords| State::On { passwords });
        [State::None, State::Off].into_iter().chain(on).find(|s| s.words() == words.trim())
    }
}

/// Asked of the running vdm, by anyone with a session at the machine: only
/// root may read all of sshd's settings. Takes a moment: on a thread.
pub fn state() -> Result<State, String> {
    let mut s = UnixStream::connect(crate::paths::POWER_SOCKET).map_err(|e| format!("vdm is not running ({e})"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    s.write_all(format!("{RUN}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut said = String::new();
    BufReader::new(&s).take(4096).read_line(&mut said).map_err(|e| e.to_string())?;
    let said = said.trim();
    said.strip_prefix("ok ")
        .and_then(State::from_words)
        .ok_or_else(|| said.strip_prefix("no: ").unwrap_or(said).to_string())
}

/// vdm's side: the process that does it, and its words once it has ended. On a
/// thread. `word`: a [`Change`]'s, or "state". The process is reaped by vdm's
/// loop.
pub fn ask_anew(word: &str) -> Result<String, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(me)
        .args([RUN, word])
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut said = String::new();
    if let Some(out) = child.stdout.take() {
        out.take(4096).read_to_string(&mut said).map_err(|e| e.to_string())?;
    }
    let said = said.trim();
    match said.split_once(' ') {
        Some(("ok", words)) => Ok(words.to_string()),
        Some(("no:", why)) => Err(why.to_string()),
        _ => Err("it ended without a word".into()),
    }
}

/// The process itself (root): one line to standard output.
pub fn carry_out(words: &[&str]) -> i32 {
    let done = match words {
        ["state"] => Ok(look().words().to_string()),
        [word] => match Change::from_word(word) {
            Some(c) => one_at_a_time().and_then(|_held| change(c)),
            None => return 2,
        },
        _ => return 2,
    };
    match &done {
        Ok(said) => println!("ok {}", crate::proto::clean(said)),
        Err(why) => println!("no: {}", crate::proto::clean(why)),
    }
    i32::from(done.is_err())
}

/// Held until it is let go.
fn one_at_a_time() -> Result<std::fs::File, String> {
    let at = Path::new(crate::paths::POWER_SOCKET).with_file_name("ssh-server.lock");
    let f = std::fs::File::create(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    f.try_lock().map_err(|_| "it is being changed already".to_string())?;
    Ok(f)
}

// ---- the service ----

/// What starts the system's services.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Manager {
    Runit,
    /// The unit's name: Debian calls it ssh.
    Systemd(&'static str),
    Rc,
}

fn sshd() -> Option<&'static str> {
    ["/usr/bin/sshd", "/usr/sbin/sshd", "/usr/local/sbin/sshd"].into_iter().find(|p| Path::new(p).is_file())
}

fn manager() -> Option<Manager> {
    sshd()?;
    if cfg!(target_os = "freebsd") {
        return Some(Manager::Rc);
    }
    if Path::new("/run/systemd/system").is_dir() {
        let there = |unit: &str| {
            ["/etc", "/usr/lib", "/lib"]
                .iter()
                .any(|d| Path::new(&format!("{d}/systemd/system/{unit}.service")).exists())
        };
        return ["ssh", "sshd"].into_iter().find(|u| there(u)).map(Manager::Systemd);
    }
    (Path::new("/etc/sv/sshd/run").exists() && Path::new("/var/service").is_dir()).then_some(Manager::Runit)
}

/// A tool run to its end: what it said, or why not.
fn tool(name: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(name).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{name}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said = said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it failed").trim();
    Err(if said.starts_with(name) { said.to_string() } else { format!("{name}: {said}") })
}

impl Manager {
    fn is_on(self) -> bool {
        match self {
            Manager::Runit => Path::new(SERVICE).symlink_metadata().is_ok(),
            // Ubuntu has a socket start it at the first connection.
            Manager::Systemd(unit) => [unit.to_string(), format!("{unit}.socket")]
                .iter()
                .any(|u| tool("systemctl", &["is-active", u]).is_ok() || tool("systemctl", &["is-enabled", u]).is_ok()),
            Manager::Rc => tool("service", &["sshd", "enabled"]).is_ok(),
        }
    }

    fn start(self) -> Result<(), String> {
        match self {
            Manager::Runit => {
                std::os::unix::fs::symlink("/etc/sv/sshd", SERVICE).map_err(|e| format!("{SERVICE}: {e}"))?;
                // runit looks for new services every five seconds.
                let end = Instant::now() + Duration::from_secs(12);
                while !tool("sv", &["status", SERVICE]).is_ok_and(|s| s.starts_with("run:")) {
                    // Turned off a moment ago, it may be watched still, and held down.
                    let _ = tool("sv", &["up", SERVICE]);
                    if Instant::now() > end {
                        let _ = std::fs::remove_file(SERVICE);
                        return Err("the SSH server did not start".into());
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                Ok(())
            }
            Manager::Systemd(unit) => tool("systemctl", &["enable", "--now", unit]).map(drop),
            Manager::Rc => {
                tool("sysrc", &["sshd_enable=YES"])?;
                tool("service", &["sshd", "start"]).map(drop)
            }
        }
    }

    /// Whoever is connected stays until they leave.
    fn stop(self) -> Result<(), String> {
        match self {
            Manager::Runit => {
                let _ = tool("sv", &["down", SERVICE]);
                std::fs::remove_file(SERVICE).map_err(|e| format!("{SERVICE}: {e}"))
            }
            Manager::Systemd(unit) => {
                let socket = format!("{unit}.socket");
                if tool("systemctl", &["cat", &socket]).is_ok() {
                    tool("systemctl", &["disable", "--now", &socket])?;
                }
                tool("systemctl", &["disable", "--now", unit]).map(drop)
            }
            Manager::Rc => {
                let stopped = tool("service", &["sshd", "stop"]);
                tool("sysrc", &["sshd_enable=NO"])?;
                stopped.map(drop)
            }
        }
    }

    /// Its settings read again; nobody connected is cut off.
    fn reload(self) -> Result<(), String> {
        match self {
            Manager::Runit => tool("sv", &["hup", SERVICE]),
            Manager::Systemd(unit) => tool("systemctl", &["try-reload-or-restart", unit]),
            Manager::Rc => tool("service", &["sshd", "reload"]),
        }
        .map(drop)
    }
}

// ---- what it is asked to do ----

fn look() -> State {
    match manager() {
        None => State::None,
        Some(m) if !m.is_on() => State::Off,
        Some(_) => State::On { passwords: passwords().ok() },
    }
}

/// Whether sshd, with all its settings read, takes a password.
fn passwords() -> Result<bool, String> {
    // Debian's wants its empty folder before it says anything, and has it only
    // while it runs.
    if matches!(manager(), Some(Manager::Systemd(_))) {
        let _ = std::fs::DirBuilder::new().mode(0o755).create("/run/sshd");
    }
    let said = tool(sshd().ok_or("no SSH server is installed")?, &["-T"])?;
    takes_passwords(&said).ok_or_else(|| "the SSH server does not say whether it takes passwords".into())
}

/// Of `sshd -T`, whose names are in small letters or not, by its version. The
/// second way asks through PAM, which means the password. None where it says
/// nothing of them: never taken for a no.
fn takes_passwords(said: &str) -> Option<bool> {
    let mut first = None;
    let mut either = false;
    for l in said.lines() {
        let Some((name, to)) = l.trim().split_once(' ') else { continue };
        let yes = !to.trim().eq_ignore_ascii_case("no");
        if name.eq_ignore_ascii_case("PasswordAuthentication") {
            first = Some(yes);
            either |= yes;
        } else if name.eq_ignore_ascii_case("KbdInteractiveAuthentication") {
            either |= yes;
        }
    }
    first.map(|_| either)
}

fn ours(passwords: bool) -> String {
    let says = if passwords {
        "PasswordAuthentication yes\n"
    } else {
        "PasswordAuthentication no\nKbdInteractiveAuthentication no\n"
    };
    format!(
        "# Written by Vergence: Settings, Privacy, Remote. Without this file the rest of\n\
         # the SSH server's settings decide.\n{says}"
    )
}

/// Our file says so and sshd agrees, or it is as it was.
fn set_passwords(allowed: bool) -> Result<(), String> {
    let file = Path::new(OURS);
    let before = match std::fs::read(file) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{OURS}: {e}")),
    };
    let put = |text: &[u8]| -> std::io::Result<()> {
        if let Some(d) = file.parent().filter(|d| !d.exists()) {
            std::fs::DirBuilder::new().mode(0o755).create(d)?;
        }
        // Not ".conf" while it is written: sshd does not read it.
        let beside = file.with_extension("new");
        std::fs::write(&beside, text)?;
        std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(0o644))?;
        std::fs::rename(beside, file)
    };
    put(ours(allowed).as_bytes()).map_err(|e| format!("{OURS}: {e}"))?;
    let why = match passwords() {
        Ok(now) if now == allowed => return Ok(()),
        Ok(_) => "the SSH server's other settings decide whether passwords are taken (/etc/ssh/sshd_config)".into(),
        Err(why) => why,
    };
    let _ = match before {
        Some(b) => put(&b),
        None => std::fs::remove_file(file),
    };
    Err(why)
}

fn change(c: Change) -> Result<String, String> {
    let m = manager().ok_or("no SSH server that Vergence can start is installed")?;
    match c {
        Change::On if m.is_on() => Ok("SSH was on already".into()),
        Change::On => {
            // It needs its own keys before it says anything of its settings.
            tool("ssh-keygen", &["-A"])?;
            if !Path::new(OURS).exists() {
                set_passwords(false)?;
            }
            m.start().map(|()| "other computers can connect over SSH".into())
        }
        Change::Off if !m.is_on() => Ok("SSH was off already".into()),
        Change::Off => m.stop().map(|()| "no other computer can connect over SSH".into()),
        Change::Passwords(allowed) => {
            tool("ssh-keygen", &["-A"])?;
            set_passwords(allowed)?;
            if m.is_on() {
                m.reload()?;
            }
            Ok(if allowed { "a password is enough to connect over SSH" } else { "only a key connects over SSH" }.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_there_and_back() {
        for c in [Change::On, Change::Off, Change::Passwords(true), Change::Passwords(false)] {
            assert_eq!(Change::from_word(c.word()), Some(c));
        }
        for bad in ["", "ON", "state", "on off", "password"] {
            assert_eq!(Change::from_word(bad), None, "{bad}");
        }
        let on = |passwords| State::On { passwords };
        for s in [State::None, State::Off, on(None), on(Some(true)), on(Some(false))] {
            assert_eq!(State::from_words(s.words()), Some(s));
        }
        assert_eq!(State::from_words("not understood"), None);
    }

    #[test]
    fn what_sshd_says_of_passwords() {
        let says = |p: &str, k: &str| {
            let text = format!("Port 22\nPasswordAuthentication {p}\nKbdInteractiveAuthentication {k}\nUsePAM yes\n");
            assert_eq!(takes_passwords(&text), takes_passwords(&text.to_lowercase()));
            takes_passwords(&text)
        };
        assert_eq!([says("yes", "no"), says("no", "yes"), says("no", "no")], [Some(true), Some(true), Some(false)]);
        assert_eq!([takes_passwords(""), takes_passwords("port 22\nusepam yes\n")], [None, None]);
    }

    #[test]
    fn our_file_names_both_ways_a_password_is_taken() {
        let no = ours(false);
        assert!(no.contains("\nPasswordAuthentication no\n") && no.contains("\nKbdInteractiveAuthentication no\n"));
        assert!(no.lines().take(2).all(|l| l.starts_with('#')));
        assert!(ours(true).ends_with("\nPasswordAuthentication yes\n"));
    }
}
