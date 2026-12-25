//! A sound's waveform: for each slice of it the lowest and highest sample of
//! two channels, drawn as they come, the part played in the accent color and
//! a line where the playing is. FileView's preview draws it ([`waveform`]);
//! in the Media Player it is the position too ([`wave_slider`]).

use vergence_scene::{Color, Rect};

use crate::{Element, Length, SliderColors, Theme, drawing, panel, slider, stack};

/// One slice: the lowest and highest sample of each of two channels.
pub type Slice = [(f32, f32); 2];

/// The waveform drawn so far: `have` of `slices` slices (the rest is still to
/// come: its middle line alone), a row for each side if `stereo`, `played`
/// (0 to 1) of it in the accent color.
pub fn waveform<M>(have: Vec<Slice>, slices: u32, stereo: bool, played: f32) -> Element<M> {
    let slices = slices.max(1) as f32;
    drawing(move |scene, _, r: Rect, t: &Theme| {
        let lanes = if stereo { 2 } else { 1 };
        let lane_h = r.h / lanes as f32;
        // Each a little into the next: edges between pixels would leave seams.
        let w = (r.w / slices).max(1.0) + 0.75;
        for lane in 0..lanes {
            let mid = r.y + lane_h * (lane as f32 + 0.5);
            scene.fill(Rect::new(r.x, mid, r.w, 1.0), t.line);
            for (i, p) in have.iter().enumerate() {
                let along = i as f32 / slices;
                let (top, h) = bar(p[lane], mid, lane_h);
                scene.fill(Rect::new(r.x + r.w * along, top, w, h), if along < played { t.accent } else { t.dim });
            }
        }
        scene.fill(Rect::new(r.x + r.w * played - 1.0, r.y, 2.0, r.h), t.accent);
    })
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
    (name, words): (&str, String),
) -> Element<M> {
    let clear = Color::rgba(0, 0, 0, 0);
    let played = if length > 0.0 { (value / length).clamp(0.0, 1.0) } else { 0.0 };
    let whole = have.len() >= slices as usize;
    let face = waveform(have, slices, stereo, played).width(Length::FILL).height(Length::FILL).name(if whole {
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
    use super::bar;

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
}
