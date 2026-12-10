//! The lines between a program and vdm-bluetooth ([`crate::helper`]): [`Command`]s one way,
//! [`Event`]s the other.
//!
//! One line each, its fields apart by tabs. Nothing that is sent holds a tab or a line end:
//! a device's words are cleaned where they are read ([`crate::clean`]) and again here
//! ([`safe`]), and a path is only ever a device's as BlueZ names it ([`device_path`]). The
//! state is several lines, an `adapter` and a `device` each, closed by `state`.
//!
//! The helper is root's and reads what any program at the machine sends: [`command`] takes
//! only the lines [`command_line`] writes, each field in the shape it has there, and a line
//! over [`LINE_MOST`] is not read at all. The other way a program reads what root's helper
//! sent; [`Reader`] is as strict, so the two cannot drift apart unnoticed.
//!
//! Start reading: [`command_line`] and [`command`], then [`event_lines`] and [`Reader`].

use crate::agent::{Answer, Prompt};
use crate::{Adapter, Command, Device, Event, Kind, Op, Problem, State};

/// The longest line taken, either way.
pub const LINE_MOST: usize = 1024;
/// The most adapters and devices in one state: more is not a machine's Bluetooth.
pub const ADAPTERS_MOST: usize = 16;
pub const DEVICES_MOST: usize = 512;

/// Whether `path` is a device as BlueZ names one: `/org/bluez/hci0/dev_AA_BB_CC_00_11_22`.
pub fn device_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/org/bluez/hci") else { return false };
    let Some((n, dev)) = rest.split_once("/dev_") else { return false };
    let number = !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit());
    let pairs: Vec<&str> = dev.split('_').collect();
    number && pairs.len() == 6 && pairs.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// An adapter as BlueZ names one: `/org/bluez/hci0`.
fn adapter_path(path: &str) -> bool {
    path.strip_prefix("/org/bluez/hci")
        .is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Words made safe for a line: no control characters (tabs and line ends among them), not long.
pub fn safe(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(200).collect()
}

fn op_word(op: Op) -> &'static str {
    match op {
        Op::Pair => "pair",
        Op::Connect => "connect",
        Op::Disconnect => "disconnect",
        Op::Forget => "forget",
    }
}

fn op_of(word: &str) -> Option<Op> {
    Some(match word {
        "pair" => Op::Pair,
        "connect" => Op::Connect,
        "disconnect" => Op::Disconnect,
        "forget" => Op::Forget,
        _ => return None,
    })
}

/// A PIN as a device takes one: 1 to 16 printable ASCII characters.
fn pin_ok(pin: &str) -> bool {
    (1..=16).contains(&pin.len()) && pin.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// A command as its line (no line end). None for one that cannot be sent: a path that is not a
/// device's, a PIN no device takes.
pub fn command_line(c: &Command) -> Option<String> {
    let on = |path: &str, word: &str| device_path(path).then(|| format!("{word}\t{path}"));
    match c {
        Command::Scan(true) => Some("scan\ton".into()),
        Command::Scan(false) => Some("scan\toff".into()),
        Command::Pair(p) => on(p, "pair"),
        Command::CancelPair(p) => on(p, "cancel"),
        Command::Connect(p) => on(p, "connect"),
        Command::Disconnect(p) => on(p, "disconnect"),
        Command::Forget(p) => on(p, "forget"),
        Command::Answer(Answer::Yes) => Some("answer\tyes".into()),
        Command::Answer(Answer::No) => Some("answer\tno".into()),
        Command::Answer(Answer::Pin(pin)) => pin_ok(pin).then(|| format!("answer\tpin\t{pin}")),
        Command::Answer(Answer::Code(code)) => (*code <= 999_999).then(|| format!("answer\tcode\t{code}")),
    }
}

/// A line read as a command: only what [`command_line`] writes.
pub fn command(line: &str) -> Option<Command> {
    if line.len() > LINE_MOST {
        return None;
    }
    let f: Vec<&str> = line.split('\t').collect();
    Some(match f.as_slice() {
        ["scan", "on"] => Command::Scan(true),
        ["scan", "off"] => Command::Scan(false),
        ["pair", p] if device_path(p) => Command::Pair(p.to_string()),
        ["cancel", p] if device_path(p) => Command::CancelPair(p.to_string()),
        ["connect", p] if device_path(p) => Command::Connect(p.to_string()),
        ["disconnect", p] if device_path(p) => Command::Disconnect(p.to_string()),
        ["forget", p] if device_path(p) => Command::Forget(p.to_string()),
        ["answer", "yes"] => Command::Answer(Answer::Yes),
        ["answer", "no"] => Command::Answer(Answer::No),
        ["answer", "pin", pin] if pin_ok(pin) => Command::Answer(Answer::Pin(pin.to_string())),
        ["answer", "code", code] if code.len() <= 6 && !code.is_empty() && code.bytes().all(|b| b.is_ascii_digit()) => {
            Command::Answer(Answer::Code(code.parse().ok()?))
        }
        _ => return None,
    })
}

fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Mouse => "mouse",
        Kind::Keyboard => "keyboard",
        Kind::Headphones => "headphones",
        Kind::Speaker => "speaker",
        Kind::Phone => "phone",
        Kind::Computer => "computer",
        Kind::Controller => "controller",
        Kind::Other => "other",
    }
}

