//! The window's side of the file operations (ops.rs does the work): paste
//! and its job, Move to the Trash, a name typed (new folder, new file, rename
//! in place), links, archives, the Trash rows' own buttons. The window itself
//! is in main.rs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use vergence_widgets::files;
use vergence_widgets::{Program, Window};

/// A paste of files after something else was copied.
const NOT_FILES: &str = "Something else was copied since: there are no files to paste.";

use crate::{Ask, DOUBLE, Job, JobResult, Naming, Viewer, clip, cmd, ops, report};

impl Viewer {
    /// A double click's longest gap: the desktop's (Settings > Mouse), as
    /// the toolkit's widgets use, so a slow double click opens rather than renames.
    pub(crate) fn double_gap(&self) -> std::time::Duration {
        match self.theme().double_click {
            0 => DOUBLE,
            ms => std::time::Duration::from_millis(ms.clamp(100, 2000) as u64),
        }
    }

    /// The visible row whose name is being changed in place, if any.
    pub(crate) fn renaming_row(&self) -> Option<usize> {
        let target = self.naming.as_ref()?.rename.as_ref()?;
        self.visible().iter().position(|e| e.path == *target)
    }

    /// The name of `p` made a field in its row.
    pub(crate) fn start_rename(&mut self, p: PathBuf) {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.naming = Some(Naming { rename: Some(p), text: name, file: false });
    }

    /// A link to the one chosen item beside it ("name link").
    pub(crate) fn make_link(&mut self) {
        let chosen = self.chosen_paths();
        let [one] = chosen.as_slice() else { return };
        let (Some(dir), Some(name)) = (one.parent(), one.file_name()) else { return };
        let to = dir.join(ops::free_name(&ops::fitted(&format!("{} link", name.to_string_lossy())), |x| {
            dir.join(x).symlink_metadata().is_ok()
        }));
        match std::os::unix::fs::symlink(one, &to) {
            Ok(()) => {
                self.shared.borrow_mut().undo.push(ops::Done::Made(to.clone()));
                self.read_all();
                self.choose_only(to);
            }
            Err(e) => self.notice = Some(format!("The link could not be made: {}", files::plain(&e))),
        }
    }

    /// A Trash row's own button: that row chosen, then put back, or asked
    /// about deleting it forever.
    pub(crate) fn row_tool(&mut self, k: usize, put_back: bool, window: &mut Window) {
        let Some(p) = self.visible().get(k).map(|e| e.path.clone()) else { return };
        if let Some(t) = self.front_mut() {
            t.chosen = vec![p.clone()];
            t.cursor = Some(p.clone());
        }
        if put_back {
            self.run(cmd::RESTORE, window);
        } else {
            self.notice = None;
            self.ask = Some(Ask::Forever(vec![p]));
        }
    }

    /// The name an item is shown by: in the Trash, the name it had.
    pub(crate) fn shown_name(&self, p: &Path) -> String {
        self.front_tab()
            .and_then(|t| t.entries.iter().find(|e| e.path == p))
            .map(|e| e.name.clone())
            .unwrap_or_else(|| p.file_name().unwrap_or_default().to_string_lossy().into_owned())
    }

    /// Whether there are files to paste: those copied on another computer, if
    /// the clipboard is from there, else what was copied here.
    pub(crate) fn can_paste(&self) -> bool {
        if clip::elsewhere(&self.clip_kinds) {
            return self.clip_kinds.iter().any(|k| k == vergence_protocol::window::COPY_FILES_LIST);
        }
        clip::get().is_some()
    }

    pub(crate) fn paste(&mut self, window: &mut Window) {
        let Some(dir) = self.here() else { return };
        self.paste_into(dir, window);
    }

