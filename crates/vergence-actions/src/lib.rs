//! What can be done to a thing, the same wherever it shows up: a process in
//! System Monitor's list or as a number in a terminal's output, a file or
//! folder named there, an address. Each kind has its actions once: the
//! menu's lines, their words and order, which ones end something and ask
//! first, and the doing of the ones that need no window (signals and
//! priority, through the elevation prompt for a process that is not the
//! person's own).
//!
//! What needs a window stays with the program that shows the menu (asking,
//! copying, opening another program): it gets the same lines and words
//! from here, and each line's [`Act`] to carry out.

use std::path::{Path, PathBuf};

pub use vergence_dm::elevate::Signal;
use vergence_options::Kind;

/// A thing with actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Thing {
    /// A process by its pid and its start (seconds since 1970), so a pid
    /// reused since the thing was found is never the one acted on.
    Process { pid: u32, started: u64 },
    /// A file or folder that is there.
    Path(PathBuf),
    /// An address (http, https, ftp, mailto).
    Url(String),
}

impl Thing {
    /// Its kind, in the words the commands' arguments use.
    pub fn kind(&self) -> Kind {
        match self {
            Thing::Process { .. } => Kind::Pid,
            Thing::Path(p) if p.is_dir() => Kind::Dir,
            Thing::Path(_) => Kind::File,
            Thing::Url(_) => Kind::Other,
        }
    }

    /// The line that names it at the head of its actions ("Process 4312,
    /// firefox"), where the menu is not on the thing's own row.
    pub fn title(&self) -> String {
        match self {
            Thing::Process { pid, started } => match Proc::read(*pid).filter(|p| p.started == *started) {
                Some(p) => format!("Process {pid}, {}", p.name),
                None => format!("Process {pid}"),
            },
            Thing::Path(p) => {
                let name = p.file_name().map_or_else(|| p.to_string_lossy(), |n| n.to_string_lossy());
                format!("{} {name}", if p.is_dir() { "Folder" } else { "File" })
            }
            Thing::Url(u) => format!("Address {u}"),
        }
    }
}

/// What a process's menu needs to know of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub started: u64,
    pub name: String,
    pub uid: u32,
    /// Its nice value, where it could be read.
    pub nice: Option<i32>,
    /// Paused (SIGSTOP): the menu offers Resume.
    pub stopped: bool,
    /// A kernel thread: looked at and copied, nothing more.
    pub kernel: bool,
}

impl Proc {
    /// The process `pid` as it is now, for a program with no process list
    /// of its own.
    pub fn read(pid: u32) -> Option<Proc> {
        let i = vergence_sysinfo::procs::identity(pid)?;
        let (nice, stopped) = nice_and_stopped(pid);
        Some(Proc { pid, started: i.started, name: i.name, uid: i.uid, nice, stopped, kernel: i.kernel })
    }

    pub fn thing(&self) -> Thing {
        Thing::Process { pid: self.pid, started: self.started }
    }
}

#[cfg(target_os = "linux")]
fn nice_and_stopped(pid: u32) -> (Option<i32>, bool) {
    match std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .as_deref()
        .and_then(vergence_sysinfo::procs::parse_pid_stat)
    {
        Some(s) => (Some(s.nice), matches!(s.state, 'T' | 't')),
        None => (None, false),
    }
}

/// Elsewhere one process's state has no cheap reading: the menu offers Pause
/// and marks no priority.
#[cfg(not(target_os = "linux"))]
fn nice_and_stopped(_pid: u32) -> (Option<i32>, bool) {
    (None, false)
}

/// A change to a process: what [`change`] carries out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Signal(Signal),
    Nice(i32),
}

impl Change {
    /// Asked about first (it ends the process, or may).
    pub fn ends(self) -> bool {
        matches!(self, Change::Signal(Signal::Quit | Signal::ForceQuit | Signal::HangUp | Signal::Interrupt))
    }

    /// The question before it, of the process by name (and by number where
    /// the question is not beside the process's own row).
    pub fn question(self, name: &str, pid: Option<u32>) -> String {
        let who = match pid {
            Some(pid) => format!("\u{201c}{name}\u{201d} (process {pid})"),
            None => format!("\u{201c}{name}\u{201d}"),
        };
        match self {
            Change::Signal(Signal::ForceQuit) => format!("Force quit {who}? What it has not saved is lost."),
            Change::Signal(s) => format!("{} {who}?", s.label()),
            Change::Nice(n) => format!("Set the priority of {who} to {n}?"),
        }
    }

