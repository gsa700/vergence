// One terminal program for all its windows (bar milestone 1, step 6;
// "Windows that stay where they were").
//
// - **One process.** In a Vergence session the first `vergence-term` listens
//   on a socket of its own (owner-only, in the runtime directory); starting
//   it again asks that one for a new window and exits. Joining a tab to
//   another window, tearing one off, moving a section into its own window:
//   all inside the one process. Not for a terminal started to be measured
//   (--tabs, --panes, VTERM_FRAMES), which wants a process of its own.
//   Windows are kept and restored on the native road only: by their
//   tokens, which another desktop does not give.
// - **What it keeps.** Each window's persistence token (the server's, so
//   window memory puts the window back where it was) and its tabs' working
//   directories, in ~/.local/state/vergence/terminal-windows (0600), written
//   whenever they change, so that a logout, which ends the program from
//   outside, finds it current. A window the user closes leaves it. At the
//   next start the terminal opens them again, each with its token and tabs.
// - **No titles, no scrollback, no commands** are kept: only where the
//   windows were (the server's) and where their shells stood.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::{Arc, Mutex},
};

use crate::panes::Node;

/// What one window keeps: its token, its tabs' working directories in
/// order, and the keeper's shell for each tab that has one (by the tab's
/// place): after a restart a tab attaches to it again.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowState {
    pub token: String,
    pub tabs: Vec<String>,
    pub keeps: Vec<(usize, u64)>,
    /// The columns and rows of each such tab's terminal, by its place: it
    /// attaches at the size its output was drawn for. At any other, the
    /// lines a wide program drew are broken up in the scrollback for good.
    pub sizes: Vec<(usize, (u16, u16))>,
    /// The tabs of split panes: each pane is one of `tabs` above, and these
    /// say which of them, in a row, share a tab. Read without them (an older
    /// Terminal, a broken line) each pane is a tab, and no shell is lost.
    pub splits: Vec<Split>,
}

/// A tab of split panes: its first pane's place among the window's, how its
/// room is divided (its panes numbered from 0), and which has the keys.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub first: usize,
    pub active: usize,
    pub tree: Node,
}

impl WindowState {
    /// The keeper's shell kept for tab `i`.
    pub fn keep_of(&self, i: usize) -> Option<u64> {
        self.keeps.iter().find(|(t, _)| *t == i).map(|(_, id)| *id)
    }

    /// The size of tab `i`'s terminal, if it was kept.
    pub fn size_of(&self, i: usize) -> Option<(u16, u16)> {
        self.sizes.iter().find(|(t, _)| *t == i).map(|(_, size)| *size)
    }
}

/// The most windows and tabs (each pane counted) a state file is read with (a bad file opens no
/// more than this), and the longest directory kept.
const MAX_WINDOWS: usize = 64;
const MAX_TABS: usize = 256;
const MAX_PATH: usize = 4096;

pub fn state_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("vergence/terminal-windows"))
}

/// The windows a state file keeps: "`window <token>`" lines, each followed by
/// "`tab <directory>`" lines, each of those followed by a "`keep <id>`" line
/// and a "`size <columns> <rows>`" line if the keeper holds its shell;
/// "`split <active> <tree>`" ([`Node::words`]) makes one tab of the last ones;
/// anything else is passed over (a broken file opens no more than it can
/// make sense of).
pub fn parse(text: &str) -> Vec<WindowState> {
    let mut windows: Vec<WindowState> = Vec::new();
    for line in text.lines() {
        if let Some(token) = line.strip_prefix("window ") {
            if windows.len() >= MAX_WINDOWS {
                break;
            }
            let token = token.trim();
            if !token.is_empty() && token.len() <= 64 {
                windows.push(WindowState { token: token.to_string(), ..Default::default() });
            }
        } else if let Some(dir) = line.strip_prefix("tab ")
            && let Some(w) = windows.last_mut()
            && w.tabs.len() < MAX_TABS
            && dir.len() <= MAX_PATH
        {
            w.tabs.push(dir.to_string());
        } else if let Some(id) = line.strip_prefix("keep ").and_then(|v| v.trim().parse::<u64>().ok())
            && let Some(w) = windows.last_mut()
            && let Some(at) = w.tabs.len().checked_sub(1)
            && w.keep_of(at).is_none()
        {
            w.keeps.push((at, id));
        } else if let Some((cols, rows)) = line.strip_prefix("size ").and_then(|v| v.trim().split_once(' '))
            && let (Ok(cols), Ok(rows)) = (cols.parse::<u16>(), rows.parse::<u16>())
            && (2..=2000).contains(&cols)
            && (1..=1000).contains(&rows)
            && let Some(w) = windows.last_mut()
            && let Some(at) = w.tabs.len().checked_sub(1)
            && w.size_of(at).is_none()
        {
            w.sizes.push((at, (cols, rows)));
        } else if let Some((active, tree)) = line.strip_prefix("split ").and_then(|v| v.trim().split_once(' '))
            && let (Ok(active), Some(tree)) = (active.parse::<usize>(), Node::from_words(tree, MAX_TABS))
            && let Some(w) = windows.last_mut()
        {
            let panes = tree.leaves().len();
            let free = w.splits.last().map_or(0, |s| s.first + s.tree.leaves().len());
            if let Some(first) = w.tabs.len().checked_sub(panes)
                && first >= free
                && panes > 1
                && active < panes
            {
                w.splits.push(Split { first, active, tree });
            }
        }
    }
    windows
}