    /// What is copied or cut, pasted into `dir` (the folder shown, or one
    /// chosen in it), if that is what the clipboard still holds: its text is
    /// asked for first ([`Viewer::pasted`] has the answer). With nothing on it
    /// (the window they were copied in is closed) they are the last copied.
    pub(crate) fn paste_into(&mut self, dir: PathBuf, window: &mut Window) {
        self.pasting = None;
        self.far = None;
        if clip::elsewhere(&self.clip_kinds) {
            return self.far_paste(dir, window);
        }
        let Some((sources, cut)) = clip::get() else { return };
        let mark = vergence_protocol::window::COPY_MARK;
        if self.clip_kinds.iter().all(|k| k.starts_with(mark)) {
            return self.put_into(sources, dir, cut);
        }
        match vergence_ui::TEXT_KINDS.iter().find(|k| self.clip_kinds.iter().any(|have| have == *k)) {
            Some(kind) => {
                self.pasting = Some(clip::Asked { dir, at: Instant::now(), text: Arc::default() });
                window.paste_as(kind);
            }
            None => self.notice = Some(NOT_FILES.into()),
        }
    }

    /// What was asked of the clipboard comes, or is not to be had. True if
    /// there is something new to show.
    pub(crate) fn clipboard_comes(&mut self, kind: &str, pipe: Option<std::os::fd::OwnedFd>) -> bool {
        use vergence_protocol::window::{COPY_FILES, COPY_FILES_LIST};
        if [COPY_FILES, COPY_FILES_LIST].contains(&kind) {
            self.far_comes(kind, pipe);
            return true;
        }
        self.paste_reads(pipe)
    }

    /// The clipboard's text is on its way for a paste, or is not to be had.
    pub(crate) fn paste_reads(&mut self, pipe: Option<std::os::fd::OwnedFd>) -> bool {
        let (Some(asked), Some(pipe)) = (&self.pasting, pipe) else {
            self.pasting = None;
            return false;
        };
        let waker = self.waker.clone();
        clip::read(pipe, asked.text.clone(), move || {
            if let Some(w) = waker {
                w.wake();
            }
        });
        false
    }

    /// The files of a paste whose text has come, and where they go; or a word
    /// that something else was copied since.
    pub(crate) fn pasted(&mut self) -> Option<(clip::Clip, PathBuf)> {
        let text = self.pasting.as_ref()?.text.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        let asked = self.pasting.take().filter(|a| a.at.elapsed() < clip::WAIT)?;
        // (Copied there since it was asked for: the text may be that one's.)
        if clip::elsewhere(&self.clip_kinds) {
            self.notice = Some(clip::ELSEWHERE.into());
            return None;
        }
        let found = clip::if_still(&text);
        if found.is_none() {
            self.notice = Some(NOT_FILES.into());
        }
        found.map(|c| (c, asked.dir))
    }

    /// These copied or moved into `dir`, after a question where their names
    /// are taken there.
    pub(crate) fn put_into(&mut self, sources: Vec<PathBuf>, dir: PathBuf, cut: bool) {
        // A folder never goes into itself or below itself.
        let sources: Vec<PathBuf> = sources.into_iter().filter(|p| !dir.starts_with(p)).collect();
        if sources.is_empty() {
            self.notice = Some("A folder cannot go into itself.".into());
            return;
        }
        let names = ops::clashes(&sources, &dir);
        if names.is_empty() {
            self.start_paste(sources, dir, cut, ops::Clash::KeepBoth);
        } else {
            self.ask = Some(Ask::Clash { sources, dir, cut, names });
        }
    }

    /// A paste (or Duplicate) on a worker, its progress in the strip.
    pub(crate) fn start_paste(&mut self, sources: Vec<PathBuf>, dir: PathBuf, cut: bool, clash: ops::Clash) {
        if self.occupied() {
            self.notice = Some("A copy is still going on.".into());
            return;
        }
        let plan = ops::plan_paste(&sources, &dir, cut, clash);
        if plan.is_empty() {
            return;
        }
        // A cut is used once.
        if cut && clip::get().is_some_and(|(p, was_cut)| was_cut && p == sources) {
            clip::set(None);
        }
        self.lands(plan.iter().map(|(_, to)| to.clone()).collect());
        let words = format!(
            "{} {} item{}",
            if cut { "Moving" } else { "Copying" },
            plan.len(),
            if plan.len() == 1 { "" } else { "s" }
        );
        self.start_told(words, move |p| report::paste(plan, &dir, cut, p));
    }

