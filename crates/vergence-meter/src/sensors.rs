//! How this very meter sees, and from that its colors. The maker measured
//! each meter's three sensors and wrote the curves into it: how many pulses a
//! second a watt of light gives at each wavelength from 380 to 730 nm. They
//! are close to the eye's, not the same, so the colors of three lights are
//! matched exactly and those of others nearly.
//!
//! Which three: those of the screen's kind ([`crate::lights`]), or with
//! nothing known of it, lights shaped as the sensors' own curves.

use crate::observer::{LUMENS_PER_WATT, observer};
use crate::{MeterError, Raw};

/// The wavelengths, 380 to 730 nm by one.
pub const STEPS: usize = 351;
/// Where the curves are in the large memory, one after another, each number
/// four bytes, the low one first.
const CURVES_AT: usize = 38;

pub type Matrix = [[f64; 3]; 3];

/// A color: X, Y and Z, in candelas a square meter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Xyz(pub [f64; 3]);

impl Xyz {
    /// How bright, in nits.
    pub fn nits(&self) -> f64 {
        self.0[1]
    }

    /// Its color without its brightness: x and y. None for no light.
    pub fn xy(&self) -> Option<(f64, f64)> {
        let sum: f64 = self.0.iter().sum();
        (sum > 0.0).then(|| (self.0[0] / sum, self.0[1] / sum))
    }
}

pub struct Sensors {
    curves: [Vec<f64>; 3],
    matrix: Matrix,
}

impl Sensors {
    /// From the large memory's bytes.
    pub fn from_memory(memory: &[u8]) -> Result<Self, MeterError> {
        const LEN: usize = STEPS * 4;
        let all = memory.get(CURVES_AT..CURVES_AT + LEN * 3).ok_or(MeterError::Garbled("its memory is too small"))?;
        let mut curves = [vec![], vec![], vec![]];
        for (curve, bytes) in curves.iter_mut().zip(all.as_chunks::<LEN>().0) {
            *curve = bytes.as_chunks::<4>().0.iter().map(|b| f64::from(f32::from_le_bytes(*b))).collect();
            // A sensor sees something, nothing backward, and no meter gives
            // a million pulses a watt.
            let most = curve.iter().copied().fold(0.0, f64::max);
            if !curve.iter().all(|v| v.is_finite() && (-1.0..1e6).contains(v)) || most < 1.0 {
                return Err(MeterError::Garbled("its sensors' curves are not where they should be"));
            }
        }
        let lights = curves.clone();
        let matrix = fit(&curves, &lights).ok_or(MeterError::Garbled("its sensors all see alike"))?;
        Ok(Self { curves, matrix })
    }

    /// The matrix that is exact for a screen's three lights, given their
    /// spectra (380 to 730 nm by one, of any height).
    pub fn suit(&mut self, lights: &[Vec<f64>; 3]) -> bool {
        let fitted = lights.iter().all(|l| l.len() == STEPS).then(|| fit(&self.curves, lights)).flatten();
        fitted.map(|m| self.matrix = m).is_some()
    }

    pub fn color(&self, raw: &Raw) -> Xyz {
        Xyz([0, 1, 2].map(|j| (0..3).map(|i| raw.0[i] * self.matrix[i][j]).sum()))
    }
}

/// A light's X, Y and Z, from its watts at each wavelength.
pub(crate) fn seen(light: &[f64]) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for (i, watts) in light.iter().enumerate() {
        let o = observer(380.0 + i as f64);
        (0..3).for_each(|j| sum[j] += LUMENS_PER_WATT * watts * o[j]);
    }
    sum
}

/// The matrix from the sensors' pulses to X, Y and Z that is right for three
/// lights. None if the sensors cannot tell them apart.
fn fit(curves: &[Vec<f64>; 3], lights: &[Vec<f64>; 3]) -> Option<Matrix> {
    let mut m = [[0.0; 6]; 3];
    for (row, light) in m.iter_mut().zip(lights) {
        let high = light.iter().copied().fold(0.0, f64::max);
        if high.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            return None;
        }
        for i in 0..3 {
            row[i] = light.iter().zip(&curves[i]).map(|(l, c)| l / high * c).sum();
            row[3 + i] = seen(light)[i] / high;
        }
    }
    // Solved by elimination: the pulses' side made one, the other is the matrix.
    for i in 0..3 {
        let p = (i..3).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
        m.swap(i, p);
        let by = m[i][i];
        if !by.is_finite() || by.abs() < 1e-9 {
            return None;
        }
        m[i].iter_mut().for_each(|v| *v /= by);
        let pivot = m[i];
        for (r, row) in m.iter_mut().enumerate() {
            let k = row[i];
            if r != i {
                row.iter_mut().zip(pivot).for_each(|(v, p)| *v -= k * p);
            }
        }
    }
    let out = m.map(|r| [r[3], r[4], r[5]]);
    out.iter().flatten().all(|v| v.is_finite()).then_some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn hill(at: f64, wide: f64, high: f64) -> Vec<f64> {
        (0..STEPS).map(|i| high * (-((380.0 + i as f64 - at) / wide).powi(2)).exp()).collect()
    }

    /// A meter's memory with three hills for curves.
    pub(crate) fn memory() -> Vec<u8> {
        let mut m = vec![0; 8192];
        let all = [hill(580.0, 40.0, 12000.0), hill(540.0, 40.0, 11000.0), hill(446.0, 25.0, 17000.0)].concat();
        for (i, v) in all.iter().enumerate() {
            m[CURVES_AT + i * 4..][..4].copy_from_slice(&(*v as f32).to_le_bytes());
        }
        m
    }

    #[test]
    fn a_screens_own_lights_come_out_exactly() {
        let mut s = Sensors::from_memory(&memory()).unwrap();
        let lights = [hill(630.0, 8.0, 3.0), hill(535.0, 20.0, 2.0), hill(450.0, 12.0, 4.0)];
        assert!(s.suit(&lights));
        // A mix of them, through the sensors and back.
        let mix: Vec<f64> =
            (0..STEPS).map(|i| 0.01 * (lights[0][i] + 0.5 * lights[1][i] + 0.2 * lights[2][i])).collect();
        let raw = Raw([0, 1, 2].map(|i| mix.iter().zip(&s.curves[i]).map(|(l, c)| l * c).sum()));
        let want = seen(&mix);
        let got = s.color(&raw).0;
        assert!(got.iter().zip(want).all(|(g, w)| (g / w - 1.0).abs() < 1e-9), "{got:?} {want:?}");
    }

    #[test]
    fn a_memory_that_holds_no_curves_is_refused() {
        assert!(Sensors::from_memory(&[0; 100]).is_err());
        assert!(Sensors::from_memory(&[0; 8192]).is_err());
        assert!(Sensors::from_memory(&[0xff; 8192]).is_err());
        let mut alike = memory();
        let one = alike[CURVES_AT..CURVES_AT + STEPS * 4].to_vec();
        alike[CURVES_AT + STEPS * 4..][..STEPS * 4].copy_from_slice(&one);
        assert!(Sensors::from_memory(&alike).is_err());
    }

    #[test]
    fn no_light_has_no_color() {
        assert_eq!(Xyz([0.0; 3]).xy(), None);
        assert_eq!(Xyz([1.0, 1.0, 2.0]).xy(), Some((0.25, 0.25)));
    }
}
