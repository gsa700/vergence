//! desktop.toml as it is in effect (defaults milestone 1, step 1).
//!
//! Three layers, each under the next, merged key by key:
//!
//! 1. Vergence's shipped defaults, `share/vergence/defaults/desktop.toml`:
//!    beside the program (`$bin/../share`), a checkout's `data/defaults`
//!    (`$bin/../../data`), else `/usr/local/share`, else `/usr/share`; the
//!    first that exists. A distribution, or our own ISO, changes what a new
//!    account starts with here without touching code.
//! 2. The machine's, `/etc/vergence/desktop.toml` and (FreeBSD's place for
//!    installed software's settings) `/usr/local/etc/vergence/desktop.toml`.
//! 3. The person's own, `~/.config/vergence/desktop.toml`.
//!
//! Tables merge key by key at every depth; any other value, arrays and arrays
//! of tables included (`[[wallpaper.monitor]]`), is replaced whole by the
//! layer above, so a person's list of monitors is never mixed with the
//! machine's. A layer that is not valid TOML is skipped, and said so once on
//! the program's error output: the rest still apply.
//!
//! Every program finds the person's file with [`user_path`] and reads what is
//! in effect here, so a setting means the same to all of them. Whatever
//! changes desktop.toml changes the person's own file alone, so a default is
//! never copied into it (it would stop following the default when that
//! changes), and changes it through [`change_text`] or [`change_table`]
//! (edit.rs): one way to read, change and write it, for all of them.
//!
//! `VERGENCE_DEFAULTS=none` leaves out layers 1 and 2 (a test session that
//! must not depend on what this machine has installed); any other value is
//! read as the path of the shipped defaults file instead of looking for one.

use std::path::{Path, PathBuf};

pub use toml::Table;

mod edit;
pub use edit::{
    change_table, change_text, good_instead, good_path, header, header_is, remember_good, set_key, split_displays,
    value,
};

/// The person's own desktop.toml: `$XDG_CONFIG_HOME` when set and absolute,
/// else `~/.config`.
pub fn user_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("vergence/desktop.toml"))
}

/// The screens' settings' own file, beside the person's desktop.toml: `displays.toml`. What
/// desktop.toml's `[displays]` table holds is kept here, its keys at the file's top
/// (`primary`, `[[screen]]`, `[[arrangement]]`): the modes and sizes of the screens are of
/// this machine, and a fault in the other settings' file does not reach them.
pub fn displays_path(user: &Path) -> PathBuf {
    user.with_file_name("displays.toml")
}

/// The screens' settings from their own file, as desktop.toml's `[displays]` table: None
/// where there is no such file, it is empty, or neither it nor its last good copy reads.
pub fn displays_table(user: &Path) -> Option<Table> {
    let path = displays_path(user);
    let path = match good_instead(&path) {
        Some(good) => {
            skipped(&path, "it is not valid TOML; its last good copy is read in its place");
            good
        }
        None => path,
    };
    let text = std::fs::read_to_string(&path).ok()?;
    match text.parse::<Table>() {
        Ok(t) => (!t.is_empty()).then_some(t),
        Err(e) => {
            let first = e.to_string().lines().next().unwrap_or_default().to_string();
            skipped(&path, &format!("it is not valid TOML: {first}"));
            None
        }
    }
}

/// The shipped defaults file in use, if there is one.
pub fn shipped_path() -> Option<PathBuf> {
    match std::env::var_os("VERGENCE_DEFAULTS") {
        Some(v) if v == "none" => return None,
        Some(v) if !v.is_empty() => return Some(PathBuf::from(v)),
        _ => {}
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        candidates.push(bin.join("../share/vergence/defaults/desktop.toml"));
        candidates.push(bin.join("../../data/defaults/desktop.toml"));
    }
    candidates.push("/usr/local/share/vergence/defaults/desktop.toml".into());
    candidates.push("/usr/share/vergence/defaults/desktop.toml".into());
    candidates.into_iter().find(|p| p.is_file())
}

/// The machine's own files, in the order they apply.
pub fn machine_paths() -> Vec<PathBuf> {
    if std::env::var_os("VERGENCE_DEFAULTS").is_some_and(|v| v == "none") {
        return Vec::new();
    }
    vec!["/etc/vergence/desktop.toml".into(), "/usr/local/etc/vergence/desktop.toml".into()]
}

/// Every layer under the person's own, lowest first.
pub fn layer_paths() -> Vec<PathBuf> {
    shipped_path().into_iter().chain(machine_paths()).collect()
}

