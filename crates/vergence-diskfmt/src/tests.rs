use std::fs::{File, OpenOptions};
use std::io::Write;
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

#[test]
fn rejects_bad_sizes_and_labels() {
    let mut buf = std::io::Cursor::new(vec![0u8; 4096]);
    assert_eq!(write_gpt(&mut buf, 4096, 1024, DISK_GUID, &[]), Err(Error::BadSectorSize));
    assert_eq!(write_fat32(&mut buf, 4096, 512, "backup", 1), Err(Error::BadLabel));
    assert_eq!(write_fat32(&mut buf, 4096, 512, "TOOLONGNAME1", 1), Err(Error::BadLabel));
    assert_eq!(write_exfat(&mut buf, 4096, 512, "twelve chars!", 1), Err(Error::BadLabel));
    assert_eq!(write_fat32(&mut buf, 512 * 10, 512, "OK", 1), Err(Error::TooSmall));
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
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn fat32_is_accepted_by_fsck_vfat() {
    let Some(fsck) = ["/usr/sbin/fsck.vfat", "/sbin/fsck.vfat"].into_iter().find(|p| Path::new(p).is_file()) else {
        eprintln!("skip: fsck.vfat is not installed");
        return;
    };
    // 4096-byte sectors need a larger volume before the cluster count is comfortable.
    for (sector, bytes) in [(512u32, 64 * 1024 * 1024u64), (4096, 512 * 1024 * 1024), (512, 2 * 1024 * 1024 * 1024)] {
        let path = temp_dir().join(format!("fat-{sector}-{bytes}.img"));
        let mut f = sparse(&path, bytes);
        write_fat32(&mut f, bytes, sector, "BACKUP", 0x1234_ABCD).expect("fat32");
        f.flush().unwrap();
        let (ok, text) = run(fsck, &["-n", path.to_str().unwrap()]);
        eprintln!("fsck.vfat -n {sector}/{bytes}:\n{text}");
        assert!(ok, "fsck.vfat -n failed for {sector}/{bytes}: {text}");
        assert!(text.contains("BACKUP") || text.to_ascii_lowercase().contains("fat"), "{text}");
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn exfat_boot_region_checksum_matches() {
    let bytes = 64 * 1024 * 1024u64;
    let mut disk = std::io::Cursor::new(vec![0u8; bytes as usize]);
    write_exfat(&mut disk, bytes, 512, "BACKUP", 0x1234_ABCD).expect("exfat");
    let img = disk.into_inner();
    assert_eq!(&img[3..11], b"EXFAT   ");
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
fn exfat_is_accepted_by_fsck_exfat() {
    let Some(fsck) = ["/usr/sbin/fsck.exfat", "/sbin/fsck.exfat", "/usr/bin/fsck.exfat"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
    else {
        eprintln!("skip: fsck.exfat is not installed");
        return;
    };
    for (sector, bytes) in [(512u32, 64 * 1024 * 1024u64), (4096, 64 * 1024 * 1024), (512, 2 * 1024 * 1024 * 1024)] {
        let path = temp_dir().join(format!("exfat-{sector}-{bytes}.img"));
        let mut f = sparse(&path, bytes);
        write_exfat(&mut f, bytes, sector, "BACKUP", 0x1234_ABCD).expect("exfat");
        f.flush().unwrap();
        let (ok, text) = run(fsck, &["-n", path.to_str().unwrap()]);
        eprintln!("fsck.exfat -n {sector}/{bytes}:\n{text}");
        assert!(ok, "fsck.exfat -n failed for {sector}/{bytes}: {text}");
        assert!(text.contains("clean"), "{text}");
        let _ = std::fs::remove_file(&path);
    }
}

/// Sizes and labels: the writers return an error or succeed, and never panic.
#[test]
fn fuzz_sizes_and_labels() {
    let mut rng = vergence_fuzz::Rng::new(0xD15C_F17);
    for i in 0..vergence_fuzz::iters(400) {
        let sector = if rng.one_in(2) { 512 } else { 4096 };
        let sectors = 1 + rng.below(4096) as u64;
        let bytes = sectors * u64::from(sector);
        let mut label = String::new();
        let n = rng.below(16);
        for _ in 0..n {
            label.push(char::from(b'A' + (rng.below(26) as u8)));
        }
        if rng.one_in(4) {
            label = label.to_ascii_lowercase();
        }
        vergence_fuzz::trying("diskfmt-sizes", label.as_bytes());
        let mut disk = std::io::Cursor::new(vec![0u8; bytes as usize]);
        let _ = write_gpt(&mut disk, bytes, sector, DISK_GUID, &[]);
        let _ = write_fat32(&mut disk, bytes, sector, &label, i as u32);
        let _ = write_exfat(&mut disk, bytes, sector, &label, i as u32);
        // A size that is not a whole number of sectors, and a wild sector size.
        let _ = write_gpt(&mut disk, bytes + 1, sector, DISK_GUID, &[]);
        let _ = write_fat32(&mut disk, bytes, 1000, "OK", 1);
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
