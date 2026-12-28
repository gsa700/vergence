//! The little color arithmetic the adjusting needs.

use vergence_meter::sensors::Xyz;

pub type Three = [f64; 3];

/// Daylight's white as sRGB has it (D65), in x and y.
pub const D65: (f64, f64) = (0.3127, 0.3290);

/// A light of one nit with these x and y.
pub fn of_one_nit((x, y): (f64, f64)) -> Three {
    [x / y, 1.0, (1.0 - x - y) / y]
}

/// How far two whites are apart in u'v' (CIE 1976), where equal distances
/// look about equally different: 0.001 is hard to see, 0.005 is plain.
pub fn apart(a: &Xyz, white: (f64, f64)) -> f64 {
    let uv = |[x, y, z]: Three| {
        let d = x + 15.0 * y + 3.0 * z;
        (4.0 * x / d, 9.0 * y / d)
    };
    let ((u1, v1), (u2, v2)) = (uv(a.0), uv(of_one_nit(white)));
    (u1 - u2).hypot(v1 - v2)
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
    fn whites_apart() {
        assert!(apart(&Xyz(of_one_nit(D65)), D65) < 1e-12);
        let bluer = apart(&Xyz(of_one_nit((0.296, 0.316))), D65);
        assert!((0.005..0.02).contains(&bluer), "{bluer}");
    }
}