/// What is in effect, with the person's file at `user` (each program keeps
/// its own idea of where that is; `user_path()` is the usual one).
pub fn effective_with(user: Option<&Path>) -> Table {
    let mut out = merge_files(&layer_paths());
    // The screens' settings from their own file, under what the person's desktop.toml still
    // says of them (a `[displays]` written there since: [`split_displays`] moves it).
    if let Some(screens) = user.and_then(displays_table) {
        let mut table = Table::new();
        table.insert("displays".into(), toml::Value::Table(screens));
        merge(&mut out, table);
    }
    let mut paths = Vec::new();
    // The person's file while it reads; its last good copy while it does not (a line that is
    // not TOML's would leave every setting in it unused: the screens' modes, the wallpaper).
    paths.extend(user.map(|u| match good_instead(u) {
        Some(good) => {
            skipped(u, "it is not valid TOML; its last good copy is read in its place");
            good
        }
        None => u.to_path_buf(),
    }));
    merge(&mut out, merge_files(&paths));
    out
}

/// What is in effect, with the person's file at `user_path()`.
pub fn effective() -> Table {
    effective_with(user_path().as_deref())
}

/// The same as TOML text, for code that parses desktop.toml's text itself.
pub fn effective_text_with(user: Option<&Path>) -> String {
    let table = effective_with(user);
    if table.is_empty() { String::new() } else { toml::to_string(&table).unwrap_or_default() }
}

/// The same as TOML text, with the person's file at `user_path()`.
pub fn effective_text() -> String {
    effective_text_with(user_path().as_deref())
}

/// What the layers and the person's file are now, for code that reloads when
/// desktop.toml changes: which of them are there and when each was written.
/// Two that are equal mean nothing changed; one added, taken away or written
/// again, the machine's and the shipped one included, makes them differ (the
/// newest time alone would not: a layer taken away leaves it as it was).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Stamp(u64);

pub fn stamp_with(user: Option<&Path>) -> Stamp {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let screens = user.map(displays_path);
    for p in layer_paths().iter().map(PathBuf::as_path).chain(user).chain(screens.as_deref()) {
        p.hash(&mut h);
        std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok())).hash(&mut h);
    }
    Stamp(h.finish())
}

/// A layer that is there and was not used, said once for each time it is
/// written (the layers are read again and again; the fault is one).
fn skipped(path: &Path, why: &str) {
    static SAID: std::sync::Mutex<Vec<(PathBuf, Option<std::time::SystemTime>)>> = std::sync::Mutex::new(Vec::new());
    let written = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.iter().any(|(p, w)| p == path && *w == written) {
        return;
    }
    said.retain(|(p, _)| p != path);
    said.push((path.to_path_buf(), written));
    if why.contains("in its place") {
        eprintln!("vergence: {} is not used ({why})", path.display());
        return;
    }
    eprintln!("vergence: {} is not used ({why}); every setting in it is as if it were not there", path.display());
}

/// The files merged in order, later over earlier. One that is not there is
/// passed over; one that cannot be read or is not valid TOML is too, and
/// said so ([`skipped`]): the rest still apply.
pub fn merge_files(paths: &[PathBuf]) -> Table {
    let mut out = Table::new();
    for p in paths {
        let text = match std::fs::read_to_string(p) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                skipped(p, &format!("it could not be read: {e}"));
                continue;
            }
        };
        match text.parse::<Table>() {
            Ok(table) => merge(&mut out, table),
            Err(e) => {
                let first = e.to_string().lines().next().unwrap_or_default().to_string();
                skipped(p, &format!("it is not valid TOML: {first}"));
            }
        }
    }
    out
}

