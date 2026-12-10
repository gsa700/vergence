//! Bluetooth on or off: the radio's switch, turned by vdm for the people at the machine.
//!
//! Step 1 of Bluetooth: only the radio. Nothing in Vergence pairs or connects a device yet, so
//! a radio left on draws for nothing; the settings app's Bluetooth page turns it off (and on
//! again for whoever has set Bluetooth up by other means).
//!
//! Linux's rfkill. Anyone may read a radio's state (`/sys/class/rfkill/*/{type,soft,hard}`,
//! [`state`]); only root may change it (`/dev/rfkill`, [`set`]), so the server asks vdm on its
//! power socket: one line, `bluetooth on` or `bluetooth off` ([`ask`]), for root and anyone
//! with a session at the machine, as a screen's brightness. vdm writes one event that changes
//! every Bluetooth radio, the kernel's `RFKILL_OP_CHANGE_ALL` ([`event`]), so an adapter
//! plugged in later starts the same way.
//!
//! Where there is no rfkill (FreeBSD) [`state`] is None and the page is not shown.
//!
//! Step 2, the devices, is vergence-bluetooth's: its root helper (vdm-bluetooth, kept by vdm)
//! asks BlueZ for the people at the machine, and learns who they are here: `at-machine <uid>`
//! on the power socket ([`at_machine`]), answered `yes` or `no`, and to root alone.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// Where the kernel lists radio switches, and where they are changed.
pub const RFKILL: &str = "/sys/class/rfkill";
pub const RFKILL_DEVICE: &str = "/dev/rfkill";

/// The request's first word on the power socket.
pub const WORD: &str = "bluetooth";

/// The machine's Bluetooth radios taken together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Radio {
    /// Turned off in software (what [`set`] changes): on only if any radio is not.
    pub off: bool,
    /// Turned off by the machine's own switch or key, on every radio: nothing here can turn it on.
    pub held_off: bool,
}

impl Radio {
    /// Sending and receiving.
    pub fn on(self) -> bool {
        !self.off && !self.held_off
    }
}

/// The Bluetooth radios under `root` ([`RFKILL`]); None when there is none.
pub fn state_in(root: &Path) -> Option<Radio> {
    let read = |dir: &Path, name: &str| std::fs::read_to_string(dir.join(name)).ok().map(|s| s.trim().to_string());
    let mut all: Option<Radio> = None;
    for d in std::fs::read_dir(root).ok()?.flatten() {
        let dir = d.path();
        if read(&dir, "type").as_deref() != Some("bluetooth") {
            continue;
        }
        let (off, held_off) = (read(&dir, "soft").as_deref() == Some("1"), read(&dir, "hard").as_deref() == Some("1"));
        all = Some(match all {
            None => Radio { off, held_off },
            Some(r) => Radio { off: r.off && off, held_off: r.held_off && held_off },
        });
    }
    all
}

/// This machine's Bluetooth radios.
pub fn state() -> Option<Radio> {
    state_in(Path::new(RFKILL))
}

/// The kernel's `struct rfkill_event` that turns every Bluetooth radio on or off: idx (u32,
/// not used), type 2 (RFKILL_TYPE_BLUETOOTH), op 3 (RFKILL_OP_CHANGE_ALL), soft (1 blocks),
/// hard (not ours to set).
pub fn event(on: bool) -> [u8; 8] {
    [0, 0, 0, 0, 2, 3, u8::from(!on), 0]
}

/// Turn every Bluetooth radio on or off (root).
pub fn set(on: bool) -> std::io::Result<()> {
    std::fs::OpenOptions::new().write(true).open(RFKILL_DEVICE)?.write_all(&event(on))
}

/// What a line on the power socket asks for: Some(on) for `bluetooth on` and `bluetooth off`.
pub fn wanted(line: &str) -> Option<bool> {
    let mut words = line.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some(WORD), Some("on"), None) => Some(true),
        (Some(WORD), Some("off"), None) => Some(false),
        _ => None,
    }
}

/// The line root asks vdm whether an account has a session at the machine with.
pub const AT_MACHINE: &str = "at-machine";

/// The account a line on the power socket asks about: Some(uid) for `at-machine <uid>`.
pub fn at_machine_wanted(line: &str) -> Option<u32> {
    let mut words = line.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some(AT_MACHINE), Some(uid), None) if uid.len() <= 10 && uid.bytes().all(|b| b.is_ascii_digit()) => {
            uid.parse().ok()
        }
        _ => None,
    }
}

