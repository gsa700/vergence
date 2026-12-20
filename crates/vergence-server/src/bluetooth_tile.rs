// The dock's Bluetooth tile (dock milestone 1's applets, with Settings >
// Bluetooth's plumbing): whether the radio is on, what is connected, and in
// its card the radio's switch and the paired devices, each connected or let
// go with one press. Pairing a new device stays in Settings.
//
// Two sources, by what they cost:
// - The radio (on, off, held off by the machine's own switch) is the
//   kernel's, read by anyone from a few small files: looked at every few
//   seconds, as the other applets look at sound and power. No radio, no tile.
// - The devices are BlueZ's, and BlueZ is asked for the people at the
//   machine by vdm's helper (vergence-bluetooth's helper.rs: pairing and
//   connecting are not every account's). A conversation with it is opened
//   only when there is a reason: the radio just came on, the card is open
//   (kept for as long as it is, so the card follows what happens and its
//   buttons can ask), something asked is not yet answered, or the last look
//   is half a minute old. It ends as soon as none holds. Without the helper
//   (another display manager, an account not at the machine) the tile says
//   On or Off and the card has the switch alone.
//
// The radio's switch writes desktop.toml's [network] bluetooth, as Settings
// does: network.rs turns the radio (through vdm) to what that says, so a
// switch that only asked the radio would be turned back.
//
// For tests, VERGENCE_BLUETOOTH_RFKILL and VERGENCE_BLUETOOTH_SOCKET name a
// stand-in for the kernel's folder and for the helper's socket.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use vergence_bluetooth::{Command, Event, State};
use vergence_protocol::tile::{Card, Control, ControlKind, MAX_SHORT, Tile};

/// The tile's id among the desktop's.
pub const TILE: &str = "bluetooth";
/// The radio's switch on the card, and what a device's button's id starts with.
pub const POWER: &str = "power";
pub const DEVICE: &str = "dev:";
/// The most devices the card lists (a card holds eight controls: the switch,
/// and room to spare).
const DEVICES_MOST: usize = 6;
/// How often the radio is looked at, and the devices while nothing else asks.
const RADIO_EVERY: Duration = Duration::from_secs(4);
const DEVICES_EVERY: Duration = Duration::from_secs(30);
/// How often the conversation's news is taken while one is open.
const TALKING_EVERY: Duration = Duration::from_millis(200);

/// A paired device, as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dev {
    pub path: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u8>,
}

/// Bluetooth now, as the tile shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Now {
    pub on: bool,
    /// Off by the machine's own switch: not ours to turn on.
    pub held_off: bool,
    /// The paired devices, those connected first. None: not known (the
    /// radio is off, or the helper could not be asked).
    pub devices: Option<Vec<Dev>>,
    /// Why the last thing asked of a device did not work, in words.
    pub said: String,
}

/// The paired devices of BlueZ's state: connected first, then by name.
pub fn devices(s: &State) -> Vec<Dev> {
    let mut all: Vec<Dev> = s
        .mine()
        .map(|d| Dev { path: d.path.clone(), name: d.name.clone(), connected: d.connected, battery: d.battery })
        .collect();
    all.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    all
}

/// The tile: Off, On, or how many devices are connected (one connected is
/// named under it); the card has the radio's switch and the paired devices,
/// each with what a press does to it now. A click opens Settings > Bluetooth.
pub fn tile(now: &Now) -> Tile {
    let known = now.devices.as_deref().unwrap_or(&[]);
    let connected: Vec<&Dev> = known.iter().filter(|d| d.connected).collect();
    let value = match (now.on, connected.len()) {
        (false, _) => "Off".to_string(),
        (true, 0 | 1) => "On".to_string(),
        (true, n) => n.to_string(),
    };
    let label = match connected.as_slice() {
        [one] if now.on => one.name.chars().take(MAX_SHORT).collect(),
        _ => "Bluetooth".to_string(),
    };
    let mut controls = Vec::new();
    if !now.held_off {
        controls.push(Control { id: POWER.into(), label: "Bluetooth".into(), kind: ControlKind::Switch(now.on) });
    }
    let mut rows = Vec::new();
    if now.on {
        for d in known.iter().take(DEVICES_MOST) {
            let state = match (d.connected, d.battery) {
                (true, Some(b)) => format!("Connected · {b}%"),
                (true, None) => "Connected".to_string(),
                (false, _) => "Not connected".to_string(),
            };
            rows.push((d.name.clone(), state));
            controls.push(Control {
                id: format!("{DEVICE}{}", d.path),
                label: format!("{} {}", if d.connected { "Disconnect" } else { "Connect" }, d.name),
                kind: ControlKind::Button,
            });
        }
    }
    let note = if !now.said.is_empty() {
        now.said.clone()
    } else if now.held_off {
        "Off by the computer's own switch.".to_string()
    } else if !now.on {
        String::new()
    } else {
        match &now.devices {
            None => "Its devices are in Settings.".to_string(),
            Some(d) if d.is_empty() => "No device is paired yet. Pair one in Settings.".to_string(),
            Some(d) if d.len() > DEVICES_MOST => format!("And {} more in Settings.", d.len() - DEVICES_MOST),
            Some(_) => String::new(),
        }
    };
    Tile {
        id: TILE.into(),
        value,
        label,
        group: "System".into(),
        card: Card { title: "Bluetooth".into(), rows, controls, note, ..Card::default() },
        page: "bluetooth".into(),
        ..Tile::default()
    }
}

