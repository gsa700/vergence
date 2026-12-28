//! The older partition table, for devices that read no other: one partition in
//! the first sector. Its numbers have 32 bits.

use crate::{Error, check_sector, put_u32, write_at};

/// A partition's kind, as its one byte says it.
pub const MBR_EXFAT: u8 = 0x07;
/// FAT32, found by sector number and not by cylinder.
pub const MBR_FAT32: u8 = 0x0C;

/// Write a table with one partition onto `disk`: `sectors` of it from `start`,
/// in units of the sector size. `signature` tells this disk from others.
pub fn write_mbr<W: std::io::Write + std::io::Seek>(
    disk: &mut W,
    disk_bytes: u64,
    sector_size: u32,
    signature: u32,
    kind: u8,
    start: u64,
    sectors: u64,
) -> Result<(), Error> {
    let all = check_sector(disk_bytes, sector_size)?;
    let end = start.checked_add(sectors).ok_or(Error::Overflow)?;
    if start == 0 || sectors == 0 || end > all {
        return Err(Error::BadPartition);
    }
    let (Ok(first), Ok(count), Ok(last)) = (u32::try_from(start), u32::try_from(sectors), u32::try_from(end - 1))
    else {
        return Err(Error::Overflow);
    };
    let mut b = vec![0u8; sector_size as usize];
    put_u32(&mut b, 440, signature);
    b[447..450].copy_from_slice(&cylinder(first));
    b[450] = kind;
    b[451..454].copy_from_slice(&cylinder(last));
    put_u32(&mut b, 454, first);
    put_u32(&mut b, 458, count);
    b[510] = 0x55;
    b[511] = 0xAA;
    write_at(disk, 0, &b)
}

/// A sector's number as head, sector and cylinder of the usual made-up disk
/// (255 heads, 63 sectors), or the largest there is.
fn cylinder(n: u32) -> [u8; 3] {
    let (c, h, s) = (n / (255 * 63), n / 63 % 255, n % 63 + 1);
    if c > 1023 {
        return [0xFE, 0xFF, 0xFF];
    }
    [h as u8, (s | (c >> 8) << 6) as u8, c as u8]
}
