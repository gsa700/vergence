//! What a calibration came to, in the few numbers a person is told: kept
//! beside the profile by vergence-calibrate, shown by Settings.
//!
//! A line each, a name and what it is: `white 119.3`. A line that is not
//! known, or makes no sense, is no line.

use crate::Drift;

/// How far colors are from what they should be (CIEDE2000).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Off {
    pub mean: f64,
    pub worst: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// When the screen was measured, in seconds since 1970.
    pub when: u64,
    /// The kind of light the meter's readings were suited to, in words.
    pub light: String,
    /// White and black, in nits. 0: not known.
    pub white: f64,
    pub black: f64,
    /// White from D65, in u'v'.
    pub apart: Option<f64>,
    /// As the screen is by itself.
    pub before: Option<Off>,
    /// With its colors corrected.
    pub after: Option<Off>,
    /// The monitor's own brightness it was measured at, in percent.
    pub brightness: Option<u32>,
    /// The last quick look at whether it still holds.
    pub drift: Option<Drift>,
}

impl Facts {
    pub fn words(&self) -> String {
        let mut s = format!("when {}\nlight {}\nwhite {}\nblack {}\n", self.when, self.light, self.white, self.black);
        if let Some(a) = self.apart {
            s += &format!("apart {a}\n");
        }
        if let Some(b) = self.brightness {
            s += &format!("brightness {b}\n");
        }
        for (name, off) in [("before", self.before), ("after", self.after)] {
            if let Some(o) = off {
                s += &format!("{name} {} {}\n", o.mean, o.worst);
            }
        }
        if let Some(d) = &self.drift {
            s += &format!("drift {}\n", d.line());
        }
        s
    }

    pub fn read(text: &str) -> Facts {
        let number = |v: &str| v.trim().parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0);
        let off = |v: &str| {
            let (mean, worst) = v.split_once(' ')?;
            Some(Off { mean: number(mean)?, worst: number(worst)? })
        };
        let mut f = Facts::default();
        for (name, v) in text.lines().filter_map(|l| l.split_once(' ')) {
            match name {
                "when" => f.when = v.trim().parse().unwrap_or(0),
                "light" => f.light = v.chars().filter(|c| !c.is_control()).take(80).collect(),
                "white" => f.white = number(v).unwrap_or(0.0),
                "black" => f.black = number(v).unwrap_or(0.0),
                "apart" => f.apart = number(v),
                "brightness" => f.brightness = v.trim().parse().ok().filter(|b| *b <= 100),
                "before" => f.before = off(v),
                "after" => f.after = off(v),
                "drift" => f.drift = Drift::read(v),
                _ => {}
            }
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_written_and_nonsense_is_nothing() {
        let f = Facts {
            when: 1_798_000_000,
            light: "LED with a fluoride red".into(),
            white: 119.3,
            black: 0.111,
            apart: Some(0.0003),
            before: Some(Off { mean: 1.19, worst: 2.92 }),
            after: Some(Off { mean: 0.27, worst: 1.31 }),
            brightness: Some(35),
            drift: Some(Drift {
                when: 1_798_480_000,
                white: 124.7,
                was: 119.3,
                off: Off { mean: 0.3, worst: 0.7 },
                level: Some(true),
            }),
        };
        assert_eq!(Facts::read(&f.words()), f);
        assert_eq!(Facts::read(&Facts::default().words()), Facts::default());
        assert_eq!(
            Facts::read("white NaN\nblack -1\nbefore 1\nafter inf 2\nwhen x\nbrightness 101\n\u{0}\nelse 1"),
            Facts::default()
        );
    }
}