/// `over` into `base`: tables key by key at every depth, anything else
/// replaced whole.
pub fn merge(base: &mut Table, over: Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(key, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(d: &Path, name: &str, text: &str) -> PathBuf {
        let p = d.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn nested_tables_merge_key_by_key_and_the_person_wins() {
        let d = dir("nested");
        let shipped =
            write(&d, "shipped.toml", "[wallpaper]\nimage = \"a.svg\"\nmode = \"fill\"\n[shelf]\nside = \"bottom\"\n");
        let user = write(&d, "user.toml", "[wallpaper]\nimage = \"mine.jpg\"\n");
        let t = merge_files(&[shipped, user]);
        assert_eq!(t["wallpaper"]["image"].as_str(), Some("mine.jpg"));
        assert_eq!(t["wallpaper"]["mode"].as_str(), Some("fill"));
        assert_eq!(t["shelf"]["side"].as_str(), Some("bottom"));
    }

    #[test]
    fn arrays_are_replaced_whole() {
        let d = dir("arrays");
        let shipped = write(&d, "shipped.toml", "[shelf]\npinned = [\"a\", \"b\", \"c\"]\n");
        let user = write(&d, "user.toml", "[shelf]\npinned = [\"z\"]\n");
        let t = merge_files(&[shipped, user]);
        assert_eq!(t["shelf"]["pinned"].as_array().unwrap().len(), 1);
        // An empty list is a choice too: the person unpinned everything.
        let empty = write(&d, "empty.toml", "[shelf]\npinned = []\n");
        let t = merge_files(&[d.join("shipped.toml"), empty]);
        assert!(t["shelf"]["pinned"].as_array().unwrap().is_empty());
    }

    #[test]
    fn arrays_of_tables_are_replaced_whole() {
        let d = dir("aot");
        let machine =
            write(&d, "machine.toml", "[[wallpaper.monitor]]\nid = \"1\"\n[[wallpaper.monitor]]\nid = \"2\"\n");
        let user = write(&d, "user.toml", "[[wallpaper.monitor]]\nid = \"3\"\n");
        let t = merge_files(&[machine, user]);
        let list = t["wallpaper"]["monitor"].as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"].as_str(), Some("3"));
    }

    #[test]
    fn a_layer_added_written_or_taken_away_changes_the_stamp() {
        let d = dir("stamp");
        let user = d.join("user.toml");
        let none = stamp_with(Some(&user));
        assert_eq!(none, stamp_with(Some(&user)));
        std::fs::write(
            &user,
            "[energy]
sleep = 0
",
        )
        .unwrap();
        let there = stamp_with(Some(&user));
        assert_ne!(there, none);
        // Written again with other text of another length: differs, whatever the clock's grain.
        std::fs::write(
            &user,
            "[energy]
sleep = 10
",
        )
        .unwrap();
        assert_ne!(stamp_with(Some(&user)), there);
        // Taken away: as when there was none. The newest time among what is left says nothing of it.
        std::fs::remove_file(&user).unwrap();
        assert_eq!(stamp_with(Some(&user)), none);
        assert_ne!(stamp_with(Some(&d.join("another.toml"))), none, "another file is another stamp");
    }

    /// The person's file with a line that is not TOML's: what is in effect is its last good
    /// copy, not the layers under it alone (the screens' modes went with the whole file).
    #[test]
    fn a_damaged_file_of_the_persons_is_read_as_its_last_good_copy() {
        let d = dir("damaged");
        let user = write(&d, "desktop.toml", "[displays]\nsize = 1.5\n\n[wallpaper]\nmode = \"fill\"\n");
        remember_good(&user);
        assert_eq!(effective_with(Some(&user))["displays"]["size"].as_float(), Some(1.5));
        let mut text = std::fs::read_to_string(&user).unwrap();
        text.push_str("\nnetwork\nbluetooth = \"on\"\n");
        std::fs::write(&user, text).unwrap();
        let now = effective_with(Some(&user));
        assert_eq!(now["displays"]["size"].as_float(), Some(1.5));
        assert_eq!(now["wallpaper"]["mode"].as_str(), Some("fill"));
        // With no copy to read, as before: the file is not used.
        std::fs::remove_file(good_path(&user)).unwrap();
        assert!(effective_with(Some(&user)).get("displays").and_then(|x| x.get("size")).is_none());
    }

    #[test]
    fn an_invalid_layer_is_skipped_and_the_rest_apply() {
        let d = dir("invalid");
        let shipped = write(&d, "shipped.toml", "[energy]\nscreens-off = 10\n");
        let broken = write(&d, "machine.toml", "[energy\nthis is not toml");
        let user = write(&d, "user.toml", "[energy]\nsleep = 0\n");
        let t = merge_files(&[shipped, broken, user, d.join("missing.toml")]);
        assert_eq!(t["energy"]["screens-off"].as_integer(), Some(10));
        assert_eq!(t["energy"]["sleep"].as_integer(), Some(0));
    }

    #[test]
    fn a_table_replaces_a_value_and_a_value_replaces_a_table() {
        let mut base: Table = "a = 1\n[b]\nc = 2\n".parse().unwrap();
        merge(&mut base, "b = 3\n[a]\nd = 4\n".parse().unwrap());
        assert_eq!(base["b"].as_integer(), Some(3));
        assert_eq!(base["a"]["d"].as_integer(), Some(4));
    }
}

/// Writes `bytes` to `path`, readable by its owner only, the way every
/// program keeps what is the person's (state, settings, lists, caches): the
/// folders it makes are 0700, the file 0600, written beside and moved into
/// place, so a power cut leaves the old or the new and nobody else can read
/// it whichever program made the folder first. One way for all, so no
/// program hand-rolls its own and forgets the modes.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    // Beside it under a name of its own per write (two threads may write the
    // same file at once), made new: never an existing file or a link someone
    // left there.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{n}.part", std::process::id()));
    let beside = path.with_file_name(name);
    let written = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&beside)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&beside, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    written
}