fn kind_of(word: &str) -> Option<Kind> {
    Some(match word {
        "mouse" => Kind::Mouse,
        "keyboard" => Kind::Keyboard,
        "headphones" => Kind::Headphones,
        "speaker" => Kind::Speaker,
        "phone" => Kind::Phone,
        "computer" => Kind::Computer,
        "controller" => Kind::Controller,
        "other" => Kind::Other,
        _ => return None,
    })
}

/// Yes or no, as a letter each: `flags(&[true, false])` is "yn".
fn flags(all: &[bool]) -> String {
    all.iter().map(|b| if *b { 'y' } else { 'n' }).collect()
}

fn flags_of<const N: usize>(word: &str) -> Option<[bool; N]> {
    let mut out = [false; N];
    if word.len() != N {
        return None;
    }
    for (i, b) in word.bytes().enumerate() {
        out[i] = match b {
            b'y' => true,
            b'n' => false,
            _ => return None,
        };
    }
    Some(out)
}

fn number<T: std::fmt::Display>(n: Option<T>) -> String {
    n.map_or("-".into(), |n| n.to_string())
}

fn number_of<T: std::str::FromStr>(word: &str) -> Option<Option<T>> {
    if word == "-" { Some(None) } else { word.parse().ok().map(Some) }
}

/// An event as its lines (no line ends). A state is a line for each adapter and device, then
/// `state`; everything else is one line.
pub fn event_lines(e: &Event) -> Vec<String> {
    match e {
        Event::State(s) => {
            let mut out = Vec::with_capacity(s.adapters.len() + s.devices.len() + 1);
            for a in s.adapters.iter().filter(|a| adapter_path(&a.path)).take(ADAPTERS_MOST) {
                out.push(format!(
                    "adapter\t{}\t{}\t{}\t{}",
                    a.path,
                    flags(&[a.powered, a.discovering, a.sends_sound]),
                    safe(&a.address),
                    safe(&a.name)
                ));
            }
            for d in s.devices.iter().filter(|d| device_path(&d.path) && adapter_path(&d.adapter)).take(DEVICES_MOST) {
                out.push(format!(
                    "device\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    d.path,
                    d.adapter,
                    kind_word(d.kind),
                    flags(&[d.named, d.paired, d.trusted, d.connected, d.takes_sound]),
                    number(d.rssi),
                    number(d.battery),
                    safe(&d.address),
                    safe(&d.name)
                ));
            }
            out.push("state".into());
            out
        }
        Event::Problem(p) => vec![match p {
            Problem::NoBus(e) => format!("problem\tno-bus\t{}", safe(e)),
            Problem::NoDaemon => "problem\tno-daemon".into(),
            Problem::Lost(e) => format!("problem\tlost\t{}", safe(e)),
            Problem::NoHelper(e) => format!("problem\tno-helper\t{}", safe(e)),
            Problem::Refused => "problem\trefused".into(),
            Problem::Busy => "problem\tbusy".into(),
        }],
        Event::Ask(p) => vec![match p {
            Prompt::Confirm { device, code } => format!("ask\tconfirm\t{device}\t{}", safe(code)),
            Prompt::TypeOnDevice { device, code, typed } => format!("ask\ttype\t{device}\t{typed}\t{}", safe(code)),
            Prompt::EnterPin { device } => format!("ask\tpin\t{device}"),
            Prompt::EnterCode { device } => format!("ask\tcode\t{device}"),
            Prompt::Allow { device } => format!("ask\tallow\t{device}"),
        }],
        Event::AskOver => vec!["ask-over".into()],
        Event::Done { op, device, result } => vec![match result {
            Ok(()) => format!("done\t{}\t{device}\tok", op_word(*op)),
            Err(why) => format!("done\t{}\t{device}\tno\t{}", op_word(*op), safe(why)),
        }],
    }
}

