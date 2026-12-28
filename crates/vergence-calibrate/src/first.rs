//! What a monitor's controls were at before it was ever calibrated, kept so
//! that calibrating again starts there.
//!
//! White is made right by turning colors down only. Begun each time from where
//! the last time ended, they would go down and down, the brightness up to make
//! good for it, and the black with it.

use vergence_dm::monitor::{At, Knob};

const COLORS: [Knob; 3] = [Knob::Red, Knob::Green, Knob::Blue];

/// As kept: a control and its number a line.
pub fn words(knobs: &[At]) -> String {
    knobs.iter().map(|a| format!("{} {}\n", a.knob.word(), a.now)).collect()
}

/// What was kept. A line that makes no sense is no line.
pub fn read(kept: &str) -> Vec<At> {
    let one = |l: &str| {
        let (knob, now) = l.split_once(' ')?;
        let now = now.trim().parse().ok()?;
        Some(At { knob: Knob::from_word(knob)?, now, max: now })
    };
    kept.lines().filter_map(one).collect()
}

/// What to turn before white is set: the colors that are lower than they were
/// at first. Nothing goes past the monitor's most.
pub fn back_up(kept: &str, now: &[At]) -> Vec<(Knob, u16)> {
    let kept = read(kept);
    let was = |a: &At| kept.iter().find(|k| k.knob == a.knob).map_or(0, |k| k.now).min(a.max);
    let colors = now.iter().filter(|a| COLORS.contains(&a.knob));
    colors.filter(|a| a.now < was(a)).map(|a| (a.knob, was(a))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_go_back_up_and_nothing_else_moves() {
        let at = |knob, now| At { knob, now, max: 100 };
        let first = [at(Knob::Brightness, 40), at(Knob::Red, 100), at(Knob::Green, 50), at(Knob::Blue, 100)];
        let kept = words(&first);
        let now = [at(Knob::Brightness, 35), at(Knob::Red, 100), at(Knob::Green, 60), at(Knob::Blue, 92)];
        assert_eq!(back_up(&kept, &now), [(Knob::Blue, 100)]);
        assert_eq!(back_up(&kept, &first), []);
        assert_eq!(
            back_up("blue\nblue x\nred 999\n\u{0}", &[at(Knob::Red, 90), at(Knob::Blue, 1)]),
            [(Knob::Red, 100)]
        );
        assert_eq!(back_up("", &now), []);
    }
}
