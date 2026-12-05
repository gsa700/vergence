//! Options from a program's `--help`, and running it only where that's safe.
//!
//! Running `--help` runs the program. Nearly every program prints its help
//! and exits, but a script that ignores its arguments does its job instead,
//! and some programs open a window or wait for input. So only a program in
//! a system folder that a package installed is run, with no terminal (a
//! session of its own), empty input, a clean environment, in an empty
//! folder of its own, and it's stopped after [`TIME_LIMIT`].

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{Opt, first_sentence, parse_head};

/// How long a program has to print its help.
pub const TIME_LIMIT: Duration = Duration::from_secs(2);

/// The most help text read.
const MAX_BYTES: usize = 256 * 1024;

/// The folders a program may be run from.
const SYSTEM_DIRS: &[&str] = &["/usr/bin", "/usr/sbin", "/bin", "/sbin", "/usr/local/bin", "/usr/local/sbin"];

/// Whether `--help` may be run for this program: in a system folder, and
/// installed by a package (the package manager names its owner).
pub fn may_run(path: &Path) -> bool {
    let Ok(real) = std::fs::canonicalize(path) else { return false };
    let in_system = SYSTEM_DIRS.iter().any(|d| real.parent() == Some(Path::new(d)))
        || path.parent().is_some_and(|p| SYSTEM_DIRS.iter().any(|d| p == Path::new(d)));
    in_system && !shell_script(&real) && packaged(path)
}

/// Whether the program is a shell script: the kind most likely to ignore
/// `--help` and do its job instead. Compiled programs and scripts in
/// languages whose argument libraries answer `--help` (Python, Perl) run.
fn shell_script(path: &Path) -> bool {
    let mut head = [0u8; 128];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    let Some(line) = head[..n].strip_prefix(b"#!") else { return false };
    let line = String::from_utf8_lossy(line);
    let line = line.lines().next().unwrap_or("");
    let mut words = line.split_whitespace();
    let mut interp = words.next().unwrap_or("").rsplit('/').next().unwrap_or("");
    if interp == "env" {
        interp = words.find(|w| !w.starts_with('-')).unwrap_or("");
    }
    matches!(interp, "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash" | "busybox")
}

/// Whether a package installed the program. Void: `xbps-query -o`;
/// elsewhere nothing is run.
fn packaged(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Some(p) = path.to_str() else { return false };
        Command::new("xbps-query")
            .args(["-o", p])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.is_empty())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}

unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

/// Run `program --help` under the rules above; its output (stdout, else
/// stderr, which some programs print help to), or nothing.
pub fn run(program: &Path) -> Option<String> {
    use std::os::unix::process::CommandExt;
    let dir = scratch_dir()?;
    let mut cmd = Command::new(program);
    cmd.arg("--help")
        .current_dir(&dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", &dir)
        .env("TERM", "dumb")
        .env("COLUMNS", "120")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Its own process group, so a stop reaches what it started too.
        .process_group(0);
    // The person's language, so descriptions read in it.
    for key in ["LANG", "LC_ALL", "LC_MESSAGES"] {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    let result = (|| {
        let mut child = cmd.spawn().ok()?;
        let pid = child.id() as i32;
        let mut out = child.stdout.take()?;
        let mut err = child.stderr.take()?;
        let reader = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = out.by_ref().take(MAX_BYTES as u64).read_to_end(&mut b);
            b
        });
        let err_reader = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = err.by_ref().take(MAX_BYTES as u64).read_to_end(&mut b);
            b
        });
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if start.elapsed() < TIME_LIMIT => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    // SAFETY: a signal to the process group the child leads.
                    unsafe { kill(-pid, 9) };
                    let _ = child.wait();
                    break;
                }
            }
        }
        // Whatever it started may still hold the pipes: the group is stopped either way.
        // SAFETY: as above; the group may be gone already.
        unsafe { kill(-pid, 9) };
        let out = reader.join().ok()?;
        let err = err_reader.join().ok()?;
        let text = if out.iter().any(|b| !b.is_ascii_whitespace()) { out } else { err };
        Some(String::from_utf8_lossy(&text).into_owned())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// An empty folder of our own for the program to run in.
fn scratch_dir() -> Option<PathBuf> {
    let base = std::env::temp_dir();
    for n in 0..100u32 {
        let d = base.join(format!("vergence-options-{}-{n}", std::process::id()));
        if std::fs::create_dir(&d).is_ok() {
            return Some(d);
        }
    }
    None
}

