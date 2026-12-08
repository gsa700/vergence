// The battery running out (desktop.toml [energy.battery], beside energy.rs):
//
//   [energy.battery]
//   critical = "shut-down"    what is done when the battery is almost empty:
//                             "shut-down" (the default), "sleep" or "nothing"
//
// A laptop left awake ran its battery to nothing and lost power as it stood:
// nothing warned and nothing acted. Now, while it runs on its battery:
//
//   at LOW %        a card: the battery is low
//   at VERY_LOW %   a card that stays: plug in now
//   at CRITICAL %   a card that counts COUNTDOWN down, with Cancel; then the
//                   machine is shut down (asleep it would still draw, and lose
//                   power an hour or two later with everything open)
//
// The same wherever the machine is and whoever is at it: at the login screen
// and the lock screen (where no card is drawn: the count runs unseen),
// viewed remotely (the viewer sees the cards and may cancel), and with other
// people logged in (vdm shuts down all the same once it has seen for itself
// that the battery is that low; vergence-dm's power.rs). Do not disturb does
// not hold these back: they are the server's own. Plugging in ends it: the
// cards go and the count stops. Cancel holds the action off until the machine
// has been plugged in and has run down again; the cards still come.
//
// Shutting down asks the apps to close first (exit.rs), and does not wait for
// one that asks about work not saved: after exit.rs's grace the session ends
// and the machine goes down, since the battery will not wait either.
//
// The charge is read with the mains on energy.rs's thread (every 30 s, never
// on the server's frame) and looked at from its tick, so only in the session
// on the real monitors. A machine with no battery never leaves `Fine`.
// Only while awake: a laptop asleep runs down unseen.

use std::time::{Duration, Instant};

use crate::notify::{Origin, Request};
use crate::state::Server;

pub const LOW: u8 = 10;
pub const VERY_LOW: u8 = 7;
/// Not lower: under a heavy load the count itself took 2 % of a worn battery,
/// and a machine that loses power while counting has gained nothing.
pub const CRITICAL: u8 = 5;
/// How long the last card counts before the machine is shut down.
pub const COUNTDOWN: Duration = Duration::from_secs(60);
/// The charge as energy.rs's thread stores it when there is no battery.
pub const NO_BATTERY: u8 = u8::MAX;

/// How low the battery is, while the machine runs on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    #[default]
    Fine,
    Low,
    VeryLow,
    Critical,
}

/// What is done at `Stage::Critical`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    ShutDown,
    Sleep,
    Nothing,
}

impl Action {
    /// `[energy.battery] critical`; anything else is the default.
    pub fn from_word(w: &str) -> Action {
        match w.trim() {
            "sleep" => Action::Sleep,
            "nothing" => Action::Nothing,
            _ => Action::ShutDown,
        }
    }
}

/// `[energy.battery] critical` in desktop.toml's text.
pub fn parse(text: &str) -> Action {
    text.parse::<toml::Table>()
        .ok()
        .and_then(|t| {
            Some(Action::from_word(t.get("energy")?.as_table()?.get("battery")?.as_table()?.get("critical")?.as_str()?))
        })
        .unwrap_or_default()
}

/// The stage for a charge: only on the battery, and only where there is one.
pub fn stage(on_battery: bool, percent: u8) -> Stage {
    match percent {
        _ if !on_battery || percent == NO_BATTERY => Stage::Fine,
        p if p <= CRITICAL => Stage::Critical,
        p if p <= VERY_LOW => Stage::VeryLow,
        p if p <= LOW => Stage::Low,
        _ => Stage::Fine,
    }
}

/// The last card's words while it counts: whole tens of seconds, then each of the last five.
pub fn counting_words(action: Action, left: Duration) -> String {
    let s = left.as_secs().max(1);
    let unit = if s == 1 { "second" } else { "seconds" };
    match action {
        Action::Sleep => format!("Going to sleep in {s} {unit}. Plug in to stay awake."),
        _ => format!("Shutting down in {s} {unit}. Plug in to keep going."),
    }
}

