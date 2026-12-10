//! Vergence's Bluetooth devices: what BlueZ knows, and asking it to pair, connect and forget.
//!
//! Bluetooth, step 2. The radio's switch is vergence-dm's bluetooth.rs (step 1); this is the
//! devices. BlueZ's `bluetoothd` is a system daemon we do not link (docs/borrowed-review.md):
//! it holds the keys, keeps the links and gives the kernel the mice and keyboards, so a paired
//! one works at the login screen too. We speak its documented D-Bus interfaces with our own
//! D-Bus (vergence-dbus) on the system bus, as vergence-media speaks udisks2's.
//!
//! - [`State`], [`Adapter`], [`Device`]: the machine's adapters and the devices known or in
//!   range, read from `GetManagedObjects` ([`parse`]).
//! - [`run`]: one thread's whole conversation with BlueZ. [`Command`]s go in, [`Event`]s come
//!   out. It registers our pairing agent ([`agent`]) on the same connection, since BlueZ asks
//!   the agent of whoever called `Pair`; so no call here waits for its reply (a question for the
//!   agent arrives in the middle of `Pair`): calls are sent, and replies, signals and questions
//!   are taken as they come.
//! - [`Prompt`] and [`Answer`]: a pairing question for the person, and what they said.
//!
//! Used for the settings app's Bluetooth page, and only while that page is open: there is no
//! agent otherwise, so a device that asks to pair when nobody is looking is refused by BlueZ.
//!
//! Who runs it: root's vdm-bluetooth ([`helper`]), for the people at the machine. Pairing, the
//! agent, looking for devices and forgetting them are root's alone under Vergence's D-Bus
//! policy (BlueZ's own lets any local account, one logged in over the network too, pair a
//! keyboard that then types into the session on the screen). The page runs
//! [`helper::through_vdm`] instead, the same [`Command`]s and [`Event`]s as lines ([`wire`]).
//!
//! Start reading: [`parse`], then [`run`], then [`agent`], then [`helper`].
//!
//! Rules: everything BlueZ sends is untrusted (a device chooses its own name: it is cut to
//! [`NAME_MOST`] characters and its control characters dropped before anyone sees it). No
//! timer while nothing is asked: the thread waits on the bus.

pub mod agent;
pub mod helper;
pub mod wire;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use vergence_dbus::client::{Client, lookup};
use vergence_dbus::{Message, Value, message};

pub use agent::{Answer, Prompt};

pub const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const OBJECTS: &str = "org.freedesktop.DBus.ObjectManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// The most of a device's name that is kept.
pub const NAME_MOST: usize = 64;
/// How long the thread waits on the bus before looking for a command.
const WAIT: Duration = Duration::from_millis(250);
/// Signals come in bursts (a scan reports every device's strength over and over): the state is
/// read again no more often than this.
const SETTLE: Duration = Duration::from_millis(400);

/// What kind of thing a device is, from the icon name BlueZ works out of its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    Mouse,
    Keyboard,
    Headphones,
    Speaker,
    Phone,
    Computer,
    Controller,
    #[default]
    Other,
}

