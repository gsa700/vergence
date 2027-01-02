// Wi-Fi follows the cable (settings milestone 1, step 4):
// wpa_supplicant is enabled everywhere, but
// Wi-Fi is on only while no wired link is up. ~/.config/vergence/desktop.toml:
//
//     [network]
//     wifi = "auto"   # or "on", "off"; auto: on only while no cable is connected
//
// A thread looks every two seconds at the wired links (vergence-net's
// interfaces: an Ethernet port, or a phone's USB tethering, that is up and
// has a carrier; virtual ones such as bridges and tunnels left out) and,
// once that has held for a few seconds, tells each Wi-Fi interface's
// wpa_supplicant DISCONNECT (it neither joins nor scans) or RECONNECT. It
// does so only when what is wanted changes, or wpa_supplicant comes back,
// so nothing is fought over between changes. All of it on the thread:
// wpa_supplicant's socket can be slow, and the server never waits on it.
//
// Bluetooth (vergence-dm's bluetooth.rs) is only on or off:
//
//     [network]
//     bluetooth = "off"   # or "on"; left out: the radio is left as the system has it
//
// The same thread compares the radio with the setting and asks vdm (root) to
// turn it when they differ: at once when the setting changes, and otherwise
// no more often than BLUETOOTH_AGAIN, so a vdm that refuses or a radio held
// off by the machine's own switch is not asked every two seconds.
//
// The first time Wi-Fi comes on for want of a cable while wpa_supplicant
// knows no network, a notification says so and opens the settings app's
// Wi-Fi page; never again (~/.local/state/vergence/network.toml, 0600).
//
// A Wi-Fi adapter plugged in while Wi-Fi is off (a cable is connected, or it
// is set so) would seem to do nothing: a notification says why, once for each
// adapter in a session. It changes nothing; it opens the Wi-Fi page.

use crate::wake::InsertMarked;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::channel::{Event, Sender, channel};
use vergence_net::{ifaces, wpa};

use crate::state::Server;

/// How often the links are looked at.
const EVERY: Duration = Duration::from_secs(2);
/// How long a cable's coming or going must hold before Wi-Fi follows it
/// (a cable being pushed in flaps).
const HOLD: Duration = Duration::from_secs(4);

/// What the setting says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiSetting {
    Off,
    On,
    Auto,
}

impl WifiSetting {
    pub fn from_word(w: &str) -> WifiSetting {
        match w.trim().to_ascii_lowercase().as_str() {
            "off" => WifiSetting::Off,
            "on" => WifiSetting::On,
            _ => WifiSetting::Auto,
        }
    }

    /// Whether Wi-Fi is wanted, with a cable connected or not.
    pub fn wants(self, cable: bool) -> bool {
        match self {
            WifiSetting::Off => false,
            WifiSetting::On => true,
            WifiSetting::Auto => !cable,
        }
    }
}

/// desktop.toml `[network] country`: the radio rules wpa_supplicant follows
/// (6 GHz needs one); none: the system's.
fn country() -> Option<String> {
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    let table = text.parse::<toml::Table>().unwrap_or_default();
    table
        .get("network")
        .and_then(|n| n.get("country"))
        .and_then(|v| v.as_str())
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| wpa::country_ok(c))
}

/// desktop.toml `[network] wifi-power-save` (default on, the driver's own).
fn power_save() -> bool {
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    let table = text.parse::<toml::Table>().unwrap_or_default();
    table.get("network").and_then(|n| n.get("wifi-power-save")).and_then(|v| v.as_bool()).unwrap_or(true)
}

/// Set the card's power saving, quietly where wpa_supplicant cannot (FreeBSD).
fn apply_power_save(c: &wpa::Client, name: &str, on: bool) {
    match c.set_power_save(on) {
        Ok(()) => tracing::info!("network: {name}: power saving {}", if on { "on" } else { "off" }),
        Err(e) => tracing::debug!("network: {name}: power saving not set here: {e}"),
    }
}

