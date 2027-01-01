//! The named actions an elevation prompt may approve (docs/elevation-
//! milestone-1.md): each a fixed thing vdm does with its own code, its
//! arguments checked here, and said in words for the prompt. Nothing a
//! program sends reaches a shell or names a path.

use crate::keys::window::Part;
use crate::keys::{About, Purpose};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

/// One action vdm may carry out after the prompt's yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Automatic login for this person (VDM milestone 1's rules still apply).
    AutologinOn(String),
    AutologinOff,
    /// The login screen at boot (STATE_DIR/login-screen).
    LoginScreenOn,
    LoginScreenOff,
    /// The login screen's picture: a copy of this file (read as the person
    /// who asks), shown to anyone at the machine.
    LoginWallpaper(String),
    /// The login screen's picture back to Vergence's default.
    LoginWallpaperDefault,
    /// A signal to a process the person may not signal themselves (another
    /// user's): the process by its pid and its start (seconds since 1970),
    /// so a pid reused since it was chosen is refused.
    ProcessSignal {
        pid: u32,
        started: u64,
        signal: Signal,
    },
    /// A process's nice value, -20 (first) to 19 (last): another user's, or
    /// the person's own made to come before others (only root may).
    ProcessNice {
        pid: u32,
        started: u64,
        nice: i32,
    },
    /// An optional wallpaper collection installed from Vergence's package
    /// repository: one this release offers, by its number (collections.rs).
    WallpapersInstall(u32),
    /// An installed collection removed, offered or not.
    WallpapersRemove(u32),
    /// The asker's own login shell, by its name (LOGIN_SHELLS): the path
    /// is the one /etc/shells lists, never one the program sends.
    LoginShell(String),
    /// The asker's saved passwords opened with the password typed at the
    /// prompt (keys.rs), when they are closed and something needs one.
    KeysOpen,
    /// What the Passwords window asks through the service (keys.rs), never a
    /// program by itself: one secret shown or copied, of the entry with this
    /// name; a store made; or opened with the new login password.
    Keys {
        purpose: crate::keys::Purpose,
        about: About,
    },
    /// The computer's time zone, by its name in the system's own list
    /// (vergence_types::zone).
    TimeZone(String),
    /// The computer's keyboard layout: one of those offered (keyboard.rs).
    KeyboardLayout(&'static crate::keyboard::Choice),
    /// The system's SSH server on or off, or whether it takes passwords
    /// (ssh_server.rs).
    SshServer(crate::ssh_server::Change),
    /// A VPN added from a WireGuard settings file (vpn.rs). The file is read
    /// as the person who asks and checked whole before the prompt
    /// ([`Action::with_file`] fills `read`), so the prompt says where the
    /// tunnel goes and what it carries, and what is kept is what was read
    /// then, whatever the file holds later.
    VpnAdd {
        path: String,
        read: Option<crate::vpn::Read>,
    },
    /// A kept VPN taken down and forgotten, by its name.
    VpnRemove(String),
    /// A removable drive erased, one empty volume made on it, or an image
    /// written to it (disks.rs). vdm
    /// looks at the drive before the prompt ([`Action::with_file`] fills
    /// `found`), so the prompt says what the kernel knows of it.
    Disk {
        job: crate::disks::Job,
        found: Option<crate::disks::Found>,
    },
    /// Vergence installed on a disk of this computer, from a live session
    /// (install.rs). The engine looks at the disk before the prompt (`found`),
    /// and what is asked is asked in vdm's own pages, without the password.
    Install {
        plan: Box<crate::install::plan::Plan>,
        found: Option<crate::install::Facts>,
    },
}

/// The login shells Settings > Shell offers: the ones Vergence sets up.
pub const LOGIN_SHELLS: [&str; 2] = ["zsh", "bash"];

/// A shell's path as /etc/shells lists it: the first line naming a
/// program of that name that is there and runnable.
pub fn login_shell_path(name: &str) -> Option<String> {
    shell_in(&std::fs::read_to_string("/etc/shells").ok()?, name, |p| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

fn shell_in(list: &str, name: &str, runnable: impl Fn(&str) -> bool) -> Option<String> {
    list.lines().map(str::trim).filter(|l| l.starts_with('/') && !l.contains(char::is_whitespace)).find_map(|l| {
        (std::path::Path::new(l).file_name().is_some_and(|n| n == name) && runnable(l)).then(|| l.to_string())
    })
}

/// The signals a process list sends, by name (their numbers differ between
/// the systems).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// SIGTERM: asked to end, its own way.
    Quit,
    /// SIGKILL: ended at once.
    ForceQuit,
    /// SIGHUP.
    HangUp,
    /// SIGINT (Ctrl+C).
    Interrupt,
    /// SIGSTOP: paused.
    Pause,
    /// SIGCONT: going again after a pause.
    Resume,
}

impl Signal {
    pub const ALL: [Signal; 6] =
        [Signal::Quit, Signal::ForceQuit, Signal::HangUp, Signal::Interrupt, Signal::Pause, Signal::Resume];

    pub fn word(self) -> &'static str {
        match self {
            Signal::Quit => "quit",
            Signal::ForceQuit => "force-quit",
            Signal::HangUp => "hang-up",
            Signal::Interrupt => "interrupt",
            Signal::Pause => "pause",
            Signal::Resume => "resume",
        }
    }

    pub fn from_word(w: &str) -> Option<Signal> {
        Signal::ALL.into_iter().find(|s| s.word() == w)
    }

    /// In words for a person ("Force Quit").
    pub fn label(self) -> &'static str {
        match self {
            Signal::Quit => "Quit",
            Signal::ForceQuit => "Force Quit",
            Signal::HangUp => "Hang Up",
            Signal::Interrupt => "Interrupt",
            Signal::Pause => "Pause",
            Signal::Resume => "Resume",
        }
    }

    /// The system's number for it.
    pub fn number(self) -> i32 {
        #[cfg(target_os = "linux")]
        let (stop, cont) = (19, 18);
        #[cfg(not(target_os = "linux"))]
        let (stop, cont) = (17, 19);
        match self {
            Signal::Quit => 15,
            Signal::ForceQuit => 9,
            Signal::HangUp => 1,
            Signal::Interrupt => 2,
            Signal::Pause => stop,
            Signal::Resume => cont,
        }
    }
}

/// A process the prompt names: its name and owner as the kernel says, never
/// as the asking program says; or that it is gone.
fn process_words(pid: u32, started: u64) -> String {
    match vergence_sysinfo::procs::identity(pid).filter(|i| i.started == started) {
        Some(i) => format!(
            "\u{201c}{}\u{201d} (process {pid}, {})",
            shown_name(&i.name),
            account_name(i.uid).unwrap_or_else(|| format!("user {}", i.uid))
        ),
        None => format!("process {pid}, which has ended"),
    }
}

/// A process's name as the prompt shows it: the program chose it (Linux's
/// prctl), so what could reorder or hide text, or close the quotes early,
/// is replaced.
pub(crate) fn shown_name(name: &str) -> String {
    crate::proto::clean(name)
        .chars()
        .map(|c| if deceptive(c) || matches!(c, '\u{201c}' | '\u{201d}' | '"') { '\u{FFFD}' } else { c })
        .collect()
}

/// An account's name by its number (/etc/passwd's first).
fn account_name(uid: u32) -> Option<String> {
    let text = std::fs::read_to_string("/etc/passwd").ok()?;
    text.lines().find_map(|l| {
        let mut f = l.split(':');
        let name = f.next()?;
        (f.nth(1)?.parse::<u32>().ok()? == uid).then(|| name.to_string())
    })
}