/// Options from help text: lines whose first word starts with a dash, the
/// description after two or more spaces (or a tab), or on the lines below
/// when the head stands alone (clap's long help, Go's flag package).
pub fn parse(text: &str) -> Vec<Opt> {
    let text = strip_ansi(text);
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<Opt> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        let indent = line.len() - line.trim_start().len();
        let body = line.trim_start();
        i += 1;
        if !body.starts_with('-') || indent > 30 {
            continue;
        }
        let (head, mut about) = split_head(body);
        let Some((names, arg)) = parse_head(head) else { continue };
        // A description on the lines below, indented further.
        let mut more = Vec::new();
        while i < lines.len() {
            let next = lines[i];
            let next_indent = next.len() - next.trim_start().len();
            let t = next.trim();
            if t.is_empty() || next_indent <= indent || t.starts_with('-') {
                break;
            }
            more.push(t);
            i += 1;
        }
        if about.is_empty() {
            about = more.join(" ");
        } else if !more.is_empty() && !about.ends_with('.') {
            about = format!("{about} {}", more.join(" "));
        }
        if out.iter().any(|o| o.names.iter().any(|n| names.contains(n))) {
            continue;
        }
        out.push(Opt { names, arg, about: first_sentence(&about, 100) });
    }
    out
}

/// A help line's head and description: split at a tab or at two spaces
/// (one space after the head is part of it: "-f FILE").
fn split_head(body: &str) -> (&str, String) {
    if let Some(i) = body.find('\t').into_iter().chain(body.find("  ")).min() {
        let (h, d) = body.split_at(i);
        return (h.trim(), d.trim().to_string());
    }
    (body, String::new())
}

/// Terminal colors and bold some programs print even to a pipe.
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next() == Some('[') {
                for d in chars.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        // man-style overstrike: "b\bb" for bold.
        if c == '\x08' {
            out.pop();
            continue;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    fn names(o: &[Opt]) -> Vec<String> {
        o.iter().map(|o| o.names.join(" ")).collect()
    }

    #[test]
    fn gnu_help() {
        let t = "Usage: ls [OPTION]... [FILE]...\n\
                 List information about the FILEs.\n\n\
                 \x20 -a, --all                  do not ignore entries starting with .\n\
                 \x20     --block-size=SIZE      with -l, scale sizes by SIZE when printing them;\n\
                 \x20                              e.g., '--block-size=M'; see SIZE format below\n\
                 \x20     --color[=WHEN]         color the output WHEN; more info below\n\
                 \x20 -w, --width=COLS           set output width to COLS.  0 means no limit\n";
        let o = parse(t);
        assert_eq!(names(&o), ["-a --all", "--block-size", "--color", "-w --width"]);
        assert_eq!(o[0].about, "do not ignore entries starting with .");
        assert!(o[1].about.contains("e.g., '--block-size=M'"));
        assert!(o[2].arg.as_ref().unwrap().optional);
        assert_eq!(o[3].about, "set output width to COLS");
    }

    #[test]
    fn clap_long_help() {
        let t = "Options:\n\
                 \x20 -p, --package <SPEC>\n\
                 \x20         Package to build\n\
                 \n\
                 \x20 -j, --jobs <N>\n\
                 \x20         Number of parallel jobs, defaults to # of CPUs.\n\
                 \x20 -h, --help\n\
                 \x20         Print help\n";
        let o = parse(t);
        assert_eq!(names(&o), ["-p --package", "-j --jobs", "-h --help"]);
        assert_eq!(o[0].about, "Package to build");
        assert_eq!(o[1].arg.as_ref().unwrap().kind, Kind::Number);
        assert_eq!(o[1].about, "Number of parallel jobs, defaults to # of CPUs");
    }

    #[test]
    fn go_flag_help() {
        let t = "Usage of tool:\n  -config string\n    \tthe config file (default \"x.toml\")\n  -v\tverbose output\n";
        let o = parse(t);
        assert_eq!(names(&o), ["-config", "-v"]);
        assert_eq!(o[0].arg.as_ref().unwrap().name, "string");
        assert_eq!(o[0].about, "the config file (default \"x.toml\")");
        assert_eq!(o[1].about, "verbose output");
    }

    #[test]
    fn colors_and_overstrike_are_text() {
        let o = parse("  \x1b[1m-q\x1b[0m, --quiet   say less\n  -\x08-v\x08v  more\n");
        assert_eq!(names(&o), ["-q --quiet", "-v"]);
    }

    #[test]
    fn a_program_outside_the_system_folders_is_never_run() {
        assert!(!may_run(Path::new("/tmp/anything")));
        assert!(!may_run(Path::new("/nonexistent/bin/ls")));
    }

    #[test]
    fn shell_scripts_are_known() {
        let dir = scratch_dir().unwrap();
        let write = |name: &str, text: &str| {
            let p = dir.join(name);
            std::fs::write(&p, text).unwrap();
            p
        };
        assert!(shell_script(&write("a", "#!/bin/sh\necho\n")));
        assert!(shell_script(&write("b", "#! /usr/bin/env bash\n")));
        assert!(!shell_script(&write("c", "#!/usr/bin/env python3\n")));
        assert!(!shell_script(&write("d", "\x7fELF....")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn running_help_stops_on_time() {
        // A shell script that would wait forever: stopped at the limit.
        let dir = scratch_dir().unwrap();
        let script = dir.join("slow");
        std::fs::write(&script, "#!/bin/sh\necho '  -x  an option'\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let start = Instant::now();
        let out = run(&script).unwrap();
        assert!(start.elapsed() < TIME_LIMIT + Duration::from_secs(2), "took {:?}", start.elapsed());
        assert!(out.contains("-x  an option"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
