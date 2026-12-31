//! exFAT: main and backup boot regions, one FAT, an allocation bitmap, an
//! up-case table and an empty root directory. Microsoft exFAT specification.

use crate::{Error, check_sector, put_u16, put_u32, put_u64, write_at, write_zeros};

/// Write an empty exFAT volume. The label is at most 11 characters.
/// `partition_offset` is the partition's first sector, or 0 when there is no table.
pub fn write_exfat<W: std::io::Write + std::io::Seek>(
    volume: &mut W,
    volume_bytes: u64,
    sector_size: u32,
    label: &str,
    serial: u32,
    partition_offset: u64,
) -> Result<(), Error> {
    let label_units = exfat_label(label)?;
    let sectors = check_sector(volume_bytes, sector_size)?;
    if volume_bytes < 1024 * 1024 {
        return Err(Error::TooSmall);
    }
    let shift = sector_size.trailing_zeros() as u8;
    let spc_shift = cluster_shift(volume_bytes, sector_size);
    let spc = 1u32 << spc_shift;
    let layout = layout(sectors, sector_size, spc)?;

    let mut region = boot_sector(sector_size, sectors, &layout, serial, shift, spc_shift, partition_offset);
    let ss = sector_size as usize;
    for i in 1..=8 {
        region[i * ss..(i + 1) * ss].copy_from_slice(&extended_boot(sector_size));
    }
    // Checksum covers the first 11 sectors, with the finished extended boot sectors in place.
    let checksum = boot_checksum(&region, sector_size);
    region[11 * ss..12 * ss].copy_from_slice(&checksum_sector(sector_size, checksum));
    let ss64 = u64::from(sector_size);
    write_at(volume, 0, &region)?;
    write_at(volume, 12 * ss64, &region)?;

    let fat_bytes = u64::from(layout.fat_length) * ss64;
    write_zeros(volume, u64::from(layout.fat_offset) * ss64, fat_bytes)?;
    // The chains in use sit at the start of the FAT: bitmap, up-case table, root.
    let head_clusters = layout.root_cluster + 1;
    let mut head = vec![0u8; head_clusters as usize * 4];
    put_u32(&mut head, 0, 0xFFFF_FFF8);
    put_u32(&mut head, 4, 0xFFFF_FFFF);
    mark_chain(&mut head, layout.bitmap_cluster, layout.bitmap_clusters);
    mark_chain(&mut head, layout.upcase_cluster, layout.upcase_clusters);
    mark_chain(&mut head, layout.root_cluster, 1);
    write_at(volume, u64::from(layout.fat_offset) * ss64, &head)?;

    let heap = u64::from(layout.heap_offset) * ss64;
    let cluster_bytes = u64::from(spc) * ss64;
    let bitmap = allocation_bitmap(layout.cluster_count, &layout);
    write_clusters(volume, heap, cluster_bytes, layout.bitmap_cluster, &bitmap)?;
    let upcase = upcase_table();
    let upcase_sum = table_checksum(&upcase);
    write_clusters(volume, heap, cluster_bytes, layout.upcase_cluster, &upcase)?;

    let mut root = vec![0u8; cluster_bytes as usize];
    let mut at = 0;
    root[at] = 0x81;
    put_u32(&mut root, at + 20, layout.bitmap_cluster);
    put_u64(&mut root, at + 24, bitmap.len() as u64);
    at += 32;
    root[at] = 0x82;
    put_u32(&mut root, at + 4, upcase_sum);
    put_u32(&mut root, at + 20, layout.upcase_cluster);
    put_u64(&mut root, at + 24, upcase.len() as u64);
    at += 32;
    if !label_units.is_empty() {
        root[at] = 0x83;
        root[at + 1] = label_units.len() as u8;
        for (i, u) in label_units.iter().enumerate() {
            put_u16(&mut root, at + 2 + i * 2, *u);
        }
    }
    write_clusters(volume, heap, cluster_bytes, layout.root_cluster, &root)?;
    Ok(())
}

struct Layout {
    fat_offset: u32,
    fat_length: u32,
    heap_offset: u32,
    cluster_count: u32,
    bitmap_cluster: u32,
    bitmap_clusters: u32,
    upcase_cluster: u32,
    upcase_clusters: u32,
    root_cluster: u32,
}

