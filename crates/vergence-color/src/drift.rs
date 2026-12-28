//! What a quick look at a calibrated screen found: whether it still shows
//! what it showed when it was calibrated.

use crate::Off;

/// White this much brighter or dimmer is worth calibrating again for.
const BRIGHTNESS: f64 = 0.10;
/// And colors this far from what they were: seen side by side.
const COLORS: Off = Off { mean: 1.0, worst: 2.0 };

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drift {
    /// When it was looked at, in seconds since 1970.
    pub when: u64,
    /// White now, and when the screen was calibrated, in nits.
    pub white: f64,
    pub was: f64,
    /// How far colors are from what they were, white's brightness aside.
    pub off: Off,
    /// The monitor's own brightness is what it was calibrated at. None: not known.
    pub level: Option<bool>,
}

impl Drift {
    /// Whether to calibrate again. White's brightness counts only where the
    /// screen changed it, not a person.
    pub fn moved(&self) -> bool {
        self.off.mean > COLORS.mean
            || self.off.worst > COLORS.worst
            || (self.level == Some(true) && (self.white / self.was - 1.0).abs() > BRIGHTNESS)
    }

    pub fn words(&self) -> String {
        let Off { mean, worst } = self.off;
        let colors =
            if mean > COLORS.mean || worst > COLORS.worst { "Its colors have moved" } else { "Its colors have held" };
        let (white, was) = (self.white, self.was);
        let white = match self.level {
            Some(true) => match (white / was - 1.0) * 100.0 {
                p if p.abs() < 1.5 => format!("White is as bright as it was, {white:.0} nits."),
                p => format!(
                    "White is {white:.0} nits, {:.0}% {} than it was.",
                    p.abs(),
                    if p > 0.0 { "brighter" } else { "dimmer" }
                ),
            },
            Some(false) => format!("White is {white:.0} nits, the monitor's brightness having been changed since."),
            None => format!("White is {white:.0} nits and was {was:.0}."),
        };
        format!("{colors}: off by {mean:.1} on average and {worst:.1} at worst from when it was calibrated. {white}")
    }

    /// As a line of `Facts` keeps it.
    pub(crate) fn line(&self) -> String {
        let level = match self.level {
            Some(true) => "same",
            Some(false) => "changed",
            None => "unknown",
        };
        format!("{} {} {} {} {} {level}", self.when, self.white, self.was, self.off.mean, self.off.worst)
    }

    pub(crate) fn read(line: &str) -> Option<Drift> {
        let mut words = line.split_whitespace();
        let when = words.next()?.parse().ok()?;
        let mut number = || words.next()?.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0);
        let (white, was) = (number()?, number().filter(|w| *w > 0.0)?);
        let off = Off { mean: number()?, worst: number()? };
        let level = match words.next()? {
            "same" => Some(true),
            "changed" => Some(false),
            _ => None,
        };
        Some(Drift { when, white, was, off, level })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(white: f64, mean: f64, worst: f64, level: Option<bool>) -> Drift {
        Drift { when: 1_798_480_000, white, was: 119.3, off: Off { mean, worst }, level }
    }

    #[test]
    fn what_is_worth_calibrating_for() {
        assert!(!at(124.7, 0.3, 0.7, Some(true)).moved(), "5% brighter");
        assert!(at(135.0, 0.3, 0.7, Some(true)).moved() && at(100.0, 0.3, 0.7, Some(true)).moved());
        assert!(!at(48.0, 0.3, 0.7, Some(false)).moved(), "turned down by hand");
        assert!(!at(48.0, 0.3, 0.7, None).moved(), "perhaps by hand");
        assert!(at(119.3, 1.2, 1.9, None).moved() && at(119.3, 0.6, 2.4, Some(false)).moved());
    }

    #[test]
    fn in_words() {
        let w = at(124.7, 0.31, 0.72, Some(true)).words();
        assert!(w.starts_with("Its colors have held: off by 0.3 on average and 0.7 at worst"), "{w}");
        assert!(w.ends_with("White is 125 nits, 5% brighter than it was."), "{w}");
        assert!(at(119.0, 0.0, 0.0, Some(true)).words().ends_with("as bright as it was, 119 nits."));
        assert!(at(60.0, 3.0, 5.0, Some(true)).words().contains("have moved"));
        assert!(at(60.0, 0.0, 0.0, Some(true)).words().ends_with("50% dimmer than it was."));
        assert!(at(60.0, 0.0, 0.0, None).words().ends_with("White is 60 nits and was 119."));
    }

    #[test]
    fn kept_and_read_back() {
        for level in [Some(true), Some(false), None] {
            let d = at(124.7, 0.31, 0.72, level);
            assert_eq!(Drift::read(&d.line()), Some(d));
        }
        for l in ["", "1 2 3", "1 2 0 1 1 same", "1 NaN 2 1 1 same", "x 1 1 1 1 same", "1 1 1 -1 1 same"] {
            assert_eq!(Drift::read(l), None, "{l}");
        }
    }
}