pub fn render(windows: &[WindowState]) -> String {
    let mut out = String::from(
        "# vergence-term's windows: each one's persistence token (the server remembers\n# where it was by it), its tabs' working directories, and the keeper's shell for\n# each with its size; split: the last ones share a tab. No titles or text.\n",
    );
    for w in windows {
        out += &format!("window {}\n", w.token);
        for (i, dir) in w.tabs.iter().enumerate().filter(|(_, d)| !d.contains('\n')) {
            out += &format!("tab {dir}\n");
            if let Some(id) = w.keep_of(i) {
                out += &format!("keep {id}\n");
            }
            if let Some((cols, rows)) = w.size_of(i) {
                out += &format!("size {cols} {rows}\n");
            }
            if let Some(s) = w.splits.iter().find(|s| s.first + s.tree.leaves().len() == i + 1) {
                out += &format!("split {} {}\n", s.active, s.tree.words());
            }
        }
    }
    out
}

pub fn load() -> Vec<WindowState> {
    state_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

/// Written whole, owner-only, by rename, so a logout midway leaves the old one.
pub fn save(windows: &[WindowState]) {
    let Some(p) = state_path() else { return };
    let res = vergence_widgets::session::write_private(&p, &render(windows));
    if let Err(e) = res {
        eprintln!("vergence-term: {}: {e}", p.display());
    }
}

/// The program's windows, kept in step with the state file. Each window has
/// a key of its own here (the order it opened in this run).
#[derive(Default)]
pub struct Program {
    pub windows: Vec<(u64, WindowState)>,
    next_key: u64,
    written: Vec<WindowState>,
    /// Windows to open again at start, after the first.
    pub restore: Vec<WindowState>,
}

impl Program {
    pub fn add(&mut self) -> u64 {
        self.next_key += 1;
        self.windows.push((self.next_key, WindowState::default()));
        self.next_key
    }

    /// A window's token and tabs now; written if anything changed. A window
    /// with no token yet is not written (it has no place to come back to).
    pub fn update(&mut self, key: u64, state: WindowState) {
        if let Some(w) = self.windows.iter_mut().find(|(k, _)| *k == key) {
            w.1 = state;
        }
        self.write();
    }

    /// The session is ending: of the window's shells, only those `stays`
    /// says outlive it are attached to next time; the other tabs come back
    /// in their folders with new shells.
    pub fn forget_shells(&mut self, key: u64, stays: impl Fn(u64) -> bool) {
        if let Some(w) = self.windows.iter_mut().find(|(k, _)| *k == key) {
            w.1.keeps.retain(|(_, id)| stays(*id));
            let keeps = &w.1.keeps;
            w.1.sizes.retain(|(at, _)| keeps.iter().any(|(t, _)| t == at));
        }
        self.write();
    }

    /// The user closed the window: it is not opened again.
    pub fn remove(&mut self, key: u64) {
        self.windows.retain(|(k, _)| *k != key);
        self.write();
    }

    fn write(&mut self) {
        let now: Vec<WindowState> =
            self.windows.iter().map(|(_, w)| w.clone()).filter(|w| !w.token.is_empty()).collect();
        if now != self.written {
            // Tests keep to themselves: no file of the user's is written.
            #[cfg(not(test))]
            save(&now);
            self.written = now;
        }
    }
}

/// The program's socket: where a second start finds the first.
fn socket_path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)?;
    Some(dir.join("vergence-term.sock"))
}