    /// Whether nothing more can begin here: a job goes on that the session's
    /// list does not have. One in the list goes on beside what comes next.
    pub(crate) fn occupied(&self) -> bool {
        self.job.as_ref().is_some_and(|j| !j.progress.listed.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// What goes on here, the oldest first.
    pub(crate) fn jobs(&self) -> impl Iterator<Item = &Job> {
        self.aside.iter().chain(&self.job)
    }

    /// Where a paste's items will be, for the desktop to give them cells.
    pub(crate) fn lands(&mut self, at: Vec<PathBuf>) {
        if !self.on_desktop {
            self.landing.clear();
        }
        self.landing.extend(at);
    }

    pub(crate) fn has_begun(&mut self, job: Job) {
        self.aside.extend(self.job.replace(job));
    }

    /// Work on a thread of its own, told of in the strip until it ends
    /// (`job_ended`): what it did, and what went wrong.
    pub(crate) fn start_job(
        &mut self,
        words: String,
        about: report::About,
        work: impl FnOnce(&Arc<ops::Progress>) -> (ops::Done, Option<String>) + Send + 'static,
    ) {
        self.start_told(words, move |p| report::told(about, p, || work(p)));
    }

    /// The same of work that tells the session's list of itself.
    fn start_told(
        &mut self,
        words: String,
        work: impl FnOnce(&Arc<ops::Progress>) -> (ops::Done, Option<String>) + Send + 'static,
    ) {
        let progress = Arc::new(ops::Progress::default());
        let result: JobResult = Arc::default();
        let (p, r, waker) = (progress.clone(), result.clone(), self.waker.clone());
        std::thread::spawn(move || {
            // The window looks again while it runs, and when it ends.
            let ticking = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let (t, w) = (ticking.clone(), waker.clone());
            std::thread::spawn(move || {
                while t.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    if let Some(w) = &w {
                        w.wake();
                    }
                }
            });
            let out = work(&p);
            *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
            ticking.store(false, std::sync::atomic::Ordering::Relaxed);
            if let Some(w) = waker {
                w.wake();
            }
        });
        self.has_begun(Job { words, started: std::time::Instant::now(), progress, result, ask: Arc::default() });
    }

    /// Whether the window may close now. A job ends with the window's process
    /// (and its error and its undo with the window), so with one going on it
    /// is asked first; told to stop, the window closes once the job has ended
    /// (`close_when_stopped`).
    pub(crate) fn may_close(&mut self, window: &mut Window) -> bool {
        // In the session's list, it goes on there without this window.
        let Some(job) = self.jobs().find(|j| !j.progress.listed.load(std::sync::atomic::Ordering::Relaxed)) else {
            return true;
        };
        let words = job.words.clone();
        self.closing.may(&vergence_widgets::Program::app_id(self), &words, &self.waker, window)
    }

    /// Stop and Close was the answer: the job stopped, and the window closed
    /// when it has ended, unless it has something to say.
    pub(crate) fn close_when_stopped(&mut self, window: &mut Window) {
        if self.closing.agreed()
            && let Some(j) = &self.job
        {
            self.notice = None;
            j.progress.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if self.job.is_none() && self.closing.ended() && self.notice.as_ref().is_none_or(|n| n == "Stopped.") {
            window.close();
        }
    }

    /// A question before something is deleted for good: a window over this
    /// one, which waits for it. Asked again while it is open, it comes forward.
    pub(crate) fn ask_in_front(&mut self, window: &mut Window) {
        if !matches!(self.ask, Some(Ask::Forever(_) | Ask::NoTrash(..) | Ask::EmptyTrash | Ask::EmptyDrive(_))) {
            return;
        }
        let Some(what) = self.ask.take() else { return };
        if let Some(f) = self.asking.as_ref().filter(|f| f.open()) {
            f.bring();
            return;
        }
        let app = vergence_widgets::Program::app_id(self);
        let question = match &what {
            Ask::Forever(paths) => {
                let name = paths.first().map(|p| self.shown_name(p)).unwrap_or_default();
                Some(crate::asking::forever(&app, &name, paths.len()))
            }
            Ask::NoTrash(paths, why) => {
                let name = paths.first().map(|p| self.shown_name(p)).unwrap_or_default();
                Some(crate::asking::no_trash(&app, &name, paths.len(), why))
            }
            Ask::EmptyDrive(top) => crate::asking::empty_drive(&app, top),
            _ => crate::asking::empty_trash(&app),
        };
        let Some(question) = question else {
            self.notice = Some("The Trash is empty.".into());
            return;
        };
        self.asking = Some(question.front());
        let (agreed, waker) = (self.agreed.clone(), self.waker.clone());
        window.open_window(vergence_widgets::window(question.answer(move |said| {
            if said == vergence_widgets::ask::Said::Go {
                agreed.borrow_mut().push(what.clone());
                if let Some(w) = &waker {
                    w.wake();
                }
            }
        })));
    }

    /// What the question window's answer agreed to, on a worker: a large
    /// folder takes a while to delete, and the window goes on meanwhile.
    pub(crate) fn delete_agreed(&mut self, what: Ask) {
        if self.occupied() {
            self.notice = Some("Something is still going on here. Try again when it is done.".into());
            return;
        }
        // Nothing to undo afterwards.
        let none = ops::Done::nothing;
        match what {
            Ask::EmptyTrash => {
                let words = "Emptying the Trash";
                self.start_job(words.into(), report::About::words(words), move |p| (none(), ops::empty_trash(p)))
            }
            Ask::EmptyDrive(top) => {
                let words = "Emptying the Trash";
                self.start_job(words.into(), report::About::words(words), move |p| (none(), ops::empty_drive(&top, p)))
            }
            Ask::Forever(paths) | Ask::NoTrash(paths, _) => {
                let all: Vec<(PathBuf, String)> = paths.into_iter().map(|p| (p.clone(), self.shown_name(&p))).collect();
                let words = format!("Deleting {} item{}", all.len(), if all.len() == 1 { "" } else { "s" });
                self.start_job(words.clone(), report::About::words(&words), move |progress| {
                    for (p, name) in &all {
                        if progress.stops() {
                            break;
                        }
                        *progress.now.lock().unwrap_or_else(|e| e.into_inner()) = name.clone();
                        if let Err(e) = ops::delete_forever(p) {
                            return (none(), Some(format!("“{name}” could not be deleted: {}", files::plain(&e))));
                        }
                    }
                    (none(), None)
                });
            }
            _ => {}
        }
    }

    /// Looks whether what goes on here is over.
    pub(crate) fn job_ended(&mut self) {
        let over = |j: &mut Job| j.result.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let mut ended: Vec<Job> = self.aside.extract_if(.., over).collect();
        ended.extend(self.job.take_if(over));
        for job in ended {
            self.one_ended(job);
        }
    }

    /// A finished job: what it did goes on the undo stack; its error is said.
    fn one_ended(&mut self, job: Job) {
        let Some((done, error)) = job.result.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        // What an extract or Compress made is chosen, if it is here.
        let new = match &done {
            ops::Done::Extracted(v) => v.first().cloned(),
            ops::Done::Made(p) => Some(p.clone()),
            _ => None,
        };
        if !done.is_nothing() {
            self.shared.borrow_mut().undo.push(done);
        }
        if let Some(e) = error {
            self.notice = Some(e);
        }
        if let Some(a) = job.ask.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.ask = Some(a);
        }
        self.read_all();
        if let Some(p) = new.filter(|p| p.parent().is_some_and(|d| Some(d.to_path_buf()) == self.here()))
            && let Some(t) = self.front_mut()
        {
            t.chosen = vec![p.clone()];
            t.cursor = Some(p);
            t.turn += 1;
        }
    }

    pub(crate) fn trash_chosen(&mut self) {
        let paths = self.chosen_paths();
        if paths.is_empty() {
            return;
        }
        // This operation's words replace the last one's.
        self.notice = None;
        if self.in_trash() || paths.iter().all(|p| ops::in_a_trash(p)) {
            // In the Trash itself, Delete means for good.
            self.ask = Some(Ask::Forever(paths));
            return;
        }
        self.trash_these(&paths);
    }

    /// These moved to the Trash, to be undone as one: at once where a rename
    /// does it, those on another disk by a worker, which copies them.
    pub(crate) fn trash_these(&mut self, paths: &[PathBuf]) {
        // What is in the Trash already stays as it is.
        let at_once = ops::Progress::at_once();
        let (mut done, mut far) = (Vec::new(), Vec::new());
        let mut refused: Option<(Vec<PathBuf>, String)> = None;
        for p in paths.iter().filter(|p| !ops::in_a_trash(p)) {
            match ops::trash(p, &at_once) {
                Ok((name, _)) => done.push((p.clone(), name)),
                Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => far.push(p.clone()),
                Err(e) if ops::no_trash(&e).is_some() => {
                    refused.get_or_insert_with(|| (Vec::new(), e.to_string())).0.push(p.clone());
                }
                Err(e) => {
                    self.notice = Some(ops::not_trashed(p, &e));
                    break;
                }
            }
        }
        if !far.is_empty() && self.occupied() {
            self.notice = Some("A copy is still going on.".into());
            far.clear();
        }
        if !far.is_empty() {
            let words = format!("Moving {} item{} to the Trash", far.len(), if far.len() == 1 { "" } else { "s" });
            let about = report::About { pauses: true, ..report::About::words(&words) };
            self.start_job(words, about, move |p| ops::trash_all(&far, done, p));
        } else if !done.is_empty() {
            // No notice of it: the user knows what they did, it shows in the Trash, and Ctrl+Z puts it back.
            self.shared.borrow_mut().undo.push(ops::Done::Trashed(done));
        }
        if let Some((paths, why)) = refused {
            self.ask = Some(Ask::NoTrash(paths, why));
        }
        self.read_all();
    }

    /// The last thing done, undone: at once where a rename does it, else by a
    /// worker. Only what went wrong is said: what was done shows itself, and
    /// the user already knows what they did.
    pub(crate) fn undo_last(&mut self) {
        let Some(last) = self.shared.borrow_mut().undo.pop() else { return };
        let not = |why: String| format!("It could not be undone: {why}");
        let (rest, why) = ops::undo(&last, &ops::Progress::at_once());
        if let Some(why) = why {
            self.notice = Some(not(why));
        }
        if !rest.is_nothing() {
            if self.occupied() {
                self.shared.borrow_mut().undo.push(rest);
                self.notice = Some("A copy is still going on.".into());
            } else {
                self.start_job("Undoing".into(), report::About::words("Undoing"), move |p| {
                    let (rest, why) = ops::undo(&rest, p);
                    let stopped = (!rest.is_nothing()).then(|| "Stopped.".to_string());
                    (rest, why.map(not).or(stopped))
                });
            }
        }
        self.read_all();
    }

    /// These of the Trash (each where it is there and the name it is shown by)
    /// put back, at once or by a worker as with [`Viewer::undo_last`].
    pub(crate) fn put_back(&mut self, items: Vec<(PathBuf, String)>) {
        let not = |shown: &str, e: &std::io::Error| match e.kind() {
            std::io::ErrorKind::Interrupted => "Stopped.".to_string(),
            _ => format!("“{shown}” could not be put back: {e}"),
        };
        let at_once = ops::Progress::at_once();
        let mut far = Vec::new();
        for (n, shown) in items {
            match ops::restore(&n, &at_once) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => far.push((n, shown)),
                Err(e) => self.notice = Some(not(&shown, &e)),
            }
        }
        if !far.is_empty() && self.occupied() {
            self.notice = Some("A copy is still going on.".into());
        } else if !far.is_empty() {
            let words = format!("Putting back {} item{}", far.len(), if far.len() == 1 { "" } else { "s" });
            let about = report::About { pauses: true, ..report::About::words(&words) };
            self.start_job(words, about, move |p| {
                let mut error = None;
                for (n, shown) in &far {
                    if let Err(e) = ops::restore(n, p) {
                        error = Some(not(shown, &e));
                        if e.kind() == std::io::ErrorKind::Interrupted {
                            break;
                        }
                    }
                }
                (ops::Done::nothing(), error)
            });
        }
        self.read_all();
    }

