//! Files copied on one computer and pasted on another (remote files
//! milestone 1). A copy offers, beside its text, the files themselves; a
//! paste of one made elsewhere asks for the list of them, then, once any
//! question about names is answered, for their contents, which are made here
//! by vergence-archive's rules (receive.rs). What carries them between the
//! two computers is not known here.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufReader, BufWriter, Read};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vergence_archive::stream::{self, Header, Kind, Message};
use vergence_archive::{receive, send, unpack};
use vergence_protocol::window::{COPY_FILES, COPY_FILES_CUT, COPY_FILES_LIST};
use vergence_widgets::{Window, files};

use crate::{Ask, Viewer, archive, clip, ops, report};

/// The items of a copy made elsewhere, and the size of all in each.
pub(crate) type List = Vec<(OsString, u64)>;

/// The most items a list may name, and how long it may take: large folders
/// are measured for it.
const MOST_ITEMS: usize = 100_000;
const LIST_WAIT: Duration = Duration::from_secs(60);
/// What may come past the sizes listed: a file may have grown since.
const SLACK: u64 = 64 << 20;

/// The most copies and lists written at a time: whoever asks may ask again
/// and never read.
const MOST_OUT: usize = 8;
static OUT: AtomicUsize = AtomicUsize::new(0);

/// How much of a name from the other computer is shown.
const NAME: usize = 60;

const GONE: &str = "These files are not to be had any more: copy them again.";
const KEPT: &str = "They were copied, not moved: the originals are still on the other computer.";

/// A paste from another computer, as far as it is.
pub(crate) enum Far {
    /// The list was asked for. The answer: None inside if none came.
    Listing {
        dir: PathBuf,
        at: Instant,
        answer: Arc<Mutex<Option<Option<List>>>>,
    },
    /// To be asked for, then on its way.
    Agreed {
        dir: PathBuf,
        list: List,
        clash: ops::Clash,
    },
    Coming {
        dir: PathBuf,
        list: List,
        clash: ops::Clash,
    },
}

/// The kinds a copy of files is offered in beside its text.
pub(crate) fn kinds(cut: bool) -> Vec<String> {
    let mut k = vec![COPY_FILES.to_string(), COPY_FILES_LIST.to_string()];
    k.extend(cut.then(|| COPY_FILES_CUT.to_string()));
    k
}

/// What was copied written to `pipe`, as the kind asked for.
pub(crate) fn give(kind: &str, pipe: OwnedFd) {
    let list = kind == COPY_FILES_LIST;
    if !list && kind != COPY_FILES {
        return;
    }
    // (Used up by a paste of what was cut: nothing, which the other end says.)
    let Some((items, _)) = clip::get() else { return };
    /// One of those at a time, until it is dropped.
    struct One;
    impl Drop for One {
        fn drop(&mut self) {
            OUT.fetch_sub(1, Ordering::Relaxed);
        }
    }
    let before = OUT.fetch_add(1, Ordering::Relaxed);
    let one = One;
    if before >= MOST_OUT {
        return;
    }
    let _ = std::thread::Builder::new().name("files out".into()).spawn(move || {
        let _one = one;
        let mut w = BufWriter::with_capacity(1 << 18, std::fs::File::from(pipe));
        // An error is the reader's, who went away.
        let _ = if list { write_list(&items, &mut w) } else { send::send(&items, &mut w, &AtomicBool::new(false)) }
            .and_then(|()| io::Write::flush(&mut w));
    });
}

pub(crate) fn write_list(items: &[PathBuf], w: &mut impl io::Write) -> io::Result<()> {
    for p in items {
        let Some(name) = p.file_name() else { continue };
        let kind = if p.is_dir() { Kind::Dir } else { Kind::File };
        let name = name.as_bytes().to_vec();
        let size = Some(ops::tree_size(p));
        stream::write_entry(w, &Header { kind, perm: 0, mtime: 0, size, name, link: Vec::new() })?;
    }
    stream::write_end(w)
}

/// A name from the other computer as it is shown here.
fn shown(name: &OsStr) -> String {
    vergence_types::plain(&name.to_string_lossy(), NAME)
}

/// The items among `list` that are hidden here, for the question about them.
/// FileView would not show that they came, and some are run or obeyed with no
/// word (a shell's startup files): the other computer names what is copied.
fn hidden(list: &List) -> Vec<String> {
    list.iter().filter(|(n, _)| n.as_bytes().starts_with(b".")).map(|(n, _)| shown(n)).collect()
}

/// The question about them, and what it is about.
pub(crate) fn hidden_words(names: &[String], all: bool) -> (String, String) {
    let first = names.iter().take(3).map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(3);
    let named = if more == 0 { first } else { format!("{first} and {more} more") };
    let is = if names.len() == 1 { "is a hidden item" } else { "are hidden items" };
    let asks = if all { "Copy anyway?" } else { "Copy them too?" };
    let asks = if names.len() == 1 && !all { "Copy it too?" } else { asks };
    (format!("{named} {is}. {asks}"), "FileView does not show hidden items, and some change how programs start.".into())
}

