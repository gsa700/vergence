use super::*;
use crate::disks::Erase;

/// A drive in memory, by sectors of 512; what was never written is junk. It
/// can stop answering after some writes, and then what was not settled may or
/// may not have reached it.
struct Fake {
    bytes: u64,
    at: u64,
    on_it: BTreeMap<u64, [u8; 512]>,
    waiting: Vec<(u64, Vec<u8>)>,
    writes_left: usize,
    settles: usize,
}

const JUNK: u8 = 0xEE;

impl Fake {
    fn new(bytes: u64) -> Fake {
        let mut f =
            Fake { bytes, at: 0, on_it: BTreeMap::new(), waiting: Vec::new(), writes_left: usize::MAX, settles: 0 };
        // The table it came with, at both ends.
        for s in [0, 1, bytes / 512 - 1] {
            f.on_it.insert(s, [0xAB; 512]);
        }
        f
    }

    fn sector(&self, n: u64) -> [u8; 512] {
        self.on_it.get(&n).copied().unwrap_or([JUNK; 512])
    }

    fn put(&mut self, at: u64, b: &[u8]) {
        for (i, chunk) in b.chunks(512).enumerate() {
            let mut whole = self.sector(at / 512 + i as u64);
            whole[..chunk.len()].copy_from_slice(chunk);
            self.on_it.insert(at / 512 + i as u64, whole);
        }
    }

    /// Pulled out: each write not settled got there, or did not.
    fn pulled(&mut self, rng: &mut vergence_fuzz::Rng) {
        for (at, b) in std::mem::take(&mut self.waiting) {
            for (i, chunk) in b.chunks(512).enumerate() {
                if rng.one_in(2) {
                    self.put(at + i as u64 * 512, chunk);
                }
            }
        }
    }
}

impl Write for Fake {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        assert!(self.at + b.len() as u64 <= self.bytes, "past the drive's end");
        if self.writes_left == 0 {
            return Err(io::Error::from_raw_os_error(5));
        }
        self.writes_left -= 1;
        // The kernel's cache fills a sector from the drive; here whole ones
        // are kept, with what waits for them.
        let (first, skip) = (self.at / 512, (self.at % 512) as usize);
        let count = (skip + b.len()).div_ceil(512);
        let mut whole: Vec<u8> = (0..count as u64).flat_map(|i| self.sector(first + i)).collect();
        for (at, w) in &self.waiting {
            for (i, chunk) in w.chunks(512).enumerate() {
                if let Some(n) = (at / 512 + i as u64).checked_sub(first).filter(|n| *n < count as u64) {
                    whole[n as usize * 512..][..512].copy_from_slice(chunk);
                }
            }
        }
        whole[skip..skip + b.len()].copy_from_slice(b);
        self.waiting.push((first * 512, whole));
        self.at += b.len() as u64;
        Ok(b.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Fake {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        seek_from_start(&mut self.at, to)
    }
}

/// Settling reaches both: the test reads the same drive back.
struct Shared<'a>(&'a std::cell::RefCell<Fake>);

impl Write for Shared<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Shared<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.0.borrow_mut().seek(to)
    }
}

impl Drive for Shared<'_> {
    fn settle(&mut self) -> io::Result<()> {
        let mut f = self.0.borrow_mut();
        f.settles += 1;
        for (at, b) in std::mem::take(&mut f.waiting) {
            f.put(at, &b);
        }
        Ok(())
    }
}

/// What the drive gives back; with a sector that does not keep what it is given.
struct Back<'a>(&'a std::cell::RefCell<Fake>, u64, Option<u64>);

impl Read for Back<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        assert!(self.1.is_multiple_of(512) && b.len().is_multiple_of(512) && b.as_ptr().addr().is_multiple_of(4096));
        for chunk in b.chunks_mut(512) {
            chunk.copy_from_slice(&self.0.borrow().sector(self.1 / 512));
            if self.2 == Some(self.1 / 512) {
                chunk[100] ^= 1;
            }
            self.1 += 512;
        }
        Ok(b.len())
    }
}

impl Seek for Back<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        seek_from_start(&mut self.1, to)
    }
}

fn ask(disk: &str, bytes: u64, format: &str) -> Erase {
    Erase::parse(&[disk, "7", &bytes.to_string(), format, "BACKUP"]).unwrap()
}

