//! What an erase writes, and in what order. It has the drive open already and
//! knows nothing of where it came from; it is run where it can do nothing else
//! (run.rs).
//!
//! The order is so that a drive pulled out at any moment is never left with a
//! table that names a volume that is not whole: the old table goes first, the
//! new one comes last, and each step is on the drive before the next begins.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};

use vergence_diskfmt as fmt;

use super::{Erase, Format};

/// Where the volume begins, and what its end is a multiple of; also how much is
/// cleared at each end, which is where file systems, pools and tables are known by.
const MIB: u64 = 1024 * 1024;

/// A drive being written.
pub trait Drive: Write + Seek {
    /// What was written so far is on the drive when this returns.
    fn settle(&mut self) -> io::Result<()>;
}

impl Drive for std::fs::File {
    fn settle(&mut self) -> io::Result<()> {
        self.sync_all()
    }
}

/// Why an erase stopped after it had begun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrong {
    Write(fmt::Error),
    Read,
    /// It gave back something else than was written.
    Differs,
}

impl From<fmt::Error> for Wrong {
    fn from(e: fmt::Error) -> Self {
        Wrong::Write(e)
    }
}

impl From<io::Error> for Wrong {
    fn from(e: io::Error) -> Self {
        Wrong::Write(e.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Table {
    Gpt,
    /// The older one, which everything reads: cameras, car stereos and printers
    /// often read no other.
    Mbr,
}

/// Everything an erase will write, decided before anything is.
#[derive(Debug, Clone)]
pub struct Plan {
    bytes: u64,
    sector: u32,
    table: Table,
    /// The volume, in sectors.
    start: u64,
    sectors: u64,
    format: Format,
    name: String,
    /// For the numbers that tell this disk and volume from others.
    random: [u8; 40],
}

impl Plan {
    /// An error: this drive cannot hold it. Nothing has been written then.
    pub fn new(ask: &Erase, sector: u32, random: [u8; 40]) -> Result<Plan, fmt::Error> {
        if !matches!(sector, 512 | 4096) || !ask.bytes.is_multiple_of(u64::from(sector)) {
            return Err(fmt::Error::BadSectorSize);
        }
        let (all, mib) = (ask.bytes / u64::from(sector), MIB / u64::from(sector));
        // For every drive it can address: a camera's card in a USB reader looks
        // like any stick.
        let table = if all <= u64::from(u32::MAX) { Table::Mbr } else { Table::Gpt };
        // The last mebibyte is the second copy of a GPT's; left free by both.
        let sectors = (all / mib).checked_sub(2).filter(|n| *n > 0).ok_or(fmt::Error::TooSmall)? * mib;
        let plan = Plan {
            bytes: ask.bytes,
            sector,
            table,
            start: mib,
            sectors,
            format: ask.format,
            name: ask.name.clone(),
            random,
        };
        // Tried on nothing first: what the writers refuse, they refuse here.
        let mut nowhere = Nowhere(0);
        plan.volume(&mut nowhere)?;
        plan.table(&mut nowhere)?;
        Ok(plan)
    }

    fn number(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.random[at], self.random[at + 1], self.random[at + 2], self.random[at + 3]])
    }

    fn guid(&self, at: usize) -> String {
        let mut g: [u8; 16] = std::array::from_fn(|i| self.random[at + i]);
        // A random one says so (RFC 9562, version 4).
        g[6] = g[6] & 0x0F | 0x40;
        g[8] = g[8] & 0x3F | 0x80;
        let hex: Vec<String> = g.iter().map(|b| format!("{b:02X}")).collect();
        [&hex[..4], &hex[4..6], &hex[6..8], &hex[8..10], &hex[10..]].map(|p| p.concat()).join("-")
    }

    fn volume<W: Write + Seek>(&self, disk: &mut W) -> Result<(), fmt::Error> {
        let sector = u64::from(self.sector);
        let len = self.sectors * sector;
        let mut v = fmt::Within::new(disk, self.start * sector, len);
        let number = self.number(0);
        match self.format {
            Format::ExFat => fmt::write_exfat(&mut v, len, self.sector, &self.name, number, self.start),
            Format::Fat32 => fmt::write_fat32(&mut v, len, self.sector, &self.name, number, self.start as u32),
        }
    }

    fn table<W: Write + Seek>(&self, disk: &mut W) -> Result<(), fmt::Error> {
        match self.table {
            Table::Mbr => {
                let kind = match self.format {
                    Format::ExFat => fmt::MBR_EXFAT,
                    Format::Fat32 => fmt::MBR_FAT32,
                };
                fmt::write_mbr(disk, self.bytes, self.sector, self.number(4), kind, self.start, self.sectors)
            }
            Table::Gpt => {
                let one = fmt::Partition {
                    // "Basic data": what exFAT is kept in everywhere.
                    type_guid: "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7".into(),
                    unique_guid: self.guid(8),
                    start_lba: self.start,
                    end_lba: self.start + self.sectors - 1,
                    attributes: 0,
                    name: self.name.clone(),
                };
                fmt::write_gpt(disk, self.bytes, self.sector, &self.guid(24), &[one])
            }
        }
    }
}

/// Erases the drive open as `to`, and reads what was written back through
/// `from`: the same drive, opened so that it is the drive that answers and not
/// this computer's memory of it.
pub fn erase<D: Drive, R: Read + Seek>(to: &mut D, from: &mut R, plan: &Plan) -> Result<(), Wrong> {
    let sector = u64::from(plan.sector);
    let (start, end) = (plan.start * sector, (plan.start + plan.sectors) * sector);
    let mut to = Keeping { to, at: 0, unit: sector, kept: BTreeMap::new() };
    // The old table, both copies.
    to.clear(0)?;
    to.clear(plan.bytes - MIB)?;
    to.to.settle()?;
    // Then what an old volume or pool there would be known by.
    to.clear(start)?;
    to.clear(end - MIB)?;
    to.to.settle()?;
    plan.volume(&mut to)?;
    to.to.settle()?;
    to.compare(from)?;
    plan.table(&mut to)?;
    to.to.settle()?;
    to.compare(from)
}

/// Remembers what each sector was last given, for comparing.
struct Keeping<'a, D> {
    to: &'a mut D,
    at: u64,
    unit: u64,
    /// By sector; None: zeros, which is most of them.
    kept: BTreeMap<u64, Option<Box<[u8]>>>,
}