impl Kind {
    pub fn from_icon(icon: &str) -> Kind {
        match icon {
            "input-mouse" | "input-tablet" => Kind::Mouse,
            "input-keyboard" => Kind::Keyboard,
            "audio-headset" | "audio-headphones" => Kind::Headphones,
            "audio-card" | "audio-speakers" => Kind::Speaker,
            "phone" => Kind::Phone,
            "computer" => Kind::Computer,
            "input-gaming" => Kind::Controller,
            _ => Kind::Other,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Kind::Mouse => "Mouse",
            Kind::Keyboard => "Keyboard",
            Kind::Headphones => "Headphones",
            Kind::Speaker => "Speaker",
            Kind::Phone => "Phone",
            Kind::Computer => "Computer",
            Kind::Controller => "Game controller",
            Kind::Other => "Device",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Adapter {
    pub path: String,
    pub address: String,
    pub name: String,
    pub powered: bool,
    pub discovering: bool,
    /// Something on this computer offers to send sound (PipeWire's BlueZ plugin registers
    /// "Audio Source"): without it a speaker pairs, connects, finds nothing to use and goes.
    pub sends_sound: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Device {
    pub path: String,
    /// Its adapter's path.
    pub adapter: String,
    pub address: String,
    /// The name to show: the one given here, else the device's own, else its address.
    pub name: String,
    /// The device said a name (one in range that has not is only an address, and is not listed).
    pub named: bool,
    pub kind: Kind,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    /// Its signal while in range and being looked for (dBm, nearer 0 is stronger).
    pub rssi: Option<i16>,
    /// Its battery's charge, where it says.
    pub battery: Option<u8>,
    /// It takes sound (it offers "Audio Sink", a headset or hands-free service).
    pub takes_sound: bool,
}

/// Everything BlueZ has, in the order it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct State {
    pub adapters: Vec<Adapter>,
    /// Paired ones first (connected before not, then by name), then those in range (strongest first).
    pub devices: Vec<Device>,
}

impl State {
    pub fn device(&self, path: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.path == path)
    }

    /// Some adapter is on.
    pub fn powered(&self) -> bool {
        self.adapters.iter().any(|a| a.powered)
    }

    /// Whether this computer can play to `d`: true for anything that is not for sound.
    pub fn can_use(&self, d: &Device) -> bool {
        !d.takes_sound || self.adapters.iter().any(|a| a.path == d.adapter && a.sends_sound)
    }

    pub fn discovering(&self) -> bool {
        self.adapters.iter().any(|a| a.discovering)
    }

    /// The devices paired with this machine.
    pub fn mine(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|d| d.paired)
    }

    /// The devices in range that could be paired: named, and not ours already.
    pub fn nearby(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|d| !d.paired && d.named && d.rssi.is_some())
    }

    /// Those of them that say what they are (a mouse, a keyboard, headphones, a phone): what
    /// a person is looking for when they pair something with a computer.
    pub fn nearby_known(&self) -> impl Iterator<Item = &Device> {
        self.nearby().filter(|d| d.kind != Kind::Other)
    }

    /// The rest: whatever else is in range and says a name but not a kind. In a house that is
    /// mostly sensors, beacons, light bulbs and battery monitors, announcing themselves all
    /// day and not for pairing with a computer; a device that is, and says no kind, is here too.
    pub fn nearby_other(&self) -> impl Iterator<Item = &Device> {
        self.nearby().filter(|d| d.kind == Kind::Other)
    }
}

/// Text from a device or the daemon, made safe to show: no control characters, not long.
pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(NAME_MOST).collect::<String>().trim().to_string()
}

fn text(dict: &Value, key: &str) -> Option<String> {
    lookup(dict, key).and_then(Value::as_str).map(clean).filter(|s| !s.is_empty())
}

/// Whether the `UUIDs` of an adapter or device hold one of these services, by the 16-bit
/// number in a Bluetooth base UUID ("0000110a-0000-1000-8000-00805f9b34fb" is 0x110a).
fn offers(dict: &Value, services: &[u16]) -> bool {
    let Some(Value::Array(_, uuids)) = lookup(dict, "UUIDs") else { return false };
    uuids.iter().filter_map(Value::as_str).any(|u| {
        u.len() == 36
            && u[8..].eq_ignore_ascii_case("-0000-1000-8000-00805f9b34fb")
            && u.starts_with("0000")
            && u16::from_str_radix(&u[4..8], 16).is_ok_and(|n| services.contains(&n))
    })
}

/// Audio Source: what a computer registers to send sound.
const AUDIO_SOURCE: u16 = 0x110a;
/// Audio Sink, Headset, Hands-Free: what a speaker or headset offers.
const TAKES_SOUND: [u16; 3] = [0x110b, 0x1108, 0x111e];

fn flag(dict: &Value, key: &str) -> bool {
    matches!(lookup(dict, key), Some(Value::Bool(true)))
}

/// `GetManagedObjects`' reply as (path, its interfaces' properties) pairs.
pub fn objects(reply: &Message) -> Result<Vec<(String, Value)>, String> {
    let args = reply.args().map_err(|e| format!("{e:?}"))?;
    let Some(Value::Array(_, items)) = args.into_iter().next() else { return Err("BlueZ gave no objects".into()) };
    Ok(items
        .into_iter()
        .filter_map(|e| match e {
            Value::Entry(k, v) => match *k {
                Value::Path(p) => Some((p, *v)),
                _ => None,
            },
            _ => None,
        })
        .collect())
}