fn setting() -> WifiSetting {
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    let table = text.parse::<toml::Table>().unwrap_or_default();
    table
        .get("network")
        .and_then(|n| n.get("wifi"))
        .and_then(|v| v.as_str())
        .map_or(WifiSetting::Auto, WifiSetting::from_word)
}

/// How long before vdm is asked again for a radio that did not follow the setting.
const BLUETOOTH_AGAIN: Duration = Duration::from_secs(60);

/// `[network] bluetooth` in desktop.toml's text: Some(on) only for "on" and "off".
pub fn bluetooth_setting(text: &str) -> Option<bool> {
    let table = text.parse::<toml::Table>().ok()?;
    match table.get("network")?.get("bluetooth")?.as_str()?.trim().to_ascii_lowercase().as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// Whether vdm is asked now: the radio is not as the setting wants, it is not
/// held off by the machine's own switch, and this want was not asked for
/// within BLUETOOTH_AGAIN.
pub fn bluetooth_due(
    want: Option<bool>,
    radio: Option<vergence_dm::bluetooth::Radio>,
    asked: Option<(bool, Duration)>,
) -> bool {
    let (Some(want), Some(radio)) = (want, radio) else { return false };
    if radio.on() == want || (want && radio.held_off) {
        return false;
    }
    !asked.is_some_and(|(w, ago)| w == want && ago < BLUETOOTH_AGAIN)
}

/// One look at Bluetooth, from the watch's loop.
fn follow_bluetooth(asked: &mut Option<(bool, Instant)>) {
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    let want = bluetooth_setting(&text);
    let radio = vergence_dm::bluetooth::state();
    if !bluetooth_due(want, radio, asked.map(|(w, at)| (w, at.elapsed()))) {
        return;
    }
    let Some(on) = want else { return };
    *asked = Some((on, Instant::now()));
    match vergence_dm::bluetooth::ask(on) {
        Ok(()) => tracing::info!("network: Bluetooth turned {}", if on { "on" } else { "off" }),
        Err(e) => tracing::warn!("network: Bluetooth not turned {}: {e}", if on { "on" } else { "off" }),
    }
}

fn state_path() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(state.join("vergence/network.toml"))
}

fn note_shown() -> bool {
    state_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| t.parse::<toml::Table>().ok())
        .and_then(|t| t.get("no-cable-note-shown")?.as_bool())
        .unwrap_or(false)
}

fn mark_note_shown() {
    use std::{
        io::Write,
        os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    };
    let Some(path) = state_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    }
    let beside = path.with_extension("toml.new");
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&beside)
        .and_then(|mut f| f.write_all(b"no-cable-note-shown = true\n"))
        .and_then(|_| std::fs::rename(&beside, &path));
    if let Err(e) = written {
        tracing::warn!("network: can't keep that the note was shown: {e}");
    }
}

/// How long Wi-Fi may be on without joining anything before it says what is in range.
const UNJOINED: Duration = Duration::from_secs(20);

/// A card that comes this soon after the start was there all along: some take
/// a while to get ready.
const SETTLING: Duration = Duration::from_secs(30);

/// The Wi-Fi cards seen in this session, to know one that is plugged in.
#[derive(Default)]
pub struct Cards {
    known: Vec<String>,
    /// Here since, but not for HOLD yet: a new card can change its name at once.
    fresh: Vec<(String, Duration)>,
}

impl Cards {
    /// The cards there `at` this long after the start: whether one of them was
    /// plugged in. Each is said once, so that one that comes back after a
    /// sleep is not news.
    pub fn plugged_in(&mut self, names: &[String], at: Duration) -> bool {
        self.fresh.retain(|(n, _)| names.contains(n));
        for n in names {
            if self.known.contains(n) || self.fresh.iter().any(|(f, _)| f == n) {
                continue;
            }
            if at < SETTLING {
                self.known.push(n.clone());
            } else {
                self.fresh.push((n.clone(), at));
            }
        }
        let (stayed, fresh) = std::mem::take(&mut self.fresh).into_iter().partition(|(_, since)| at - *since >= HOLD);
        self.fresh = fresh;
        let stayed: Vec<(String, Duration)> = stayed;
        self.known.extend(stayed.iter().map(|(n, _)| n.clone()));
        !stayed.is_empty()
    }
}

