//! A Windows on another disk than the chosen one, which has to start afterwards
//! as it did before. Nothing of it is mounted or written to, here or later:
//! what there is to know is in what udev found of each partition, and in the
//! computer's own list of what it can start.
//!
//! - **Its clock.** Windows keeps the computer's clock in local time. The new
//!   system does so too, or each would put the other wrong by hours.
//! - **Its start.** Our loader is on our disk alone. The computer's own list
//!   keeps Windows, which needs nothing of ours to start.
//! - **Its two halves.** What Windows starts from can be on another disk than
//!   Windows: erasing that one is said beforehand ([`Beside::breaks`]).

use std::path::Path;

use crate::disk::{Places, line, property};
use crate::plan::disk_name;

/// What Windows starts from: a partition of type EFI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The partition's number in the disk's table.
    pub part: String,
    /// Its file system's, by which GRUB finds it.
    pub fat: String,
    /// The computer's own list has Windows, from here, and in its order.
    pub listed: bool,
}

/// What of Windows is on the disks inside this computer, by the disk's name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub starts: Vec<(String, Start)>,
    /// One that starts the old BIOS way.
    pub old: Vec<String>,
    /// Volumes that may be Windows, and whether BitLocker encrypts them.
    pub volumes: Vec<(String, bool)>,
}

/// What of it stays when one disk is erased.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Beside {
    pub starts: Vec<Start>,
    /// A Windows stays that can start.
    pub there: bool,
    pub bitlocker: bool,
    /// What a Windows on another disk may start from is on the chosen one.
    pub breaks: bool,
}

impl Beside {
    /// The computer's own list can be told to start Windows first.
    pub fn listed(&self) -> bool {
        self.starts.iter().any(|s| s.listed)
    }
}

const EFI: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
const MICROSOFT_RESERVED: &str = "e3c9e316-0b5c-4db8-817d-f92df00215ae";
const MICROSOFT_DATA: &str = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
/// The end of a variable's name that is the firmware's own.
const FIRMWARE: &str = "-8be4df61-93ca-11d2-aa0d-00e098032b8c";

impl Seen {
    pub fn look(at: &Places) -> Seen {
        let order = order(&at.efi).unwrap_or_default();
        let known: Vec<(String, bool)> =
            entries(&at.efi).into_iter().filter(Entry::windows).map(|e| (e.part, order.contains(&e.number))).collect();
        // Those the list names, also where it leaves them out of its order.
        let mut named = Vec::new();
        let mut seen = Seen::default();
        for name in std::fs::read_dir(at.sys.join("block"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| disk_name(n))
        {
            let Ok(dir) = std::fs::canonicalize(at.sys.join("block").join(&name)) else { continue };
            // A drive that comes and goes is no part of how this computer starts.
            if dir.components().any(|c| c.as_os_str().to_str().is_some_and(|c| c.starts_with("usb"))) {
                continue;
            }
            let parts: Vec<String> = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().join("partition").exists())
                .filter_map(|e| {
                    std::fs::read_to_string(at.udev.join(format!("b{}", line(&e.path().join("dev"))?))).ok()
                })
                .collect();
            let kind = |u: &str, k: &str| property(u, "ID_PART_ENTRY_TYPE") == Some(k);
            let volume = |u: &str| match property(u, "ID_FS_TYPE") {
                Some("ntfs") => Some(false),
                Some("BitLocker") => Some(true),
                _ => None,
            };
            // Every disk Windows divides has the first; only the one it is on has both.
            let whole = parts.iter().any(|u| kind(u, MICROSOFT_RESERVED))
                && parts.iter().any(|u| kind(u, MICROSOFT_DATA) && volume(u).is_some());
            for u in &parts {
                if let Some(locked) = volume(u) {
                    seen.volumes.push((name.clone(), locked));
                    if kind(u, "0x7") && property(u, "ID_PART_ENTRY_FLAGS") == Some("0x80") {
                        seen.old.push(name.clone());
                    }
                }
                if let (true, Some(part), Some(fat)) =
                    (kind(u, EFI), property(u, "ID_PART_ENTRY_UUID"), property(u, "ID_FS_UUID"))
                {
                    let known = known.iter().filter(|(p, _)| p == part);
                    let (is_named, listed) = known.fold((false, false), |(_, l), (_, o)| (true, l || *o));
                    // It goes into a file that is run.
                    let plain = fat.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
                    if plain && (is_named || whole) {
                        if is_named {
                            named.push((name.clone(), part.to_string()));
                        }
                        seen.starts.push((name.clone(), Start { part: part.into(), fat: fat.into(), listed }));
                    }
                }
            }
        }
        // Where the computer's list names one on a disk, the others there are not it.
        seen.starts.retain(|(d, s)| !named.iter().any(|(n, _)| n == d) || named.iter().any(|(_, p)| *p == s.part));
        seen.starts.sort_by(|a, b| a.0.cmp(&b.0));
        seen
    }

