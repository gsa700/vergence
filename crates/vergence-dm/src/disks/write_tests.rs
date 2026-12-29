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

/// An image in memory; with a place past which it cannot be read.
struct Made(Vec<u8>, usize);

impl Image for Made {
    fn read_at(&self, to: &mut [u8], at: u64) -> io::Result<()> {
        let end = at as usize + to.len();
        if end > self.1 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        to.copy_from_slice(&self.0[at as usize..end]);
        Ok(())
    }
}

/// No sector of it is like another, none is empty, and the first is a table's.
fn made(len: usize) -> Made {
    let mut b: Vec<u8> = (0..len).map(|i| ((i / 512) as u64 * 31 + i as u64) as u8 | 1).collect();
    for (n, s) in b.chunks_mut(512).enumerate() {
        let n = (n as u32 + 1).to_le_bytes();
        let most = s.len().min(4);
        s[..most].copy_from_slice(&n[..most]);
    }
    Made(b, usize::MAX)
}

fn write_it(disk: &std::cell::RefCell<Fake>, image: &Made, said: &mut Vec<(Step, u64)>) -> Result<(), Wrong> {
    let len = image.0.len() as u64;
    super::image(&mut Shared(disk), &mut Back(disk, 0, None), SMALL, image, len, |s, n| said.push((s, n)))
}

fn holds(disk: &Fake, image: &Made) -> bool {
    image.0.chunks(512).enumerate().all(|(n, b)| {
        let s = disk.sector(n as u64);
        s[..b.len()] == *b && s[b.len()..].iter().all(|b| *b == 0)
    })
}

const PIECE: usize = CHUNK as usize;

#[test]
fn an_image_is_on_the_drive_whatever_its_size() {
    let sizes = [1, 511, 4096, 4097, 70_000, PIECE - 1, PIECE, PIECE + 1, 3 * PIECE + 513, SMALL as usize];
    for len in sizes {
        let (disk, image, mut said) = (std::cell::RefCell::new(Fake::new(SMALL)), made(len), Vec::new());
        assert_eq!(write_it(&disk, &image, &mut said), Ok(()), "{len}");
        let disk = disk.into_inner();
        assert!(holds(&disk, &image), "{len}");
        // Beyond it, the end is cleared and the rest is as it was.
        if len < SMALL as usize {
            assert_eq!(disk.sector(SMALL / 512 - 1), [0; 512]);
            assert_eq!(disk.sector((SMALL - MIB) / 512 - 1), [JUNK; 512]);
        }
        assert!(said.is_sorted() && said.iter().all(|(_, n)| *n <= len as u64), "{said:?}");
        assert_eq!(said.last().unwrap().0, Step::Finishing);
    }
}

#[test]
fn a_drive_pulled_out_at_any_moment_never_looks_like_the_image() {
    let mut rng = vergence_fuzz::Rng::new(0x1A6E_0001);
    let image = made(2 * PIECE + 1000);
    let whole = std::cell::RefCell::new(Fake::new(SMALL));
    whole.borrow_mut().writes_left = 1000;
    write_it(&whole, &image, &mut Vec::new()).unwrap();
    let writes = 1000 - whole.borrow().writes_left;
    assert_eq!(writes, 7, "two ends, two pieces, and the first in three");
    let first = |d: &Fake, n: u64| d.sector(n) == image.0[n as usize * 512..][..512];
    for stop in 0..writes {
        for _ in 0..6 {
            let disk = std::cell::RefCell::new(Fake::new(SMALL));
            disk.borrow_mut().writes_left = stop;
            assert!(matches!(write_it(&disk, &image, &mut Vec::new()), Err(Wrong::Write(_))));
            let mut disk = disk.into_inner();
            disk.pulled(&mut rng);
            // Nothing of its beginning until all behind it is there, and its
            // head only after that.
            let begun = (0..PIECE as u64 / 512).any(|n| first(&disk, n));
            let behind = image.0[PIECE..].chunks(512).enumerate();
            let there = behind.into_iter().all(|(n, b)| disk.sector((PIECE / 512 + n) as u64)[..b.len()] == *b);
            assert!(!begun || there, "stopped at {stop}");
            assert!(!first(&disk, 0), "stopped at {stop}");
            // Where a disc's volume says what it is: after all beyond the first mebibyte.
            let rest = (MIB / 512..PIECE as u64 / 512).all(|n| first(&disk, n));
            assert!(!(8..MIB / 512).any(|n| first(&disk, n)) || rest, "stopped at {stop}");
            if stop > 0 {
                assert_ne!(disk.sector(0), [0xAB; 512], "the old table");
            }
        }
    }
}

