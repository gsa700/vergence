//! A player's transport buttons: previous, play, pause, next, stop, and
//! beside them sound, the queue and the whole screen, as
//! AlbumWall's play bar has them (the Avalonia app's Button.transport): the
//! glyph on a faint round disc that darkens under the pointer. The glyphs
//! are the one copy in vergence-render (drawn by AlbumWall's bar and by the
//! server on Now Playing's card too), so every player's look alike; the
//! colors here are the theme's, where AlbumWall takes its own from a cover.

use vergence_scene::{Color, Point, Rect, Scene};

pub use vergence_render::transport::Glyph;

use crate::{Align, ButtonLook, Element, Length, Theme, button, drawing, label, panel, stack};

/// The size of a transport button, and of the one that plays and pauses.
pub const SIZE: f32 = 32.0;
pub const PLAY_SIZE: f32 = 40.0;

/// What a transport button shows: one of the shared glyphs, or one of the
/// toolkit's own beside them, drawn in the same hand (solid shapes and 1.6
/// point strokes in a small box) for what a player's bar has besides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    Glyph(Glyph),
    /// A speaker, sounding.
    Sound,
    /// A speaker, crossed out.
    Muted,
    /// The queue: a list.
    Queue,
    /// To the whole screen: four corners pointing out.
    Fullscreen,
    /// Back from the whole screen: four corners pointing in.
    Windowed,
    /// Back, and on, by a count of seconds: an arrow turning round the
    /// count, which is written in its middle.
    Back(u8),
    Forward(u8),
    /// Subtitles: a caption's box with words in it.
    Subtitles,
    /// A step back, and on, through a set (a viewer's pictures): a
    /// chevron.
    StepBack,
    StepOn,
}

impl From<Glyph> for Mark {
    fn from(g: Glyph) -> Mark {
        Mark::Glyph(g)
    }
}

