//! A program's own motion ([`crate::Program::animating`]): a change that
//! takes time (an album unfolding, a cover turning over, a fade), worked
//! out from the clock each frame. With reduced motion (the desktop's, or
//! the program's own setting) every change is instant.

use std::time::{Duration, Instant};

use crate::Input;

/// One change from 0 to 1 over a time, eased.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    pub start: Instant,
    pub duration: Duration,
}

impl Tween {
    /// A change starting now, taking `ms` milliseconds (none with `reduced`).
    pub fn new(ms: u64, reduced: bool) -> Tween {
        Tween { start: Instant::now(), duration: Duration::from_millis(if reduced { 0 } else { ms }) }
    }

    /// How far it has come at `now`, 0 to 1, not eased.
    pub fn linear(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
    }

    /// How far it has come, eased out (fast at first, settling at the end).
    pub fn out(&self, now: Instant) -> f32 {
        ease_out(self.linear(now))
    }

    /// Eased in and out (a turn that starts and ends gently).
    pub fn in_out(&self, now: Instant) -> f32 {
        ease_in_out(self.linear(now))
    }

    pub fn running(&self, now: Instant) -> bool {
        self.linear(now) < 1.0
    }
}

/// How long controls that come with the pointer take to come, and to go,
/// in milliseconds: quick to come, slower to go.
pub const REVEAL_IN: u64 = 140;
pub const REVEAL_OUT: u64 = 360;

/// Controls laid over what a window shows (a player's over its video, a
/// viewer's arrows over its picture) that come when the pointer moves and
/// go a while after it rests, fading both ways. The program hands it what
/// its window saw ([`crate::Program::saw`]), asks [`Reveal::shown`] with
/// its own reasons to keep them (the pointer resting on them, one of them
/// held), and draws them at [`Reveal::opacity`]; [`Reveal::turned`] from
/// `saw_changed` starts the fade, and [`Reveal::animating`] asks for its
/// frames.
#[derive(Debug, Clone)]
pub struct Reveal {
    after: Duration,
    /// Where the pointer last was and when it last moved; none: it has
    /// left the window.
    pointer: Option<((f32, f32), Instant)>,
    /// They showed when last looked at.
    was: bool,
    /// Coming (true) or going, and how far.
    fade: Option<(bool, Tween)>,
}

impl Reveal {
    /// Showing at first, as if the pointer had just moved, and going once
    /// it has rested for `after`.
    pub fn new(after: Duration) -> Reveal {
        Reveal { after, pointer: Some(((0.0, 0.0), Instant::now())), was: true, fade: None }
    }

    /// Not showing at first (the pointer is taken to be elsewhere): they
    /// come when it first moves.
    pub fn hidden(after: Duration) -> Reveal {
        Reveal { after, pointer: None, was: false, fade: None }
    }

    /// The pointer moving, a press, the wheel or a key brings them back
    /// (and keeps them a while); the pointer gone from the window, they go.
    pub fn saw(&mut self, input: &Input) {
        let now = Instant::now();
        match input {
            Input::PointerMoved { x, y, .. } | Input::Button { x, y, .. } | Input::Scroll { x, y, .. } => {
                self.pointer = Some(((*x, *y), now))
            }
            Input::PointerLeft => self.pointer = None,
            Input::Key { pressed: true, .. } => {
                self.pointer = Some((self.pointer.map_or((0.0, 0.0), |(at, _)| at), now))
            }
            _ => {}
        }
    }

    /// Where the pointer is, in the window; none: it has left.
    pub fn pointer(&self) -> Option<(f32, f32)> {
        self.pointer.map(|(at, _)| at)
    }

    /// Whether they show now: for the program's own reason (`kept`), or
    /// because the pointer moved not long ago.
    pub fn shown(&self, kept: bool) -> bool {
        kept || self.pointer.is_some_and(|(_, when)| when.elapsed() < self.after)
    }

