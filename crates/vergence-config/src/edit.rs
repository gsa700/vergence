//! Changing the person's own desktop.toml, in one way for everything that does.
//!
//! Settings, each app's settings window, the apps' own switches and the dock all change the
//! same file. Each used to read it, change it and write it back by itself, and they did not
//! agree: a file that could not be read was taken for an empty one (and replaced by the one
//! setting being changed); every writer put its new text in the same file beside it, so two
//! at once could publish each other's halves; and a line that was valid TOML but not as the
//! writer expected it made a second table of the same name, which no reader takes.
//!
//! One change is now: the lock taken (a file beside it; the next writer waits its turn, so
//! each change is made to what the last one left); the file read, where only "there is none"
//! is an empty one and any other failure stops the change; the change made; and the new text
//! written to a file of this change's own, owner-only, then renamed over the old, so a reader
//! never sees half.
//!
//! - [`change_text`]: for a change to the file's lines, which keeps the person's comments and
//!   order ([`set_key`] is such a change).
//! - [`change_table`]: for a change to the parsed table. A file that is not valid TOML is left
//!   as it is and said so. (This writes the table out again whole: comments in the file do
//!   not survive it. What a person's own notes are worth says to use [`change_text`] where
//!   one setting is changed.)
//!
//! And reading the text the same way everywhere: [`header`] and [`value`], which
//! [`set_key`] here and the toolkit's `table_value` both use, so a table's line may carry a
//! comment and a string may hold a quote, as TOML lets them.
//!
//! Start reading: [`change_text`], then [`set_key`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use toml::Table;

/// The person's file as it is now: its text, or an empty one where there is no file yet.
/// Any other failure to read it is an error: the file is there and must not be replaced.
fn read(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{} could not be read ({e}); it was not changed", path.display())),
    }
}

/// `text` in place of the file at `path`, whole or not at all: written beside it under a name
/// no other change has, for the owner alone, then renamed over it. A link (a file kept by a
/// dotfiles tool) stays one: the file it names is the one replaced, and keeps its permissions.
fn replace(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    static N: AtomicU32 = AtomicU32::new(0);
    let said = |e: std::io::Error| format!("{} could not be written ({e})", path.display());
    let (real, mode) = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            let real = std::fs::canonicalize(path)
                .map_err(|_| format!("{} is a link to nothing; it was not changed", path.display()))?;
            let mode = std::fs::metadata(&real).map_err(said)?.permissions().mode() & 0o7777;
            (real, Some(mode))
        }
        _ => (path.to_path_buf(), None),
    };
    let beside = beside(&real, &format!("{}.{}.new", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&beside)
        .and_then(|mut f| {
            f.write_all(text.as_bytes())?;
            if let Some(mode) = mode {
                f.set_permissions(std::fs::Permissions::from_mode(mode))?;
            }
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&beside, &real));
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    written.map_err(said)
}

/// A file beside `path`, hidden, named after it: `.desktop.toml.<what>`.
fn beside(path: &Path, what: &str) -> PathBuf {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("desktop.toml");
    path.with_file_name(format!(".{name}.{what}"))
}

/// One change to the file at `path` (the person's desktop.toml: `user_path()`), from its text
/// as it is now to what `change` returns; None from `change`: nothing is to be changed, and
/// nothing is written. The text written, if any was.
pub fn change_text(path: &Path, change: impl FnOnce(&str) -> Option<String>) -> Result<Option<String>, String> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // The lock: held until `lock` goes, at this function's end. A folder where no lock can be
    // made (read-only) fails here, before anything is read.
    let lock_path = beside(path, "lock");
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| format!("{} could not be changed ({e})", path.display()))?;
    lock.lock().map_err(|e| format!("{} could not be changed ({e})", path.display()))?;
    let old = read(path)?;
    let old_reads = reads(&old);
    // A file that no longer reads (a line that is not TOML's) is changed from its last copy
    // that did, where there is one; the file as it was found is kept beside it.
    let last_good = if old_reads { None } else { std::fs::read_to_string(good_path(path)).ok().filter(|t| reads(t)) };
    let base = last_good.as_deref().unwrap_or(&old);
    let Some(new) = change(base).filter(|new| *new != old) else { return Ok(None) };
    // Nothing is written that could not be read again: every program reads this file, and one
    // line that is not TOML's leaves all of it unused.
    if !reads(&new) {
        return Err(format!(
            "{} was not changed: it would not be valid TOML afterwards ({})",
            path.display(),
            why_not(&new)
        ));
    }
    if last_good.is_some() {
        replace(&beside(path, "damaged"), &old)?;
    } else if old_reads && !old.is_empty() {
        replace(&good_path(path), &old)?;
    }
    replace(path, &new)?;
    Ok(Some(new))
}

