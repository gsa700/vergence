//! The little color arithmetic the adjusting needs.

use vergence_meter::sensors::Xyz;

pub use vergence_color::{D65, Three, of_one_nit, parts};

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

/// The light an sRGB color should give on a screen with this white and black
/// (nits): sRGB's red, green and blue, white at D65, brightness as the number
/// to the power 2.2.
pub fn wanted(c: crate::Rgb, white: f64, black: Three) -> Three {
    let one = vergence_color::srgb_lights();
    let on = c.map(|v| (f64::from(v) / 65535.0).powf(vergence_color::GAMMA));
    let above = white - black[1];
    [0, 1, 2].map(|i| black[i] + above * (0..3).map(|k| on[k] * one[k][i]).sum::<f64>())
}

/// CIE L*a*b*, against this white.
pub fn lab(light: Three, white: Three) -> Three {
    let f = |t: f64| if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 };
    let [x, y, z] = [0, 1, 2].map(|i| f(light[i] / white[i]));
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

/// How different two colors look (CIEDE2000): under 1 is hard to see side by
/// side, 3 is plain.
pub fn difference(one: Three, two: Three) -> f64 {
    let ([l1, a1, b1], [l2, a2, b2]) = (one, two);
    let far = 25f64.powi(7);
    let mean = (a1.hypot(b1) + a2.hypot(b2)) / 2.0;
    let g = 0.5 * (1.0 - (mean.powi(7) / (mean.powi(7) + far)).sqrt());
    let (a1, a2) = (a1 * (1.0 + g), a2 * (1.0 + g));
    let (c1, c2) = (a1.hypot(b1), a2.hypot(b2));
    let hue = |a: f64, b: f64| if a == 0.0 && b == 0.0 { 0.0 } else { b.atan2(a).to_degrees().rem_euclid(360.0) };
    let (h1, h2) = (hue(a1, b1), hue(a2, b2));
    let none = c1 * c2 == 0.0;
    // The hues' difference and mean, the short way around.
    let turn = if none { 0.0 } else { (h2 - h1 + 180.0).rem_euclid(360.0) - 180.0 };
    let h = if none { h1 + h2 } else { h1 + turn / 2.0 };
    let (dl, dc) = (l2 - l1, c2 - c1);
    let dh = 2.0 * (c1 * c2).sqrt() * (turn / 2.0).to_radians().sin();
    let (l, c) = ((l1 + l2) / 2.0, (c1 + c2) / 2.0);
    let cos = |d: f64| d.to_radians().cos();
    let t = 1.0 - 0.17 * cos(h - 30.0) + 0.24 * cos(2.0 * h) + 0.32 * cos(3.0 * h + 6.0) - 0.20 * cos(4.0 * h - 63.0);
    let around = (-((h.rem_euclid(360.0) - 275.0) / 25.0).powi(2)).exp() * 30.0;
    let sl = 1.0 + 0.015 * (l - 50.0).powi(2) / (20.0 + (l - 50.0).powi(2)).sqrt();
    let (sc, sh) = (1.0 + 0.045 * c, 1.0 + 0.015 * c * t);
    let rt = -2.0 * (c.powi(7) / (c.powi(7) + far)).sqrt() * (2.0 * around).to_radians().sin();
    let (l, c, h) = (dl / sl, dc / sc, dh / sh);
    (l * l + c * c + h * h + rt * c * h).max(0.0).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_as_others_reckon_them() {
        // From the pairs Sharma, Wu and Dalal published to check this by.
        for (one, two, is) in [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
            ([50.0, 2.49, -0.001], [50.0, -2.49, 0.0009], 7.1792),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
            ([60.2574, -34.0099, 36.2677], [60.4626, -34.1751, 39.4387], 1.2644),
            ([22.7233, 20.0904, -46.6940], [23.0331, 14.9730, -42.5619], 2.0373),
            ([2.0776, 0.0795, -1.1350], [0.9033, -0.0636, -0.5514], 0.9082),
        ] {
            let d = difference(one, two);
            assert!((d - is).abs() < 0.0001, "{one:?} {two:?}: {d}, not {is}");
            assert!((difference(two, one) - d).abs() < 1e-9);
        }
    }

    #[test]
    fn what_is_wanted() {
        let w = wanted(crate::WHITE, 120.0, [0.0; 3]);
        assert!((w[1] - 120.0).abs() < 1e-9 && apart(&Xyz(w), D65) < 1e-9);
        assert_eq!(wanted(crate::BLACK, 120.0, [0.1, 0.1, 0.2]), [0.1, 0.1, 0.2]);
        let gray = wanted([32768; 3], 100.0, [0.0; 3])[1];
        assert!((gray - 21.77).abs() < 0.01, "{gray}");
        assert!((wanted([65535, 0, 0], 100.0, [0.0; 3])[1] - 21.26).abs() < 0.1);
        let [l, a, b] = lab(w, w);
        assert!((l - 100.0).abs() < 1e-9 && a.abs() < 1e-9 && b.abs() < 1e-9);
    }

    #[test]
    fn whites_apart() {
        assert!(apart(&Xyz(of_one_nit(D65)), D65) < 1e-12);
        let bluer = apart(&Xyz(of_one_nit((0.296, 0.316))), D65);
        assert!((0.005..0.02).contains(&bluer), "{bluer}");
    }
}
