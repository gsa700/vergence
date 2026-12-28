//! A display's ICC profile read: the plain kind (red, green and blue, and a
//! curve for each), which vergence-calibrate writes and most programs do.

use crate::{Three, parts, times};

/// A screen as its profile tells it.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    /// Its red, green and blue at their most, as XYZ; their sum, its white,
    /// has a Y of one.
    pub lights: [Three; 3],
    /// Each one's light at even steps of its number, 0 to 1, never falling.
    pub curves: [Vec<f64>; 3],
    /// How bright its white was when it was measured, in nits, if it says.
    pub nits: Option<f64>,
}

/// No honest profile of this kind is larger.
pub const LARGEST: usize = 1 << 20;

impl Panel {
    pub fn read(bytes: &[u8]) -> Result<Panel, &'static str> {
        const CUT: &str = "it is cut short";
        let int = |at: usize| -> Option<usize> {
            Some(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
        };
        if bytes.len() > LARGEST {
            return Err("it is too large");
        }
        if bytes.get(36..40) != Some(b"acsp") {
            return Err("it is not a color profile");
        }
        if bytes.get(12..24) != Some(b"mntrRGB XYZ ") {
            return Err("it is not a display's profile of the plain kind");
        }
        let count = int(128).ok_or(CUT)?;
        if count > 200 {
            return Err("it lists too much");
        }
        let tag = |name: &[u8; 4]| -> Result<&[u8], &'static str> {
            for at in (0..count).map(|i| 132 + 12 * i) {
                if bytes.get(at..at + 4) == Some(name) {
                    let (from, len) = (int(at + 4).ok_or(CUT)?, int(at + 8).ok_or(CUT)?);
                    return bytes.get(from..from.checked_add(len).ok_or(CUT)?).ok_or(CUT);
                }
            }
            Err("it does not say all of the screen's colors")
        };
        let numbers = |t: &[u8], kind: &[u8; 4], n: usize| -> Result<Vec<f64>, &'static str> {
            let body = t.strip_prefix(kind).and_then(|t| t.get(4..4 + 4 * n)).ok_or("its colors are garbled")?;
            Ok(body.as_chunks::<4>().0.iter().map(|c| f64::from(i32::from_be_bytes(*c)) / 65536.0).collect())
        };
        let xyz = |name| numbers(tag(name)?, b"XYZ ", 3).map(|v| [v[0], v[1], v[2]]);
        // Told as under D50; `chad` is what brought them there, and is undone.
        // A profile without one never left D50.
        let chad = match tag(b"chad") {
            Ok(t) => numbers(t, b"sf32", 9)?,
            Err(_) => vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        };
        let columns = [0, 1, 2].map(|c| [chad[c], chad[3 + c], chad[6 + c]]);
        let back = |v: Three| parts(&columns, v).ok_or("its white makes no sense");
        let mut lights = [back(xyz(b"rXYZ")?)?, back(xyz(b"gXYZ")?)?, back(xyz(b"bXYZ")?)?];
        let white: f64 = lights.iter().map(|l| l[1]).sum();
        if !(0.5..2.0).contains(&white) {
            return Err("its colors do not add up to a white");
        }
        lights.iter_mut().flatten().for_each(|v| *v /= white);
        if parts(&lights, [1.0; 3]).is_none() {
            return Err("its red, green and blue are not three colors");
        }
        let nits = xyz(b"lumi").ok().map(|v| v[1]).filter(|n| *n > 0.0);
        Ok(Panel { lights, curves: [curve(tag(b"rTRC")?)?, curve(tag(b"gTRC")?)?, curve(tag(b"bTRC")?)?], nits })
    }

    /// The light, as shares of each one's most, of three numbers.
    pub fn light(&self, numbers: Three) -> Three {
        let shares = [0, 1, 2].map(|c| along(&self.curves[c], numbers[c]));
        let columns = [0, 1, 2].map(|i| [self.lights[0][i], self.lights[1][i], self.lights[2][i]]);
        times(&columns, shares)
    }
}

/// A curve's height at `x`, 0 to 1, straight between its points.
pub(crate) fn along(curve: &[f64], x: f64) -> f64 {
    let at = x.clamp(0.0, 1.0) * (curve.len() - 1) as f64;
    let i = (at as usize).min(curve.len() - 2);
    curve[i] + (curve[i + 1] - curve[i]) * (at - i as f64)
}