/// Ask the running vdm whether `uid` has a session at the machine (root asks; anyone else is
/// told nothing). Err when vdm is not there or does not know the line: taken as no.
pub fn at_machine(uid: u32) -> Result<bool, String> {
    let mut s = UnixStream::connect(crate::paths::POWER_SOCKET).map_err(|e| format!("vdm is not running ({e})"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    s.write_all(format!("{AT_MACHINE} {uid}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).map_err(|e| e.to_string())?;
    match line.trim() {
        "yes" => Ok(true),
        "no" => Ok(false),
        other => Err(other.strip_prefix("no: ").unwrap_or(other).to_string()),
    }
}

/// Ask the running vdm to turn Bluetooth on or off; its answer.
pub fn ask(on: bool) -> Result<(), String> {
    let mut s = UnixStream::connect(crate::paths::POWER_SOCKET).map_err(|e| format!("vdm is not running ({e})"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    s.write_all(format!("{WORD} {}\n", if on { "on" } else { "off" }).as_bytes()).map_err(|e| e.to_string())?;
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
    use std::sync::atomic::{AtomicU32, Ordering};

    fn fake(files: &[(&str, &str)]) -> std::path::PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "vergence-bluetooth-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        for (path, text) in files {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("{text}\n")).unwrap();
        }
        root
    }

    fn radio(n: u32, kind: &str, soft: &str, hard: &str) -> Vec<(String, String)> {
        vec![
            (format!("rfkill{n}/type"), kind.to_string()),
            (format!("rfkill{n}/soft"), soft.to_string()),
            (format!("rfkill{n}/hard"), hard.to_string()),
        ]
    }

    fn machine(radios: &[Vec<(String, String)>]) -> std::path::PathBuf {
        let files: Vec<(String, String)> = radios.concat();
        let borrowed: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        fake(&borrowed)
    }

    #[test]
    fn the_radio_as_the_kernel_says() {
        let on = machine(&[radio(0, "bluetooth", "0", "0"), radio(1, "wlan", "1", "0")]);
        assert_eq!(state_in(&on), Some(Radio { off: false, held_off: false }));
        assert!(state_in(&on).unwrap().on());
        let off = machine(&[radio(0, "bluetooth", "1", "0"), radio(1, "wlan", "0", "0")]);
        assert_eq!(state_in(&off), Some(Radio { off: true, held_off: false }));
        let held = machine(&[radio(0, "bluetooth", "0", "1")]);
        assert!(!state_in(&held).unwrap().on());
        // Two adapters, one of them on: Bluetooth is on.
        let two = machine(&[radio(0, "bluetooth", "1", "0"), radio(3, "bluetooth", "0", "0")]);
        assert!(state_in(&two).unwrap().on());
        // No Bluetooth radio, and no rfkill at all.
        assert_eq!(state_in(&machine(&[radio(1, "wlan", "0", "0")])), None);
        assert_eq!(state_in(&fake(&[]).join("nothing-here")), None);
    }

    #[test]
    fn the_event_and_the_line() {
        assert_eq!(event(true), [0, 0, 0, 0, 2, 3, 0, 0]);
        assert_eq!(event(false), [0, 0, 0, 0, 2, 3, 1, 0]);
        assert_eq!(wanted("bluetooth on\n"), Some(true));
        assert_eq!(wanted("  bluetooth   off "), Some(false));
        assert_eq!(wanted("bluetooth"), None);
        assert_eq!(wanted("bluetooth on now"), None);
        assert_eq!(wanted("bluetooth-list"), None);
        assert_eq!(wanted("brightness eDP-1 50"), None);
        assert_eq!(at_machine_wanted("at-machine 1000\n"), Some(1000));
        assert_eq!(at_machine_wanted("at-machine 0"), Some(0));
        assert_eq!(at_machine_wanted("at-machine"), None);
        assert_eq!(at_machine_wanted("at-machine -1"), None);
        assert_eq!(at_machine_wanted("at-machine 1000 1001"), None);
        assert_eq!(at_machine_wanted("at-machine 99999999999"), None);
        assert_eq!(at_machine_wanted("at-machine root"), None);
        assert_eq!(wanted("at-machine 1000"), None);
    }
}
