//! Installing Vergence from a live session, as vdm has a part in it.
//!
//! The window (vergence-installer) asks the person everything but what matters
//! most, and hands over a [`plan::Plan`]. vdm then has the disk looked at by the
//! engine (`vergence-install look`), not believing the window about it, asks for
//! the yes and for the passwords in the session's own prompt, page by page
//! ([`run::prompt`]), and starts the engine ([`run::start`]). In a live session
//! the account's password is the same for everyone, so the prompt asks for no
//! such password: the yes is a word typed out.
//!
//! The engine's crate stands on this one, so it is started as a program and what
//! both have to agree on is here: the plan, the recovery key, and what is said
//! of a disk and of how far the install is.

use std::io::Read;
use std::path::Path;

use crate::secret::Secret;

pub mod plan;
pub mod run;

/// The action's name; the plan's lines are its words.
pub const INSTALL: &str = "system.install";
/// The engine, in libexec/vergence.
pub const ENGINE: &str = "vergence-install";
/// How far an install is, for a window opened while one runs: a line, as the
/// engine says it. For everyone to read, and root's to write.
pub const STATE: &str = "/run/vergence-install.state";

/// What the engine finds of one disk that may be installed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The kernel's name for it.
    pub name: String,
    /// The end of its serial number; empty where it tells none.
    pub serial: String,
    pub sequence: u64,
    pub bytes: u64,
    pub usb: bool,
    pub model: String,
    /// What is on it, each in words.
    pub holds: Vec<String>,
}

/// Which disk it is, where two are of one make and size: said in the window and
/// in the prompt in the same words, for the person to compare.
pub fn which(name: &str, serial: &str) -> String {
    if serial.is_empty() { name.into() } else { format!("{name}, serial number ending in {serial}") }
}

impl Facts {
    /// In lines: `fit SEQUENCE BYTES usb|inside`, `name WORD`, `serial WORDS`,
    /// `model WORDS` and a `holds WORDS` each; or `no WHY`.
    pub fn say(looked: &Result<Facts, String>) -> String {
        match looked {
            Ok(f) => {
                let place = if f.usb { "usb" } else { "inside" };
                let mut lines = vec![
                    format!("fit {} {} {place}", f.sequence, f.bytes),
                    format!("name {}", one_line(&f.name)),
                    format!("serial {}", one_line(&f.serial)),
                    format!("model {}", one_line(&f.model)),
                ];
                lines.extend(f.holds.iter().map(|h| format!("holds {}", one_line(h))));
                lines.join("\n")
            }
            Err(why) => format!("no {}", one_line(why)),
        }
    }

    pub fn parse(said: &str) -> Result<Facts, String> {
        let unknown = || "the disk could not be looked at".to_string();
        let mut lines = said.lines();
        let first = lines.next().ok_or_else(unknown)?;
        if let Some(why) = first.strip_prefix("no ") {
            return Err(format!("the disk cannot be used: {why}"));
        }
        let ["fit", sequence, bytes, place @ ("usb" | "inside")] = first.split(' ').collect::<Vec<_>>()[..] else {
            return Err(unknown());
        };
        let mut f = Facts {
            name: String::new(),
            serial: String::new(),
            sequence: sequence.parse().map_err(|_| unknown())?,
            bytes: bytes.parse().map_err(|_| unknown())?,
            usb: place == "usb",
            model: String::new(),
            holds: Vec::new(),
        };
        for l in lines {
            match l.split_once(' ') {
                Some(("name", n)) => f.name = n.into(),
                Some(("serial", s)) => f.serial = s.into(),
                Some(("model", m)) => f.model = m.into(),
                Some(("holds", h)) => f.holds.push(h.into()),
                _ => return Err(unknown()),
            }
        }
        if f.model.is_empty() || f.name.is_empty() { Err(unknown()) } else { Ok(f) }
    }

    /// Whether it is the disk that was chosen.
    pub fn of(&self, plan: &plan::Plan) -> Result<(), String> {
        if self.name == plan.disk && self.sequence == plan.sequence && self.bytes == plan.bytes {
            Ok(())
        } else {
            Err("another disk is there now than the one that was chosen".into())
        }
    }
}

fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// How far an install is, a line of the engine's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Step this of so many, how much of it is done (of a hundred), in words.
    Step(u8, u8, u8, String),
    Done,
    /// Why, and what became of the disk.
    Failed(String),
}

impl State {
    pub fn parse(line: &str) -> Option<State> {
        match line.trim_end().split_once(' ') {
            None if line.trim_end() == "done" => Some(State::Done),
            Some(("failed", why)) => Some(State::Failed(why.into())),
            Some(("step", rest)) => {
                let mut w = rest.splitn(3, ' ');
                let (n, of, words) = (w.next()?, w.next()?.parse().ok()?, w.next()?);
                let (n, part) = n.split_once('+').unwrap_or((n, "0"));
                let (n, part) = (n.parse().ok()?, part.parse().ok()?);
                ((1..=of).contains(&n) && part <= 100).then(|| State::Step(n, of, part, words.into()))
            }
            _ => None,
        }
    }

    pub fn line(&self) -> String {
        match self {
            State::Step(n, of, 0, words) => format!("step {n} {of} {words}"),
            State::Step(n, of, part, words) => format!("step {n}+{part} {of} {words}"),
            State::Done => "done".into(),
            State::Failed(why) => format!("failed {why}"),
        }
    }

