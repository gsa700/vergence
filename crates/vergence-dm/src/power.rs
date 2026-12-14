//! Sleep, Restart and Shut Down (VDM step 6), carried out by vdm as root for
//! the login screen and for the people with a session at the machine. The
//! request is one line on the power socket ("sleep", "restart",
//! "shut-down"); the answer is one line, "ok" or "`no: <why>`".
//!
//! "shut-down-battery" ([`BATTERY_SHUT_DOWN`]) is the server's when the battery is almost empty.
//! Two more lines are the server's, about a laptop's lid (wakers.rs): [`LID_SLEEP`], a
//! sleep asked for because the machine is awake with its lid shut (vdm first takes the waking
//! from whatever woke it), and [`LID_OPEN`], the lid opened (vdm gives it back).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Power {
    Sleep,
    Restart,
    ShutDown,
}

impl Power {
    pub fn word(self) -> &'static str {
        match self {
            Power::Sleep => "sleep",
            Power::Restart => "restart",
            Power::ShutDown => "shut-down",
        }
    }

    pub fn from_word(w: &str) -> Option<Power> {
        match w {
            "sleep" => Some(Power::Sleep),
            "restart" => Some(Power::Restart),
            "shut-down" => Some(Power::ShutDown),
            _ => None,
        }
    }

    /// The system's own command for it: systemd's where it runs (Fedora);
    /// elogind's sleep where it keeps the seats without systemd (Gentoo:
    /// its sleep hooks lock the sessions first), with the init system's
    /// reboot and poweroff; Void's zzz, reboot and poweroff; FreeBSD's zzz
    /// and shutdown.
    pub fn command(self) -> (&'static str, &'static [&'static str]) {
        let systemd = std::path::Path::new("/run/systemd/system").is_dir();
        let elogind = !systemd && cfg!(target_os = "linux") && logind_runs();
        match (self, systemd, cfg!(target_os = "linux")) {
            (Power::Sleep, true, _) => ("systemctl", &["suspend"]),
            (Power::Restart, true, _) => ("systemctl", &["reboot"]),
            (Power::ShutDown, true, _) => ("systemctl", &["poweroff"]),
            (Power::Sleep, false, _) if elogind => ("loginctl", &["suspend"]),
            (Power::Sleep, false, _) => ("zzz", &[]),
            (Power::Restart, false, true) => ("reboot", &[]),
            (Power::ShutDown, false, true) => ("poweroff", &[]),
            (Power::Restart, false, false) => ("shutdown", &["-r", "now"]),
            (Power::ShutDown, false, false) => ("shutdown", &["-p", "now"]),
        }
    }
}

/// Whether a logind keeps the seats: systemd's, or elogind without systemd
/// (both keep their seats under /run/systemd/seats).
pub fn logind_runs() -> bool {
    std::path::Path::new("/run/systemd/seats").is_dir()
}

/// Shut down because the battery is almost empty (vergence-server's low_battery.rs). Unlike
/// "shut-down" it is carried out with other people logged in, since the machine is about to
/// lose power under all of them; vdm takes nobody's word for that and reads the battery itself
/// ([`battery_almost_empty`]).
pub const BATTERY_SHUT_DOWN: &str = "shut-down-battery";
/// At or under this charge, on the battery, vdm agrees. A little over the server's own mark:
/// the two read the battery at different moments.
pub const BATTERY_ALMOST_EMPTY: u8 = 7;

/// Whether a machine with this power is about to run out: on its battery, and low.
pub fn battery_almost_empty(p: &vergence_power::Power) -> bool {
    p.on_battery() && p.batteries.first().and_then(|b| b.percent).is_some_and(|c| c <= BATTERY_ALMOST_EMPTY)
}

/// Ask for the battery's shut down. A vdm from before it knew the line is asked for a plain one.
pub fn ask_battery_shut_down() -> Result<(), String> {
    match say(BATTERY_SHUT_DOWN) {
        Err(e) if e == "not understood" => ask(Power::ShutDown),
        answer => answer,
    }
}

/// Sleep, for a machine awake with its lid shut.
pub const LID_SLEEP: &str = "sleep-lid";
/// The lid opened.
pub const LID_OPEN: &str = "lid-open";

/// Ask the running vdm (from the login screen or a session); its answer.
pub fn ask(p: Power) -> Result<(), String> {
    say(p.word())
}

/// Ask for sleep because the lid is shut. A vdm from before it knew the line (still running
/// after an update) is asked for plain sleep.
pub fn ask_lid_sleep() -> Result<(), String> {
    match say(LID_SLEEP) {
        Err(e) if e == "not understood" => ask(Power::Sleep),
        answer => answer,
    }
}

/// Tell vdm the lid opened.
pub fn tell_lid_open() -> Result<(), String> {
    say(LID_OPEN)
}

fn say(word: &str) -> Result<(), String> {
    let mut s = UnixStream::connect(crate::paths::POWER_SOCKET).map_err(|e| format!("vdm is not running ({e})"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    s.write_all(format!("{word}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).map_err(|e| e.to_string())?;
    match line.trim() {
        "ok" => Ok(()),
        other => Err(other.strip_prefix("no: ").unwrap_or(other).to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_go_both_ways() {
        for p in [Power::Sleep, Power::Restart, Power::ShutDown] {
            assert_eq!(Power::from_word(p.word()), Some(p));
        }
        assert_eq!(Power::from_word("halt"), None);
        // The lid's lines are not powers of their own: vdm reads them first.
        assert_eq!(Power::from_word(LID_SLEEP), None);
        assert_eq!(Power::from_word(LID_OPEN), None);
        assert_eq!(Power::from_word(BATTERY_SHUT_DOWN), None);
    }

    #[test]
    fn only_a_battery_almost_empty_and_in_use() {
        use vergence_power::{Battery, Power as P, State};
        let p = |mains: bool, percent: u8| P {
            on_mains: Some(mains),
            batteries: vec![Battery { percent: Some(percent), state: State::Discharging, ..Default::default() }],
        };
        assert!(battery_almost_empty(&p(false, 3)));
        assert!(battery_almost_empty(&p(false, 7)));
        assert!(!battery_almost_empty(&p(false, 8)));
        assert!(!battery_almost_empty(&p(true, 2)), "plugged in");
        assert!(!battery_almost_empty(&P { on_mains: Some(false), batteries: vec![] }), "no battery to read");
        assert!(!battery_almost_empty(&P::default()));
    }
}
