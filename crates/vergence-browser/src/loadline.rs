//! The load line: a thin line in the accent along the address field's
//! bottom edge, as long as the front page has loaded, springing forward at
//! each step WebKit tells (a hair past it, then back) and fading once the
//! page has come. It replaces the throbber; Reload turned Stop says a page
//! is loading too. Frames are drawn only while it moves or fades, not for
//! the whole of a slow load.

use std::time::{Duration, Instant};

use vergence_scene::{Color, Rect};
use vergence_widgets::{Element, Length, drawing};

/// How long a step's spring takes.
const SPRING: Duration = Duration::from_millis(550);
/// Once the page has come: full a moment, then fading.
const HOLD: Duration = Duration::from_millis(150);
const FADE: Duration = Duration::from_millis(350);
/// Its thickness, and how far in from the field's rounded ends.
const THICK: f32 = 2.0;
const INSET: f32 = 2.0;

/// Where the line is going, from where, since when; and when the page came
/// (None: still loading, or nothing loading and nothing shown).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoadLine {
    from: f64,
    to: f64,
    since: Instant,
    done: Option<Instant>,
    /// A load is under way (or its line still fading).
    shown: bool,
}

impl LoadLine {
    pub fn new() -> LoadLine {
        LoadLine { from: 0.0, to: 0.0, since: Instant::now(), done: None, shown: false }
    }

    /// The front page's progress (0 to 1) and whether it is loading, as
    /// WebKit last told them. A new load starts the line from nothing.
    pub fn follow(&mut self, progress: f64, loading: bool, now: Instant) {
        let progress = progress.clamp(0.0, 1.0);
        match (loading, self.shown && self.done.is_none()) {
            (true, false) => {
                *self = LoadLine { from: 0.0, to: progress, since: now, done: None, shown: true };
            }
            (true, true) if progress > self.to => self.step(progress, now),
            (false, true) => {
                self.step(1.0, now);
                self.done = Some(now);
            }
            _ => {}
        }
    }

    /// Another tab in front: its load, drawn where it is, no spring.
    pub fn snap(&mut self, progress: f64, loading: bool, now: Instant) {
        // Its spring already over: nothing moves, no frames.
        let since = now.checked_sub(SPRING).unwrap_or(now);
        *self = if loading {
            LoadLine { from: progress, to: progress, since, done: None, shown: true }
        } else {
            LoadLine::new()
        };
    }

    fn step(&mut self, to: f64, now: Instant) {
        self.from = self.length(now);
        self.to = to;
        self.since = now;
    }

    /// How long the line is now, 0 to a hair over 1.
    pub fn length(&self, now: Instant) -> f64 {
        let k = (now.saturating_duration_since(self.since).as_secs_f64() / SPRING.as_secs_f64()).min(1.0);
        self.from + (self.to - self.from) * spring(k)
    }

    /// How strongly it shows now, 0 to 1.
    pub fn alpha(&self, now: Instant) -> f64 {
        if !self.shown {
            return 0.0;
        }
        match self.done {
            None => 1.0,
            Some(at) => {
                let t = now.saturating_duration_since(at);
                if t < HOLD { 1.0 } else { (1.0 - (t - HOLD).as_secs_f64() / FADE.as_secs_f64()).max(0.0) }
            }
        }
    }

    /// Frames are wanted: springing, or fading.
    pub fn moving(&self, now: Instant) -> bool {
        self.shown
            && (now.saturating_duration_since(self.since) < SPRING
                || self.done.is_some_and(|at| now.saturating_duration_since(at) < HOLD + FADE))
    }

    /// The line over the address field (a stack's top layer: as large as
    /// the field), in `color`.
    pub fn element<M: 'static>(&self, color: Color, now: Instant) -> Element<M> {
        let (length, alpha) = (self.length(now), self.alpha(now));
        drawing(move |scene, _fonts, r, _theme| {
            if alpha <= 0.0 || length <= 0.0 {
                return;
            }
            let w = ((r.w - 2.0 * INSET) as f64 * length.min(1.0)) as f32;
            let a = (color.a as f64 * alpha).round() as u8;
            scene.fill(
                Rect::new(r.x + INSET, r.y + r.h - THICK - 1.0, w, THICK),
                Color::rgba(color.r, color.g, color.b, a),
            );
        })
        .width(Length::FILL)
        .height(Length::FILL)
    }
}

/// An ease out with a little spring: past 1 by a hair near the end, then
/// settling on it (the mock-up's cubic-bezier(.3, 1.25, .5, 1)).
fn spring(k: f64) -> f64 {
    const BACK: f64 = 0.9;
    let x = k.clamp(0.0, 1.0) - 1.0;
    1.0 + (BACK + 1.0) * x * x * x + BACK * x * x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_springs_a_hair_past_and_settles() {
        assert!(spring(0.0).abs() < 1e-12);
        assert!((spring(1.0) - 1.0).abs() < 1e-12);
        let peak = (0..=100).map(|i| spring(i as f64 / 100.0)).fold(0.0, f64::max);
        assert!(peak > 1.0 && peak < 1.06, "{peak}");
    }

    #[test]
    fn a_load_grows_the_line_then_it_fades() {
        let t0 = Instant::now();
        let mut l = LoadLine::new();
        assert_eq!(l.alpha(t0), 0.0);
        assert!(!l.moving(t0));
        l.follow(0.3, true, t0);
        assert!(l.moving(t0));
        let later = t0 + SPRING;
        assert!((l.length(later) - 0.3).abs() < 1e-9);
        assert!(!l.moving(later), "still between steps: no frames");
        // A smaller progress (a redirect's) does not pull it back.
        l.follow(0.2, true, later);
        assert!((l.length(later + SPRING) - 0.3).abs() < 1e-9);
        // Come: to the end, held, faded, gone.
        let done = later + SPRING;
        l.follow(1.0, false, done);
        assert!((l.length(done + SPRING) - 1.0).abs() < 1e-9);
        assert_eq!(l.alpha(done + HOLD / 2), 1.0);
        assert!(l.alpha(done + HOLD + FADE / 2) > 0.3 && l.alpha(done + HOLD + FADE / 2) < 0.7);
        assert_eq!(l.alpha(done + HOLD + FADE), 0.0);
        assert!(!l.moving(done + HOLD + FADE + SPRING));
        // The next load starts from nothing.
        l.follow(0.1, true, done + Duration::from_secs(3));
        assert!(l.length(done + Duration::from_secs(3)).abs() < 1e-12);
    }

    #[test]
    fn another_tab_snaps_to_its_own_load() {
        let t0 = Instant::now();
        let mut l = LoadLine::new();
        l.snap(0.6, true, t0);
        assert_eq!((l.length(t0), l.alpha(t0)), (0.6, 1.0));
        assert!(!l.moving(t0));
        l.snap(1.0, false, t0);
        assert_eq!(l.alpha(t0), 0.0);
    }
}