/// Whether this text is valid TOML: what every reader of the file needs of it.
fn reads(text: &str) -> bool {
    text.parse::<Table>().is_ok()
}

/// Why this text is not valid TOML, in a line.
fn why_not(text: &str) -> String {
    match text.parse::<Table>() {
        Ok(_) => String::new(),
        Err(e) => e.to_string().lines().next().unwrap_or_default().to_string(),
    }
}

/// Where the last copy of the file at `path` that read is kept: `.desktop.toml.good` beside
/// it. Written before each change ([`change_text`]) and by [`remember_good`]; read in the
/// file's place while the file itself does not read ([`good_instead`]).
pub fn good_path(path: &Path) -> PathBuf {
    beside(path, "good")
}

/// The file at `path` reads now: kept as its last good copy, unless that is what the copy
/// already holds. For a program that reads the file again whenever it changes, so that a
/// change made by hand is a good copy too.
pub fn remember_good(path: &Path) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    if text.is_empty() || !reads(&text) {
        return;
    }
    let good = good_path(path);
    if std::fs::read_to_string(&good).is_ok_and(|g| g == text) {
        return;
    }
    let _ = replace(&good, &text);
}

/// What is read in place of the file at `path`: nothing else while it reads (or is not
/// there), else its last good copy where there is one that reads.
pub fn good_instead(path: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(path).ok()?;
    if reads(&text) {
        return None;
    }
    let good = good_path(path);
    std::fs::read_to_string(&good).is_ok_and(|g| reads(&g)).then_some(good)
}

/// One change to the file's parsed table. A file that is not valid TOML is not replaced. The
/// table as written.
///
/// The screens' settings (`[displays]`) are in the table as they always were, and are kept in
/// their own file beside this one ([`crate::displays_path`]): read from there under what the
/// file itself says of them, and written there whole, so the file is left without them.
pub fn change_table(path: &Path, change: impl FnOnce(&mut Table)) -> Result<Table, String> {
    let mut wrong = None;
    let mut table = Table::new();
    change_text(path, |old| match old.parse::<Table>() {
        Ok(t) => {
            table = with_screens(path, t);
            change(&mut table);
            let mut kept = table.clone();
            match kept.remove("displays") {
                Some(toml::Value::Table(screens)) => {
                    if let Err(e) = write_screens(path, &screens) {
                        wrong = Some(e);
                        return None;
                    }
                }
                // Not a table: nothing this knows how to keep apart.
                Some(other) => {
                    kept.insert("displays".into(), other);
                }
                // Taken away whole: their own file says nothing either.
                None => {
                    if crate::displays_path(path).exists()
                        && let Err(e) = write_screens(path, &Table::new())
                    {
                        wrong = Some(e);
                        return None;
                    }
                }
            }
            toml::to_string(&kept).ok()
        }
        Err(e) => {
            wrong = Some(format!("{} is not valid TOML ({e}); not overwriting it", path.display()));
            None
        }
    })?;
    match wrong {
        Some(why) => Err(why),
        None => Ok(table),
    }
}

/// The person's table with the screens' settings from their own file under its own
/// `[displays]`, as [`crate::effective_with`] reads them.
fn with_screens(path: &Path, own: Table) -> Table {
    let Some(screens) = crate::displays_table(path) else { return own };
    let mut table = Table::new();
    table.insert("displays".into(), toml::Value::Table(screens));
    crate::merge(&mut table, own);
    table
}