#[test]
fn a_drive_that_does_not_keep_an_image_is_found_out() {
    let image = made(3 * PIECE);
    let len = image.0.len() as u64;
    for bad in [0, 7, 8, PIECE as u64 / 512, len / 512 - 1] {
        let disk = std::cell::RefCell::new(Fake::new(SMALL));
        let mut back = Back(&disk, 0, Some(bad));
        let r = super::image(&mut Shared(&disk), &mut back, SMALL, &image, len, |_, _| {});
        assert_eq!(r, Err(Wrong::Differs), "sector {bad}");
    }
}

/// A drive that has `has` bytes and begins again at its start after them.
struct Liar<'a>(&'a std::cell::RefCell<Fake>, u64, u64);

impl Liar<'_> {
    fn each(&mut self, len: usize, mut f: impl FnMut(&mut Fake, usize, u64)) {
        for i in (0..len).step_by(512) {
            f(&mut self.0.borrow_mut(), i, (self.2 + i as u64) % self.1);
        }
        self.2 += len as u64;
    }
}

impl Write for Liar<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.each(b.len(), |d, i, at| d.put(at, &b[i..i + 512]));
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Liar<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.each(b.len(), |d, i, at| b[i..i + 512].copy_from_slice(&d.sector(at / 512)));
        Ok(b.len())
    }
}

impl Seek for Liar<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        seek_from_start(&mut self.2, to)
    }
}

impl Drive for Liar<'_> {
    fn settle(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_drive_with_less_room_than_it_says_is_found_out() {
    let image = made(5 * PIECE);
    let len = image.0.len() as u64;
    // Less by a sector, by most of a piece, by a piece, by more.
    for less in [512, PIECE as u64 - 512, PIECE as u64, 2 * PIECE as u64 + 512] {
        let disk = std::cell::RefCell::new(Fake::new(SMALL));
        let has = len - less;
        let r = super::image(&mut Liar(&disk, has, 0), &mut Liar(&disk, has, 0), SMALL, &image, len, |_, _| {});
        assert_eq!(r, Err(Wrong::Differs), "less by {less}");
    }
}

#[test]
fn a_drive_with_a_little_less_room_is_found_out_under_zeros() {
    const K: usize = 1024;
    let mut image = made(4 * PIECE + 512 * K);
    // As in many: nothing between the table and the first mebibyte, nor at the end.
    image.0[64 * K..1024 * K].fill(0);
    image.0[4 * PIECE..].fill(0);
    let (len, has) = (image.0.len() as u64, (4 * PIECE - 64 * K) as u64);
    let disk = std::cell::RefCell::new(Fake::new(SMALL));
    let r = super::image(&mut Liar(&disk, has, 0), &mut Liar(&disk, has, 0), SMALL, &image, len, |_, _| {});
    assert_eq!(r, Err(Wrong::Differs));
}

#[test]
fn an_image_that_cannot_be_read_is_not_written_or_not_whole() {
    let mut image = made(3 * PIECE);
    image.1 = 100;
    let disk = std::cell::RefCell::new(Fake::new(SMALL));
    assert_eq!(write_it(&disk, &image, &mut Vec::new()), Err(Wrong::NoImage));
    assert_eq!(disk.borrow().sector(0), [0xAB; 512], "nothing was changed");
    image.1 = 2 * PIECE + 100;
    assert_eq!(write_it(&disk, &image, &mut Vec::new()), Err(Wrong::Image));
    assert_eq!(disk.borrow().sector(0), [0; 512]);
}