    /// The word on the question's button that says yes.
    pub fn yes_word(self) -> &'static str {
        match self {
            Change::Signal(s) => s.label(),
            Change::Nice(_) => "Set",
        }
    }
}

/// One thing a menu's line does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Change(Change),
    /// A process: its details where the menu is (System Monitor).
    Details,
    /// A process: System Monitor opened on it.
    Monitor,
    /// A process: its program's file shown in FileView.
    ShowProgram,
    /// A process: watched in htop, in a terminal.
    Htop,
    CopyPid,
    CopyName,
    CopyCommand,
    /// A file with its default application, a folder in FileView.
    Open,
    /// A file shown in its folder.
    ShowInFiles,
    CopyPath,
    /// A folder: a new terminal tab there.
    NewTabHere,
    /// A folder: the shell at the prompt taken there.
    CdHere,
    OpenUrl,
    CopyAddress,
}

/// The nice values the priority menu offers.
pub const NICES: [i32; 7] = [-20, -10, -5, 0, 5, 10, 19];

pub fn nice_words(n: i32) -> String {
    match n {
        -20 => "-20 (first)".into(),
        0 => "0 (normal)".into(),
        19 => "19 (last)".into(),
        n => n.to_string(),
    }
}

const PLAIN: [Act; 13] = [
    Act::Details,
    Act::Monitor,
    Act::ShowProgram,
    Act::Htop,
    Act::CopyPid,
    Act::CopyName,
    Act::CopyCommand,
    Act::Open,
    Act::ShowInFiles,
    Act::CopyPath,
    Act::NewTabHere,
    Act::CdHere,
    Act::OpenUrl,
];

/// The ids span: a program adds its own base to [`Act::id`] and keeps this
/// many ids free above it.
pub const IDS: u32 = 80;

impl Act {
    /// A number for the line, below [`IDS`]: what a menu sends back when
    /// the line is chosen.
    pub fn id(self) -> u32 {
        match self {
            Act::Change(Change::Signal(s)) => Signal::ALL.iter().position(|x| *x == s).unwrap_or(0) as u32,
            Act::Change(Change::Nice(n)) => 40 + (n.clamp(-20, 19) + 20) as u32,
            Act::CopyAddress => 10 + PLAIN.len() as u32,
            a => 10 + PLAIN.iter().position(|x| *x == a).unwrap_or(0) as u32,
        }
    }

    pub fn from_id(id: u32) -> Option<Act> {
        match id {
            0..=9 => Signal::ALL.get(id as usize).map(|s| Act::Change(Change::Signal(*s))),
            40..=79 => Some(Act::Change(Change::Nice(id as i32 - 60))),
            n if n == 10 + PLAIN.len() as u32 => Some(Act::CopyAddress),
            n => PLAIN.get(n.checked_sub(10)? as usize).copied(),
        }
    }
}

/// A line of a thing's menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Item {
        act: Act,
        label: String,
        /// The keys that do the same, where there are some.
        keys: &'static str,
        /// A setting that is on or off (the priority it has).
        checked: Option<bool>,
    },
    Separator,
    /// A submenu; its lines hold none of their own.
    Sub {
        label: &'static str,
        lines: Vec<Line>,
    },
}

/// The lines as a window's right-click menu takes them, each line's id its
/// act's above `base`.
pub fn menu_lines(lines: Vec<Line>, base: u32) -> Vec<vergence_protocol::window::MenuLine> {
    use vergence_protocol::window::MenuLine as L;
    lines
        .into_iter()
        .map(|l| match l {
            Line::Item { act, label, keys, checked } => {
                let item = L::item(base + act.id(), &label, keys);
                match checked {
                    Some(on) => item.checked(on),
                    None => item,
                }
            }
            Line::Separator => L::Separator,
            Line::Sub { label, lines } => L::Sub { label: label.into(), lines: menu_lines(lines, base) },
        })
        .collect()
}

fn item(act: Act, label: &str) -> Line {
    Line::Item { act, label: label.into(), keys: "", checked: None }
}

/// Where a menu is shown: what it can do there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Place {
    /// System Monitor itself: Show Details, in place of opening it.
    pub monitor: bool,
    /// Watch in htop is offered (it is installed, and wanted here).
    pub htop: bool,
    /// A terminal at a shell's prompt: a folder can be gone to.
    pub at_prompt: bool,
    /// A terminal: a folder can have a tab opened in it.
    pub tabs: bool,
}