/// Reads the helper's lines back into events: the adapters and devices gather until `state`.
#[derive(Default)]
pub struct Reader {
    gathering: State,
}

impl Reader {
    /// One line. Ok(None): part of a state still gathering. Err: not a line the helper writes.
    pub fn line(&mut self, line: &str) -> Result<Option<Event>, String> {
        let bad = || format!("a line not understood: {}", safe(line).chars().take(40).collect::<String>());
        if line.len() > LINE_MOST {
            return Err("a line too long".into());
        }
        let f: Vec<&str> = line.split('\t').collect();
        Ok(Some(match f.as_slice() {
            ["adapter", path, fl, address, name] if adapter_path(path) => {
                let [powered, discovering, sends_sound] = flags_of::<3>(fl).ok_or_else(bad)?;
                if self.gathering.adapters.len() >= ADAPTERS_MOST {
                    return Err("too many adapters".into());
                }
                self.gathering.adapters.push(Adapter {
                    path: path.to_string(),
                    address: safe(address),
                    name: safe(name),
                    powered,
                    discovering,
                    sends_sound,
                });
                return Ok(None);
            }
            ["device", path, adapter, kind, fl, rssi, battery, address, name]
                if device_path(path) && adapter_path(adapter) =>
            {
                let [named, paired, trusted, connected, takes_sound] = flags_of::<5>(fl).ok_or_else(bad)?;
                if self.gathering.devices.len() >= DEVICES_MOST {
                    return Err("too many devices".into());
                }
                self.gathering.devices.push(Device {
                    path: path.to_string(),
                    adapter: adapter.to_string(),
                    address: safe(address),
                    name: safe(name),
                    named,
                    kind: kind_of(kind).ok_or_else(bad)?,
                    paired,
                    trusted,
                    connected,
                    rssi: number_of(rssi).ok_or_else(bad)?,
                    battery: number_of::<u8>(battery).ok_or_else(bad)?.map(|b| b.min(100)),
                    takes_sound,
                });
                return Ok(None);
            }
            ["state"] => Event::State(std::mem::take(&mut self.gathering)),
            ["problem", "no-bus", e] => Event::Problem(Problem::NoBus(safe(e))),
            ["problem", "no-daemon"] => Event::Problem(Problem::NoDaemon),
            ["problem", "lost", e] => Event::Problem(Problem::Lost(safe(e))),
            ["problem", "no-helper", e] => Event::Problem(Problem::NoHelper(safe(e))),
            ["problem", "refused"] => Event::Problem(Problem::Refused),
            ["problem", "busy"] => Event::Problem(Problem::Busy),
            ["ask", "confirm", d, code] if device_path(d) => {
                Event::Ask(Prompt::Confirm { device: d.to_string(), code: safe(code) })
            }
            ["ask", "type", d, typed, code] if device_path(d) => Event::Ask(Prompt::TypeOnDevice {
                device: d.to_string(),
                code: safe(code),
                typed: typed.parse().map_err(|_| bad())?,
            }),
            ["ask", "pin", d] if device_path(d) => Event::Ask(Prompt::EnterPin { device: d.to_string() }),
            ["ask", "code", d] if device_path(d) => Event::Ask(Prompt::EnterCode { device: d.to_string() }),
            ["ask", "allow", d] if device_path(d) => Event::Ask(Prompt::Allow { device: d.to_string() }),
            ["ask-over"] => Event::AskOver,
            ["done", op, d, "ok"] if device_path(d) => {
                Event::Done { op: op_of(op).ok_or_else(bad)?, device: d.to_string(), result: Ok(()) }
            }
            ["done", op, d, "no", why] if device_path(d) => {
                Event::Done { op: op_of(op).ok_or_else(bad)?, device: d.to_string(), result: Err(safe(why)) }
            }
            _ => return Err(bad()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str = "/org/bluez/hci0/dev_AA_BB_CC_00_11_22";

    #[test]
    fn only_a_devices_path_is_a_path() {
        assert!(device_path(DEV));
        assert!(device_path("/org/bluez/hci12/dev_aa_bb_cc_00_11_22"));
        for not in [
            "",
            "/",
            "/org/bluez",
            "/org/bluez/hci0",
            "/org/bluez/hci/dev_AA_BB_CC_00_11_22",
            "/org/bluez/hci0/dev_AA_BB_CC_00_11",
            "/org/bluez/hci0/dev_AA_BB_CC_00_11_22_33",
            "/org/bluez/hci0/dev_AA_BB_CC_00_11_2G",
            "/org/bluez/hci0/dev_AA_BB_CC_00_11_22/sep1",
            "/org/bluez/hci0/dev_AA_BB_CC_00_11_22\t",
            "/org/bluez/hci0000/dev_AA_BB_CC_00_11_22",
            "/org/freedesktop/DBus",
            " /org/bluez/hci0/dev_AA_BB_CC_00_11_22",
        ] {
            assert!(!device_path(not), "{not:?}");
        }
    }

    #[test]
    fn every_command_comes_back_as_it_went() {
        let all = [
            Command::Scan(true),
            Command::Scan(false),
            Command::Pair(DEV.into()),
            Command::CancelPair(DEV.into()),
            Command::Connect(DEV.into()),
            Command::Disconnect(DEV.into()),
            Command::Forget(DEV.into()),
            Command::Answer(Answer::Yes),
            Command::Answer(Answer::No),
            Command::Answer(Answer::Pin("0000".into())),
            Command::Answer(Answer::Pin("a b~!".into())),
            Command::Answer(Answer::Code(0)),
            Command::Answer(Answer::Code(999_999)),
        ];
        for c in all {
            let line = command_line(&c).unwrap();
            assert!(!line.contains('\n'));
            assert_eq!(command(&line), Some(c), "{line:?}");
        }
    }

    #[test]
    fn what_cannot_be_sent_and_what_is_not_read() {
        // Not sent: a path that is not a device's, a PIN with a tab or too long, a code too large.
        assert_eq!(command_line(&Command::Pair("/org/bluez/hci0".into())), None);
        assert_eq!(command_line(&Command::Forget("/".into())), None);
        assert_eq!(command_line(&Command::Answer(Answer::Pin("1\t2".into()))), None);
        assert_eq!(command_line(&Command::Answer(Answer::Pin("1".repeat(17)))), None);
        assert_eq!(command_line(&Command::Answer(Answer::Pin(String::new()))), None);
        assert_eq!(command_line(&Command::Answer(Answer::Code(1_000_000))), None);
        // Not read: anything but those lines, to the letter.
        for not in [
            "",
            "scan",
            "scan\tmaybe",
            "scan on",
            "SCAN\ton",
            "pair",
            "pair\t/org/bluez/hci0",
            "pair\t/org/bluez/hci0/dev_AA_BB_CC_00_11_22\textra",
            "forget\t/org/freedesktop/DBus",
            "trust\t/org/bluez/hci0/dev_AA_BB_CC_00_11_22",
            "answer",
            "answer\tmaybe",
            "answer\tpin\t",
            "answer\tpin\t12345678901234567",
            "answer\tpin\t12\u{7}",
            "answer\tcode\t1234567",
            "answer\tcode\t-1",
            "answer\tcode\t+5",
            "answer\tyes\textra",
            "pair\t/org/bluez/hci0/dev_AA_BB_CC_00_11_22\n",
        ] {
            assert_eq!(command(not), None, "{not:?}");
        }
        assert_eq!(command(&format!("answer\tpin\t{}", "1".repeat(LINE_MOST))), None);
    }

    fn machine() -> State {
        State {
            adapters: vec![Adapter {
                path: "/org/bluez/hci0".into(),
                address: "00:11:22:33:44:55".into(),
                name: "Laptop".into(),
                powered: true,
                discovering: true,
                sends_sound: false,
            }],
            devices: vec![
                Device {
                    path: DEV.into(),
                    adapter: "/org/bluez/hci0".into(),
                    address: "AA:BB:CC:00:11:22".into(),
                    name: "Ears of mine".into(),
                    named: true,
                    kind: Kind::Headphones,
                    paired: true,
                    trusted: true,
                    connected: true,
                    rssi: None,
                    battery: Some(72),
                    takes_sound: true,
                },
                Device {
                    path: "/org/bluez/hci0/dev_AA_BB_CC_00_11_23".into(),
                    adapter: "/org/bluez/hci0".into(),
                    address: "AA:BB:CC:00:11:23".into(),
                    name: "Near Keys".into(),
                    named: true,
                    kind: Kind::Keyboard,
                    rssi: Some(-40),
                    ..Default::default()
                },
            ],
        }
    }

    fn back(e: &Event) -> Event {
        let mut r = Reader::default();
        let lines = event_lines(e);
        let (last, first) = lines.split_last().unwrap();
        for l in first {
            assert!(!l.contains('\n'));
            assert_eq!(r.line(l), Ok(None), "{l:?}");
        }
        r.line(last).unwrap().unwrap()
    }

    #[test]
    fn every_event_comes_back_as_it_went() {
        let d = DEV.to_string();
        let all = [
            Event::State(machine()),
            Event::State(State::default()),
            Event::Problem(Problem::NoBus("no such file".into())),
            Event::Problem(Problem::NoDaemon),
            Event::Problem(Problem::Lost("it went".into())),
            Event::Problem(Problem::NoHelper("not there".into())),
            Event::Problem(Problem::Refused),
            Event::Problem(Problem::Busy),
            Event::Ask(Prompt::Confirm { device: d.clone(), code: "004821".into() }),
            Event::Ask(Prompt::TypeOnDevice { device: d.clone(), code: "123456".into(), typed: 2 }),
            Event::Ask(Prompt::EnterPin { device: d.clone() }),
            Event::Ask(Prompt::EnterCode { device: d.clone() }),
            Event::Ask(Prompt::Allow { device: d.clone() }),
            Event::AskOver,
            Event::Done { op: Op::Pair, device: d.clone(), result: Ok(()) },
            Event::Done { op: Op::Forget, device: d.clone(), result: Err("It did not work: x.".into()) },
            Event::Done { op: Op::Connect, device: d.clone(), result: Err(String::new()) },
            Event::Done { op: Op::Disconnect, device: d, result: Ok(()) },
        ];
        for e in all {
            assert_eq!(back(&e), e);
        }
    }

    #[test]
    fn a_devices_words_cannot_make_a_line_of_their_own() {
        let mut st = machine();
        st.devices[1].name = "Keys\tstate\nproblem\trefused\r\u{1b}[2J".into();
        let Event::State(read) = back(&Event::State(st)) else { panic!("not a state") };
        assert_eq!(read.devices.len(), 2);
        assert_eq!(read.devices[1].name, "Keysstateproblemrefused[2J");
        // A device at a path that is not a device's is left out, not passed on.
        let mut odd = machine();
        odd.devices[0].path = "/org/bluez/hci0/dev_AA\tBB".into();
        let Event::State(read) = back(&Event::State(odd)) else { panic!("not a state") };
        assert_eq!(read.devices.len(), 1);
    }

    #[test]
    fn lines_the_helper_does_not_write_are_errors() {
        let mut r = Reader::default();
        for not in [
            "",
            "hello",
            "adapter\t/org/bluez/hci0\tyy\t00:11\tLaptop",
            "adapter\t/etc/passwd\tyyy\t00:11\tLaptop",
            "device\t/org/bluez/hci0/dev_AA_BB_CC_00_11_22\t/org/bluez/hci0\trobot\tyyyyy\t-\t-\tAA\tX",
            "device\t/org/bluez/hci0/dev_AA_BB_CC_00_11_22\t/org/bluez/hci0\tmouse\tyyyyy\tloud\t-\tAA\tX",
            "done\tpair\t/org/bluez/hci0/dev_AA_BB_CC_00_11_22\tmaybe",
            "done\ttrust\t/org/bluez/hci0/dev_AA_BB_CC_00_11_22\tok",
            "ask\tconfirm\t/org/bluez\t123456",
            "problem\tsomething-new",
        ] {
            assert!(r.line(not).is_err(), "{not:?}");
        }
        assert!(r.line(&"x".repeat(LINE_MOST + 1)).is_err());
        // A battery over 100 is 100; more devices than a machine has is refused.
        let l = "device\t/org/bluez/hci0/dev_AA_BB_CC_00_11_22\t/org/bluez/hci0\tmouse\tynnnn\t-\t250\tAA\tX";
        let mut r = Reader::default();
        for _ in 0..DEVICES_MOST {
            assert_eq!(r.line(l), Ok(None));
        }
        assert!(r.line(l).is_err());
        let Ok(Some(Event::State(s))) = r.line("state") else { panic!("not a state") };
        assert_eq!(s.devices[0].battery, Some(100));
    }
}