fn layout(sectors: u64, sector_size: u32, spc: u32) -> Result<Layout, Error> {
    // Main and backup boot regions take 24 sectors. The FAT follows.
    // The FAT length only grows: a shorter FAT would leave the last cluster
    // with no entry.
    let fat_offset = 24u64;
    let mut fat_length = 1u64;
    let mut settled = None;
    for _ in 0..32 {
        let after_fat = fat_offset.checked_add(fat_length).ok_or(Error::Overflow)?;
        let heap_offset = after_fat.div_ceil(u64::from(spc)) * u64::from(spc);
        if heap_offset >= sectors {
            return Err(Error::TooSmall);
        }
        let cluster_count = (sectors - heap_offset) / u64::from(spc);
        if cluster_count < 4 {
            return Err(Error::TooSmall);
        }
        let need = (cluster_count + 2).checked_mul(4).ok_or(Error::Overflow)?.div_ceil(u64::from(sector_size));
        if need <= fat_length {
            settled = Some((heap_offset, cluster_count));
            break;
        }
        fat_length = need;
    }
    let (heap_offset, cluster_count) = settled.ok_or(Error::Overflow)?;
    if fat_length * u64::from(sector_size) < (cluster_count + 2) * 4 {
        return Err(Error::Overflow);
    }
    if cluster_count > u64::from(u32::MAX) - 11 {
        return Err(Error::Overflow);
    }
    let fat_offset = u32::try_from(fat_offset).map_err(|_| Error::Overflow)?;
    let fat_length = u32::try_from(fat_length).map_err(|_| Error::Overflow)?;
    let heap_offset = u32::try_from(heap_offset).map_err(|_| Error::Overflow)?;
    let cluster_count = u32::try_from(cluster_count).map_err(|_| Error::Overflow)?;
    let bitmap_bytes = u64::from(cluster_count).div_ceil(8);
    let cluster_bytes = u64::from(spc) * u64::from(sector_size);
    let bitmap_clusters = u32::try_from(bitmap_bytes.div_ceil(cluster_bytes)).map_err(|_| Error::Overflow)?;
    let upcase_clusters =
        u32::try_from((upcase_table().len() as u64).div_ceil(cluster_bytes)).map_err(|_| Error::Overflow)?;
    let bitmap_cluster = 2;
    let upcase_cluster = bitmap_cluster + bitmap_clusters;
    let root_cluster = upcase_cluster + upcase_clusters;
    if root_cluster < 2 || root_cluster - 2 >= cluster_count {
        return Err(Error::TooSmall);
    }
    Ok(Layout {
        fat_offset,
        fat_length,
        heap_offset,
        cluster_count,
        bitmap_cluster,
        bitmap_clusters,
        upcase_cluster,
        upcase_clusters,
        root_cluster,
    })
}

fn cluster_shift(volume_bytes: u64, sector_size: u32) -> u8 {
    let mut cluster = if volume_bytes <= 256 * 1024 * 1024 {
        4096u64.max(u64::from(sector_size))
    } else if volume_bytes <= 32 * 1024 * 1024 * 1024 {
        32768u64.max(u64::from(sector_size))
    } else {
        131072u64.max(u64::from(sector_size))
    };
    // ClusterCount is 32-bit, and the format allows clusters up to 32 MiB.
    while volume_bytes / cluster > u64::from(u32::MAX) - 11 && cluster < 32 * 1024 * 1024 {
        cluster *= 2;
    }
    (cluster / u64::from(sector_size)).trailing_zeros() as u8
}

fn exfat_label(label: &str) -> Result<Vec<u16>, Error> {
    if label.chars().any(|c| c.is_control()) {
        return Err(Error::BadLabel);
    }
    let units: Vec<u16> = label.encode_utf16().collect();
    if units.len() > 11 {
        return Err(Error::BadLabel);
    }
    Ok(units)
}

fn boot_sector(
    sector_size: u32,
    sectors: u64,
    layout: &Layout,
    serial: u32,
    shift: u8,
    spc_shift: u8,
    partition_offset: u64,
) -> Vec<u8> {
    let mut b = vec![0u8; sector_size as usize * 12];
    b[0] = 0xEB;
    b[1] = 0x76;
    b[2] = 0x90;
    b[3..11].copy_from_slice(b"EXFAT   ");
    put_u64(&mut b, 64, partition_offset);
    put_u64(&mut b, 72, sectors);
    put_u32(&mut b, 80, layout.fat_offset);
    put_u32(&mut b, 84, layout.fat_length);
    put_u32(&mut b, 88, layout.heap_offset);
    put_u32(&mut b, 92, layout.cluster_count);
    put_u32(&mut b, 96, layout.root_cluster);
    put_u32(&mut b, 100, serial);
    put_u16(&mut b, 104, 0x0100);
    put_u16(&mut b, 106, 0);
    b[108] = shift;
    b[109] = spc_shift;
    b[110] = 1; // one FAT
    b[111] = 0x80;
    b[112] = 0xFF; // percent in use unknown until a driver counts
    // The boot signature sits at offset 510 of the main boot sector.
    b[510] = 0x55;
    b[511] = 0xAA;
    b
}

fn extended_boot(sector_size: u32) -> Vec<u8> {
    let mut s = vec![0u8; sector_size as usize];
    let n = s.len();
    // Extended boot signature 0xAA550000, stored little-endian at the end.
    s[n - 4] = 0x00;
    s[n - 3] = 0x00;
    s[n - 2] = 0x55;
    s[n - 1] = 0xAA;
    s
}

fn checksum_sector(sector_size: u32, checksum: u32) -> Vec<u8> {
    let mut s = vec![0u8; sector_size as usize];
    for chunk in s.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&checksum.to_le_bytes());
    }
    s
}