/// Why an adapter just plugged in does nothing; None where Wi-Fi is on.
pub fn idle_words(set: WifiSetting, cable: bool) -> Option<&'static str> {
    match set {
        _ if set.wants(cable) => None,
        WifiSetting::Auto => Some("Wi-Fi is off while a network cable is connected."),
        _ => Some("Wi-Fi is turned off in Settings."),
    }
}

/// What the thread tells the server.
enum Said {
    /// An adapter was plugged in and Wi-Fi is off: why.
    Adapter(&'static str),
    /// Wi-Fi came on for want of a cable and knows no network: say so, once.
    NoCable,
    /// Wi-Fi is on, has joined nothing, and these are in range ("Networks
    /// Available"; settings milestone 1): the words to say.
    Available(String),
}

/// The note's words for the networks in range: the known ones joined only
/// when chosen first (a phone's hotspot), then how many others.
pub fn available_words(manual_in_range: &[String], others: usize) -> String {
    let mut parts: Vec<String> = manual_in_range.to_vec();
    if others > 0 {
        let other = if parts.is_empty() { "" } else { " other" };
        parts.push(if others == 1 { format!("one{other} network") } else { format!("{others}{other} networks") });
    }
    let one = parts.len() == 1 && (others <= 1 || !manual_in_range.is_empty());
    let list = match parts.as_slice() {
        [] => return String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    let mut text = format!("{list} {} in range.", if one { "is" } else { "are" });
    if let Some(c) = text.get(0..1) {
        text.replace_range(0..1, &c.to_uppercase());
    }
    text
}

/// The thread: watch the links, apply the setting.
fn watch(tx: Sender<Said>) {
    let mut seen: Option<(bool, Instant)> = None;
    let mut applied: Option<(bool, Vec<String>)> = None;
    let mut first = true;
    // Wi-Fi on and joined to nothing since; said so already.
    let mut unjoined: Option<Instant> = None;
    let mut told = false;
    // wpa_supplicant readied (WPA3, the country) per socket, and when the
    // known networks were last looked at for WPA3.
    let mut tuned: Vec<(String, Option<String>, bool)> = Vec::new();
    let mut upgraded_at: Option<Instant> = None;
    // What is remembered between looks of the networks joined only when
    // chosen, per interface (vergence-net's Manual).
    let mut manual: std::collections::HashMap<String, wpa::Manual> = std::collections::HashMap::new();
    let mut bluetooth_asked: Option<(bool, Instant)> = None;
    let (started, mut cards) = (Instant::now(), Cards::default());
    loop {
        follow_bluetooth(&mut bluetooth_asked);
        let all = ifaces::list().unwrap_or_default();
        let cable = all.iter().any(ifaces::is_cable);
        let now = Instant::now();
        match seen {
            Some((c, _)) if c == cable => {}
            _ => seen = Some((cable, now)),
        }
        // At start the links are as they are; later a change must hold.
        let held = first || seen.is_some_and(|(_, since)| now.duration_since(since) >= HOLD);
        first = false;
        let wifi: Vec<String> = all.iter().filter(|f| f.kind == ifaces::Kind::WiFi).map(|f| f.name.clone()).collect();
        if cards.plugged_in(&wifi, started.elapsed())
            && let Some(why) = idle_words(setting(), cable)
            && tx.send(Said::Adapter(why)).is_err()
        {
            return;
        }
        let socks: Vec<(String, PathBuf)> = wpa::sockets().into_iter().filter(|(n, _)| wifi.contains(n)).collect();
        if held && !socks.is_empty() {
            let set = setting();
            let want = set.wants(cable);
            let names: Vec<String> = socks.iter().map(|(n, _)| n.clone()).collect();
            if applied.as_ref() != Some(&(want, names.clone())) {
                let mut ok = true;
                let mut none_known = true;
                for (name, path) in &socks {
                    let done = wpa::Client::open(path).and_then(|c| {
                        if want {
                            c.reconnect()?;
                            apply_power_save(&c, name, power_save());
                        } else {
                            c.disconnect()?;
                            let _ = c.keep_manual_now();
                        }
                        if c.networks().is_ok_and(|n| !n.is_empty()) {
                            none_known = false;
                        }
                        Ok(())
                    });
                    match done {
                        Ok(()) => tracing::info!(
                            "network: Wi-Fi {} on {name} ({set:?}, cable {})",
                            if want { "on" } else { "off" },
                            if cable { "connected" } else { "not connected" }
                        ),
                        Err(e) => {
                            ok = false;
                            tracing::warn!("network: Wi-Fi on {name}: {e}");
                        }
                    }
                }
                if ok {
                    // Wi-Fi came on because the cable went (not by being set On).
                    let for_want_of_cable =
                        want && set == WifiSetting::Auto && applied.as_ref().is_none_or(|(w, _)| !w);
                    if for_want_of_cable && none_known && !note_shown() {
                        mark_note_shown();
                        told = true;
                        if tx.send(Said::NoCable).is_err() {
                            return;
                        }
                    }
                    applied = Some((want, names));
                }
            }
        }
        // Networks joined only when chosen (a phone's hotspot) are kept from
        // being joined by themselves once left (vergence-net's keep_manual),
        // whether or not another network is in range to settle on.
        if applied.as_ref().is_some_and(|(w, _)| *w) {
            for (name, path) in &socks {
                let watch = manual.entry(name.clone()).or_default();
                if let Ok(true) = wpa::Client::open(path).and_then(|c| c.keep_manual(watch)) {
                    tracing::info!("network: a network joined only when chosen was left; kept from joining by itself");
                }
            }
        }
        let on = applied.as_ref().is_some_and(|(w, _)| *w);
        // WPA3 and the country, once per wpa_supplicant (and again if the
        // country setting changes); the known networks every half minute.
        let want_country = country();
        for (name, path) in &socks {
            let want_ps = power_save();
            if tuned.iter().any(|(n, c, p)| n == name && *c == want_country && *p == want_ps) {
                continue;
            }
            match wpa::Client::open(path).and_then(|c| {
                c.tune(want_country.as_deref())?;
                apply_power_save(&c, name, want_ps);
                Ok(())
            }) {
                Ok(()) => {
                    tracing::info!(
                        "network: wpa_supplicant for {name}: WPA3 handshakes on, country {}",
                        want_country.as_deref().unwrap_or("the system's")
                    );
                    tuned.retain(|(n, _, _)| n != name);
                    tuned.push((name.clone(), want_country.clone(), want_ps));
                    upgraded_at = None;
                }
                Err(e) => tracing::warn!("network: wpa_supplicant for {name}: {e}"),
            }
        }
        if on && upgraded_at.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(30)) {
            upgraded_at = Some(now);
            for (name, path) in &socks {
                let Ok(c) = wpa::Client::open(path) else { continue };
                let scan = c.scan_results().unwrap_or_default();
                match c.upgrade_known(&scan) {
                    Ok(ids) if !ids.is_empty() => {
                        tracing::info!("network: {name}: known networks {ids:?} take WPA3 too; given it (6 GHz)");
                        if let Ok(st) = c.status()
                            && st.id.is_some_and(|i| ids.contains(&i))
                        {
                            let _ = c.reassociate();
                        }
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!("network: {name}: WPA3 for known networks: {e}"),
                }
            }
        }
        // On, joined to nothing for a while, networks in range: say so once.
        let client = socks.first().and_then(|(_, p)| wpa::Client::open(p).ok());
        match (&client, on) {
            (Some(c), true) if !c.status().is_ok_and(|s| s.connected()) => {
                let since = *unjoined.get_or_insert(now);
                if !told && now.duration_since(since) >= UNJOINED {
                    let nets = wpa::by_network(c.scan_results().unwrap_or_default());
                    if !nets.is_empty() {
                        told = true;
                        let known = c.networks().unwrap_or_default();
                        let manual: Vec<String> = nets
                            .iter()
                            .filter(|b| known.iter().any(|k| k.manual && k.ssid_raw == b.ssid_raw))
                            .map(|b| b.ssid.clone())
                            .take(3)
                            .collect();
                        let words = available_words(&manual, nets.len() - manual.len());
                        if tx.send(Said::Available(words)).is_err() {
                            return;
                        }
                    }
                }
            }
            _ => {
                unjoined = None;
                told = false;
            }
        }
        if socks.is_empty() {
            // wpa_supplicant gone: apply again when it comes back.
            tuned.clear();
            applied = None;
        }
        std::thread::sleep(EVERY);
    }
}

impl Server {
    /// Start the thread (called once the event loop exists).
    pub fn start_network(&mut self) {
        // Only the session on the real screens: a nested server (a test, with
        // a throwaway home and its own settings) must not switch the
        // machine's Wi-Fi.
        if !std::env::args().any(|a| a == "--drm") {
            tracing::info!("network: nested, so Wi-Fi is left to the session");
            return;
        }
        let (tx, rx) = channel::<Said>();
        let _ = self.loop_handle.insert_marked(rx, |event, _, state| match event {
            Event::Msg(Said::Adapter(why)) => state.network_adapter_note(why),
            Event::Msg(Said::NoCable) => state.network_no_cable_note(),
            Event::Msg(Said::Available(words)) => state.network_available_note(words),
            _ => {}
        });
        if let Err(e) = std::thread::Builder::new().name("network".into()).spawn(move || watch(tx)) {
            tracing::warn!("network: can't start the watch: {e}");
        }
    }

    fn network_adapter_note(&mut self, why: &str) {
        let id = self.notify(
            crate::notify::Origin::Server,
            crate::notify::Request {
                app: "Settings".into(),
                replaces: 0,
                summary: "Wi-Fi adapter connected".into(),
                body: why.into(),
                urgency: 1,
                timeout_ms: -1,
                actions: vec![("default".into(), String::new()), ("wifi".into(), "Wi-Fi Settings".into())],
            },
        );
        self.network_note = Some(id);
    }

    fn network_no_cable_note(&mut self) {
        let id = self.notify(
            crate::notify::Origin::Server,
            crate::notify::Request {
                app: "Settings".into(),
                replaces: 0,
                summary: "No network cable: Wi-Fi is on".into(),
                body: "Choose a network to join.".into(),
                urgency: 1,
                timeout_ms: -1,
                actions: vec![("default".into(), String::new()), ("wifi".into(), "Choose a network".into())],
            },
        );
        self.network_note = Some(id);
    }

    fn network_available_note(&mut self, words: String) {
        let id = self.notify(
            crate::notify::Origin::Server,
            crate::notify::Request {
                app: "Settings".into(),
                replaces: self.network_note.unwrap_or(0),
                summary: "Wi-Fi networks available".into(),
                body: words,
                urgency: 0,
                timeout_ms: -1,
                actions: vec![("default".into(), String::new()), ("wifi".into(), "Choose a network".into())],
            },
        );
        self.network_note = Some(id);
    }

    /// A notification of the server's own was clicked (notify.rs).
    pub fn server_note_action(&mut self, id: u32, key: &str) {
        if self.low_battery_note_action(id, key)
            || self.wayland_off_note_action(id)
            || self.meter_note_action(id)
            || self.drive_note_action(id)
        {
            return;
        }
        if self.network_note == Some(id) {
            self.network_note = None;
            if let Err(e) = crate::spawn(std::process::Command::new("vergence-settings").args(["--page", "wifi"])) {
                tracing::warn!("network: can't open the settings app: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_adapter_plugged_in_is_told_once() {
        let s = Duration::from_secs;
        let (own, usb) = ("wlp2s0".to_string(), "wlx9".to_string());
        let mut c = Cards::default();
        assert!(!c.plugged_in(&[], s(0)));
        assert!(!c.plugged_in(&[own.clone()], s(20)), "the computer's own, slow to get ready");
        assert!(!c.plugged_in(&[own.clone()], s(60)));
        assert!(!c.plugged_in(&[own.clone(), "wlan0".into()], s(62)), "not its name yet");
        let both = [own.clone(), usb];
        assert!(!c.plugged_in(&both, s(64)));
        assert!(!c.plugged_in(&both, s(66)));
        assert!(c.plugged_in(&both, s(68)));
        assert!(!c.plugged_in(&both, s(70)));
        assert!(!c.plugged_in(&[], s(80)), "a sleep");
        assert!(!c.plugged_in(&both, s(90)) && !c.plugged_in(&both, s(100)));
    }

    #[test]
    fn why_an_adapter_does_nothing() {
        assert!(idle_words(WifiSetting::Auto, true).unwrap().contains("cable"));
        assert!(idle_words(WifiSetting::Off, false).unwrap().contains("Settings"));
        assert_eq!(idle_words(WifiSetting::Auto, false), None);
        assert_eq!(idle_words(WifiSetting::On, true), None);
    }

    #[test]
    fn the_words_for_what_is_in_range() {
        assert_eq!(available_words(&["OMGiphone".into()], 0), "OMGiphone is in range.");
        assert_eq!(available_words(&["OMGiphone".into()], 3), "OMGiphone and 3 other networks are in range.");
        assert_eq!(available_words(&["A".into(), "B".into()], 1), "A, B and one other network are in range.");
        assert_eq!(available_words(&["A".into(), "B".into()], 0), "A and B are in range.");
        assert_eq!(available_words(&[], 1), "One network is in range.");
        assert_eq!(available_words(&[], 4), "4 networks are in range.");
    }

    #[test]
    fn bluetooth_follows_the_setting() {
        use vergence_dm::bluetooth::Radio;
        assert_eq!(bluetooth_setting("[network]\nbluetooth = \"off\"\n"), Some(false));
        assert_eq!(bluetooth_setting("[network]\nbluetooth = \" On \"\n"), Some(true));
        assert_eq!(bluetooth_setting("[network]\nwifi = \"auto\"\n"), None, "left out: left alone");
        assert_eq!(bluetooth_setting("[network]\nbluetooth = \"auto\"\n"), None);
        let on = Some(Radio { off: false, held_off: false });
        let off = Some(Radio { off: true, held_off: false });
        let held = Some(Radio { off: false, held_off: true });
        let s = Duration::from_secs;
        assert!(bluetooth_due(Some(false), on, None));
        assert!(bluetooth_due(Some(true), off, None));
        // As wanted already; nothing wanted; no radio.
        assert!(!bluetooth_due(Some(true), on, None));
        assert!(!bluetooth_due(None, on, None));
        assert!(!bluetooth_due(Some(false), None, None));
        // The machine's own switch holds it off: asking for on would do nothing.
        assert!(!bluetooth_due(Some(true), held, None));
        // Asked a moment ago and it did not follow: not again yet; a new want is asked at once.
        assert!(!bluetooth_due(Some(false), on, Some((false, s(5)))));
        assert!(bluetooth_due(Some(false), on, Some((false, s(61)))));
        assert!(bluetooth_due(Some(false), on, Some((true, s(5)))));
    }

    #[test]
    fn the_setting() {
        assert_eq!(WifiSetting::from_word("off"), WifiSetting::Off);
        assert_eq!(WifiSetting::from_word(" On "), WifiSetting::On);
        assert_eq!(WifiSetting::from_word("anything"), WifiSetting::Auto);
        assert!(WifiSetting::Auto.wants(false) && !WifiSetting::Auto.wants(true));
        assert!(WifiSetting::On.wants(true) && !WifiSetting::Off.wants(false));
    }
}
