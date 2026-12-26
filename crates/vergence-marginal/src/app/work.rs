//! The window's long work, off its thread: reading a library, decoding art,
//! Write and Undo. Each answer comes back as mail ([`Event`]) and the window
//! is woken to read it, so the window never stops answering (the way every
//! Vergence app does long work). Two threads: one reads the library (a new
//! library stops it), the other decodes pictures and writes, so a cover
//! shows while a large library is still being read.
//!
//! Pictures from the files and beside them are decoded in the confined
//! helpers (Hymie's for a file's own art, vergence-decode's for cover.jpg),
//! never in this process (APP-16).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use vergence_marginal::album::Album;
use vergence_marginal::change::Change;
use vergence_marginal::{library, write};
use vergence_scene::Image;
use vergence_widgets::Waker;

/// A picture to show: a file beside the tracks, or a track's own cover.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Art {
    File(PathBuf),
    Embedded(PathBuf),
}

/// Pictures are decoded at least this large on each side: the art column's
/// width at scale 2, so they stay sharp there.
pub const ART_PX: u32 = 600;

pub enum Event {
    /// A library's folders were listed: how many albums it will have.
    Listed {
        generation: u64,
        total: usize,
    },
    Album {
        generation: u64,
        album: Box<Album>,
    },
    /// A library has been read whole.
    Read {
        generation: u64,
    },
    Art {
        art: Art,
        image: Option<Arc<Image>>,
    },
    /// Write or Undo ended: what could not be done, and each album touched, read again.
    Written {
        undo: bool,
        problems: Vec<(String, String)>,
        albums: Vec<Album>,
        /// What Undo left because it was changed since, or is gone: the window offers to skip it.
        refused: Option<Refused>,
    },
    /// What an Undo left was skipped, or why not.
    Skipped {
        refused: Refused,
        problem: Option<String>,
    },
    /// The backups: their size in bytes, the writes kept, whether one can be undone.
    Backups {
        bytes: u64,
        writes: usize,
        undoable: bool,
    },
}

/// The files of a write that Undo leaves as they are, changed since that write
/// or gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub folder: PathBuf,
    pub files: Vec<PathBuf>,
    /// How many of them are gone.
    pub gone: usize,
    pub then: Then,
}

/// What Undo takes back once those files are skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// The write made before.
    Older,
    /// What else of the same write could not be undone yet.
    Rest,
    Nothing,
}

/// A name as the question shows it: a long one without its middle, as the
/// question's window does not grow with its words.
fn short(p: Option<&Path>) -> String {
    let name = p.and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
    let c: Vec<char> = name.chars().collect();
    if c.len() <= 30 {
        return name;
    }
    let part = |c: &[char]| c.iter().collect::<String>();
    format!("{}…{}", part(&c[..18]), part(&c[c.len() - 11..]))
}

impl Refused {
    /// The files: one with its folder, or one and how many more.
    fn names(&self) -> String {
        let name = short(self.files.first().map(PathBuf::as_path));
        match self.files.len() {
            1 => format!("“{name}” in “{}”", short(self.files[0].parent())),
            n => format!("“{name}” and {} more", n.saturating_sub(1)),
        }
    }

    /// What Undo does once they are skipped.
    fn then(&self) -> &'static str {
        match self.then {
            Then::Older => "Undo goes on to the older write.",
            Then::Rest => "Undo goes on with the rest of that write.",
            Then::Nothing => "there is no older write to undo.",
        }
    }

    /// The question and what is said under it.
    pub fn question(&self) -> (String, String) {
        let names = self.names();
        let then = self.then();
        if self.files.len() == 1 {
            // Its drive may be out: Skip would then give up more than the person means to.
            let why = if self.gone > 0 {
                "It is gone: moved, deleted, or its drive is out."
            } else {
                "It changed after the write, so Undo leaves it as it is."
            };
            let detail = format!("{why} After Skip, {then}");
            (format!("Skip {names}?"), detail)
        } else {
            let why = match self.gone {
                0 => "changed after the write, so Undo leaves them as they are.",
                n if n == self.files.len() => "are gone: moved, deleted, or their drive is out.",
                _ => "changed after the write or are gone.",
            };
            let detail = format!("{names} {why} After Skip, {then}");
            (format!("Skip {} files?", self.files.len()), detail)
        }
    }

    /// Said once they are skipped.
    pub fn skipped(&self) -> String {
        let left = match (self.files.len(), self.gone) {
            (1, 0) => "is left as it is",
            (1, _) => "is gone",
            (n, gone) if gone == n => "are gone",
            _ => "are left as they are",
        };
        format!("Skipped: {} {left}. Now {}", self.names(), self.then())
    }
}