/// The screens' settings written to their own file, whole.
fn write_screens(path: &Path, screens: &Table) -> Result<(), String> {
    let text = toml::to_string(screens).map_err(|e| format!("the screens' settings could not be written ({e})"))?;
    change_text(&crate::displays_path(path), |_| Some(text)).map(|_| ())
}

/// The screens' settings moved out of the person's desktop.toml into their own file, where
/// the file has any (an older file, or a `[displays]` written there since). True: moved.
/// A file that is not valid TOML is left as it is.
pub fn split_displays(path: &Path) -> Result<bool, String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(false) };
    if !text.parse::<Table>().is_ok_and(|t| t.get("displays").is_some_and(toml::Value::is_table)) {
        return Ok(false);
    }
    change_table(path, |_| {}).map(|_| true)
}

/// A table's header line as its name alone, in one spelling: `[ terminal ]  # mine` is
/// `[terminal]`, `[[wallpaper.monitor]]` stays itself. None for a line that is not a header.
pub fn header(line: &str) -> Option<String> {
    let t = line.trim();
    let (open, close) = if t.starts_with("[[") { ("[[", "]]") } else { ("[", "]") };
    let rest = t.strip_prefix(open)?;
    let end = rest.find(close)?;
    let after = rest[end + close.len()..].trim_start();
    if !(after.is_empty() || after.starts_with('#')) {
        return None;
    }
    // Spaces around the name and around its dots do not count; a quoted part is left as written.
    let name: Vec<&str> = rest[..end].split('.').map(str::trim).collect();
    if name.iter().any(|part| part.is_empty()) {
        return None;
    }
    Some(format!("{open}{}{close}", name.join(".")))
}

/// Whether `line` is the header of `section` (as "`[terminal]`").
pub fn header_is(line: &str, section: &str) -> bool {
    header(line).is_some_and(|h| Some(h) == header(section))
}

/// A value as it is written after `=`, as text: a string without its quotes and with its
/// escapes read (`"a \"b\""` is `a "b"`), a literal string (`'...'`) as it stands, anything
/// else (a number, true) up to a comment.
pub fn value(written: &str) -> String {
    let v = written.trim();
    if let Some(rest) = v.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('b') => out.push('\u{8}'),
                    Some('f') => out.push('\u{c}'),
                    Some(u @ ('u' | 'U')) => {
                        let digits: String = chars.by_ref().take(if u == 'u' { 4 } else { 8 }).collect();
                        out.extend(u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32));
                    }
                    // A quote, a backslash; anything else TOML does not allow is kept as it is.
                    Some(other) => out.push(other),
                    None => break,
                },
                c => out.push(c),
            }
        }
        out
    } else if let Some(rest) = v.strip_prefix('\'') {
        rest.split('\'').next().unwrap_or("").to_string()
    } else {
        v.split('#').next().unwrap_or("").trim().to_string()
    }
}

