//! A monitor's own color controls (color milestone 1): its brightness, how
//! much of red, green and blue it shows, and which of its color presets is
//! chosen, over DDC/CI, for a program calibrating it.
//!
//! Only root reaches a monitor's I²C line, so vdm does it, as it does the
//! brightness: two more lines on its power socket, for someone with a session
//! at the machine. "monitor-get <connector>" is answered
//! "ok brightness=40/100 red=100/100 ...", what the monitor has of [`Knob`]
//! in its own numbers; "monitor-set <connector> <knob> <value>" sets one and
//! nothing else of the monitor's. The asker names a screen, never a path.

use std::path::Path;
use std::time::Duration;

use crate::brightness::{ask_vdm, externals_in, valid_connector};
use crate::ddc;

/// What may be read and set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Knob {
    Brightness,
    Red,
    Green,
    Blue,
    /// Which color preset: a number from MCCS's list, not an amount.
    Preset,
}

impl Knob {
    pub const ALL: [Knob; 5] = [Knob::Brightness, Knob::Red, Knob::Green, Knob::Blue, Knob::Preset];

    pub fn word(self) -> &'static str {
        match self {
            Knob::Brightness => "brightness",
            Knob::Red => "red",
            Knob::Green => "green",
            Knob::Blue => "blue",
            Knob::Preset => "preset",
        }
    }

    pub fn from_word(word: &str) -> Option<Knob> {
        Knob::ALL.into_iter().find(|k| k.word() == word)
    }

    /// Its VCP code, as MCCS numbers it.
    fn code(self) -> u8 {
        match self {
            Knob::Brightness => ddc::LUMINANCE,
            Knob::Red => 0x16,
            Knob::Green => 0x18,
            Knob::Blue => 0x1A,
            Knob::Preset => 0x14,
        }
    }
}

/// A knob as a monitor has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub knob: Knob,
    pub now: u16,
    /// The most it goes to.
    pub max: u16,
}

/// vdm's half: whether a line is one of these, and its answer. Slow (each
/// knob's reading takes a monitor a twentieth of a second or more).
pub fn is_ours(line: &str) -> bool {
    matches!(line.split_whitespace().next(), Some("monitor-get" | "monitor-set"))
}

pub fn answer(line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    let done = match words[..] {
        ["monitor-get", connector] => bus(connector).and_then(|b| {
            let mut last = String::new();
            let has: Vec<At> = Knob::ALL
                .into_iter()
                .filter_map(|knob| match ddc::get(&b, knob.code()) {
                    Ok((now, max)) => Some(At { knob, now, max }),
                    Err(why) => {
                        last = why;
                        None
                    }
                })
                .collect();
            if has.is_empty() { Err(last) } else { Ok(written(&has)) }
        }),
        ["monitor-set", connector, knob, value] => bus(connector).and_then(|b| {
            let knob = Knob::from_word(knob).ok_or("not something to set")?;
            let value: u16 = value.parse().map_err(|_| "not a number")?;
            let (_, max) = ddc::get(&b, knob.code())?;
            if knob != Knob::Preset && value > max {
                return Err(format!("more than the monitor's {max}"));
            }
            ddc::set(&b, knob.code(), value).map(|()| String::new())
        }),
        _ => Err("not understood".into()),
    };
    match done {
        Ok(rest) => format!("ok {rest}").trim_end().to_string(),
        Err(why) => format!("no: {why}"),
    }
}

fn bus(connector: &str) -> Result<std::path::PathBuf, String> {
    if !valid_connector(connector) {
        return Err("not a screen".into());
    }
    externals_in(Path::new("/"))
        .into_iter()
        .find(|(c, _)| c == connector)
        .map(|(_, bus)| bus)
        .ok_or_else(|| "that screen has no controls of its own".into())
}

fn written(has: &[At]) -> String {
    has.iter().map(|a| format!("{}={}/{}", a.knob.word(), a.now, a.max)).collect::<Vec<_>>().join(" ")
}

fn read(answer: &str) -> Vec<At> {
    answer
        .split_whitespace()
        .filter_map(|w| {
            let (knob, at) = w.split_once('=')?;
            let (now, max) = at.split_once('/')?;
            Some(At { knob: Knob::from_word(knob)?, now: now.parse().ok()?, max: max.parse().ok()? })
        })
        .collect()
}

/// Ask vdm what a monitor's knobs are at: those it has.
pub fn ask(connector: &str) -> Result<Vec<At>, String> {
    ask_vdm(&format!("monitor-get {connector}"), Duration::from_secs(10)).map(|a| read(&a))
}

/// Ask vdm to set one.
pub fn ask_set(connector: &str, knob: Knob, value: u16) -> Result<(), String> {
    ask_vdm(&format!("monitor-set {connector} {} {value}", knob.word()), Duration::from_secs(5)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_monitor_has_there_and_back() {
        let has = vec![
            At { knob: Knob::Brightness, now: 40, max: 100 },
            At { knob: Knob::Blue, now: 97, max: 100 },
            At { knob: Knob::Preset, now: 11, max: 12 },
        ];
        assert_eq!(written(&has), "brightness=40/100 blue=97/100 preset=11/12");
        assert_eq!(read(&written(&has)), has);
        assert_eq!(read("volume=3/9 red=x/2 green=1"), vec![], "words of a later vdm are passed over");
    }

    #[test]
    fn only_these_lines_and_only_these_knobs() {
        assert!(is_ours("monitor-get DP-1\n") && is_ours("monitor-set DP-1 red 90"));
        assert!(!is_ours("brightness DP-1 40") && !is_ours(""));
        assert_eq!(answer("monitor-get"), "no: not understood");
        assert_eq!(answer("monitor-get ../../etc"), "no: not a screen");
        assert_eq!(answer("monitor-set no-such-1 red 90"), "no: that screen has no controls of its own");
        // Each knob has a code of its own.
        let mut codes: Vec<u8> = Knob::ALL.iter().map(|k| k.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), Knob::ALL.len());
    }
}