fn boot_checksum(region: &[u8], sector_size: u32) -> u32 {
    let n = sector_size as usize * 11;
    let mut sum = 0u32;
    for (i, &b) in region[..n].iter().enumerate() {
        if i == 106 || i == 107 || i == 112 {
            continue;
        }
        sum = rotate_add(sum, b);
    }
    sum
}

fn table_checksum(table: &[u8]) -> u32 {
    let mut sum = 0u32;
    for &b in table {
        sum = rotate_add(sum, b);
    }
    sum
}

fn rotate_add(sum: u32, b: u8) -> u32 {
    let rotated = if sum & 1 != 0 { 0x8000_0000 } else { 0 } + (sum >> 1);
    rotated.wrapping_add(u32::from(b))
}

fn mark_chain(fat: &mut [u8], start: u32, count: u32) {
    for i in 0..count {
        let cluster = start + i;
        let next = if i + 1 == count { 0xFFFF_FFFF } else { cluster + 1 };
        put_u32(fat, cluster as usize * 4, next);
    }
}

fn allocation_bitmap(cluster_count: u32, layout: &Layout) -> Vec<u8> {
    let mut bits = vec![0u8; cluster_count.div_ceil(8) as usize];
    let mut mark = |cluster: u32| {
        let i = cluster - 2;
        bits[(i / 8) as usize] |= 1 << (i % 8);
    };
    for c in layout.bitmap_cluster..layout.bitmap_cluster + layout.bitmap_clusters {
        mark(c);
    }
    for c in layout.upcase_cluster..layout.upcase_cluster + layout.upcase_clusters {
        mark(c);
    }
    mark(layout.root_cluster);
    bits
}

/// The up-case table, in the specification's compressed form: a run of
/// characters that are their own upper case is 0xFFFF and how many, but the
/// first 128 are always written out. In full it is 131072 bytes, a size
/// fsck.exfat (exfatprogs 1.2.9) counts in 16 bits as 0, and so calls damaged.
fn upcase_table() -> Vec<u8> {
    const WRITTEN_OUT: usize = 128;
    let full = upcase_full();
    let mut out: Vec<u16> = full[..WRITTEN_OUT].to_vec();
    let mut at = WRITTEN_OUT;
    while at < full.len() {
        let run = full[at..].iter().enumerate().take_while(|(i, u)| usize::from(**u) == at + i).count();
        // A lone one is itself; only 0xFFFF, which means a run, may not be.
        if run > 1 || full[at] == 0xFFFF {
            // From 128 on, fewer than 65536 are left.
            out.extend([0xFFFF, run as u16]);
            at += run;
        } else {
            out.push(full[at]);
            at += 1;
        }
    }
    out.iter().flat_map(|u| u.to_le_bytes()).collect()
}

/// The upper case of each character up to 0xFFFF, itself where it has none of
/// that size.
fn upcase_full() -> Vec<u16> {
    (0..=0xFFFFu16)
        .map(|u| {
            let Some(c) = char::from_u32(u32::from(u)) else { return u };
            let mut it = c.to_uppercase();
            match (it.next(), it.next()) {
                (Some(x), None) => u16::try_from(x as u32).unwrap_or(u),
                _ => u,
            }
        })
        .collect()
}

fn write_clusters<W: std::io::Write + std::io::Seek>(
    volume: &mut W,
    heap: u64,
    cluster_bytes: u64,
    first: u32,
    data: &[u8],
) -> Result<(), Error> {
    let at = heap + u64::from(first - 2) * cluster_bytes;
    let clusters = data.len().div_ceil(cluster_bytes as usize) as u64;
    write_zeros(volume, at, clusters * cluster_bytes)?;
    // The payload is small next to the FAT: bitmap, up-case table, one root cluster.
    // Write it in pieces too when the bitmap itself is large.
    let mut off = 0usize;
    while off < data.len() {
        let n = (data.len() - off).min(1024 * 1024);
        write_at(volume, at + off as u64, &data[off..off + n])?;
        off += n;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upcase_table_reads_back_whole() {
        let table = upcase_table();
        let units: Vec<u16> = table.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        let mut read: Vec<u16> = Vec::new();
        let mut it = units.iter().copied();
        while let Some(u) = it.next() {
            if u == 0xFFFF {
                for _ in 0..it.next().expect("a run's length") {
                    read.push(read.len() as u16);
                }
            } else {
                read.push(u);
            }
        }
        assert!(read == upcase_full(), "{} characters", read.len());
        assert!(units[..128].iter().all(|u| *u != 0xFFFF), "the first 128 are written out");
        // What an old fsck.exfat counts in 16 bits.
        assert!(table.len() < 0x10000, "{} bytes", table.len());
        assert_eq!((read[usize::from(b'a')], read[0xE9], read[0xFFFF]), (0x41, 0xC9, 0xFFFF));
    }
}
