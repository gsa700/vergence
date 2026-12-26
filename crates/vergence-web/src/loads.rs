//! Whose doing the load under way in each view is, so that the address shown
//! is the page's own until another page is there.
//!
//! WebKit names the address being loaded from the moment a load starts. That
//! is right for one the person asked for (typed, Back, a bookmark). A page
//! can start one too, at any address, and see to it that it never arrives:
//! named at once, the page would stand there under another site's address.
//! Its own is shown until the new page has taken its place.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long after the program asked for a load the next one to start is taken
/// for it (one that never starts, such as to a place in the same page, must
/// not vouch for a page's own much later).
const ASKED: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Load {
    /// The program asked for a load that has not started.
    asked: Option<Instant>,
    /// A load is under way, no page of it there yet: whether the program
    /// asked for it.
    coming: Option<bool>,
}

#[derive(Default)]
struct Loads(HashMap<usize, Load>);

impl Loads {
    fn asked(&mut self, web: usize, now: Instant) {
        self.0.entry(web).or_default().asked = Some(now);
    }

    /// WebKit's load-changed: 0 started, 1 redirected, 2 committed, 3 finished.
    /// True: a load is over and its page never came (stopped, refused, turned
    /// into a download), and the program asked for no other since. Whoever
    /// began it: a load asked for of a page too busy to begin it in time
    /// counts as the page's own.
    fn changed(&mut self, web: usize, event: u32, now: Instant) -> bool {
        let mut came_to_nothing = false;
        match event {
            0 => {
                let l = self.0.entry(web).or_default();
                l.coming = Some(l.asked.take().is_some_and(|at| now.duration_since(at) < ASKED));
            }
            2 | 3 => {
                if let Some(l) = self.0.get_mut(&web) {
                    let under_way = l.coming.take().is_some();
                    if l.asked.is_none_or(|at| now.duration_since(at) >= ASKED) {
                        came_to_nothing = event == 3 && under_way;
                        self.0.remove(&web);
                    }
                }
            }
            _ => {}
        }
        came_to_nothing
    }

    fn coming(&self, web: usize) -> Option<bool> {
        self.0.get(&web)?.coming
    }
}

thread_local! {
    static LOADS: RefCell<Loads> = RefCell::default();
}

/// The program is about to have view `web` load something.
pub(crate) fn asked(web: usize) {
    LOADS.with(|l| l.borrow_mut().asked(web, Instant::now()));
}

/// The load asked for of view `web` will not start (the page asked whether
/// to leave it, and the answer was no).
pub(crate) fn not_coming(web: usize) {
    LOADS.with(|l| {
        if let Some(l) = l.borrow_mut().0.get_mut(&web) {
            l.asked = None;
        }
    });
}

/// As [`Loads::changed`].
pub(crate) fn changed(web: usize, event: u32) -> bool {
    LOADS.with(|l| l.borrow_mut().changed(web, event, Instant::now()))
}

/// View `web` is gone: another may come at its number.
pub(crate) fn gone(web: usize) {
    LOADS.with(|l| l.borrow_mut().0.remove(&web));
}

/// A load is under way in view `web` whose page is not there yet: whether
/// the program asked for it.
pub(crate) fn coming(web: usize) -> Option<bool> {
    LOADS.with(|l| l.borrow().coming(web))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_load_is_the_programs_only_when_it_asked() {
        let (mut l, t) = (Loads::default(), Instant::now());
        l.changed(1, 0, t);
        assert_eq!(l.coming(1), Some(false), "a page's own");
        l.changed(1, 2, t);
        assert_eq!(l.coming(1), None);
        l.asked(1, t);
        l.changed(1, 0, t);
        l.changed(1, 1, t);
        assert_eq!(l.coming(1), Some(true));
        // The page's own started over it takes its place.
        l.changed(1, 0, t);
        assert_eq!(l.coming(1), Some(false));
        l.changed(1, 3, t);
        assert!(l.0.is_empty(), "nothing kept once it is over");
    }

    #[test]
    fn a_load_asked_for_outlives_the_end_of_the_one_before() {
        let (mut l, t) = (Loads::default(), Instant::now());
        l.changed(1, 0, t);
        l.asked(1, t);
        l.changed(1, 3, t);
        l.changed(1, 0, t);
        assert_eq!(l.coming(1), Some(true));
    }

    #[test]
    fn a_load_that_ends_without_its_page_came_to_nothing() {
        let (mut l, t) = (Loads::default(), Instant::now());
        l.asked(1, t);
        assert!(!l.changed(1, 0, t));
        assert!(l.changed(1, 3, t), "stopped before its page was there");
        l.asked(1, t);
        l.changed(1, 0, t);
        assert!(!l.changed(1, 2, t));
        assert!(!l.changed(1, 3, t), "its page came");
        // Given up for another asked for since: that one is still to come.
        l.asked(1, t);
        l.changed(1, 0, t);
        l.asked(1, t);
        assert!(!l.changed(1, 3, t));
        // One counted as the page's own, begun long after it was asked for.
        let mut l = Loads::default();
        l.asked(1, t);
        l.changed(1, 0, t + ASKED);
        assert!(l.changed(1, 3, t + ASKED));
    }

    #[test]
    fn one_that_never_started_does_not_vouch_for_a_later_one() {
        let (mut l, t) = (Loads::default(), Instant::now());
        l.asked(1, t);
        l.changed(1, 0, t + ASKED);
        assert_eq!(l.coming(1), Some(false));
        assert_eq!(l.coming(2), None);
    }
}
