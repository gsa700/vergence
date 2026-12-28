//! A screen just turned on: its light shifts until it is warm.

use std::time::Duration;

/// Minutes until a screen shows what it will go on showing: what the makers
/// of screens and of meters ask for.
const WARM: u64 = 30;

/// What to tell someone about to measure a screen that has been on for so
/// long. None: it is warm.
pub fn warming(on: Duration) -> Option<String> {
    let on = on.as_secs() / 60;
    let left = WARM.checked_sub(on).filter(|l| *l > 0)?;
    let minutes = |n: u64| if n == 1 { "1 minute".to_string() } else { format!("{n} minutes") };
    let been = if on == 0 { "less than a minute".into() } else { minutes(on) };
    // "In this session": what was before it is not known.
    Some(format!(
        "The screen has been on for {been} in this session: for the truest colors, let it warm up for another {}.",
        minutes(left)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn until_it_is_warm() {
        let after = |s| warming(Duration::from_secs(s));
        assert!(
            after(20).unwrap().contains("for less than a minute in")
                && after(20).unwrap().contains("another 30 minutes")
        );
        assert!(
            after(8 * 60 + 5).unwrap().contains("for 8 minutes in")
                && after(8 * 60).unwrap().contains("another 22 minutes")
        );
        assert!(after(29 * 60 + 59).unwrap().ends_with("another 1 minute."));
        assert_eq!(after(30 * 60), None);
        assert_eq!(after(1 << 40), None);
    }
}
