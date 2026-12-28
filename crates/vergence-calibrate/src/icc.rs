//! The profile: what a measured screen is, as an ICC v4 file (ISO 15076-1),
//! which any program or system that manages colors can read.
//!
//! The plain kind for a display: its red, green and blue, and a curve for
//! each. A profile's colors are told as under D50, print's white, so the
//! screen's are brought there first (Bradford's way, as the format asks).

use vergence_color::{D50, Matrix, Three, parts, times};

use crate::screen::Screen;

/// Points of each curve.
const POINTS: usize = 1024;

/// The file's bytes. `name` is what programs list it as; `when` is seconds
/// since 1970.
pub fn profile(screen: &Screen, name: &str, when: u64) -> Vec<u8> {
    let white = screen.white();
    let to_d50 = adaptation(white.map(|v| v / white[1]), D50);
    let light = |l: Three| times(&to_d50, l.map(|v| v / white[1]));
    // The black is left out: the format's black is none, and white is what
    // the three add up to.
    let above = [0, 1, 2].map(|i| white[i] - screen.black[i]);
    let k = white[1] / above[1];
    let mut tags: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"desc", words(name)),
        (b"cprt", words("No copyright, use freely")),
        (b"wtpt", xyz(D50)),
        (b"chad", {
            let mut t = b"sf32\0\0\0\0".to_vec();
            to_d50.iter().flatten().for_each(|v| t.extend(fixed(*v)));
            t
        }),
        (b"lumi", xyz([0.0, white[1], 0.0])),
    ];
    for (i, (color, curve)) in [(b"rXYZ", b"rTRC"), (b"gXYZ", b"gTRC"), (b"bXYZ", b"bTRC")].into_iter().enumerate() {
        tags.push((color, xyz(light(screen.lights[i].map(|v| v * k)))));
        let mut t = b"curv\0\0\0\0".to_vec();
        t.extend((POINTS as u32).to_be_bytes());
        for p in 0..POINTS {
            let share = screen.share(i, p as f64 / (POINTS - 1) as f64);
            t.extend(((share * 65535.0).round() as u16).to_be_bytes());
        }
        tags.push((curve, t));
    }

    let mut table = (tags.len() as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    let start = 128 + 4 + 12 * tags.len();
    for (tag, body) in &tags {
        table.extend(*tag);
        table.extend(((start + data.len()) as u32).to_be_bytes());
        table.extend((body.len() as u32).to_be_bytes());
        data.extend(body);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let mut out = Vec::with_capacity(start + data.len());
    out.extend(((start + data.len()) as u32).to_be_bytes());
    out.extend([0; 4]);
    out.extend([4, 0x30, 0, 0]);
    out.extend(b"mntrRGB XYZ ");
    let (y, m, d) = day(when / 86400);
    for v in [y, m, d, when / 3600 % 24, when / 60 % 60, when % 60] {
        out.extend((v as u16).to_be_bytes());
    }
    out.extend(b"acsp");
    // No platform, flags, maker, model or attributes; relative intent.
    out.extend([0; 24]);
    out.extend(1u32.to_be_bytes());
    D50.iter().for_each(|v| out.extend(fixed(*v)));
    out.resize(128, 0);
    out.extend(table);
    out.extend(data);
    out
}

fn fixed(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

fn xyz(v: Three) -> Vec<u8> {
    let mut t = b"XYZ \0\0\0\0".to_vec();
    v.iter().for_each(|v| t.extend(fixed(*v)));
    t
}

/// Text, in the one language it is in.
fn words(s: &str) -> Vec<u8> {
    let text: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut t = b"mluc\0\0\0\0".to_vec();
    t.extend(1u32.to_be_bytes());
    t.extend(12u32.to_be_bytes());
    t.extend(b"enUS");
    t.extend((text.len() as u32).to_be_bytes());
    t.extend(28u32.to_be_bytes());
    t.extend(text);
    t
}

/// Bradford's: each white taken apart into what the eye's three kinds of
/// cones (nearly) see, those made one white's from the other's, and back.
fn adaptation(from: Three, to: Three) -> Matrix {
    const CONES: Matrix = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let (a, b) = (times(&CONES, from), times(&CONES, to));
    // Column by column: a unit's cones, scaled, and what light has those.
    let columns = [0, 1, 2].map(|c| [CONES[0][c], CONES[1][c], CONES[2][c]]);
    let back = |cones: Three| parts(&columns, cones).unwrap_or_default();
    let by_column = columns.map(|c| back([0, 1, 2].map(|i| c[i] * b[i] / a[i])));
    [0, 1, 2].map(|row| [by_column[0][row], by_column[1][row], by_column[2][row]])
}

/// The year, month and day so many days after January 1, 1970.
fn day(mut days: u64) -> (u64, u64, u64) {
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    for len in [31, 28 + u64::from(leap(year)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < len {
            break;
        }
        days -= len;
        month += 1;
    }
    (year, month, days + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::tests::pretend;

    fn tag<'a>(p: &'a [u8], name: &[u8; 4]) -> &'a [u8] {
        let int = |at: usize| u32::from_be_bytes(p[at..at + 4].try_into().unwrap()) as usize;
        let at = (0..int(128)).map(|i| 132 + 12 * i).find(|at| &p[*at..*at + 4] == name).unwrap();
        &p[int(at + 4)..int(at + 4) + int(at + 8)]
    }

    fn numbers(t: &[u8]) -> Vec<f64> {
        t[8..].chunks(4).map(|c| f64::from(i32::from_be_bytes(c.try_into().unwrap())) / 65536.0).collect()
    }

    #[test]
    fn a_profile_holds_together() {
        let screen = Screen::from_seen(&pretend([2.2; 3])).unwrap();
        let p = profile(&screen, "A screen", 1_798_430_000);
        assert_eq!(u32::from_be_bytes(p[..4].try_into().unwrap()) as usize, p.len());
        assert_eq!(&p[36..40], b"acsp");
        // Its red, green and blue add up to D50, which is what white is there.
        let sum = [b"rXYZ", b"gXYZ", b"bXYZ"].map(|t| numbers(tag(&p, t)));
        for i in 0..3 {
            let v: f64 = sum.iter().map(|s| s[i]).sum();
            assert!((v - D50[i]).abs() < 0.002, "{i}: {v}");
        }
        assert!((numbers(tag(&p, b"lumi"))[1] - screen.white()[1]).abs() < 0.001);
        let curve = tag(&p, b"gTRC");
        assert_eq!(&curve[curve.len() - 2..], [255, 255]);
        assert_eq!(&curve[12..14], [0, 0]);
        let middle = u16::from_be_bytes(curve[12 + 1024..14 + 1024].try_into().unwrap());
        let is = (512.0f64 / 1023.0).powf(2.2);
        assert!((f64::from(middle) / 65535.0 - is).abs() < 0.001);
    }

    /// The server reads back what is written, and its correction makes the
    /// screen true.
    #[test]
    fn read_back_it_corrects_the_screen() {
        use vergence_color::{Correction, Panel};
        let screen = Screen::from_seen(&pretend([2.05, 2.15, 2.3])).unwrap();
        let panel = Panel::read(&profile(&screen, "A screen", 0)).unwrap();
        let tables = Correction::of(&panel).tables(33, 262_145);
        let light = |c: crate::Rgb| {
            let sent = Correction::sent(&tables, c.map(|v| f64::from(v) / 65535.0));
            screen.sum([0, 1, 2].map(|i| screen.share(i, sent[i])))
        };
        let white = light(crate::WHITE);
        assert!(crate::color::apart(&vergence_meter::sensors::Xyz(white), vergence_color::D65) < 0.0003, "{white:?}");
        for c in crate::patches::grays() {
            let (is, want) = (light(c), crate::color::wanted(c, white[1], screen.black));
            let off = crate::color::difference(crate::color::lab(is, white), crate::color::lab(want, white));
            assert!(off < 0.12, "{c:?}: {off}");
        }
    }

    #[test]
    fn whites_and_days() {
        let m = adaptation([0.9505, 1.0, 1.089], D50);
        let w = times(&m, [0.9505, 1.0, 1.089]);
        assert!(w.iter().zip(D50).all(|(a, b)| (a - b).abs() < 1e-9));
        // The figures everyone has for D65 to D50.
        assert!((m[0][0] - 1.0478).abs() < 0.001 && (m[2][2] - 0.7521).abs() < 0.001, "{m:?}");
        assert_eq!(day(0), (1970, 1, 1));
        assert_eq!(day(19_782), (2024, 2, 29));
        assert_eq!(day(20_815), (2026, 12, 28));
    }
}
