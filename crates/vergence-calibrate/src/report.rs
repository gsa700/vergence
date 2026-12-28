//! How true a screen's colors are, in words and numbers.

use crate::color::{self, D65, Three, lab};
use crate::screen::{Screen, Seen};
use crate::{BLACK, Rgb, WHITE};

#[derive(Debug, Clone, Copy)]
pub struct Differences {
    pub mean: f64,
    pub worst: f64,
    /// The color that is the worst.
    pub at: Rgb,
}

impl Differences {
    fn words(&self) -> String {
        let [r, g, b] = self.at.map(|v| v / 257);
        format!("{:.2} on average, {:.2} at worst (#{r:02x}{g:02x}{b:02x})", self.mean, self.worst)
    }
}

pub(crate) fn differences(all: impl Iterator<Item = (Rgb, Three, Three)>, white: Three) -> Differences {
    let mut d = Differences { mean: 0.0, worst: 0.0, at: WHITE };
    let mut n = 0;
    for (c, one, two) in all {
        let off = color::difference(lab(one, white), lab(two, white));
        d.mean += off;
        n += 1;
        if off > d.worst {
            (d.worst, d.at) = (off, c);
        }
    }
    d.mean /= f64::from(n.max(1));
    d
}

pub struct Report {
    pub nits: f64,
    pub black: f64,
    pub white_apart: f64,
    /// White at the end over white at the start.
    pub drift: f64,
    /// From what sRGB asks for, as the screen is.
    pub now: Differences,
    /// The same of the grays alone.
    pub grays: Differences,
    /// The profile from what was measured: what correcting by it leaves.
    pub fit: Differences,
    /// What the screen cannot show, its colors corrected as well as can be.
    pub reach: Differences,
}

impl Report {
    pub fn of(screen: &Screen, seen: &[Seen]) -> Report {
        let white = screen.white();
        let ideal = color::of_one_nit(D65).map(|v| v * white[1]);
        let want = |c: Rgb| color::wanted(c, white[1], screen.black);
        let whites: Vec<f64> = seen.iter().filter(|(c, _)| *c == WHITE).map(|(_, x)| x.nits()).collect();
        let gray = |c: &Rgb| c[0] == c[1] && c[1] == c[2];
        Report {
            nits: white[1],
            black: screen.black[1],
            white_apart: color::apart(&vergence_meter::sensors::Xyz(white), D65),
            drift: whites.last().zip(whites.first()).map_or(1.0, |(b, a)| b / a),
            now: differences(seen.iter().map(|(c, x)| (*c, x.0, want(*c))), ideal),
            grays: differences(seen.iter().filter(|(c, _)| gray(c)).map(|(c, x)| (*c, x.0, want(*c))), ideal),
            fit: differences(seen.iter().map(|(c, x)| (*c, x.0, screen.light(*c))), ideal),
            reach: differences(seen.iter().map(|(c, _)| (*c, screen.nearest(want(*c)), want(*c))), ideal),
        }
    }

    pub fn words(&self) -> String {
        let d = Differences::words;
        format!(
            "White: {:.1} nits, {:.4} from D65 in u'v'\n\
             Black: {:.3} nits ({:.0} to 1)\n\
             White changed by {:+.1}% while measuring\n\
             \n\
             How far colors are from sRGB's at gamma 2.2 (CIEDE2000: under 1 is hard to see, 3 is plain)\n\
             As the screen is:     {}\n\
             Its grays alone:      {}\n\
             Not to be corrected:  {}\n\
             The profile's error:  {}\n",
            self.nits,
            self.white_apart,
            self.black,
            self.nits / self.black.max(1e-6),
            (self.drift - 1.0) * 100.0,
            d(&self.now),
            d(&self.grays),
            d(&self.reach),
            d(&self.fit),
        )
    }
}

/// Whether white is as bright as it was at first: within what a warm screen
/// wanders in some minutes.
pub fn steady(first: f64, now: f64) -> bool {
    (now / first - 1.0).abs() < 0.015
}

/// What a corrected screen shows, from readings that have white and black
/// among them.
pub fn check(seen: &[Seen]) -> Option<(Differences, String)> {
    let find = |c: Rgb| seen.iter().find(|(s, _)| *s == c).map(|(_, x)| x);
    let (white, black) = (find(WHITE)?, find(BLACK)?);
    let ideal = color::of_one_nit(D65).map(|v| v * white.nits());
    let off = |only_grays: bool| {
        let seen = seen.iter().filter(move |(c, _)| !only_grays || (c[0] == c[1] && c[1] == c[2]));
        differences(seen.map(|(c, x)| (*c, x.0, color::wanted(*c, white.nits(), black.0))), ideal)
    };
    let all = off(false);
    let words = format!(
        "Corrected, from {} colors\n\
         White: {:.1} nits, {:.4} from D65 in u'v'\n\
         Now it is off by:     {}\n\
         Its grays alone:      {}\n",
        seen.len(),
        white.nits(),
        color::apart(white, D65),
        all.words(),
        off(true).words(),
    );
    Some((all, words))
}

/// Every reading, a line each, for whoever wants the numbers.
pub fn readings(seen: &[Seen]) -> String {
    let mut s = String::from("color    X         Y         Z\n");
    for (c, x) in seen {
        let [r, g, b] = c.map(|v| (f64::from(v) / 257.0).round() as u8);
        let [x, y, z] = x.0;
        s += &format!("#{r:02x}{g:02x}{b:02x}  {x:<8.4}  {y:<8.4}  {z:<8.4}\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patches;
    use vergence_meter::sensors::Xyz;

    #[test]
    fn a_step_in_the_light_is_seen() {
        assert!(steady(119.5, 119.3) && steady(119.5, 120.5));
        assert!(!steady(119.5, 114.2) && !steady(119.5, 0.0) && !steady(0.0, 0.0));
    }

    #[test]
    fn a_check_needs_its_white_and_black() {
        let seen: Vec<Seen> =
            patches::some().into_iter().map(|c| (c, Xyz(color::wanted(c, 118.0, [0.1, 0.1, 0.12])))).collect();
        assert!(check(&seen).unwrap().0.worst < 1e-6);
        assert!(check(&seen[1..5]).is_none());
    }

    #[test]
    fn a_perfect_screen_and_one_too_light() {
        let screen = |power: f64| -> Report {
            let black = [0.1, 0.1, 0.12];
            let seen: Vec<Seen> = patches::all()
                .into_iter()
                .map(|c| {
                    // Lighter in between by its power; the ends the same.
                    let c2 = c.map(|v| ((f64::from(v) / 65535.0).powf(power / 2.2) * 65535.0).round() as u16);
                    (c, Xyz(color::wanted(c2, 120.0, black)))
                })
                .collect();
            Report::of(&Screen::from_seen(&seen).unwrap(), &seen)
        };
        let good = screen(2.2);
        assert!(good.now.worst < 0.02 && good.fit.worst < 0.2 && good.reach.worst < 0.02, "{}", good.words());
        assert!((good.drift - 1.0).abs() < 1e-9);
        let light = screen(2.0);
        assert!(light.now.mean > 1.5 && light.grays.mean > 1.0, "{}", light.words());
        assert!(light.reach.worst < 0.02, "all of it can be corrected");
    }
}
