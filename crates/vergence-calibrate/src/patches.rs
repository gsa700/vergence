//! The colors a screen is measured in.

use crate::{BLACK, Rgb, WHITE};

/// Steps of gray, black and white included: every fifth of the 256 numbers a
/// picture has, so that each is shown exactly as asked.
pub const GRAYS: usize = 52;

/// Somewhat over a hundred: a ramp of gray, which gives the curves; four levels of
/// red by four of green by four of blue, for how the three add up; and a few
/// of the soft colors pictures are full of. White is first and last, so what
/// the screen drifted meanwhile shows.
pub fn all() -> Vec<Rgb> {
    let mut all: Vec<Rgb> = grays();
    let level = |i: u16| i * 85 * 257;
    for r in 0..4 {
        for g in 0..4 {
            for b in 0..4 {
                if !(r == g && g == b) {
                    all.push([level(r), level(g), level(b)]);
                }
            }
        }
    }
    // Skin, light and dark; sky, leaf, sand, wine.
    for [r, g, b] in [[224, 172, 150], [115, 82, 68], [98, 122, 157], [87, 108, 67], [214, 190, 140], [110, 40, 60]] {
        all.push([r, g, b].map(|v: u16| v * 257));
    }
    // From bright to dark: the meter and the panel settle soonest between
    // neighbors.
    all.sort_by_key(|c| std::cmp::Reverse(brightness(c)));
    all.push(WHITE);
    all
}

/// A third of those, spread over all of them, white first and last: enough to
/// tell whether a correction does what it should.
pub fn some() -> Vec<Rgb> {
    let mut some: Vec<Rgb> = all().into_iter().step_by(3).collect();
    some.extend([BLACK, WHITE]);
    some
}

pub fn grays() -> Vec<Rgb> {
    (0..GRAYS as u16).map(|i| [i * 5 * 257; 3]).collect()
}

/// Roughly, for the order alone.
fn brightness([r, g, b]: &Rgb) -> u64 {
    let light = |v: &u16| u64::from(*v) * u64::from(*v);
    2 * light(r) + 7 * light(g) + light(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_once_but_white_and_exact() {
        let all = all();
        assert_eq!(all.len(), 119);
        assert_eq!((all[0], all[117], all[118]), (WHITE, BLACK, WHITE));
        let mut once = all[..118].to_vec();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), 118);
        assert!(all.iter().flatten().all(|v| v.is_multiple_of(257)), "all of eight bits");
        for c in [[u16::MAX, 0, 0], [0, u16::MAX, 0], [0, 0, u16::MAX]] {
            assert!(all.contains(&c));
        }
        assert_eq!((grays()[0], grays()[GRAYS - 1]), (BLACK, WHITE));
    }
}