    /// None: nothing was installed since the computer started.
    pub fn now() -> Option<State> {
        State::read(Path::new(STATE))
    }

    fn read(file: &Path) -> Option<State> {
        State::parse(&std::fs::read_to_string(file).ok()?)
    }

    /// Whole or not at all: it is read at any moment.
    fn keep(&self, file: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let beside = file.with_extension("new");
        std::fs::write(&beside, self.line() + "\n")?;
        // Set outright, whatever vdm's umask: the window and the session read it.
        std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(0o644))?;
        std::fs::rename(beside, file)
    }
}

/// The recovery key: digits, which every keyboard layout can type, 48 of them
/// (159 bits).
pub mod key {
    use super::*;

    const DIGITS: usize = 48;
    /// Shown, and written down, in groups of so many.
    const GROUP: usize = 6;

    pub fn make() -> Option<Secret> {
        let mut random = std::fs::File::open("/dev/urandom").ok()?;
        made_of(|| {
            let mut b = [0];
            random.read_exact(&mut b).ok().map(|()| b[0])
        })
    }

    /// Bytes that would make some digits likelier are passed over.
    fn made_of(mut random: impl FnMut() -> Option<u8>) -> Option<Secret> {
        let mut key = Secret::new()?;
        while key.len() < DIGITS {
            let b = random()?;
            if b < 250 {
                key.push(&[b'0' + b % 10]);
            }
        }
        Some(key)
    }

    pub fn whole(key: &[u8]) -> bool {
        key.len() == DIGITS && key.iter().all(u8::is_ascii_digit)
    }

    /// With a dash after each group, for the screen.
    pub(super) fn shown(key: &Secret) -> Option<crate::proto::ShownKey> {
        let mut all = Secret::new()?;
        for (i, group) in key.as_bytes().chunks(GROUP).enumerate() {
            all.push(if i == 0 { b"" } else { b"-" });
            all.push(group);
        }
        crate::proto::ShownKey::new(all.as_bytes())
    }

    /// Whether this is it, typed from the paper with or without the dashes.
    pub(super) fn same(key: &Secret, typed: &Secret) -> bool {
        typed.as_bytes().iter().filter(|b| !matches!(b, b' ' | b'-')).eq(key.as_bytes())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_recovery_key() {
            let mut b = 240u8;
            let k = made_of(|| {
                b = b.wrapping_add(1);
                Some(b)
            })
            .unwrap();
            assert!(whole(k.as_bytes()));
            assert!(k.as_bytes().starts_with(b"123456789012"), "250 to 255 are passed over");
            let shown = shown(&k).unwrap();
            assert_eq!(shown.text().split('-').count(), 8);
            let typed = |t: &str| {
                let mut s = Secret::new().unwrap();
                s.push_str(t);
                s
            };
            assert!(same(&k, &typed(shown.text())));
            assert!(same(&k, &typed(&shown.text().replace('-', " "))) && same(&k, &k));
            assert!(!same(&k, &typed(&shown.text().replacen('1', "2", 1))) && !same(&k, &typed("")));
            assert!(make().unwrap().as_bytes() != make().unwrap().as_bytes());
            assert!(made_of(|| None).is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_of_a_disk() {
        let f = Facts {
            name: "nvme0n1".into(),
            serial: "00AB12".into(),
            sequence: 9,
            bytes: 512_110_190_592,
            usb: false,
            model: "Fine Disk 2".into(),
            holds: vec!["a Windows volume".into(), "two\nlines".into()],
        };
        let mut read = Facts::parse(&Facts::say(&Ok(f.clone()))).unwrap();
        assert_eq!(read.holds.pop().unwrap(), "two lines");
        assert_eq!(which(&read.name, &read.serial), "nvme0n1, serial number ending in 00AB12");
        assert_eq!((read.sequence, read.bytes, read.usb, &read.model), (9, f.bytes, false, &f.model));
        let none = Facts { serial: String::new(), ..f };
        let read = Facts::parse(&Facts::say(&Ok(none))).unwrap();
        assert_eq!(which(&read.name, &read.serial), "nvme0n1");
        let no = Facts::parse(&Facts::say(&Err("it is in use".into()))).unwrap_err();
        assert!(no.ends_with(": it is in use"));
        for bad in [
            "",
            "fit 9",
            "fit x 5 usb\nmodel a",
            "fit 1 5 there\nmodel a",
            "fit 1 5 usb",
            "fit 1 5 usb\nmodel a",
            "fit 1 5 usb\nname b\nmodel a\nx",
        ] {
            assert!(Facts::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn how_far_it_is() {
        let copying = |part| State::Step(5, 9, part, "Copying the system".into());
        for s in [copying(0), copying(40), copying(100), State::Done, State::Failed("It is full.".into())] {
            assert_eq!(State::parse(&s.line()), Some(s));
        }
        for bad in [
            "",
            "step 0 9 x",
            "step 10 9 x",
            "step 1 9",
            "step 5+101 9 x",
            "step 5+ 9 x",
            "done it",
            "recovery 1",
            "failed",
        ] {
            assert_eq!(State::parse(bad), None, "{bad}");
        }
    }
}