impl Action {
    /// The words a program sent (ToVdm::Act), as an action, or why not.
    pub fn parse(words: &[String]) -> Result<Action, String> {
        let w: Vec<&str> = words.iter().map(String::as_str).collect();
        match w.as_slice() {
            ["autologin.on", user] if valid_name(user) => Ok(Action::AutologinOn(user.to_string())),
            ["autologin.off"] => Ok(Action::AutologinOff),
            ["login-screen.on"] => Ok(Action::LoginScreenOn),
            ["login-screen.off"] => Ok(Action::LoginScreenOff),
            ["login-wallpaper.set", path] if valid_path(path) => Ok(Action::LoginWallpaper(path.to_string())),
            ["login-wallpaper.default"] => Ok(Action::LoginWallpaperDefault),
            ["process.signal", pid, started, sig] => Ok(Action::ProcessSignal {
                pid: pid_arg(pid)?,
                started: started.parse().map_err(|_| "a start time".to_string())?,
                signal: Signal::from_word(sig).ok_or_else(|| format!("no such signal: {sig}"))?,
            }),
            ["process.nice", pid, started, nice] => Ok(Action::ProcessNice {
                pid: pid_arg(pid)?,
                started: started.parse().map_err(|_| "a start time".to_string())?,
                nice: nice.parse::<i32>().ok().filter(|n| (-20..=19).contains(n)).ok_or("nice is -20 to 19")?,
            }),
            ["wallpapers.install", n] => {
                let n = collection_arg(n)?;
                crate::collections::offered(n).ok_or("this release offers no such collection")?;
                Ok(Action::WallpapersInstall(n))
            }
            ["wallpapers.remove", n] => Ok(Action::WallpapersRemove(collection_arg(n)?)),
            ["login-shell.set", sh] if LOGIN_SHELLS.contains(sh) => Ok(Action::LoginShell(sh.to_string())),
            ["time-zone.set", zone] if vergence_types::zone::offered(zone) => Ok(Action::TimeZone(zone.to_string())),
            ["time-zone.set", _] => Err("this system has no such time zone".into()),
            // "de", or with a variant "de nodeadkeys".
            ["keyboard-layout.set", layout, variant @ ..] if variant.len() < 2 => {
                crate::keyboard::offered(layout, variant.first().unwrap_or(&""))
                    .map(Action::KeyboardLayout)
                    .ok_or_else(|| "no such keyboard layout is offered".into())
            }
            ["ssh-server.set", to] => crate::ssh_server::Change::from_word(to)
                .map(Action::SshServer)
                .ok_or_else(|| "the SSH server is set to on, off, keys or passwords".into()),
            ["keys.open"] => Ok(Action::KeysOpen),
            ["vpn.add", path] if valid_path(path) => Ok(Action::VpnAdd { path: path.to_string(), read: None }),
            ["vpn.remove", name] if crate::vpn::name_ok(name) => Ok(Action::VpnRemove(name.to_string())),
            [action @ (crate::disks::ERASE | crate::disks::WRITE), rest @ ..] => {
                Ok(Action::Disk { job: crate::disks::Job::parse(action, rest)?, found: None })
            }
            [crate::install::INSTALL, lines @ ..] => {
                let plan = crate::install::plan::Plan::parse(&lines.join("\n"))?;
                Ok(Action::Install { plan: Box::new(plan), found: None })
            }
            [name, ..] => Err(format!("{NO_SUCH}: {name}")),
            [] => Err("no action".into()),
        }
    }

    /// The action with the file it names read and checked, for the one that
    /// names one to be read before the prompt (a VPN's settings): `read`
    /// reads a path as the person who asks. A drive to be erased or written is looked at
    /// here as well, by vdm itself. Every other action comes back as it was. Err: the file could not be read, or is not what it should be.
    pub fn with_file(self, read: impl FnOnce(&str) -> Result<Vec<u8>, String>) -> Result<Action, String> {
        match self {
            Action::VpnAdd { path, read: None } => {
                let bytes = read(&path).map_err(|_| "the settings file could not be read".to_string())?;
                let checked = crate::vpn::read(&path, &bytes)?;
                Ok(Action::VpnAdd { path, read: Some(checked) })
            }
            Action::Disk { job, .. } => {
                let found = crate::disks::look(&crate::disks::Places::system(), &job)?;
                Ok(Action::Disk { job, found: Some(found) })
            }
            other => Ok(other),
        }
    }

    /// Why vdm will not ask the person at all, if it will not: a process
    /// that has ended or may not be touched (the same check as after the
    /// answer, so the prompt never names a process it would refuse).
    pub fn refused_now(&self) -> Option<String> {
        match self {
            Action::ProcessSignal { pid, started, .. } | Action::ProcessNice { pid, started, .. } => {
                process_refused(*pid, *started)
            }
            Action::WallpapersInstall(n) => {
                crate::collections::installed(*n).map(|_| "that collection is installed already".to_string())
            }
            Action::WallpapersRemove(n) => {
                crate::collections::installed(*n).is_none().then(|| "that collection is not installed".to_string())
            }
            Action::LoginShell(sh) => login_shell_path(sh).is_none().then(|| format!("{sh} is not installed")),
            Action::VpnAdd { read: Some(r), .. } => crate::vpn::saved()
                .contains(&r.name)
                .then(|| format!("a VPN named {} is kept here already; remove it first", r.name)),
            Action::VpnRemove(n) => {
                (!crate::vpn::saved().contains(n)).then(|| format!("no VPN named {n} is kept here"))
            }
            // The live account's password is in the note on its desktop.
            Action::SshServer(c) if *c != crate::ssh_server::Change::Off => crate::sys::live_session().then(|| {
                "SSH stays off while Vergence runs from its USB stick: the password there is known to everyone".into()
            }),
            Action::Install { .. } => (!crate::sys::live_session())
                .then(|| "Vergence can be installed only while it runs from its USB stick".to_string()),
            _ => None,
        }
    }