    /// With this disk erased.
    pub fn beside(&self, chosen: &str) -> Beside {
        let others = || self.volumes.iter().filter(|(d, _)| d != chosen);
        // What it starts from is nothing by itself: a volume has to stay too.
        let stays = others().next().is_some();
        let starts: Vec<Start> =
            self.starts.iter().filter(|(d, _)| stays && d != chosen).map(|(_, s)| s.clone()).collect();
        let there = !starts.is_empty() || self.old.iter().any(|d| d != chosen);
        let here = self.starts.iter().any(|(d, _)| d == chosen);
        Beside { there, bitlocker: others().any(|(_, locked)| *locked), breaks: here && !there && stays, starts }
    }
}

// ---- the computer's own list ----

/// One line of it.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    number: u16,
    part: String,
    file: String,
}

impl Entry {
    fn windows(&self) -> bool {
        self.file.to_ascii_lowercase().ends_with("\\microsoft\\boot\\bootmgfw.efi")
    }

    fn ours(&self) -> bool {
        self.file.to_ascii_lowercase().starts_with("\\efi\\vergence\\")
    }

    /// UEFI 2.10, 3.1.3 and 10.3.5: a name, then where the program is.
    fn read(number: u16, bytes: &[u8]) -> Option<Entry> {
        let long = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize);
        // Linux puts four bytes before what the firmware keeps.
        let paths = long(8)?;
        let mut at = 10;
        while long(at)? != 0 {
            at += 2;
        }
        at += 2;
        let end = at + paths;
        let (mut part, mut file) = (None, String::new());
        while at < end {
            let (kind, len) = ((*bytes.get(at)?, *bytes.get(at + 1)?), long(at + 2)?);
            let node = bytes.get(at..at + len).filter(|_| len >= 4)?;
            match kind {
                // A partition, by its number in a GPT.
                (4, 1) if len >= 42 && node[41] == 2 => part = Some(guid(node[24..40].try_into().ok()?)),
                (4, 4) => {
                    let letters = node[4..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
                    let letters: Vec<u16> = letters.take_while(|c| *c != 0).collect();
                    file += &String::from_utf16_lossy(&letters);
                }
                (0x7f, _) => break,
                _ => {}
            }
            at += len;
        }
        Some(Entry { number, part: part?, file })
    }
}

/// As the system writes it: its first three numbers are kept turned around.
fn guid(b: [u8; 16]) -> String {
    let hex = |order: &[usize]| order.iter().map(|i| format!("{:02x}", b[*i])).collect::<String>();
    [hex(&[3, 2, 1, 0]), hex(&[5, 4]), hex(&[7, 6]), hex(&[8, 9]), hex(&[10, 11, 12, 13, 14, 15])].join("-")
}

fn entries(efi: &Path) -> Vec<Entry> {
    let all = std::fs::read_dir(efi).into_iter().flatten().flatten();
    let mut all: Vec<Entry> = all
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let number = name.strip_prefix("Boot")?.strip_suffix(FIRMWARE).filter(|n| n.len() == 4)?;
            Entry::read(u16::from_str_radix(number, 16).ok()?, &std::fs::read(e.path()).ok()?)
        })
        .collect();
    all.sort_by_key(|e| e.number);
    all
}

/// The numbers in the order they are tried in.
fn order(efi: &Path) -> Option<Vec<u16>> {
    let kept = std::fs::read(efi.join(format!("BootOrder{FIRMWARE}"))).ok()?;
    Some(kept.get(4..)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect())
}

/// The list's order with Windows first and ours after it, as efibootmgr takes
/// it. `ours`: the number of our partition. None where one is not in the list.
pub fn windows_first(efi: &Path, starts: &[Start], ours: &str) -> Option<String> {
    let now = order(efi)?;
    let all = entries(efi);
    // As it stood: of two Windows, the one that came first does so still, and
    // one that was left out of the order stays out.
    let place = |e: &&Entry| now.iter().position(|n| *n == e.number);
    let theirs = all.iter().filter(|e| e.windows() && starts.iter().any(|s| s.part == e.part));
    let theirs = theirs.filter(|e| place(e).is_some()).min_by_key(place)?;
    let own = all.iter().find(|e| e.part == ours && e.ours())?;
    let first = [theirs.number, own.number];
    let order = first.into_iter().chain(now.into_iter().filter(|n| !first.contains(n)));
    Some(order.map(|n| format!("{n:04X}")).collect::<Vec<_>>().join(","))
}

