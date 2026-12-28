//! A monitor's own controls turned until its white is right: first the color
//! of white, by the amounts of red, green and blue, which only ever dim it;
//! then the brightness.
//!
//! Nothing is taken for granted about what a control's numbers mean: on one
//! monitor half as much red is half the number, on another three quarters of
//! it, and in some of its picture modes a control does nothing at all. Each
//! turn is measured, and the next goes by what the last one did.
//!
//! Some monitors do a change of color by half at once, and the rest when they
//! next start up or lose the signal: white set right would be wrong the next
//! day. Another preset chosen and the person's own again makes them do all of
//! it ([`settle`]), so that what is measured is what stays.

use vergence_dm::monitor::{At, Knob};
use vergence_meter::sensors::Xyz;

use crate::color::{self, Three};
use crate::{BLACK, Desk, Stop, WHITE};

/// What white should be.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub nits: f64,
    pub white: (f64, f64),
}

impl Default for Target {
    fn default() -> Self {
        Target { nits: 120.0, white: color::D65 }
    }
}

/// How it came out.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub before: Xyz,
    pub after: Xyz,
    pub color: Turned,
    pub brightness: Turned,
}

/// Whether a control could do its part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turned {
    /// As near as its steps come.
    Done,
    /// It ends before the target.
    AtItsEnd,
    /// It is there and does nothing (some picture modes hold it).
    Dead,
    /// The monitor has none.
    Missing,
}

const COLORS: [Knob; 3] = [Knob::Red, Knob::Green, Knob::Blue];
/// MCCS's "User 1" color preset, where red, green and blue are the person's.
const OWN: u16 = 11;
/// Another of its presets, one nearly every monitor has: 6500 K.
const OTHER: u16 = 5;
/// Rounds of color before the best so far is good enough.
const ROUNDS: usize = 8;

/// Turns the monitor's controls toward `target`. On an error they are left as
/// they were at that moment: the caller puts them back.
pub fn adjust(desk: &mut impl Desk, target: Target) -> Result<Outcome, Stop> {
    let before = desk.look(WHITE)?;
    let mut color = white(desk, target)?;
    if color == Turned::Dead {
        // The preset the person chose may hold them; its own preset does not.
        let preset = value(&desk.knobs()?, Knob::Preset);
        if let Some(was) = preset.filter(|p| *p != OWN)
            && desk.turn(Knob::Preset, OWN).is_ok()
        {
            color = white(desk, target)?;
            if color == Turned::Dead {
                desk.turn(Knob::Preset, was)?;
            }
        }
    }
    let mut bright = brightness(desk, target)?;
    // A backlight's color changes a little with its brightness.
    if color == Turned::Done && bright != Turned::Missing && color::apart(&desk.look(WHITE)?, target.white) > 0.002 {
        color = white(desk, target)?;
        bright = brightness(desk, target)?;
    }
    Ok(Outcome { before, after: desk.look(WHITE)?, color, brightness: bright })
}

fn value(knobs: &[At], knob: Knob) -> Option<u16> {
    knobs.iter().find(|a| a.knob == knob).map(|a| a.now)
}