/// A mark in `ink`, centered in `r`.
fn draw(scene: &mut Scene, mark: Mark, r: Rect, ink: Color) {
    // Each of our own in a box 14 by 12, as the shared glyphs are in theirs.
    let (x0, y0) = (r.x + (r.w - 14.0) / 2.0, r.y + (r.h - 12.0) / 2.0);
    let at = |x: f32, y: f32| Point::new(x0 + x, y0 + y);
    let solid = |scene: &mut Scene, x: f32, y: f32, w: f32, h: f32| {
        scene.fill(Rect::new(x0 + x, y0 + y, w, h), ink);
    };
    // The speaker: its body, and its cone widening to the right (in strips).
    let speaker = |scene: &mut Scene| {
        solid(scene, 0.0, 4.0, 3.0, 4.0);
        let strips = 16;
        for k in 0..strips {
            let t = (k as f32 + 0.5) / strips as f32;
            let half = 2.0 + 3.6 * t;
            solid(scene, 3.0 + 4.0 * k as f32 / strips as f32, 6.0 - half, 4.0 / strips as f32 + 0.05, 2.0 * half);
        }
    };
    match mark {
        Mark::Glyph(g) => vergence_render::transport::draw(scene, g, r, ink),
        Mark::Sound => {
            speaker(scene);
            // Two waves: arcs about the cone's mouth, each a few short strokes.
            for radius in [3.0f32, 5.6] {
                let steps = 6;
                for k in 0..steps {
                    let a = |i: usize| (-52.0 + 104.0 * i as f32 / steps as f32).to_radians();
                    let p = |i: usize| at(8.0 + radius * a(i).cos(), 6.0 + radius * a(i).sin());
                    scene.line(p(k), p(k + 1), 1.6, ink);
                }
            }
        }
        Mark::Muted => {
            speaker(scene);
            scene.line(at(9.6, 3.6), at(13.6, 8.4), 1.6, ink);
            scene.line(at(13.6, 3.6), at(9.6, 8.4), 1.6, ink);
        }
        Mark::Queue => {
            for y in [0.4, 5.0, 9.6] {
                scene.fill_rounded(Rect::new(x0, y0 + y, 2.2, 2.0), 1.0, ink);
                scene.fill_rounded(Rect::new(x0 + 4.2, y0 + y, 9.8, 2.0), 1.0, ink);
            }
        }
        Mark::Back(_) | Mark::Forward(_) => {
            // Most of a circle about the button's middle, open at the top
            // beside its arrowhead: turning clockwise for on, the other way
            // for back. The count is the button's (a label over this).
            let back = matches!(mark, Mark::Back(_));
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            let radius = r.w.min(r.h) * 0.3;
            let mirror = if back { -1.0 } else { 1.0 };
            let on = |deg: f32| {
                let a = deg.to_radians();
                Point::new(cx + mirror * radius * a.sin(), cy - radius * a.cos())
            };
            let (from, to, steps) = (62.0f32, 378.0f32, 28);
            for k in 0..steps {
                let a = |i: usize| from + (to - from) * i as f32 / steps as f32;
                scene.line(on(a(k)), on(a(k + 1)), 1.6, ink);
            }
            // The head, where the turning arrives: two strokes back from it.
            let tip = on(to);
            let a = to.to_radians();
            for lean in [-38.0f32, 52.0] {
                let d = a + lean.to_radians();
                let (dx, dy) = (d.cos(), d.sin());
                scene.line(tip, Point::new(tip.x - mirror * 3.6 * dx, tip.y - 3.6 * dy), 1.6, ink);
            }
        }
        Mark::StepBack | Mark::StepOn => {
            // Two strokes meeting at the chevron's point.
            let (point, open) = if mark == Mark::StepBack { (4.6, 9.4) } else { (9.4, 4.6) };
            scene.line(at(open, 1.0), at(point, 6.0), 2.0, ink);
            scene.line(at(point, 6.0), at(open, 11.0), 2.0, ink);
        }
        Mark::Subtitles => {
            scene.stroke(Rect::new(x0, y0 + 0.5, 14.0, 11.0), 2.4, 1.6, ink);
            solid(scene, 2.8, 4.0, 3.4, 1.6);
            solid(scene, 7.6, 4.0, 3.6, 1.6);
            solid(scene, 2.8, 7.2, 5.6, 1.6);
            solid(scene, 9.8, 7.2, 1.4, 1.6);
        }
        Mark::Fullscreen | Mark::Windowed => {
            // A corner: two solid arms 2 thick; pointing out, its angle is at
            // the box's corner; pointing in, at the middle of the box's quarter.
            let arm = 4.6;
            for (cx, cy, sx, sy) in
                [(0.0, 0.0, 1.0, 1.0), (14.0, 0.0, -1.0, 1.0), (14.0, 12.0, -1.0, -1.0), (0.0, 12.0, 1.0, -1.0)]
            {
                let (px, py, dx, dy): (f32, f32, f32, f32) = if mark == Mark::Fullscreen {
                    (cx, cy, sx, sy)
                } else {
                    (cx + sx * arm, cy + sy * (arm - 0.6), -sx, -sy)
                };
                let (w, h) = (arm * dx, 2.0 * dy);
                solid(scene, px.min(px + w), py.min(py + h), w.abs(), h.abs());
                let (w, h) = (2.0 * dx, (arm - 0.6) * dy);
                solid(scene, px.min(px + w), py.min(py + h), w.abs(), h.abs());
            }
        }
    }
}

/// A round transport button `size` points across, named for the screen
/// reader and the hover word; None for one that cannot be used now (drawn
/// faint).
pub fn transport<M: Clone + 'static>(
    mark: impl Into<Mark>,
    size: f32,
    name: &str,
    on: Option<M>,
    t: &Theme,
) -> Element<M> {
    let mark = mark.into();
    let enabled = on.is_some();
    let disc = Color { a: 0x18, ..t.text };
    let drawn = drawing(move |scene, _, r: Rect, t: &Theme| {
        let ink = if enabled { t.text } else { Color { a: 90, ..t.text } };
        draw(scene, mark, r, ink);
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size));
    // A count of seconds is written in the arrow's middle.
    let face = match mark {
        Mark::Back(n) | Mark::Forward(n) => stack(vec![
            drawn,
            panel(label(n.to_string()).size(9.0).weight(700))
                .align(Align::Center)
                .width(Length::Fixed(size))
                .height(Length::Fixed(size)),
        ]),
        _ => drawn,
    };
    let b = button(face)
        .look(ButtonLook::Custom { fill: Some(disc), edge: None, radius: size / 2.0 })
        .padding(0.0)
        .name(name);
    match on {
        Some(m) => b.on_press(m),
        None => b,
    }
}
