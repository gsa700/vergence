//! The bar Deadwax asks the desktop to draw, and the step the window says.
//!
//! The desktop draws the bar. The steps are only shown: a press on one is
//! taking hold of the window, so the window says the step too, where a
//! screen reader finds it. Nothing here opens a drive.

use vergence_ui::BarRow;

/// Disc, then the rip, then filing it. The window opens on Disc.
pub(crate) const STEPS: &[(u32, &str)] = &[(1, "Disc"), (2, "Rip"), (3, "Intake")];

pub(crate) const DISC: u32 = 1;
/// The rip. A normal build has not started one, so nothing reads this yet.
#[cfg_attr(not(any(test, feature = "show")), allow(dead_code))]
pub(crate) const RIP: u32 = 2;
/// Filing what was read. A normal build has not finished one.
#[cfg_attr(not(any(test, feature = "show")), allow(dead_code))]
pub(crate) const INTAKE: u32 = 3;

/// The step a screen reader is told. The window is on Disc from the start,
/// so a step this page does not know is still Disc.
pub(crate) fn spoken_step(step: u32) -> &'static str {
    match step {
        2 => "Rip",
        3 => "Intake",
        _ => "Disc",
    }
}

/// The model as the bar says it: the drive's own words, with the padding
/// sysfs leaves in the middle taken out. The picture build names its own
/// drive, so this is unused there outside the tests.
#[cfg_attr(all(feature = "show", not(test)), allow(dead_code))]
pub(crate) fn model_words(model: &str) -> String {
    model.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Quiet text at the end of the bar: the drive and its sample offset.
/// A positive offset wears a plus, as the drive's own reading of it does.
/// The number is one the caller measured or read back. Nothing here invents one.
#[cfg_attr(all(feature = "show", not(test)), allow(dead_code))]
pub(crate) fn drive_note(name: &str, offset: i32) -> String {
    let offset = if offset > 0 { format!("+{offset}") } else { offset.to_string() };
    format!("{name} · offset {offset}")
}

/// The bar's note once a read has found the tray empty. No offset is invented.
/// A normal build has not looked in the tray, so it names the model alone.
#[cfg(test)]
pub(crate) fn drive_line(model: &str, offset: Option<i32>) -> String {
    match offset {
        Some(offset) => drive_note(model, offset),
        None => format!("{model} · no disc"),
    }
}

/// A drive that has a disc and no saved offset. No number is invented.
pub(crate) fn drive_unmeasured(model: &str) -> String {
    format!("{model} · offset not measured yet")
}

/// The bar for this step. `note` is the drive line, or empty when no drive
/// has been named. No buttons: the desktop owns the window's, and
/// Preferences is a command, not a gear.
pub(crate) fn bar_for(step: u32, note: &str) -> BarRow {
    BarRow::named("Deadwax").steps(STEPS, step).note(note)
}

#[cfg(test)]
mod tests {
    use vergence_ui::{Bar, BarMiddle};

    use super::*;

    fn named(step: u32, note: &str) -> (String, Vec<(u32, String)>, u32, bool, String) {
        let bar = bar_for(step, note).into_bar();
        let Bar::Row { lead, middle, trail, .. } = bar else { panic!("a row") };
        assert!(lead.is_empty(), "no buttons of our own");
        assert!(trail.is_empty(), "no gear");
        let BarMiddle::Named { name, words, front, views, note } = middle else { panic!("the name and the steps") };
        let words = words.into_iter().map(|w| (w.id, w.title)).collect();
        (name, words, front, views, note)
    }

    #[test]
    fn the_window_opens_on_disc_with_no_drive() {
        let (name, words, front, views, note) = named(DISC, "");
        assert_eq!(name, "Deadwax");
        assert_eq!(words, vec![(1, "Disc".into()), (2, "Rip".into()), (3, "Intake".into())]);
        assert_eq!(front, DISC);
        assert!(!views, "a step is shown, not pressed");
        assert_eq!(note, "");
        assert_eq!(spoken_step(DISC), "Disc");
        assert_eq!(spoken_step(0), "Disc");
    }

    #[test]
    fn the_current_step_is_boxed_and_said() {
        let note_text = drive_note("BD-RW BDR-209D", 667);
        let (_, _, front, views, note) = named(2, &note_text);
        assert_eq!(front, 2);
        assert!(!views);
        assert_eq!(note, "BD-RW BDR-209D · offset +667");
        assert_eq!(spoken_step(1), "Disc");
        assert_eq!(spoken_step(2), "Rip");
        assert_eq!(spoken_step(3), "Intake");
        assert_eq!(spoken_step(4), "Disc");
    }

    #[test]
    fn an_empty_tray_names_no_offset_and_a_new_drive_names_no_number() {
        assert_eq!(drive_line("BD-RW BDR-209D", None), "BD-RW BDR-209D · no disc");
        assert_eq!(drive_line("BD-RW BDR-209D", Some(667)), "BD-RW BDR-209D · offset +667");
        assert_eq!(drive_unmeasured("BD-RW BDR-209D"), "BD-RW BDR-209D · offset not measured yet");
        assert_eq!(model_words("BD-RW   BDR-209D"), "BD-RW BDR-209D");
        assert_eq!(model_words("  "), "");
    }

    #[test]
    fn the_offset_wears_a_sign_only_when_it_is_not_zero() {
        assert_eq!(drive_note("drive", 667), "drive · offset +667");
        assert_eq!(drive_note("drive", -40), "drive · offset -40");
        assert_eq!(drive_note("drive", 0), "drive · offset 0");
    }
}
