//! The questions asked before something is deleted for good, the same words
//! from the desktop, a FileView window and the Trash window, and before a
//! window closes on work going on. Each is the toolkit's question window:
//! Return and Escape both take the safe answer, so only a press on the button
//! deletes or stops.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use vergence_widgets::ask::{Ask, Front, Said};
use vergence_widgets::files::size_words;
use vergence_widgets::{Waker, Window};

use crate::ops;

/// "14 items": a count in words.
fn items(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

/// Empty the Trash? None when there is nothing in it.
pub fn empty_trash(app_id: &str) -> Option<Ask> {
    let (n, drives) = ops::trash_count();
    (n > 0).then(|| Ask::new(app_id, "Empty the Trash?", &emptied_words(n, &drives), "Empty Trash", "Cancel"))
}

/// What goes, and what of it is on drives plugged in.
fn emptied_words(n: usize, drives: &[(String, usize)]) -> String {
    let on: Vec<String> = drives.iter().map(|(name, k)| format!("{k} on “{name}”")).collect();
    let on = if on.is_empty() { String::new() } else { format!(", {}", on.join(", ")) };
    format!("{} will be deleted for good{on}. This cannot be undone.", items(n))
}

/// Empty the trash of the drive mounted at `top`? None when it holds nothing.
pub fn empty_drive(app_id: &str, top: &Path) -> Option<Ask> {
    let (n, size) = ops::drive_holds(top, crate::tab::READ_WAIT)?;
    let name = top.file_name().unwrap_or_default().to_string_lossy();
    let size = size.map(|s| format!(" ({})", size_words(s))).unwrap_or_default();
    let detail = format!("{}{size} will be deleted for good. This cannot be undone.", items(n));
    Some(Ask::new(app_id, &format!("Empty the trash on “{name}”?"), &detail, "Empty Trash", "Cancel"))
}

/// Delete these for good, since their drive takes nothing into a trash?
pub fn no_trash(app_id: &str, name: &str, n: usize, why: &str) -> Ask {
    let words = if n == 1 { format!("Delete “{name}” forever?") } else { format!("Delete {} forever?", items(n)) };
    let (it, they) = if n == 1 { ("It", "it") } else { ("They", "they") };
    let detail = format!("{it} cannot go to the Trash: {why}. Deleted, {they} cannot be put back.");
    Ask::new(app_id, &words, &detail, "Delete Forever", "Cancel")
}

/// The window closed while `words` ("Copying 3 items") is going on, which
/// would end with it. `hide`: a window that shows only that, and may be put
/// away meanwhile.
pub fn stop_and_close(app_id: &str, words: &str, hide: bool) -> Ask {
    let detail = format!("{words} is not done yet. What is done stays done, and the rest stays as it was.");
    let (ask, stop, stay) = ("Stop and close?", "Stop and Close", "Keep Going");
    if !hide {
        return Ask::new(app_id, ask, &detail, stop, stay);
    }
    let detail = format!("{detail} Hidden, this window waits in the dock while it goes on.");
    // In front by itself: the window it is about may be put away already.
    Ask::choices(app_id, ask, &detail, &[stop, "Hide"], stay).apart()
}

/// How long a job told to stop is waited for when its window is asked to
/// close once more: it may be removing what it had copied so far.
const PATIENCE: Duration = Duration::from_secs(5);

/// A window closing while a job runs in it: the question, its answer until
/// that is acted on, and since when a job told to stop is waited for.
#[derive(Default)]
pub(crate) struct Closing {
    /// Hide is an answer too.
    hide: bool,
    asked: Option<Front>,
    said: Rc<Cell<Option<Said>>>,
    since: Option<Instant>,
}

impl Closing {
    /// For a window that may be put away instead.
    pub(crate) fn or_hide() -> Closing {
        Closing { hide: true, ..Default::default() }
    }

    /// Whether the window may close with `words` going on in it: asked first,
    /// and then once the job has ended. One that does not end (a disk that no
    /// longer answers) is not waited for past PATIENCE, if asked again.
    pub(crate) fn may(&mut self, app_id: &str, words: &str, waker: &Option<Waker>, window: &mut Window) -> bool {
        if let Some(since) = self.since {
            return since.elapsed() >= PATIENCE;
        }
        if let Some(f) = self.asked.as_ref().filter(|f| f.open()) {
            f.bring();
            return false;
        }
        let question = stop_and_close(app_id, words, self.hide);
        self.asked = Some(question.front());
        let (answer, waker) = (self.said.clone(), waker.clone());
        window.open_window(vergence_widgets::window(question.answer(move |said| {
            answer.set(Some(said));
            if let Some(w) = &waker {
                w.wake();
            }
        })));
        false
    }

    /// Stop and Close was answered since last asked: the job is to be stopped.
    pub(crate) fn agreed(&mut self) -> bool {
        let yes = matches!(self.said.get(), Some(Said::Go | Said::Other(0)));
        if yes {
            self.said.take();
            self.since = Some(Instant::now());
        }
        yes
    }

    /// Hide was answered since last asked.
    pub(crate) fn hidden(&mut self) -> bool {
        let yes = self.said.get() == Some(Said::Other(1));
        if yes {
            self.said.take();
        }
        yes
    }

    /// The question is still open.
    pub(crate) fn asking(&self) -> bool {
        self.asked.as_ref().is_some_and(|f| f.open())
    }

    /// The job has ended: whether the window was waiting for that to close.
    pub(crate) fn ended(&mut self) -> bool {
        self.since.take().is_some()
    }

    #[cfg(test)]
    pub(crate) fn say(&self, said: Said) {
        self.said.set(Some(said));
    }

    #[cfg(test)]
    pub(crate) fn say_go(&self) {
        self.say(Said::Go);
    }

    #[cfg(test)]
    pub(crate) fn long_ago(&mut self) {
        self.since = self.since.and_then(|t| t.checked_sub(PATIENCE));
    }
}

/// Delete `n` items for good? `name`: the one's, when it is one.
pub fn forever(app_id: &str, name: &str, n: usize) -> Ask {
    let words = if n == 1 { format!("Delete “{name}” forever?") } else { format!("Delete {} forever?", items(n)) };
    let detail = if n == 1 { "It cannot be put back afterwards." } else { "They cannot be put back afterwards." };
    Ask::new(app_id, &words, detail, "Delete Forever", "Cancel")
}
