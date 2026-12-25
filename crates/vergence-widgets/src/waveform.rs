//! A sound's waveform: for each slice of it the lowest and highest sample of
//! two channels, drawn as they come, the part played in the accent color and
//! a line where the playing is. FileView's preview draws it ([`waveform`]);
//! in the Media Player it is the position too ([`wave_slider`]).

use vergence_scene::{Color, Rect};

use crate::{Element, Length, SliderColors, Theme, drawing, panel, slider, stack};

/// One slice, for each of two channels: the lowest and the highest sample,
/// and its loudness (root mean square; 0 where it is not known).
pub type Slice = [(f32, f32, f32); 2];

/// How much of its color the peaks keep, the loudness in front of them in all
/// of it: a loud record's peaks are a wall, its loudness still has a shape.
const PEAKS: f32 = 0.42;

/// The waveform drawn so far: `have` of `slices` slices (the rest is still to
/// come: its middle line alone), a row for each side if `stereo`, `played`
/// (0 to 1) of it in the accent color. `scale`: the screen's pixels to a
/// point, for bars that meet at its pixels.
pub fn waveform<M>(have: Vec<Slice>, slices: u32, stereo: bool, played: f32, scale: f32) -> Element<M> {
    drawing(move |scene, _, r: Rect, t: &Theme| {
        let lanes = if stereo { 2 } else { 1 };
        let lane_h = r.h / lanes as f32;
        let bars = bars(&have, slices, r.x, r.w, scale);
        let told = have.iter().any(|s| s[0].2 > 0.0 || s[1].2 > 0.0);
        let faint = |c: Color| Color { a: (c.a as f32 * PEAKS).round() as u8, ..c };
        for lane in 0..lanes {
            let mid = r.y + lane_h * (lane as f32 + 0.5);
            scene.fill(Rect::new(r.x, mid, r.w, 1.0), t.line);
            for b in &bars {
                let (lo, hi, loud) = b.slice[lane];
                let color = if b.x - r.x < r.w * played { t.accent } else { t.dim };
                let (top, h) = bar((lo, hi), mid, lane_h);
                scene.fill(Rect::new(b.x, top, b.w, h), if told { faint(color) } else { color });
                if told {
                    // Never past the peaks (a wave all on one side of the middle).
                    let (top, h) = bar(((-loud).max(lo), loud.min(hi)), mid, lane_h);
                    scene.fill(Rect::new(b.x, top, b.w, h), color);
                }
            }
        }
        scene.fill(Rect::new(r.x + r.w * played - 1.0, r.y, 2.0, r.h), t.accent);
    })
}

/// What stands between two of the screen's pixel columns.
struct Bar {
    x: f32,
    w: f32,
    slice: Slice,
}

/// The slices as bars from pixel column to pixel column: no gap and no
/// overlap between them at any scale, and those that share a column drawn
/// as one.
fn bars(have: &[Slice], slices: u32, x: f32, w: f32, scale: f32) -> Vec<Bar> {
    let (scale, slices) = (scale.max(0.25), slices.max(1) as f32);
    let edge = |i: usize| ((x + w * i as f32 / slices) * scale).round() / scale;
    let mut out: Vec<Bar> = Vec::with_capacity(have.len());
    let (mut from, mut held): (f32, Option<(Slice, f32)>) = (edge(0), None);
    for (i, s) in have.iter().enumerate() {
        let (sum, n) = match held.take() {
            None => (s.map(|c| (c.0, c.1, c.2 * c.2)), 1.0),
            Some((h, n)) => {
                let join = |c: usize| (h[c].0.min(s[c].0), h[c].1.max(s[c].1), h[c].2 + s[c].2 * s[c].2);
                ([join(0), join(1)], n + 1.0)
            }
        };
        let to = edge(i + 1);
        if to - from < 0.5 / scale {
            held = Some((sum, n));
            continue;
        }
        out.push(Bar { x: from, w: to - from, slice: sum.map(|c| (c.0, c.1, (c.2 / n).sqrt())) });
        from = to;
    }
    out
}

/// A slice's top and height in a row `lane_h` tall about `mid`: never
/// outside the row, never thinner than a point (silence is a line).
fn bar((lo, hi): (f32, f32), mid: f32, lane_h: f32) -> (f32, f32) {
    let at = |v: f32| mid - v.clamp(-1.0, 1.0) * lane_h * 0.48;
    (at(hi), (at(lo) - at(hi)).max(1.0))
}

/// A [`slider`] from 0 to `length` at `value` with the waveform as its face,
/// as large as its place: pressed, dragged and moved with the keys as every
/// slider, and one to a screen reader.
#[allow(clippy::too_many_arguments)]
pub fn wave_slider<M: 'static>(
    have: Vec<Slice>,
    slices: u32,
    stereo: bool,
    length: f32,
    value: f32,
    on_change: impl Fn(f32) -> M + 'static,
    released: M,
    scale: f32,
    (name, words): (&str, String),
) -> Element<M> {
    let clear = Color::rgba(0, 0, 0, 0);
    let played = if length > 0.0 { (value / length).clamp(0.0, 1.0) } else { 0.0 };
    let whole = have.len() >= slices as usize;
    let face = waveform(have, slices, stereo, played, scale).width(Length::FILL).height(Length::FILL).name(if whole {
        "Waveform"
    } else {
        "Waveform (drawing)"
    });
    stack(vec![
        // The slider's value runs between its ends less half a thumb each.
        panel(face)
            .radius(0.0)
            .padding(crate::Padding::hv(0.0, crate::ui::THUMB / 2.0))
            .width(Length::FILL)
            .height(Length::FILL),
        slider(0.0, length, value, on_change)
            .on_release(released)
            .slider_colors(SliderColors { filled: clear, track: clear, thumb: clear, edge: clear })
            .width(Length::FILL)
            .height(Length::FILL)
            .name(name)
            .value(words),
    ])
    .width(Length::FILL)
    .height(Length::FILL)
}

#[cfg(test)]
mod tests {
    use super::{bar, bars};

    #[test]
    fn a_slice_stays_in_its_row() {
        // Louder than full scale: held to the row.
        let (top, h) = bar((-3.0, 3.0), 50.0, 100.0);
        assert!(top >= 0.0 && top + h <= 100.0, "{top} {h}");
        // Silence: a line in the middle.
        assert_eq!(bar((0.0, 0.0), 50.0, 100.0), (50.0, 1.0));
        // Above the middle only: ends there.
        let (top, h) = bar((0.0, 0.5), 50.0, 100.0);
        assert!((top - 26.0).abs() < 0.01 && (top + h - 50.0).abs() < 0.01, "{top} {h}");
    }

    #[test]
    fn bars_meet_at_the_pixels() {
        let have = vec![[(-0.5, 0.5, 0.3); 2]; 1000];
        for (w, scale) in [(912.0, 5.0 / 3.0), (300.0, 1.0), (1700.0, 2.0), (640.5, 1.25)] {
            let all = bars(&have, 1000, 24.0, w, scale);
            for p in all.windows(2) {
                assert!((p[0].x + p[0].w - p[1].x).abs() < 0.001, "no gap and no overlap");
            }
            assert!(all.iter().all(|b| ((b.x * scale).round() - b.x * scale).abs() < 0.01 && b.w * scale > 0.9));
            let end = all.last().map_or(0.0, |b| b.x + b.w);
            assert!((end - 24.0 - w).abs() <= 1.0 / scale, "{end}");
            assert!((all[0].slice[0].2 - 0.3).abs() < 0.001, "loudness joined is loudness");
        }
    }
}