/// The adapters and devices among BlueZ's objects.
pub fn parse(objects: &[(String, Value)]) -> State {
    let mut state = State::default();
    for (path, ifaces) in objects {
        if let Some(a) = lookup(ifaces, ADAPTER) {
            let address = text(a, "Address").unwrap_or_default();
            state.adapters.push(Adapter {
                path: path.clone(),
                name: text(a, "Alias").or_else(|| text(a, "Name")).unwrap_or_else(|| address.clone()),
                address,
                powered: flag(a, "Powered"),
                discovering: flag(a, "Discovering"),
                sends_sound: offers(a, &[AUDIO_SOURCE]),
            });
        }
        if let Some(d) = lookup(ifaces, DEVICE) {
            let address = text(d, "Address").unwrap_or_default();
            let own = text(d, "Name");
            state.devices.push(Device {
                path: path.clone(),
                adapter: lookup(d, "Adapter").and_then(Value::as_str).unwrap_or_default().to_string(),
                name: text(d, "Alias").or_else(|| own.clone()).unwrap_or_else(|| address.clone()),
                named: own.is_some(),
                address,
                kind: Kind::from_icon(lookup(d, "Icon").and_then(Value::as_str).unwrap_or_default()),
                paired: flag(d, "Paired"),
                trusted: flag(d, "Trusted"),
                connected: flag(d, "Connected"),
                rssi: match lookup(d, "RSSI") {
                    Some(Value::I16(v)) => Some(*v),
                    _ => None,
                },
                battery: match lookup(ifaces, BATTERY).and_then(|b| lookup(b, "Percentage")) {
                    Some(Value::Byte(p)) => Some((*p).min(100)),
                    _ => None,
                },
                takes_sound: offers(d, &TAKES_SOUND),
            });
        }
    }
    state.adapters.sort_by(|a, b| a.path.cmp(&b.path));
    state.devices.sort_by(|a, b| {
        (!a.paired, !a.connected)
            .cmp(&(!b.paired, !b.connected))
            .then_with(|| if a.paired { std::cmp::Ordering::Equal } else { b.rssi.cmp(&a.rssi) })
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.path.cmp(&b.path))
    });
    state
}

/// Why there is nothing to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// No system bus to ask on.
    NoBus(String),
    /// The bus is there and `bluetoothd` is not on it (not installed, or its service not on).
    NoDaemon,
    /// The conversation broke off.
    Lost(String),
    /// vdm's helper, which asks BlueZ for the people at the machine, could not be reached.
    NoHelper(String),
    /// The helper will not ask for this account: it has no session at the machine.
    Refused,
    /// The helper has as many conversations as it takes at once.
    Busy,
}

impl Problem {
    /// (what, what to do), for the page.
    pub fn words(&self) -> (String, String) {
        match self {
            Problem::NoBus(e) => ("Bluetooth devices cannot be shown".into(), format!("The system's message bus could not be reached ({e}).")),
            Problem::NoDaemon => (
                "The Bluetooth service is not running".into(),
                "Devices are paired and connected by the system's Bluetooth service (BlueZ's bluetoothd), which is not running. An administrator turns it on by running vergence-setup in a terminal (as root, or with sudo); then open this page again.".into(),
            ),
            Problem::Lost(e) => ("The Bluetooth service stopped answering".into(), format!("{e}. Open this page again to try once more.")),
            Problem::NoHelper(e) => (
                "Bluetooth devices cannot be set up here".into(),
                format!("Vergence's login service (vdm) pairs and connects devices for the people at this computer, and its Bluetooth helper could not be reached ({e})."),
            ),
            Problem::Refused => (
                "Bluetooth devices cannot be set up from here".into(),
                "Only someone logged in at this computer can pair, connect or forget its Bluetooth devices.".into(),
            ),
            Problem::Busy => (
                "Bluetooth devices are being set up elsewhere".into(),
                "Too many settings windows have this page open. Close one, then open this page again.".into(),
            ),
        }
    }
}

/// What was asked of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Pair,
    Connect,
    Disconnect,
    Forget,
}

/// What the page asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Look for devices in range, or stop looking.
    Scan(bool),
    /// By the device's path.
    Pair(String),
    /// Give up the pairing under way with this device.
    CancelPair(String),
    Connect(String),
    Disconnect(String),
    Forget(String),
    /// The person's answer to the [`Prompt`] showing.
    Answer(Answer),
}