/// Whether the counting card is written again at this many seconds left.
pub fn counts_at(secs: u64) -> bool {
    secs <= 5 || secs.is_multiple_of(10)
}

#[derive(Default)]
pub struct LowBattery {
    /// The lowest stage a card has been shown for since the machine was last plugged in.
    pub shown: Stage,
    /// The card now showing, if any.
    pub note: Option<u32>,
    /// When the action is carried out, while the last card counts, and the
    /// seconds the card last said.
    pub until: Option<Instant>,
    pub said: u64,
    /// Cancel was pressed: no action until plugged in and run down again.
    pub canceled: bool,
    /// The session is ending to shut the machine down for the battery (exit.rs, main.rs).
    pub shutting_down: bool,
    /// A charge to take the machine for on its battery at (`vctl battery`, for
    /// tests: no battery need be run down to see the cards).
    pub pretend: Option<u8>,
}

impl Server {
    /// From energy.rs's tick: the charge as last read.
    pub fn low_battery_tick(&mut self, on_battery: bool, percent: u8) {
        let (on_battery, percent) = match self.low_battery.pretend {
            Some(p) => (true, p),
            None => (on_battery, percent),
        };
        let now = stage(on_battery, percent);
        if now == Stage::Fine {
            // A charge wavering about a mark is not plugged in: the cards are
            // not shown over again until it is, or has charged well clear.
            if on_battery && percent < LOW + 3 {
                return;
            }
            if self.low_battery.shown != Stage::Fine {
                tracing::info!("battery: no longer low (plugged in, or charged)");
                if let Some(id) = self.low_battery.note.take() {
                    self.notify_close(Origin::Server, id);
                }
                let (shutting_down, pretend) = (self.low_battery.shutting_down, self.low_battery.pretend);
                self.low_battery = LowBattery { shutting_down, pretend, ..Default::default() };
            }
            return;
        }
        if now > self.low_battery.shown {
            self.low_battery.shown = now;
            let action = parse(&crate::wallpaper::desktop_text());
            tracing::info!("battery: {percent} % on battery: {now:?}");
            let (summary, body, urgency) = match now {
                Stage::Low => ("Battery low", format!("{percent}% left. Plug in soon."), 1),
                Stage::VeryLow => ("Battery very low", format!("{percent}% left. Plug in now."), 2),
                _ if action == Action::Nothing || self.low_battery.canceled => {
                    ("Battery almost empty", format!("{percent}% left. The computer will lose power soon."), 2)
                }
                _ => {
                    self.low_battery.until = Some(Instant::now() + COUNTDOWN);
                    self.low_battery.said = COUNTDOWN.as_secs();
                    ("Battery almost empty", counting_words(action, COUNTDOWN), 2)
                }
            };
            self.low_battery_card(summary, body, urgency);
        }
        let Some(until) = self.low_battery.until else { return };
        let action = parse(&crate::wallpaper::desktop_text());
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.low_battery.until = None;
            if let Some(id) = self.low_battery.note.take() {
                self.notify_close(Origin::Server, id);
            }
            return self.low_battery_act(action);
        }
        // The card says how long is left; put back if it was clicked away.
        let secs = left.as_secs() + 1;
        if secs != self.low_battery.said && counts_at(secs) {
            self.low_battery.said = secs;
            self.low_battery_card("Battery almost empty", counting_words(action, Duration::from_secs(secs)), 2);
        }
    }

    /// One card at a time: each takes the place of the one before.
    fn low_battery_card(&mut self, summary: &str, body: String, urgency: u8) {
        let counting = self.low_battery.until.is_some();
        let req = Request {
            app: String::new(),
            replaces: self.low_battery.note.unwrap_or(0),
            summary: summary.into(),
            body,
            urgency,
            // A low battery's card goes by itself; the others stay.
            timeout_ms: if urgency >= 2 { 0 } else { -1 },
            actions: if counting { vec![("cancel".into(), "Cancel".into())] } else { Vec::new() },
        };
        self.low_battery.note = Some(self.notify(Origin::Server, req));
    }

    /// A button on one of the server's cards (network.rs's server_note_action
    /// passes on what is not its own). True when the card was the battery's.
    pub fn low_battery_note_action(&mut self, id: u32, key: &str) -> bool {
        if self.low_battery.note != Some(id) {
            return false;
        }
        self.low_battery.note = None;
        if key == "cancel" && self.low_battery.until.take().is_some() {
            tracing::info!("battery: canceled at the card; nothing is done until it has been plugged in");
            self.low_battery.canceled = true;
        }
        true
    }

    fn low_battery_act(&mut self, action: Action) {
        match action {
            Action::Nothing => {}
            Action::Sleep => {
                tracing::info!("battery: almost empty; sleep");
                let c = self.energy.config.clone();
                self.energy_sleep(&c, false);
            }
            Action::ShutDown => {
                tracing::info!("battery: almost empty; shutting down, the apps asked to close first");
                self.low_battery.shutting_down = true;
                self.session_dialog.after_exit = None;
                self.begin_exit();
            }
        }
    }
}

