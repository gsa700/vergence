//! Whether a calibrated screen still shows what it did: a few colors held
//! against its profile, in seconds. How true its colors are, corrected, is
//! `report::check`'s to say, and takes minutes.

use vergence_color::{D65, Off, Panel, of_one_nit};

use crate::report::differences;
use crate::screen::Seen;
use crate::{Rgb, WHITE};

/// White, a middle gray, and red, green and blue at their most: what a
/// backlight that ages, or a monitor's changed controls, move first.
pub const COLORS: [Rgb; 5] = [WHITE, [128 * 257; 3], [0, u16::MAX, 0], [u16::MAX, 0, 0], [0, 0, u16::MAX]];

/// White's nits now, and how far the colors are from the profile's. Each side
/// against its own white's brightness: a screen turned down has not lost its
/// colors. `white` and `black` are the profile's screen's, in nits.
pub fn compare(panel: &Panel, white: f64, black: f64, seen: &[Seen]) -> Option<(f64, Off)> {
    let now = seen.iter().find(|(c, _)| *c == WHITE).map(|(_, x)| x.nits()).filter(|n| *n > 0.0)?;
    let ideal = of_one_nit(D65);
    // The profile leaves the black out, and does not say its color.
    let dark = black / white;
    let was = |c: Rgb| {
        let light = panel.light(c.map(|v| f64::from(v) / 65535.0));
        [0, 1, 2].map(|i| dark * ideal[i] + (1.0 - dark) * light[i])
    };
    let d = differences(seen.iter().map(|(c, x)| (*c, x.0.map(|v| v / now), was(*c))), ideal);
    Some((now, Off { mean: d.mean, worst: d.worst }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{Screen, tests::pretend};
    use vergence_meter::sensors::Xyz;

    #[test]
    fn a_screen_as_it_was_dimmed_and_changed() {
        let screen = Screen::from_seen(&pretend([2.05, 2.15, 2.3])).unwrap();
        let panel = Panel::read(&crate::icc::profile(&screen, "A screen", 0)).unwrap();
        let white = panel.nits.unwrap();
        assert!((white - screen.white()[1]).abs() < 0.001);
        let look = |change: &dyn Fn([f64; 3]) -> [f64; 3]| {
            let seen: Vec<Seen> = COLORS.iter().map(|c| (*c, Xyz(change(screen.light(*c))))).collect();
            compare(&panel, white, screen.black[1], &seen).unwrap()
        };
        let (now, off) = look(&|l| l);
        assert!((now - white).abs() < 0.001 && off.worst < 0.2, "{off:?}");
        let (now, off) = look(&|l| l.map(|v| v / 2.0));
        assert!((now - white / 2.0).abs() < 0.001 && off.worst < 0.2, "only dimmer: {off:?}");
        let (_, off) = look(&|[x, y, z]| [x, y, z * 0.9]);
        assert!(off.worst > 2.0, "yellower: {off:?}");
        assert_eq!(compare(&panel, white, 0.1, &[]), None);
    }
}