    /// What the prompt says is asked.
    pub fn describe(&self) -> String {
        match self {
            Action::AutologinOn(u) => {
                format!("Turn on automatic login for {u}: this machine starts into {u}'s session without a password")
            }
            Action::AutologinOff => "Turn off automatic login".into(),
            Action::LoginScreenOn => "Start this machine at the Vergence login screen".into(),
            Action::LoginScreenOff => {
                "Stop starting this machine at the Vergence login screen (log in on a text console instead)".into()
            }
            // The whole path, quoted, its middle left out past 80 characters
            // (finding 3: the file's name alone made a lookalike free).
            Action::LoginWallpaper(p) => format!(
                "Show the picture \u{201c}{}\u{201d} behind the login screen, for anyone at this machine to see",
                shortened(&crate::proto::clean(p), 80)
            ),
            Action::LoginWallpaperDefault => "Show Vergence's own picture behind the login screen".into(),
            Action::ProcessSignal { pid, started, signal } => {
                let what = process_words(*pid, *started);
                match signal {
                    Signal::Quit => format!("Quit {what}: ask it to end"),
                    Signal::ForceQuit => format!("Force quit {what}: end it at once; what it had not saved is lost"),
                    Signal::HangUp => format!("Send hang-up to {what}"),
                    Signal::Interrupt => format!("Interrupt {what}"),
                    Signal::Pause => format!("Pause {what}"),
                    Signal::Resume => format!("Resume {what}"),
                }
            }
            Action::ProcessNice { pid, started, nice } => {
                format!("Set the priority of {} to nice {nice} (-20 first, 19 last)", process_words(*pid, *started))
            }
            Action::WallpapersInstall(n) => match crate::collections::offered(*n) {
                Some(c) => format!(
                    "Install Wallpapers {n}, \u{201c}{}\u{201d}: {} pictures, a {} MB download from Vergence's package repository",
                    c.name,
                    c.pictures.len(),
                    c.megabytes
                ),
                None => format!("Install Wallpapers {n}"),
            },
            Action::WallpapersRemove(n) => match crate::collections::offered(*n) {
                Some(c) => format!("Remove Wallpapers {n}, \u{201c}{}\u{201d}, from this machine", c.name),
                None => format!("Remove Wallpapers {n} from this machine"),
            },
            Action::LoginShell(sh) => {
                format!("Make {sh} your login shell, from your next login")
            }
            Action::TimeZone(zone) => {
                format!("Set this computer's time zone to {} ({zone})", vergence_types::zone::city(zone))
            }
            Action::KeyboardLayout(k) => format!(
                "Set this computer's keyboard to {}, for everyone: here, at the login screen and on text consoles",
                k.name
            ),
            Action::SshServer(c) => c.describe().into(),
            Action::KeysOpen => "Open your saved passwords".into(),
            Action::Keys { purpose, about } => {
                // The person's own words, but a program could have put them there.
                let quoted = |t: &str, none: &str| in_quotes(&place_shown(t), none);
                let mut entry = quoted(&about.name, "an entry without a name");
                if let Some(user) = &about.user {
                    entry += &format!(" ({})", quoted(user, "without a user name"));
                }
                let what = match about.part {
                    Part::Password => "password",
                    Part::Note => "note",
                    Part::Both => "password and note",
                };
                match purpose {
                    Purpose::Show => format!("Show the {what} of {entry}"),
                    Purpose::Copy => format!("Copy the {what} of {entry}"),
                    // All of it: the person says yes to these words, and to no others.
                    Purpose::Alter => {
                        let new: Vec<String> = ["name", "address", "user name"]
                            .iter()
                            .zip(&about.new)
                            .filter_map(|(n, t)| {
                                let t = t.as_ref()?;
                                // An address by this name, however it is written.
                                let t = if *n == "address" { address_shown(t) } else { entry_shown(t) };
                                Some(format!("the {n} to {}", in_quotes(&t, "nothing")))
                            })
                            .collect();
                        format!("Change {entry}: {}. It keeps its {what}", new.join(", "))
                    }
                    Purpose::Make => {
                        "Start keeping passwords on this computer. You will get a recovery key to write down".into()
                    }
                    Purpose::StartAgain => "Start over with no saved passwords. The ones you had, which this computer \
                                            cannot open, are put away in the same folder and not deleted. You will get \
                                            a new recovery key to write down"
                        .into(),
                    Purpose::Change => "Open your saved passwords with your new login password from now on. The older \
                                        copies on this computer, which open with the old one, are deleted"
                        .into(),
                    Purpose::Recover => {
                        "Open the saved passwords from another computer. Your recovery key is asked for next".into()
                    }
                    Purpose::Back => {
                        let at = moment(about.at).unwrap_or("an unknown time".into());
                        format!("Go back to your saved passwords as they were on {at}. What you have now is kept too")
                    }
                    Purpose::Restore => {
                        let at = moment(about.at).unwrap_or("an unknown time".into());
                        format!("Restore your saved passwords from a backup, as they were on {at}")
                    }
                    Purpose::AddMissing => {
                        let at = moment(about.at).unwrap_or("an unknown time".into());
                        format!(
                            "Add to your saved passwords what is missing, from a backup of them as they were on {at}. \
                             Nothing you have now is changed"
                        )
                    }
                    // Where to is not said: that would be the window's word.
                    Purpose::Export => {
                        let all = match about.count {
                            1 => "the 1 entry".to_string(),
                            n => format!("all {n} entries"),
                        };
                        format!(
                            "Write {all} of your saved passwords, unprotected, to a file the Passwords window chose. \
                             Any program of yours can read it"
                        )
                    }
                    Purpose::NewKey => "Make a new recovery key for your saved passwords. The one you have will not \
                                        open them any more, and the older copies on this computer are deleted"
                        .into(),
                }
            }
            // What the tunnel is comes from the file as vdm read it, never
            // from the asking program; the path as the login picture's.
            Action::VpnAdd { path, read } => {
                let file = shortened(&crate::proto::clean(path), 80);
                match read {
                    Some(r) => format!(
                        "Add the VPN \u{201c}{}\u{201d} {}, from the file \u{201c}{file}\u{201d}. Anyone using this computer can then turn it on",
                        r.name, r.summary
                    ),
                    None => format!("Add a VPN from the file \u{201c}{file}\u{201d}"),
                }
            }
            Action::VpnRemove(n) => {
                format!("Remove the VPN \u{201c}{n}\u{201d} from this computer, turning it off first")
            }
            Action::Disk { job, found } => job.describe(found.as_ref()),
            // The pages say it all; this is for what has no room for them.
            Action::Install { plan, found } => {
                let disk = found.as_ref().map_or(&plan.disk, |f| &f.model);
                format!("Install Vergence on \u{201c}{}\u{201d}", shortened(&shown_name(disk), 60))
            }
        }
    }

    /// Its name in the log, with the picture's path where it has one.
    pub fn logged(&self) -> String {
        match self {
            Action::LoginWallpaper(p) => format!("{} {}", self.name(), crate::proto::clean(p)),
            Action::ProcessSignal { pid, started, signal } => {
                format!("{} {pid} {started} {}", self.name(), signal.word())
            }
            Action::ProcessNice { pid, started, nice } => format!("{} {pid} {started} {nice}", self.name()),
            Action::WallpapersInstall(n) | Action::WallpapersRemove(n) => format!("{} {n}", self.name()),
            Action::LoginShell(sh) => format!("{} {sh}", self.name()),
            Action::TimeZone(zone) => format!("{} {zone}", self.name()),
            Action::SshServer(c) => format!("{} {}", self.name(), c.word()),
            Action::KeyboardLayout(k) => format!("{} {} {}", self.name(), k.layout, k.variant).trim_end().to_string(),
            Action::VpnAdd { read: Some(r), .. } => format!("{} {}", self.name(), r.name),
            Action::VpnRemove(n) => format!("{} {n}", self.name()),
            Action::Disk { job, .. } => job.logged(),
            Action::Install { plan, .. } => {
                format!("{} {} {} {}", self.name(), plan.disk, plan.sequence, plan.bytes)
            }
            _ => self.name().to_string(),
        }
    }

    /// Its name in the log.
    pub fn name(&self) -> &'static str {
        match self {
            Action::AutologinOn(_) => "autologin.on",
            Action::AutologinOff => "autologin.off",
            Action::LoginScreenOn => "login-screen.on",
            Action::LoginScreenOff => "login-screen.off",
            Action::LoginWallpaper(_) => "login-wallpaper.set",
            Action::LoginWallpaperDefault => "login-wallpaper.default",
            Action::ProcessSignal { .. } => "process.signal",
            Action::ProcessNice { .. } => "process.nice",
            Action::WallpapersInstall(_) => "wallpapers.install",
            Action::WallpapersRemove(_) => "wallpapers.remove",
            Action::LoginShell(_) => "login-shell.set",
            Action::TimeZone(_) => "time-zone.set",
            Action::KeyboardLayout(_) => "keyboard-layout.set",
            Action::SshServer(_) => "ssh-server.set",
            Action::KeysOpen => "keys.open",
            Action::Keys { purpose, .. } => match purpose {
                Purpose::Show => "keys.show",
                Purpose::Copy => "keys.copy",
                Purpose::Make => "keys.make",
                Purpose::Change => "keys.change",
                Purpose::Alter => "keys.alter",
                Purpose::Recover => "keys.recover",
                Purpose::Back => "keys.back",
                Purpose::NewKey => "keys.new-key",
                Purpose::Restore => "keys.restore",
                Purpose::AddMissing => "keys.add-missing",
                Purpose::Export => "keys.export",
                Purpose::StartAgain => "keys.start-again",
            },
            Action::VpnAdd { .. } => "vpn.add",
            Action::VpnRemove(_) => "vpn.remove",
            Action::Disk { job, .. } => job.action(),
            Action::Install { .. } => crate::install::INSTALL,
        }
    }

    /// Set up in the prompt itself, page by page, in the check's process.
    pub fn sets_up(&self) -> bool {
        matches!(self, Action::Keys { purpose, .. } if purpose.sets_up())
    }

    /// Whether the check's own process does it with what was typed, so that it
    /// is done by the time PAM's yes is known here.
    pub fn done_in_the_check(&self) -> bool {
        matches!(self, Action::KeysOpen) || self.sets_up()
    }

    /// Whether a session from the live image does it without the prompt: the
    /// password there is the same for everyone and in the note on its desktop,
    /// so asking for it protects nothing. Only what is gone at the next start.
    pub fn free_when_live(&self) -> bool {
        matches!(self, Action::TimeZone(_) | Action::KeyboardLayout(_))
    }

    /// Whether anyone logged in at the machine may ask, not administrators
    /// alone: it changes or opens only what is the asker's own, as chsh lets
    /// anyone with their own password.
    pub fn own_account_only(&self) -> bool {
        matches!(self, Action::LoginShell(_) | Action::KeysOpen | Action::Keys { .. })
    }
}

