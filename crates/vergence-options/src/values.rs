//! Values of each argument kind: what may follow an option whose argument is
//! a file, a process, a host and so on, for a reader to offer as it's typed.
//!
//! The same kinds name the things the shared action menus act on, so this is
//! also the list of "things of a kind" those menus start from.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use crate::Kind;

/// The most values offered at once.
const MAX: usize = 200;

/// One value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    /// The text it makes, as typed (unquoted).
    pub text: String,
    /// What it is, if more than its text (a process's name, a host's address).
    pub about: String,
    /// A folder: more follows it (the path goes on), so no space after it.
    pub more: bool,
}

/// The values of a kind that start with what's typed. `folder` is where
/// relative paths are (the shell's folder).
pub fn values(kind: Kind, typed: &str, folder: Option<&Path>) -> Vec<Value> {
    let mut v = match kind {
        Kind::File => paths(typed, folder, false),
        Kind::Dir => paths(typed, folder, true),
        Kind::Pid => processes(typed),
        Kind::User => users(typed),
        Kind::Host => hosts(typed),
        Kind::Signal => signals(typed),
        Kind::Package => packages(typed),
        Kind::Number | Kind::Other => Vec::new(),
    };
    v.truncate(MAX);
    v
}

/// Files and folders: the typed path's folder listed, names that start with
/// the rest. Hidden ones only when a dot is typed.
fn paths(typed: &str, folder: Option<&Path>, dirs_only: bool) -> Vec<Value> {
    let (dir_part, name_part) = match typed.rfind('/') {
        Some(i) => (&typed[..=i], &typed[i + 1..]),
        None => ("", typed),
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir: PathBuf = if let Some(rest) = dir_part.strip_prefix("~/") {
        match &home {
            Some(h) => h.join(rest),
            None => return Vec::new(),
        }
    } else if dir_part.starts_with('/') {
        PathBuf::from(dir_part)
    } else {
        match folder {
            Some(f) => f.join(dir_part),
            None => return Vec::new(),
        }
    };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<Value> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            if !name.starts_with(name_part) || (name.starts_with('.') && !name_part.starts_with('.')) {
                return None;
            }
            // A link to a folder is a folder here.
            let is_dir = std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir());
            if dirs_only && !is_dir {
                return None;
            }
            Some(Value {
                text: format!("{dir_part}{name}{}", if is_dir { "/" } else { "" }),
                about: String::new(),
                more: is_dir,
            })
        })
        .collect();
    out.sort_by_key(|v| v.text.to_lowercase());
    out
}

/// Running processes by number, with their names; a name typed finds them too.
fn processes(typed: &str) -> Vec<Value> {
    let mut out = Vec::new();
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = std::fs::read_dir("/proc") else { return out };
        for e in entries.flatten() {
            let Some(pid) =
                e.file_name().to_str().filter(|n| n.bytes().all(|b| b.is_ascii_digit())).map(str::to_string)
            else {
                continue;
            };
            let name = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default().trim().to_string();
            if pid.starts_with(typed) || (!typed.is_empty() && name.starts_with(typed)) {
                out.push(Value { text: pid, about: name, more: false });
            }
        }
        // The newest first: the one just started is the likeliest.
        out.sort_by_key(|v| std::cmp::Reverse(v.text.parse::<u64>().unwrap_or(0)));
    }
    let _ = typed;
    out
}

/// People's accounts (and root): those with a login shell.
fn users(typed: &str) -> Vec<Value> {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let (name, uid, shell) = (f.first()?, f.get(2)?.parse::<u32>().ok()?, f.get(6)?);
            let person = uid == 0 || (1000..60000).contains(&uid);
            (person && !shell.ends_with("nologin") && !shell.ends_with("false") && name.starts_with(typed))
                .then(|| Value { text: name.to_string(), about: String::new(), more: false })
        })
        .collect()
}

/// Hosts from ~/.ssh/config (no patterns) and ~/.ssh/known_hosts (unhashed).
fn hosts(typed: &str) -> Vec<Value> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let mut names: Vec<String> = Vec::new();
    let config = std::fs::read_to_string(home.join(".ssh/config")).unwrap_or_default();
    for line in config.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Host ").or_else(|| line.strip_prefix("host ")) else { continue };
        names.extend(rest.split_whitespace().filter(|h| !h.contains(['*', '?', '!'])).map(str::to_string));
    }
    let known = std::fs::read_to_string(home.join(".ssh/known_hosts")).unwrap_or_default();
    for line in known.lines() {
        let Some(first) = line.split_whitespace().next() else { continue };
        if first.starts_with('|') || first.starts_with('@') || first.starts_with('#') {
            continue;
        }
        for h in first.split(',') {
            // [host]:port is the host on another port: the host is what's typed.
            let h = h.trim_start_matches('[').split(']').next().unwrap_or(h);
            names.push(h.to_string());
        }
    }
    let mut seen = std::collections::HashSet::new();
    names
        .into_iter()
        .filter(|n| n.starts_with(typed) && seen.insert(n.clone()))
        .map(|text| Value { text, about: String::new(), more: false })
        .collect()
}

