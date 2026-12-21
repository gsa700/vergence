//! The blue output meters: a peak-reading needle on a blue-lit face, the
//! look of a power amplifier's output meters (our own drawing, no maker's
//! face or name), the fourth meter style on a click.
//!
//! - **The face**: a sky blue lit from behind, brightest low in its middle,
//!   navy ink, an arc and its ticks, "dB" and "OUTPUT" under them, a black
//!   needle and a dark lip over its pivot; drawn at the VU's 190 x 124 and
//!   scaled to where it is laid out, so the two styles take the same room.
//! - **An even dB scale**, -60 to 0 dBFS of the PEAK: each 10 dB the same
//!   step of the arc (a VU's scale is in volts and crowds to the top).
//! - **Peak ballistics**: up at once (10 ms to the level), back slowly (20 dB
//!   a second), so the needle flicks with every beat and sinks between them.
//! - **The battery**: a needle at rest asks for nothing, as the VU's.

use vergence_scene::{Color, Point, Rect, Scene};
use vergence_text::Fonts;

const FACE_W: f32 = 190.0;
const FACE_H: f32 = 124.0;
const PIVOT: (f32, f32) = (95.0, 132.0);
const ARC_R: f32 = 92.0;
const NEEDLE_R: f32 = 108.0;
/// The scale's foot, in dBFS: the needle's stop.
pub const FLOOR_DB: f64 = -60.0;
/// How fast the needle rises: the time it takes most of the way (10 ms).
const RISE: f64 = 0.010;
/// How fast it falls: 20 dB a second, as a share of the arc.
const FALL: f64 = 20.0 / -FLOOR_DB;

/// One needle, 0 at the stop to 1 at 0 dBFS (past it to its pin at 1.05).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Needle {
    pub x: f64,
    target: f64,
    resting: bool,
}

impl Default for Needle {
    fn default() -> Needle {
        Needle { x: 0.0, target: 0.0, resting: true }
    }
}

/// Where a peak level in dBFS sits on the arc.
pub fn position(db: f64) -> f64 {
    if db.is_finite() { ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.05) } else { 0.0 }
}

impl Needle {
    /// The peak to show, in dBFS (negative infinity: silence, paused).
    pub fn level(&mut self, dbfs: f64) {
        let target = position(dbfs);
        if self.resting && target == self.target {
            return;
        }
        self.target = target;
        self.resting = false;
    }

    pub fn step(&mut self, seconds: f64) {
        if self.resting {
            return;
        }
        let dt = seconds.clamp(0.001, 0.05);
        if self.target > self.x {
            self.x += (self.target - self.x) * (1.0 - (-dt / RISE).exp());
        } else {
            self.x = (self.x - FALL * dt).max(self.target);
        }
        if (self.x - self.target).abs() < 0.0005 {
            self.x = self.target;
            self.resting = true;
        }
    }

    pub fn resting(&self) -> bool {
        self.resting
    }
}

fn at(pos: f32, r: f32) -> (f32, f32) {
    let a = (-46.0 + 92.0 * pos).to_radians();
    (PIVOT.0 + r * a.sin(), PIVOT.1 - r * a.cos())
}

const INK: Color = Color::rgb(0x0C, 0x26, 0x44);
const NEEDLE: Color = Color::rgb(0x0B, 0x0E, 0x12);
const LIP: Color = Color::rgb(0x0B, 0x1E, 0x33);
const RIM: Color = Color::rgb(0x1C, 0x4C, 0x76);

/// The face's light: pale at its center low on the face to a deeper blue at its edge.
fn glow(t: f32) -> Color {
    let stops = [(0.0, (0xCF, 0xF1, 0xFF)), (0.55, (0x72, 0xCB, 0xF4)), (1.0, (0x2F, 0x93, 0xD6))];
    let t = t.clamp(0.0, 1.0);
    let (a, b) = if t > stops[1].0 { (stops[1], stops[2]) } else { (stops[0], stops[1]) };
    let u = (t - a.0) / (b.0 - a.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * u).round() as u8;
    Color::rgb(m(a.1.0, b.1.0), m(a.1.1, b.1.1), m(a.1.2, b.1.2))
}

/// Ink text centered on `at`'s x, its baseline at its y.
fn centered(scene: &mut Scene, fonts: &mut Fonts, face: vergence_text::FaceId, size: f32, at: Point, s: &str) {
    let w = vergence_render::text(scene, fonts, face, size, Color::rgba(0, 0, 0, 0), Point::new(-1e5, -1e5), s);
    vergence_render::text(scene, fonts, face, size, INK, Point::new(at.x - w / 2.0, at.y), s);
}