/// The color of white, by red, green and blue. They only go down from where
/// they are: past it, a monitor clips its brightest colors.
fn white(desk: &mut impl Desk, target: Target) -> Result<Turned, Stop> {
    let knobs = desk.knobs()?;
    let Some(start) = three(|i| value(&knobs, COLORS[i])).filter(|s| s.iter().all(|v| *v > 1)) else {
        return Ok(Turned::Missing);
    };
    let dark = desk.look(BLACK)?.0;
    let less_dark = |x: Xyz| -> Three { [0, 1, 2].map(|i| x.0[i] - dark[i]) };
    let mut lights = [[0.0; 3]; 3];
    for (i, l) in lights.iter_mut().enumerate() {
        let mut c = BLACK;
        c[i] = u16::MAX;
        *l = less_dark(desk.look(c)?);
    }
    let odd = || "the screen's red, green and blue could not be told apart: is the meter flat on it?".to_string();
    let want = color::parts(&lights, color::of_one_nit(target.white)).filter(|w| w.iter().all(|p| *p > 0.0));
    let want = want.ok_or_else(odd)?;

    let mut now = start;
    // How a light answers its control: its share goes as the number to this power.
    let mut power = [1.5f64; 3];
    // The one that stays where it is, being the scarcest.
    let mut anchor = None;
    let mut last: Option<([u16; 3], Three)> = None;
    let mut best: Option<(f64, [u16; 3])> = None;
    let mut tried: Vec<[u16; 3]> = Vec::new();
    for round in 0..ROUNDS {
        let seen = desk.look(WHITE)?;
        let off = color::apart(&seen, target.white);
        if best.is_none_or(|(b, _)| off < b) {
            best = Some((off, now));
        }
        let has = color::parts(&lights, less_dark(seen)).filter(|h| h.iter().all(|p| *p > 0.0)).ok_or_else(odd)?;
        let need = [0, 1, 2].map(|i| want[i] / has[i]);
        let a = *anchor.get_or_insert_with(|| (0..3).max_by(|x, y| need[*x].total_cmp(&need[*y])).unwrap_or(0));
        let share = [0, 1, 2].map(|i| has[i] / has[a]);
        if let Some((then, was)) = last {
            let mut moved = false;
            let mut asked = false;
            for i in (0..3).filter(|i| then[*i] != now[*i]) {
                let turn = (f64::from(now[i]) / f64::from(then[i])).ln();
                let did = (share[i] / was[i]).ln();
                // Too small a turn says nothing about the control.
                if turn.abs() >= 0.015 {
                    asked = true;
                    moved |= did / turn > 0.2;
                    power[i] = (did / turn).clamp(0.4, 4.0);
                }
            }
            if round == 1 && asked && !moved {
                turn_all(desk, now, start)?;
                return Ok(Turned::Dead);
            }
        }
        let next = [0, 1, 2].map(|i| {
            let k = (need[i] / need[a]).powf(1.0 / power[i]);
            (f64::from(now[i]) * k).round().clamp(1.0, f64::from(start[i])) as u16
        });
        // Where it was before: the target is between two of its steps.
        if next == now || tried.contains(&next) {
            break;
        }
        tried.push(now);
        last = Some((now, share));
        turn_all(desk, now, next)?;
        now = next;
    }
    if let Some((_, at)) = best {
        turn_all(desk, now, at)?;
    }
    Ok(Turned::Done)
}

fn turn_all(desk: &mut impl Desk, now: [u16; 3], to: [u16; 3]) -> Result<(), Stop> {
    for i in (0..3).filter(|i| now[*i] != to[*i]) {
        desk.turn(COLORS[i], to[i])?;
    }
    if now != to { settle(desk) } else { Ok(()) }
}

/// Has the monitor do all of what its colors were set to: see the module's
/// notes. Only where its own preset is chosen, the only one they are of.
pub fn settle(desk: &mut impl Desk) -> Result<(), Stop> {
    let was = desk.knobs()?;
    if value(&was, Knob::Preset) != Some(OWN) {
        return Ok(());
    }
    // One that will not take another preset stays as it is.
    if desk.turn(Knob::Preset, OTHER).is_err() {
        return Ok(());
    }
    desk.turn(Knob::Preset, OWN)?;
    let now = desk.knobs()?;
    if value(&now, Knob::Preset) != Some(OWN) {
        return Err("the monitor did not go back to its own color preset".into());
    }
    // A preset may bring numbers of its own along.
    for knob in COLORS.into_iter().chain([Knob::Brightness]) {
        if let (Some(a), Some(b)) = (value(&was, knob), value(&now, knob))
            && a != b
        {
            desk.turn(knob, a)?;
        }
    }
    Ok(())
}

fn three(f: impl Fn(usize) -> Option<u16>) -> Option<[u16; 3]> {
    Some([f(0)?, f(1)?, f(2)?])
}

