// The Bluetooth page: the radio on or off (step 1), and its devices (step 2).
//
// The radio: desktop.toml `[network] bluetooth` ("on" or "off"); the server's
// network.rs sees the change within two seconds and asks vdm, which as root
// turns the radio (vergence-dm's bluetooth.rs). Until the setting is first
// used the switch shows the radio as the system has it and nothing is
// changed. Shown only where the machine has a Bluetooth radio.
//
// The devices: BlueZ's, through vergence-bluetooth. While the page is open
// (and only then) root's vdm-bluetooth holds a conversation with bluetoothd
// for this page (pairing is root's on the system bus, and the helper does it
// only for someone at the machine), with our pairing agent on it, and looks
// for devices in range; a thread here passes commands and events; leaving the page ends
// it, so nothing scans and nothing answers pairing questions behind the
// person's back. "My devices" are the paired ones (Connect, Disconnect,
// Forget); "Nearby devices" are those in range that say a name and what they
// are (Pair); the rest in range, which say a name and no kind (sensors,
// beacons, mostly), are under "Other devices nearby", closed until opened. A
// pairing's question (the same six digits on both? type these on the
// keyboard; the device's PIN) is asked in the page, above the lists, as the
// Wi-Fi page asks a password. A device's own name is shown as
// vergence-bluetooth cleaned it; nothing a device says is ever acted on.
//
// Where bluetoothd is not running the page says so, and the switch still works.

use std::sync::mpsc::{Sender, channel};

use vergence_bluetooth::{Answer, Command, Device, Event, Op, Problem, Prompt, State};

use super::*;

/// What the page knows of the devices.
#[derive(Default)]
pub struct Devices {
    /// The thread's commands, while the page is open.
    tx: Option<Sender<Command>>,
    state: State,
    problem: Option<Problem>,
    /// The pairing question showing, and what is typed for it.
    prompt: Option<Prompt>,
    typed: String,
    /// What is under way, by device path: the row says so instead of its button.
    busy: Option<(Op, String)>,
    /// The last thing that went wrong, in words.
    said: String,
}

#[derive(Clone, Debug)]
pub enum BluetoothMsg {
    /// The radio's switch, and the radio read again after it.
    Switch(bool),
    Read,
    /// From the thread.
    Event(Event),
    Pair(String),
    Connect(String),
    Disconnect(String),
    Forget(String),
    /// The pairing question: what is typed, yes (or the typed PIN or code), and no.
    Typed(String),
    Yes,
    Cancel,
}

impl App {
    /// The radio as the kernel has it now (anyone may read it).
    pub fn bluetooth_read(&mut self) {
        self.bluetooth = vergence_dm::bluetooth::state();
    }

    /// What the setting says, if it has been used.
    fn bluetooth_setting(&self) -> Option<bool> {
        match self.desktop.get("network")?.get("bluetooth")?.as_str()?.trim().to_ascii_lowercase().as_str() {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        }
    }

    /// The page opened: the conversation with BlueZ begins, looking for devices.
    pub fn bluetooth_open(&mut self) {
        if self.bt.tx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let mail = self.mail.clone();
        let started = std::thread::Builder::new().name("bluetooth".into()).spawn(move || {
            vergence_bluetooth::helper::through_vdm(rx, |e| mail.send(Message::Bluetooth(BluetoothMsg::Event(e))))
        });
        if started.is_ok() {
            let _ = tx.send(Command::Scan(true));
            self.bt = Devices { tx: Some(tx), ..Default::default() };
        }
    }

    /// Nothing is under way that the person is in the middle of: no pairing question
    /// showing, nothing asked of a device and not yet answered. Only then is the conversation
    /// ended for a window that is not seen (main.rs's `seen`).
    pub fn bluetooth_idle(&self) -> bool {
        self.bt.prompt.is_none() && self.bt.busy.is_none()
    }