/// desktop.toml's text with `key` in table `section` ("`[terminal]`") set to `value` (as
/// written after `= `), or taken away (None). Line by line: every other line, the person's
/// comments and their order stay as they are. The table is found by its name however its
/// line is spaced or commented; a table that is not there is added at the end. A table
/// named without its brackets ("terminal") is the same table: its header is never written
/// as a bare word, which would not be a table's.
pub fn set_key(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let bracketed;
    let section = if header(section).is_some() {
        section
    } else {
        bracketed = format!("[{}]", section.trim());
        &bracketed
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|l| header_is(l, section));
    let Some(start) = start else {
        let Some(v) = value else { return text.to_string() };
        let mut out = text.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("{section}\n{key} = {v}\n"));
        return out;
    };
    let end =
        lines.iter().enumerate().skip(start + 1).find(|(_, l)| header(l).is_some()).map_or(lines.len(), |(i, _)| i);
    let found = (start + 1..end).find(|&i| {
        lines[i].split_once('=').is_some_and(|(k, _)| k.trim() == key) && !lines[i].trim_start().starts_with('#')
    });
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    match (found, value) {
        (Some(i), Some(v)) => out[i] = format!("{key} = {v}"),
        (Some(i), None) => {
            out.remove(i);
        }
        (None, Some(v)) => {
            // After the table's last line that is not blank.
            let mut at = end;
            while at > start + 1 && out[at - 1].trim().is_empty() {
                at -= 1;
            }
            out.insert(at, format!("{key} = {v}"));
        }
        (None, None) => return text.to_string(),
    }
    let mut s = out.join("\n");
    if text.ends_with('\n') || text.is_empty() {
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-config-edit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("desktop.toml")
    }

    #[test]
    fn a_change_is_made_to_what_is_there_and_written_whole() {
        let p = file("change");
        // No file yet: an empty one to start from, and its folder made.
        let p = p.parent().unwrap().join("vergence/desktop.toml");
        let new = change_text(&p, |old| {
            assert_eq!(old, "");
            Some(set_key(old, "[terminal]", "bell", Some("false")))
        });
        assert_eq!(new, Ok(Some("[terminal]\nbell = false\n".to_string())));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "[terminal]\nbell = false\n");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600, "the owner's alone");
        // Nothing to change: nothing written (the file's time stays, nobody rereads it).
        let before = std::fs::metadata(&p).unwrap().modified().unwrap();
        assert_eq!(change_text(&p, |old| Some(old.to_string())), Ok(None));
        assert_eq!(change_text(&p, |_| None), Ok(None));
        assert_eq!(std::fs::metadata(&p).unwrap().modified().unwrap(), before);
        // Nothing of a change is left beside the file but the lock.
        let left: Vec<String> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n != "desktop.toml")
            .collect();
        assert_eq!(left, vec![".desktop.toml.lock".to_string()]);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_replaced() {
        // A folder where the file should be: reading it fails, and not with "there is none".
        let p = file("unreadable");
        std::fs::create_dir_all(&p).unwrap();
        let mut asked = false;
        let said = change_text(&p, |_| {
            asked = true;
            Some("[terminal]\nbell = false\n".into())
        });
        assert!(said.unwrap_err().contains("could not be read"));
        assert!(!asked, "the change is not even made");
        assert!(p.is_dir());
        // Text that is not UTF-8 the same: it is somebody's file, whatever it is.
        let p = file("bytes");
        std::fs::write(&p, [0xff, 0xfe, 0x00]).unwrap();
        assert!(change_text(&p, |_| Some("x = 1\n".into())).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), [0xff, 0xfe, 0x00]);
    }

    #[test]
    fn a_table_changed_and_one_that_is_not_toml_left_alone() {
        let p = file("table");
        std::fs::write(&p, "[lock]\nafter = 5\n").unwrap();
        let t = change_table(&p, |t| {
            t.entry("lock")
                .or_insert_with(|| toml::Value::Table(Table::new()))
                .as_table_mut()
                .unwrap()
                .insert("screens-off".into(), true.into());
        })
        .unwrap();
        assert_eq!(t["lock"]["after"].as_integer(), Some(5));
        let read: Table = std::fs::read_to_string(&p).unwrap().parse().unwrap();
        assert_eq!(read["lock"]["screens-off"].as_bool(), Some(true));
        // Not TOML, and no copy of it that was: left alone.
        let p = file("table-alone");
        std::fs::write(&p, "[lock\nafter = 5\n").unwrap();
        let why = change_table(&p, |t| t.clear()).unwrap_err();
        assert!(why.contains("not valid TOML") && why.contains("not overwriting"), "{why}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "[lock\nafter = 5\n");
    }

    /// The screens' settings are kept in their own file: moved there from an older file, read
    /// from there into the table a change is made to, and written there, not here.
    #[test]
    fn the_screens_settings_are_kept_in_their_own_file() {
        let p = file("screens");
        let d = crate::displays_path(&p);
        std::fs::write(&p, "[displays]\nprimary = \"a\"\n\n[[displays.screen]]\nid = \"a\"\nscale = 2.0\n\n[wallpaper]\nmode = \"fill\"\n")
            .unwrap();
        assert_eq!(split_displays(&p), Ok(true));
        let own: Table = std::fs::read_to_string(&d).unwrap().parse().unwrap();
        assert_eq!(own["primary"].as_str(), Some("a"));
        assert_eq!(own["screen"][0]["scale"].as_float(), Some(2.0));
        let left: Table = std::fs::read_to_string(&p).unwrap().parse().unwrap();
        assert!(left.get("displays").is_none() && left["wallpaper"]["mode"].as_str() == Some("fill"));
        assert_eq!(split_displays(&p), Ok(false), "nothing left to move");
        // In effect as they were.
        let now = crate::effective_with(Some(&p));
        assert_eq!(now["displays"]["screen"][0]["id"].as_str(), Some("a"));
        // A change sees them in the table and they are written to their own file.
        let t = change_table(&p, |t| {
            assert_eq!(t["displays"]["primary"].as_str(), Some("a"));
            t["displays"].as_table_mut().unwrap().insert("primary".into(), "b".into());
        })
        .unwrap();
        assert_eq!(t["displays"]["primary"].as_str(), Some("b"));
        let own: Table = std::fs::read_to_string(&d).unwrap().parse().unwrap();
        assert_eq!(own["primary"].as_str(), Some("b"));
        assert!(!std::fs::read_to_string(&p).unwrap().contains("displays"));
        // The other file damaged: the screens' settings are still read.
        std::fs::write(&p, "[wallpaper]\nmode = \"fill\"\n\nnetwork\n").unwrap();
        std::fs::remove_file(good_path(&p)).ok();
        assert_eq!(crate::effective_with(Some(&p))["displays"]["primary"].as_str(), Some("b"));
        // A [displays] written into desktop.toml since is over them, and is moved in turn.
        std::fs::write(&p, "[displays]\nprimary = \"c\"\n").unwrap();
        assert_eq!(crate::effective_with(Some(&p))["displays"]["primary"].as_str(), Some("c"));
        assert_eq!(crate::effective_with(Some(&p))["displays"]["screen"][0]["id"].as_str(), Some("a"));
        assert_eq!(split_displays(&p), Ok(true));
        let own: Table = std::fs::read_to_string(&d).unwrap().parse().unwrap();
        assert!(own["primary"].as_str() == Some("c") && own["screen"][0]["id"].as_str() == Some("a"));
    }

    /// Kept in a dotfiles folder and linked to from here: the link stays, and the file it
    /// names has the change.
    #[test]
    fn a_link_to_the_file_stays_a_link() {
        let p = file("linked");
        let repo = p.parent().unwrap().join("dotfiles");
        std::fs::create_dir(&repo).unwrap();
        let real = repo.join("my-desktop.toml");
        std::fs::write(&real, "[network]\nbluetooth = \"off\"\n").unwrap();
        // By a path from the link's own folder, as a dotfiles tool makes it.
        std::os::unix::fs::symlink("dotfiles/my-desktop.toml", &p).unwrap();
        change_text(&p, |old| Some(set_key(old, "[network]", "bluetooth", Some("\"on\"")))).unwrap();
        change_table(&p, |t| {
            t.insert("reader".into(), Table::new().into());
        })
        .unwrap();
        assert!(std::fs::symlink_metadata(&p).unwrap().file_type().is_symlink());
        let text = std::fs::read_to_string(&real).unwrap();
        assert!(text.contains("bluetooth = \"on\"") && text.contains("[reader]"), "{text}");
        assert_eq!(std::fs::read_dir(&repo).unwrap().count(), 1, "nothing left beside it");
        // Its folder gone (a drive not mounted): said, and the link is left for when it is back.
        std::fs::remove_dir_all(&repo).unwrap();
        assert!(change_text(&p, |_| Some("[a]\n".into())).unwrap_err().contains("link to nothing"));
        assert!(std::fs::symlink_metadata(&p).unwrap().file_type().is_symlink());
    }

    /// The fault this guards against: a word that is no table's header added at the file's
    /// end. Nothing of it is written.
    #[test]
    fn a_change_that_would_not_read_is_not_written() {
        let p = file("refused");
        let was = "[network]\nbluetooth = \"off\"\n";
        std::fs::write(&p, was).unwrap();
        let said = change_text(&p, |old| Some(format!("{old}\nnetwork\nbluetooth = \"on\"\n")));
        assert!(said.unwrap_err().contains("would not be valid TOML"));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), was);
    }

    /// A file damaged from outside: read as its last good copy, and the next change is made to
    /// that copy; the damaged file is kept beside it.
    #[test]
    fn a_damaged_file_is_changed_from_its_last_good_copy() {
        let p = file("healed");
        std::fs::write(&p, "[displays]\nsize = 1.5\n").unwrap();
        assert_eq!(good_instead(&p), None);
        change_text(&p, |old| Some(set_key(old, "[network]", "bluetooth", Some("\"off\"")))).unwrap();
        let good = "[displays]\nsize = 1.5\n\n[network]\nbluetooth = \"off\"\n";
        assert_eq!(std::fs::read_to_string(&p).unwrap(), good);
        // Read again by a program that watches it: this is the good copy now.
        remember_good(&p);
        assert_eq!(std::fs::read_to_string(good_path(&p)).unwrap(), good);
        let damaged = format!("{good}\nnetwork\nbluetooth = \"on\"\n");
        std::fs::write(&p, &damaged).unwrap();
        remember_good(&p);
        assert_eq!(std::fs::read_to_string(good_path(&p)).unwrap(), good, "a damaged file is no good copy");
        assert_eq!(good_instead(&p), Some(good_path(&p)));
        change_text(&p, |old| Some(set_key(old, "[network]", "bluetooth", Some("\"on\"")))).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "[displays]\nsize = 1.5\n\n[network]\nbluetooth = \"on\"\n");
        assert_eq!(std::fs::read_to_string(p.with_file_name(".desktop.toml.damaged")).unwrap(), damaged);
        assert_eq!(good_instead(&p), None);
    }

    #[test]
    fn writers_at_once_take_turns_and_no_change_is_lost() {
        let p = file("turns");
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let p = p.clone();
                std::thread::spawn(move || {
                    for j in 0..25 {
                        // Half change lines, half the table: as an app's switch and Settings do.
                        if i % 2 == 0 {
                            change_text(&p, |old| {
                                Some(set_key(old, &format!("[app{i}]"), &format!("k{j}"), Some("1")))
                            })
                            .unwrap();
                        } else {
                            change_table(&p, |t| {
                                let app =
                                    t.entry(format!("app{i}")).or_insert_with(|| toml::Value::Table(Table::new()));
                                app.as_table_mut().unwrap().insert(format!("k{j}"), 1.into());
                            })
                            .unwrap();
                        }
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let all: Table = std::fs::read_to_string(&p).unwrap().parse().unwrap();
        assert_eq!(all.len(), 8);
        for i in 0..8 {
            assert_eq!(all[&format!("app{i}")].as_table().unwrap().len(), 25, "app{i}");
        }
    }

    #[test]
    fn a_tables_line_however_it_is_written() {
        assert_eq!(header("[terminal]").as_deref(), Some("[terminal]"));
        assert_eq!(header("  [ terminal ]   # my own notes").as_deref(), Some("[terminal]"));
        assert_eq!(header("[energy . battery]#x").as_deref(), Some("[energy.battery]"));
        assert_eq!(header("[[wallpaper.monitor]]").as_deref(), Some("[[wallpaper.monitor]]"));
        for not in
            ["", "terminal", "# [terminal]", "key = [1, 2]", "[terminal", "[terminal] bell = false", "[]", "[a..b]"]
        {
            assert_eq!(header(not), None, "{not:?}");
        }
        assert!(header_is("[terminal] # mine", "[terminal]"));
        assert!(!header_is("[terminal.keys]", "[terminal]"));
        assert!(!header_is("[[terminal]]", "[terminal]"));
    }

    #[test]
    fn a_setting_changed_in_a_table_whose_line_carries_a_comment() {
        let mine = "# my desktop\n[terminal] # the one I live in\nfont-size = 12 # big\n\n[files]\nhidden = true\n";
        let new = set_key(mine, "[terminal]", "bell", Some("false"));
        assert_eq!(
            new,
            "# my desktop\n[terminal] # the one I live in\nfont-size = 12 # big\nbell = false\n\n[files]\nhidden = true\n"
        );
        // Still one table of that name, still valid, and nothing else moved.
        let t: Table = new.parse().unwrap();
        assert_eq!(t["terminal"]["bell"].as_bool(), Some(false));
        assert_eq!(t["terminal"]["font-size"].as_integer(), Some(12));
        assert_eq!(t["files"]["hidden"].as_bool(), Some(true));
        // Changed again, taken away, and one that is not there taken away: as it was.
        let again = set_key(&new, "[ terminal ]", "bell", Some("true"));
        assert!(again.contains("bell = true") && !again.contains("bell = false"));
        assert_eq!(set_key(&again, "[terminal]", "bell", None), mine);
        assert_eq!(set_key(mine, "[terminal]", "nothing", None), mine);
        // A table that is not there is added; an empty file gets it alone.
        assert_eq!(set_key(mine, "[reader]", "zoom", Some("1.5")), format!("{mine}\n[reader]\nzoom = 1.5\n"));
        assert_eq!(set_key("", "[reader]", "zoom", Some("1.5")), "[reader]\nzoom = 1.5\n");
        // A line commented out is not the setting.
        let off = "[terminal]\n# bell = true\n";
        assert_eq!(set_key(off, "[terminal]", "bell", Some("false")), "[terminal]\n# bell = true\nbell = false\n");
    }

    #[test]
    fn values_as_toml_writes_them() {
        assert_eq!(value(" \"plain\" "), "plain");
        assert_eq!(value(r#""a \"quoted\" word" # said so"#), "a \"quoted\" word");
        assert_eq!(value(r#""C:\\Users\\me""#), "C:\\Users\\me");
        assert_eq!(value(r#""tab\there, caf\u00e9, \U0001F600""#), "tab\there, café, 😀");
        assert_eq!(value("'a \"literal\" \\ string' # x"), "a \"literal\" \\ string");
        assert_eq!(value("12 # twelve"), "12");
        assert_eq!(value("true"), "true");
        assert_eq!(value("\"never closed"), "never closed");
        assert_eq!(value(""), "");
        // What toml itself writes for a string with a quote comes back whole.
        let mut t = Table::new();
        t.insert("k".into(), "say \"hi\"".into());
        let written = toml::to_string(&t).unwrap();
        assert_eq!(value(written.trim().strip_prefix("k = ").unwrap()), "say \"hi\"");
    }

    /// A table named without its brackets is found where it is, and written
    /// with them where it is not: never a bare word at the file's end.
    #[test]
    fn a_table_named_bare_is_the_same_table() {
        let text = "[network]\nbluetooth = \"off\"\n\n[wallpaper]\nmode = \"fill\"\n";
        assert_eq!(
            set_key(text, "network", "bluetooth", Some("\"on\"")),
            "[network]\nbluetooth = \"on\"\n\n[wallpaper]\nmode = \"fill\"\n"
        );
        assert_eq!(
            set_key(text, "network", "bluetooth", Some("\"on\"")),
            set_key(text, "[network]", "bluetooth", Some("\"on\""))
        );
        assert_eq!(set_key("", "sound", "lock", Some("true")), "[sound]\nlock = true\n");
    }

    #[test]
    fn the_file_a_link_names_keeps_its_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let p = file("linkmode");
        let real = p.with_file_name("real.toml");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&real, "[a]\nx = 1\n").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o644)).unwrap();
        symlink("real.toml", &p).unwrap();
        change_text(&p, |old| Some(set_key(old, "[a]", "x", Some("2")))).unwrap();
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "[a]\nx = 2\n");
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o644);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
