//! The eye, as the CIE's standard observer of 1931 (2 degrees) has it: how
//! much each wavelength adds to X, Y and Z.
//!
//! As sums of hills fitted to the standard's table, not the table itself,
//! whose published form has a license of its own. The fit is within 0.002 of
//! it at every wavelength in Y, 0.006 in X and 0.021 in Z (whose height is
//! 1.8).

/// The light of a lumen: X, Y and Z of a watt at the eye's best wavelength.
pub const LUMENS_PER_WATT: f64 = 683.0;

/// Each hill: its height, its place in nm, how wide it is below and above.
#[rustfmt::skip]
const HILLS: [[[f64; 4]; 5]; 3] = [
    [
        [0.2795, 456.07789, 22.69037, 15.96082],
        [0.9846, 597.83233, 37.0745, 29.84263],
        [-0.05311, 514.06963, 13.8343, 11.18935],
        [0.14857, 433.04327, 9.40663, 13.38578],
        [0.10229, 617.20727, 26.67916, 36.79919],
    ],
    [
        [0.97679, 559.5631, 38.4184, 42.11069],
        [0.14226, 524.52478, 13.20197, 17.37006],
        [0.01071, 446.66667, 14.97087, 18.9484],
        [0.02256, 475.78132, 21.41823, 13.54622],
        [0.03075, 617.07567, 14.04196, 21.23556],
    ],
    [
        [1.20472, 437.088, 11.75619, 35.06648],
        [0.67596, 458.47268, 26.02395, 12.95841],
        [0.07, 477.21418, 13.99042, 14.95282],
        [0.02248, 423.7183, 2.0, 6.11252],
        [0.00938, 504.45298, 3.72375, 25.73197],
    ],
];

/// X, Y and Z of a watt at a wavelength in nm, Y at its best being 1.
pub fn observer(nm: f64) -> [f64; 3] {
    HILLS.map(|hills| {
        let hill = |[high, at, below, above]: &[f64; 4]| {
            let off = (nm - at) / if nm < *at { below } else { above };
            high * (-0.5 * off * off).exp()
        };
        hills.iter().map(hill).sum()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_standard_observer() {
        // Its best wavelength, those of the usual lasers, and an even light,
        // which is as much of each.
        let near = |a: f64, b: f64, by: f64| assert!((a - b).abs() < by, "{a} {b}");
        near(observer(555.0)[1], 1.0, 0.002);
        near(observer(532.0)[1], 0.885, 0.002);
        near(observer(633.0)[1], 0.236, 0.002);
        let sum = [0, 1, 2].map(|j| (380..=730).map(|nm| observer(nm.into())[j]).sum::<f64>());
        assert!(sum.iter().all(|s| (s - 106.9).abs() < 0.4), "{sum:?}");
    }
}