fn read_list(r: &mut impl Read) -> Option<List> {
    let (mut out, mut came) = (List::new(), 0);
    loop {
        match stream::read_message(r).ok()? {
            Message::Entry(h) if came < MOST_ITEMS => {
                came += 1;
                let one = h.name.len() <= 255
                    && !h.name.is_empty()
                    && !h.name.contains(&b'/')
                    && h.name != b"."
                    && h.name != b"..";
                out.extend(one.then(|| (OsString::from_vec(h.name), h.size.unwrap_or(0))));
            }
            Message::End => return (!out.is_empty()).then_some(out),
            _ => return None,
        }
    }
}

/// A pipe whose reads end when `stop` is set, however long nothing comes.
struct Patient {
    from: std::fs::File,
    stop: Arc<AtomicBool>,
}

impl Read for Patient {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(io::Error::other("stopped"));
            }
            let ready = vergence_protocol::sock::poll_readable(
                &[Some(self.from.as_raw_fd())],
                Some(Duration::from_millis(200)),
            )?;
            if ready[0] {
                return self.from.read(b);
            }
        }
    }
}

/// Where what comes goes, by the answer about names.
struct Put<'a> {
    dir: &'a Path,
    clash: ops::Clash,
    names: HashSet<&'a OsStr>,
    progress: &'a ops::Progress,
    replaced: Vec<(PathBuf, PathBuf)>,
}

impl receive::Places for Put<'_> {
    fn wanted(&mut self, name: &OsStr) -> bool {
        *self.progress.now.lock().unwrap_or_else(|e| e.into_inner()) = shown(name);
        let taken = self.dir.join(name).symlink_metadata().is_ok();
        self.names.contains(name) && !(taken && self.clash == ops::Clash::Skip)
    }

    fn place(&mut self, whole: &Path, name: &OsStr) -> io::Result<PathBuf> {
        let there = |p: &Path| p.symlink_metadata().is_ok();
        let to = self.dir.join(name);
        if !there(&to) || self.clash != ops::Clash::Replace {
            let to = ops::free_place(self.dir, name, there);
            return ops::named(whole, &to).map(|()| to);
        }
        let (old, left) = ops::trash_at_home(&to, self.progress)?;
        let r = left.map_or(Ok(()), Err).and_then(|()| ops::named(whole, &to));
        // Nothing took its place: back it goes.
        if r.is_err() && !there(&to) && ops::restore(&old, &ops::Progress::default()).is_ok() {
            return r.map(|()| to);
        }
        self.replaced.push((to.clone(), old));
        r.map(|()| to)
    }
}

/// The worker's whole paste of what comes from `pipe`.
fn run(
    pipe: OwnedFd,
    dir: &Path,
    list: &List,
    clash: ops::Clash,
    cut: bool,
    strip: &Arc<ops::Progress>,
) -> (ops::Done, Option<String>) {
    let total = list.iter().fold(0u64, |t, (_, n)| t.saturating_add(*n));
    if let Some(free) = crate::drives::df_free(dir).filter(|f| *f < total) {
        let (need, free) = (files::size_words(total), files::size_words(free));
        return (ops::Done::nothing(), Some(format!("There is not enough room: {need} to copy, {free} free.")));
    }
    strip.total.store(total.max(1), Ordering::Relaxed);
    let work = Arc::new(unpack::Progress::default());
    let running = archive::Ends(Arc::new(AtomicBool::new(true)));
    archive::mirror(strip.clone(), work.clone(), running.0.clone());
    let mut from = BufReader::with_capacity(1 << 18, Patient { from: pipe.into(), stop: work.stop.clone() });
    let names = list.iter().map(|(n, _)| n.as_os_str()).collect();
    let mut put = Put { dir, clash, names, progress: strip, replaced: Vec::new() };
    let most = total.saturating_add(total / 10).saturating_add(SLACK);
    let got = receive::receive(&mut from, dir, most, &mut put, &work);
    let words = match (&got.error, got.left.first()) {
        (Some(unpack::Error::Stopped), _) => Some("Stopped.".into()),
        (Some(unpack::Error::Io(e)), _) if e.kind() == io::ErrorKind::StorageFull => {
            Some("The disk is full. What had come whole is here.".into())
        }
        (Some(e), _) => Some(format!("Not everything was copied: {e}. What had come whole is here.")),
        (None, Some((name, why))) => {
            let more = got.left_count - 1;
            let more = if more == 0 { String::new() } else { format!(" (and {more} more)") };
            Some(format!("“{}” was not all copied: {why}{more}.", shown(name)))
        }
        (None, None) => (cut && !got.made.is_empty()).then(|| KEPT.into()),
    };
    let done = ops::Done::Copied(got.made);
    (if put.replaced.is_empty() { done } else { ops::Done::Replaced(Box::new(done), put.replaced) }, words)
}

