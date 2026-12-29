//! Archives in FileView (archive milestone 1):
//! extracting (a double click, Extract Here, Extract To…) and Compress to
//! .zip, each a job on a worker with its progress in the strip, as a copy
//! is. The work is vergence-archive's: an archive is read only in its
//! confined helper, and the files are made by its rules.
//!
//! An extract lists every archive first, so the caps are asked about
//! before anything is written ("Extract anyway"), and the progress has
//! its total.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use vergence_archive::{make, unpack};
use vergence_widgets::{Program, Window};

use crate::{APP_ID, Ask, Job, JobResult, Viewer, ops, report};

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Why an archive could not be extracted, in words for the strip.
fn said(archive: &Path, e: &unpack::Error) -> String {
    let n = name_of(archive);
    match e {
        unpack::Error::Stopped => "Stopped.".into(),
        unpack::Error::NeedsPassword => {
            format!("“{n}” needs a password. Archives with a password cannot be opened yet.")
        }
        e => format!("“{n}” could not be extracted: {e}."),
    }
}

/// The job's two progresses kept as one while `running`: the archive's
/// bytes shown in the strip, the strip's Stop passed to the archive.
pub(crate) fn mirror(strip: Arc<ops::Progress>, work: Arc<unpack::Progress>, running: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        while running.load(Ordering::Relaxed) {
            strip.done.store(work.done.load(Ordering::Relaxed), Ordering::Relaxed);
            if strip.stop.load(Ordering::Relaxed) {
                work.stop.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
}

/// Sets its flag false when dropped: the mirror stops however the work ends.
pub(crate) struct Ends(pub(crate) Arc<AtomicBool>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// `work` run on a worker, its outcome put in `result`; the window looks
/// again while it runs (its ticks) and when it ends. A panic in the work is
/// an outcome too, so the job always ends (else every later one would say
/// "A copy is still going on", as a review found).
fn on_worker(
    waker: Option<vergence_widgets::Waker>,
    result: JobResult,
    progress: Arc<ops::Progress>,
    about: report::About,
    work: impl FnOnce() -> (ops::Done, Option<String>) + Send + 'static,
) {
    std::thread::spawn(move || {
        let ticking = Arc::new(AtomicBool::new(true));
        let (t, w) = (ticking.clone(), waker.clone());
        std::thread::spawn(move || {
            while t.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if let Some(w) = &w {
                    w.wake();
                }
            }
        });
        let out = report::told(about, &progress, || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| {
                (ops::Done::Extracted(Vec::new()), Some("It stopped on an error inside FileView.".into()))
            })
        });
        *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
        ticking.store(false, Ordering::Relaxed);
        if let Some(w) = waker {
            w.wake();
        }
    });
}

impl Viewer {
    /// The chosen items its menu may extract.
    pub(crate) fn chosen_archives(&self) -> Vec<PathBuf> {
        self.chosen_paths()
            .into_iter()
            .filter(|p| !p.is_dir() && vergence_widgets::files::can_extract(vergence_types::of_file(p)))
            .collect()
    }

    /// Extracts `archives`, each beside itself or all into `into`, on a
    /// worker. `agreed`: the person has said Extract anyway to this total
    /// and number of entries, so the caps are not asked about again unless
    /// the archives now hold more (a download still going on).
    pub(crate) fn start_extract(&mut self, archives: Vec<PathBuf>, into: Option<PathBuf>, agreed: Option<(u64, u64)>) {
        if archives.is_empty() {
            return;
        }
        if self.occupied() {
            self.notice = Some("A copy is still going on.".into());
            return;
        }
        self.notice = None;
        let words = match archives.as_slice() {
            [one] => format!("Extracting “{}”", name_of(one)),
            many => format!("Extracting {} archives", many.len()),
        };
        let progress = Arc::new(ops::Progress::default());
        let result: JobResult = Arc::default();
        let ask: Arc<Mutex<Option<Ask>>> = Arc::default();
        let (p, q) = (progress.clone(), ask.clone());
        let beside = into.clone().or_else(|| archives[0].parent().map(Path::to_path_buf)).unwrap_or_default();
        let about = report::About::of("Extracting", &archives, &beside);
        on_worker(self.waker.clone(), result.clone(), p.clone(), about, move || {
            let work = Arc::new(unpack::Progress::default());
            let running = Ends(Arc::new(AtomicBool::new(true)));
            mirror(p.clone(), work.clone(), running.0.clone());
            extract_all(&archives, into.as_deref(), agreed, &p, &work, &q)
        });
        self.has_begun(Job { words, started: std::time::Instant::now(), progress, result, ask });
    }

    /// Extract To…: a folder chosen in the file dialog, then the chosen
    /// archives extracted into it (the answer comes back through
    /// `extract_to`, as a mount's does).
    pub(crate) fn extract_to_dialog(&mut self, window: &mut Window) {
        let archives = self.chosen_archives();
        if archives.is_empty() {
            return;
        }
        let (slot, waker) = (self.extract_to.clone(), self.waker.clone());
        let here = self.here();
        let mut d = vergence_widgets::filedialog::FileDialog::choose_folder(
            APP_ID,
            "Extract to",
            self.theme(),
            move |chosen| {
                if let Some(dir) = chosen.into_iter().next() {
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some((archives, dir));
                    if let Some(w) = &waker {
                        w.wake();
                    }
                }
            },
        );
        if let Some(dir) = here {
            d = d.folder(&dir);
        }
        if self.on_desktop {
            d = d.apart();
        }
        window.open_window(vergence_widgets::window(d));
    }

