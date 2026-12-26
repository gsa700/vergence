//! Unsaved work kept across restarts (editor milestone 1, step 8), as Mac
//! and GNOME editors do: each window's token (window memory puts it back
//! where it was) and tabs: a file's path, an untitled document's number,
//! the caret, and the text of any document with changes not saved. Kept in
//! ~/.local/state/vergence/edit/ (owner only), written a second after
//! changes, because a logout ends the program from outside. A window the
//! user closes (after the save question) leaves it. Saved files are never
//! touched: only the copies of unsaved text are here.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The most windows and tabs read back (a broken file opens no more).
const MAX_WINDOWS: usize = 32;
const MAX_TABS: usize = 128;

/// A file's time and length (tab.rs `stamp`).
pub type Stamp = (SystemTime, u64);

/// A document's text as it is kept in a file of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// Which of the document's texts (`TabSnap::rev`).
    pub rev: u64,
    /// The file's name in the folder.
    pub name: String,
    /// The `TabSnap::disk` that text was kept with.
    pub disk: Option<Option<Stamp>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabSnap {
    /// The document, the same from one snapshot to the next (0: not said).
    pub id: u32,
    pub path: Option<PathBuf>,
    pub untitled: u32,
    /// The text, if it has changes not saved.
    pub text: Option<Arc<str>>,
    /// Goes up when the text is another one.
    pub rev: u64,
    /// The file its text was read back from, until it is saved.
    pub loaded: Option<Kept>,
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
fn render(windows: &[WindowSnap], text_files: &[Vec<Option<Kept>>]) -> String {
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
                f.as_ref().map_or("-", |f| f.name.as_str()),
                path
            );
            if !t.encoding.is_empty() && t.encoding != "utf-8" {
                out += &format!("encoding {}\n", t.encoding.replace(['\n', '\t'], ""));
            }
            if t.preview {
                out += "preview\n";
            }
            if let Some(disk) = f.as_ref().and_then(|f| f.disk.as_ref()) {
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

/// What could not be kept at the last try.
#[derive(Debug)]
pub struct Failed {
    pub error: std::io::Error,
    /// The documents (`TabSnap::id`) whose text as it is now is not kept.
    pub docs: Vec<u32>,
}

/// A document answered for, saved or its changes thrown away: its id, and the
/// file its unsaved text was read back from, if it was.
pub type Settled = (u32, Option<String>);

/// The folder what is kept is in, and what is there.
pub struct Store {
    dir: Option<PathBuf>,
    /// Each document's text the list on the disk names.
    listed: HashMap<u32, Kept>,
    /// Those written since, which a list that could not be written would have named.
    unlisted: HashMap<u32, Kept>,
    /// The files made since the last list.
    made: HashSet<String>,
    /// The list on the disk, once this has written it.
    list: Option<String>,
    /// Answered for since the last list: it may name their texts still.
    settled: Vec<Settled>,
    failing: bool,
}

impl Store {
    pub fn new(dir: Option<PathBuf>) -> Store {
        Store {
            dir,
            listed: HashMap::new(),
            unlisted: HashMap::new(),
            made: HashSet::new(),
            list: None,
            settled: Vec::new(),
            failing: false,
        }
    }

    /// The next `save` is to forget these documents' texts, whatever else fails.
    pub fn settle(&mut self, docs: Vec<Settled>) {
        self.settled.extend(docs);
    }

    /// Writes what is kept, replacing what was: the texts first, each under a
    /// name no other text has, then the list that names them, and only then are
    /// the texts it no longer names removed. A text that cannot be written (a
    /// full disk) stays in the list as it was last kept; where the list cannot
    /// be, everything stays as it was, less the texts answered for.
    pub fn save(&mut self, windows: &[WindowSnap]) -> Result<(), Failed> {
        let Some(d) = self.dir.clone() else { return Ok(()) };
        let done = self.write(&d, windows);
        if let Err(f) = &done
            && !self.failing
        {
            eprintln!("vergence-edit: unsaved work could not be kept ({}); what was kept before stays", f.error);
        }
        self.failing = done.is_err();
        done
    }

    fn write(&mut self, d: &Path, windows: &[WindowSnap]) -> Result<(), Failed> {
        let mut failed: Option<Failed> = None;
        let mut listed = HashMap::new();
        let mut unlisted = HashMap::new();
        let mut files: Vec<Vec<Option<Kept>>> = Vec::new();
        for w in windows {
            let mut ws = Vec::new();
            for t in &w.tabs {
                let Some(text) = &t.text else {
                    ws.push(None);
                    continue;
                };
                let kept = match self.text_file(d, t, text) {
                    Ok(name) => {
                        let kept = Kept { rev: t.rev, name, disk: t.disk };
                        unlisted.insert(t.id, kept.clone());
                        Some(kept)
                    }
                    Err(error) => {
                        failed.get_or_insert_with(|| Failed { error, docs: Vec::new() }).docs.push(t.id);
                        self.last(t).filter(|k| d.join(&k.name).is_file()).cloned()
                    }
                };
                if let Some(kept) = &kept {
                    listed.insert(t.id, kept.clone());
                }
                ws.push(kept);
            }
            files.push(ws);
        }
        let named: HashSet<String> = files.iter().flatten().flatten().map(|k| k.name.clone()).collect();
        let list = render(windows, &files);
        if self.list.as_ref() != Some(&list) || !d.join("session").is_file() {
            let put = || vergence_config::write_private(&d.join("session"), list.as_bytes());
            // With no room for a list, the texts answered for go without one:
            // named still, but not there, they are read back as none. It may
            // be the room the list needs.
            let put_at_last = put().or_else(|e| if self.forget_settled(d, windows, &named) { put() } else { Err(e) });
            if let Err(error) = put_at_last {
                // What was made waits for the next try, less what it no longer needs.
                self.made.retain(|name| named.contains(name) || fs::remove_file(d.join(name)).is_err());
                self.unlisted = unlisted;
                let docs = windows.iter().flat_map(|w| &w.tabs).filter(|t| t.text.is_some()).map(|t| t.id).collect();
                return Err(Failed { error, docs });
            }
            self.list = Some(list);
            // The list on the disk before what the old one named goes.
            let _ = fs::File::open(d).and_then(|f| f.sync_all());
            for e in fs::read_dir(d).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("text-") && !named.contains(&name) {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        self.listed = listed;
        self.unlisted.clear();
        self.made.clear();
        self.settled.clear();
        failed.map_or(Ok(()), Err)
    }

    /// Removes the texts of the documents answered for, less any that another
    /// document may need: one the new list would name, one a window still to
    /// open was read from, one the list on the disk names for a document not
    /// answered for. Whether there was one.
    fn forget_settled(&mut self, d: &Path, windows: &[WindowSnap], named: &HashSet<String>) -> bool {
        let tabs = || windows.iter().flat_map(|w| &w.tabs);
        // Changed again since: not answered for any more.
        self.settled.retain(|(id, _)| !tabs().any(|t| t.id == *id && t.text.is_some()));
        let settled = |id: &u32| self.settled.iter().any(|(s, _)| s == id);
        let mut needed: HashSet<&String> = named.iter().collect();
        needed.extend(tabs().filter_map(|t| t.loaded.as_ref()).map(|k| &k.name));
        needed.extend(self.listed.iter().filter(|(id, _)| !settled(id)).map(|(_, k)| &k.name));
        let listed = self.settled.iter().filter_map(|(id, _)| self.listed.get(id)).map(|k| &k.name);
        let gone = listed.chain(self.settled.iter().filter_map(|(_, loaded)| loaded.as_ref()));
        // Each tried, not only the first.
        gone.filter(|name| !needed.contains(name)).filter(|name| fs::remove_file(d.join(name)).is_ok()).count() > 0
    }

    /// The document's text the list on the disk names, if it names one.
    fn last<'a>(&'a self, t: &'a TabSnap) -> Option<&'a Kept> {
        self.listed.get(&t.id).filter(|_| t.id != 0).or(t.loaded.as_ref())
    }

    /// The file `t`'s text is in, written if it is in none yet: one written
    /// already is not read again to find out.
    fn text_file(&mut self, d: &Path, t: &TabSnap, text: &str) -> std::io::Result<String> {
        let written = self.unlisted.get(&t.id).filter(|_| t.id != 0);
        if let Some(k) = [written, self.last(t)].into_iter().flatten().find(|k| k.rev == t.rev)
            && d.join(&k.name).is_file()
        {
            return Ok(k.name.clone());
        }
        let (name, there) = name_for(d, text);
        if !there {
            vergence_config::write_private(&d.join(&name), text.as_bytes())?;
            self.made.insert(name.clone());
        }
        Ok(name)
    }
}

/// How long the last window waits for what is kept to be written before it
/// goes, for a disk that is slow to answer. An exit gives the apps 8 s to close,
/// the time its questions are open counted in: with a disk that never answers
/// it goes on only if the last answer came in the first two, and else stops,
/// saying that Edit did not close.
pub const LAST_WAIT: Duration = Duration::from_secs(6);

/// How long after a try that failed there is another, and how long it has to go
/// on before the window says so: a failure the next try mends is not worth it.
pub const RETRY: Duration = Duration::from_secs(3);

/// Unsaved work that is not being kept.
pub struct Failing {
    since: Instant,
    /// Since `RETRY` ago or longer.
    lasting: bool,
    last: Failed,
}

/// Writes what is kept on a thread of its own: waiting for the disk to have it
/// is felt in the typing. The newest snapshot is the one written; the thread
/// sleeps until there is one.
pub struct Keeper {
    dir: Option<PathBuf>,
    work: Arc<(Mutex<Work>, Condvar)>,
}

#[derive(Default)]
struct Work {
    next: Option<Vec<WindowSnap>>,
    /// Answered for, up to `next`.
    settled: Vec<Settled>,
    /// The thread is there, and it is writing.
    started: bool,
    writing: bool,
    /// How long it is waited for, from the first wait on: a second one has only
    /// what that left. None once all is written.
    until: Option<Instant>,
    stop: bool,
    failing: Option<Failing>,
    /// Told when a try failed, and when one worked again.
    tell: Option<Box<dyn Fn() + Send>>,
}

fn lock(work: &Mutex<Work>) -> MutexGuard<'_, Work> {
    work.lock().unwrap_or_else(|e| e.into_inner())
}

impl Keeper {
    pub fn new(dir: Option<PathBuf>) -> Keeper {
        Keeper { dir, work: Arc::default() }
    }

    /// Has `windows` written, in place of any given before and not begun, and
    /// the texts of the documents answered for since the last call forgotten.
    pub fn save(&self, windows: Vec<WindowSnap>, settled: Vec<Settled>, tell: impl Fn() + Send + 'static) {
        let mut w = lock(&self.work.0);
        w.next = Some(windows);
        w.settled.extend(settled);
        w.tell = Some(Box::new(tell));
        if !w.started {
            let (work, store) = (self.work.clone(), Store::new(self.dir.clone()));
            let made = std::thread::Builder::new().name("keep".into()).spawn(move || write_on(&work, store));
            w.started = made.is_ok();
        }
        self.work.1.notify_all();
    }

    /// Whether the last try left unsaved work not kept: it is to be tried
    /// again. With none, the next change is soon enough.
    pub fn failing(&self) -> bool {
        lock(&self.work.0).failing.as_ref().is_some_and(|f| !f.last.docs.is_empty())
    }

    /// Why unsaved work is not being kept and which documents' it is, once
    /// that has gone on long enough to say.
    pub fn not_kept(&self) -> Option<(String, Vec<u32>)> {
        let w = lock(&self.work.0);
        let f = w.failing.as_ref().filter(|f| f.lasting)?;
        Some((vergence_widgets::words::io_write_problem(&f.last.error), f.last.docs.clone()))
    }

    /// A failure as if it had begun long ago.
    #[cfg(test)]
    pub fn failing_for_long(&self) {
        if let Some(f) = &mut lock(&self.work.0).failing {
            f.since -= RETRY;
        }
    }

    /// Waits until all of it is written, `limit` at most, any wait before it
    /// for the same counted in.
    pub fn wait(&self, limit: Duration) {
        let unwritten = |w: &mut Work| w.next.is_some() || w.writing;
        let mut w = lock(&self.work.0);
        if !unwritten(&mut w) {
            return;
        }
        let now = Instant::now();
        let left = w.until.get_or_insert(now + limit).saturating_duration_since(now);
        drop(self.work.1.wait_timeout_while(w, left, unwritten));
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        lock(&self.work.0).stop = true;
        self.work.1.notify_all();
    }
}

/// The keeper's thread, until it is dropped.
fn write_on((work, told): &(Mutex<Work>, Condvar), mut store: Store) {
    let mut w = lock(work);
    loop {
        if let Some(windows) = w.next.take() {
            w.writing = true;
            store.settle(std::mem::take(&mut w.settled));
            drop(w);
            let done = store.save(&windows);
            drop(windows);
            w = lock(work);
            w.writing = false;
            if w.next.is_none() {
                w.until = None;
            }
            let before = w.failing.take();
            let told_of = before.is_some() || done.is_err();
            w.failing = done.err().map(|last| {
                let since = before.map_or_else(Instant::now, |f| f.since);
                Failing { since, lasting: since.elapsed() >= RETRY, last }
            });
            if let Some(tell) = w.tell.as_ref().filter(|_| told_of) {
                tell();
            }
            told.notify_all();
        } else if w.stop {
            return;
        } else {
            w = told.wait(w).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// The file a text is kept in, named by what it holds, and whether it is
/// there already (another document's, or one left from before).
pub(crate) fn name_for(d: &Path, text: &str) -> (String, bool) {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    let hash = h.finish();
    let mut n = 0;
    loop {
        let name = format!("text-{hash:016x}-{n}");
        match fs::read(d.join(&name)) {
            Ok(there) if there == text.as_bytes() => return (name, true),
            // Another text of the same hash.
            Ok(_) => n += 1,
            Err(_) => return (name, false),
        }
    }
}

/// What was kept, read back.
#[derive(Debug, Default)]
pub struct Loaded {
    pub windows: Vec<WindowSnap>,
    /// What could not be read, and is put aside.
    pub unread: Vec<Unread>,
}

/// A file of what was kept that could not be read.
#[derive(Debug)]
pub struct Unread {
    /// The document whose text it is (its path, its number while untitled);
    /// None: the list of them all, or a text no list names.
    pub of: Option<(Option<PathBuf>, u32)>,
    /// Where it is now.
    pub at: PathBuf,
}

pub fn load() -> Loaded {
    let mut unread = Vec::new();
    let dir = dir();
    if let Some(d) = &dir {
        // Copies of the person's work, which nothing else would remove.
        vergence_config::remove_unfinished(d, |file| file == "session" || file.starts_with("text-"));
    }
    let windows = dir.map(|d| load_from(&d, &mut unread)).unwrap_or_default();
    Loaded { windows, unread }
}

fn load_from(d: &Path, unread: &mut Vec<Unread>) -> Vec<WindowSnap> {
    let Some(text) = read_kept(d, "session", None, unread) else {
        // The texts it named are no one's now: with a list there, or none at all.
        if !d.join("session").exists() {
            for e in fs::read_dir(d).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("text-") && !name.ends_with(".part") {
                    put_aside(d, &name, None, unread);
                }
            }
        }
        return Vec::new();
    };
    parse(&text, d, unread)
}

/// A file of what is kept. One that is there but cannot be read (the disk
/// failed, it is damaged) is put aside, for the person to look at: it may be
/// the only copy of their work, and the next list would have it removed.
fn read_kept(d: &Path, name: &str, of: Option<(Option<PathBuf>, u32)>, unread: &mut Vec<Unread>) -> Option<String> {
    match fs::read_to_string(d.join(name)) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            put_aside(d, name, of, unread);
            eprintln!("vergence-edit: unsaved work could not be read ({e}): {name}");
            None
        }
    }
}

/// Moves a file of what is kept to a name nothing here reads or removes. Where
/// it cannot be moved it cannot be removed either, and stays.
fn put_aside(d: &Path, name: &str, of: Option<(Option<PathBuf>, u32)>, unread: &mut Vec<Unread>) {
    let free = (1..1000).map(|n| d.join(format!("unread-{n}-{name}"))).find(|p| fs::symlink_metadata(p).is_err());
    let moved = free.filter(|to| fs::rename(d.join(name), to).is_ok());
    unread.push(Unread { of, at: moved.unwrap_or_else(|| d.join(name)) });
}

fn parse(text: &str, d: &Path, unread: &mut Vec<Unread>) -> Vec<WindowSnap> {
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
                if let Some(k) = &mut t.loaded {
                    k.disk = t.disk;
                }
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
            let path = (!f[4].is_empty() && f[4].starts_with('/')).then(|| PathBuf::from(f[4]));
            let untitled = f[0].parse().unwrap_or(1);
            // Only a text file of our own naming, in our own folder.
            let text = (f[3] != "-" && f[3].starts_with("text-") && !f[3].contains('/'))
                .then(|| read_kept(d, f[3], Some((path.clone(), untitled)), unread))
                .flatten();
            let loaded = text.is_some().then(|| Kept { name: f[3].into(), ..Kept::default() });
            w.tabs.push(TabSnap {
                id: 0,
                rev: 0,
                loaded,
                untitled,
                caret: (f[1].parse().unwrap_or(0), f[2].parse().unwrap_or(0)),
                text: text.map(Arc::from),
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

    /// A write of `text` that fails, as on a full disk: its place is taken.
    fn no_room_for(d: &Path, text: &str) {
        fs::create_dir(d.join(name_for(d, text).0)).unwrap();
    }

    /// An untitled document's window.
    fn one(id: u32, rev: u64, text: Option<&str>) -> WindowSnap {
        let tab = TabSnap { id, rev, untitled: id, text: text.map(Arc::from), ..TabSnap::default() };
        WindowSnap { token: format!("w{id}"), tabs: vec![tab], ..WindowSnap::default() }
    }

    /// Every window's texts, read back.
    fn texts() -> Vec<Option<String>> {
        load().windows.iter().flat_map(|w| &w.tabs).map(|t| t.text.as_deref().map(String::from)).collect()
    }

    fn text_files(d: &Path) -> Vec<String> {
        let names = fs::read_dir(d).unwrap().flatten().filter(|e| e.path().is_file());
        let mut names: Vec<String> = names.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.retain(|n| n != "session");
        names.sort();
        names
    }

    #[test]
    fn a_text_that_cannot_be_written_stays_as_it_was_and_the_others_go_on() {
        let d = dir().unwrap();
        let mut s = Store::new(Some(d.clone()));
        let some = |t: &str| Some(t.to_string());
        let mut first = one(1, 1, Some("kept before"));
        let old = Some(Some((UNIX_EPOCH + Duration::new(1_790_000_000, 5), 11)));
        first.tabs[0].path = Some("/home/x/a.txt".into());
        first.tabs[0].disk = old;
        s.save(&[first.clone(), one(2, 1, Some("this too")), one(3, 1, Some("thrown away"))]).unwrap();
        no_room_for(&d, "longer now");
        first.tabs[0].text = Some("longer now".into());
        first.tabs[0].rev = 2;
        first.tabs[0].disk = Some(None);
        let failed = s.save(&[first.clone(), one(2, 2, Some("changed")), one(3, 1, None)]).unwrap_err();
        assert_eq!(failed.docs, [1]);
        assert_eq!(texts(), [some("kept before"), some("changed"), None], "an answer given is kept too");
        assert_eq!(load().windows[0].tabs[0].disk, old, "with the file it was made from");
        assert_eq!(text_files(&d).len(), 2, "nothing half made");
        // Read back by the next start and changed there, still no room.
        let mut s = Store::new(Some(d.clone()));
        first.tabs[0].loaded = load().windows[0].tabs[0].loaded.clone();
        assert!(s.save(&[first.clone()]).is_err());
        assert_eq!(texts(), [some("kept before")]);
        // Room again.
        fs::remove_dir(d.join(name_for(&d, "longer now").0)).unwrap();
        s.save(&[first]).unwrap();
        assert_eq!(texts(), [some("longer now")]);
        assert_eq!(text_files(&d).len(), 1);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_list_that_cannot_be_written_leaves_everything_and_writes_no_text_twice() {
        let d = dir().unwrap();
        let mut s = Store::new(Some(d.clone()));
        s.save(&[one(1, 1, Some("kept before"))]).unwrap();
        let list = fs::read(d.join("session")).unwrap();
        fs::remove_file(d.join("session")).unwrap();
        fs::create_dir(d.join("session")).unwrap();
        let made = |t: &str| {
            use std::os::unix::fs::MetadataExt;
            fs::metadata(d.join(name_for(&d, t).0)).map(|m| m.ino()).ok()
        };
        s.save(&[one(1, 2, Some("newer"))]).unwrap_err();
        let first = made("newer").expect("written");
        s.save(&[one(1, 2, Some("newer"))]).unwrap_err();
        assert_eq!(made("newer"), Some(first), "not written again");
        s.save(&[one(1, 3, Some("newest"))]).unwrap_err();
        assert_eq!((made("newer"), text_files(&d).len()), (None, 2), "what is not needed any more goes");
        fs::remove_dir(d.join("session")).unwrap();
        fs::write(d.join("session"), list).unwrap();
        assert_eq!(texts(), [Some("kept before".to_string())]);
        s.save(&[one(1, 3, Some("newest"))]).unwrap();
        assert_eq!((texts(), text_files(&d).len()), (vec![Some("newest".to_string())], 1));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_cannot_be_read_is_put_aside_not_removed() {
        let d = dir().unwrap();
        let mut s = Store::new(Some(d.clone()));
        s.save(&[one(1, 1, Some("whole")), one(2, 1, Some("damaged"))]).unwrap();
        let bad = name_for(&d, "damaged").0;
        fs::write(d.join(&bad), b"dam\xffged").unwrap();
        let Loaded { windows: back, unread } = load();
        assert_eq!(unread[0].of, Some((None, 2)));
        assert_eq!(unread[0].at, d.join(format!("unread-1-{bad}")));
        assert_eq!((back.len(), back[1].tabs[0].text.is_none()), (2, true));
        Store::new(Some(d.clone())).save(&back).unwrap();
        assert_eq!(fs::read(d.join(format!("unread-1-{bad}"))).unwrap(), b"dam\xffged");
        // The list itself: the texts it named go aside with it.
        let whole = name_for(&d, "whole").0;
        fs::write(d.join("session"), b"window \xff\n").unwrap();
        assert!(load().windows.is_empty());
        let mut s = Store::new(Some(d.clone()));
        s.save(&[one(1, 1, Some("new"))]).unwrap();
        // Nothing to keep any more, said by a store that wrote no list yet.
        Store::new(Some(d.clone())).save(&[]).unwrap();
        assert!(load().windows.is_empty());
        assert_eq!(fs::read(d.join("unread-1-session")).unwrap(), b"window \xff\n");
        assert_eq!(fs::read(d.join(format!("unread-1-{whole}"))).unwrap(), b"whole");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_disk_that_never_answers_holds_up_nothing_for_long() {
        let d = dir().unwrap();
        fs::create_dir_all(&d).unwrap();
        // Reading a pipe no one writes to waits as a dead disk does.
        let pipe = d.join(name_for(&d, "stuck").0);
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let keeper = Keeper::new(Some(d.clone()));
        let start = Instant::now();
        keeper.save(vec![one(1, 1, Some("stuck"))], Vec::new(), || {});
        keeper.wait(Duration::from_millis(100));
        assert!(start.elapsed() >= Duration::from_millis(100), "waited for");
        keeper.save(vec![one(1, 2, Some("typed since"))], Vec::new(), || {});
        keeper.save(vec![one(1, 3, Some("and more"))], Vec::new(), || {});
        keeper.wait(Duration::from_secs(60));
        assert!(start.elapsed() < Duration::from_secs(20), "not a second time");
        // It answers: the newest is written.
        drop(fs::OpenOptions::new().write(true).open(&pipe).unwrap());
        while lock(&keeper.work.0).until.is_some() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(texts(), [Some("and more".to_string())]);
        fs::remove_dir_all(&d).unwrap();
    }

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
                    id: 0,
                    rev: 0,
                    loaded: None,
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
                    id: 0,
                    rev: 0,
                    loaded: None,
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
        let files = |w: &WindowSnap| -> Vec<Option<Kept>> {
            let kept = |t: &TabSnap| Kept { rev: 0, name: "text-1".into(), disk: t.disk };
            w.tabs.iter().map(|t| t.text.is_some().then(|| kept(t))).collect()
        };
        let text = render(&windows, &[files(&windows[0])]);
        let mut back = parse(&text, &d, &mut Vec::new());
        assert_eq!(back[0].tabs[1].loaded, files(&windows[0])[1], "and the file it came from");
        back[0].tabs.iter_mut().for_each(|t| t.loaded = None);
        assert_eq!(back, windows);
        // Junk, and a text file outside the folder, are passed over.
        let bad = "tab 1\t0\t0\t-\t/x\nwindow t\ntab 1\t0\t0\t../../etc/passwd\t\ntab short\nwindow u\nfront 9\n";
        let w = parse(bad, &d, &mut Vec::new());
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].tabs.len(), 1);
        assert_eq!(w[0].tabs[0].text, None);
        fs::remove_dir_all(&d).unwrap();
    }
}
