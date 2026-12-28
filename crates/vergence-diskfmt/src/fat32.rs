//! FAT32: boot sector, FSInfo, backup boot sector, two FATs, and an empty
//! root directory. Microsoft FAT specification, and the layout fsck.vfat
//! accepts today.

use crate::{Error, check_sector, put_u16, put_u32, write_at, write_zeros};

const RESERVED: u32 = 32;
const FATS: u32 = 2;
const EOC: u32 = 0x0FFF_FFFF;
/// Below this cluster count the volume is FAT16 or FAT12, not FAT32.
const MIN_CLUSTERS: u32 = 65_525;

/// Write an empty FAT32 volume. The label is at most 11 characters, upper
/// case: A-Z, 0-9, space, and `_` or `-`. Empty means `NO NAME`.
/// `hidden` is the partition's first sector, or 0 when there is no table.
pub fn write_fat32<W: std::io::Write + std::io::Seek>(
    volume: &mut W,
    volume_bytes: u64,
    sector_size: u32,
    label: &str,
    volume_id: u32,
    hidden: u32,
) -> Result<(), Error> {
    let label = fat_label(label)?;
    let total = check_sector(volume_bytes, sector_size)?;
    if total > u64::from(u32::MAX) {
        return Err(Error::Overflow);
    }
    let total = total as u32;
    let spc = sectors_per_cluster(volume_bytes, sector_size);
    let fat_sz = fat_size(total, spc, sector_size)?;
    let data_start = RESERVED + FATS * fat_sz;
    if data_start >= total {
        return Err(Error::TooSmall);
    }
    let clusters = (total - data_start) / spc;
    if clusters < MIN_CLUSTERS {
        return Err(Error::TooSmall);
    }
    // FAT32 cluster numbers are 28 bits, and cluster 0 and 1 are reserved.
    if clusters > 0x0FFF_FFF5 {
        return Err(Error::Overflow);
    }
    let fat_entries = fat_sz as u64 * u64::from(sector_size) / 4;
    if fat_entries < u64::from(clusters) + 2 {
        return Err(Error::TooSmall);
    }

    let boot = boot_sector(sector_size, spc, total, fat_sz, volume_id, hidden, &label);
    let fsinfo = fsinfo_sector(sector_size, clusters - 1);
    let ss = u64::from(sector_size);
    // Clear the reserved area first so a reused image keeps no old boot code.
    let zeros = vec![0u8; sector_size as usize];
    for s in 0..RESERVED {
        write_at(volume, u64::from(s) * ss, &zeros)?;
    }
    write_at(volume, 0, &boot)?;
    write_at(volume, ss, &fsinfo)?;
    write_at(volume, 6 * ss, &boot)?;
    write_at(volume, 7 * ss, &fsinfo)?;

    let fat_bytes = u64::from(fat_sz) * ss;
    let mut head = [0u8; 12];
    head[0..4].copy_from_slice(&(0x0FFF_FF00u32 | 0xF8).to_le_bytes());
    head[4..8].copy_from_slice(&EOC.to_le_bytes());
    head[8..12].copy_from_slice(&EOC.to_le_bytes());
    for n in 0..FATS {
        let at = u64::from(RESERVED + n * fat_sz) * ss;
        write_zeros(volume, at, fat_bytes)?;
        write_at(volume, at, &head)?;
    }

    let root_bytes = spc as usize * sector_size as usize;
    let mut root = vec![0u8; root_bytes];
    // An empty label is stored as NO NAME in the boot sector and has no
    // label entry in the root directory.
    if label != *b"NO NAME    " {
        root[..11].copy_from_slice(&label);
        root[11] = 0x08;
    }
    let root_lba = data_start;
    write_at(volume, u64::from(root_lba) * ss, &root)?;
    Ok(())
}

fn fat_label(label: &str) -> Result<[u8; 11], Error> {
    if label.is_empty() {
        return Ok(*b"NO NAME    ");
    }
    if label.chars().count() > 11 {
        return Err(Error::BadLabel);
    }
    if label.starts_with(' ') {
        return Err(Error::BadLabel);
    }
    let mut out = [b' '; 11];
    for (i, c) in label.chars().enumerate() {
        let ok = c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ' || c == '_' || c == '-';
        if !ok {
            return Err(Error::BadLabel);
        }
        out[i] = c as u8;
    }
    Ok(out)
}