    /// Another page: the thread ends with its sender (it stops looking, and its agent goes).
    pub fn bluetooth_close(&mut self) {
        self.bt = Devices::default();
    }

    fn bluetooth_tell(&mut self, c: Command) {
        if let Some(tx) = &self.bt.tx {
            let _ = tx.send(c);
        }
    }

    pub fn bluetooth_handle(&mut self, m: BluetoothMsg) {
        match m {
            BluetoothMsg::Switch(on) => {
                self.save_table("network", |t| {
                    t.insert("bluetooth".into(), if on { "on" } else { "off" }.into());
                });
                self.bluetooth_read();
                // The server turns the radio within a couple of seconds (network.rs):
                // looked at again a few times, so the line under the switch follows.
                let mail = self.mail.clone();
                std::thread::spawn(move || {
                    for _ in 0..4 {
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                        if !mail.send(Message::Bluetooth(BluetoothMsg::Read)) {
                            return;
                        }
                    }
                });
            }
            BluetoothMsg::Read => self.bluetooth_read(),
            BluetoothMsg::Event(e) => {
                // A thread from before the page was left and come back to: not ours any more.
                if self.bt.tx.is_none() {
                    return;
                }
                match e {
                    Event::State(s) => {
                        // An adapter came or went (a USB dongle pulled or put back): the
                        // radio under the switch is read again, or it would go on saying
                        // "On" for a radio that is not there.
                        if adapters_changed(&self.bt.state, &s) {
                            self.bluetooth_read();
                        }
                        self.bt.state = s;
                        self.bt.problem = None;
                        // Looking again once the radio is back on.
                        if self.bt.state.powered() && !self.bt.state.discovering() {
                            self.bluetooth_tell(Command::Scan(true));
                        }
                    }
                    Event::Problem(p) => {
                        self.bt.problem = Some(p);
                        self.bt.tx = None;
                    }
                    Event::Ask(p) => {
                        self.bt.typed.clear();
                        self.bt.prompt = Some(p);
                    }
                    Event::AskOver => self.bt.prompt = None,
                    Event::Done { op, device, result } => {
                        if self.bt.busy.as_ref().is_some_and(|(_, d)| *d == device) {
                            self.bt.busy = None;
                        }
                        if op == Op::Pair {
                            self.bt.prompt = None;
                        }
                        self.bt.said = match result {
                            Ok(()) => String::new(),
                            Err(why) => format!("{}: {why}", done_words(op, &self.bluetooth_name(&device))),
                        };
                    }
                }
            }
            BluetoothMsg::Pair(d) => self.bluetooth_begin(Op::Pair, d.clone(), Command::Pair(d)),
            BluetoothMsg::Connect(d) => self.bluetooth_begin(Op::Connect, d.clone(), Command::Connect(d)),
            BluetoothMsg::Disconnect(d) => self.bluetooth_begin(Op::Disconnect, d.clone(), Command::Disconnect(d)),
            BluetoothMsg::Forget(d) => self.bluetooth_begin(Op::Forget, d.clone(), Command::Forget(d)),
            BluetoothMsg::Typed(t) => self.bt.typed = t.chars().filter(|c| !c.is_control()).take(16).collect(),
            BluetoothMsg::Yes => {
                let Some(p) = self.bt.prompt.clone() else { return };
                if let Some(a) = answer_for(&p, &self.bt.typed) {
                    self.bt.prompt = None;
                    self.bluetooth_tell(Command::Answer(a));
                }
            }
            BluetoothMsg::Cancel => {
                self.bt.prompt = None;
                if let Some((Op::Pair, d)) = self.bt.busy.clone() {
                    self.bluetooth_tell(Command::CancelPair(d));
                }
            }
        }
    }

    fn bluetooth_begin(&mut self, op: Op, device: String, c: Command) {
        // One thing at a time: a second press while the first is under way does nothing.
        if self.bt.busy.is_some() {
            return;
        }
        self.bt.said.clear();
        self.bt.busy = Some((op, device));
        self.bluetooth_tell(c);
    }