/// Draws one meter with its needle at `x`, scaled into `r`.
pub fn draw(scene: &mut Scene, fonts: &mut Fonts, r: Rect, x: f32, mono: &str, sans: &str) {
    let k = (r.w / FACE_W).min(r.h / FACE_H);
    let (ox, oy) = (r.x + (r.w - FACE_W * k) / 2.0, r.y + (r.h - FACE_H * k) / 2.0);
    let p = |(fx, fy): (f32, f32)| Point::new(ox + fx * k, oy + fy * k);
    let face = Rect::new(ox, oy, FACE_W * k, FACE_H * k);
    scene.push_clip(face, 10.0 * k);
    scene.fill_rounded(face, 10.0 * k, glow(1.0));
    let (cx, cy) = (ox + FACE_W * k * 0.5, oy + FACE_H * k * 0.72);
    let reach = FACE_W * k * 0.72;
    for i in (0..24).rev() {
        let t = i as f32 / 24.0;
        let rr = reach * t.max(0.02);
        scene.fill_rounded(Rect::new(cx - rr, cy - rr, rr * 2.0, rr * 2.0), rr, glow(t));
    }
    // The arc, and its ticks hanging under it: long each 10 dB, short between.
    let n = 40;
    for s in 0..n {
        let (a, b) = (s as f32 / n as f32, (s + 1) as f32 / n as f32);
        scene.line(p(at(a, ARC_R)), p(at(b, ARC_R)), 2.2 * k, INK);
    }
    let numbers = fonts.face(mono, 500, false).or_else(|| fonts.face(sans, 500, false));
    for step in 0..=12 {
        let pos = step as f32 / 12.0;
        let major = step % 2 == 0;
        scene.line(
            p(at(pos, ARC_R)),
            p(at(pos, ARC_R - if major { 9.0 } else { 5.0 })),
            if major { 3.0 } else { 1.6 } * k,
            INK,
        );
        if let (true, Some(face)) = (major, numbers) {
            let text = format!("{}", 60 - step * 5);
            let size = 11.0 * k;
            let (lx, ly) = at(pos, ARC_R + 11.0);
            let w =
                vergence_render::text(scene, fonts, face, size, Color::rgba(0, 0, 0, 0), Point::new(-1e5, -1e5), &text);
            // Kept inside the face: at the arc's ends a centered number would hang off it.
            let x0 = (ox + lx * k - w / 2.0).clamp(ox + 4.0 * k, ox + (FACE_W - 4.0) * k - w);
            vergence_render::text(scene, fonts, face, size, INK, Point::new(x0, oy + ly * k + size * 0.35), &text);
        }
    }
    if let Some(face) = fonts.face(sans, 600, false) {
        centered(scene, fonts, face, 11.0 * k, Point::new(p(PIVOT).x, oy + 70.0 * k), "dB");
        centered(scene, fonts, face, 9.0 * k, Point::new(p(PIVOT).x, oy + 88.0 * k), "OUTPUT");
    }
    scene.line(p(PIVOT), p(at(x, NEEDLE_R)), 1.8 * k, NEEDLE);
    scene.fill(Rect::new(ox + 0.5 * k, oy + 106.0 * k, (FACE_W - 1.0) * k, (FACE_H - 106.0) * k), LIP);
    scene.pop_clip();
    scene.stroke(face, 10.0 * k, 1.0, RIM);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_is_even_in_db() {
        assert_eq!(position(-60.0), 0.0);
        assert!((position(-30.0) - 0.5).abs() < 1e-9);
        assert!((position(0.0) - 1.0).abs() < 1e-9);
        assert!((position(-50.0) - position(-60.0) - (position(-10.0) - position(-20.0))).abs() < 1e-9);
        assert_eq!(position(f64::NEG_INFINITY), 0.0);
        assert_eq!(position(9.0), 1.05, "held at its pin");
    }

    #[test]
    fn up_at_once_and_down_slowly() {
        let mut n = Needle::default();
        n.level(-6.0);
        let target = position(-6.0);
        // Two 33 ms ticks: there already.
        n.step(1.0 / 30.0);
        n.step(1.0 / 30.0);
        assert!(n.x > target * 0.98, "rose to {}", n.x);
        // Silence: 20 dB a second down, so half a second later 10 dB lower.
        n.level(f64::NEG_INFINITY);
        for _ in 0..15 {
            n.step(1.0 / 30.0);
        }
        let fell = (target - n.x) * -FLOOR_DB;
        assert!((fell - 10.0).abs() < 0.5, "fell {fell} dB");
        for _ in 0..120 {
            n.step(1.0 / 30.0);
        }
        assert!(n.x == 0.0 && n.resting(), "at its stop: {}", n.x);
    }
}