/// A process's menu: the signals, the priority, where to see more of it,
/// and what to copy. A kernel thread can only be looked at and copied.
pub fn process_lines(p: &Proc, place: Place) -> Vec<Line> {
    let sig = |s: Signal| Act::Change(Change::Signal(s));
    let mut v = Vec::new();
    if !p.kernel {
        v.push(item(sig(Signal::Quit), "Quit"));
        v.push(item(sig(Signal::ForceQuit), "Force Quit\u{2026}"));
        v.push(if p.stopped { item(sig(Signal::Resume), "Resume") } else { item(sig(Signal::Pause), "Pause") });
        v.push(Line::Sub {
            label: "Send Signal",
            lines: vec![item(sig(Signal::HangUp), "Hang Up"), item(sig(Signal::Interrupt), "Interrupt")],
        });
        v.push(Line::Sub {
            label: "Priority",
            lines: NICES
                .iter()
                .map(|n| Line::Item {
                    act: Act::Change(Change::Nice(*n)),
                    label: nice_words(*n),
                    keys: "",
                    checked: Some(p.nice == Some(*n)),
                })
                .collect(),
        });
        v.push(Line::Separator);
    }
    v.push(if place.monitor {
        Line::Item { act: Act::Details, label: "Show Details".into(), keys: "Ctrl+I", checked: None }
    } else {
        item(Act::Monitor, "Show in System Monitor")
    });
    if !p.kernel && program_path(p.pid).is_some() {
        v.push(item(Act::ShowProgram, "Show Program in FileView"));
    }
    if place.htop && !p.kernel {
        v.push(item(Act::Htop, "Watch in htop"));
    }
    v.push(Line::Separator);
    let mut copy = vec![item(Act::CopyPid, "Process ID"), item(Act::CopyName, "Name")];
    if !p.kernel {
        copy.push(item(Act::CopyCommand, "Command Line"));
    }
    v.push(Line::Sub { label: "Copy", lines: copy });
    v
}

/// A file's or a folder's menu.
pub fn path_lines(path: &Path, place: Place) -> Vec<Line> {
    if path.is_dir() {
        let mut v = vec![item(Act::Open, "Open in FileView")];
        if place.tabs {
            v.push(item(Act::NewTabHere, "New Tab Here"));
        }
        if place.at_prompt {
            v.push(item(Act::CdHere, "cd Here"));
        }
        v.push(item(Act::CopyPath, "Copy Path"));
        v
    } else {
        vec![item(Act::Open, "Open"), item(Act::ShowInFiles, "Show in FileView"), item(Act::CopyPath, "Copy Path")]
    }
}

/// An address's menu.
pub fn url_lines() -> Vec<Line> {
    vec![item(Act::OpenUrl, "Open"), item(Act::CopyAddress, "Copy Address")]
}

/// How a change went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Done, in words ("Sent Quit to firefox.").
    Done(String),
    /// Not done, and why.
    Failed(String),
    /// Not the person's to do: the words for the elevation prompt
    /// ([`elevated`], which waits for the answer: run it in a thread).
    Ask(Vec<String>),
}

/// Makes a change to a process: the person's own by this program (checked
/// to be the same process still), anyone else's, or a priority above the
/// one it has (only root may), left for the elevation prompt.
pub fn change(p: &Proc, c: Change, my_uid: u32) -> Outcome {
    let raises = matches!(c, Change::Nice(n) if p.nice.is_none_or(|now| n < now));
    if p.uid == my_uid && !raises {
        match vergence_sysinfo::procs::identity(p.pid) {
            Some(i) if i.started == p.started => {}
            _ => return Outcome::Failed("That process has ended.".into()),
        }
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        // SAFETY: integers only; the pid is the chosen process's, checked
        // just now to be the same one (PRIO_PROCESS is 0 on both systems).
        let r = match c {
            Change::Signal(s) => unsafe { kill(p.pid as i32, s.number()) },
            Change::Nice(n) => unsafe { setpriority(0, p.pid, n) },
        };
        let err = std::io::Error::last_os_error();
        if r == 0 {
            return Outcome::Done(match c {
                Change::Signal(s) => format!("Sent {} to {}.", s.label(), p.name),
                Change::Nice(n) => format!("{} now has priority {n}.", p.name),
            });
        }
        // Not allowed after all (a process that changed its user; a priority
        // that turned out to be above the one it has now): ask.
        let refused = match c {
            Change::Signal(_) => err.raw_os_error() == Some(1),
            Change::Nice(_) => matches!(err.raw_os_error(), Some(1 | 13)),
        };
        if !refused {
            return Outcome::Failed(format!("Could not: {err}."));
        }
    }
    Outcome::Ask(match c {
        Change::Signal(s) => vec!["process.signal".into(), p.pid.to_string(), p.started.to_string(), s.word().into()],
        Change::Nice(n) => vec!["process.nice".into(), p.pid.to_string(), p.started.to_string(), n.to_string()],
    })
}

