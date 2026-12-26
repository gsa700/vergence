//! Unsaved work kept across restarts (editor milestone 1, step 8), as Mac
//! and GNOME editors do: each window's token (window memory puts it back
//! where it was) and tabs: a file's path, an untitled document's number,
//! the caret, and the text of any document with changes not saved. Kept in
//! ~/.local/state/vergence/edit/ (owner only), written a second after
//! changes, because a logout ends the program from outside. A window the
//! user closes (after the save question) leaves it. Saved files are never
//! touched: only the copies of unsaved text are here.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The most windows and tabs read back (a broken file opens no more).
const MAX_WINDOWS: usize = 32;
const MAX_TABS: usize = 128;

/// A file's time and length (tab.rs `stamp`).
pub type Stamp = (SystemTime, u64);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabSnap {
    pub path: Option<PathBuf>,
    pub untitled: u32,
    /// The text, if it has changes not saved.
    pub text: Option<String>,
    /// The file those changes were made to (its time and length; inside, None: there was no
    /// file yet), so one changed since is told from it. None: not known (an older Edit's).
    pub disk: Option<Option<Stamp>>,
    pub caret: (usize, usize),
    /// Its encoding's key (encoding.rs; empty or "utf-8": UTF-8).
    pub encoding: String,
    /// Its Markdown preview is shown.
    pub preview: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowSnap {
    pub token: String,
    pub front: usize,
    pub tabs: Vec<TabSnap>,
    /// The Markdown preview's width, once its divider was pulled.
    pub preview_width: Option<u32>,
}

pub fn dir() -> Option<PathBuf> {
    // A test never writes over what the person running it keeps.
    if cfg!(test) {
        let test = format!("vergence-edit-state-{}-{:?}", std::process::id(), std::thread::current().id());
        return Some(std::env::temp_dir().join(test));
    }
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("vergence/edit"))
}

/// The session file's text: "`window <token>`", "`front <k>`", then a line a tab:
/// untitled number, caret line, caret column, the text's file ("-": none),
/// the path (empty: none), tab-separated; after it "`encoding <key>`" when the
/// tab's file is not plain UTF-8, "`preview`" when its Markdown preview
/// is shown, and "`disk <ns> <length>`" (or "`disk -`") for the file its
/// unsaved text was made from; "`preview-width <w>`" after a window's front line (an older
/// Edit passes these lines over).
fn render(windows: &[WindowSnap], text_files: &[Vec<Option<String>>]) -> String {
    let mut out = String::new();
    for (w, files) in windows.iter().zip(text_files) {
        out += &format!("window {}\nfront {}\n", w.token.replace(['\n', '\t'], ""), w.front);
        if let Some(pw) = w.preview_width {
            out += &format!("preview-width {pw}\n");
        }
        for (t, f) in w.tabs.iter().zip(files) {
            let path = t.path.as_ref().map(|p| p.to_string_lossy().replace(['\n', '\t'], " ")).unwrap_or_default();
            out += &format!(
                "tab {}\t{}\t{}\t{}\t{}\n",
                t.untitled,
                t.caret.0,
                t.caret.1,
                f.as_deref().unwrap_or("-"),
                path
            );
            if !t.encoding.is_empty() && t.encoding != "utf-8" {
                out += &format!("encoding {}\n", t.encoding.replace(['\n', '\t'], ""));
            }
            if t.preview {
                out += "preview\n";
            }
            if let Some(disk) = &t.disk {
                out += &format!("disk {}\n", disk_text(disk));
            }
        }
    }
    out
}

/// A file's time (nanoseconds from 1970) and length, or "-" for no file.
fn disk_text(disk: &Option<Stamp>) -> String {
    let Some((time, len)) = disk else { return "-".into() };
    let ns = match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_nanos() as i128,
        Err(before) => -(before.duration().as_nanos() as i128),
    };
    format!("{ns} {len}")
}

/// What `disk_text` wrote; None: not that.
fn disk_of(text: &str) -> Option<Option<Stamp>> {
    if text == "-" {
        return Some(None);
    }
    let (ns, len) = text.split_once(' ')?;
    let ns: i128 = ns.parse().ok()?;
    let from_1970 = Duration::from_nanos(u64::try_from(ns.unsigned_abs()).ok()?);
    let time = if ns < 0 { UNIX_EPOCH.checked_sub(from_1970) } else { UNIX_EPOCH.checked_add(from_1970) };
    Some(Some((time?, len.parse().ok()?)))
}