/// A picture's path as a program may name it: absolute, at most 4096 bytes,
/// and nothing that could change how the prompt reads (it is shown there and
/// logged): no control characters, and none of the invisible or reordering
/// ones (finding 3): format characters (zero-width, bidirectional embeddings,
/// overrides and isolates, the byte order mark, interlinear marks), the line
/// and paragraph separators, private-use characters and noncharacters.
fn valid_path(p: &str) -> bool {
    p.starts_with('/') && p.len() <= 4096 && !p.chars().any(|c| c.is_control() || deceptive(c))
}

/// A time as the prompt says it, by this machine's clock: "Dec 12, 2026, 11:05 AM".
fn moment(secs: u64) -> Option<String> {
    let t = crate::sys::local_time(i64::try_from(secs).ok()?)?;
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (half, hour) = (if t.hour < 12 { "AM" } else { "PM" }, (t.hour + 11) % 12 + 1);
    Some(format!("{} {}, {}, {hour}:{:02} {half}", MONTHS.get(t.month)?, t.day, t.year, t.minute))
}

/// An entry's name, or another text of it, as the prompt shows it.
fn entry_shown(text: &str) -> String {
    shortened(&shown_name(crate::keys::cut(text, crate::keys::WANT_NAME)), 60)
}

fn in_quotes(shown: &str, none: &str) -> String {
    if shown.trim().is_empty() { none.into() } else { format!("\u{201c}{shown}\u{201d}") }
}

/// A text of an entry that may be an address and may be a name. Whoever tells
/// entries apart has to compare these: two long ones can shorten to one.
pub fn place_shown(text: &str) -> String {
    let start = text.trim_start().as_bytes();
    let web =
        ["http:", "https:"].iter().any(|s| start.get(..s.len()).is_some_and(|t| t.eq_ignore_ascii_case(s.as_bytes())));
    if web || text.contains(['/', '\\', '?', '#']) { address_shown(text) } else { entry_shown(text) }
}

/// The longest computer's name shown, with what stands before it.
pub const HOST_MOST: usize = 200;

/// An address up to the end of the computer's name.
pub fn host_of(address: &str) -> &str {
    // Browsers take any number of either slash there for two, none too, and
    // leave out spaces before it all.
    let skip = |at: usize| {
        address[at..].find(|c: char| !matches!(c, '/' | '\\') && !c.is_whitespace()).map_or(address.len(), |i| at + i)
    };
    let part = |at: usize| address[at..].find(['/', '?', '#', '\\']).map_or(address.len(), |i| at + i);
    let start = skip(0);
    // One way to reach it can stand before another.
    let (mut short, mut end) = (start, part(start));
    while let Some(i) = address[short..end].find(':') {
        let next = short + i + 1;
        short = skip(next);
        if short != next {
            end = part(short);
        }
    }
    // One address can stand inside another: whichever name ends later.
    let long = address.find("://").map_or(0, |i| i + 3);
    &address[..end.max(part(skip(long)))]
}

/// An address as the prompt shows it: where it goes to is never what is left out.
fn address_shown(address: &str) -> String {
    let host = host_of(address);
    let all = shown_name(crate::keys::cut(address, crate::keys::WANT_NAME));
    if all.chars().count() <= 60 || host.len() > HOST_MOST {
        return shortened(&all, 60);
    }
    let whole = host.len() == address.len();
    let host = shown_name(host);
    if whole {
        return host;
    }
    // The end of what came says more of the page, where there is room for that.
    let room = 60usize.saturating_sub(host.chars().count() + 2);
    let end: String = all.chars().skip(all.chars().count() - room).collect();
    format!("{host}/\u{2026}{end}")
}

/// A character that is invisible, reorders text or breaks lines in a prompt.
fn deceptive(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F
        | 0x2028..=0x202E | 0x2060..=0x206F | 0x2800 | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0
        | 0xFFF9..=0xFFFB | 0xE000..=0xF8FF | 0xFDD0..=0xFDEF | 0xE0000..=0xE0FFF | 0xF0000..)
        || (c as u32) & 0xFFFE == 0xFFFE
}

/// Text at most `max` characters, its middle replaced by "…" past that.
pub(crate) fn shortened(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let keep = (max - 1) / 2;
    let head: String = s.chars().take(keep).collect();
    let tail: String = s.chars().skip(n - keep).collect();
    format!("{head}\u{2026}{tail}")
}

/// A process number a program may name: a number above 1 (never init).
fn pid_arg(s: &str) -> Result<u32, String> {
    s.parse::<u32>().ok().filter(|p| *p > 1 && *p < i32::MAX as u32).ok_or_else(|| "a process number".to_string())
}

/// A collection's number as a program may name it: digits only, 1 to
/// collections::MAX_NUMBER (the package's name is made from it, never sent).
fn collection_arg(s: &str) -> Result<u32, String> {
    crate::collections::number_of(&format!("vergence-wallpapers-{s}")).ok_or_else(|| "a collection number".to_string())
}

/// Why vdm will not act on a process, if it will not: it has ended or is
/// another since it was chosen, or it is vdm itself or the session's
/// display server (ending either ends the session: the person logs out).
pub fn process_refused(pid: u32, started: u64) -> Option<String> {
    let Some(id) = vergence_sysinfo::procs::identity(pid) else { return Some("the process has ended".into()) };
    if id.started != started {
        return Some("the process has ended (another has its number now)".into());
    }
    if pid == std::process::id() {
        return Some("that is the login manager".into());
    }
    // vdm's own children (sessions' workers, password checks, the login
    // screen): stopping one hangs or ends a session.
    if id.ppid == std::process::id() {
        return Some("that is part of the login manager".into());
    }
    if id.kernel {
        return Some("that is part of the kernel".into());
    }
    if is_server(pid) {
        return Some("that is the display server: log out instead".into());
    }
    None
}

/// An account's name as accounts are named: letters, digits, '.', '_', '-',
/// not first; at most 64.
fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && !n.starts_with('-')
        && n.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// The program file a process runs (Linux `/proc/<pid>/exe`; FreeBSD the
/// kern.proc.pathname sysctl: CTL_KERN 1, KERN_PROC 14, KERN_PROC_PATHNAME 12).
pub fn program_path(pid: u32) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link(format!("/proc/{pid}/exe")).ok().map(|p| replaced_by_update(&p))
    }
    #[cfg(not(target_os = "linux"))]
    {
        unsafe extern "C" {
            fn sysctl(
                name: *const i32,
                namelen: u32,
                old: *mut u8,
                oldlen: *mut usize,
                new: *const u8,
                newlen: usize,
            ) -> i32;
        }
        let mib = [1i32, 14, 12, pid as i32];
        let mut buf = vec![0u8; 1024];
        let mut len = buf.len();
        // SAFETY: a mib of 4 and a buffer of len bytes, ours.
        if unsafe { sysctl(mib.as_ptr(), 4, buf.as_mut_ptr(), &mut len, std::ptr::null(), 0) } != 0 {
            return None;
        }
        buf.truncate(len);
        let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        Some(std::path::PathBuf::from(String::from_utf8_lossy(&buf[..end]).into_owned()))
    }
}