    /// The folder Extract To… chose, once the dialog answers.
    pub(crate) fn extract_to_answered(&mut self) -> bool {
        let Some((archives, dir)) = self.extract_to.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return false;
        };
        self.start_extract(archives, Some(dir), None);
        true
    }

    /// Compress: one .zip of the chosen items beside them ("Archive.zip"
    /// for several, the item's name for one), on a worker with progress;
    /// undone by putting it in the Trash.
    pub(crate) fn compress(&mut self) {
        let chosen = self.chosen_paths();
        let Some(dir) = chosen.first().and_then(|p| p.parent()).map(Path::to_path_buf) else { return };
        if chosen.iter().any(|p| p.parent() != Some(dir.as_path())) {
            self.notice = Some("Items from different folders cannot be compressed together.".into());
            return;
        }
        if self.occupied() {
            self.notice = Some("A copy is still going on.".into());
            return;
        }
        self.notice = None;
        let base = match chosen.as_slice() {
            [one] => name_of(one),
            _ => "Archive".into(),
        };
        let name = ops::free_name(&ops::fitted(&format!("{base}.zip")), |x| dir.join(x).symlink_metadata().is_ok());
        let to = dir.join(&name);
        let words = format!("Compressing into “{name}”");
        let progress = Arc::new(ops::Progress::default());
        let result: JobResult = Arc::default();
        let p = progress.clone();
        let about = report::About { title: name.clone(), ..report::About::of("Compressing", &chosen, &dir) };
        on_worker(self.waker.clone(), result.clone(), p.clone(), about, move || {
            p.total.store(make::size_of(&chosen).max(1), Ordering::Relaxed);
            let work = Arc::new(unpack::Progress::default());
            let running = Ends(Arc::new(AtomicBool::new(true)));
            mirror(p.clone(), work.clone(), running.0.clone());
            match make::compress(&chosen, &to, &work) {
                Ok(()) => (ops::Done::Made(to), None),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                    (ops::Done::Extracted(Vec::new()), Some("Stopped.".into()))
                }
                Err(e) => (ops::Done::Extracted(Vec::new()), Some(format!("“{name}” could not be made: {e}."))),
            }
        });
        self.has_begun(Job { words, started: std::time::Instant::now(), progress, result, ask: Arc::default() });
    }
}

/// The worker's whole extract: every listing first (the caps asked about
/// through `ask` before anything is written, unless `agreed`), then each
/// archive in turn. What was made, and what to say.
fn extract_all(
    archives: &[PathBuf],
    into: Option<&Path>,
    agreed: Option<(u64, u64)>,
    strip: &ops::Progress,
    work: &Arc<unpack::Progress>,
    ask: &Mutex<Option<Ask>>,
) -> (ops::Done, Option<String>) {
    let mut listed = Vec::new();
    for a in archives {
        match unpack::list(a, &work.stop) {
            Ok(l) => listed.push(l),
            Err(e) => return (ops::Done::Extracted(Vec::new()), Some(said(a, &e))),
        }
    }
    let total = listed.iter().fold(0u64, |t, l| t.saturating_add(l.total));
    let entries = listed.iter().fold(0u64, |t, l| t.saturating_add(l.entries));
    let why = match agreed {
        // Agreed to, but it has grown since.
        Some((t, e)) if total > t || entries > e => Some("The archive has grown since it was asked about.".to_string()),
        Some(_) => None,
        None => archives.iter().zip(&listed).find_map(|(a, l)| {
            let size = a.metadata().map(|m| m.len()).unwrap_or(0);
            l.ask(size).map(|w| if archives.len() > 1 { format!("“{}”: {w}", name_of(a)) } else { w })
        }),
    };
    if let Some(why) = why {
        *ask.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ask::Extract {
            archives: archives.to_vec(),
            into: into.map(Path::to_path_buf),
            why,
            seen: (total, entries),
        });
        return (ops::Done::Extracted(Vec::new()), None);
    }
    strip.total.store(total.max(1), Ordering::Relaxed);
    let (mut made, mut skipped) = (Vec::new(), 0u64);
    for (a, l) in archives.iter().zip(&listed) {
        *strip.now.lock().unwrap_or_else(|e| e.into_inner()) = name_of(a);
        let dir = match into.map(Path::to_path_buf).or_else(|| a.parent().map(Path::to_path_buf)) {
            Some(d) => d,
            None => continue,
        };
        match unpack::extract(a, &dir, l, work) {
            Ok(x) => {
                skipped += x.skipped;
                made.push(x.made);
            }
            Err(e) => return (ops::Done::Extracted(made), Some(said(a, &e))),
        }
    }
    let note = (skipped > 0).then(|| {
        format!(
            "{skipped} item{} left out: names or links that would reach outside, launcher links to anything but a launcher, or devices.",
            if skipped == 1 { " was" } else { "s were" }
        )
    });
    (ops::Done::Extracted(made), note)
}