/// Writes what is kept, replacing what was.
pub fn save(windows: &[WindowSnap]) {
    let Some(d) = dir() else { return };
    if fs::DirBuilder::new().recursive(true).mode(0o700).create(&d).is_err() {
        return;
    }
    let write = |name: &str, text: &str| -> bool {
        let tmp = d.join(format!("{name}.new"));
        let ok = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .is_ok();
        ok && fs::rename(&tmp, d.join(name)).is_ok()
    };
    // The unsaved texts first, then the list that names them.
    let mut n = 0;
    let mut names: Vec<Vec<Option<String>>> = Vec::new();
    let mut keep: Vec<String> = Vec::new();
    for w in windows {
        let mut ws = Vec::new();
        for t in &w.tabs {
            ws.push(t.text.as_ref().and_then(|text| {
                n += 1;
                let name = format!("text-{n}");
                write(&name, text).then(|| {
                    keep.push(name.clone());
                    name
                })
            }));
        }
        names.push(ws);
    }
    write("session", &render(windows, &names));
    // Texts no longer named go.
    if let Ok(rd) = fs::read_dir(&d) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("text-") && !keep.contains(&name) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// What was kept, read back.
pub fn load() -> Vec<WindowSnap> {
    let Some(d) = dir() else { return Vec::new() };
    let Ok(text) = fs::read_to_string(d.join("session")) else { return Vec::new() };
    parse(&text, &d)
}

pub fn parse(text: &str, d: &Path) -> Vec<WindowSnap> {
    let mut out: Vec<WindowSnap> = Vec::new();
    for line in text.lines() {
        if let Some(token) = line.strip_prefix("window ") {
            if out.len() >= MAX_WINDOWS {
                break;
            }
            out.push(WindowSnap { token: token.trim().chars().take(64).collect(), ..WindowSnap::default() });
        } else if let Some(k) = line.strip_prefix("front ") {
            if let Some(w) = out.last_mut() {
                w.front = k.trim().parse().unwrap_or(0);
            }
        } else if let Some(w) = line.strip_prefix("preview-width ") {
            if let Some(win) = out.last_mut() {
                win.preview_width = w.trim().parse::<u32>().ok().filter(|w| (100..=10_000).contains(w));
            }
        } else if line == "preview" {
            if let Some(t) = out.last_mut().and_then(|w| w.tabs.last_mut()) {
                t.preview = true;
            }
        } else if let Some(disk) = line.strip_prefix("disk ") {
            if let Some(t) = out.last_mut().and_then(|w| w.tabs.last_mut()) {
                t.disk = disk_of(disk);
            }
        } else if let Some(key) = line.strip_prefix("encoding ") {
            if let Some(t) = out.last_mut().and_then(|w| w.tabs.last_mut()) {
                t.encoding = key.trim().chars().take(32).collect();
            }
        } else if let Some(rest) = line.strip_prefix("tab ") {
            let Some(w) = out.last_mut() else { continue };
            if w.tabs.len() >= MAX_TABS {
                continue;
            }
            let f: Vec<&str> = rest.splitn(5, '\t').collect();
            if f.len() < 5 {
                continue;
            }
            // Only a text file of our own naming, in our own folder.
            let text = (f[3] != "-" && f[3].starts_with("text-") && !f[3].contains('/'))
                .then(|| fs::read_to_string(d.join(f[3])).ok())
                .flatten();
            let path = (!f[4].is_empty() && f[4].starts_with('/')).then(|| PathBuf::from(f[4]));
            w.tabs.push(TabSnap {
                untitled: f[0].parse().unwrap_or(1),
                caret: (f[1].parse().unwrap_or(0), f[2].parse().unwrap_or(0)),
                text,
                path,
                disk: None,
                encoding: String::new(),
                preview: false,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_reads_back_and_a_bad_file_opens_little() {
        let d = std::env::temp_dir().join(format!("vergence-keep-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("text-1"), "unsaved\nwork").unwrap();
        let windows = vec![WindowSnap {
            token: "abc".into(),
            front: 1,
            tabs: vec![
                TabSnap {
                    path: Some("/home/x/notes.txt".into()),
                    untitled: 0,
                    text: None,
                    disk: None,
                    caret: (3, 4),
                    encoding: String::new(),
                    preview: true,
                },
                TabSnap {
                    path: Some("/home/x/changed.txt".into()),
                    text: Some("unsaved\nwork".into()),
                    disk: Some(Some((UNIX_EPOCH + Duration::new(1_790_000_000, 123_456_789), 42))),
                    ..TabSnap::default()
                },
                TabSnap {
                    path: Some("/home/x/new.txt".into()),
                    text: Some("unsaved\nwork".into()),
                    disk: Some(None),
                    ..TabSnap::default()
                },
                TabSnap {
                    path: None,
                    untitled: 2,
                    text: Some("unsaved\nwork".into()),
                    disk: None,
                    caret: (1, 2),
                    encoding: "windows-1252".into(),
                    preview: false,
                },
            ],
            preview_width: Some(520),
        }];
        let text = render(&windows, &[vec![None, Some("text-1".into()), Some("text-1".into()), Some("text-1".into())]]);
        assert_eq!(parse(&text, &d), windows);
        // Junk, and a text file outside the folder, are passed over.
        let bad = "tab 1\t0\t0\t-\t/x\nwindow t\ntab 1\t0\t0\t../../etc/passwd\t\ntab short\nwindow u\nfront 9\n";
        let w = parse(bad, &d);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].tabs.len(), 1);
        assert_eq!(w[0].tabs[0].text, None);
        fs::remove_dir_all(&d).unwrap();
    }
}