/// Which of the two the computer starts by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum First {
    Windows {
        /// Vergence is in the list too, by its name.
        ours: bool,
    },
    Vergence,
}

/// As the computer's own list stands now, whatever was asked of it: some take
/// no new entry, or no other order. None: no Windows is in its order.
pub fn first(efi: &Path) -> Option<First> {
    let now = order(efi)?;
    let all = entries(efi);
    let place = |of: &dyn Fn(&Entry) -> bool| now.iter().position(|n| all.iter().any(|e| e.number == *n && of(e)));
    let theirs = place(&Entry::windows)?;
    Some(match place(&Entry::ours) {
        Some(own) if own < theirs => First::Vergence,
        own => First::Windows { ours: own.is_some() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::Computer;

    const PART: &str = "798c8525-7bdc-4544-93b4-d8d56e291284";
    const OURS: &str = "c2622d11-15b1-45a5-81f3-2f25f50748d3";

    fn entry(part: &str, file: &str) -> Vec<u8> {
        let wide = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let hex: Vec<u8> = part.bytes().filter(|b| *b != b'-').collect();
        let b: Vec<u8> =
            hex.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect();
        let turned = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15].map(|i: usize| b[i]);
        let mut disk = vec![4, 1, 42, 0];
        disk.extend([0; 20]);
        disk.extend(turned);
        disk.extend([2, 2]);
        let file = wide(file);
        let path = [&disk[..], &[4, 4], &(file.len() as u16 + 4).to_le_bytes(), &file, &[0x7f, 0xff, 4, 0]].concat();
        [&[7, 0, 0, 0, 1, 0, 0, 0][..], &(path.len() as u16).to_le_bytes(), &wide("A name"), &path, b"WINDOWS"].concat()
    }

    fn udev(c: &Computer, minor: u32, kind: &str, fs: &str, more: &str) {
        c.put(&format!("udev/b8:{minor}"), &format!("E:ID_PART_ENTRY_TYPE={kind}\nE:ID_FS_TYPE={fs}\n{more}"));
    }

    fn part(c: &Computer, disk: &str, n: u32, minor: u32) {
        c.put(&format!("sys/devices/pci/{disk}/{disk}/{disk}{n}/partition"), &n.to_string());
        c.put(&format!("sys/devices/pci/{disk}/{disk}/{disk}{n}/dev"), &format!("8:{minor}"));
    }

    /// Windows on sda; sdb has one volume, and may be chosen.
    fn two(test: &str) -> Computer {
        let c = Computer::new(test);
        c.disk("sda", "pci/sda", 0);
        c.disk("sdb", "pci/sdb", 16);
        udev(&c, 1, EFI, "vfat", &format!("E:ID_PART_ENTRY_UUID={PART}\nE:ID_FS_UUID=5A80-60FA\n"));
        (2..=3).for_each(|n| part(&c, "sda", n, n));
        udev(&c, 2, MICROSOFT_RESERVED, "", "");
        udev(&c, 3, MICROSOFT_DATA, "ntfs", "");
        udev(&c, 17, MICROSOFT_DATA, "ext4", "");
        c
    }

    #[test]
    fn a_windows_on_another_disk() {
        let c = two("windows");
        let b = Seen::look(&c.at()).beside("sdb");
        assert!(b.there && !b.bitlocker && !b.breaks && !b.listed());
        assert_eq!(b.starts, [Start { part: PART.into(), fat: "5A80-60FA".into(), listed: false }]);
        // Erased itself, it is no more.
        assert_eq!(Seen::look(&c.at()).beside("sda"), Beside::default());
        udev(&c, 3, MICROSOFT_DATA, "BitLocker", "");
        c.put_bytes(&format!("efi/Boot0002{FIRMWARE}"), &entry(PART, "\\EFI\\MICROSOFT\\BOOT\\BOOTMGFW.EFI"));
        // In the list, but left out of its order: it cannot be told to go first.
        let b = Seen::look(&c.at()).beside("sdb");
        assert!(b.bitlocker && b.there && !b.listed());
        c.put_bytes(&format!("efi/BootOrder{FIRMWARE}"), &[7, 0, 0, 0, 2, 0]);
        let b = Seen::look(&c.at()).beside("sdb");
        assert!(b.bitlocker && b.listed());
    }

    #[test]
    fn what_is_no_windows() {
        let c = two("none");
        // Another system's start, and a drive Windows only keeps files on.
        udev(&c, 2, MICROSOFT_DATA, "ext4", "");
        assert!(!Seen::look(&c.at()).beside("sdb").there);
        c.put_bytes(&format!("efi/Boot0002{FIRMWARE}"), &entry(PART, "\\EFI\\debian\\shimx64.efi"));
        assert!(!Seen::look(&c.at()).beside("sdb").there);
        // A number that is more than one is not taken into a file that is run.
        udev(&c, 2, MICROSOFT_RESERVED, "", "");
        udev(&c, 1, EFI, "vfat", &format!("E:ID_PART_ENTRY_UUID={PART}\nE:ID_FS_UUID=5A80;reboot\n"));
        assert!(!Seen::look(&c.at()).beside("sdb").there);
    }

    #[test]
    fn of_two_places_to_start_from_the_listed_one() {
        let c = two("two-places");
        let other = "11111111-2222-3333-4444-555555555555";
        part(&c, "sda", 4, 4);
        udev(&c, 4, EFI, "vfat", &format!("E:ID_PART_ENTRY_UUID={other}\nE:ID_FS_UUID=1111-2222\n"));
        assert_eq!(Seen::look(&c.at()).beside("sdb").starts.len(), 2, "neither is told apart");
        c.put_bytes(&format!("efi/Boot0002{FIRMWARE}"), &entry(PART, "\\EFI\\Microsoft\\Boot\\bootmgfw.efi"));
        let starts = Seen::look(&c.at()).beside("sdb").starts;
        assert!(starts.len() == 1 && starts[0].part == PART);
    }

    #[test]
    fn the_old_way_to_start() {
        let c = two("old");
        udev(&c, 1, "0x7", "ntfs", "E:ID_PART_ENTRY_FLAGS=0x80\n");
        let b = Seen::look(&c.at()).beside("sdb");
        assert!(b.there && b.starts.is_empty() && !b.listed());
    }

    #[test]
    fn windows_in_two_halves() {
        // It starts from sda, which has nothing else, and its files are on sdb.
        let c = two("halves");
        udev(&c, 3, MICROSOFT_DATA, "ext4", "");
        udev(&c, 17, MICROSOFT_DATA, "ntfs", "");
        c.put_bytes(&format!("efi/Boot0002{FIRMWARE}"), &entry(PART, "\\EFI\\Microsoft\\Boot\\bootmgfw.efi"));
        let seen = Seen::look(&c.at());
        assert!(seen.beside("sda").breaks && !seen.beside("sda").there);
        // Its files erased, what it started from is no Windows that stays.
        assert_eq!(seen.beside("sdb"), Beside::default());
    }

    #[test]
    fn the_computers_list_is_put_in_order() {
        let c = two("order");
        let put = |n: &str, b: &[u8]| c.put_bytes(&format!("efi/{n}{FIRMWARE}"), b);
        put("Boot0000", &[1, 2, 3]);
        put("Boot0002", &entry(PART, "\\EFI\\MICROSOFT\\BOOT\\BOOTMGFW.EFI"));
        put("BootOrder", &[7, 0, 0, 0, 4, 0, 6, 0, 2, 0, 0, 0]);
        let starts = Seen::look(&c.at()).beside("sdb").starts;
        let order = || windows_first(&c.at().efi, &starts, OURS);
        assert_eq!(order(), None, "ours is not there");
        assert_eq!(first(&c.at().efi), Some(First::Windows { ours: false }));
        put("Boot0004", &entry(OURS, "\\EFI\\VERGENCE\\GRUBX64.EFI"));
        put("Boot0006", &entry(OURS, "\\EFI\\BOOT\\BOOTX64.EFI"));
        assert_eq!(order().as_deref(), Some("0002,0004,0006,0000"));
        assert_eq!(first(&c.at().efi), Some(First::Vergence));
        put("BootOrder", &[7, 0, 0, 0, 2, 0, 4, 0, 6, 0, 0, 0]);
        assert_eq!(first(&c.at().efi), Some(First::Windows { ours: true }));
        put("BootOrder", &[7, 0, 0, 0, 4, 0, 6, 0, 0, 0]);
        assert_eq!(order(), None, "Windows was left out of the order");
        assert_eq!(first(&c.at().efi), None);
    }
}
