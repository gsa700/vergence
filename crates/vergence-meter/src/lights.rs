//! The kinds of light screens are made of. The meter's sensors are not quite
//! the eye, so its colors are exact only for lights it was told of
//! ([`Sensors::suit`](crate::sensors::Sensors::suit)): a screen whose red is
//! a few thin lines reads wrong by more than the eye forgives.
//!
//! The spectra here are drawn from what the lights are known to be (a blue
//! LED's hill, a phosphor's lines), not measured from any one screen. That is
//! enough: between two screens of a kind the readings hardly differ. Only the
//! three shapes matter, not how much of each leaks into the others: the
//! matrix is right for every mix of them.

use crate::sensors::STEPS;

/// What a screen's light comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    /// A blue LED under a yellow phosphor: most screens of sRGB's colors.
    White,
    /// A blue LED under a green phosphor and a red one of thin lines
    /// (fluoride): most wide ones since about 2015.
    Fluoride,
    /// A blue light under quantum dots, green and red both narrow.
    Dots,
}

impl Light {
    pub const ALL: [Light; 3] = [Light::White, Light::Fluoride, Light::Dots];

    /// As typed.
    pub fn word(self) -> &'static str {
        match self {
            Light::White => "white",
            Light::Fluoride => "fluoride",
            Light::Dots => "dots",
        }
    }

    /// As told.
    pub fn name(self) -> &'static str {
        match self {
            Light::White => "white LED",
            Light::Fluoride => "LED with a fluoride red",
            Light::Dots => "quantum dots",
        }
    }

    pub fn from_word(word: &str) -> Option<Light> {
        Self::ALL.into_iter().find(|l| l.word() == word)
    }

    pub fn from_name(name: &str) -> Option<Light> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }

    /// The likely kind, from the panel's own red, green and blue (x and y, as
    /// its EDID has them) and its year. None where nothing is likely: wide
    /// screens from before the fluoride red had several kinds of light, and
    /// some EDIDs say nonsense.
    pub fn likely(primaries: [(f64, f64); 3], year: u16) -> Option<Light> {
        let [red, green, blue] = primaries;
        let sane = red.0 > 0.55 && red.1 < 0.4 && green.1 > 0.5 && green.0 < 0.4 && blue.0 < 0.2 && blue.1 < 0.15;
        if !sane || red.0 + red.1 > 1.0 || green.0 + green.1 > 1.0 {
            return None;
        }
        match (red.0 > 0.665, green.0 < 0.25 && green.1 > 0.68) {
            (false, _) => Some(Light::White),
            (true, _) if year < 2015 => None,
            (true, false) => Some(Light::Fluoride),
            (true, true) => Some(Light::Dots),
        }
    }

    /// Its red, green and blue: watts from 380 to 730 nm by one, of no
    /// particular height.
    pub fn spectra(self) -> [Vec<f64>; 3] {
        match self {
            Light::White => {
                // One light through the panel's three filters, which are not
                // sharp: a hundredth passes where it should not.
                let through = |filter: &dyn Fn(f64) -> f64| {
                    drawn(|nm| {
                        let yellow = hill(nm, 545.0, if nm < 545.0 { 90.0 } else { 135.0 });
                        (hill(nm, 450.0, 20.0) + 0.45 * yellow) * (filter(nm) + 0.01)
                    })
                };
                [
                    through(&|nm| rise(nm, 590.0, 6.0)),
                    through(&|nm| rise(nm, 485.0, 9.0) * (1.0 - rise(nm, 590.0, 9.0))),
                    through(&|nm| 1.0 - rise(nm, 500.0, 9.0)),
                ]
            }
            Light::Fluoride => {
                const LINES: [(f64, f64); 5] =
                    [(609.0, 0.12), (613.0, 0.45), (631.0, 1.0), (635.0, 0.38), (648.0, 0.16)];
                [
                    drawn(|nm| LINES.iter().map(|(at, high)| high * hill(nm, *at, 4.0)).sum()),
                    drawn(|nm| hill(nm, 538.0, 55.0)),
                    drawn(|nm| hill(nm, 450.0, 20.0)),
                ]
            }
            Light::Dots => {
                [(630.0, 32.0), (530.0, 32.0), (450.0, 20.0)].map(|(at, wide)| drawn(|nm| hill(nm, at, wide)))
            }
        }
    }
}

fn drawn(at: impl Fn(f64) -> f64) -> Vec<f64> {
    (0..STEPS).map(|i| at(380.0 + i as f64)).collect()
}

/// A hill one high, `wide` nm across at half its height.
fn hill(nm: f64, at: f64, wide: f64) -> f64 {
    (-4.0 * std::f64::consts::LN_2 * ((nm - at) / wide).powi(2)).exp()
}

/// From none to all of it, half at `at`.
fn rise(nm: f64, at: f64, soft: f64) -> f64 {
    1.0 / (1.0 + ((at - nm) / soft).exp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::{Sensors, Xyz, seen, tests::memory};

    const SRGB: [(f64, f64); 3] = [(0.64, 0.33), (0.30, 0.60), (0.15, 0.06)];
    const WIDE: [(f64, f64); 3] = [(0.683, 0.311), (0.264, 0.650), (0.141, 0.063)];

    #[test]
    fn a_screen_says_its_kind() {
        assert_eq!(Light::likely(SRGB, 2013), Some(Light::White));
        assert_eq!(Light::likely(WIDE, 2024), Some(Light::Fluoride));
        assert_eq!(Light::likely(WIDE, 2011), None);
        assert_eq!(Light::likely([(0.686, 0.310), (0.235, 0.710), (0.14, 0.05)], 2023), Some(Light::Dots));
        assert_eq!(Light::likely([(0.0, 0.0); 3], 2024), None);
        assert_eq!(Light::likely([(1.0, 1.0); 3], 2024), None);
        for l in Light::ALL {
            assert_eq!(Light::from_word(l.word()), Some(l));
        }
    }

    #[test]
    fn the_lights_are_red_green_and_blue() {
        for l in Light::ALL {
            let xy = l.spectra().map(|s| Xyz(seen(&s)).xy().unwrap());
            assert!(xy[0].0 > 0.6 && xy[0].1 < 0.37, "{l:?} {xy:?}");
            assert!(xy[1].1 > 0.59 && xy[1].0 < 0.33, "{l:?} {xy:?}");
            assert!(xy[2].0 < 0.17 && xy[2].1 < 0.07, "{l:?} {xy:?}");
            assert!(Sensors::from_memory(&memory()).unwrap().suit(&l.spectra()));
        }
    }
}