/// Asks at the elevation prompt for what [`change`] left to it, and waits
/// for the person's answer (up to about two minutes: run it in a thread).
/// What came of it, in words.
pub fn elevated(words: &[String]) -> String {
    let w: Vec<&str> = words.iter().map(String::as_str).collect();
    match vergence_dm::elevate::request(&w) {
        Ok(s) if s.is_empty() => "Done.".to_string(),
        Ok(s) => format!("Done: {s}."),
        Err(e) => format!("Not done: {e}."),
    }
}

/// The user this program runs as: whose processes it may change itself.
pub fn my_uid() -> u32 {
    vergence_sysinfo::euid_of(std::process::id()).unwrap_or(u32::MAX)
}

/// A process's program file, where it can be read and is still there.
pub fn program_path(pid: u32) -> Option<PathBuf> {
    vergence_dm::elevate::program_path(pid)
}

/// A process's command line, for copying.
pub fn command_line(pid: u32) -> String {
    vergence_sysinfo::procs::details(pid).args.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(kernel: bool, stopped: bool) -> Proc {
        Proc { pid: 4312, started: 7, name: "firefox".into(), uid: 1000, nice: Some(5), stopped, kernel }
    }

    fn labels(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Line::Item { label, .. } => label.clone(),
                Line::Separator => "-".into(),
                Line::Sub { label, lines } => format!("{label} > {}", labels(lines).join(", ")),
            })
            .collect()
    }

    fn acts(lines: &[Line], out: &mut Vec<Act>) {
        for l in lines {
            match l {
                Line::Item { act, .. } => out.push(*act),
                Line::Sub { lines, .. } => acts(lines, out),
                Line::Separator => {}
            }
        }
    }

    #[test]
    fn a_process_menu_in_system_monitor_and_in_a_terminal() {
        // Its own pid has a program file, so Show Program in FileView is there.
        let me = Proc { pid: std::process::id(), ..proc(false, false) };
        let monitor = process_lines(&me, Place { monitor: true, htop: true, ..Place::default() });
        assert_eq!(
            labels(&monitor),
            [
                "Quit",
                "Force Quit\u{2026}",
                "Pause",
                "Send Signal > Hang Up, Interrupt",
                "Priority > -20 (first), -10, -5, 0 (normal), 5, 10, 19 (last)",
                "-",
                "Show Details",
                "Show Program in FileView",
                "Watch in htop",
                "-",
                "Copy > Process ID, Name, Command Line",
            ]
        );
        // The priority it has is the one marked.
        let Line::Sub { lines, .. } = &monitor[4] else { panic!() };
        let marked: Vec<&str> = lines
            .iter()
            .filter_map(|l| match l {
                Line::Item { label, checked: Some(true), .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(marked, ["5"]);
        let term = labels(&process_lines(&me, Place::default()));
        assert_eq!(term[6], "Show in System Monitor");
        assert!(!term.contains(&"Watch in htop".to_string()));
        // Paused: Resume. A kernel thread: looked at and copied only.
        assert_eq!(labels(&process_lines(&proc(false, true), Place::default()))[2], "Resume");
        assert_eq!(
            labels(&process_lines(&proc(true, false), Place { monitor: true, htop: true, ..Place::default() })),
            ["Show Details", "-", "Copy > Process ID, Name"]
        );
    }

    #[test]
    fn files_folders_and_addresses() {
        let dir = std::env::temp_dir();
        let all = Place { at_prompt: true, tabs: true, ..Place::default() };
        assert_eq!(labels(&path_lines(&dir, all)), ["Open in FileView", "New Tab Here", "cd Here", "Copy Path"]);
        // Not at a prompt: nothing is typed into a running program.
        assert_eq!(
            labels(&path_lines(&dir, Place { tabs: true, ..Place::default() })),
            ["Open in FileView", "New Tab Here", "Copy Path"]
        );
        let file = std::env::current_exe().unwrap();
        assert_eq!(labels(&path_lines(&file, all)), ["Open", "Show in FileView", "Copy Path"]);
        assert_eq!(labels(&url_lines()), ["Open", "Copy Address"]);
        assert_eq!(Thing::Path(dir.clone()).kind(), Kind::Dir);
        assert_eq!(Thing::Path(file.clone()).kind(), Kind::File);
        assert!(Thing::Path(file).title().starts_with("File "));
        assert!(Thing::Path(dir).title().starts_with("Folder "));
        assert_eq!(Thing::Url("https://example.org/".into()).title(), "Address https://example.org/");
    }

    #[test]
    fn every_line_has_an_id_of_its_own_that_comes_back() {
        let mut all = Vec::new();
        let me = Proc { pid: std::process::id(), ..proc(false, false) };
        acts(&process_lines(&me, Place { monitor: true, htop: true, ..Place::default() }), &mut all);
        acts(&process_lines(&proc(false, true), Place::default()), &mut all);
        acts(&path_lines(&std::env::temp_dir(), Place { at_prompt: true, tabs: true, ..Place::default() }), &mut all);
        acts(&path_lines(&std::env::current_exe().unwrap(), Place::default()), &mut all);
        acts(&url_lines(), &mut all);
        all.push(Act::Change(Change::Nice(7)));
        let mut seen = std::collections::HashMap::new();
        for a in all {
            let id = a.id();
            assert!(id < IDS, "{a:?} has id {id}");
            assert_eq!(Act::from_id(id), Some(a), "id {id}");
            assert!(seen.insert(id, a).is_none_or(|was| was == a), "{a:?} shares id {id}");
        }
        assert_eq!(Act::from_id(9), None);
        assert_eq!(Act::from_id(39), None);
    }

    #[test]
    fn what_asks_first_and_what_it_says() {
        let s = |s| Change::Signal(s);
        assert!(s(Signal::Quit).ends() && s(Signal::ForceQuit).ends() && s(Signal::HangUp).ends());
        assert!(!s(Signal::Pause).ends() && !s(Signal::Resume).ends() && !Change::Nice(5).ends());
        assert_eq!(
            s(Signal::ForceQuit).question("firefox", None),
            "Force quit \u{201c}firefox\u{201d}? What it has not saved is lost."
        );
        assert_eq!(s(Signal::Quit).question("firefox", Some(4312)), "Quit \u{201c}firefox\u{201d} (process 4312)?");
        assert_eq!((s(Signal::ForceQuit).yes_word(), Change::Nice(1).yes_word()), ("Force Quit", "Set"));
    }

    /// A test's own child, ended with the test however it goes (a stopped
    /// one left behind would hold the test run's output open).
    struct Ended(std::process::Child);
    impl Drop for Ended {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn a_change_to_a_process() {
        use std::process::{Command, Stdio};
        // A process of our own: paused, going again, then ended.
        let child = Command::new("sleep").arg("300").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let mut child = Ended(child);
        let pid = child.0.id();
        let me = vergence_sysinfo::euid_of(std::process::id()).unwrap();
        let p = Proc::read(pid).unwrap();
        assert_eq!((p.uid, p.kernel, p.stopped), (me, false, false));
        assert_eq!(p.thing(), Thing::Process { pid, started: p.started });
        assert_eq!(change(&p, Change::Signal(Signal::Pause), me), Outcome::Done(format!("Sent Pause to {}.", p.name)));
        // (The kernel stops it a moment after the signal is sent.)
        let stopped = (0..100).any(|_| {
            let s = Proc::read(pid).unwrap().stopped;
            if !s {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            s
        });
        assert!(stopped);
        // A process that is not the one chosen (its start differs): refused.
        let other = Proc { started: p.started + 1, ..p.clone() };
        assert_eq!(change(&other, Change::Signal(Signal::Quit), me), Outcome::Failed("That process has ended.".into()));
        // Another user's, or a priority above its own: for the prompt, in vdm's words.
        let theirs = Proc { uid: me.wrapping_add(1), ..p.clone() };
        assert_eq!(
            change(&theirs, Change::Signal(Signal::ForceQuit), me),
            Outcome::Ask(vec!["process.signal".into(), p.pid.to_string(), p.started.to_string(), "force-quit".into()])
        );
        let Outcome::Ask(w) = change(&Proc { nice: Some(0), ..p.clone() }, Change::Nice(-5), me) else { panic!() };
        assert_eq!((w[0].as_str(), w[3].as_str()), ("process.nice", "-5"));
        // The last priority is anyone's to give their own process.
        assert_eq!(change(&p, Change::Nice(19), me), Outcome::Done(format!("{} now has priority 19.", p.name)));
        assert_eq!(Proc::read(pid).unwrap().nice, Some(19));
        // Quit waits in a paused process until it goes again.
        assert!(matches!(change(&p, Change::Signal(Signal::Quit), me), Outcome::Done(_)));
        assert!(matches!(change(&p, Change::Signal(Signal::Resume), me), Outcome::Done(_)));
        assert!(!child.0.wait().unwrap().success());
    }
}