/// After the session's loop has ended for the battery (main.rs): vdm shuts the
/// machine down; where it will not, sleep is better than standing awake.
pub fn shut_down() {
    match vergence_dm::power::ask_battery_shut_down() {
        Ok(()) => tracing::info!("battery: vdm shuts the machine down"),
        Err(e) => {
            tracing::warn!("battery: vdm did not shut down ({e}); sleep");
            if let Err(e) = vergence_dm::power::ask(vergence_dm::power::Power::Sleep) {
                tracing::warn!("battery: nor sleep: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stages() {
        assert_eq!(stage(true, 100), Stage::Fine);
        assert_eq!(stage(true, 11), Stage::Fine);
        assert_eq!(stage(true, 10), Stage::Low);
        assert_eq!(stage(true, 8), Stage::Low);
        assert_eq!(stage(true, 7), Stage::VeryLow);
        assert_eq!(stage(true, 6), Stage::VeryLow);
        assert_eq!(stage(true, 5), Stage::Critical);
        assert_eq!(stage(true, 0), Stage::Critical);
        // Plugged in, however low; and a machine with no battery.
        assert_eq!(stage(false, 2), Stage::Fine);
        assert_eq!(stage(true, NO_BATTERY), Stage::Fine);
        assert!(Stage::Critical > Stage::VeryLow && Stage::VeryLow > Stage::Low && Stage::Low > Stage::Fine);
    }

    #[test]
    fn the_setting() {
        assert_eq!(parse(""), Action::ShutDown);
        assert_eq!(parse("[energy.battery]\nsleep = 20\n"), Action::ShutDown);
        assert_eq!(parse("[energy.battery]\ncritical = \"sleep\"\n"), Action::Sleep);
        assert_eq!(parse("[energy.battery]\ncritical = \" nothing \"\n"), Action::Nothing);
        assert_eq!(parse("[energy.battery]\ncritical = \"hibernate\"\n"), Action::ShutDown);
        // Not the table for it.
        assert_eq!(parse("[energy]\ncritical = \"nothing\"\n"), Action::ShutDown);
    }

    #[test]
    fn the_count() {
        assert_eq!(counting_words(Action::ShutDown, COUNTDOWN), "Shutting down in 60 seconds. Plug in to keep going.");
        assert_eq!(
            counting_words(Action::Sleep, Duration::from_secs(1)),
            "Going to sleep in 1 second. Plug in to stay awake."
        );
        let said: Vec<u64> = (1..=60).rev().filter(|s| counts_at(*s)).collect();
        assert_eq!(said, vec![60, 50, 40, 30, 20, 10, 5, 4, 3, 2, 1]);
    }
}
