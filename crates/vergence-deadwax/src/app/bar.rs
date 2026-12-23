//! The bar Deadwax asks the desktop to draw, and the step the window says.
//!
//! The desktop draws the bar. The steps are only shown: a press on one is
//! taking hold of the window, so the window says the step too, where a
//! screen reader finds it. Nothing here opens a drive.

use vergence_ui::BarRow;

/// Disc, then the rip, then filing it. Ids are the bar's, and none is 0.
pub(crate) const STEPS: &[(u32, &str)] = &[(1, "Disc"), (2, "Rip"), (3, "Intake")];

/// Bus 72 is the named bar: the program's name, the steps, and the note.
pub(crate) const BUS_NEEDS: u32 = 72;

/// How far the rip has come. 0: nothing has begun, so no step is current.
pub(crate) fn spoken_step(step: u32) -> &'static str {
    match step {
        1 => "Disc",
        2 => "Rip",
        3 => "Intake",
        _ => "Nothing has begun",
    }
}

/// Quiet text at the end of the bar: the drive and its sample offset.
/// A positive offset wears a plus, as the drive's own reading of it does.
pub(crate) fn drive_note(name: &str, offset: i32) -> String {
    let offset = if offset > 0 { format!("+{offset}") } else { offset.to_string() };
    format!("{name} · offset {offset}")
}

/// The bar for this step. `drive` is the open drive's name and sample
/// offset; none, and the note is empty. No buttons: the desktop owns the
/// window's, and Preferences is a command, not a gear.
pub(crate) fn bar_for(step: u32, drive: Option<(&str, i32)>) -> BarRow {
    let note = drive.map(|(name, offset)| drive_note(name, offset)).unwrap_or_default();
    BarRow::named("Deadwax").steps(STEPS, step).note(&note)
}

#[cfg(test)]
mod tests {
    use vergence_ui::{Bar, BarMiddle};

    use super::*;

    fn named(step: u32, drive: Option<(&str, i32)>) -> (String, Vec<(u32, String)>, u32, bool, String) {
        let bar = bar_for(step, drive).into_bar();
        let Bar::Row { lead, middle, trail, .. } = bar else { panic!("a row") };
        assert!(lead.is_empty(), "no buttons of our own");
        assert!(trail.is_empty(), "no gear");
        let BarMiddle::Named { name, words, front, views, note } = middle else { panic!("the name and the steps") };
        let words = words.into_iter().map(|w| (w.id, w.title)).collect();
        (name, words, front, views, note)
    }

    #[test]
    fn nothing_begun_has_no_current_step_and_no_drive() {
        let (name, words, front, views, note) = named(0, None);
        assert_eq!(name, "Deadwax");
        assert_eq!(words, vec![(1, "Disc".into()), (2, "Rip".into()), (3, "Intake".into())]);
        assert_eq!(front, 0);
        assert!(!views, "a step is shown, not pressed");
        assert_eq!(note, "");
        assert_eq!(spoken_step(0), "Nothing has begun");
    }

    #[test]
    fn the_current_step_is_boxed_and_said() {
        let (_, _, front, views, note) = named(2, Some(("BD-RW BDR-209D", 667)));
        assert_eq!(front, 2);
        assert!(!views);
        assert_eq!(note, "BD-RW BDR-209D · offset +667");
        assert_eq!(spoken_step(1), "Disc");
        assert_eq!(spoken_step(2), "Rip");
        assert_eq!(spoken_step(3), "Intake");
        assert_eq!(spoken_step(4), "Nothing has begun");
    }

    #[test]
    fn the_offset_wears_a_sign_only_when_it_is_not_zero() {
        assert_eq!(drive_note("drive", 667), "drive · offset +667");
        assert_eq!(drive_note("drive", -40), "drive · offset -40");
        assert_eq!(drive_note("drive", 0), "drive · offset 0");
    }
}
