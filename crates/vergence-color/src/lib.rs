//! A screen's colors made right: its profile read ([`Panel`]), and from it
//! what the graphics chip is to do to every color on the way out
//! ([`Correction`]), so that sRGB's colors come out as sRGB says, on a white
//! of D65 and at gamma 2.2.
//!
//! The chip does three things in turn: a curve that makes numbers light, a
//! matrix that says how much of the screen's own red, green and blue makes
//! each color, and a curve for each that makes light the screen's numbers.
//!
//! Used by vergence-server, which gives the chip these, and by
//! vergence-calibrate, which writes the profiles. Only arithmetic, on nothing
//! but the standard library.
//!
//! Rule: a profile is a file anyone may have written. Every read of it is
//! bounds checked, and one that makes no sense is an error, not a guess.

mod correction;
mod drift;
mod facts;
mod profile;
mod warm;

pub use correction::{Correction, Tables};
pub use drift::Drift;
pub use facts::{Facts, Off};
pub use profile::Panel;
pub use warm::warming;

pub type Three = [f64; 3];
/// Rows of three.
pub type Matrix = [Three; 3];

/// Daylight's white as sRGB has it (D65), in x and y.
pub const D65: (f64, f64) = (0.3127, 0.3290);
/// Print's white, under which profiles tell their colors.
pub const D50: Three = [0.9642, 1.0, 0.8249];
/// sRGB's red, green and blue, in x and y.
pub const SRGB: [(f64, f64); 3] = [(0.64, 0.33), (0.30, 0.60), (0.15, 0.06)];
/// The power of the number that is the light.
pub const GAMMA: f64 = 2.2;

/// A light of one nit with these x and y.
pub fn of_one_nit((x, y): (f64, f64)) -> Three {
    [x / y, 1.0, (1.0 - x - y) / y]
}

/// How much of each of three lights (red, green and blue, each an XYZ) makes
/// up `sum`. None if the three are not three different colors.
pub fn parts(lights: &[Three; 3], sum: Three) -> Option<Three> {
    let det = |a: Three, b: Three, c: Three| {
        a[0] * (b[1] * c[2] - b[2] * c[1]) - b[0] * (a[1] * c[2] - a[2] * c[1]) + c[0] * (a[1] * b[2] - a[2] * b[1])
    };
    let [r, g, b] = *lights;
    let size = |v: Three| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let all = det(r, g, b);
    let least = 1e-6 * size(r) * size(g) * size(b);
    if all.abs() <= least || !all.is_finite() {
        return None;
    }
    Some([det(sum, g, b) / all, det(r, sum, b) / all, det(r, g, sum) / all])
}

/// sRGB's red, green and blue as lights that add up to a D65 white of one nit.
pub fn srgb_lights() -> [Three; 3] {
    let one = SRGB.map(of_one_nit);
    // Three different colors: they always come apart.
    let share = parts(&one, of_one_nit(D65)).unwrap_or_default();
    [0, 1, 2].map(|c| one[c].map(|v| v * share[c]))
}

pub fn times(m: &Matrix, v: Three) -> Three {
    m.map(|row| row.iter().zip(v).map(|(a, b)| a * b).sum())
}

/// The name a screen's profile is kept under, from the monitor's identity:
/// letters, digits and dashes, so never a path.
pub fn file_name(id: &str) -> String {
    let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    format!("{safe}.icc")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sum_taken_apart() {
        let lights = [[41.2, 21.3, 1.9], [35.8, 71.5, 11.9], [18.0, 7.2, 95.0]];
        let sum = [0, 1, 2].map(|i| 0.9 * lights[0][i] + 1.0 * lights[1][i] + 0.7 * lights[2][i]);
        let p = parts(&lights, sum).unwrap();
        assert!((p[0] - 0.9).abs() < 1e-9 && (p[1] - 1.0).abs() < 1e-9 && (p[2] - 0.7).abs() < 1e-9);
        assert_eq!(parts(&[lights[0], lights[0], lights[2]], sum), None);
        assert_eq!(parts(&[[0.0; 3]; 3], sum), None);
    }

    #[test]
    fn a_name_is_never_a_path() {
        assert_eq!(file_name("e953d896d1644db9"), "e953d896d1644db9.icc");
        assert_eq!(file_name("../../x y"), "______x_y.icc");
    }
}
