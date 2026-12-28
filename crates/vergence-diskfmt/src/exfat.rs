//! exFAT: main and backup boot regions, one FAT, an allocation bitmap, an
//! up-case table and an empty root directory. Microsoft exFAT specification.

use crate::{Error, check_sector, put_u16, put_u32, put_u64, write_at};

/// Write an empty exFAT volume. The label is at most 11 characters.
pub fn write_exfat<W: std::io::Write + std::io::Seek>(
    volume: &mut W,
    volume_bytes: u64,
    sector_size: u32,
    label: &str,
    serial: u32,
) -> Result<(), Error> {
    let sectors = check_sector(volume_bytes, sector_size)?;
    let label_units = exfat_label(label)?;
    let shift = sector_size.trailing_zeros() as u8;
    let spc_shift = cluster_shift(volume_bytes, sector_size);
    let spc = 1u32 << spc_shift;
    let layout = layout(sectors, sector_size, spc)?;
    let sectors = u32::try_from(sectors).map_err(|_| Error::Overflow)?;

    let mut region = boot_sector(sector_size, sectors, &layout, serial, shift, spc_shift);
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

    let mut fat = vec![0u8; layout.fat_length as usize * sector_size as usize];
    put_u32(&mut fat, 0, 0xFFFF_FFF8);
    put_u32(&mut fat, 4, 0xFFFF_FFFF);
    // Bitmap, up-case table and root each occupy their own chain, marked below.
    mark_chain(&mut fat, layout.bitmap_cluster, layout.bitmap_clusters);
    mark_chain(&mut fat, layout.upcase_cluster, layout.upcase_clusters);
    mark_chain(&mut fat, layout.root_cluster, 1);
    write_at(volume, u64::from(layout.fat_offset) * ss64, &fat)?;

    let heap = u64::from(layout.heap_offset) * ss64;
    let cluster_bytes = u64::from(spc) * ss64;
    let bitmap = allocation_bitmap(layout.cluster_count, &layout);
    write_clusters(volume, heap, cluster_bytes, layout.bitmap_cluster, &bitmap)?;
    let upcase = upcase_table();
    let upcase_sum = table_checksum(&upcase);
    write_clusters(volume, heap, cluster_bytes, layout.upcase_cluster, &upcase)?;

    let mut root = vec![0u8; cluster_bytes as usize];
    let mut at = 0;
    // Allocation bitmap
    root[at] = 0x81;
    put_u32(&mut root, at + 20, layout.bitmap_cluster);
    put_u64(&mut root, at + 24, bitmap.len() as u64);
    at += 32;
    // Up-case table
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
    if sectors > u64::from(u32::MAX) {
        // VolumeLength is 64-bit, but the rest of this writer uses 32-bit
        // sector counts so a bad size cannot wrap. Volumes past 2^32 sectors
        // are refused rather than truncated.
        return Err(Error::Overflow);
    }
    let sectors = sectors as u32;
    // Main and backup boot regions take 24 sectors. The FAT follows.
    let fat_offset = 24u32;
    let mut cluster_count = sectors / spc;
    let mut fat_length = 0u32;
    let mut heap_offset = 0u32;
    for _ in 0..8 {
        let fat_bytes = (u64::from(cluster_count) + 2) * 4;
        fat_length = fat_bytes.div_ceil(u64::from(sector_size)) as u32;
        let after_fat = fat_offset.checked_add(fat_length).ok_or(Error::Overflow)?;
        heap_offset = after_fat.div_ceil(spc) * spc;
        if heap_offset >= sectors {
            return Err(Error::TooSmall);
        }
        let next = (sectors - heap_offset) / spc;
        if next == cluster_count {
            break;
        }
        cluster_count = next;
    }
    if cluster_count < 4 {
        return Err(Error::TooSmall);
    }
    let bitmap_bytes = u64::from(cluster_count).div_ceil(8);
    let cluster_bytes = u64::from(spc) * u64::from(sector_size);
    let bitmap_clusters = bitmap_bytes.div_ceil(cluster_bytes) as u32;
    let upcase_clusters = (65536u64 * 2).div_ceil(cluster_bytes) as u32;
    let bitmap_cluster = 2;
    let upcase_cluster = bitmap_cluster + bitmap_clusters;
    let root_cluster = upcase_cluster + upcase_clusters;
    if root_cluster - 2 >= cluster_count {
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
    let cluster = if volume_bytes <= 256 * 1024 * 1024 {
        4096u32.max(sector_size)
    } else if volume_bytes <= 32 * 1024 * 1024 * 1024 {
        32768u32.max(sector_size)
    } else {
        131072u32.max(sector_size)
    };
    (cluster / sector_size).trailing_zeros() as u8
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

fn boot_sector(sector_size: u32, sectors: u32, layout: &Layout, serial: u32, shift: u8, spc_shift: u8) -> Vec<u8> {
    let mut b = vec![0u8; sector_size as usize * 12];
    b[0] = 0xEB;
    b[1] = 0x76;
    b[2] = 0x90;
    b[3..11].copy_from_slice(b"EXFAT   ");
    put_u64(&mut b, 64, 0); // PartitionOffset
    put_u64(&mut b, 72, u64::from(sectors));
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

fn upcase_table() -> Vec<u8> {
    let mut out = Vec::with_capacity(65536 * 2);
    for u in 0u32..=0xFFFF {
        let up = match char::from_u32(u) {
            Some(c) => {
                let mut it = c.to_uppercase();
                match (it.next(), it.next()) {
                    (Some(x), None) if (x as u32) <= 0xFFFF => x as u16,
                    _ => u as u16,
                }
            }
            None => u as u16,
        };
        out.extend_from_slice(&up.to_le_bytes());
    }
    out
}

fn write_clusters<W: std::io::Write + std::io::Seek>(
    volume: &mut W,
    heap: u64,
    cluster_bytes: u64,
    first: u32,
    data: &[u8],
) -> Result<(), Error> {
    let at = heap + u64::from(first - 2) * cluster_bytes;
    let mut buf = vec![0u8; data.len().div_ceil(cluster_bytes as usize) * cluster_bytes as usize];
    buf[..data.len()].copy_from_slice(data);
    write_at(volume, at, &buf)
}
