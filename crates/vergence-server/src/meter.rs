//! A colorimeter plugged in: a card that offers to check the screens' colors,
//! or to calibrate where none has been; and how long each screen has been on,
//! for colors shift until a screen is warm.
//!
//! The checking is vergence-calibrate's (`drift --told`), run from here so
//! that its answer is the server's own card: pressed for, it is shown under
//! Do Not Disturb too. Calibrating is done from the screen's page in Settings,
//! which the card opens.
//!
//! Nothing is filled with color before a button is pressed: the meter is
//! still in someone's hand.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{ChildStdin, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use smithay::reexports::calloop::channel::{self, Event};
use vergence_protocol::bus::{ErrorCode, ServerMsg};

use crate::Server;
use crate::notify::{Origin, Request};
use crate::wake::InsertMarked;

/// How often a meter is looked for.
const EVERY: Duration = Duration::from_secs(2);
/// Off for less than this, a screen is as warm as it was.
const COOLS: Duration = Duration::from_secs(5 * 60);
/// How long the offer stays: the meter is to be hung first.
const OFFER_MS: i32 = 120_000;
/// And what was found: whoever hung the meter is standing there.
const FOUND_MS: i32 = 30_000;
/// The program that measures, as it names itself on the bus.
const MEASURES: &str = "vergence-calibrate";

#[derive(Default)]
pub struct Meter {
    /// Since when each screen is on, by connector.
    lit: HashMap<String, Instant>,
    /// Since when all of them are off.
    dark: Option<Instant>,
    tell: Option<channel::Sender<Heard>>,
    /// The last card, and what its button does, if it has one.
    card: Option<(u32, Option<Offer>)>,
    /// That card is the offer made at plugging in, not what a check found.
    offered: bool,
    /// A check under way. Its input: closed, it stops.
    checking: Option<ChildStdin>,
}

#[derive(Debug, Clone, PartialEq)]
enum Offer {
    Check,
    /// Calibrate, on this page of Settings.
    Calibrate(String),
}

enum Heard {
    Plugged(bool),
    /// The computer slept: the screens were off, and nothing here saw it.
    Slept,
    Checked(Checked),
}

/// What a check said, a line at a time.
#[derive(Debug, Default, PartialEq)]
struct Checked {
    /// The screen the meter was on.
    screen: Option<String>,
    /// `held`, `moved` or `none`, and the sentence.
    found: Option<(String, String)>,
    failed: Option<String>,
}

impl Checked {
    fn line(&mut self, line: &str) {
        if let Some(screen) = line.strip_prefix("@on ") {
            self.screen = Some(screen.into());
        } else if let Some((how, words)) = line.strip_prefix("@drift ").and_then(|l| l.split_once(' ')) {
            self.found = Some((how.into(), words.into()));
        } else if let Some(why) = line.strip_prefix("@failed ") {
            self.failed = Some(why.into());
        }
    }

    /// The card's title, text, and whether it offers to calibrate. None:
    /// whoever stopped it knows.
    fn card(&self, label: &str) -> Option<(String, String, bool)> {
        if let Some((how, words)) = &self.found {
            let title = match how.as_str() {
                "held" => format!("{label} is as it was calibrated"),
                "moved" => format!("{label} has changed since it was calibrated"),
                _ => format!("{label} is not calibrated"),
            };
            return Some((title, words.clone(), how != "held"));
        }
        let why = self.failed.as_deref().unwrap_or("it ended before it was done");
        if why == "stopped" || why == "Escape was pressed" {
            return None;
        }
        let mut c = why.trim_end_matches('.').chars();
        let why = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
        Some(("The screen was not checked".into(), format!("{why}."), false))
    }
}

impl Meter {
    /// The screens there are now: a new one has just come on.
    fn screens(&mut self, now: Instant, names: Vec<String>) {
        self.lit.retain(|n, _| names.contains(n));
        for n in names {
            self.lit.entry(n).or_insert(now);
        }
    }

    pub fn screens_off(&mut self) {
        self.dark.get_or_insert_with(Instant::now);
    }

    pub fn screens_on(&mut self) {
        if self.dark.take().is_some_and(|d| d.elapsed() >= COOLS) {
            self.cold();
        }
    }

    fn cold(&mut self) {
        self.lit.values_mut().for_each(|t| *t = Instant::now());
    }
}