/// A running program's path as Linux gives it after its file was replaced
/// (a package update: the session's server stays the old binary until the
/// session restarts), "/usr/bin/vergence-server (deleted)", as the path it
/// was started from. Only root can replace a file in a folder root owns,
/// and installed_by_root checks the file there now.
fn replaced_by_update(p: &std::path::Path) -> std::path::PathBuf {
    let s = p.to_string_lossy();
    match s.strip_suffix(" (deleted)") {
        Some(started) => std::path::PathBuf::from(started),
        None => p.to_path_buf(),
    }
}

/// Whether a program file is one root installed: the file and its
/// directory root's, and neither writable by anyone else.
pub(crate) fn installed_by_root(path: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let ok = |p: &std::path::Path| std::fs::metadata(p).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0);
    ok(path) && path.parent().is_some_and(ok)
}

/// Who asks, as the prompt shows it, read from the kernel before anything
/// the program sends is read (elevation review, finding 2: a program's own
/// name is its to choose). One of the desktop's own programs, installed by
/// root, by its name; anything else by its file's name, said to be another
/// program. The words are what the person decides on; this is a hint.
pub fn program_shown(pid: u32) -> String {
    match program_path(pid) {
        Some(p) if installed_by_root(&p) && p.file_name().is_some_and(|n| n == "vergence-settings") => {
            "System Settings".into()
        }
        Some(p) if installed_by_root(&p) && p.file_name().is_some_and(|n| n == "vergence-hw") => {
            "System Monitor".into()
        }
        Some(p) if installed_by_root(&p) && p.file_name().is_some_and(|n| n == "vergence-disks") => "Disks".into(),
        Some(p) if installed_by_root(&p) && p.file_name().is_some_and(|n| n == PASSWORDS) => "Passwords".into(),
        Some(p) if installed_by_root(&p) && p.file_name().is_some_and(|n| n == "vergence-installer") => {
            "Install Vergence".into()
        }
        Some(p) => format!("A program ({})", crate::proto::clean(&p.display().to_string())),
        None => format!("A program (process {pid})"),
    }
}

/// The Passwords window's program.
pub const PASSWORDS: &str = "vergence-passwords";

/// Whether a process of this person's runs the installed Passwords window
/// (root's file).
pub fn is_passwords(pid: u32, uid: u32) -> bool {
    vergence_sysinfo::procs::identity(pid).is_some_and(|i| i.uid == uid)
        && program_path(pid).is_some_and(|p| installed_by_root(&p) && p.file_name().is_some_and(|n| n == PASSWORDS))
}

/// Whether a process runs the installed vergence-server (root's file).
pub fn is_server(pid: u32) -> bool {
    program_path(pid).is_some_and(|p| installed_by_root(&p) && p.file_name().is_some_and(|n| n == "vergence-server"))
}

/// A process's parent (Linux `/proc/<pid>/stat`; FreeBSD ps).
pub fn parent_of(pid: u32) -> Option<u32> {
    if cfg!(target_os = "linux") {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat[stat.rfind(')')? + 1..].split_whitespace().nth(1)?.parse().ok()
    } else {
        let o = std::process::Command::new("/bin/ps")
            .args(["-o", "ppid=", "-p", &pid.to_string()])
            .env_clear()
            .output()
            .ok()?;
        String::from_utf8_lossy(&o.stdout).trim().parse().ok()
    }
}

/// Whether `pid` is one of `ancestors` or runs below one of them (at most 64
/// steps up): a program started from the person's own session (finding 3).
pub fn descends_from(pid: u32, ancestors: &[u32]) -> bool {
    let mut p = pid;
    for _ in 0..64 {
        if ancestors.contains(&p) {
            return true;
        }
        match parent_of(p) {
            Some(q) if q > 1 && q != p => p = q,
            _ => return false,
        }
    }
    false
}