/// Cluster size from the volume size, kept a power of two and no larger than
/// 32 KiB so a small volume still has room for its tables.
fn sectors_per_cluster(volume_bytes: u64, sector_size: u32) -> u32 {
    let cluster = if volume_bytes <= 260 * 1024 * 1024 {
        512.max(sector_size)
    } else if volume_bytes <= 8 * 1024 * 1024 * 1024 {
        4096.max(sector_size)
    } else if volume_bytes <= 16 * 1024 * 1024 * 1024 {
        8192.max(sector_size)
    } else if volume_bytes <= 32 * 1024 * 1024 * 1024 {
        16384.max(sector_size)
    } else {
        32768.max(sector_size)
    };
    (cluster / sector_size).max(1)
}

/// FAT size in sectors, from the formula in the FAT specification, then
/// raised until every cluster has an entry.
fn fat_size(total: u32, spc: u32, sector_size: u32) -> Result<u32, Error> {
    if total <= RESERVED + 2 {
        return Err(Error::TooSmall);
    }
    let tmp1 = total - RESERVED;
    // FAT32: TmpVal2 = (256 * SecPerClus + NumFATs) / 2, in 512-byte units
    // when the sector is 512. Scale by the sector size so the same formula
    // holds for 4096.
    let tmp2 = (256 * spc + FATS) / 2;
    if tmp2 == 0 {
        return Err(Error::Overflow);
    }
    let mut fat_sz = tmp1.div_ceil(tmp2).max(1);
    // The specification's formula assumes 512-byte sectors. For a larger
    // sector the FAT is counted in those larger sectors.
    if sector_size != 512 {
        fat_sz = fat_sz.div_ceil(sector_size / 512).max(1);
    }
    for _ in 0..16 {
        let data_start =
            RESERVED.checked_add(FATS.checked_mul(fat_sz).ok_or(Error::Overflow)?).ok_or(Error::Overflow)?;
        if data_start >= total {
            return Err(Error::TooSmall);
        }
        let clusters = (total - data_start) / spc;
        let bytes = (u64::from(clusters) + 2) * 4;
        let need = bytes.div_ceil(u64::from(sector_size)) as u32;
        if need <= fat_sz {
            return Ok(fat_sz.max(1));
        }
        fat_sz = need;
    }
    Err(Error::Overflow)
}

fn boot_sector(
    sector_size: u32,
    spc: u32,
    total: u32,
    fat_sz: u32,
    volume_id: u32,
    hidden: u32,
    label: &[u8; 11],
) -> Vec<u8> {
    let mut b = vec![0u8; sector_size as usize];
    b[0] = 0xEB;
    b[1] = 0x58;
    b[2] = 0x90;
    b[3..11].copy_from_slice(b"VERGENCE");
    put_u16(&mut b, 11, sector_size as u16);
    b[13] = spc as u8;
    put_u16(&mut b, 14, RESERVED as u16);
    b[16] = FATS as u8;
    b[21] = 0xF8;
    put_u16(&mut b, 24, 63);
    put_u16(&mut b, 26, 255);
    put_u32(&mut b, 28, hidden);
    put_u32(&mut b, 32, total);
    put_u32(&mut b, 36, fat_sz);
    put_u32(&mut b, 44, 2);
    put_u16(&mut b, 48, 1);
    put_u16(&mut b, 50, 6);
    b[64] = 0x80;
    b[66] = 0x29;
    put_u32(&mut b, 67, volume_id);
    b[71..82].copy_from_slice(label);
    b[82..90].copy_from_slice(b"FAT32   ");
    b[510] = 0x55;
    b[511] = 0xAA;
    b
}

fn fsinfo_sector(sector_size: u32, free: u32) -> Vec<u8> {
    let mut s = vec![0u8; sector_size as usize];
    s[0..4].copy_from_slice(&[0x52, 0x52, 0x61, 0x41]);
    s[484..488].copy_from_slice(&[0x72, 0x72, 0x41, 0x61]);
    put_u32(&mut s, 488, free);
    put_u32(&mut s, 492, 3);
    // Trail signature 0xAA550000.
    s[508] = 0x00;
    s[509] = 0x00;
    s[510] = 0x55;
    s[511] = 0xAA;
    s
}
