use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

const DISK_GUID: &str = "11111111-2222-4333-8444-555555555555";
const PART_GUID: &str = "66666666-7777-4888-8999-AAAAAAAAAAAA";
const BASIC_DATA: &str = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7";

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vergence-diskfmt-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn sparse(path: &Path, bytes: u64) -> File {
    let f = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(path).expect("image file");
    f.set_len(bytes).expect("sparse size");
    f
}

fn run(bin: &str, args: &[&str]) -> (bool, String) {
    let out = Command::new(bin).args(args).output();
    match out {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&o.stderr));
            (o.status.success(), text)
        }
        Err(e) => (false, e.to_string()),
    }
}

fn one_part(start: u64, end: u64) -> Partition {
    Partition {
        type_guid: BASIC_DATA.into(),
        unique_guid: PART_GUID.into(),
        start_lba: start,
        end_lba: end,
        attributes: 0,
        name: "BACKUP".into(),
    }
}

/// A writer that keeps the first bytes and only counts the rest, so a huge
/// volume costs no memory and no disk. A write past the end is an error.
struct Sink {
    size: u64,
    pos: u64,
    head: Vec<u8>,
}

impl Sink {
    fn new(size: u64) -> Sink {
        Sink { size, pos: 0, head: vec![0u8; 256 * 1024] }
    }
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let end = self.pos.saturating_add(buf.len() as u64);
        if end > self.size {
            return Err(std::io::Error::other("write past the end"));
        }
        if self.pos < self.head.len() as u64 {
            let start = self.pos as usize;
            let n = buf.len().min(self.head.len() - start);
            self.head[start..start + n].copy_from_slice(&buf[..n]);
        }
        self.pos = end;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for Sink {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(n) => self.pos as i128 + n as i128,
            SeekFrom::End(n) => self.size as i128 + n as i128,
        };
        if next < 0 {
            return Err(std::io::Error::other("seek before the start"));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

fn check_fat32_image(head: &[u8], volume_bytes: u64, sector_size: u32) {
    let bps = u16_at(head, 11) as u32;
    let spc = head[13] as u32;
    let reserved = u16_at(head, 14) as u32;
    let fats = head[16] as u32;
    let total = u32_at(head, 32);
    let fat_sz = u32_at(head, 36);
    assert_eq!(bps, sector_size);
    let data_start = reserved + fats * fat_sz;
    let clusters = (total - data_start) / spc;
    assert!(clusters >= 65_525, "FAT32 clusters {clusters}");
    assert!(u64::from(fat_sz) * u64::from(sector_size) >= (u64::from(clusters) + 2) * 4);
    assert_eq!(u64::from(total) * u64::from(sector_size), volume_bytes);
}

fn check_exfat_image(head: &[u8], volume_bytes: u64, sector_size: u32) {
    let sectors = u64_at(head, 72);
    let fat_len = u32_at(head, 84);
    let heap = u32_at(head, 88);
    let clusters = u32_at(head, 92);
    let spc = 1u32 << head[109];
    assert_eq!(sectors * u64::from(sector_size), volume_bytes);
    assert!(volume_bytes >= 1024 * 1024);
    assert!(u64::from(fat_len) * u64::from(sector_size) >= (u64::from(clusters) + 2) * 4);
    let heap_end = u64::from(heap) + u64::from(clusters) * u64::from(spc);
    assert!(heap_end <= sectors, "heap ends past the volume");
}

#[test]
fn rejects_bad_sizes_and_labels() {
    let mut buf = std::io::Cursor::new(vec![0u8; 4096]);
    assert_eq!(write_gpt(&mut buf, 4096, 1024, DISK_GUID, &[]), Err(Error::BadSectorSize));
    assert_eq!(write_fat32(&mut buf, 4096, 512, "backup", 1, 0), Err(Error::BadLabel));
    assert_eq!(write_fat32(&mut buf, 4096, 512, "TOOLONGNAME1", 1, 0), Err(Error::BadLabel));
    assert_eq!(write_exfat(&mut buf, 4096, 512, "twelve chars!", 1, 0), Err(Error::BadLabel));
    assert_eq!(write_fat32(&mut buf, 512 * 10, 512, "OK", 1, 0), Err(Error::TooSmall));
    assert_eq!(write_exfat(&mut buf, 512 * 1024, 512, "OK", 1, 0), Err(Error::TooSmall));
}

#[test]
fn gpt_is_read_by_sfdisk() {
    let Some(sfdisk) = ["/usr/sbin/sfdisk", "/sbin/sfdisk"].into_iter().find(|p| Path::new(p).is_file()) else {
        eprintln!("skip: sfdisk is not installed");
        return;
    };
    for (sector, bytes) in [(512u32, 64 * 1024 * 1024u64), (4096, 64 * 1024 * 1024), (512, 2 * 1024 * 1024 * 1024)] {
        let path = temp_dir().join(format!("gpt-{sector}-{bytes}.img"));
        let mut f = sparse(&path, bytes);
        let sectors = bytes / u64::from(sector);
        let start = (1024 * 1024) / u64::from(sector);
        let entry_sectors = (128 * 128u64).div_ceil(u64::from(sector));
        let end = sectors - 1 - entry_sectors - 1;
        let size = end - start + 1;
        write_gpt(&mut f, bytes, sector, DISK_GUID, &[one_part(start, end)]).expect("gpt");
        f.flush().unwrap();
        let path_s = path.to_str().unwrap();
        let mut args = vec!["-d"];
        let sector_s;
        if sector != 512 {
            sector_s = sector.to_string();
            args.push("--sector-size");
            args.push(&sector_s);
        }
        args.push(path_s);
        let (ok, text) = run(sfdisk, &args);
        eprintln!("sfdisk -d {sector}/{bytes}:\n{text}");
        assert!(ok, "sfdisk -d failed for {sector}/{bytes}: {text}");
        assert!(text.contains("label: gpt"), "{text}");
        assert!(text.contains(&format!("sector-size: {sector}")), "{text}");
        assert!(text.contains("type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7"), "{text}");
        assert!(text.contains("name=\"BACKUP\""), "{text}");
        assert!(text.contains(&format!("start={start:>12}")) || text.contains(&format!("start={start}")), "{text}");
        assert!(text.contains(&format!("size={size:>12}")) || text.contains(&format!("size={size}")), "{text}");
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn an_older_table_is_read_by_sfdisk() {
    let path = temp_dir().join("mbr.img");
    let bytes = 2 * 1024 * 1024 * 1024u64;
    let mut f = sparse(&path, bytes);
    write_mbr(&mut f, bytes, 512, 0x1234_ABCD, MBR_FAT32, 2048, 4_190_208).expect("mbr");
    f.flush().unwrap();
    let Some(sfdisk) =
        ["/usr/sbin/sfdisk", "/sbin/sfdisk", "/usr/bin/sfdisk"].into_iter().find(|p| Path::new(p).is_file())
    else {
        eprintln!("skip: sfdisk is not installed");
        return;
    };
    let (ok, text) = run(sfdisk, &["-d", path.to_str().unwrap()]);
    assert!(ok, "{text}");
    let flat: String = text.split_whitespace().collect();
    for want in ["label:dos", "label-id:0x1234abcd", "start=2048,size=4190208,type=c"] {
        assert!(flat.contains(want), "{want}: {text}");
    }
    assert_eq!(text.matches("start=").count(), 1, "{text}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_older_table_refuses_what_it_cannot_say() {
    let tib = 1024 * 1024 * 1024 * 1024u64;
    let mut out = Sink::new(4 * tib);
    let mut write = |bytes, start, sectors| write_mbr(&mut out, bytes, 512, 1, MBR_EXFAT, start, sectors);
    assert_eq!(write(4 * tib, 2048, 1 << 32), Err(Error::Overflow));
    assert_eq!(write(tib, 0, 100), Err(Error::BadPartition));
    assert_eq!(write(tib, 2048, 0), Err(Error::BadPartition));
    assert_eq!(write(1024 * 1024, 2048, 1), Err(Error::BadPartition));
    assert_eq!(write(tib, 2048, u64::MAX), Err(Error::Overflow));
    assert_eq!(write(tib, 2048, 1 << 30), Ok(()));
}

#[test]
fn a_partition_is_written_within_its_bounds() {
    let mut disk = std::io::Cursor::new(vec![7u8; 64]);
    let mut part = Within::new(&mut disk, 16, 32);
    part.write_all(&[1; 32]).unwrap();
    assert!(part.write(&[2]).is_err());
    part.seek(SeekFrom::Start(31)).unwrap();
    assert!(part.write(&[2, 2]).is_err());
    part.write_all(&[3]).unwrap();
    assert!(part.seek(SeekFrom::Current(-40)).is_err());
    let b = disk.into_inner();
    assert!(b[..16].iter().chain(&b[48..]).all(|b| *b == 7) && b[16..47].iter().all(|b| *b == 1) && b[47] == 3);
}

#[test]
fn a_failed_write_says_how() {
    struct Pulled;
    impl Write for Pulled {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from_raw_os_error(5))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Seek for Pulled {
        fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
            Ok(0)
        }
    }
    assert!(matches!(write_exfat(&mut Pulled, 1 << 30, 512, "A", 1, 0), Err(Error::Io(_, Some(5)))));
}

#[test]
fn fat32_is_accepted_by_fsck_vfat() {
    let Some(fsck) = ["/usr/sbin/fsck.vfat", "/sbin/fsck.vfat"].into_iter().find(|p| Path::new(p).is_file()) else {
        eprintln!("skip: fsck.vfat is not installed");
        return;
    };
    // Round sizes, and odd ones that are not a whole number of mebibytes.
    let cases = [
        (512u32, 64 * 1024 * 1024u64),
        (512, 64 * 1024 * 1024 + 512 * 17),
        (4096, 512 * 1024 * 1024),
        (4096, 512 * 1024 * 1024 + 4096 * 9),
        (512, 2 * 1024 * 1024 * 1024),
    ];
    for (sector, bytes) in cases {
        let path = temp_dir().join(format!("fat-{sector}-{bytes}.img"));
        let mut f = sparse(&path, bytes);
        write_fat32(&mut f, bytes, sector, "BACKUP", 0x1234_ABCD, 0).expect("fat32");
        f.flush().unwrap();
        let (ok, text) = run(fsck, &["-n", path.to_str().unwrap()]);
        eprintln!("fsck.vfat -n {sector}/{bytes}:\n{text}");
        assert!(ok, "fsck.vfat -n failed for {sector}/{bytes}: {text}");
        assert!(!text.to_ascii_lowercase().contains("less than"), "{text}");
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn empty_fat32_label_is_no_name() {
    let bytes = 64 * 1024 * 1024u64;
    let mut disk = std::io::Cursor::new(vec![0u8; bytes as usize]);
    write_fat32(&mut disk, bytes, 512, "", 1, 2048).expect("fat32");
    let img = disk.into_inner();
    assert_eq!(&img[71..82], b"NO NAME    ");
    assert_eq!(u32_at(&img, 28), 2048);
}

#[test]
fn exfat_boot_region_checksum_matches() {
    let bytes = 64 * 1024 * 1024u64;
    let mut disk = std::io::Cursor::new(vec![0u8; bytes as usize]);
    write_exfat(&mut disk, bytes, 512, "BACKUP", 0x1234_ABCD, 2048).expect("exfat");
    let img = disk.into_inner();
    assert_eq!(&img[3..11], b"EXFAT   ");
    assert_eq!(u64_at(&img, 64), 2048);
    assert_eq!(&img[510..512], &[0x55, 0xAA]);
    let mut sum = 0u32;
    for (i, &b) in img[..512 * 11].iter().enumerate() {
        if i == 106 || i == 107 || i == 112 {
            continue;
        }
        let rotated = if sum & 1 != 0 { 0x8000_0000 } else { 0 } + (sum >> 1);
        sum = rotated.wrapping_add(u32::from(b));
    }
    let stored = u32::from_le_bytes(img[512 * 11..512 * 11 + 4].try_into().unwrap());
    assert_eq!(stored, sum);
    assert_eq!(&img[512 * 12 + 3..512 * 12 + 11], b"EXFAT   ");
}

#[test]
fn exfat_fat_covers_every_cluster() {
    // The size Control found short: 4096-byte sectors, 11298 sectors.
    let sector = 4096u32;
    let sectors = 11298u64;
    let bytes = sectors * u64::from(sector);
    let mut sink = Sink::new(bytes);
    write_exfat(&mut sink, bytes, sector, "BACKUP", 1, 0).expect("exfat");
    check_exfat_image(&sink.head, bytes, sector);
}

#[test]
fn exfat_is_accepted_by_fsck_exfat() {
    let Some(fsck) = ["/usr/sbin/fsck.exfat", "/sbin/fsck.exfat", "/usr/bin/fsck.exfat"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
    else {
        eprintln!("skip: fsck.exfat is not installed");
        return;
    };
    let cases = [
        (512u32, 64 * 1024 * 1024u64),
        (512, 64 * 1024 * 1024 + 512 * 23),
        (4096, 64 * 1024 * 1024),
        (4096, 11298 * 4096),
        (512, 2 * 1024 * 1024 * 1024),
        (512, 4 * 1024 * 1024 * 1024 * 1024),
    ];
    for (sector, bytes) in cases {
        let path = temp_dir().join(format!("exfat-{sector}-{bytes}.img"));
        let mut f = sparse(&path, bytes);
        write_exfat(&mut f, bytes, sector, "BACKUP", 0x1234_ABCD, 0).expect("exfat");
        f.flush().unwrap();
        let (ok, text) = run(fsck, &["-n", path.to_str().unwrap()]);
        eprintln!("fsck.exfat -n {sector}/{bytes}:\n{text}");
        assert!(ok, "fsck.exfat -n failed for {sector}/{bytes}: {text}");
        assert!(text.contains("clean"), "{text}");
        let _ = std::fs::remove_file(&path);
    }
}

/// Many sizes, both sector sizes, through a sink that keeps only the start.
#[test]
fn fuzz_sizes_and_labels() {
    let mut rng = vergence_fuzz::Rng::new(0xD15C_0F17);
    // Control's short-FAT size, and a spread up to 20 TB.
    let mut sizes: Vec<(u32, u64)> = vec![(4096, 11298), (512, 2048), (4096, 300)];
    for i in 0..vergence_fuzz::iters(800) {
        let sector = if rng.one_in(2) { 512 } else { 4096 };
        let max_sectors = (20u64 * 1024 * 1024 * 1024 * 1024) / u64::from(sector);
        let sectors = match i % 5 {
            0 => 1 + rng.below(4096) as u64,
            1 => 1 + rng.below(200_000) as u64,
            _ => 1 + (rng.next_u64() % max_sectors),
        };
        sizes.push((sector, sectors));
    }
    for (n, (sector, sectors)) in sizes.into_iter().enumerate() {
        let bytes = sectors.saturating_mul(u64::from(sector));
        if bytes == 0 {
            continue;
        }
        let mut label = String::new();
        let len = rng.below(14);
        const CHARS: &[u8] = b"ABCxyz019 _-!/";
        for _ in 0..len {
            label.push(char::from(CHARS[rng.below(CHARS.len())]));
        }
        // Half the tries use a label the formats can store, so a successful
        // write is checked and not only a refusal.
        if rng.one_in(2) {
            label = "BACK_UP-1".into();
        }
        vergence_fuzz::trying("diskfmt-sizes", label.as_bytes());
        let mut gpt = Sink::new(bytes);
        let _ = write_gpt(&mut gpt, bytes, sector, DISK_GUID, &[]);
        let mut fat = Sink::new(bytes);
        if write_fat32(&mut fat, bytes, sector, &label, n as u32, 0).is_ok() {
            check_fat32_image(&fat.head, bytes, sector);
        }
        let mut ex = Sink::new(bytes);
        if write_exfat(&mut ex, bytes, sector, &label, n as u32, 0).is_ok() {
            check_exfat_image(&ex.head, bytes, sector);
        }
        let _ = write_gpt(&mut gpt, bytes + 1, sector, DISK_GUID, &[]);
        let _ = write_fat32(&mut fat, bytes, 1000, "OK", 1, 0);
    }
}

#[test]
fn overlapping_partitions_are_refused() {
    let bytes = 64 * 1024 * 1024u64;
    let mut disk = std::io::Cursor::new(vec![0u8; bytes as usize]);
    let a = one_part(2048, 4096);
    let mut b = one_part(3000, 5000);
    b.unique_guid = "99999999-8888-4777-8666-555555555555".into();
    assert_eq!(write_gpt(&mut disk, bytes, 512, DISK_GUID, &[a, b]), Err(Error::BadPartition));
}

#[test]
fn duplicate_partition_guids_are_refused() {
    let bytes = 64 * 1024 * 1024u64;
    let mut disk = std::io::Cursor::new(vec![0u8; bytes as usize]);
    let a = one_part(2048, 4096);
    let b = one_part(5000, 6000);
    assert_eq!(write_gpt(&mut disk, bytes, 512, DISK_GUID, &[a, b]), Err(Error::BadPartition));
}