    fn bluetooth_name(&self, path: &str) -> String {
        self.bt.state.device(path).map_or_else(|| "the device".to_string(), |d| d.name.clone())
    }

    pub fn bluetooth_page(&self) -> Element<Message> {
        let radio = self.bluetooth;
        let wanted = self.bluetooth_setting();
        let on = wanted.unwrap_or_else(|| radio.is_some_and(|r| r.on()));
        let now = bluetooth_words(wanted, radio);
        let msg = |m: BluetoothMsg| Message::Bluetooth(m);
        let mut items = vec![self.group(
            None,
            vec![setting(
                "Bluetooth",
                &now,
                switch(on, |on| Message::Bluetooth(BluetoothMsg::Switch(on))).name("Bluetooth"),
            )],
        )];
        let about = "The radio for wireless mice, keyboards and headphones, and the devices paired with this computer.";
        if !radio.is_some_and(|r| r.on()) {
            items.push(label("Turn Bluetooth on to see its devices.").size(12.0).dim());
            return self.page_layout("Bluetooth", about, items);
        }
        let b = &self.bt;
        if let Some(p) = &b.problem {
            let (what, how) = p.words();
            items.push(self.group(Some("Devices"), vec![setting(&what, &how, space())]));
            return self.page_layout("Bluetooth", about, items);
        }
        // The pairing question, asked in the page.
        if let Some(p) = &b.prompt {
            let name = self.bluetooth_name(p.device());
            let (title, what, input) = prompt_words(p, &name);
            let mut rows = vec![setting(&title, &what, space())];
            if let Some(placeholder) = input {
                rows.push(setting(
                    placeholder,
                    "",
                    field(&b.typed, |t| Message::Bluetooth(BluetoothMsg::Typed(t)))
                        .placeholder(placeholder)
                        .on_submit(msg(BluetoothMsg::Yes))
                        .width(Length::Fixed(160.0))
                        .name(placeholder)
                        .autofocus(),
                ));
            }
            let mut buttons = vec![
                space().width(Length::FILL),
                button(label("Cancel").size(12.0)).padding(Padding::hv(4.0, 12.0)).on_press(msg(BluetoothMsg::Cancel)),
            ];
            // Nothing to agree to while the code is being typed on the device itself.
            if p.waits() {
                buttons.push(
                    button(label("Pair").size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press(msg(BluetoothMsg::Yes)),
                );
            }
            rows.push(
                panel(row(buttons).spacing(8.0).width(Length::FILL))
                    .padding(Padding::hv(8.0, 12.0))
                    .width(Length::FILL),
            );
            items.push(self.group(Some(&format!("Pair {name}")), rows));
        }
        if !b.said.is_empty() {
            // A pairing that failed says why in BlueZ's words, which can be long.
            items.push(label(b.said.clone()).size(12.0).wrap().width(Length::FILL));
        }
        let small = |text: &str, m: BluetoothMsg, name: String| -> Element<Message> {
            button(label(text).size(12.0)).padding(Padding::hv(4.0, 12.0)).on_press(Message::Bluetooth(m)).name(&name)
        };
        let doing = |d: &Device| b.busy.as_ref().filter(|(_, path)| *path == d.path).map(|(op, _)| doing_words(*op));
        let mine: Vec<Element<Message>> = b
            .state
            .mine()
            .map(|d| {
                let mut action: Element<Message> = match doing(d) {
                    Some(words) => label(words).dim(),
                    None => row(vec![
                        if d.connected {
                            small(
                                "Disconnect",
                                BluetoothMsg::Disconnect(d.path.clone()),
                                format!("Disconnect {}", d.name),
                            )
                        } else {
                            small("Connect", BluetoothMsg::Connect(d.path.clone()), format!("Connect {}", d.name))
                        },
                        small("Forget", BluetoothMsg::Forget(d.path.clone()), format!("Forget {}", d.name)),
                    ])
                    .spacing(8.0)
                    .align(Align::Center),
                };
                // The charge drawn as the Battery page draws the machine's; the words keep the
                // number for the meaning tree. BlueZ says nothing of a device charging: no bolt.
                if let Some(pct) = gauge_of(d) {
                    action = row(vec![battery_mark(pct, false), action]).spacing(8.0).align(Align::Center);
                }
                setting(&d.name, &device_words(d, b.state.can_use(d)), action)
            })
            .collect();
        if !mine.is_empty() {
            items.push(self.group(Some("My devices"), mine));
        }
        let row_of = |d: &Device| -> Element<Message> {
            let action: Element<Message> = match doing(d) {
                Some(words) => label(words).dim(),
                None => small("Pair", BluetoothMsg::Pair(d.path.clone()), format!("Pair {}", d.name)),
            };
            setting(&d.name, d.kind.words(), action)
        };
        // What says it is a mouse, a keyboard, headphones: what one pairs with a computer.
        let mut nearby: Vec<Element<Message>> = b.state.nearby_known().map(row_of).collect();
        if nearby.is_empty() {
            nearby.push(setting(
                "Looking for devices\u{2026}",
                "Put the device in its pairing mode (often a held button, until a light blinks).",
                space(),
            ));
        }
        items.push(self.group(Some("Nearby devices"), nearby));
        // Everything else in range that says a name and no kind: in a house, mostly sensors
        // and beacons. Kept out of the way, and still there for the device that is one of them.
        let other: Vec<Element<Message>> = b.state.nearby_other().map(row_of).collect();
        if !other.is_empty() {
            items.push(self.disclosure("bluetooth-other", "Other devices nearby", other));
        }
        self.page_layout("Bluetooth", about, items)
    }
}

/// Whether `now` has other adapters than `before` (by path).
fn adapters_changed(before: &State, now: &State) -> bool {
    let paths = |s: &State| s.adapters.iter().map(|a| a.path.clone()).collect::<Vec<_>>();
    paths(before) != paths(now)
}

/// The line under the switch: how the radio is, beside what was asked of it.
pub fn bluetooth_words(wanted: Option<bool>, radio: Option<vergence_dm::bluetooth::Radio>) -> String {
    let Some(r) = radio else { return "This computer has no Bluetooth radio.".into() };
    match (wanted, r.on()) {
        (Some(true), false) if r.held_off => "Off: turned off by the computer's own switch or key.".into(),
        (None, false) if r.held_off => "Off: turned off by the computer's own switch or key.".into(),
        (Some(true), false) => "Turning on…".into(),
        (Some(false), true) => "Turning off…".into(),
        (_, true) => "On.".into(),
        (_, false) => "Off.".into(),
    }
}

/// A paired device's line: what it is, whether it is connected, its battery. `can_use`: this
/// computer has something to use it with (false for a speaker while the sound service offers
/// no Bluetooth: it would connect and drop at once, and the line says why).
pub fn device_words(d: &Device, can_use: bool) -> String {
    if !d.connected && !can_use {
        return format!(
            "{}. Not connected: this computer's sound service is not offering Bluetooth sound. Log out and in again; if it stays so, PipeWire's Bluetooth part is not installed.",
            d.kind.words()
        );
    }
    let mut w = format!("{}. {}", d.kind.words(), if d.connected { "Connected" } else { "Not connected" });
    if let Some(p) = d.battery {
        w.push_str(&format!(", battery {p}%"));
    }
    w.push('.');
    w
}

/// The charge to draw beside a paired device: only while it is connected, as BlueZ
/// reports a level then alone, and an old level drawn would read as now.
fn gauge_of(d: &Device) -> Option<u8> {
    d.battery.filter(|_| d.connected).map(|p| p.min(100))
}

fn doing_words(op: Op) -> &'static str {
    match op {
        Op::Pair => "Pairing\u{2026}",
        Op::Connect => "Connecting\u{2026}",
        Op::Disconnect => "Disconnecting\u{2026}",
        Op::Forget => "Forgetting\u{2026}",
    }
}

