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
    },
    /// The backups: their size in bytes, the writes kept, whether one can be undone.
    Backups {
        bytes: u64,
        writes: usize,
        undoable: bool,
    },
}

enum Job {
    Art(Art),
    Write(Vec<Change>),
    Undo,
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
                Event::Written { undo: false, problems, albums }
            }
            Job::Undo => {
                let batch = write::backup_root().and_then(|r| write::latest(&r));
                match batch {
                    Some(b) => {
                        let problems = write::undo(&b);
                        let mut folders: Vec<PathBuf> =
                            b.paths().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
                        folders.sort();
                        folders.dedup();
                        let albums = read_again(&folders, &mut lengths);
                        Event::Written { undo: true, problems, albums }
                    }
                    None => Event::Written {
                        undo: true,
                        problems: vec![("Undo".into(), "there is no write to undo".into())],
                        albums: Vec::new(),
                    },
                }
            }
            Job::Backups => backups(),
        };
        let _ = out.send(event);
        waker.wake();
    }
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
