//! What the window knows of this computer: its disks, whether it is a laptop,
//! and whether its firmware starts only signed systems. Read, never written.

use std::path::Path;

use vergence_dm::keyboard::Layout;
use vergence_install::disk::{self, Found, Places};
use vergence_install::source;
use vergence_install::windows::{self, First, Seen, Start};

pub struct Computer {
    /// Each by the kernel's name, fit to be installed on or why not.
    pub disks: Vec<(String, Result<Found, String>)>,
    pub laptop: bool,
    /// Vergence does not start with it on.
    pub secure_boot: bool,
    /// What of Windows is on them.
    pub windows: Seen,
    /// What it starts by itself, where its own list has a Windows.
    pub first: Option<First>,
    /// What the session's keys type.
    pub keys: Layout,
    /// What a made-up computer says to each Install, in place of vdm.
    pub told: Option<Vec<Vec<String>>>,
}

impl Computer {
    pub fn read() -> Computer {
        if let Some(file) = std::env::var_os("VERGENCE_INSTALLER_FIXTURE") {
            return Computer::made_up(&std::fs::read_to_string(file).unwrap_or_default());
        }
        let at = Places::system();
        let mounts = std::fs::read_to_string(&at.mounts).unwrap_or_default();
        let stick = source::disks(&mounts, &at.sys, source::STICK);
        Computer {
            disks: disk::all(&at, stick.as_deref()),
            windows: Seen::look(&at),
            first: windows::first(&at.efi),
            laptop: std::fs::read_to_string("/sys/class/dmi/id/chassis_type").is_ok_and(|t| portable(&t)),
            secure_boot: std::fs::read(Path::new(SECURE_BOOT)).is_ok_and(|v| v.last() == Some(&1)),
            keys: vergence_dm::keyboard::system().unwrap_or_default(),
            told: None,
        }
    }

    /// An install changed the computer's own list, or was refused that.
    pub fn look_again(&mut self) {
        if self.told.is_none() {
            self.first = windows::first(&Places::system().efi);
        }
    }

    /// For tests and pictures: `disk NAME BYTES usb|inside MODEL | HOLDS; HOLDS`
    /// (NAME may have a serial number's end after a comma), `keyboard LAYOUT`,
    /// `no NAME WHY`, `laptop`, `secure-boot`, `windows DISK` (and `start`,
    /// `files` or `bitlocker`: only what it starts from, only its files, or all
    /// of it and encrypted), `first windows|vergence|unnamed` (what its own list
    /// starts; unnamed: Windows, with Vergence not in it), a line each. And what is heard when
    /// Install is pressed: `told LINE` (a State's, `declined`, or why it is
    /// refused), up to the one that ends it.
    pub fn made_up(text: &str) -> Computer {
        let mut c = Computer {
            disks: Vec::new(),
            laptop: false,
            secure_boot: false,
            windows: Seen::default(),
            first: None,
            keys: Layout::default(),
            told: None,
        };
        let mut told = vec![Vec::new()];
        for l in text.lines() {
            let mut words = l.splitn(5, ' ');
            match (words.next(), words.next(), words.next(), words.next(), words.next()) {
                (Some("disk"), Some(name), Some(bytes), Some(place), Some(rest)) => {
                    let (name, serial) = name.split_once(',').unwrap_or((name, ""));
                    let (model, holds) = rest.split_once(" | ").unwrap_or((rest, ""));
                    let found = Found {
                        name: name.into(),
                        sequence: 1,
                        bytes: bytes.parse().unwrap_or_default(),
                        sector: 512,
                        model: model.into(),
                        serial: serial.into(),
                        usb: place == "usb",
                        holds: holds.split("; ").filter(|h| !h.is_empty()).map(str::to_string).collect(),
                        parts: Vec::new(),
                    };
                    c.disks.push((name.into(), Ok(found)));
                }
                (Some("told"), ..) => {
                    let line = l.split_once(' ').map_or("", |(_, t)| t);
                    told.last_mut().expect("never empty").push(line.to_string());
                    if !line.starts_with("step ") {
                        told.push(Vec::new());
                    }
                }
                (Some("keyboard"), Some(layout), ..) => c.keys.layout = layout.into(),
                (Some("windows"), Some(disk), what, ..) => {
                    if what != Some("files") {
                        let start = Start { part: "1".into(), fat: "5A80-60FA".into(), listed: true };
                        c.windows.starts.push((disk.into(), start));
                    }
                    if what != Some("start") {
                        c.windows.volumes.push((disk.into(), what == Some("bitlocker")));
                    }
                }
                (Some("first"), Some(what), ..) => {
                    c.first = Some(match what {
                        "vergence" => First::Vergence,
                        _ => First::Windows { ours: what == "windows" },
                    });
                }
                (Some("laptop"), ..) => c.laptop = true,
                (Some("secure-boot"), ..) => c.secure_boot = true,
                (Some("no"), Some(name), ..) => {
                    let why = l.splitn(3, ' ').nth(2).unwrap_or_default();
                    c.disks.push((name.into(), Err(why.into())));
                }
                _ => {}
            }
        }
        c.told = Some(told);
        c
    }
}

const SECURE_BOOT: &str = "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";

/// The kinds of case (SMBIOS) that are carried about.
fn portable(kind: &str) -> bool {
    matches!(kind.trim(), "8" | "9" | "10" | "11" | "14" | "30" | "31" | "32")
}

/// A disk's size as its maker prints it: "512 GB".
pub fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 999.5 {
        let tb = format!("{:.1}", gb / 1000.0);
        format!("{} TB", tb.strip_suffix(".0").unwrap_or(&tb))
    } else {
        format!("{gb:.0} GB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_as_printed_on_the_disk() {
        for (bytes, says) in [
            (512_110_190_592, "512 GB"),
            (1_000_204_886_016, "1 TB"),
            (1_920_383_410_176, "1.9 TB"),
            (32_010_928_128, "32 GB"),
            (999_653_638_144, "1 TB"),
        ] {
            assert_eq!(size(bytes), says);
        }
    }

    #[test]
    fn a_made_up_computer() {
        let c = Computer::made_up(
            "laptop\ndisk sda 512110190592 inside Fine Disk | a; b\nno sdb it is too small\ndisk sdc 32010928128 usb Stick\n",
        );
        assert!(c.laptop && !c.secure_boot);
        let first = c.disks[0].1.as_ref().unwrap();
        assert_eq!((first.model.as_str(), first.holds.len(), first.usb), ("Fine Disk", 2, false));
        assert_eq!(c.disks[1].1, Err("it is too small".into()));
        assert!(c.disks[2].1.as_ref().unwrap().usb);
        assert!(portable("10\n") && !portable("3\n"));
    }
}