/// 128 random bits for a prompt's id (the kernel's random device).
pub fn random_id() -> u128 {
    use std::io::Read;
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        // No random device: the time's nanoseconds and the pid, not guessable at a glance.
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        return t ^ ((std::process::id() as u128) << 64);
    }
    u128::from_ne_bytes(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_newer_than_vdm_asks_for_a_restart() {
        let said = Action::parse(&w(&["disks.polish", "sdb"])).unwrap_err();
        assert!(refused(said).contains("restart the computer"));
        assert_eq!(refused("the drive is in use".into()), "the drive is in use");
        assert_eq!(refused(String::new()), "not allowed");
    }

    fn w(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn a_program_replaced_by_an_update_is_the_one_it_was() {
        use std::path::{Path, PathBuf};
        assert_eq!(
            replaced_by_update(Path::new("/usr/bin/vergence-server (deleted)")),
            PathBuf::from("/usr/bin/vergence-server")
        );
        assert_eq!(
            replaced_by_update(Path::new("/usr/bin/vergence-server")),
            PathBuf::from("/usr/bin/vergence-server")
        );
        assert!(!installed_by_root(&replaced_by_update(Path::new("/tmp/x/vergence-server (deleted)"))));
    }

    #[test]
    fn a_time_zone_from_the_system_s_list_only() {
        for bad in ["", "../../etc/passwd", "/etc/passwd", "Nowhere/City", "UTC; reboot"] {
            assert!(Action::parse(&w(&["time-zone.set", bad])).is_err(), "{bad}");
        }
        assert!(Action::parse(&w(&["time-zone.set"])).is_err());
        let a = Action::TimeZone("America/New_York".into());
        assert_eq!(a.describe(), "Set this computer's time zone to New York (America/New_York)");
        assert_eq!(a.logged(), "time-zone.set America/New_York");
        assert!(a.free_when_live() && !a.own_account_only());
        assert!(!Action::LoginScreenOn.free_when_live() && !Action::KeysOpen.free_when_live());
    }

    #[test]
    fn a_keyboard_layout_of_those_offered_only() {
        let a = Action::parse(&w(&["keyboard-layout.set", "de"])).unwrap();
        assert_eq!(a.logged(), "keyboard-layout.set de");
        assert!(a.describe().contains("keyboard to German, for everyone"));
        assert!(a.free_when_live() && !a.own_account_only());
        for bad in [["ru", ""], ["de", "x"], ["../de", ""], ["", ""]] {
            assert!(Action::parse(&w(&["keyboard-layout.set", bad[0], bad[1]])).is_err(), "{bad:?}");
        }
        assert!(Action::parse(&w(&["keyboard-layout.set"])).is_err());
        assert!(Action::parse(&w(&["keyboard-layout.set", "de", "neo", "x"])).is_err());
    }

    #[test]
    fn the_ssh_server_by_four_words_only() {
        use crate::ssh_server::Change;
        let a = Action::parse(&w(&["ssh-server.set", "on"])).unwrap();
        assert_eq!((&a, a.logged().as_str()), (&Action::SshServer(Change::On), "ssh-server.set on"));
        // The live session's password is known to everyone: never unasked there.
        assert!(!a.free_when_live() && !a.own_account_only());
        let a = Action::parse(&w(&["ssh-server.set", "passwords"])).unwrap();
        assert!(a.describe().contains("guesses an account's password"));
        for bad in ["", "yes", "state", "on;id"] {
            assert!(Action::parse(&w(&["ssh-server.set", bad])).is_err(), "{bad}");
        }
        assert!(Action::parse(&w(&["ssh-server.set"])).is_err());
    }

    #[test]
    fn a_login_shell_by_name_only() {
        assert_eq!(Action::parse(&w(&["login-shell.set", "zsh"])), Ok(Action::LoginShell("zsh".into())));
        assert_eq!(Action::parse(&w(&["login-shell.set", "bash"])), Ok(Action::LoginShell("bash".into())));
        for bad in ["/bin/sh", "fish", "", "zsh;id", "../zsh"] {
            assert!(Action::parse(&w(&["login-shell.set", bad])).is_err(), "{bad}");
        }
        assert!(Action::parse(&w(&["login-shell.set"])).is_err());
        let a = Action::LoginShell("zsh".into());
        assert!(a.own_account_only());
        assert!(!Action::LoginScreenOn.own_account_only());
        assert_eq!(a.logged(), "login-shell.set zsh");
        assert!(a.describe().contains("zsh your login shell"));
    }

    #[test]
    fn a_shell_s_path_is_the_one_etc_shells_lists() {
        let list = "# comment\n/bin/sh\n/usr/local/bin/zsh-old\n/opt/zsh x\n/bin/zsh\n/usr/bin/zsh\n/bin/bash\n";
        assert_eq!(shell_in(list, "zsh", |_| true).as_deref(), Some("/bin/zsh"));
        assert_eq!(shell_in(list, "zsh", |p| p != "/bin/zsh").as_deref(), Some("/usr/bin/zsh"), "first runnable");
        assert_eq!(shell_in(list, "bash", |_| true).as_deref(), Some("/bin/bash"));
        assert_eq!(shell_in(list, "fish", |_| true), None);
        assert_eq!(shell_in("zsh\n", "zsh", |_| true), None, "a relative line");
    }

    #[test]
    fn anyone_opens_their_own_saved_passwords() {
        let a = Action::parse(&w(&["keys.open"])).unwrap();
        assert!(a.own_account_only() && a.refused_now().is_none());
        assert_eq!((a.name(), a.logged().as_str()), ("keys.open", "keys.open"));
        assert!(Action::parse(&w(&["keys.open", "of someone else"])).is_err());
    }

    #[test]
    fn fuzz_address_shown() {
        let mut rng = vergence_fuzz::Rng::new(0x686f_7374);
        let parts =
            ["https://", "/", "\\", "?", "#", "@", ".", "a", "bank.example", "é", "語", "\u{202e}", "%2f", " ", ":"];
        for _ in 0..vergence_fuzz::iters(20_000) {
            let long = rng.below(4) == 0;
            let mut at = String::new();
            for _ in 0..rng.below(if long { 120 } else { 14 }) {
                at += parts[rng.below(parts.len())];
            }
            vergence_fuzz::trying("address-shown", at.as_bytes());
            let (host, shown) = (host_of(&at), address_shown(&at));
            assert!(at.starts_with(host) && !shown.chars().any(deceptive));
            assert!(host.len() > HOST_MOST || shown.starts_with(&shown_name(host)), "{at}: {shown}");
            // Every way to write an address that a browser opens at this one.
            let mut to = [" ", ""][rng.below(2)].to_string();
            to += ["https:", "HTTP:", "blob:https://", "view-source:https:", ""][rng.below(5)];
            (0..rng.below(5)).for_each(|_| to += ["/", "\\"][rng.below(2)]);
            let to = format!(
                "{to}{}evil.example{}{at}",
                ["", "bank.example@"][rng.below(2)],
                ["/", "\\", "?", "#"][rng.below(4)]
            );
            assert!(host_of(&to).len() > HOST_MOST || address_shown(&to).contains("evil.example"), "{to}");
        }
    }

    #[test]
    fn a_place_shows_its_computer_too() {
        let far = "bank.example.".to_string() + &"a".repeat(60) + ".evil.example";
        for at in [far.clone(), format!("//{far}")] {
            let page = format!("{at}/{}/bank.example/login", "x".repeat(60));
            assert!(place_shown(&page).starts_with(&format!("{at}/\u{2026}")), "{}", place_shown(&page));
            assert!(place_shown(&format!("{at}?{}", "x".repeat(60))).starts_with(&at));
        }
        assert_eq!(place_shown("Wi-Fi at the cabin"), "Wi-Fi at the cabin");
        assert!(place_shown(&"x".repeat(90)).chars().count() < 61);
    }

    /// Only the service asks these, and the prompt says which entry.
    #[test]
    fn a_secret_is_asked_for_by_name() {
        for name in ["keys.show", "keys.copy", "keys.make", "keys.change", "keys.alter"] {
            assert!(Action::parse(&w(&[name])).is_err() && Action::parse(&w(&[name, "x"])).is_err());
        }
        let about = |name: &str| About { name: name.into(), ..About::default() };
        let keys = |purpose, name: &str| Action::Keys { purpose, about: about(name) };
        let a = keys(Purpose::Copy, "Example Shop");
        assert_eq!(a.describe(), "Copy the password of \u{201c}Example Shop\u{201d}");
        assert!(a.own_account_only() && a.refused_now().is_none());
        assert_eq!((a.name(), a.logged().as_str()), ("keys.copy", "keys.copy"), "the name is not logged");
        let odd = keys(Purpose::Show, "a\u{201d} \u{202e}b\n").describe();
        assert_eq!(odd, "Show the password of \u{201c}a\u{fffd} \u{fffd}b \u{201d}");
        let both = About { part: Part::Both, user: Some("me".into()), ..about("a") };
        let says = |purpose, about: &About| Action::Keys { purpose, about: about.clone() }.describe();
        assert_eq!(says(Purpose::Show, &both), "Show the password and note of \u{201c}a\u{201d} (\u{201c}me\u{201d})");
        let new = About { user: None, new: [Some("b".into()), None, Some(" ".into())], ..both };
        assert_eq!(
            says(Purpose::Alter, &new),
            "Change \u{201c}a\u{201d}: the name to \u{201c}b\u{201d}, the user name to nothing. It keeps its password and note"
        );
        // Where it goes to is said whole, however long the rest is.
        let host = format!("https://{}example.org", "a.".repeat(60));
        let long = format!("{host}/{}?id=7", "x".repeat(400));
        let said = says(Purpose::Alter, &About { name: "a".into(), new: [None, Some(long), None], ..About::default() });
        assert!(said.contains(&format!("\u{201c}{host}/\u{2026}")) && said.len() < crate::proto::MAX_TEXT, "{said}");
        assert_eq!(address_shown("https://example.org/a"), "https://example.org/a");
        let page = address_shown(&format!("https://example.org/{}/sign-in", "x".repeat(80)));
        assert!(page.starts_with("https://example.org/\u{2026}x") && page.ends_with("/sign-in"), "{page}");
        assert_eq!(address_shown(&host), host);
        // Whether it says how it is reached or not, and with slashes to spare.
        let far = "bank.example.".to_string() + &"a".repeat(60) + ".evil.example";
        let deep = format!("{far}/{}/bank.example/login", "x".repeat(60));
        let said = says(Purpose::Alter, &About { name: "a".into(), new: [None, Some(deep), None], ..About::default() });
        assert!(said.contains(&format!("\u{201c}{far}/\u{2026}")), "{said}");
        for before in [
            "https:///",
            "https://\\",
            "https:////\\/",
            "https:/",
            "https:\\\\",
            "HTTPS:",
            " https:/",
            " //",
            "view-source:https:/",
        ] {
            let to = format!("{before}evil.example");
            let at = format!("{to}/{}/bank.example/login", "x".repeat(80));
            assert_eq!(host_of(&at), to);
            assert!(address_shown(&at).starts_with(&format!("{to}/\u{2026}")));
        }
        assert_eq!((host_of("https://"), host_of("//evil.example/a")), ("https://", "//evil.example"));
        assert_eq!(host_of("https://bank.example@other.example?x/y"), "https://bank.example@other.example");
        assert!(keys(Purpose::Show, " ").describe().ends_with("an entry without a name"));
        assert!(keys(Purpose::Show, &"x".repeat(256)).describe().chars().count() < 90);
        let back = |at| says(Purpose::Back, &About { at, ..About::default() });
        // Whatever zone this runs in.
        assert!(back(1_797_076_800).contains(" on Dec 1") && back(1_797_076_800).contains(", 2026, "));
        assert!(back(u64::MAX).contains("an unknown time"));
        let export = |count| says(Purpose::Export, &About { count, ..About::default() });
        assert!(export(212).starts_with("Write all 212 entries of your saved passwords, unprotected, to a file"));
        assert!(export(1).starts_with("Write the 1 entry of"));
        assert!(!is_passwords(std::process::id(), crate::sys::euid()));
    }

    #[test]
    fn the_login_screen_s_picture() {
        assert_eq!(
            Action::parse(&w(&["login-wallpaper.set", "/home/me/Pictures/a b.jpg"])),
            Ok(Action::LoginWallpaper("/home/me/Pictures/a b.jpg".into()))
        );
        assert_eq!(Action::parse(&w(&["login-wallpaper.default"])), Ok(Action::LoginWallpaperDefault));
        assert!(Action::parse(&w(&["login-wallpaper.set", "Pictures/a.jpg"])).is_err(), "relative");
        assert!(Action::parse(&w(&["login-wallpaper.set", "/tmp/a\nb.jpg"])).is_err(), "a control character");
        assert!(Action::parse(&w(&["login-wallpaper.set"])).is_err(), "no path");
        let long = format!("/{}", "a".repeat(5000));
        assert!(Action::parse(&w(&["login-wallpaper.set", &long])).is_err(), "too long");
        let d = Action::LoginWallpaper("/home/me/Pictures/dusk.svg".into()).describe();
        assert!(d.contains("/home/me/Pictures/dusk.svg") && d.contains("anyone"), "the whole path: {d}");
        for bad in [
            "/tmp/dusk.svg\u{2028}turns on autologin",
            "/tmp/\u{202e}gvs.ksud",
            "/tmp/a\u{200b}b.svg",
            "/tmp/\u{feff}a.png",
        ] {
            assert!(Action::parse(&w(&["login-wallpaper.set", bad])).is_err(), "{bad:?}");
        }
        let long = format!("/home/me/{}/dusk.svg", "x".repeat(200));
        let d = Action::LoginWallpaper(long.clone()).describe();
        assert!(d.contains('\u{2026}') && d.contains("dusk.svg") && d.contains("/home/me/"), "{d}");
        assert_eq!(Action::LoginWallpaper("/a b.png".into()).logged(), "login-wallpaper.set /a b.png");
    }

    #[test]
    fn actions_and_their_checks() {
        assert_eq!(Action::parse(&w(&["autologin.on", "alice"])), Ok(Action::AutologinOn("alice".into())));
        assert_eq!(Action::parse(&w(&["login-screen.off"])), Ok(Action::LoginScreenOff));
        assert!(Action::parse(&w(&["autologin.on"])).is_err(), "whose");
        assert!(Action::parse(&w(&["autologin.on", "-x"])).is_err());
        assert!(Action::parse(&w(&["autologin.off", "extra"])).is_err());
        assert!(Action::parse(&w(&["rm", "-rf"])).is_err());
        assert_eq!(
            Action::parse(&w(&["process.signal", "4242", "1764600000", "force-quit"])),
            Ok(Action::ProcessSignal { pid: 4242, started: 1_764_600_000, signal: Signal::ForceQuit })
        );
        assert_eq!(
            Action::parse(&w(&["process.nice", "4242", "1764600000", "-5"])),
            Ok(Action::ProcessNice { pid: 4242, started: 1_764_600_000, nice: -5 })
        );
        assert!(Action::parse(&w(&["process.signal", "1", "0", "force-quit"])).is_err(), "never init");
        assert!(Action::parse(&w(&["process.signal", "0", "0", "quit"])).is_err());
        assert!(Action::parse(&w(&["process.signal", "-1", "0", "quit"])).is_err(), "never every process");
        assert!(Action::parse(&w(&["process.signal", "42", "0", "segv"])).is_err());
        assert!(Action::parse(&w(&["process.signal", "42", "x", "quit"])).is_err());
        assert!(Action::parse(&w(&["process.nice", "42", "0", "-21"])).is_err());
        assert!(Action::parse(&w(&["process.nice", "42", "0", "20"])).is_err());
        assert_eq!(Action::parse(&w(&["wallpapers.install", "1"])), Ok(Action::WallpapersInstall(1)));
        assert_eq!(Action::parse(&w(&["wallpapers.remove", "7"])), Ok(Action::WallpapersRemove(7)));
        // Only a collection this release offers is installed; nothing but a
        // number names one.
        assert!(Action::parse(&w(&["wallpapers.install", "99"])).is_err());
        for bad in ["", "01", "1 x", "-1", "vergence", "1;rm", "1000"] {
            assert!(Action::parse(&w(&["wallpapers.remove", bad])).is_err(), "{bad:?}");
        }
        assert!(Action::WallpapersInstall(1).describe().contains("Focal Point"));
        for s in Signal::ALL {
            assert_eq!(Signal::from_word(s.word()), Some(s));
        }
        // A process that is not there is refused, and so is vdm's own.
        assert!(process_refused(u32::MAX - 1, 0).is_some());
        let me = vergence_sysinfo::procs::identity(std::process::id()).unwrap();
        assert!(process_refused(std::process::id(), me.started).is_some());
        assert!(process_refused(std::process::id(), me.started + 1).is_some(), "another start");
        assert!(Action::ProcessNice { pid: u32::MAX - 1, started: 0, nice: 0 }.describe().contains("has ended"));
        assert!(Action::ProcessNice { pid: u32::MAX - 1, started: 0, nice: 0 }.refused_now().is_some());
        assert!(Action::AutologinOff.refused_now().is_none());
        // A child of "vdm" (here, this test) is part of it.
        let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        let c = vergence_sysinfo::procs::identity(child.id()).unwrap();
        assert!(process_refused(child.id(), c.started).is_some_and(|w| w.contains("login manager")));
        let _ = child.kill();
        let _ = child.wait();
        // A VPN: the file is read and checked before anything is asked.
        let add = Action::parse(&w(&["vpn.add", "/home/a/Lab WG.conf"])).unwrap();
        assert_eq!(add, Action::VpnAdd { path: "/home/a/Lab WG.conf".into(), read: None });
        assert!(Action::parse(&w(&["vpn.add", "Lab.conf"])).is_err(), "not a whole path");
        assert!(Action::parse(&w(&["vpn.add"])).is_err());
        assert_eq!(Action::parse(&w(&["vpn.remove", "Lab-WG"])), Ok(Action::VpnRemove("Lab-WG".into())));
        for bad in ["", "../x", "a b", "-x", "a/b"] {
            assert!(Action::parse(&w(&["vpn.remove", bad])).is_err(), "{bad:?}");
        }
        let key = "YAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=";
        let good = format!(
            "[Interface]\nPrivateKey = {key}\nAddress = 10.45.0.2/24\n[Peer]\nPublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nAllowedIPs = 0.0.0.0/0\nEndpoint = vpn.example.net:51820\n"
        );
        let read = add.clone().with_file(|p| {
            assert_eq!(p, "/home/a/Lab WG.conf");
            Ok(good.clone().into_bytes())
        });
        let read = read.unwrap();
        let said = read.describe();
        assert!(said.contains("\u{201c}Lab-WG\u{201d}") && said.contains("to vpn.example.net:51820"), "{said}");
        assert!(said.contains("all of this computer's network traffic"), "{said}");
        assert!(!said.contains(key) && !read.logged().contains(key) && !format!("{read:?}").contains(key));
        assert_eq!(read.logged(), "vpn.add Lab-WG");
        // Not readable; not a tunnel's settings; a command inside: refused before any prompt.
        assert!(add.clone().with_file(|_| Err("no".into())).unwrap_err().contains("could not be read"));
        assert!(add.clone().with_file(|_| Ok(b"hello".to_vec())).is_err());
        let hooked = format!("{good}PostUp = sh -c reboot\n").into_bytes();
        assert!(add.clone().with_file(|_| Ok(hooked)).unwrap_err().contains("command"));
        // Any other action is as it was, and no file is read for it.
        assert_eq!(Action::AutologinOff.with_file(|_| panic!("read")), Ok(Action::AutologinOff));
        assert!(Action::VpnRemove("No-Such-VPN-Here".into()).refused_now().is_some());
        // A name cannot reorder the prompt or close its quotes.
        assert_eq!(shown_name("a\u{202e}b\u{201d} (process 1"), "a\u{FFFD}b\u{FFFD} (process 1");
        assert!(Action::parse(&[]).is_err());
        // A drive: read from its words, and not there, so no prompt.
        let erase = Action::parse(&w(&["disks.erase", "sdzzzz", "7", "32010928128", "exfat", "BACKUP"])).unwrap();
        assert_eq!(erase.logged(), "disks.erase sdzzzz 7 32010928128 exfat");
        assert!(!erase.own_account_only());
        assert!(erase.with_file(|_| panic!("read")).is_err());
        assert!(Action::parse(&w(&["disks.erase", "/dev/sda", "7", "32010928128", "exfat", ""])).is_err());
        assert!(Action::parse(&w(&["disks.erase"])).is_err());
    }

    #[test]
    fn an_install_by_its_plan() {
        let lines = [
            "system.install",
            "disk=vdb",
            "sequence=9",
            "bytes=25769803776",
            "encrypt=yes",
            "recovery=yes",
            "user=ada",
            "name=Ada Lovelace",
            "shell=zsh",
            "computer=engine",
            "zone=America/Chicago",
            "keyboard=us dvorak",
            "networks=no",
            "windows-menu=no",
            "windows-first=no",
        ];
        let mut b = Vec::new();
        crate::proto::send_to_vdm(&mut b, &crate::proto::ToVdm::Act(w(&lines))).unwrap();
        let Ok(crate::proto::ToVdm::Act(got)) = crate::proto::read_to_vdm(&mut &b[..]) else { panic!("not through") };
        let a = Action::parse(&got).unwrap();
        assert_eq!(a.logged(), "system.install vdb 9 25769803776");
        assert!(a.describe().contains("vdb"));
        // Asked for even where a live session does other things unasked, and
        // an administrator's to ask.
        assert!(!a.free_when_live() && !a.own_account_only() && !a.sets_up());
        // This is no live session.
        assert!(a.refused_now().is_some());
        for (at, bad) in [(1, "disk=/dev/vdb"), (6, "user=root"), (7, "password=x"), (11, "networks=no\nx=y")] {
            let mut lines = lines;
            lines[at] = bad;
            assert!(Action::parse(&w(&lines)).is_err(), "{bad}");
        }
        assert!(Action::parse(&w(&lines[..11])).is_err(), "one is missing");
    }
}

/// What [`request`] says when the person said no.
pub const DECLINED: &str = "declined at the prompt";

/// A program's side (Settings): ask vdm for an action and wait for the
/// person's answer at the prompt (up to about two minutes: run it in a
/// thread). What vdm said it did, or why not.
pub fn request(words: &[&str]) -> Result<String, String> {
    // The prompt waits 120 s, and a check after it may take as long again. An
    // erase answers when it is done: hours, on a large and slow drive.
    let most = if words.first() == Some(&crate::disks::ERASE) { 6 * 60 * 60 } else { 260 };
    converse(words, most, |_, _| Err("vdm answered out of turn".into()))
}

/// Ends the writing of an image, until its last step.
pub struct Cancel(UnixStream);

impl Cancel {
    pub fn now(&self) {
        let _ = (&self.0).write_all(&crate::proto::CANCEL);
    }
}

/// As [`request`], to have `image` written to a drive: `started` at the yes,
/// then `on` with how far it is, in bytes of the image.
pub fn write_image(
    ask: &crate::disks::WriteImage,
    image: &std::fs::File,
    started: impl FnOnce(Cancel),
    mut on: impl FnMut(crate::disks::Step, u64),
) -> Result<String, String> {
    use crate::proto::FromVdm;
    let words = ask.words();
    let mut all = vec![crate::disks::WRITE];
    all.extend(words.iter().map(String::as_str));
    let mut started = Some(started);
    converse(&all, 260, |s, said| match said {
        FromVdm::HandOver => {
            let started = started.take().ok_or("vdm asked for the image twice")?;
            let failed = |e: std::io::Error| format!("the image could not be handed over: {e}");
            // Longer than a drive that stopped answering is waited for.
            let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(420)));
            vergence_protocol::sock::send_all(s, &[crate::disks::run::HERE], &[image.as_raw_fd()]).map_err(failed)?;
            started(Cancel(s.try_clone().map_err(failed)?));
            Ok(())
        }
        FromVdm::Progress { step, done } => {
            on(step, done);
            Ok(())
        }
        _ => Err("vdm answered out of turn".into()),
    })
}

