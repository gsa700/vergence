//! The questions asked before something is deleted for good, the same words
//! from the desktop, a FileView window and the Trash window, and before a
//! window closes on work going on. Each is the toolkit's question window:
//! Return and Escape both take the safe answer, so only a press on the button
//! deletes or stops.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use vergence_widgets::ask::{Ask, Front, Said};
use vergence_widgets::{Waker, Window};

use crate::ops;

/// "14 items": a count in words.
fn items(n: usize) -> String {
    if n == 1 { "1 item".into() } else { format!("{n} items") }
}

/// Empty the Trash? None when there is nothing in it.
pub fn empty_trash(app_id: &str) -> Option<Ask> {
    let n = ops::trash_count();
    (n > 0).then(|| {
        let detail = format!("{} will be deleted for good. This cannot be undone.", items(n));
        Ask::new(app_id, "Empty the Trash?", &detail, "Empty Trash", "Cancel")
    })
}

/// The window closed while `words` ("Copying 3 items") is going on, which
/// would end with it.
pub fn stop_and_close(app_id: &str, words: &str) -> Ask {
    let detail = format!("{words} is not done yet. What is done stays done, and the rest stays as it was.");
    Ask::new(app_id, "Stop and close?", &detail, "Stop and Close", "Keep Going")
}

/// How long a job told to stop is waited for when its window is asked to
/// close once more: it may be removing what it had copied so far.
const PATIENCE: Duration = Duration::from_secs(5);

/// A window closing while a job runs in it: the question, whether its answer
/// was to stop, and since when the job is then waited for.
#[derive(Default)]
pub(crate) struct Closing {
    asked: Option<Front>,
    agreed: Rc<Cell<bool>>,
    since: Option<Instant>,
}

impl Closing {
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
        let question = stop_and_close(app_id, words);
        self.asked = Some(question.front());
        let (agreed, waker) = (self.agreed.clone(), waker.clone());
        window.open_window(vergence_widgets::window(question.answer(move |said| {
            agreed.set(said == Said::Go);
            if let Some(w) = &waker {
                w.wake();
            }
        })));
        false
    }

    /// Stop and Close was answered since last asked: the job is to be stopped.
    pub(crate) fn agreed(&mut self) -> bool {
        let yes = self.agreed.take();
        if yes {
            self.since = Some(Instant::now());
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
    pub(crate) fn say_go(&self) {
        self.agreed.set(true);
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