impl<D: Drive> Keeping<'_, D> {
    fn clear(&mut self, from: u64) -> Result<(), Wrong> {
        self.seek(SeekFrom::Start(from))?;
        Ok(self.write_all(&vec![0; MIB as usize])?)
    }

    /// What was kept is what `from` gives; then it is let go of.
    fn compare<R: Read + Seek>(&mut self, from: &mut R) -> Result<(), Wrong> {
        let unit = self.unit as usize;
        let most = MIB as usize / unit;
        let mut space = Aligned::new();
        let kept = std::mem::take(&mut self.kept);
        let mut left = kept.iter().peekable();
        while let Some((first, content)) = left.next() {
            let mut run = vec![content];
            while run.len() < most
                && let Some((_, c)) = left.next_if(|(n, _)| **n == first + run.len() as u64)
            {
                run.push(c);
            }
            let got = &mut space.bytes()[..run.len() * unit];
            from.seek(SeekFrom::Start(first * self.unit))
                .and_then(|_| from.read_exact(got))
                .map_err(|_| Wrong::Read)?;
            let same = got.chunks(unit).zip(run).all(|(g, c)| match c {
                Some(c) => *g == **c,
                None => g.iter().all(|b| *b == 0),
            });
            if !same {
                return Err(Wrong::Differs);
            }
        }
        Ok(())
    }
}

impl<D: Drive> Write for Keeping<'_, D> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.to.seek(SeekFrom::Start(self.at))?;
        self.to.write_all(buf)?;
        let mut rest = buf;
        while !rest.is_empty() {
            let (sector, from) = (self.at / self.unit, (self.at % self.unit) as usize);
            let n = rest.len().min(self.unit as usize - from);
            let (piece, after) = rest.split_at(n);
            let whole = n == self.unit as usize;
            if whole && piece.iter().all(|b| *b == 0) {
                self.kept.insert(sector, None);
            } else if whole {
                self.kept.insert(sector, Some(piece.into()));
            } else if let Some(c) = self.kept.get_mut(&sector) {
                c.get_or_insert_with(|| vec![0; self.unit as usize].into())[from..from + n].copy_from_slice(piece);
            } else {
                // Its other bytes are not known, so it could not be compared.
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "part of a sector not written before"));
            }
            self.at += n as u64;
            rest = after;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<D> Seek for Keeping<'_, D> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        seek_from_start(&mut self.at, to)
    }
}

/// A mebibyte at an address the drive can read into directly.
struct Aligned(Vec<Page>);

#[derive(Clone)]
#[repr(align(4096))]
struct Page(#[expect(dead_code, reason = "read as plain bytes")] [u8; 4096]);

impl Aligned {
    fn new() -> Aligned {
        Aligned(vec![Page([0; 4096]); MIB as usize / 4096])
    }

    fn bytes(&mut self) -> &mut [u8] {
        let len = self.0.len() * 4096;
        // SAFETY: that many pages side by side, each 4096 plain bytes, ours.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), len) }
    }
}

/// Takes everything and keeps nothing.
struct Nowhere(u64);

impl Write for Nowhere {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Nowhere {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        seek_from_start(&mut self.0, to)
    }
}

/// The writers name each place from the start.
fn seek_from_start(at: &mut u64, to: SeekFrom) -> io::Result<u64> {
    let SeekFrom::Start(n) = to else { return Err(io::ErrorKind::Unsupported.into()) };
    *at = n;
    Ok(n)
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