/// What the page is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    State(State),
    Problem(Problem),
    /// A pairing question to put to the person.
    Ask(Prompt),
    /// The question is over (answered, or the device gave up).
    AskOver,
    /// Something asked of a device finished: Err holds words for the person.
    Done {
        op: Op,
        device: String,
        result: Result<(), String>,
    },
}

/// BlueZ's error names in words for the person.
pub fn error_words(name: &str, text: &str) -> String {
    let short = name.rsplit('.').next().unwrap_or(name);
    match short {
        "AuthenticationFailed" => "The codes did not match, or the device refused.".into(),
        "AuthenticationCanceled" | "AuthenticationRejected" => "Pairing was canceled.".into(),
        "AuthenticationTimeout" => "The device did not answer in time.".into(),
        "ConnectionAttemptFailed" => "The device could not be reached. Is it on, near, and ready to pair?".into(),
        "AlreadyExists" => "It is paired already.".into(),
        "AlreadyConnected" => "It is connected already.".into(),
        "NotReady" => "Bluetooth is off.".into(),
        "InProgress" => "It is busy with the last thing asked. Try again in a moment.".into(),
        "DoesNotExist" | "UnknownObject" => "The device is no longer in range.".into(),
        "NotAvailable" | "NotSupported" => "The device does not offer anything this computer can use.".into(),
        "NoReply" | "Timeout" | "TimedOut" => "The Bluetooth service did not answer in time.".into(),
        "ServiceUnknown" | "NameHasNoOwner" => "The Bluetooth service is not running.".into(),
        _ => {
            let t = clean(text);
            if t.is_empty() { format!("It did not work ({short}).") } else { format!("It did not work: {t}.") }
        }
    }
}

fn error_of(m: &Message) -> String {
    let text = m.args().ok().and_then(|a| a.first().and_then(|v| v.as_str().map(str::to_string))).unwrap_or_default();
    error_words(m.error_name.as_deref().unwrap_or("error"), &text)
}

/// Whether the first call's error says bluetoothd is not there to be asked, rather than
/// that it went wrong: nobody owns its name, or the bus tried to start it for us and could
/// not. (BlueZ ships a file that lets the bus start it; asked as root, as the helper asks,
/// the bus tries, and where the service is not set up that fails with one of the bus's
/// `Spawn` errors instead of saying the name has no owner.)
fn daemon_gone(error: &str) -> bool {
    ["ServiceUnknown", "NameHasNoOwner", "no reply", "DBus.Error.Spawn.", "ServiceNotFound"]
        .iter()
        .any(|sign| error.contains(sign))
}

/// What a reply we wait for is the reply to.
enum Pending {
    Objects,
    Op(Op, String),
    /// Nothing to tell anyone (a scan started, a device trusted).
    Quiet,
}

fn device_call(path: &str, member: &str) -> Message {
    Message::method_call(BLUEZ, path, DEVICE, member, &[])
}

fn set_trusted(path: &str) -> Message {
    Message::method_call(
        BLUEZ,
        path,
        PROPERTIES,
        "Set",
        &[Value::Str(DEVICE.into()), Value::Str("Trusted".into()), Value::Variant(Box::new(Value::Bool(true)))],
    )
}

