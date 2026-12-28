//! What is done to every color on the way to a screen, and the tables that
//! have a graphics chip do it.

use crate::profile::{Panel, along};
use crate::{GAMMA, Matrix, Three, parts, srgb_lights};

/// Below this number the first curve is straight. A chip's second curve has
/// its points at even steps of *light*, which leaves the darkest numbers
/// hardly any; straight, both curves are nearly so there, and what falls
/// between the points is right too. The grays are exact all the same: the
/// second curve undoes the very first one the chip was given.
///
/// At least this far, and over this many of the second curve's points: where
/// straight meets curved, a chip with few is off by a little of its step.
const STRAIGHT_TO: f64 = 1.0 / 16.0;
const STRAIGHT_FOR: f64 = 8.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Correction {
    /// The screen's own red, green and blue (rows) in sRGB's (columns), as
    /// light. No row adds up to more than one: white can be had.
    matrix: Matrix,
    curves: [Vec<f64>; 3],
}

/// For a chip whose curves have so many points.
#[derive(Debug, Clone, PartialEq)]
pub struct Tables {
    /// A number to light, the same for all three.
    pub first: Vec<u16>,
    pub matrix: Matrix,
    /// Light to the screen's number, for each.
    pub second: [Vec<u16>; 3],
}

impl Correction {
    /// White is as bright as D65 can be on this screen: the light it has least
    /// of at its most. The black is the screen's and stays.
    pub fn of(panel: &Panel) -> Correction {
        // The panel's lights are three colors (Panel::read), so these come apart.
        let columns = srgb_lights().map(|l| parts(&panel.lights, l).unwrap_or_default());
        let mut matrix = [0, 1, 2].map(|row| [columns[0][row], columns[1][row], columns[2][row]]);
        let most = matrix.iter().map(|r| r.iter().sum::<f64>()).fold(0.0, f64::max);
        if most > 0.0 {
            matrix.iter_mut().flatten().for_each(|v| *v /= most);
        }
        Correction { matrix, curves: panel.curves.clone() }
    }

    /// The tables for curves of `first` and `second` points (two at least).
    pub fn tables(&self, first: usize, second: usize) -> Tables {
        let (first, second) = (first.max(2), second.max(2));
        let end = STRAIGHT_TO.max((STRAIGHT_FOR / second as f64).min(0.1).powf(1.0 / GAMMA));
        let toe = end.powf(GAMMA) / end;
        let up: Vec<f64> = (0..first)
            .map(|i| i as f64 / (first - 1) as f64)
            .map(|x| if x < end { x * toe } else { x.powf(GAMMA) })
            .collect();
        let after = [0, 1, 2].map(|c| {
            // White's share of this light: the grays go from none to this.
            let white: f64 = self.matrix[c].iter().sum::<f64>().max(1e-6);
            let (mut i, mut j) = (0, 0);
            (0..second)
                .map(|p| {
                    let light = p as f64 / (second - 1) as f64;
                    // What number the first curve made this light of, were it
                    // a gray's; and the light that number is to have.
                    let gray = light / white;
                    let wanted = if gray < 1.0 { across(&up, &mut i, gray).powf(GAMMA) } else { gray } * white;
                    number(across(&self.curves[c], &mut j, wanted))
                })
                .collect()
        });
        Tables { first: up.into_iter().map(number).collect(), matrix: self.matrix, second: after }
    }

    /// For a chip with one curve for each color and no matrix: the grays and
    /// white are right, the screen's red, green and blue stay its own.
    pub fn curves_alone(&self, points: usize) -> [Vec<u16>; 3] {
        let points = points.max(2);
        [0, 1, 2].map(|c| {
            let (white, mut at) = (self.matrix[c].iter().sum::<f64>(), 0);
            (0..points)
                .map(|p| (p as f64 / (points - 1) as f64).powf(GAMMA) * white)
                .map(|light| number(across(&self.curves[c], &mut at, light)))
                .collect()
        })
    }

    /// What the screen is sent for a color, worked out as a chip with these
    /// tables does: to test them, and to tell what they will do.
    pub fn sent(tables: &Tables, color: Three) -> Three {
        let whole = |t: &[u16]| t.iter().map(|v| f64::from(*v) / 65535.0).collect::<Vec<_>>();
        let first = whole(&tables.first);
        let light = color.map(|v| along(&first, v));
        let own = crate::times(&tables.matrix, light);
        [0, 1, 2].map(|c| along(&whole(&tables.second[c]), own[c]))
    }
}