    /// A new folder made at once in the folder shown ("New folder", or
    /// "New folder 2" when that is taken), chosen, its name a field in its row
    /// ready to type over, as Finder and Explorer do; Escape keeps the name.
    /// The chosen items moved into a new folder beside them (macOS's New
    /// Folder with Selection), the folder chosen after.
    pub(crate) fn new_folder_with_chosen(&mut self) {
        let chosen = self.chosen_paths();
        let Some(dir) = chosen.first().and_then(|p| p.parent()).map(Path::to_path_buf) else { return };
        if self.occupied() {
            self.notice = Some("A copy is still going on.".into());
            return;
        }
        let to = dir.join(ops::free_name("New folder", |x| dir.join(x).symlink_metadata().is_ok()));
        if let Err(e) = std::fs::create_dir(&to) {
            self.notice = Some(format!("It could not be done: {}", files::plain(&e)));
            return;
        }
        self.start_paste(chosen, to.clone(), true, ops::Clash::KeepBoth);
        self.read_all();
        if let Some(t) = self.front_mut() {
            t.chosen = vec![to.clone()];
            t.cursor = Some(to);
            t.turn += 1;
        }
    }

    /// A picture made the desktop's wallpaper (desktop.toml [wallpaper]
    /// image: every screen's, but one that was given a picture of its own
    /// in Settings keeps it).
    pub(crate) fn set_wallpaper(&mut self, picture: &Path) {
        let Some(path) = vergence_widgets::prefs::desktop_path() else { return };
        let escaped = picture.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        let value = format!("\"{escaped}\"");
        if let Err(e) = vergence_config::change_text(&path, |text| {
            Some(vergence_config::set_key(text, "[wallpaper]", "image", Some(&value)))
        }) {
            self.notice = Some(vergence_widgets::words::not_kept(&e));
        }
    }

