//! Letters from workers to the window. One slot would drop a letter when two
//! workers finish before the window wakes, so this is a queue and the window
//! drains all of it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// A queue of letters. Cloning shares the queue.
pub(crate) struct Inbox<T> {
    letters: Arc<Mutex<VecDeque<T>>>,
}

impl<T> Clone for Inbox<T> {
    fn clone(&self) -> Self {
        Self { letters: Arc::clone(&self.letters) }
    }
}

impl<T> Inbox<T> {
    pub(crate) fn new() -> Self {
        Self { letters: Arc::new(Mutex::new(VecDeque::new())) }
    }

    pub(crate) fn post(&self, letter: T) {
        self.letters.lock().unwrap_or_else(|err| err.into_inner()).push_back(letter);
    }

    /// Every letter waiting, in the order it was posted.
    pub(crate) fn drain(&self) -> Vec<T> {
        self.letters.lock().unwrap_or_else(|err| err.into_inner()).drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_letters_posted_before_one_wake_are_both_applied() {
        let inbox = Inbox::new();
        inbox.post("library");
        inbox.post("path");
        assert_eq!(inbox.drain(), vec!["library", "path"]);
    }
}