enum Job {
    Art(Art),
    Write(Vec<Change>),
    Undo,
    Skip(Refused),
    Backups,
}

pub struct Work {
    mail: Receiver<Event>,
    scan: Sender<(PathBuf, u64)>,
    jobs: Sender<Job>,
    generation: Arc<AtomicU64>,
}

impl Work {
    pub fn start(waker: Waker) -> Work {
        let (to_window, mail) = channel();
        let generation = Arc::new(AtomicU64::new(0));
        let (scan, scans) = channel::<(PathBuf, u64)>();
        let (jobs, jobs_in) = channel::<Job>();
        {
            let (out, waker, generation) = (to_window.clone(), waker.clone(), generation.clone());
            std::thread::spawn(move || reader(scans, out, waker, generation));
        }
        std::thread::spawn(move || worker(jobs_in, to_window, waker));
        Work { mail, scan, jobs, generation }
    }

    /// Reads a library; one being read is stopped. The answer's generation
    /// tells it from an earlier library's.
    pub fn read(&self, root: &Path) -> u64 {
        let g = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.scan.send((root.to_path_buf(), g));
        g
    }

    pub fn art(&self, art: Art) {
        let _ = self.jobs.send(Job::Art(art));
    }

    pub fn write(&self, changes: Vec<Change>) {
        let _ = self.jobs.send(Job::Write(changes));
    }

    pub fn undo(&self) {
        let _ = self.jobs.send(Job::Undo);
    }

    pub fn skip(&self, refused: Refused) {
        let _ = self.jobs.send(Job::Skip(refused));
    }

    pub fn backups(&self) {
        let _ = self.jobs.send(Job::Backups);
    }

    pub fn mail(&self) -> impl Iterator<Item = Event> + '_ {
        self.mail.try_iter()
    }
}

fn scanner() -> Option<vergence_hymie::helper::Scanner> {
    vergence_hymie::helper::Scanner::new().ok()
}

fn reader(scans: Receiver<(PathBuf, u64)>, out: Sender<Event>, waker: Waker, generation: Arc<AtomicU64>) {
    let mut hymie = scanner();
    while let Ok((root, g)) = scans.recv() {
        let stale = || generation.load(Ordering::SeqCst) != g;
        if stale() {
            continue;
        }
        let folders = library::album_folders(&root, &stale);
        let _ = out.send(Event::Listed { generation: g, total: folders.len() });
        waker.wake();
        for f in folders {
            if stale() {
                break;
            }
            let album = read_album(&f, &mut hymie);
            let _ = out.send(Event::Album { generation: g, album: Box::new(album) });
            waker.wake();
        }
        if !stale() {
            let _ = out.send(Event::Read { generation: g });
            waker.wake();
        }
    }
}

fn read_album(folder: &Path, hymie: &mut Option<vergence_hymie::helper::Scanner>) -> Album {
    match hymie.as_mut() {
        Some(s) => library::read_album(folder, s),
        None => library::read_album(folder, &mut library::NoLengths),
    }
}

/// The albums a Write or an Undo touched, read again. One whose reading meets a
/// fault (a panic) stays as the window has it: the answer still goes out.
fn read_again(folders: &[PathBuf], hymie: &mut Option<vergence_hymie::helper::Scanner>) -> Vec<Album> {
    folders
        .iter()
        .filter_map(|f| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read_album(f, hymie))).ok())
        .collect()
}

fn worker(jobs: Receiver<Job>, out: Sender<Event>, waker: Waker) {
    let hymie = Mutex::new(scanner());
    let mut lengths = scanner();
    while let Ok(job) = jobs.recv() {
        let event = match job {
            Job::Art(art) => {
                let image = match &art {
                    Art::File(p) => vergence_decode::decode_file(p, Some((ART_PX, ART_PX)))
                        .ok()
                        .and_then(|p| Some((p.width, p.height, p.frames.into_iter().next()?.rgba))),
                    Art::Embedded(p) => {
                        let mut h = hymie.lock().unwrap_or_else(|e| e.into_inner());
                        h.as_mut().and_then(|s| s.cover(p, ART_PX).ok().flatten())
                    }
                };
                Event::Art { art, image: image.map(|(width, height, rgba)| Arc::new(Image { width, height, rgba })) }
            }
            Job::Write(changes) => {
                let mut folders: Vec<PathBuf> =
                    changes.iter().filter_map(|c| c.path.parent().map(Path::to_path_buf)).collect();
                folders.sort();
                folders.dedup();
                let problems = match write::backup_root() {
                    Some(root) => write::write(&changes, &root).problems,
                    None => vec![("Write".into(), "there is no home folder to keep backups in".into())],
                };
                let albums = read_again(&folders, &mut lengths);
                Event::Written { undo: false, problems, albums, refused: None }
            }
            Job::Undo => {
                let root = write::backup_root();
                let batch = root.as_deref().and_then(write::latest);
                match batch {
                    Some(b) => {
                        let (problems, changed, gone) = write::undo_and_changed(&b);
                        let refused = refused(root.as_deref(), &b.folder, changed, gone);
                        let mut folders: Vec<PathBuf> =
                            b.paths().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
                        folders.sort();
                        folders.dedup();
                        let albums = read_again(&folders, &mut lengths);
                        Event::Written { undo: true, problems, albums, refused }
                    }
                    None => Event::Written {
                        undo: true,
                        problems: vec![("Undo".into(), "there is no write to undo".into())],
                        albums: Vec::new(),
                        refused: None,
                    },
                }
            }
            Job::Skip(refused) => {
                let problem = write::skip(&refused.folder, &refused.files).err();
                Event::Skipped { refused, problem: problem.map(|e| vergence_widgets::words::io_write_problem(&e)) }
            }
            Job::Backups => backups(),
        };
        let _ = out.send(event);
        waker.wake();
    }
}