/// Signal names, the common ones first.
fn signals(typed: &str) -> Vec<Value> {
    const SIGNALS: &[(&str, &str)] = &[
        ("TERM", "ask it to end"),
        ("KILL", "end it at once"),
        ("HUP", "hang up: many daemons read their settings again"),
        ("INT", "interrupt, as Ctrl+C"),
        ("QUIT", "quit, with a core dump"),
        ("STOP", "pause it"),
        ("CONT", "let a paused one go on"),
        ("USR1", "the program's own"),
        ("USR2", "the program's own"),
        ("TSTP", "pause from the terminal, as Ctrl+Z"),
        ("WINCH", "the window's size changed"),
        ("ALRM", "alarm"),
        ("PIPE", "broken pipe"),
        ("CHLD", "a child ended"),
    ];
    let t = typed.trim_start_matches("SIG").to_ascii_uppercase();
    SIGNALS
        .iter()
        .filter(|(n, _)| n.starts_with(&t) && typed.chars().all(|c| !c.is_ascii_lowercase()))
        .map(|(n, about)| Value { text: n.to_string(), about: about.to_string(), more: false })
        .collect()
}

/// The package list as read, and the database's time then.
type Kept = (Option<SystemTime>, Vec<(String, String)>);

/// Installed packages, read once and again only after the package database
/// changes (Void: `xbps-query -l`).
fn packages(typed: &str) -> Vec<Value> {
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    #[cfg(target_os = "linux")]
    {
        let stamp = std::fs::metadata("/var/db/xbps").and_then(|m| m.modified()).ok();
        let Ok(mut kept) = KEPT.lock() else { return Vec::new() };
        if kept.as_ref().is_none_or(|(s, _)| *s != stamp) {
            let out = std::process::Command::new("xbps-query")
                .arg("-l")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output();
            let list: Vec<(String, String)> = out
                .map(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .filter_map(|l| {
                            // "ii zsh-5.9_6    Z shell": the name is the pkgver without its version.
                            let mut w = l.split_whitespace();
                            let pkgver = w.nth(1)?;
                            let name = pkgver.rsplit_once('-').map(|(n, _)| n)?.to_string();
                            Some((name, w.collect::<Vec<_>>().join(" ")))
                        })
                        .collect()
                })
                .unwrap_or_default();
            *kept = Some((stamp, list));
        }
        return kept
            .as_ref()
            .map(|(_, list)| {
                list.iter()
                    .filter(|(n, _)| n.starts_with(typed))
                    .map(|(n, about)| Value { text: n.clone(), about: about.clone(), more: false })
                    .collect()
            })
            .unwrap_or_default();
    }
    #[allow(unreachable_code)]
    {
        let _ = (typed, &KEPT);
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_in_the_shells_folder() {
        let root = std::env::temp_dir().join(format!("vergence-options-values-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        std::fs::write(root.join("src/main.rs"), "").unwrap();
        std::fs::write(root.join(".hidden"), "").unwrap();
        let texts =
            |kind, typed: &str| values(kind, typed, Some(&root)).into_iter().map(|v| v.text).collect::<Vec<_>>();
        assert_eq!(texts(Kind::File, ""), ["Cargo.toml", "src/"]);
        assert_eq!(texts(Kind::File, "."), [".hidden"]);
        assert_eq!(texts(Kind::File, "src/"), ["src/deep/", "src/main.rs"]);
        assert_eq!(texts(Kind::Dir, "src/"), ["src/deep/"]);
        assert_eq!(texts(Kind::File, "C"), ["Cargo.toml"]);
        let abs = format!("{}/s", root.display());
        assert_eq!(values(Kind::Dir, &abs, None)[0].text, format!("{}/src/", root.display()));
        assert!(values(Kind::File, "src/", None).is_empty(), "no folder known: nothing relative");
        assert!(values(Kind::Dir, "src/", Some(&root))[0].more);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn signals_by_name() {
        let texts = |t: &str| signals(t).into_iter().map(|v| v.text).collect::<Vec<_>>();
        assert_eq!(texts("T"), ["TERM", "TSTP"]);
        assert_eq!(texts("SIGK"), ["KILL"]);
        assert!(texts("t").is_empty(), "signal names are capitals");
        assert_eq!(texts("").len(), 14);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_is_among_them() {
        let me = std::process::id().to_string();
        assert!(values(Kind::Pid, &me, None).iter().any(|v| v.text == me));
    }
}
