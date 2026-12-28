//! GPT: a protective MBR, a header and entry array at each end, with CRC32s.
//! UEFI specification, chapter on GUID Partition Table format.

use crate::crc32::crc32;
use crate::{Error, check_sector, guid_on_disk, parse_guid, put_u32, put_u64, write_at};

/// One partition. LBAs are in units of the sector size given to [`write_gpt`].
/// `end_lba` is inclusive. GUIDs are the usual 8-4-4-4-12 text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    pub type_guid: String,
    pub unique_guid: String,
    pub start_lba: u64,
    pub end_lba: u64,
    pub attributes: u64,
    /// Up to 36 characters.
    pub name: String,
}

const ENTRIES: u32 = 128;
const ENTRY_SIZE: u32 = 128;
const HEADER_SIZE: u32 = 92;

/// Write a GPT with `partitions` onto `disk`. `disk_bytes` is the whole disk.
pub fn write_gpt<W: std::io::Write + std::io::Seek>(
    disk: &mut W,
    disk_bytes: u64,
    sector_size: u32,
    disk_guid: &str,
    partitions: &[Partition],
) -> Result<(), Error> {
    let sectors = check_sector(disk_bytes, sector_size)?;
    if sectors < 6 {
        return Err(Error::TooSmall);
    }
    let ss = u64::from(sector_size);
    let entry_bytes = u64::from(ENTRIES) * u64::from(ENTRY_SIZE);
    let entry_sectors = entry_bytes.div_ceil(ss);
    // LBA 0 is the protective MBR, LBA 1 the primary header, then the entries.
    let first_usable = 2 + entry_sectors;
    let last_lba = sectors - 1;
    if last_lba <= first_usable + entry_sectors {
        return Err(Error::TooSmall);
    }
    let last_usable = last_lba - entry_sectors - 1;
    if partitions.len() > ENTRIES as usize {
        return Err(Error::BadPartition);
    }
    let disk_guid = parse_guid(disk_guid)?;
    let mut parsed = Vec::with_capacity(partitions.len());
    for p in partitions {
        parsed.push(check_partition(p, first_usable, last_usable)?);
    }
    for (i, a) in parsed.iter().enumerate() {
        for b in parsed.iter().skip(i + 1) {
            if a.start_lba <= b.end_lba && b.start_lba <= a.end_lba {
                return Err(Error::BadPartition);
            }
            if a.unique_guid == b.unique_guid {
                return Err(Error::BadPartition);
            }
        }
    }

    let mut entries = vec![0u8; (entry_sectors * ss) as usize];
    for (i, p) in parsed.iter().enumerate() {
        let at = i * ENTRY_SIZE as usize;
        entries[at..at + 16].copy_from_slice(&guid_on_disk(&p.type_guid));
        entries[at + 16..at + 32].copy_from_slice(&guid_on_disk(&p.unique_guid));
        put_u64(&mut entries, at + 32, p.start_lba);
        put_u64(&mut entries, at + 40, p.end_lba);
        put_u64(&mut entries, at + 48, p.attributes);
        for (n, c) in p.name.encode_utf16().enumerate() {
            put_u16_at(&mut entries, at + 56 + n * 2, c);
        }
    }
    let entries_crc = crc32(&entries[..entry_bytes as usize]);

    write_protective_mbr(disk, sector_size, last_lba)?;
    let primary_entries_lba = 2;
    let backup_entries_lba = last_lba - entry_sectors;
    write_at(disk, primary_entries_lba * ss, &entries)?;
    write_at(disk, backup_entries_lba * ss, &entries)?;

    let primary = header(&Header {
        sector_size,
        my_lba: 1,
        alternate_lba: last_lba,
        first_usable,
        last_usable,
        disk_guid: &disk_guid,
        entries_lba: primary_entries_lba,
        entries_crc,
    });
    let backup = header(&Header {
        sector_size,
        my_lba: last_lba,
        alternate_lba: 1,
        first_usable,
        last_usable,
        disk_guid: &disk_guid,
        entries_lba: backup_entries_lba,
        entries_crc,
    });
    write_at(disk, ss, &primary)?;
    write_at(disk, last_lba * ss, &backup)?;
    Ok(())
}

struct Ready {
    type_guid: [u8; 16],
    unique_guid: [u8; 16],
    start_lba: u64,
    end_lba: u64,
    attributes: u64,
    name: String,
}

fn check_partition(p: &Partition, first: u64, last: u64) -> Result<Ready, Error> {
    if p.start_lba < first || p.end_lba > last || p.start_lba > p.end_lba {
        return Err(Error::BadPartition);
    }
    let name_len = p.name.chars().count();
    if name_len > 36 || p.name.encode_utf16().count() > 36 || p.name.chars().any(|c| c.is_control()) {
        return Err(Error::BadPartition);
    }
    Ok(Ready {
        type_guid: parse_guid(&p.type_guid)?,
        unique_guid: parse_guid(&p.unique_guid)?,
        start_lba: p.start_lba,
        end_lba: p.end_lba,
        attributes: p.attributes,
        name: p.name.clone(),
    })
}

fn write_protective_mbr<W: std::io::Write + std::io::Seek>(
    disk: &mut W,
    sector_size: u32,
    last_lba: u64,
) -> Result<(), Error> {
    let mut mbr = vec![0u8; sector_size as usize];
    // One partition of type 0xEE covering the disk from LBA 1. CHS is the
    // conventional placeholder: start 0/0/2, end the maximum the field holds.
    let e = 446;
    mbr[e] = 0x00;
    mbr[e + 1] = 0x00;
    mbr[e + 2] = 0x02;
    mbr[e + 3] = 0x00;
    mbr[e + 4] = 0xEE;
    mbr[e + 5] = 0xFF;
    mbr[e + 6] = 0xFF;
    mbr[e + 7] = 0xFF;
    put_u32(&mut mbr, e + 8, 1);
    let size = if last_lba > u64::from(u32::MAX) { u32::MAX } else { last_lba as u32 };
    put_u32(&mut mbr, e + 12, size);
    mbr[510] = 0x55;
    mbr[511] = 0xAA;
    write_at(disk, 0, &mbr)
}

struct Header<'a> {
    sector_size: u32,
    my_lba: u64,
    alternate_lba: u64,
    first_usable: u64,
    last_usable: u64,
    disk_guid: &'a [u8; 16],
    entries_lba: u64,
    entries_crc: u32,
}

fn header(h: &Header<'_>) -> Vec<u8> {
    let mut b = vec![0u8; h.sector_size as usize];
    b[0..8].copy_from_slice(b"EFI PART");
    put_u32(&mut b, 8, 0x0001_0000);
    put_u32(&mut b, 12, HEADER_SIZE);
    put_u64(&mut b, 24, h.my_lba);
    put_u64(&mut b, 32, h.alternate_lba);
    put_u64(&mut b, 40, h.first_usable);
    put_u64(&mut b, 48, h.last_usable);
    b[56..72].copy_from_slice(&guid_on_disk(h.disk_guid));
    put_u64(&mut b, 72, h.entries_lba);
    put_u32(&mut b, 80, ENTRIES);
    put_u32(&mut b, 84, ENTRY_SIZE);
    put_u32(&mut b, 88, h.entries_crc);
    let header_crc = crc32(&b[..HEADER_SIZE as usize]);
    put_u32(&mut b, 16, header_crc);
    b
}

fn put_u16_at(buf: &mut [u8], at: usize, v: u16) {
    buf[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