/// A request from a second start: open a window here, running this (empty: the shell).
#[derive(Debug, Clone, PartialEq)]
pub struct OpenRequest {
    pub cwd: String,
    pub run: Vec<String>,
}

fn encode(r: &OpenRequest) -> String {
    let mut fields = vec!["open".to_string(), r.cwd.clone()];
    fields.extend(r.run.iter().cloned());
    fields.iter().map(|f| f.replace(['\t', '\n'], " ")).collect::<Vec<_>>().join("\t") + "\n"
}

fn decode(line: &str) -> Option<OpenRequest> {
    let mut f = line.trim_end_matches('\n').split('\t');
    if f.next()? != "open" {
        return None;
    }
    let cwd = f.next().unwrap_or("").chars().take(MAX_PATH).collect();
    let run: Vec<String> = f.take(256).map(str::to_string).collect();
    Some(OpenRequest { cwd, run })
}

/// Ask a running terminal to open a window: true if one said yes.
pub fn hand_over(r: &OpenRequest) -> bool {
    let Some(path) = socket_path() else { return false };
    let Ok(mut s) = UnixStream::connect(&path) else { return false };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    if s.write_all(encode(r).as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Become the program others hand over to: requests go to `inbox`, and
/// `wake` is called for each. False if the socket could not be made.
pub fn listen(inbox: Arc<Mutex<Vec<OpenRequest>>>, wake: impl Fn() + Send + 'static) -> bool {
    let Some(path) = socket_path() else { return false };
    // A socket nobody answers on is left from a terminal that went away.
    if UnixStream::connect(&path).is_err() {
        let _ = std::fs::remove_file(&path);
    }
    let Ok(listener) = UnixListener::bind(&path) else { return false };
    // Only its owner may ask it anything (the runtime directory is the owner's too).
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    std::thread::Builder::new()
        .name("handover".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                if reader.read_line(&mut line).is_ok()
                    && line.len() <= 64 * 1024
                    && let Some(r) = decode(&line)
                {
                    inbox.lock().unwrap_or_else(|e| e.into_inner()).push(r);
                    let _ = (&stream).write_all(b"ok\n");
                    wake();
                }
            }
        })
        .is_ok()
}

/// This machine's name, as a shell's OSC 7 writes it (`file://<host>/path`).
pub fn hostname() -> String {
    unsafe extern "C" {
        fn gethostname(name: *mut std::ffi::c_char, len: usize) -> std::ffi::c_int;
    }
    let mut buf = [0u8; 256];
    // SAFETY: a buffer of the length given; the name ends at its first NUL.
    if unsafe { gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return String::new();
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// A folder a shell named in OSC 7, if it is on this machine: no host,
/// `localhost`, or this machine's name (its short form too). A shell over ssh
/// names the other machine's folders, which mean nothing here.
pub fn local_folder(host: &str, path: &str, me: &str) -> Option<String> {
    let short = |h: &str| h.split('.').next().unwrap_or(h).to_ascii_lowercase();
    let here = host.is_empty() || host.eq_ignore_ascii_case("localhost") || short(host) == short(me);
    (here && path.starts_with('/')).then(|| path.to_string())
}

/// The working directory of process `pid` (a tab's shell), if it can be read.
pub fn cwd_of(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link(format!("/proc/{pid}/cwd")).ok().map(|p| p.to_string_lossy().into_owned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        // FreeBSD: procstat's file list, whose "cwd" line names it.
        let out = std::process::Command::new("procstat").args(["-h", "-f", &pid.to_string()]).output().ok()?;
        String::from_utf8_lossy(&out.stdout).lines().find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.get(2) == Some(&"cwd")).then(|| f.last().map(|p| p.to_string())).flatten()
        })
    }
}