/// A curve's points: as listed, or of a power.
fn curve(t: &[u8]) -> Result<Vec<f64>, &'static str> {
    const ODD: &str = "a curve is garbled";
    let power = |g: f64| -> Result<Vec<f64>, &'static str> {
        if !(0.5..5.0).contains(&g) {
            return Err(ODD);
        }
        Ok((0..1024).map(|i| (f64::from(i) / 1023.0).powf(g)).collect())
    };
    if let Some(t) = t.strip_prefix(b"para\0\0\0\0") {
        // Only the plain power: the others are for scanners and cameras.
        let Some([0, 0, _, _, a, b, c, d]) = t.first_chunk::<8>() else { return Err("a curve is of a kind not read") };
        return power(f64::from(i32::from_be_bytes([*a, *b, *c, *d])) / 65536.0);
    }
    let t = t.strip_prefix(b"curv\0\0\0\0").ok_or(ODD)?;
    let (n, t) = t.split_first_chunk::<4>().ok_or(ODD)?;
    let n = u32::from_be_bytes(*n) as usize;
    let points = t.get(..n.checked_mul(2).ok_or(ODD)?).ok_or(ODD)?;
    let points: Vec<u16> = points.as_chunks::<2>().0.iter().map(|b| u16::from_be_bytes(*b)).collect();
    match points[..] {
        [] => power(1.0),
        [g] => power(f64::from(g) / 256.0),
        _ => {
            let mut last = 0.0f64;
            let all: Vec<f64> = points
                .iter()
                .map(|p| {
                    last = last.max(f64::from(*p) / 65535.0);
                    last
                })
                .collect();
            // All of the light by the last number, or it is no display's.
            if last < 0.9 || all[0] > 0.1 {
                return Err("a curve does not go from dark to bright");
            }
            Ok(all)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A profile's bytes, by hand: these tags and nothing else.
    fn file(tags: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut b = vec![0; 128];
        b[12..24].copy_from_slice(b"mntrRGB XYZ ");
        b[36..40].copy_from_slice(b"acsp");
        b.extend((tags.len() as u32).to_be_bytes());
        let mut at = b.len() + 12 * tags.len();
        for (name, body) in tags {
            b.extend(*name);
            b.extend((at as u32).to_be_bytes());
            b.extend((body.len() as u32).to_be_bytes());
            at += body.len();
        }
        tags.iter().for_each(|(_, body)| b.extend(body));
        b
    }

    fn xyz(v: Three) -> Vec<u8> {
        let mut t = b"XYZ \0\0\0\0".to_vec();
        v.iter().for_each(|v| t.extend(((v * 65536.0) as i32).to_be_bytes()));
        t
    }

    fn plain() -> Vec<(&'static [u8; 4], Vec<u8>)> {
        let gamma = [b"curv\0\0\0\0".as_slice(), &1u32.to_be_bytes(), &(2 * 256u16).to_be_bytes()].concat();
        vec![
            (b"rXYZ", xyz([0.436, 0.222, 0.014])),
            (b"gXYZ", xyz([0.385, 0.717, 0.097])),
            (b"bXYZ", xyz([0.143, 0.061, 0.714])),
            (b"rTRC", gamma.clone()),
            (b"gTRC", gamma.clone()),
            (b"bTRC", gamma),
        ]
    }

    #[test]
    fn a_plain_profile_is_read() {
        let p = Panel::read(&file(&plain())).unwrap();
        assert!((p.lights.iter().map(|l| l[1]).sum::<f64>() - 1.0).abs() < 1e-9);
        assert!((along(&p.curves[1], 0.5) - 0.25).abs() < 1e-4);
        assert!((p.light([1.0; 3])[1] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn nonsense_is_refused_and_nothing_breaks() {
        assert!(Panel::read(&[]).is_err());
        let good = file(&plain());
        for cut in 0..good.len() {
            assert!(Panel::read(&good[..cut]).is_err(), "cut at {cut}");
        }
        // Any byte wrong: read or refused, never a panic, and what is read
        // makes tables.
        for at in 0..good.len() {
            for v in [0, 0x7f, 0x80, 0xff] {
                let mut b = good.clone();
                b[at] = v;
                if let Ok(p) = Panel::read(&b) {
                    let t = crate::Correction::of(&p).tables(33, 256);
                    assert!(t.matrix.iter().flatten().all(|v| v.is_finite()));
                }
            }
        }
        let mut same = plain();
        same[1].1 = same[0].1.clone();
        assert!(Panel::read(&file(&same)).is_err(), "two reds");
        assert!(Panel::read(&file(&plain()[..5])).is_err(), "no blue curve");
        let mut flat = plain();
        flat[3].1 = [b"curv\0\0\0\0".as_slice(), &3u32.to_be_bytes(), &[0; 6]].concat();
        assert!(Panel::read(&file(&flat)).is_err());
    }
}
