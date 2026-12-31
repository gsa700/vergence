//! How the disk is divided, and the table that says so.
//!
//! | Part | Size | What |
//! |---|---|---|
//! | 1 | 1 MiB | the boot loader's own, for a computer that starts the old BIOS way |
//! | 2 | 512 MiB | EFI: the boot loader, for one that starts by UEFI |
//! | 3 | 2 GiB | /boot: kernels, never encrypted; room for those older snapshots need |
//! | 4 | the rest | the system (Btrfs), encrypted if chosen |
//!
//! With both 1 and 2 the same disk starts either way. Each part has a number
//! made at random for this install, and is known by it from then on.

use std::io::{Read, Seek, SeekFrom, Write};

use vergence_diskfmt as fmt;

const MIB: u64 = 1024 * 1024;

/// The smallest disk: the system unpacked, /boot, and room to live in.
pub const SMALLEST: u64 = 16_000_000_000;

/// What the table calls the system until everything is done, and after.
pub const UNFINISHED: &str = "Vergence, not finished";
pub const FINISHED: &str = "Vergence";

const BIOS: &str = "21686148-6449-6E6F-744E-656564454649";
const EFI: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
const BOOT: &str = "BC13C2FF-59E6-4262-A352-B275FD6F7172";
const ROOT: &str = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
const LUKS: &str = "CA7D7CCB-63ED-4C53-861C-1742536059CC";

/// Nine numbers of 16 bytes, and one of four.
const RANDOM: usize = 9 * 16 + 4;

/// The numbers of one install: none is used twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbers {
    pub disk: String,
    /// The table's numbers for the four partitions.
    pub parts: [String; 4],
    pub luks: String,
    pub boot: String,
    pub root: String,
    /// The EFI partition's: eight hexadecimal digits.
    pub efi: String,
    /// What D-Bus knows this computer by: 32 hexadecimal digits.
    pub machine: String,
}

impl Numbers {
    pub fn new() -> std::io::Result<Numbers> {
        let mut random = [0u8; RANDOM];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
        Ok(Numbers::from(random))
    }

    fn from(random: [u8; RANDOM]) -> Numbers {
        let guid = |n: usize| {
            let mut g: [u8; 16] = std::array::from_fn(|i| random[n * 16 + i]);
            // A random one says so (RFC 9562, version 4).
            g[6] = g[6] & 0x0F | 0x40;
            g[8] = g[8] & 0x3F | 0x80;
            let hex: Vec<String> = g.iter().map(|b| format!("{b:02x}")).collect();
            [&hex[..4], &hex[4..6], &hex[6..8], &hex[8..10], &hex[10..]].map(|p| p.concat()).join("-")
        };
        Numbers {
            disk: guid(0),
            parts: [1, 2, 3, 4].map(guid),
            luks: guid(5),
            boot: guid(6),
            root: guid(7),
            machine: guid(8).replace('-', ""),
            efi: random[9 * 16..].iter().map(|b| format!("{b:02X}")).collect(),
        }
    }

    /// The EFI file system's number as udev and fstab have it.
    pub fn efi_written(&self) -> String {
        format!("{}-{}", &self.efi[..4], &self.efi[4..])
    }
}

/// The four partitions, in sectors of the disk's own size.
pub fn parts(bytes: u64, sector: u32, encrypt: bool, n: &Numbers) -> Result<Vec<fmt::Partition>, fmt::Error> {
    if !matches!(sector, 512 | 4096) || !bytes.is_multiple_of(u64::from(sector)) {
        return Err(fmt::Error::BadSectorSize);
    }
    if bytes < SMALLEST {
        return Err(fmt::Error::TooSmall);
    }
    let per = MIB / u64::from(sector);
    let all = bytes / MIB;
    // In mebibytes: where each begins. The last one is left for the table's second copy.
    let at = [1, 2, 2 + 512, 2 + 512 + 2048, all - 1];
    let kinds =
        [(BIOS, "BIOS start"), (EFI, "EFI"), (BOOT, "Vergence boot"), (if encrypt { LUKS } else { ROOT }, UNFINISHED)];
    Ok(kinds
        .iter()
        .enumerate()
        .map(|(i, (kind, name))| fmt::Partition {
            type_guid: (*kind).into(),
            unique_guid: n.parts[i].clone(),
            start_lba: at[i] * per,
            end_lba: at[i + 1] * per - 1,
            attributes: 0,
            name: (*name).into(),
        })
        .collect())
}

/// A stretch of the disk that something was on: an old partition, or all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    pub start: u64,
    pub len: u64,
}

/// Takes away what an old file system, pool, array or table is known by: the
/// first and last mebibyte of each stretch. A new table alone leaves them, and
/// a RAID's or a ZFS pool's marks at the end would be found again at a start.
pub fn clear<D: Write + Seek>(disk: &mut D, bytes: u64, old: &[Stretch]) -> Result<(), fmt::Error> {
    let zeros = vec![0u8; MIB as usize];
    let mut at = |start: u64, len: u64| -> Result<(), fmt::Error> {
        disk.seek(SeekFrom::Start(start))?;
        disk.write_all(&zeros[..len as usize])?;
        Ok(())
    };
    // The disk itself first: its table is gone before what it points to.
    for s in std::iter::once(&Stretch { start: 0, len: bytes }).chain(old) {
        let end = s.start.saturating_add(s.len).min(bytes);
        if s.start >= end {
            continue;
        }
        at(s.start, (end - s.start).min(MIB))?;
        at(end - (end - s.start).min(MIB), (end - s.start).min(MIB))?;
    }
    Ok(())
}