/// As [`request`], to have Vergence installed: `on` with each step, how
/// much of it is done (of a hundred), and its words. None is heard before the person's yes.
pub fn install(plan: &crate::install::plan::Plan, mut on: impl FnMut(u8, u8, u8, String)) -> Result<String, String> {
    use crate::proto::FromVdm;
    let lines = plan.lines();
    let mut all = vec![crate::install::INSTALL];
    all.extend(lines.iter().map(String::as_str));
    // The longest silence is the copying, from a slow stick to a slow disk.
    converse(&all, 6 * 60 * 60, |_, said| match said {
        FromVdm::At { step, of, part, words } => {
            on(step, of, part, words);
            Ok(())
        }
        _ => Err("vdm answered out of turn".into()),
    })
}

/// Asks, and hears how it ended; what vdm says before that goes to `between`.
/// Why vdm would not, as a program tells it. An action it does not know is one
/// newer than it: an update brings a new vdm, and the old one runs until the
/// computer is started again.
fn refused(said: String) -> String {
    if said.is_empty() {
        "not allowed".into()
    } else if said.starts_with(NO_SUCH) {
        "Vergence was updated: restart the computer to finish the update, then try again".into()
    } else {
        said
    }
}

/// How vdm says that it does not know an action, before its name.
const NO_SUCH: &str = "no such action";

fn converse(
    words: &[&str],
    most: u64,
    mut between: impl FnMut(&UnixStream, crate::proto::FromVdm) -> Result<(), String>,
) -> Result<String, String> {
    use crate::proto::{self, FromVdm, Service, ToVdm};
    let mut s = UnixStream::connect(crate::paths::ELEVATE_SOCKET).map_err(|_| "vdm is not running here".to_string())?;
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(most)));
    proto::send_to_vdm(&mut s, &ToVdm::Hello { version: proto::VERSION, service: Service::Elevate })
        .map_err(|e| e.to_string())?;
    proto::send_to_vdm(&mut s, &ToVdm::Act(words.iter().map(|w| w.to_string()).collect()))
        .map_err(|e| e.to_string())?;
    let mut said = String::new();
    loop {
        match proto::read_from_vdm(&mut s) {
            Ok(FromVdm::Info(t) | FromVdm::Error(t)) => said = t,
            Ok(FromVdm::Done { ok: true, .. }) => return Ok(said),
            Ok(FromVdm::Done { ok: false, .. }) => {
                return Err(refused(said));
            }
            Ok(other) => between(&s, other)?,
            Err(e) => return Err(format!("vdm: {e}")),
        }
    }
}
