// Drawing on change. A screen is drawn when something may have changed on
// it, not looked at on a timer: a check that finds nothing new rebuilds the
// whole screen's elements to learn so, which on a 144 Hz monitor cost about
// a tenth of a core with the desktop doing nothing.
//
// How a screen's frames come:
// - While frames change, each one shown brings the next at its VBlank (drm.rs).
// - A check that finds nothing changed leaves the screen IDLE: nothing comes
//   by itself.
// - Every event-loop source but drawing's own marks the server `changed`
//   (`insert_marked` below, used for all of them): a client's request, input,
//   a timer of a feature, a thread's message. After each turn of the loop an
//   idle screen is drawn, no sooner than one of its frames after its last
//   (so a client asking for frames with nothing new is still paced at the
//   monitor's rate).
// - What is drawn from the clock and changes in steps (a blinking mark, an
//   animated pointer, a clock) says when it changes next with `redraw_at`; an
//   idle screen is drawn then.
// - Missed changes are caught: the watchdog draws an idle screen once a
//   second, and logs when that found something new, naming no source, so a
//   change that marked nothing can be found and marked.

use std::time::Instant;

use smithay::reexports::calloop::{EventSource, InsertError, LoopHandle, RegistrationToken};

use crate::Server;

/// `insert_source` for anything but drawing itself: its callback marks the
/// server changed first, so idle screens are looked at after it.
pub trait InsertMarked<'l> {
    fn insert_marked<S, F>(&self, source: S, callback: F) -> Result<RegistrationToken, InsertError<S>>
    where
        S: EventSource + 'l,
        F: FnMut(S::Event, &mut S::Metadata, &mut Server) -> S::Ret + 'l;
}

impl<'l> InsertMarked<'l> for LoopHandle<'l, Server> {
    fn insert_marked<S, F>(&self, source: S, mut callback: F) -> Result<RegistrationToken, InsertError<S>>
    where
        S: EventSource + 'l,
        F: FnMut(S::Event, &mut S::Metadata, &mut Server) -> S::Ret + 'l,
    {
        self.insert_source(source, move |event, meta, state| {
            state.changed = true;
            callback(event, meta, state)
        })
    }
}

impl Server {
    /// What is being drawn changes by itself at `at` (a step of an animation
    /// drawn from the clock): an idle screen is drawn then. Asked while
    /// building a frame; the earliest of a frame's asks counts.
    pub fn redraw_at(&mut self, at: Instant) {
        self.redraw_at = Some(self.redraw_at.map_or(at, |t| t.min(at)));
    }

    /// The same, `ms` milliseconds from now.
    pub fn redraw_in_ms(&mut self, ms: u64) {
        self.redraw_at(Instant::now() + std::time::Duration::from_millis(ms.max(1)));
    }
}

/// The next step of something drawn from `since`'s clock in steps of
/// `period_ms`: how long until it changes.
pub fn until_next_step(elapsed_ms: u128, period_ms: u64) -> u64 {
    let p = period_ms.max(1) as u128;
    (p - elapsed_ms % p) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_come_at_their_period() {
        assert_eq!(until_next_step(0, 500), 500);
        assert_eq!(until_next_step(499, 500), 1);
        assert_eq!(until_next_step(500, 500), 500);
        assert_eq!(until_next_step(1234, 100), 66);
        assert_eq!(until_next_step(7, 0), 1);
    }
}