impl Viewer {
    /// A paste into `dir` of what was copied on another computer: the list
    /// of it asked for first.
    pub(crate) fn far_paste(&mut self, dir: PathBuf, window: &mut Window) {
        if !self.clip_kinds.iter().any(|k| k == COPY_FILES_LIST) {
            self.notice = Some(clip::ELSEWHERE.into());
        } else if self.occupied() {
            self.notice = Some("A copy is still going on.".into());
        } else {
            self.notice = None;
            self.far = Some(Far::Listing { dir, at: Instant::now(), answer: Arc::default() });
            window.paste_as(COPY_FILES_LIST);
        }
    }

    /// The question about hidden items was answered: `too`, or only the rest.
    pub(crate) fn far_hidden(&mut self, dir: PathBuf, mut list: List, too: bool) {
        if !too {
            list.retain(|(n, _)| !n.as_bytes().starts_with(b"."));
        }
        if !list.is_empty() {
            self.far_names(dir, list);
        }
    }

    /// What is to come is settled: names taken here are asked about.
    fn far_names(&mut self, dir: PathBuf, list: List) {
        let taken = |n: &OsString| dir.join(n).symlink_metadata().is_ok();
        let names: Vec<String> = list.iter().filter(|(n, _)| taken(n)).map(|(n, _)| shown(n)).collect();
        if names.is_empty() {
            self.far_agreed(dir, list, ops::Clash::KeepBoth);
        } else {
            self.ask = Some(Ask::ClashFar { list, dir, names });
        }
    }

    /// The question about names was answered.
    pub(crate) fn far_agreed(&mut self, dir: PathBuf, list: List, clash: ops::Clash) {
        self.far = Some(Far::Agreed { dir, list, clash });
    }

    /// What was asked for of it comes from `pipe`, or is not to be had.
    pub(crate) fn far_comes(&mut self, kind: &str, pipe: Option<OwnedFd>) {
        let Some(pipe) = pipe else {
            self.far = None;
            self.notice = Some(GONE.into());
            return;
        };
        match self.far.take() {
            Some(Far::Listing { dir, at, answer }) if kind == COPY_FILES_LIST => {
                let (into, waker) = (answer.clone(), self.waker.clone());
                let _ = std::thread::Builder::new().name("files listed".into()).spawn(move || {
                    let list = read_list(&mut BufReader::new(std::fs::File::from(pipe)));
                    *into.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
                    if let Some(w) = waker {
                        w.wake();
                    }
                });
                self.far = Some(Far::Listing { dir, at, answer });
            }
            Some(Far::Coming { dir, list, clash }) if kind == COPY_FILES => {
                if self.occupied() {
                    self.notice = Some("A copy is still going on.".into());
                    return;
                }
                let cut = self.clip_kinds.iter().any(|k| k == COPY_FILES_CUT);
                self.lands(list.iter().map(|(n, _)| dir.join(n)).collect());
                let words = format!("Copying {} item{}", list.len(), if list.len() == 1 { "" } else { "s" });
                let about = report::About {
                    title: if let [(one, _)] = &list[..] { shown(one) } else { format!("{} items", list.len()) },
                    way: format!("Copying from another computer to {}", dir.file_name().unwrap_or_default().display()),
                    into: Some(dir.clone()),
                    pauses: false,
                };
                self.start_job(words, about, move |p| run(pipe, &dir, &list, clash, cut, p));
            }
            other => self.far = other,
        }
    }

    /// The paste goes on as far as it can: true if something changed.
    pub(crate) fn far_goes_on(&mut self, window: &mut Window) -> bool {
        let mut changed = false;
        if let Some(Far::Listing { at, answer, .. }) = &self.far {
            let late = at.elapsed() >= LIST_WAIT;
            let answered = answer.lock().unwrap_or_else(|e| e.into_inner()).take();
            if answered.is_none() && !late {
                return false;
            }
            let Some(Far::Listing { dir, .. }) = self.far.take() else { return false };
            changed = true;
            match answered.flatten().filter(|_| !late) {
                None => self.notice = Some(GONE.into()),
                Some(list) => {
                    let names = hidden(&list);
                    if names.is_empty() {
                        self.far_names(dir, list);
                    } else {
                        self.ask = Some(Ask::HiddenFar { list, dir, names });
                    }
                }
            }
        }
        if matches!(self.far, Some(Far::Agreed { .. }))
            && let Some(Far::Agreed { dir, list, clash }) = self.far.take()
        {
            self.far = Some(Far::Coming { dir, list, clash });
            window.paste_as(COPY_FILES);
            changed = true;
        }
        changed
    }
}