/// Where a curve that never falls has this height, 0 to 1. Asked for heights
/// that only grow: `from` keeps the place.
fn across(curve: &[f64], from: &mut usize, height: f64) -> f64 {
    let steps = curve.len() - 1;
    while *from < steps && curve[*from + 1] < height {
        *from += 1;
    }
    if *from >= steps {
        return 1.0;
    }
    let (a, b) = (curve[*from], curve[*from + 1]);
    let part = if b > a { ((height - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
    (*from as f64 + part) / steps as f64
}

fn number(v: f64) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::of_one_nit;

    /// A screen of these colors and powers, its white a little off.
    fn panel(colors: [(f64, f64); 3], powers: Three) -> Panel {
        let one = colors.map(of_one_nit);
        let share = parts(&one, of_one_nit((0.310, 0.332))).unwrap();
        Panel {
            lights: [0, 1, 2].map(|c| one[c].map(|v| v * share[c])),
            curves: powers.map(|g| (0..1024).map(|i| (f64::from(i) / 1023.0).powf(g)).collect()),
            nits: None,
        }
    }

    const NEAR: [(f64, f64); 3] = [(0.632, 0.330), (0.299, 0.582), (0.150, 0.062)];
    const WIDE: [(f64, f64); 3] = [(0.683, 0.311), (0.264, 0.690), (0.150, 0.050)];
    /// The sizes chips are known to have: Intel's new and old, AMD's, NVIDIA's.
    const CHIPS: [(usize, usize); 4] = [(33, 262_145), (1024, 1024), (4096, 4096), (256, 256)];

    #[test]
    fn grays_come_out_at_gamma_and_white() {
        for (first, second) in CHIPS {
            for colors in [NEAR, WIDE] {
                let p = panel(colors, [2.05, 2.1, 2.2]);
                let t = Correction::of(&p).tables(first, second);
                let light = |v: f64| p.light(Correction::sent(&t, [v; 3]));
                let white = light(1.0);
                let d65 = of_one_nit(crate::D65);
                assert!((0.9..1.001).contains(&white[1]), "{white:?}");
                for i in 1..=255 {
                    let (v, is) = (f64::from(i) / 255.0, light(f64::from(i) / 255.0));
                    // As numbers of 255, which is what the eye's steps are like.
                    for c in 0..3 {
                        let n = (is[c] / (white[1] * d65[c])).max(0.0).powf(1.0 / GAMMA) * 255.0;
                        let near = [1.2, 0.4, 0.25][usize::from(second > 1000) + usize::from(second > 4000)];
                        assert!((n - v * 255.0).abs() < near, "{first} {second}: {i} came out as {n}");
                    }
                }
            }
        }
    }

    #[test]
    fn colors_a_wide_screen_has_come_out_as_srgbs() {
        let p = panel(WIDE, [2.0, 2.2, 2.3]);
        let srgb = srgb_lights();
        for (first, second) in &CHIPS[..3] {
            let t = Correction::of(&p).tables(*first, *second);
            let white = p.light(Correction::sent(&t, [1.0; 3]))[1];
            for c in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.8, 0.5, 0.4], [0.2, 0.4, 0.7]] {
                let is = p.light(Correction::sent(&t, c));
                let want = [0, 1, 2].map(|i| (0..3).map(|k| c[k].powf(GAMMA) * srgb[k][i]).sum::<f64>() * white);
                assert!(is.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.004), "{c:?}: {is:?}, not {want:?}");
            }
        }
    }

    #[test]
    fn curves_alone_make_the_grays_right() {
        let p = panel(NEAR, [2.0, 2.1, 2.3]);
        let t = Correction::of(&p).curves_alone(256);
        let light = |i: usize| p.light([0, 1, 2].map(|c| f64::from(t[c][i]) / 65535.0));
        let (white, middle) = (light(255), light(128));
        let is = (128.0f64 / 255.0).powf(GAMMA);
        assert!((0..3).all(|i| (middle[i] / white[i] - is).abs() < 0.001), "{white:?} {middle:?}");
        assert!((white[0] / white[1] - of_one_nit(crate::D65)[0]).abs() < 0.001);
    }

    #[test]
    fn a_perfect_screen_is_left_alone() {
        let p = Panel { lights: srgb_lights(), ..panel(NEAR, [GAMMA; 3]) };
        let t = Correction::of(&p).tables(1024, 4096);
        for c in [[1.0; 3], [0.0; 3], [0.5; 3], [0.3, 0.6, 0.9]] {
            let s = Correction::sent(&t, c);
            assert!(s.iter().zip(c).all(|(a, b)| (a - b).abs() < 0.001), "{c:?} {s:?}");
        }
    }

    #[test]
    fn the_second_curve_never_falls() {
        let t = Correction::of(&panel(WIDE, [1.8, 2.2, 2.6])).tables(33, 1024);
        assert!(t.second.iter().all(|c| c.is_sorted()) && t.first.is_sorted());
        assert_eq!((t.first[0], t.first[32]), (0, 65535));
        assert!(t.second.iter().all(|c| c[0] == 0));
    }
}