/// The command name of process `pid` ("ssh", "make"), if it can be read:
/// Linux's `/proc/<pid>/comm`; elsewhere (FreeBSD) `ps -o comm=`.
pub fn name_of(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    #[cfg(not(target_os = "linux"))]
    let name = {
        let out = std::process::Command::new("ps")
            .args(["-o", "comm=", "-p", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let name = name.trim();
    (!name.is_empty()).then(|| name.chars().take(40).collect())
}

#[cfg(target_os = "linux")]
use vergence_sysinfo::euid_of;

/// Whether any process of process group `group` runs as the superuser (a
/// script's group holds the sudo it runs, though the script leads it):
/// Linux's `/proc/<pid>/stat` for each process's group; elsewhere (FreeBSD)
/// one `ps` listing of every process's group and effective user.
pub fn group_has_root(group: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(dir) = std::fs::read_dir("/proc") else { return false };
        dir.flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()).any(|pid| {
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { return false };
            // After the name in parentheses: state, parent, group, ...
            let pgrp = stat.rfind(')').and_then(|i| stat[i + 1..].split_whitespace().nth(2)?.parse::<u32>().ok());
            pgrp == Some(group) && euid_of(pid) == Some(0)
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let Ok(out) = std::process::Command::new("ps")
            .args(["-ax", "-o", "pgid=", "-o", "uid="])
            .stderr(std::process::Stdio::null())
            .output()
        else {
            return false;
        };
        String::from_utf8_lossy(&out.stdout).lines().any(|l| {
            let mut f = l.split_whitespace();
            f.next().and_then(|g| g.parse::<u32>().ok()) == Some(group) && f.next() == Some("0")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process's name, read on each platform; a process that does not exist has none.
    #[test]
    fn the_name_of_a_process_is_read() {
        assert!(name_of(std::process::id()).is_some_and(|n| !n.is_empty()));
        assert_eq!(name_of(999_999_999), None);
    }

    /// This test's own process group has a superuser in it only if the
    /// tests run as root.
    #[test]
    fn a_process_group_is_searched_for_the_superuser() {
        unsafe extern "C" {
            fn geteuid() -> u32;
            fn getpgrp() -> i32;
        }
        let (me, group) = unsafe { (geteuid(), getpgrp() as u32) };
        assert_eq!(group_has_root(group), me == 0);
        assert!(!group_has_root(999_999_999));
    }

    #[test]
    fn the_state_file_round_trips_and_a_bad_one_opens_nothing() {
        let w = vec![
            WindowState {
                token: "a".repeat(32),
                tabs: vec!["/home/d".into(), "/tmp".into()],
                keeps: vec![(1, 42)],
                sizes: vec![(1, (149, 41))],
                ..Default::default()
            },
            WindowState { token: "b".repeat(32), tabs: vec![], ..Default::default() },
        ];
        assert_eq!(parse(&render(&w)), w);
        assert_eq!(
            parse("window aa\nkeep 3\ntab /x\nkeep 4\nkeep 5\n")[0].keeps,
            [(0, 4)],
            "a keep before any tab, or a second one: skipped"
        );
        assert_eq!(
            parse("window aa\nsize 90 30\ntab /x\nkeep 4\nsize 0 9\nsize 9\nsize 99999 9\nsize 149 41\nsize 80 24\n")
                [0]
            .sizes,
            [(0, (149, 41))],
            "a size before any tab, no size at all, or a second one: skipped"
        );
        assert!(parse("not this format\n[[[").is_empty());
        assert!(parse("tab /x\nwindow \n").is_empty(), "a tab with no window, a window with no token: skipped");
        let many: String = (0..100).map(|i| format!("window t{i}\n")).collect();
        assert_eq!(parse(&many).len(), MAX_WINDOWS);
        assert_eq!(parse("window aa\ntab /with spaces/ok\n")[0].tabs, ["/with spaces/ok"]);
    }

    #[test]
    fn a_split_tab_round_trips_and_a_broken_one_is_plain_tabs() {
        let tree = Node::from_words("side 0.3 . stack 0.625 . .", 9).unwrap();
        let dirs = |n: usize| (0..n).map(|i| format!("/{i}")).collect::<Vec<_>>();
        let w = WindowState {
            token: "t".into(),
            tabs: dirs(6),
            keeps: (0..6).map(|i| (i, i as u64 + 10)).collect(),
            splits: vec![
                Split { first: 1, active: 2, tree },
                Split { first: 4, active: 0, tree: Node::from_words("stack 0.5 . .", 9).unwrap() },
            ],
            ..Default::default()
        };
        assert_eq!(parse(&render(std::slice::from_ref(&w))), [w]);
        for bad in [
            "split 0 side 0.5 . . .",          // more than a tree
            "split 0 side 0.5 .",              // less than one
            "split 2 side 0.5 . .",            // no such pane
            "split 0 .",                       // not split
            "split 0 side nan . .",            // no share
            "split 0 side 0.5 . up 1 . .",     // no such way
            "split 0 side 0.5 . side 0.5 . .", // more panes than there are
            "split",
        ] {
            let got = parse(&format!("window aa\ntab /x\nkeep 1\ntab /y\nkeep 2\n{bad}\n"));
            assert_eq!((got[0].tabs.len(), got[0].keeps.len(), got[0].splits.len()), (2, 2, 0), "{bad}");
        }
        let twice = parse("window aa\ntab /x\ntab /y\nsplit 0 side 0.5 . .\nsplit 0 side 0.5 . .\n");
        assert_eq!(twice[0].splits.len(), 1, "a pane is in one tab");
        assert!(Node::from_words(&"side 0.5 ".repeat(100_000), 256).is_none(), "no deeper than there are panes");
    }

    #[test]
    fn program_writes_only_windows_with_tokens_and_only_on_change() {
        let mut p = Program::default();
        let a = p.add();
        let b = p.add();
        p.update(a, WindowState { token: String::new(), tabs: vec!["/".into()], ..Default::default() });
        assert!(p.written.is_empty(), "no token, nothing to write");
        p.update(b, WindowState { token: "t".repeat(32), tabs: vec!["/tmp".into()], ..Default::default() });
        assert_eq!(p.written.len(), 1);
        p.remove(b);
        assert!(p.written.is_empty());
    }

    /// OSC 7's folder is used only when the shell is on this machine.
    #[test]
    fn at_a_logout_only_shells_that_outlive_it_are_kept() {
        let mut p = Program::default();
        let a = p.add();
        let tabs = vec!["/home/d".to_string(), "/tmp".to_string(), "/srv".to_string()];
        p.update(
            a,
            WindowState {
                token: "t".repeat(32),
                tabs: tabs.clone(),
                keeps: vec![(0, 7), (2, 9)],
                sizes: vec![(0, (80, 24)), (2, (149, 41))],
                ..Default::default()
            },
        );
        p.forget_shells(a, |id| id == 9);
        assert_eq!(
            p.written,
            vec![WindowState {
                token: "t".repeat(32),
                tabs: tabs.clone(),
                keeps: vec![(2, 9)],
                sizes: vec![(2, (149, 41))],
                ..Default::default()
            }]
        );
        p.forget_shells(a, |_| false);
        assert_eq!(p.written, vec![WindowState { token: "t".repeat(32), tabs, ..Default::default() }]);
    }

    #[test]
    fn local_folders_only() {
        assert_eq!(local_folder("", "/tmp", "laptop").as_deref(), Some("/tmp"));
        assert_eq!(local_folder("localhost", "/tmp", "laptop").as_deref(), Some("/tmp"));
        assert_eq!(local_folder("Laptop.home.arpa", "/a b", "laptop").as_deref(), Some("/a b"));
        assert_eq!(local_folder("desk", "/tmp", "laptop"), None);
        assert_eq!(local_folder("", "relative", "laptop"), None);
        assert!(!hostname().is_empty());
    }

    #[test]
    fn a_handover_request_survives_the_line() {
        let r = OpenRequest { cwd: "/home/d/src".into(), run: vec!["htop".into(), "-d".into(), "5".into()] };
        assert_eq!(decode(&encode(&r)), Some(r));
        assert_eq!(decode("close\t/x\n"), None);
        let tabbed = OpenRequest { cwd: "/a\tb".into(), run: vec![] };
        assert_eq!(decode(&encode(&tabbed)).unwrap().cwd, "/a b");
    }
}