/// What the window offers to skip of the write in `folder`, whose manifest now
/// holds what was not undone; None when nothing was `changed` since or is
/// `gone`.
fn refused(root: Option<&Path>, folder: &Path, changed: Vec<PathBuf>, gone: Vec<PathBuf>) -> Option<Refused> {
    let (gone, files) = (gone.len(), [changed, gone].concat());
    if files.is_empty() {
        return None;
    }
    let left = write::read_batch(folder).map_or(0, |b| b.paths().count());
    let then = if left > files.len() {
        Then::Rest
    } else if root.is_some_and(|r| write::older(r, folder)) {
        Then::Older
    } else {
        Then::Nothing
    };
    Some(Refused { folder: folder.to_path_buf(), files, gone, then })
}

/// The backups folder's size, its writes, and whether the newest can be undone.
fn backups() -> Event {
    let Some(root) = write::backup_root() else { return Event::Backups { bytes: 0, writes: 0, undoable: false } };
    let mut bytes = 0;
    let mut writes = 0;
    if let Ok(dirs) = std::fs::read_dir(&root) {
        for d in dirs.flatten() {
            if !d.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            writes += 1;
            if let Ok(files) = std::fs::read_dir(d.path()) {
                bytes += files
                    .flatten()
                    .filter_map(|f| f.metadata().ok())
                    .filter(|m| m.is_file())
                    .map(|m| m.len())
                    .sum::<u64>();
            }
        }
    }
    Event::Backups { bytes, writes, undoable: write::latest(&root).is_some() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_the_files_and_says_what_comes_next() {
        let file = |n: &str| PathBuf::from("/music/Band/1999 - Album").join(n);
        let mut r = Refused { folder: "/b".into(), files: vec![file("cover.jpg")], gone: 0, then: Then::Older };
        assert_eq!(r.question().0, "Skip “cover.jpg” in “1999 - Album”?");
        assert_eq!(
            r.question().1,
            "It changed after the write, so Undo leaves it as it is. After Skip, Undo goes on to the older write."
        );
        r.gone = 1;
        r.then = Then::Rest;
        assert_eq!(
            r.question().1,
            "It is gone: moved, deleted, or its drive is out. After Skip, Undo goes on with the rest of that write."
        );
        assert!(r.skipped().starts_with("Skipped: “cover.jpg” in “1999 - Album” is gone. Now"));
        r.gone = 0;
        r.files.extend(["2.lrc", "3.lrc", "4.lrc", "5.lrc"].map(file));
        r.then = Then::Nothing;
        let (words, detail) = r.question();
        assert_eq!(words, "Skip 5 files?");
        assert!(detail.starts_with("“cover.jpg” and 4 more changed after the write"), "{detail}");
        assert!(r.skipped().ends_with("are left as they are. Now there is no older write to undo."));
        r.gone = 5;
        assert!(r.question().1.starts_with("“cover.jpg” and 4 more are gone: moved"), "{}", r.question().1);
        r.gone = 2;
        assert!(r.question().1.contains("changed after the write or are gone"), "{}", r.question().1);
        // The window has room for three lines under one, or two under two.
        let long = file(&format!("{}.flac", "long name ".repeat(9)));
        for (files, gone) in [(1, 0), (1, 1), (2, 0), (2, 1), (2, 2)] {
            for then in [Then::Older, Then::Rest, Then::Nothing] {
                (r.files, r.gone, r.then) = (vec![long.clone(); files], gone, then);
                let (words, detail) = r.question();
                let (words, detail) = (words.chars().count(), detail.chars().count());
                assert!(words < 80 && detail < if files == 1 { 110 } else { 160 }, "{:?}", r.question());
            }
        }
    }
}