pub fn write<D: Write + Seek>(
    disk: &mut D,
    bytes: u64,
    sector: u32,
    encrypt: bool,
    n: &Numbers,
) -> Result<(), fmt::Error> {
    fmt::write_gpt(disk, bytes, sector, &n.disk, &parts(bytes, sector, encrypt, n)?)
}

/// The same table again, with the system called by its name. The boot
/// loader's first piece, in front of the table by now, is left as it is.
pub fn finish<D: Write + Seek>(
    disk: &mut D,
    bytes: u64,
    sector: u32,
    encrypt: bool,
    n: &Numbers,
) -> Result<(), fmt::Error> {
    let mut parts = parts(bytes, sector, encrypt, n)?;
    parts[3].name = FINISHED.into();
    fmt::write_gpt(&mut KeepLoader { disk, at: 0 }, bytes, sector, &n.disk, &parts)
}

/// Passes over what is written to the disk's first 440 bytes.
struct KeepLoader<'a, D> {
    disk: &'a mut D,
    at: u64,
}

const LOADER: u64 = 440;

impl<D: Write + Seek> Write for KeepLoader<'_, D> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let n = if self.at < LOADER {
            let n = bytes.len().min((LOADER - self.at) as usize);
            self.disk.seek(SeekFrom::Current(n as i64))?;
            n
        } else {
            self.disk.write(bytes)?
        };
        self.at += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.disk.flush()
    }
}

impl<D: Seek> Seek for KeepLoader<'_, D> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = self.disk.seek(to)?;
        Ok(self.at)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeSet;

    pub(crate) fn numbers() -> Numbers {
        Numbers::from(std::array::from_fn(|i| i as u8))
    }

    #[test]
    fn the_parts_follow_each_other() {
        for (bytes, sector) in [(SMALLEST, 512), (25_769_803_776, 512), (4_000_787_030_016, 4096)] {
            let p = parts(bytes, sector, true, &numbers()).unwrap();
            assert_eq!(p.len(), 4);
            for w in p.windows(2) {
                assert_eq!(w[0].end_lba + 1, w[1].start_lba);
            }
            let sector = u64::from(sector);
            assert!(p.iter().all(|p| (p.start_lba * sector).is_multiple_of(MIB)));
            assert_eq!((p[2].end_lba + 1 - p[2].start_lba) * sector, 2048 * MIB);
            // The table's second copy has its room.
            assert!((p[3].end_lba + 1) * sector + 34 * sector.max(512) <= bytes);
        }
        assert!(parts(SMALLEST - 512, 512, true, &numbers()).is_err());
        assert!(parts(SMALLEST + 1, 512, true, &numbers()).is_err());
    }

    #[test]
    fn the_last_word_leaves_the_loader() {
        for sector in [512u32, 4096] {
            // Only the start is looked at: the second copy is far out, so the
            // disk is a file with a hole in it.
            let path = std::env::temp_dir().join(format!("vergence-install-finish-{}-{sector}", std::process::id()));
            let mut f = std::fs::File::options().read(true).write(true).create_new(true).open(&path).unwrap();
            f.set_len(SMALLEST).unwrap();
            let start = |f: &mut std::fs::File| {
                let mut b = vec![0u8; 34 * sector as usize];
                f.seek(SeekFrom::Start(0)).unwrap();
                f.read_exact(&mut b).unwrap();
                b
            };
            write(&mut f, SMALLEST, sector, true, &numbers()).unwrap();
            let table = start(&mut f);
            f.seek(SeekFrom::Start(0)).unwrap();
            f.write_all(&[0xEB; LOADER as usize]).unwrap();
            finish(&mut f, SMALLEST, sector, true, &numbers()).unwrap();
            let now = start(&mut f);
            std::fs::remove_file(&path).unwrap();
            assert!(now[..440].iter().all(|b| *b == 0xEB));
            assert_eq!(now[440..sector as usize], table[440..sector as usize], "the rest of the first sector");
            let has = |b: &[u8], name: &str| {
                let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
                b.windows(name.len()).any(|w| w == name)
            };
            assert!(has(&table, UNFINISHED) && !has(&now, UNFINISHED) && has(&now, FINISHED));
        }
    }

    #[test]
    fn no_number_is_used_twice() {
        let n = numbers();
        let all: BTreeSet<_> = n.parts.iter().chain([&n.disk, &n.luks, &n.boot, &n.root, &n.machine]).collect();
        assert_eq!(all.len(), 9);
        assert!(n.machine.len() == 32 && n.machine.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!((n.efi.as_str(), n.efi_written().as_str()), ("90919293", "9091-9293"));
        assert_ne!(Numbers::new().unwrap(), Numbers::new().unwrap());
    }

    #[test]
    fn old_marks_go_at_both_ends() {
        let bytes = 40 * MIB;
        let mut disk = std::io::Cursor::new(vec![7u8; bytes as usize]);
        // The last one says it is longer than the disk.
        let old = [Stretch { start: 4 * MIB, len: 8 * MIB }, Stretch { start: 39 * MIB + 512, len: 90 * MIB }];
        clear(&mut disk, bytes, &old).unwrap();
        let d = disk.into_inner();
        assert_eq!(d.len() as u64, bytes);
        let zero = |a: u64, b: u64| d[a as usize..b as usize].iter().all(|b| *b == 0);
        assert!(zero(0, MIB) && zero(4 * MIB, 5 * MIB) && zero(11 * MIB, 12 * MIB) && zero(39 * MIB, 40 * MIB));
        assert!(d[(5 * MIB) as usize] == 7 && d[(12 * MIB) as usize] == 7);
    }
}