    /// Looks whether they have just come or gone (`shown`: what
    /// [`Reveal::shown`] says now) and starts their fade if so, none with
    /// `reduced` motion. True if they turned.
    pub fn turned(&mut self, shown: bool, reduced: bool) -> bool {
        if std::mem::replace(&mut self.was, shown) == shown {
            return false;
        }
        self.fade = Some((shown, Tween::new(if shown { REVEAL_IN } else { REVEAL_OUT }, reduced)));
        true
    }

    /// How much of them shows now, 0 to 1: all or nothing, but while they
    /// fade.
    pub fn opacity(&self, shown: bool) -> f32 {
        let now = Instant::now();
        match self.fade {
            Some((true, t)) if t.running(now) => t.out(now),
            Some((false, t)) if t.running(now) => 1.0 - t.out(now),
            _ => shown as u8 as f32,
        }
    }

    /// Only while they fade, and a moment past its end, so the last frame
    /// drawn is the settled one and not one a breath short.
    pub fn animating(&self) -> bool {
        self.fade.is_some_and(|(_, t)| t.start.elapsed() < t.duration + Duration::from_millis(60))
    }

    /// How long until they go if the pointer stays at rest, for a program
    /// that nothing else wakes by then. None: the pointer has left, or the
    /// time is up.
    pub fn rest_left(&self) -> Option<Duration> {
        let (_, when) = self.pointer?;
        self.after.checked_sub(when.elapsed()).filter(|d| !d.is_zero())
    }
}

/// Cubic ease-out.
pub fn ease_out(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Cubic ease-in-out.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// `a` to `b` by `t`.
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tween_runs_its_time_and_reduced_motion_is_instant() {
        let t = Tween::new(330, false);
        assert!(t.running(t.start));
        assert_eq!(t.linear(t.start), 0.0);
        assert_eq!(t.out(t.start + Duration::from_millis(330)), 1.0);
        assert!(!t.running(t.start + Duration::from_millis(400)));
        let r = Tween::new(330, true);
        assert_eq!(r.out(r.start), 1.0);
        assert!(!r.running(r.start));
    }

    #[test]
    fn controls_come_with_the_pointer_and_go_after_it_rests() {
        // Showing at first, and for as long as the pointer has not rested.
        let mut r = Reveal::new(Duration::from_secs(3));
        assert!(r.shown(false) && r.rest_left().is_some());
        assert!(!r.turned(true, false), "no fade at the start: they were there");
        assert_eq!(r.opacity(true), 1.0);
        // The pointer gone from the window: they go, fading; kept, they stay.
        r.saw(&Input::PointerLeft);
        assert_eq!((r.pointer(), r.rest_left()), (None, None));
        assert!(!r.shown(false) && r.shown(true));
        assert!(r.turned(false, false) && r.animating());
        assert!(r.opacity(false) > 0.0, "going, not gone");
        assert!(!r.turned(false, false), "one fade a turn");
        // With reduced motion they are there or not, at once.
        let mut r = Reveal::new(Duration::ZERO);
        assert!(!r.shown(false), "a rest of no time is over at once");
        // Hidden at first: nothing to fade away, there when kept.
        let mut h = Reveal::hidden(Duration::from_secs(3));
        assert!(!h.shown(false) && !h.turned(false, false) && h.opacity(false) == 0.0);
        assert!(h.turned(true, false) && h.animating());
        assert!(r.turned(false, true));
        assert_eq!(r.opacity(false), 0.0);
    }

    #[test]
    fn easing_starts_at_zero_and_ends_at_one() {
        for f in [ease_out, ease_in_out] {
            assert_eq!(f(0.0), 0.0);
            assert_eq!(f(1.0), 1.0);
            assert!(f(0.5) > 0.0 && f(0.5) < 1.0);
        }
        assert!(ease_out(0.25) > 0.25, "out moves fast first");
        assert_eq!(mix(10.0, 20.0, 0.5), 15.0);
    }
}
