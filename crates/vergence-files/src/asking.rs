//! The questions asked before something is deleted for good, the same words
//! from the desktop, a FileView window and the Trash window, and before a
//! window closes on work going on. Each is the toolkit's question window:
//! Return and Escape both take the safe answer, so only a press on the button
//! deletes or stops.

use vergence_widgets::ask::Ask;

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

/// Delete `n` items for good? `name`: the one's, when it is one.
pub fn forever(app_id: &str, name: &str, n: usize) -> Ask {
    let words = if n == 1 { format!("Delete “{name}” forever?") } else { format!("Delete {} forever?", items(n)) };
    let detail = if n == 1 { "It cannot be put back afterwards." } else { "They cannot be put back afterwards." };
    Ask::new(app_id, &words, detail, "Delete Forever", "Cancel")
}