/// The whole conversation with BlueZ, on the calling thread, until `events` returns false (the
/// page went) or the commands' sender is dropped. Looks for devices only while asked to, and
/// stops looking when it ends.
pub fn run(commands: Receiver<Command>, mut events: impl FnMut(Event) -> bool) {
    let mut c = match Client::system() {
        Ok(c) => c,
        Err(e) => {
            events(Event::Problem(Problem::NoBus(e.to_string())));
            return;
        }
    };
    let ask_objects = || Message::method_call(BLUEZ, "/", OBJECTS, "GetManagedObjects", &[]);
    // The first look waits for its answer: nothing else is under way yet, and it says
    // whether the daemon is there at all.
    let mut state =
        match c.call(ask_objects(), Duration::from_secs(5)).map_err(|e| e.to_string()).and_then(|r| objects(&r)) {
            Ok(o) => parse(&o),
            Err(e) => {
                events(Event::Problem(if daemon_gone(&e) { Problem::NoDaemon } else { Problem::Lost(e) }));
                return;
            }
        };
    if let Err(e) = c.add_match(&format!("type='signal',sender='{BLUEZ}'")) {
        events(Event::Problem(Problem::Lost(e.to_string())));
        return;
    }
    // Our agent, for the pairings asked from here (not the default agent: a device that asks
    // by itself while this page is shut gets no answer from us).
    let registered = c.call(
        Message::method_call(
            BLUEZ,
            "/org/bluez",
            "org.bluez.AgentManager1",
            "RegisterAgent",
            &[Value::Path(agent::PATH.into()), Value::Str(agent::CAPABILITY.into())],
        ),
        Duration::from_secs(5),
    );
    if let Err(e) = registered {
        events(Event::Problem(Problem::Lost(format!("the pairing agent was refused: {e}"))));
        return;
    }
    if !events(Event::State(state.clone())) {
        return;
    }
    let mut pending: HashMap<u32, Pending> = HashMap::new();
    let mut asking: Option<agent::Question> = None;
    // The device being paired from here: its questions are ours to answer.
    let mut pairing: Option<String> = None;
    let mut scanning = false;
    let mut dirty: Option<Instant> = None;
    let mut reading = false;
    let scan = |c: &mut Client, state: &State, pending: &mut HashMap<u32, Pending>, on: bool| {
        for a in state.adapters.iter().filter(|a| a.powered) {
            let m =
                Message::method_call(BLUEZ, &a.path, ADAPTER, if on { "StartDiscovery" } else { "StopDiscovery" }, &[]);
            if let Ok(n) = c.send(m) {
                pending.insert(n, Pending::Quiet);
            }
        }
    };
    'talk: loop {
        loop {
            match commands.try_recv() {
                Ok(Command::Scan(on)) => {
                    scanning = on;
                    scan(&mut c, &state, &mut pending, on);
                }
                Ok(Command::Pair(path)) => {
                    pairing = Some(path.clone());
                    if let Ok(n) = c.send(device_call(&path, "Pair")) {
                        pending.insert(n, Pending::Op(Op::Pair, path));
                    }
                }
                Ok(Command::CancelPair(path)) => {
                    // A question still open is refused, and BlueZ told to stop: Pair then
                    // comes back as canceled, which is what ends it here.
                    if let Some(q) = asking.take() {
                        let _ = agent::answer(&mut c, &q, &Answer::No);
                    }
                    if let Ok(n) = c.send(device_call(&path, "CancelPairing")) {
                        pending.insert(n, Pending::Quiet);
                    }
                }
                Ok(Command::Connect(path)) => {
                    if let Ok(n) = c.send(device_call(&path, "Connect")) {
                        pending.insert(n, Pending::Op(Op::Connect, path));
                    }
                }
                Ok(Command::Disconnect(path)) => {
                    if let Ok(n) = c.send(device_call(&path, "Disconnect")) {
                        pending.insert(n, Pending::Op(Op::Disconnect, path));
                    }
                }
                Ok(Command::Forget(path)) => {
                    let adapter = state.device(&path).map(|d| d.adapter.clone()).unwrap_or_default();
                    let m =
                        Message::method_call(BLUEZ, &adapter, ADAPTER, "RemoveDevice", &[Value::Path(path.clone())]);
                    if let Ok(n) = c.send(m) {
                        pending.insert(n, Pending::Op(Op::Forget, path));
                    }
                }
                Ok(Command::Answer(answer)) => {
                    if let Some(q) = asking.take() {
                        let _ = agent::answer(&mut c, &q, &answer);
                        if !events(Event::AskOver) {
                            break 'talk;
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break 'talk,
            }
        }
        // Read again once the signals have settled, one reading at a time.
        if !reading && dirty.is_some_and(|since| since.elapsed() >= SETTLE) {
            dirty = None;
            if let Ok(n) = c.send(ask_objects()) {
                pending.insert(n, Pending::Objects);
                reading = true;
            }
        }
        let m = match c.next_incoming(WAIT) {
            Ok(Some(m)) => m,
            Ok(None) => continue,
            Err(e) => {
                events(Event::Problem(Problem::Lost(e.to_string())));
                break;
            }
        };
        let go_on = match m.kind {
            message::SIGNAL => {
                dirty.get_or_insert_with(Instant::now);
                true
            }
            message::METHOD_CALL => match agent::question(&m) {
                // A service a device wants to use: ours to allow for the one being paired
                // from here and for those trusted already; anyone else is refused.
                agent::Asked::Service(device) => {
                    let ours =
                        pairing.as_deref() == Some(device.as_str()) || state.device(&device).is_some_and(|d| d.trusted);
                    let _ =
                        if ours { c.reply(&m, &[]) } else { c.reply_error(&m, agent::REJECTED, "not asked for here") };
                    true
                }
                agent::Asked::Question(prompt) if pairing.as_deref() != Some(prompt.device()) => {
                    // Not a pairing begun here: nobody at this page asked for it.
                    let _ = c.reply_error(&m, agent::REJECTED, "not asked for here");
                    true
                }
                agent::Asked::Question(prompt) => {
                    // Only shown to the person, or waiting on them.
                    if prompt.waits() {
                        asking = Some(agent::Question { call: m, prompt: prompt.clone() });
                    } else {
                        let _ = c.reply(&m, &[]);
                    }
                    events(Event::Ask(prompt))
                }
                agent::Asked::Over => {
                    let _ = c.reply(&m, &[]);
                    asking = None;
                    events(Event::AskOver)
                }
                agent::Asked::NotOurs => {
                    let _ =
                        c.reply_error(&m, "org.freedesktop.DBus.Error.UnknownMethod", "not something this agent does");
                    true
                }
            },
            message::METHOD_RETURN | message::ERROR => match m.reply_serial.and_then(|n| pending.remove(&n)) {
                Some(Pending::Objects) => {
                    reading = false;
                    match (m.kind == message::METHOD_RETURN).then(|| objects(&m)) {
                        Some(Ok(o)) => {
                            let new = parse(&o);
                            // An adapter that came on while we were looking is looked on too.
                            if scanning && new.adapters.iter().any(|a| a.powered && !a.discovering) {
                                scan(&mut c, &new, &mut pending, true);
                            }
                            if new != state {
                                state = new;
                                events(Event::State(state.clone()))
                            } else {
                                true
                            }
                        }
                        _ => {
                            events(Event::Problem(Problem::Lost(error_of(&m))));
                            false
                        }
                    }
                }
                Some(Pending::Op(op, device)) => {
                    let result = if m.kind == message::ERROR { Err(error_of(&m)) } else { Ok(()) };
                    if op == Op::Pair {
                        pairing = None;
                        if asking.take().is_some() && !events(Event::AskOver) {
                            break 'talk;
                        }
                        // Paired: trusted, so it comes back by itself, and connected now.
                        if result.is_ok() {
                            for call in [set_trusted(&device), device_call(&device, "Connect")] {
                                if let Ok(n) = c.send(call) {
                                    pending.insert(n, Pending::Quiet);
                                }
                            }
                        }
                    }
                    dirty.get_or_insert_with(Instant::now);
                    events(Event::Done { op, device, result })
                }
                Some(Pending::Quiet) | None => true,
            },
            _ => true,
        };
        if !go_on {
            break;
        }
    }
    // Leaving: no question left hanging, no radio left looking, no agent left behind.
    if let Some(q) = asking.take() {
        let _ = agent::answer(&mut c, &q, &Answer::No);
    }
    if scanning {
        scan(&mut c, &state, &mut pending, false);
    }
    let _ = c.send(Message::method_call(
        BLUEZ,
        "/org/bluez",
        "org.bluez.AgentManager1",
        "UnregisterAgent",
        &[Value::Path(agent::PATH.into())],
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, v: Value) -> Value {
        Value::Entry(Box::new(Value::Str(key.into())), Box::new(Value::Variant(Box::new(v))))
    }

    fn props(items: Vec<Value>) -> Value {
        Value::Array("{sv}".into(), items)
    }

    fn object(ifaces: Vec<(&str, Value)>) -> Value {
        Value::Array(
            "{sa{sv}}".into(),
            ifaces.into_iter().map(|(n, p)| Value::Entry(Box::new(Value::Str(n.into())), Box::new(p))).collect(),
        )
    }

    fn s(t: &str) -> Value {
        Value::Str(t.into())
    }

    fn device(name: Option<&str>, icon: &str, paired: bool, connected: bool, rssi: Option<i16>) -> Value {
        let mut p = vec![
            entry("Address", s("AA:BB:CC:00:11:22")),
            entry("Adapter", Value::Path("/org/bluez/hci0".into())),
            entry("Icon", s(icon)),
            entry("Paired", Value::Bool(paired)),
            entry("Trusted", Value::Bool(paired)),
            entry("Connected", Value::Bool(connected)),
        ];
        if let Some(n) = name {
            p.push(entry("Name", s(n)));
            p.push(entry("Alias", s(n)));
        } else {
            p.push(entry("Alias", s("AA-BB-CC-00-11-22")));
        }
        if let Some(r) = rssi {
            p.push(entry("RSSI", Value::I16(r)));
        }
        props(p)
    }

    fn machine() -> Vec<(String, Value)> {
        let adapter = props(vec![
            entry("Address", s("00:11:22:33:44:55")),
            entry("Alias", s("Hubble")),
            entry("Powered", Value::Bool(true)),
            entry("Discovering", Value::Bool(true)),
        ]);
        let battery = props(vec![entry("Percentage", Value::Byte(72))]);
        vec![
            ("/org/bluez".into(), object(vec![("org.bluez.AgentManager1", props(vec![]))])),
            ("/org/bluez/hci0".into(), object(vec![(ADAPTER, adapter)])),
            (
                "/org/bluez/hci0/dev_far".into(),
                object(vec![(DEVICE, device(Some("Far Speaker"), "audio-card", false, false, Some(-80)))]),
            ),
            (
                "/org/bluez/hci0/dev_near".into(),
                object(vec![(DEVICE, device(Some("Near Keys"), "input-keyboard", false, false, Some(-40)))]),
            ),
            ("/org/bluez/hci0/dev_anon".into(), object(vec![(DEVICE, device(None, "", false, false, Some(-30)))])),
            (
                "/org/bluez/hci0/dev_old".into(),
                object(vec![(DEVICE, device(Some("Old Mouse"), "input-mouse", true, false, None))]),
            ),
            (
                "/org/bluez/hci0/dev_ears".into(),
                object(vec![(DEVICE, device(Some("Ears"), "audio-headset", true, true, None)), (BATTERY, battery)]),
            ),
        ]
    }

    #[test]
    fn the_machine_as_bluez_tells_it() {
        let st = parse(&machine());
        assert_eq!(st.adapters.len(), 1);
        assert_eq!((st.adapters[0].name.as_str(), st.powered(), st.discovering()), ("Hubble", true, true));
        // Ours first, the connected one before the other; then those in range, strongest first.
        let order: Vec<&str> = st.devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(order, vec!["Ears", "Old Mouse", "AA-BB-CC-00-11-22", "Near Keys", "Far Speaker"]);
        let ears = st.device("/org/bluez/hci0/dev_ears").unwrap();
        assert_eq!((ears.kind, ears.connected, ears.trusted, ears.battery), (Kind::Headphones, true, true, Some(72)));
        assert_eq!(ears.adapter, "/org/bluez/hci0");
        assert_eq!(st.mine().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Ears", "Old Mouse"]);
        // One that has said no name is not offered for pairing.
        assert_eq!(st.nearby().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Near Keys", "Far Speaker"]);
        // A battery monitor announcing itself says a name and no kind: in range, and apart
        // from what a person pairs with a computer.
        let mut house = machine();
        house.push((
            "/org/bluez/hci0/dev_shunt".into(),
            object(vec![(DEVICE, device(Some("SmartShunt HQ1"), "", false, false, Some(-35)))]),
        ));
        let st = parse(&house);
        assert_eq!(st.nearby().count(), 3);
        assert_eq!(st.nearby_known().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Near Keys", "Far Speaker"]);
        assert_eq!(st.nearby_other().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["SmartShunt HQ1"]);
        assert_eq!(parse(&[]), State::default());
    }

    #[test]
    fn sound_needs_both_ends() {
        let uuids = |list: &[&str]| entry("UUIDs", Value::strings(list.iter().copied()));
        let adapter =
            |list: &[&str]| props(vec![entry("Address", s("00:11")), entry("Powered", Value::Bool(true)), uuids(list)]);
        let speaker = props(vec![
            entry("Address", s("AA:BB")),
            entry("Adapter", Value::Path("/org/bluez/hci0".into())),
            entry("Name", s("Speaker")),
            entry("Paired", Value::Bool(true)),
            uuids(&["0000110B-0000-1000-8000-00805F9B34FB", "0000110e-0000-1000-8000-00805f9b34fb"]),
        ]);
        let mouse = props(vec![
            entry("Address", s("CC:DD")),
            entry("Adapter", Value::Path("/org/bluez/hci0".into())),
            entry("Name", s("Mouse")),
            entry("Paired", Value::Bool(true)),
            uuids(&["00001124-0000-1000-8000-00805f9b34fb", "not-a-uuid", "0000110b-1234-1000-8000-00805f9b34fb"]),
        ]);
        let machine = |a: Value| {
            parse(&[
                ("/org/bluez/hci0".into(), object(vec![(ADAPTER, a)])),
                ("/org/bluez/hci0/dev_s".into(), object(vec![(DEVICE, speaker.clone())])),
                ("/org/bluez/hci0/dev_m".into(), object(vec![(DEVICE, mouse.clone())])),
            ])
        };
        // The sound server's plugin not loaded: the computer offers nothing to send sound with.
        let quiet = machine(adapter(&["00001800-0000-1000-8000-00805f9b34fb"]));
        let (sp, mo) = (quiet.device("/org/bluez/hci0/dev_s").unwrap(), quiet.device("/org/bluez/hci0/dev_m").unwrap());
        assert!(sp.takes_sound && !mo.takes_sound);
        assert!(!quiet.can_use(sp) && quiet.can_use(mo));
        let loud = machine(adapter(&["0000110a-0000-1000-8000-00805f9b34fb"]));
        assert!(loud.can_use(loud.device("/org/bluez/hci0/dev_s").unwrap()));
    }

    #[test]
    fn a_devices_own_words_are_made_safe() {
        assert_eq!(clean("  Nice\u{7}\nName\u{1b}[31m  "), "NiceName[31m");
        assert_eq!(clean(&"x".repeat(500)).len(), NAME_MOST);
        let evil =
            props(vec![entry("Address", s("AA:BB")), entry("Name", s("\u{1b}\u{0}")), entry("RSSI", Value::I16(-50))]);
        let st = parse(&[("/org/bluez/hci0/dev_x".into(), object(vec![(DEVICE, evil)]))]);
        // Nothing left of its name: its address stands in, and it is not counted as named.
        assert_eq!((st.devices[0].name.as_str(), st.devices[0].named), ("AA:BB", false));
    }

    #[test]
    fn a_service_that_is_not_there_is_told_from_one_that_failed() {
        // As an ordinary account is told; and as root is, when the bus tries to start it and cannot.
        for gone in [
            "org.freedesktop.DBus.Error.ServiceUnknown: The name org.bluez was not provided by any .service files",
            "org.freedesktop.DBus.Error.NameHasNoOwner: Name \"org.bluez\" does not exist",
            "org.freedesktop.DBus.Error.Spawn.ChildExited: Launch helper exited with unknown return code 1",
            "org.freedesktop.DBus.Error.Spawn.ExecFailed: Failed to execute program",
            "no reply",
        ] {
            assert!(daemon_gone(gone), "{gone}");
        }
        for failed in
            ["org.bluez.Error.NotReady: Resource Not Ready", "org.freedesktop.DBus.Error.AccessDenied: no", ""]
        {
            assert!(!daemon_gone(failed), "{failed}");
        }
        assert!(Problem::NoDaemon.words().1.contains("vergence-setup"));
    }

    #[test]
    fn kinds_and_errors_in_words() {
        assert_eq!(Kind::from_icon("input-mouse"), Kind::Mouse);
        assert_eq!(Kind::from_icon("audio-headphones").words(), "Headphones");
        assert_eq!(Kind::from_icon("something-new"), Kind::Other);
        assert_eq!(
            error_words("org.bluez.Error.AuthenticationFailed", "x"),
            "The codes did not match, or the device refused."
        );
        assert_eq!(
            error_words("org.bluez.Error.Failed", "br-connection-page-timeout\n"),
            "It did not work: br-connection-page-timeout."
        );
        assert_eq!(error_words("org.bluez.Error.Odd", ""), "It did not work (Odd).");
        assert_eq!(
            error_words("org.freedesktop.DBus.Error.ServiceUnknown", ""),
            "The Bluetooth service is not running."
        );
    }
}