fn brightness(desk: &mut impl Desk, target: Target) -> Result<Turned, Stop> {
    let Some(At { now: start, max, .. }) = desk.knobs()?.into_iter().find(|a| a.knob == Knob::Brightness) else {
        return Ok(Turned::Missing);
    };
    // The nearest seen below the target and above it.
    let mut under: Option<(u16, f64)> = None;
    let mut over: Option<(u16, f64)> = None;
    let mut last: Option<(u16, f64)> = None;
    let mut now = start;
    // Each round halves what is left between the two at worst.
    for _ in 0..24 {
        let nits = desk.look(WHITE)?.nits();
        if let Some((v, n)) = last
            && v.abs_diff(now) * 20 >= max
            && (nits / n - 1.0).abs() < 0.01
        {
            if now != start {
                desk.turn(Knob::Brightness, start)?;
            }
            return Ok(Turned::Dead);
        }
        last = Some((now, nits));
        if (nits / target.nits - 1.0).abs() < 0.004 {
            return Ok(Turned::Done);
        }
        if nits < target.nits {
            under = Some((now, nits));
        } else {
            over = Some((now, nits));
        }
        let next = match (under, over) {
            // On the line between them.
            (Some((lo, a)), Some((hi, b))) => {
                if hi <= lo + 1 {
                    let nearest = if target.nits - a < b - target.nits { lo } else { hi };
                    if nearest != now {
                        desk.turn(Knob::Brightness, nearest)?;
                    }
                    return Ok(Turned::Done);
                }
                let at = f64::from(lo) + (target.nits - a) / (b - a) * f64::from(hi - lo);
                (at.round() as u16).clamp(lo + 1, hi - 1)
            }
            // As if light went with the number, and at least one step.
            _ => {
                let at = (f64::from(now.max(1)) * target.nits / nits.max(0.1)).round().min(f64::from(max)) as u16;
                if nits < target.nits { at.max(now.saturating_add(1)).min(max) } else { at.min(now.saturating_sub(1)) }
            }
        };
        if next == now {
            return Ok(Turned::AtItsEnd);
        }
        desk.turn(Knob::Brightness, next)?;
        now = next;
    }
    Ok(Turned::Done)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A monitor whose controls answer in a way of its own.
    struct Pretend {
        knobs: Vec<At>,
        /// Light goes as a color's number to this power.
        power: f64,
        /// The nits of white at brightness 0 and at the most.
        range: (f64, f64),
        /// How much of each color it has with the controls at their most.
        tint: Three,
        /// Controls that do nothing (unless the preset is its own).
        held: Vec<Knob>,
        turns: usize,
        /// Does a color by half at once, the rest when a preset is chosen:
        /// what it shows of each meanwhile.
        slow: Option<Three>,
    }

    fn at(knob: Knob, now: u16) -> At {
        At { knob, now, max: 100 }
    }

    fn monitor() -> Pretend {
        Pretend {
            knobs: vec![
                at(Knob::Brightness, 40),
                at(Knob::Red, 100),
                at(Knob::Green, 100),
                at(Knob::Blue, 100),
                At { knob: Knob::Preset, now: 5, max: 12 },
            ],
            power: 1.0,
            range: (40.0, 350.0),
            tint: [0.86, 0.97, 1.0],
            held: vec![],
            turns: 0,
            slow: None,
        }
    }

    impl Desk for Pretend {
        fn look(&mut self, color: crate::Rgb) -> Result<Xyz, Stop> {
            const SRGB: [Three; 3] = [[0.4124, 0.2126, 0.0193], [0.3576, 0.7152, 0.1192], [0.1805, 0.0722, 0.9505]];
            let own = value(&self.knobs, Knob::Preset) == Some(OWN);
            let get = |k: Knob, most: u16| {
                if self.held.contains(&k) && !own { most } else { value(&self.knobs, k).unwrap_or(most) }
            };
            let level = f64::from(get(Knob::Brightness, 40)) / 100.0;
            let nits = self.range.0 + (self.range.1 - self.range.0) * level;
            let mut out = [0.001 * nits; 3];
            for i in 0..3 {
                let shown = self.slow.filter(|_| own).map_or(f64::from(get(COLORS[i], 100)) / 100.0, |s| s[i]);
                let gain = shown.powf(self.power) * self.tint[i];
                let on = (f64::from(color[i]) / 65535.0).powf(2.2);
                for (o, l) in out.iter_mut().zip(SRGB[i]) {
                    *o += nits * gain * on * l;
                }
            }
            Ok(Xyz(out))
        }
        fn knobs(&mut self) -> Result<Vec<At>, Stop> {
            Ok(self.knobs.clone())
        }
        fn turn(&mut self, knob: Knob, value: u16) -> Result<(), Stop> {
            self.turns += 1;
            let k = self.knobs.iter_mut().find(|k| k.knob == knob).ok_or("no such control")?;
            assert!(value <= k.max && value > 0);
            let was = std::mem::replace(&mut k.now, value);
            if let Some(shown) = &mut self.slow {
                if let Some(i) = COLORS.iter().position(|c| *c == knob) {
                    shown[i] *= (f64::from(value) / f64::from(was)).sqrt();
                    // The first turn of one takes it to its own preset.
                    self.knobs.iter_mut().filter(|k| k.knob == Knob::Preset).for_each(|k| k.now = OWN);
                } else if knob == Knob::Preset {
                    *shown = COLORS.map(|c| super::value(&self.knobs, c).map_or(1.0, |v| f64::from(v) / 100.0));
                }
            }
            Ok(())
        }
    }

    #[test]
    fn white_and_brightness_reached_whatever_the_numbers_mean() {
        for power in [0.5, 1.0, 2.2, 3.0] {
            for range in [(40.0, 350.0), (0.5, 500.0), (90.0, 200.0)] {
                let mut m = Pretend { power, range, ..monitor() };
                let o = adjust(&mut m, Target::default()).unwrap();
                assert_eq!((o.color, o.brightness), (Turned::Done, Turned::Done), "{power} {range:?}");
                let off = color::apart(&o.after, color::D65);
                assert!(off < 0.0025, "{power} {range:?}: {off}");
                // Half a step of the brightness is the nearest it can come.
                let step = (range.1 - range.0) / 100.0;
                assert!((o.after.nits() - 120.0).abs() < step * 0.6 + 0.5, "{power} {range:?}: {}", o.after.nits());
                assert!(m.turns < 70, "{} turns", m.turns);
            }
        }
    }

    #[test]
    fn a_monitor_that_does_half_now_and_half_later_stays_right() {
        for power in [1.0, 2.2] {
            let mut m = Pretend { power, slow: Some([1.0; 3]), ..monitor() };
            let o = adjust(&mut m, Target::default()).unwrap();
            assert_eq!(o.color, Turned::Done);
            // The next day: all of what it was set to.
            m.turn(Knob::Preset, OWN).unwrap();
            let next = m.look(WHITE).unwrap();
            let off = color::apart(&next, color::D65);
            assert!(off < 0.0025, "{power}: {off}");
            assert!((next.nits() / o.after.nits() - 1.0).abs() < 0.001);
        }
    }

    #[test]
    fn a_dim_screen_goes_to_its_most() {
        let mut m = Pretend { range: (10.0, 90.0), ..monitor() };
        let o = adjust(&mut m, Target::default()).unwrap();
        assert_eq!(o.brightness, Turned::AtItsEnd);
        assert_eq!(value(&m.knobs, Knob::Brightness), Some(100));
    }

    #[test]
    fn a_preset_that_holds_the_colors_is_left_for_its_own() {
        let mut m = Pretend { held: COLORS.to_vec(), ..monitor() };
        let o = adjust(&mut m, Target::default()).unwrap();
        assert_eq!(o.color, Turned::Done);
        assert_eq!(value(&m.knobs, Knob::Preset), Some(OWN));
    }

    #[test]
    fn controls_that_do_nothing_are_put_back() {
        let mut m = Pretend { held: vec![Knob::Brightness, Knob::Red, Knob::Green, Knob::Blue], ..monitor() };
        m.knobs.retain(|k| k.knob != Knob::Preset);
        let was = m.knobs.clone();
        let o = adjust(&mut m, Target::default()).unwrap();
        assert_eq!((o.color, o.brightness), (Turned::Dead, Turned::Dead));
        assert_eq!(m.knobs, was);
    }

    #[test]
    fn a_screen_with_no_controls_is_only_looked_at() {
        let mut m = Pretend { knobs: vec![], ..monitor() };
        let o = adjust(&mut m, Target::default()).unwrap();
        assert_eq!((o.color, o.brightness), (Turned::Missing, Turned::Missing));
        assert_eq!(m.turns, 0);
    }
}