impl Server {
    /// Starts looking for a meter (any session but the login screen's).
    pub fn meter_start(&mut self) {
        let (tx, rx) = channel::channel::<Heard>();
        let heard = self.loop_handle.insert_marked(rx, |event, _, state| {
            if let Event::Msg(heard) = event {
                state.meter_heard(heard);
            }
        });
        if let Err(e) = heard {
            return tracing::warn!("meter: {e}");
        }
        self.meter.tell = Some(tx.clone());
        let started = std::thread::Builder::new().name("meter".into()).spawn(move || {
            // One that was there when the session began is no news.
            let mut there = !vergence_meter::hid::found().is_empty();
            let mut last = (Instant::now(), SystemTime::now());
            loop {
                std::thread::sleep(EVERY);
                // Asleep, one clock stands still and the other does not.
                let now = (Instant::now(), SystemTime::now());
                let slept = now.1.duration_since(last.1).unwrap_or_default().saturating_sub(now.0 - last.0) >= COOLS;
                last = now;
                if slept && tx.send(Heard::Slept).is_err() {
                    return;
                }
                let found = !vergence_meter::hid::found().is_empty();
                if found != there {
                    there = found;
                    if tx.send(Heard::Plugged(found)).is_err() {
                        return;
                    }
                }
            }
        });
        if let Err(e) = started {
            tracing::warn!("meter: can't start looking: {e}");
        }
    }

    /// Monitors were added or removed.
    pub fn meter_screens(&mut self) {
        let names = self.space.outputs().map(|o| o.name()).collect();
        self.meter.screens(Instant::now(), names);
    }

    /// `ClientMsg::LitFor`.
    pub fn lit_for_asked(&mut self, client: u32, serial: u32, screen: &str) {
        let answer = match self.meter.lit.get(screen) {
            Some(since) => ServerMsg::LitFor { serial, seconds: since.elapsed().as_secs().min(u32::MAX.into()) as u32 },
            None => ServerMsg::Error { serial, code: ErrorCode::Failed, message: "there is no such screen".into() },
        };
        self.bus_send(client, answer);
    }

    fn meter_heard(&mut self, heard: Heard) {
        match heard {
            Heard::Slept => self.meter.cold(),
            Heard::Plugged(false) => {
                tracing::info!("meter: unplugged");
                // What a check found stays to be read.
                if self.meter.offered {
                    self.meter_card_close();
                }
            }
            Heard::Plugged(true) => {
                // Unlocking takes it off the system and brings it back: with
                // the program that does it here, nobody plugged anything in.
                let measuring = self.meter.checking.is_some() || self.bus_has(MEASURES);
                tracing::info!("meter: plugged in{}", if measuring { " (unlocked)" } else { "" });
                if !measuring && !self.session_locked() {
                    self.meter_offer();
                }
            }
            Heard::Checked(checked) => {
                self.meter.checking = None;
                let screen = checked.screen.clone().unwrap_or_default();
                let label = if screen.is_empty() { "The screen".into() } else { self.screen_label(&screen) };
                if let Some((title, body, calibrate)) = checked.card(&label) {
                    let offer = calibrate.then_some(Offer::Calibrate(screen));
                    self.meter_card(title, body, FOUND_MS, offer);
                }
            }
        }
    }

    fn meter_offer(&mut self) {
        let folder = vergence_config::user_path().map(|p| p.with_file_name("color"));
        let calibrated = |id: &str| folder.as_ref().is_some_and(|f| f.join(vergence_color::file_name(id)).exists());
        let any = self.bus_outputs().iter().any(|o| calibrated(&o.id));
        let (mut body, offer) = if any {
            let words = "Hang it flat on a screen first. The check shows colors on it for about 10 seconds.";
            (words.to_string(), Offer::Check)
        } else {
            let words = "It can make this computer's colors true. Settings says how.";
            (words.to_string(), Offer::Calibrate("screens".into()))
        };
        // Which screen it will be on is not known yet: the one on the shortest.
        let on = self.meter.lit.values().map(Instant::elapsed).min();
        if let Some(words) = on.and_then(vergence_color::warming) {
            body += " ";
            body += &words;
        }
        self.meter_card("Colorimeter plugged in".into(), body, OFFER_MS, Some(offer));
        self.meter.offered = true;
    }