/// How long a write may take before what it left is taken for abandoned,
/// though a process of its number runs (numbers are used again).
const WRITE_TAKES: std::time::Duration = std::time::Duration::from_secs(60);

/// The file and the process a name [`write_private`] writes under is for
/// (`trails.12.3.part`: `trails`, 12); None: not one of its names.
fn part_of(name: &str) -> Option<(&str, u32)> {
    let (rest, n) = name.strip_suffix(".part")?.rsplit_once('.')?;
    let (file, pid) = rest.rsplit_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if file.is_empty() || !digits(n) || !digits(pid) {
        return None;
    }
    Some((file, pid.parse().ok()?))
}

/// Removes what a [`write_private`] cut short left in `dir` (its program
/// killed, the power gone), for the files `of` says yes to: a whole copy of
/// what the file was to hold, which nothing would read or remove again, so
/// what a person clears would stay on the disk in it. A write still going on
/// is left alone. How many were removed.
pub fn remove_unfinished(dir: &Path, of: impl Fn(&str) -> bool) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut removed = 0;
    for e in entries.flatten() {
        let name = e.file_name();
        let Some((file, pid)) = name.to_str().and_then(part_of) else { continue };
        // Not through a link: the entry's own.
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() || !of(file) {
            continue;
        }
        let old = m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > WRITE_TAKES);
        let runs = Path::new("/proc").join(pid.to_string()).exists();
        if (old || !runs) && std::fs::remove_file(e.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod write_private_tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn only_what_an_unfinished_write_left_is_removed() {
        let dir = std::env::temp_dir().join(format!("vergence-config-unfinished-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("trails.4294967295.9.part")).unwrap();
        // No process has this number (past the most there can be).
        let gone = u32::MAX;
        let me = std::process::id();
        let put = |name: &str| std::fs::write(dir.join(name), b"x").unwrap();
        let stays = [
            "trails".to_string(),
            "trails.part".into(),
            "trails.7.part".into(),
            "trails.a.1.part".into(),
            format!(".{gone}.1.part"),
            format!("other.{gone}.1.part"),
        ];
        stays.iter().for_each(|n| put(n));
        put(&format!("trails.{gone}.23.part"));
        put(&format!("trails.old.{gone}.0.part"));
        // This process runs: its write now is left, one long ago is not.
        put(&format!("trails.{me}.1.part"));
        put(&format!("trails.{me}.2.part"));
        let long_ago = std::time::SystemTime::now() - 2 * super::WRITE_TAKES;
        let f = std::fs::File::options().write(true).open(dir.join(format!("trails.{me}.2.part"))).unwrap();
        f.set_modified(long_ago).unwrap();
        let removed = super::remove_unfinished(&dir, |file| file.starts_with("trails"));
        // (Without /proc no writer is known to run: its write now goes too.)
        let proc = std::path::Path::new("/proc/self").exists();
        assert_eq!(removed, if proc { 3 } else { 4 });
        assert_eq!(dir.join(format!("trails.{me}.1.part")).exists(), proc);
        for n in &stays {
            assert!(dir.join(n).exists(), "{n} stays");
        }
        assert!(dir.join("trails.4294967295.9.part").is_dir(), "a folder is not a write's");
        assert_eq!(super::remove_unfinished(&dir.join("none"), |_| true), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn owner_only_folders_and_file_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("vergence-config-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("state/vergence/list");
        super::write_private(&file, b"one\n").unwrap();
        super::write_private(&file, b"two\n").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two\n");
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&dir.join("state/vergence")), 0o700);
        assert_eq!(mode(&dir.join("state")), 0o700);
        let left = std::fs::read_dir(dir.join("state/vergence")).unwrap().count();
        assert_eq!(left, 1, "only the file itself, nothing written beside it left");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