/// What the server tells the tile's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// The tile's card opened, or closed.
    Card(bool),
    /// A device's button on the card, by the device's path: connected if it
    /// is not, let go if it is.
    Device(String),
}

/// A conversation with the helper, on a thread of its own.
struct Talk {
    commands: Sender<Command>,
    events: Receiver<Event>,
    /// It has told the state at least once.
    told: bool,
}

/// The kernel's folder of radios, and the helper's socket (a test's stand-ins
/// by the environment).
pub fn places() -> (PathBuf, PathBuf) {
    let or = |name: &str, default: &str| std::env::var_os(name).map_or_else(|| PathBuf::from(default), PathBuf::from);
    (
        or("VERGENCE_BLUETOOTH_RFKILL", vergence_dm::bluetooth::RFKILL),
        or("VERGENCE_BLUETOOTH_SOCKET", vergence_dm::paths::BLUETOOTH_SOCKET),
    )
}

/// The tile's thread: `tell` is given Bluetooth as it is now whenever that
/// changes (None: this machine has no Bluetooth radio), until it returns
/// false or the server's sender is dropped.
pub fn watch(rfkill: &Path, socket: &Path, asks: Receiver<Ask>, mut tell: impl FnMut(Option<Now>) -> bool) {
    let mut told: Option<Option<Now>> = None;
    let mut devs: Option<Vec<Dev>> = None;
    let mut said = String::new();
    let (mut card, mut was_on) = (false, false);
    // Something asked of a device: to send, and sent and not yet answered.
    let mut pending: Option<Command> = None;
    let mut busy = false;
    let mut talk: Option<Talk> = None;
    let mut looked: Option<Instant> = None;
    loop {
        let radio = vergence_dm::bluetooth::state_in(rfkill);
        let on = radio.is_some_and(|r| r.on());
        if !on {
            // Nothing to ask of a radio that is off, or not there.
            (talk, devs, pending, busy) = (None, None, None, false);
        } else if !was_on {
            // Just came on: its devices looked for at once.
            looked = None;
        }
        was_on = on;
        let due = looked.is_none_or(|t| t.elapsed() >= DEVICES_EVERY);
        if on && talk.is_none() && (card || pending.is_some() || due) {
            let (commands, rx) = channel();
            let (tx, events) = channel();
            let socket = socket.to_path_buf();
            let started = std::thread::Builder::new()
                .name("bluetooth tile".into())
                .spawn(move || vergence_bluetooth::helper::through(&socket, rx, |e| tx.send(e).is_ok()));
            if started.is_ok() {
                talk = Some(Talk { commands, events, told: false });
            }
            looked = Some(Instant::now());
        }
        if let Some(t) = &mut talk {
            if let Some(c) = pending.take() {
                busy = t.commands.send(c).is_ok();
            }
            let mut over = false;
            loop {
                match t.events.try_recv() {
                    Ok(Event::State(s)) => {
                        devs = Some(devices(&s));
                        t.told = true;
                    }
                    Ok(Event::Done { result, .. }) => {
                        busy = false;
                        said = result.err().unwrap_or_default();
                    }
                    // No helper, or not for this account: the radio's state is all there is.
                    Ok(Event::Problem(_)) => {
                        (devs, busy, over) = (None, false, true);
                        break;
                    }
                    // A pairing's questions are Settings' to ask; none is begun here.
                    Ok(Event::Ask(_) | Event::AskOver) => {}
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        (busy, over) = (false, true);
                        break;
                    }
                }
            }
            // Looked, with nobody watching and nothing asked: let go of
            // (the helper's end of it goes with our sender).
            if over || (t.told && !card && !busy) {
                talk = None;
            }
        }
        let now = radio.map(|r| Now {
            on,
            held_off: r.held_off,
            devices: if on { devs.clone() } else { None },
            said: said.clone(),
        });
        if told.as_ref() != Some(&now) {
            if !tell(now.clone()) {
                return;
            }
            told = Some(now);
        }
        let wait = if talk.is_some() || pending.is_some() { TALKING_EVERY } else { RADIO_EVERY };
        match asks.recv_timeout(wait) {
            Ok(Ask::Card(open)) => {
                card = open;
                if !open {
                    // What was said of the last press is for the card that showed it.
                    said.clear();
                }
            }
            Ok(Ask::Device(path)) => {
                if let Some(d) = devs.as_ref().and_then(|all| all.iter().find(|d| d.path == path)) {
                    pending = Some(if d.connected { Command::Disconnect(path) } else { Command::Connect(path) });
                    said.clear();
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_bluetooth::{Device, Op};

    fn dev(n: u8, name: &str, connected: bool, battery: Option<u8>) -> Dev {
        Dev { path: format!("/org/bluez/hci0/dev_AA_BB_CC_00_11_{n:02X}"), name: name.into(), connected, battery }
    }

    fn labels(t: &Tile) -> Vec<String> {
        t.card.controls.iter().map(|c| c.label.clone()).collect()
    }

    #[test]
    fn what_the_tile_says() {
        // Off: the switch, and nothing of devices.
        let off = tile(&Now::default());
        assert_eq!((off.value.as_str(), off.label.as_str()), ("Off", "Bluetooth"));
        assert_eq!(labels(&off), ["Bluetooth"]);
        assert_eq!(off.card.controls[0].kind, ControlKind::Switch(false));
        assert_eq!(off.page, "bluetooth");
        // On, its devices not known (no helper).
        let alone = tile(&Now { on: true, ..Now::default() });
        assert_eq!((alone.value.as_str(), alone.card.note.as_str()), ("On", "Its devices are in Settings."));
        // On, nothing paired.
        let none = tile(&Now { on: true, devices: Some(Vec::new()), ..Now::default() });
        assert_eq!(none.card.note, "No device is paired yet. Pair one in Settings.");
        // One connected: named under it, with its battery on the card.
        let phones = dev(1, "WH-1000XM4", true, Some(80));
        let mouse = dev(2, "MX Master", false, None);
        let one = tile(&Now { on: true, devices: Some(vec![phones.clone(), mouse.clone()]), ..Now::default() });
        assert_eq!((one.value.as_str(), one.label.as_str()), ("On", "WH-1000XM4"));
        assert_eq!(
            one.card.rows,
            [
                ("WH-1000XM4".to_string(), "Connected · 80%".to_string()),
                ("MX Master".to_string(), "Not connected".to_string())
            ]
        );
        assert_eq!(labels(&one), ["Bluetooth", "Disconnect WH-1000XM4", "Connect MX Master"]);
        assert_eq!(one.card.controls[1].id, format!("{DEVICE}{}", phones.path));
        // Two connected: how many.
        let two =
            tile(&Now { on: true, devices: Some(vec![phones, dev(2, "MX Master", true, None)]), ..Now::default() });
        assert_eq!((two.value.as_str(), two.label.as_str()), ("2", "Bluetooth"));
        // Held off by the machine: no switch of ours.
        let held = tile(&Now { held_off: true, ..Now::default() });
        assert!(labels(&held).is_empty());
        assert_eq!(held.card.note, "Off by the computer's own switch.");
        // More than the card holds, and what the last press said.
        let many: Vec<Dev> = (0..9).map(|i| dev(i, &format!("Device {i}"), false, None)).collect();
        let t = tile(&Now { on: true, devices: Some(many), ..Now::default() });
        assert_eq!((t.card.rows.len(), t.card.controls.len(), t.card.note.as_str()), (6, 7, "And 3 more in Settings."));
        let said =
            tile(&Now { on: true, devices: Some(Vec::new()), said: "It is out of range.".into(), ..Now::default() });
        assert_eq!(said.card.note, "It is out of range.");
    }

    #[test]
    fn paired_devices_connected_first() {
        let d = |name: &str, paired, connected| Device {
            path: format!("/org/bluez/hci0/dev_{name}"),
            name: name.into(),
            paired,
            connected,
            ..Device::default()
        };
        let s = State {
            devices: vec![d("zed", true, false), d("near", false, false), d("amp", true, true), d("Bee", true, false)],
            ..State::default()
        };
        let names: Vec<String> = devices(&s).into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["amp", "Bee", "zed"], "the paired ones, the connected first, then by name");
    }

    /// The kernel's folder with one Bluetooth radio, on or off. Each file
    /// is put in place whole (the kernel's are never seen half written; a
    /// file written in place can be, by the thread reading beside the test).
    fn radio(dir: &Path, on: bool) {
        let d = dir.join("rfkill0");
        std::fs::create_dir_all(&d).unwrap();
        let put = |name: &str, text: &str| {
            let new = dir.join(format!("{name}.new"));
            std::fs::write(&new, text).unwrap();
            std::fs::rename(&new, d.join(name)).unwrap();
        };
        if !d.join("type").exists() {
            put("hard", "0\n");
            put("soft", "1\n");
            put("type", "bluetooth\n");
        }
        put("soft", if on { "0\n" } else { "1\n" });
    }

    /// The thread against a stand-in for the helper: one paired speaker that
    /// connects and disconnects when asked.
    #[test]
    fn the_thread_from_off_to_a_device_connected() {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("vergence-bt-tile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (rf, sock) = (dir.join("rfkill"), dir.join("helper"));
        radio(&rf, false);
        let listener = UnixListener::bind(&sock).unwrap();
        const SPEAKER: &str = "/org/bluez/hci0/dev_AA_BB_CC_00_11_22";
        let state = |connected: bool| State {
            devices: vec![Device {
                path: SPEAKER.into(),
                adapter: "/org/bluez/hci0".into(),
                name: "Speaker".into(),
                named: true,
                paired: true,
                connected,
                ..Device::default()
            }],
            ..State::default()
        };
        std::thread::spawn(move || {
            vergence_bluetooth::helper::serve(
                listener,
                |_| true,
                move |rx: Receiver<Command>, events: &mut dyn FnMut(Event) -> bool| {
                    if !events(Event::State(state(false))) {
                        return;
                    }
                    while let Ok(c) = rx.recv() {
                        let (op, to) = match c {
                            Command::Connect(_) => (Op::Connect, true),
                            Command::Disconnect(_) => (Op::Disconnect, false),
                            _ => continue,
                        };
                        if !events(Event::State(state(to)))
                            || !events(Event::Done { op, device: SPEAKER.into(), result: Ok(()) })
                        {
                            return;
                        }
                    }
                },
            )
        });
        let (asks, rx) = channel();
        let (tx, got) = channel::<Option<Now>>();
        let (rf2, sock2) = (rf.clone(), sock.clone());
        std::thread::spawn(move || watch(&rf2, &sock2, rx, |n| tx.send(n).is_ok()));
        let wait = Duration::from_secs(15);
        // Until one that fits comes (what is told between is on the way to it).
        let until = |want: &dyn Fn(&Now) -> bool| loop {
            let n = got.recv_timeout(wait).expect("the thread tells").expect("a radio");
            if want(&n) {
                return n;
            }
        };
        let n = until(&|n| !n.on);
        assert_eq!(n.devices, None, "off: nothing is asked of BlueZ");
        // The radio comes on: its devices are looked for without being asked.
        radio(&rf, true);
        let n = until(&|n| n.on && n.devices.is_some());
        assert_eq!(n.devices.unwrap()[0].connected, false);
        // The card opens; its button connects the speaker, then lets it go.
        asks.send(Ask::Card(true)).unwrap();
        asks.send(Ask::Device(SPEAKER.into())).unwrap();
        until(&|n| n.devices.as_ref().is_some_and(|d| d[0].connected));
        asks.send(Ask::Device(SPEAKER.into())).unwrap();
        until(&|n| n.devices.as_ref().is_some_and(|d| !d[0].connected));
        asks.send(Ask::Card(false)).unwrap();
        // The radio goes off: the devices with it.
        radio(&rf, false);
        until(&|n| !n.on && n.devices.is_none());
        drop(asks);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_radio_no_tile_and_no_helper_the_radio_alone() {
        let dir = std::env::temp_dir().join(format!("vergence-bt-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("rfkill")).unwrap();
        let (rf, sock) = (dir.join("rfkill"), dir.join("no-helper-here"));
        let (asks, rx) = channel();
        let (tx, got) = channel::<Option<Now>>();
        let (rf2, sock2) = (rf.clone(), sock.clone());
        std::thread::spawn(move || watch(&rf2, &sock2, rx, |n| tx.send(n).is_ok()));
        let wait = Duration::from_secs(15);
        assert_eq!(got.recv_timeout(wait).unwrap(), None, "no radio: no tile");
        radio(&rf, true);
        let n = got.recv_timeout(wait).unwrap().expect("a radio now");
        assert_eq!((n.on, n.devices), (true, None), "no helper to ask: On, and no more");
        drop(asks);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