fn done_words(op: Op, name: &str) -> String {
    match op {
        Op::Pair => format!("{name} was not paired"),
        Op::Connect => format!("{name} did not connect"),
        Op::Disconnect => format!("{name} did not disconnect"),
        Op::Forget => format!("{name} was not forgotten"),
    }
}

/// Six digits in two threes, as they are easier compared ("048 213"); anything else as it is.
pub fn spaced(code: &str) -> String {
    if code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) {
        format!("{} {}", &code[..3], &code[3..])
    } else {
        code.to_string()
    }
}

/// A question's title, its words, and the field's name where something is typed here.
pub fn prompt_words(p: &Prompt, name: &str) -> (String, String, Option<&'static str>) {
    match p {
        Prompt::Confirm { code, .. } => (
            spaced(code),
            format!("Pair only if {name} shows this same code. If it shows another, or none, choose Cancel."),
            None,
        ),
        Prompt::TypeOnDevice { code, typed, .. } => (
            spaced(code),
            if *typed == 0 {
                format!("Type this code on {name}, then press Enter on it.")
            } else {
                format!("Type this code on {name}, then press Enter on it. {typed} typed so far.")
            },
            None,
        ),
        Prompt::EnterPin { .. } => (
            format!("{name} asks for its PIN"),
            "An older device has a fixed one: often 0000 or 1234, or printed in its instructions.".into(),
            Some("PIN"),
        ),
        Prompt::EnterCode { .. } => {
            (format!("{name} shows a code"), "Type the six digits it shows.".into(), Some("Code"))
        }
        Prompt::Allow { .. } => (
            format!("Pair with {name}?"),
            "This device has no way to show a code, so there is nothing to compare. Pair only if you just put it in its pairing mode.".into(),
            None,
        ),
    }
}