    pub(crate) fn new_folder_in_place(&mut self) {
        let Some(dir) = self.here() else { return };
        let to = dir.join(ops::free_name("New folder", |x| dir.join(x).symlink_metadata().is_ok()));
        match std::fs::create_dir(&to) {
            Ok(()) => {
                self.shared.borrow_mut().undo.push(ops::Done::NewFolder(to.clone()));
                self.read_all();
                if let Some(t) = self.front_mut() {
                    t.chosen = vec![to.clone()];
                    t.cursor = Some(to.clone());
                    t.turn += 1;
                }
                self.start_rename(to);
            }
            Err(e) => self.notice = Some(format!("It could not be done: {}", files::plain(&e))),
        }
    }

    /// An empty file made at once, its name ready to type over, where there is
    /// no strip to ask for the name in first (the desktop).
    pub(crate) fn new_file_in_place(&mut self) {
        let Some(dir) = self.here() else { return };
        let to = dir.join(ops::free_name("New file.txt", |x| dir.join(x).symlink_metadata().is_ok()));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(_) => {
                self.shared.borrow_mut().undo.push(ops::Done::Made(to.clone()));
                self.read_all();
                self.choose_only(to.clone());
                self.start_rename(to);
            }
            Err(e) => self.notice = Some(format!("It could not be done: {}", files::plain(&e))),
        }
    }

    /// The name strip's Enter: the folder made, or the file renamed.
    pub(crate) fn name_done(&mut self) {
        let Some(n) = self.naming.take() else { return };
        let name = n.text.trim().to_string();
        if name.is_empty() || name == "." || name == ".." {
            return;
        }
        if name.contains('/') {
            self.notice = Some("A name cannot have / in it.".into());
            self.naming = Some(n);
            return;
        }
        let done = match &n.rename {
            Some(from) => {
                let to = from.with_file_name(&name);
                if to == *from {
                    return;
                }
                if to.symlink_metadata().is_ok() {
                    self.notice = Some(format!("Something named “{name}” is already here."));
                    self.naming = Some(n);
                    return;
                }
                std::fs::rename(from, &to).map(|_| (ops::Done::Renamed(from.clone(), to.clone()), to))
            }
            None => {
                let Some(dir) = self.here() else { return };
                let to = dir.join(ops::free_name(&name, |x| dir.join(x).symlink_metadata().is_ok()));
                if n.file {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&to)
                        .map(|_| (ops::Done::Made(to.clone()), to))
                } else {
                    std::fs::create_dir(&to).map(|_| (ops::Done::NewFolder(to.clone()), to))
                }
            }
        };
        match done {
            Ok((d, to)) => {
                self.shared.borrow_mut().undo.push(d);
                self.read_all();
                if let Some(t) = self.front_mut() {
                    t.chosen = vec![to.clone()];
                    t.cursor = Some(to);
                    t.turn += 1;
                }
            }
            Err(e) => self.notice = Some(format!("It could not be done: {}", files::plain(&e))),
        }
    }
}
