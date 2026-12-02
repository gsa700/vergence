//! Navigate's throbber (a nod to Netscape Navigator's):
//! the icon's sextant, small, in the toolbar. While a page loads its index
//! arm sweeps slowly across the arc, as if taking a sight; when the page has
//! come the star glints and the arm settles. Fast loads barely show it; slow
//! sites get the show. Our own drawing, the icon's colors.

use std::time::{Duration, Instant};

use vergence_scene::{Color, Point, Rect};
use vergence_widgets::{Element, Length, drawing};

/// One sweep across the arc and back.
const SWEEP: f32 = 1.6;
/// How long the star glints after a page has come.
pub const GLINT: Duration = Duration::from_millis(700);
/// The toolbar's square for it.
const SIZE: f32 = 36.0;

/// What the throbber shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum State {
    /// At rest: the arm along the arc's middle.
    Still,
    /// Loading since then.
    Sweeping(Instant),
    /// The page came then.
    Glinting(Instant),
}

impl State {
    /// Whether it moves (the window draws frames while it does).
    pub fn moving(&self) -> bool {
        match self {
            State::Still => false,
            State::Sweeping(_) => true,
            State::Glinting(at) => at.elapsed() < GLINT,
        }
    }
}

/// The index arm's angle (degrees below the pivot's right, 60 to 120) at
/// time `t` seconds into a load: easing from side to side.
pub fn arm_angle(t: f32) -> f32 {
    let phase = (t / SWEEP) * std::f32::consts::TAU;
    90.0 + 26.0 * phase.sin()
}

/// The throbber as an element in the toolbar.
pub fn throbber<M: 'static>(state: State) -> Element<M> {
    let now = Instant::now();
    drawing(move |scene, _, r: Rect, _| {
        let k = r.w.min(r.h) / 16.0;
        let (ox, oy) = (r.x + (r.w - 16.0 * k) / 2.0, r.y + (r.h - 16.0 * k) / 2.0);
        let p = |x: f32, y: f32| Point::new(ox + x * k, oy + y * k);
        let gold = Color { r: 0xf2, g: 0xc6, b: 0x4e, a: 255 };
        let frame = Color { r: 0xd9, g: 0xb4, b: 0x5a, a: 255 };
        let silver = Color { r: 0xe8, g: 0xee, b: 0xf7, a: 255 };
        let edge = Color { r: 0x20, g: 0x25, b: 0x2d, a: 150 };
        let (pivot, radius) = ((7.0f32, 3.0f32), 10.5f32);
        let at = |deg: f32, rr: f32| {
            let a = deg.to_radians();
            (pivot.0 + rr * a.cos(), pivot.1 + rr * a.sin())
        };
        // The frame's arms and the arc (60 to 120 degrees below the pivot).
        for deg in [60.0, 120.0] {
            let e = at(deg, radius);
            scene.line(p(pivot.0, pivot.1), p(e.0, e.1), 1.1 * k, frame);
        }
        let steps = 10;
        for i in 0..steps {
            let a = at(60.0 + 60.0 * i as f32 / steps as f32, radius);
            let b = at(60.0 + 60.0 * (i + 1) as f32 / steps as f32, radius);
            scene.line(p(a.0, a.1), p(b.0, b.1), 1.6 * k, gold);
        }
        // The index arm.
        let angle = match state {
            State::Sweeping(since) => arm_angle(now.saturating_duration_since(since).as_secs_f32()),
            _ => 80.0,
        };
        let tip = at(angle, radius + 1.5);
        // A thin dark edge under the pale parts: they were drawn for dark
        // glass and faded on the light toolbar (navigate look milestone 1).
        scene.line(p(pivot.0, pivot.1), p(tip.0, tip.1), 2.1 * k, edge);
        scene.line(p(pivot.0, pivot.1), p(tip.0, tip.1), 1.3 * k, silver);
        scene.fill_rounded(
            Rect::new(ox + (pivot.0 - 1.2) * k, oy + (pivot.1 - 1.2) * k, 2.4 * k, 2.4 * k),
            1.2 * k,
            silver,
        );
        // The star: small at rest, bright and larger while it glints.
        let glint = match state {
            State::Glinting(at) => {
                let f = now.saturating_duration_since(at).as_secs_f32() / GLINT.as_secs_f32();
                if f < 1.0 { (std::f32::consts::PI * f).sin() } else { 0.0 }
            }
            _ => 0.0,
        };
        let (sx, sy) = (13.5f32, 3.0f32);
        let s = 1.3 + 2.2 * glint;
        let star = Color { r: 0xff, g: 0xf4, b: 0xc8, a: (150.0 + 105.0 * glint) as u8 };
        let (w, we) = ((0.9 + 0.4 * glint) * k, (1.7 + 0.4 * glint) * k);
        scene.line(p(sx - s - 0.3, sy), p(sx + s + 0.3, sy), we, edge);
        scene.line(p(sx, sy - s - 0.3), p(sx, sy + s + 0.3), we, edge);
        scene.line(p(sx - s, sy), p(sx + s, sy), w, star);
        scene.line(p(sx, sy - s), p(sx, sy + s), w, star);
    })
    .width(Length::Fixed(SIZE))
    .height(Length::Fixed(SIZE))
    .name("Loading")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arm_stays_on_the_arc() {
        for i in 0..100 {
            let a = arm_angle(i as f32 * 0.05);
            assert!((60.0..=120.0).contains(&a), "{a}");
        }
        assert_eq!(arm_angle(0.0), 90.0);
    }

    #[test]
    fn a_glint_ends() {
        assert!(!State::Still.moving());
        assert!(State::Sweeping(Instant::now()).moving());
        assert!(State::Glinting(Instant::now()).moving());
        assert!(!State::Glinting(Instant::now() - GLINT).moving());
    }
}
