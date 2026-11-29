//! Key repeat for pages. The server sends a key once when pressed and once
//! when let go; repeating a held key is the client's (as the toolkit does in
//! vergence-ui), at the session's rate and delay (WinEvent::Repeat). WebKit
//! hears each repeat as another key down, as on every other platform.

/// The keys that never repeat: the modifiers and the locks (by evdev code),
/// as xkb's keymaps mark them.
const NO_REPEAT: &[u32] = &[
    29,  // Left Ctrl
    97,  // Right Ctrl
    42,  // Left Shift
    54,  // Right Shift
    56,  // Left Alt
    100, // Right Alt (AltGr)
    125, // Left Super
    126, // Right Super
    58,  // Caps Lock
    69,  // Num Lock
    70,  // Scroll Lock
];

/// Whether holding the key (an evdev code) repeats it.
pub fn repeats(evdev: u32) -> bool {
    !NO_REPEAT.contains(&evdev)
}

/// Which key repeats now, and how fast. Each start has a number of its own,
/// so a timer from an earlier one knows it is stale.
#[derive(Debug)]
pub struct KeyRepeat {
    /// Repeats a second (0: none) and the delay before the first, in ms.
    pub rate: i32,
    pub delay: i32,
    held: Option<(u32, u32)>,
    started: u64,
}

impl Default for KeyRepeat {
    /// Until the server says: a common default (25 a second after 600 ms).
    fn default() -> KeyRepeat {
        KeyRepeat { rate: 25, delay: 600, held: None, started: 0 }
    }
}

impl KeyRepeat {
    /// The server's rate and delay; what repeats now stops (the next press
    /// takes the new ones).
    pub fn set(&mut self, rate: i32, delay: i32) {
        self.rate = rate.clamp(0, 1000);
        self.delay = delay.clamp(0, 10_000);
        self.stop();
    }

    /// A key pressed in view `window`: the start's number if it repeats
    /// (its timer goes off after `delay`, then every `interval`).
    pub fn press(&mut self, window: u32, key: u32) -> Option<u64> {
        if !repeats(key) {
            // A modifier pressed while a letter is held does not stop it.
            return None;
        }
        self.started += 1;
        self.held = (self.rate > 0).then_some((window, key));
        self.held.map(|_| self.started)
    }

    /// A key let go: the repeat stops if it was that key.
    pub fn release(&mut self, key: u32) {
        if self.held.is_some_and(|(_, k)| k == key) {
            self.stop();
        }
    }

    /// The view lost the keyboard (or closed): its repeat stops.
    pub fn leave(&mut self, window: u32) {
        if self.held.is_some_and(|(w, _)| w == window) {
            self.stop();
        }
    }

    pub fn stop(&mut self) {
        self.held = None;
        self.started += 1;
    }

    /// What start `n`'s timer repeats: the view and key, or None if it is
    /// stale (let go, or another key since).
    pub fn current(&self, n: u64) -> Option<(u32, u32)> {
        if n == self.started { self.held } else { None }
    }

    /// Between repeats, in ms (at least 1).
    pub fn interval(&self) -> u32 {
        (1000 / self.rate.max(1)).max(1) as u32
    }

    /// Before the first repeat, in ms (at least 1).
    pub fn first(&self) -> u32 {
        self.delay.max(1) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 30;
    const B: u32 = 48;
    const SHIFT: u32 = 42;

    #[test]
    fn a_held_key_repeats_until_let_go() {
        let mut r = KeyRepeat::default();
        r.set(30, 500);
        assert_eq!((r.first(), r.interval()), (500, 33));
        let n = r.press(1, A).unwrap();
        assert_eq!(r.current(n), Some((1, A)));
        // Shift pressed while A is held: A goes on repeating.
        assert_eq!(r.press(1, SHIFT), None);
        assert_eq!(r.current(n), Some((1, A)));
        r.release(SHIFT);
        assert_eq!(r.current(n), Some((1, A)));
        r.release(A);
        assert_eq!(r.current(n), None);
    }

    #[test]
    fn another_key_takes_over_and_the_old_timer_is_stale() {
        let mut r = KeyRepeat::default();
        let a = r.press(1, A).unwrap();
        let b = r.press(1, B).unwrap();
        assert_eq!(r.current(a), None);
        assert_eq!(r.current(b), Some((1, B)));
        // Letting go of A, no longer repeating, leaves B's alone.
        r.release(A);
        assert_eq!(r.current(b), Some((1, B)));
    }

    #[test]
    fn leaving_or_no_rate_stops_it() {
        let mut r = KeyRepeat::default();
        let n = r.press(2, A).unwrap();
        r.leave(1);
        assert_eq!(r.current(n), Some((2, A)));
        r.leave(2);
        assert_eq!(r.current(n), None);
        r.set(0, 400);
        assert_eq!(r.press(2, A), None);
        assert!(!repeats(SHIFT) && repeats(A) && repeats(14), "Backspace repeats, Shift does not");
    }
}