fn random() -> [u8; 40] {
    std::array::from_fn(|i| i as u8 * 5 + 1)
}

const SMALL: u64 = 80 * 1024 * 1024;

fn kinds() -> [Plan; 4] {
    let mut all = [("exfat", 512), ("fat32", 512), ("exfat", 512), ("exfat", 4096)]
        .map(|(f, s)| Plan::new(&ask("sdb", SMALL, f), s, random()).unwrap());
    // What a drive of more than two terabytes gets.
    all[2].table = Table::Gpt;
    all[3].table = Table::Gpt;
    all
}

#[test]
fn which_table_a_drive_gets() {
    let table = |disk, bytes, format| Plan::new(&ask(disk, bytes, format), 512, random()).unwrap().table;
    assert_eq!(table("sdb", 32_010_928_128, "exfat"), Table::Mbr);
    assert_eq!(table("sdb", 32_010_928_128, "fat32"), Table::Mbr);
    assert_eq!(table("mmcblk0", 63_864_569_856, "exfat"), Table::Mbr);
    assert_eq!(table("mmcblk0", 4_000_787_030_016, "exfat"), Table::Gpt, "more than the older one can say");
}

#[test]
fn a_plan_that_cannot_be_is_refused_before_anything_is_written() {
    assert!(Plan::new(&ask("sdb", SMALL + 512, "exfat"), 4096, random()).is_err());
    assert!(Plan::new(&ask("sdb", SMALL, "exfat"), 1024, random()).is_err());
    // FAT32 with sectors of 4096 has too few clusters on a small drive.
    assert!(Plan::new(&ask("sdb", SMALL, "fat32"), 4096, random()).is_err());
}

#[test]
fn a_drive_pulled_out_at_any_moment_never_names_a_broken_volume() {
    let mut rng = vergence_fuzz::Rng::new(0xE2A5_ED15);
    for plan in kinds() {
        let whole = std::cell::RefCell::new(Fake::new(SMALL));
        whole.borrow_mut().writes_left = 1_000_000;
        erase(&mut Shared(&whole), &mut Back(&whole, 0, None), &plan).unwrap();
        let writes = 1_000_000 - whole.borrow().writes_left;
        let whole = whole.into_inner();
        assert!(whole.settles >= 4 && writes > 10, "{writes}");
        let sector = u64::from(plan.sector) / 512;
        let volume = plan.start * sector..(plan.start + plan.sectors) * sector;
        for stop in 0..writes {
            for _ in 0..3 {
                let disk = std::cell::RefCell::new(Fake::new(SMALL));
                disk.borrow_mut().writes_left = stop;
                let r = erase(&mut Shared(&disk), &mut Back(&disk, 0, None), &plan);
                assert_eq!(r, Err(Wrong::Write(fmt::Error::Io(io::Error::from_raw_os_error(5).kind(), Some(5)))));
                let mut disk = disk.into_inner();
                disk.pulled(&mut rng);
                let inside = |d: &Fake| d.on_it.range(volume.clone()).map(|(n, b)| (*n, *b)).collect::<Vec<_>>();
                let last = SMALL / 512 - 1;
                let ends = [disk.sector(0), disk.sector(sector), disk.sector(last), disk.sector(last + 1 - sector)];
                let old = ends.contains(&[0xAB; 512]);
                let new = ends.iter().any(|s| s[510..] == [0x55, 0xAA] || s.starts_with(b"EFI PART"));
                assert!(!old || inside(&disk).is_empty(), "stopped at {stop}: the old table over a changed drive");
                assert!(!new || inside(&disk) == inside(&whole), "stopped at {stop}: a table before its volume");
            }
        }
    }
}

#[test]
fn a_drive_that_does_not_keep_what_it_is_given_is_found_out() {
    for plan in kinds() {
        let sector = u64::from(plan.sector) / 512;
        for bad in [0, sector, plan.start * sector, plan.start * sector + 24 * sector] {
            let disk = std::cell::RefCell::new(Fake::new(SMALL));
            let r = erase(&mut Shared(&disk), &mut Back(&disk, 0, Some(bad)), &plan);
            assert_eq!(r, Err(Wrong::Differs), "sector {bad}");
        }
    }
}
