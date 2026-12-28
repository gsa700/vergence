//! Which screen the meter is on: all dark, then each lit in turn.

use crate::{BLACK, Rgb, Stop, WHITE};

/// The one of `screens` whose light the meter sees. `fill` fills one,
/// `nits` reads the meter. None: it is on none of them.
pub fn find<C>(
    cx: &mut C,
    screens: &[String],
    mut fill: impl FnMut(&mut C, &str, Rgb) -> Result<(), Stop>,
    mut nits: impl FnMut(&mut C) -> Result<f64, Stop>,
) -> Result<Option<String>, Stop> {
    for s in screens {
        fill(cx, s, BLACK)?;
    }
    let dark = nits(cx)?;
    let mut best: Option<(f64, &String)> = None;
    for s in screens {
        fill(cx, s, WHITE)?;
        let lit = nits(cx)?;
        fill(cx, s, BLACK)?;
        // A screen beside it lights the room a little: the one it is on is
        // many times brighter than dark, and the brightest of them.
        if lit > dark * 4.0 + 2.0 && best.is_none_or(|(b, _)| lit > b) {
            best = Some((lit, s));
        }
    }
    Ok(best.map(|(_, s)| s.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much of each screen's light reaches the meter, and what is lit.
    struct Room {
        reach: Vec<f64>,
        lit: Vec<bool>,
        lamp: f64,
    }

    fn on(reach: &[f64], lamp: f64) -> Option<String> {
        let screens: Vec<String> = (0..reach.len()).map(|i| i.to_string()).collect();
        let mut room = Room { reach: reach.to_vec(), lit: vec![true; reach.len()], lamp };
        find(
            &mut room,
            &screens,
            |r, s, c| {
                r.lit[s.parse::<usize>().unwrap()] = c == WHITE;
                Ok(())
            },
            |r| Ok(r.lamp + r.reach.iter().zip(&r.lit).map(|(n, on)| if *on { *n } else { n / 1000.0 }).sum::<f64>()),
        )
        .unwrap()
    }

    #[test]
    fn the_screen_it_is_on() {
        assert_eq!(on(&[150.0], 0.0).as_deref(), Some("0"));
        assert_eq!(on(&[3.0, 150.0, 8.0], 0.1).as_deref(), Some("1"));
    }

    #[test]
    fn on_none_of_them() {
        assert_eq!(on(&[1.5, 0.4], 0.0), None, "on the desk, facing the room");
        assert_eq!(on(&[30.0], 200.0), None, "facing a lamp");
        assert_eq!(on(&[], 0.0), None);
    }
}