/// The answer Pair gives to a question, from what is typed; None while that is not an answer yet.
pub fn answer_for(p: &Prompt, typed: &str) -> Option<Answer> {
    let t = typed.trim();
    match p {
        Prompt::Confirm { .. } | Prompt::Allow { .. } => Some(Answer::Yes),
        Prompt::TypeOnDevice { .. } => None,
        Prompt::EnterPin { .. } => (!t.is_empty() && t.is_ascii()).then(|| Answer::Pin(t.to_string())),
        Prompt::EnterCode { .. } => {
            let digits: String = t.chars().filter(|c| !c.is_whitespace()).collect();
            (!digits.is_empty() && digits.len() <= 6 && digits.bytes().all(|b| b.is_ascii_digit()))
                .then(|| digits.parse().ok().map(Answer::Code))
                .flatten()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_bluetooth::Kind;
    use vergence_dm::bluetooth::Radio;

    #[test]
    fn a_dongle_pulled_or_put_back_changes_the_adapters() {
        let with = |paths: &[&str]| State {
            adapters: paths
                .iter()
                .map(|p| vergence_bluetooth::Adapter { path: p.to_string(), ..Default::default() })
                .collect(),
            devices: Vec::new(),
        };
        let one = with(&["/org/bluez/hci0"]);
        let mut scanning = with(&["/org/bluez/hci0"]);
        scanning.adapters[0].discovering = true;
        assert!(adapters_changed(&one, &with(&[])), "pulled");
        assert!(adapters_changed(&with(&[]), &with(&["/org/bluez/hci1"])), "put back");
        assert!(adapters_changed(&one, &with(&["/org/bluez/hci1"])), "another in its place");
        assert!(!adapters_changed(&one, &scanning), "the same adapter, only looking");
        assert!(!adapters_changed(&with(&[]), &with(&[])));
    }

    #[test]
    fn the_words_under_the_switch() {
        let on = Some(Radio { off: false, held_off: false });
        let off = Some(Radio { off: true, held_off: false });
        let held = Some(Radio { off: false, held_off: true });
        assert_eq!(bluetooth_words(None, on), "On.");
        assert_eq!(bluetooth_words(None, off), "Off.");
        assert_eq!(bluetooth_words(Some(true), on), "On.");
        assert_eq!(bluetooth_words(Some(false), off), "Off.");
        // Asked, and the server has not got to it yet.
        assert_eq!(bluetooth_words(Some(false), on), "Turning off…");
        assert_eq!(bluetooth_words(Some(true), off), "Turning on…");
        assert_eq!(bluetooth_words(Some(true), held), "Off: turned off by the computer's own switch or key.");
        assert_eq!(bluetooth_words(Some(false), held), "Off.");
        assert_eq!(bluetooth_words(None, None), "This computer has no Bluetooth radio.");
    }

    #[test]
    fn a_devices_line() {
        let mut d = Device { kind: Kind::Headphones, connected: true, battery: Some(72), ..Default::default() };
        assert_eq!(device_words(&d, true), "Headphones. Connected, battery 72%.");
        d.connected = false;
        d.battery = None;
        d.kind = Kind::Mouse;
        assert_eq!(device_words(&d, true), "Mouse. Not connected.");
        // A speaker the computer has no way to play to: said, not left as a puzzle.
        d.kind = Kind::Speaker;
        assert!(device_words(&d, false).starts_with("Speaker. Not connected: this computer's sound service"));
        d.connected = true;
        assert_eq!(device_words(&d, false), "Speaker. Connected.");
    }

    #[test]
    fn a_devices_gauge_only_while_connected() {
        let mut d = Device { kind: Kind::Mouse, connected: true, battery: Some(55), ..Default::default() };
        assert_eq!(gauge_of(&d), Some(55));
        d.connected = false;
        assert_eq!(gauge_of(&d), None, "a level kept from before would read as now");
        d.connected = true;
        d.battery = None;
        assert_eq!(gauge_of(&d), None, "no level reported: nothing drawn");
    }

    #[test]
    fn the_questions_in_words_and_their_answers() {
        let dev = String::from("/org/bluez/hci0/dev_x");
        let confirm = Prompt::Confirm { device: dev.clone(), code: "048213".into() };
        let (title, what, input) = prompt_words(&confirm, "Keys");
        assert_eq!((title.as_str(), input), ("048 213", None));
        assert!(what.contains("Keys shows this same code"));
        assert_eq!(answer_for(&confirm, ""), Some(Answer::Yes));

        let typing = Prompt::TypeOnDevice { device: dev.clone(), code: "123456".into(), typed: 2 };
        assert!(prompt_words(&typing, "Keys").1.ends_with("2 typed so far."));
        assert_eq!(answer_for(&typing, "anything"), None);
        // An older device's PIN shown to type is not six digits: left as it is.
        assert_eq!(spaced("0000"), "0000");

        let pin = Prompt::EnterPin { device: dev.clone() };
        assert_eq!(prompt_words(&pin, "Old Mouse").2, Some("PIN"));
        assert_eq!(answer_for(&pin, " 0000 "), Some(Answer::Pin("0000".into())));
        assert_eq!(answer_for(&pin, "  "), None);

        let code = Prompt::EnterCode { device: dev.clone() };
        assert_eq!(answer_for(&code, "048 213"), Some(Answer::Code(48213)));
        assert_eq!(answer_for(&code, "12a"), None);
        assert_eq!(answer_for(&code, "1234567"), None);
        assert_eq!(answer_for(&Prompt::Allow { device: dev }, ""), Some(Answer::Yes));
    }
}
