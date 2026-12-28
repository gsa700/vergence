//! A screen as measured: its three lights, how each answers its number, and
//! the light it gives where it should give none. From it, what light a color
//! gives, and what color gives a light.

use vergence_meter::sensors::Xyz;

use crate::color::{self, Three};
use crate::{BLACK, Rgb, Stop, WHITE, patches};

/// A color and the light that was measured for it.
pub type Seen = (Rgb, Xyz);

#[derive(Debug, Clone)]
pub struct Screen {
    pub black: Three,
    /// Red, green and blue at their most, less the black; they add up to white.
    pub lights: [Three; 3],
    /// Each one's share of its most at even steps of its number, 0 to 1,
    /// never falling.
    pub curves: [Vec<f64>; 3],
}

/// Between the steps a curve is drawn straight in this power of the light,
/// in which a screen's own is nearly straight.
const STRAIGHT: f64 = 2.2;

impl Screen {
    /// From readings that have the grays (patches.rs) and the full red, green
    /// and blue among them.
    pub fn from_seen(seen: &[Seen]) -> Result<Self, Stop> {
        let find = |c: Rgb| seen.iter().find(|(s, _)| *s == c).map(|(_, x)| x.0).ok_or("a color was not measured");
        let black = find(BLACK)?;
        let less = |a: Three| [0, 1, 2].map(|i| a[i] - black[i]);
        let odd = "the screen's red, green and blue do not add up to its white: is the meter flat on it?";
        let mut lights = [[0.0; 3]; 3];
        for (i, l) in lights.iter_mut().enumerate() {
            let mut c = BLACK;
            c[i] = u16::MAX;
            *l = less(find(c)?);
        }
        // Three lights seldom add up to white exactly; white is what they are
        // to add up to. Far off, something else is wrong.
        let whole = color::parts(&lights, less(find(WHITE)?)).filter(|w| w.iter().all(|p| (0.7..1.4).contains(p)));
        let whole = whole.ok_or(odd)?;
        for (l, w) in lights.iter_mut().zip(whole) {
            *l = l.map(|v| v * w);
        }
        let mut curves = [vec![], vec![], vec![]];
        for g in patches::grays() {
            let shares = color::parts(&lights, less(find(g)?)).ok_or(odd)?;
            for (curve, s) in curves.iter_mut().zip(shares) {
                let last = curve.last().copied().unwrap_or(0.0);
                curve.push(s.clamp(last, 1.0));
            }
        }
        for c in &mut curves {
            c[0] = 0.0;
        }
        Ok(Screen { black, lights, curves })
    }

    /// A number's share of the light, 0 to 1 both.
    pub fn share(&self, channel: usize, number: f64) -> f64 {
        let curve = &self.curves[channel];
        let at = number.clamp(0.0, 1.0) * (curve.len() - 1) as f64;
        let i = (at as usize).min(curve.len() - 2);
        let (a, b) = (curve[i].powf(1.0 / STRAIGHT), curve[i + 1].powf(1.0 / STRAIGHT));
        (a + (b - a) * (at - i as f64)).powf(STRAIGHT)
    }

    /// The light of three shares.
    pub fn sum(&self, shares: Three) -> Three {
        [0, 1, 2].map(|i| self.black[i] + (0..3).map(|c| shares[c] * self.lights[c][i]).sum::<f64>())
    }

    /// The light of a color.
    pub fn light(&self, c: Rgb) -> Three {
        self.sum([0, 1, 2].map(|i| self.share(i, f64::from(c[i]) / 65535.0)))
    }

    /// The nearest it can come to a light, its colors corrected: a share
    /// below none or above all is not to be had.
    pub fn nearest(&self, light: Three) -> Three {
        let less = [0, 1, 2].map(|i| light[i] - self.black[i]);
        let shares = color::parts(&self.lights, less).unwrap_or_default();
        self.sum(shares.map(|s| s.clamp(0.0, 1.0)))
    }

    pub fn white(&self) -> Three {
        self.sum([1.0; 3])
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A screen with a power of its own for each color.
    pub fn pretend(powers: Three) -> Vec<Seen> {
        let lights = [[52.0, 28.0, 2.6], [36.0, 84.0, 11.0], [22.0, 8.7, 115.0]];
        let black = [0.1, 0.12, 0.18];
        let light = |c: Rgb| {
            let s = [0, 1, 2].map(|i| (f64::from(c[i]) / 65535.0).powf(powers[i]));
            Xyz([0, 1, 2].map(|i| black[i] + (0..3).map(|k| s[k] * lights[k][i]).sum::<f64>()))
        };
        patches::all().into_iter().map(|c| (c, light(c))).collect()
    }

    #[test]
    fn a_screen_is_described_by_its_readings() {
        let seen = pretend([2.1, 2.2, 2.4]);
        let s = Screen::from_seen(&seen).unwrap();
        for (c, x) in &seen {
            let (is, says) = (color::lab(x.0, s.white()), color::lab(s.light(*c), s.white()));
            assert!(color::difference(is, says) < 0.15, "{c:?}");
        }
        // What it can show it is taken to show.
        let some = s.light([20000, 40000, 30000]);
        let near = s.nearest(some);
        assert!(some.iter().zip(near).all(|(a, b)| (a - b).abs() < 1e-9));
        // A green beyond its own is as near as its own.
        let green = s.sum([0.0, 1.0, 0.0]);
        let beyond = s.nearest([green[0] - 9.0, green[1], green[2]]);
        assert!(beyond.iter().all(|v| *v >= 0.0));
    }

    #[test]
    fn readings_that_make_no_sense_are_refused() {
        let mut seen = pretend([2.2; 3]);
        let white = seen.iter_mut().filter(|(c, _)| *c == WHITE);
        white.for_each(|(_, x)| x.0 = [300.0, 310.0, 330.0]);
        assert!(Screen::from_seen(&seen).is_err());
        assert!(Screen::from_seen(&seen[..5]).is_err());
        let dark: Vec<Seen> = seen.iter().map(|(c, _)| (*c, Xyz([0.0; 3]))).collect();
        assert!(Screen::from_seen(&dark).is_err(), "the meter on the desk");
    }
}