    fn meter_card(&mut self, summary: String, body: String, timeout_ms: i32, offer: Option<Offer>) {
        self.meter_card_close();
        let actions = match &offer {
            Some(Offer::Check) => vec![("check".into(), "Check".into())],
            Some(Offer::Calibrate(_)) => vec![("calibrate".into(), "Calibrate\u{2026}".into())],
            None => Vec::new(),
        };
        let req = Request { app: "Color".into(), replaces: 0, summary, body, urgency: 1, timeout_ms, actions };
        let id = self.notify(Origin::Server, req);
        self.meter.card = Some((id, offer));
        self.meter.offered = false;
    }

    fn meter_card_close(&mut self) {
        if let Some((id, _)) = self.meter.card.take() {
            self.notify_close(Origin::Server, id);
        }
    }

    /// A press on one of the server's own cards. Whether it was this one's.
    pub fn meter_note_action(&mut self, id: u32) -> bool {
        let Some((_, offer)) = self.meter.card.take_if(|(card, _)| *card == id) else { return false };
        match offer {
            None => {}
            Some(Offer::Check) => self.meter_check(),
            Some(Offer::Calibrate(page)) => {
                if let Err(e) = crate::spawn(Command::new("vergence-settings").args(["--page", &page])) {
                    tracing::warn!("meter: can't open the settings app: {e}");
                }
            }
        }
        true
    }

    fn meter_check(&mut self) {
        let Some(tell) = self.meter.tell.clone().filter(|_| self.meter.checking.is_none()) else { return };
        let mut cmd = Command::new(MEASURES);
        cmd.args(["drift", "--told"]).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = match crate::spawn_told(&mut cmd) {
            Ok(child) => child,
            Err(e) => {
                let failed = Some(format!("{MEASURES} could not be started: {e}"));
                return self.meter_heard(Heard::Checked(Checked { failed, ..Default::default() }));
            }
        };
        self.meter.checking = child.stdin.take();
        let output = child.stdout.take();
        std::thread::spawn(move || {
            let mut checked = Checked::default();
            for line in output.into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
                checked.line(&line);
            }
            let _ = child.wait();
            let _ = tell.send(Heard::Checked(checked));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(lines: &[&str]) -> Checked {
        let mut c = Checked::default();
        lines.iter().for_each(|l| c.line(l));
        c
    }

    #[test]
    fn what_a_check_says_is_a_card() {
        let c = said(&["words for people", "@finding", "@on DP-1", "@drift held Its colors have held.", "@done"]);
        assert_eq!(c.screen.as_deref(), Some("DP-1"));
        let (title, body, calibrate) = c.card("XG27").unwrap();
        assert_eq!((title.as_str(), body.as_str()), ("XG27 is as it was calibrated", "Its colors have held."));
        assert!(!calibrate);
        assert!(said(&["@on DP-1", "@drift moved So far."]).card("A").unwrap().2);
        assert!(said(&["@on DP-1", "@drift none Not yet."]).card("A").unwrap().0.contains("not calibrated"));
        let (_, body, calibrate) = said(&["@failed the meter is on no screen"]).card("A").unwrap();
        assert_eq!((body.as_str(), calibrate), ("The meter is on no screen.", false));
        assert!(said(&["@on DP-1"]).card("A").is_some(), "it died");
    }

    #[test]
    fn stopped_by_a_person_it_says_nothing() {
        assert_eq!(said(&["@finding", "@failed Escape was pressed"]).card("A"), None);
        assert_eq!(said(&["@failed stopped"]).card("A"), None);
    }

    #[test]
    fn a_screen_is_warm_until_it_was_off_a_while() {
        let ago = |m: u64| Instant::now().checked_sub(Duration::from_secs(m * 60));
        // A machine just started has no such time to count from.
        let (Some(hour), Some(ten)) = (ago(60), ago(10)) else { return };
        let mut m = Meter::default();
        m.screens(hour, vec!["DP-1".into(), "DP-2".into()]);
        m.screens(Instant::now(), vec!["DP-1".into(), "DP-3".into()]);
        assert!(m.lit["DP-1"] == hour && m.lit["DP-3"] > ten && m.lit.len() == 2);
        m.screens_off();
        m.screens_on();
        assert_eq!(m.lit["DP-1"], hour, "a moment");
        m.dark = Some(ten);
        m.screens_off();
        m.screens_on();
        assert!(m.lit["DP-1"] > ten, "ten minutes, whoever says off again");
    }
}
