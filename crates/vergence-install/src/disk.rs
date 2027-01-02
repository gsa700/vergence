//! The disks of this computer: which may be installed on, what is on them
//! now, and the chosen one opened so that it stays the one that was chosen.
//!
//! A disk's name can pass to another ("sdb" is pulled, and what is put in is
//! "sdb" again), so the kernel's count of disks (`diskseq`) and the size go
//! with it everywhere. What cannot be found out is a refusal.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use crate::layout::{SMALLEST, Stretch};
use crate::plan::{Plan, disk_name};

/// The opened encrypted volume's name, while installing.
pub const OPENED: &str = "vergence-install";

/// Where the system says these things: other folders in tests.
pub struct Places {
    pub sys: PathBuf,
    pub udev: PathBuf,
    pub mounts: PathBuf,
    pub swaps: PathBuf,
    /// The firmware's own variables.
    pub efi: PathBuf,
}

impl Places {
    pub fn system() -> Places {
        Places {
            sys: "/sys".into(),
            udev: "/run/udev/data".into(),
            mounts: "/proc/self/mountinfo".into(),
            swaps: "/proc/swaps".into(),
            efi: "/sys/firmware/efi/efivars".into(),
        }
    }
}

/// A disk that may be installed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub sequence: u64,
    pub bytes: u64,
    pub sector: u32,
    pub model: String,
    /// The end of its serial number, to tell two alike apart.
    pub serial: String,
    pub usb: bool,
    /// What is on it, each in words.
    pub holds: Vec<String>,
    /// Where its partitions are.
    pub parts: Vec<Stretch>,
}

pub(crate) fn line(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn number(p: &Path) -> Option<u64> {
    line(p)?.parse().ok()
}

/// A maker's words, fit to be shown.
fn shown(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_ascii_graphic() { c } else { ' ' }).take(80).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every whole disk there is, each found fit or with why not. `stick`: the
/// disks the live session runs from; None when that could not be found out.
pub fn all(at: &Places, stick: Option<&[String]>) -> Vec<(String, Result<Found, String>)> {
    let mut names: Vec<String> = std::fs::read_dir(at.sys.join("block"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| disk_name(n))
        .collect();
    names.sort_by_key(|n| (n.len(), n.clone()));
    names
        .into_iter()
        .map(|n| {
            let found = look(at, &n, stick);
            (n, found)
        })
        .collect()
}

/// The disk of this name, if a system may be installed on it.
pub fn look(at: &Places, name: &str, stick: Option<&[String]>) -> Result<Found, String> {
    let unknown = |what: &str| format!("{what} could not be found out");
    if !disk_name(name) {
        return Err("it is not a disk a system can be installed on".into());
    }
    let dir = std::fs::canonicalize(at.sys.join("block").join(name)).map_err(|_| "it is not here any more")?;
    let usb = dir.components().any(|c| c.as_os_str().to_str().is_some_and(|c| c.starts_with("usb")));
    match stick {
        Some(s) if s.iter().any(|s| s == name) => return Err("Vergence is running from it now".into()),
        // Started some other way than from the stick itself: then any of them may be it.
        None if usb || name.starts_with("mmcblk") => {
            return Err("it may be the one Vergence is running from".into());
        }
        _ => {}
    }
    let sequence = number(&dir.join("diskseq")).ok_or_else(|| unknown("which disk it is"))?;
    // The kernel counts in 512s, whatever the disk's own sectors are.
    let bytes = number(&dir.join("size")).and_then(|n| n.checked_mul(512)).ok_or_else(|| unknown("its size"))?;
    let sector = number(&dir.join("queue/logical_block_size")).ok_or_else(|| unknown("its sectors' size"))?;
    if number(&dir.join("ro")) != Some(0) {
        return Err("it can only be read".into());
    }
    if !matches!(sector, 512 | 4096) {
        return Err("its sectors have a size that is not usual".into());
    }
    if bytes < SMALLEST {
        return Err(format!("it is too small: {} GB are needed", SMALLEST / 1_000_000_000));
    }

    let mounts = std::fs::read_to_string(&at.mounts).map_err(|_| unknown("what is in use"))?;
    let swaps = std::fs::read_to_string(&at.swaps).map_err(|_| unknown("what is in use"))?;
    let loops = loops(&at.sys).ok_or_else(|| unknown("what is in use"))?;
    let (mut holds, mut parts) = (Vec::new(), Vec::new());
    let mut pieces = vec![(name.to_string(), dir.clone())];
    for e in std::fs::read_dir(&dir).map_err(|_| unknown("what is on it"))?.flatten() {
        if e.path().join("partition").exists() {
            let n = e.file_name().into_string().map_err(|_| unknown("what is on it"))?;
            pieces.push((n, e.path()));
        }
    }
    pieces.sort_by_key(|(n, _)| (n.len(), n.clone()));
    for (piece, at_piece) in &pieces {
        let dev = line(&at_piece.join("dev")).ok_or_else(|| unknown("what is on it"))?;
        let node = format!("/dev/{piece}");
        let used = mounts.lines().any(|l| {
            l.split(' ').nth(2) == Some(&dev)
                || l.split_once(" - ").and_then(|(_, after)| after.split(' ').nth(1)) == Some(&node)
        });
        // A part of something bigger: an open encrypted volume, an array, a group.
        // Not one an install left open that was stopped short: the next closes it.
        let mut on_it = std::fs::read_dir(at_piece.join("holders")).map_err(|_| unknown("what is in use"))?;
        let held = on_it.any(|h| h.is_ok_and(|h| line(&h.path().join("dm/name")).as_deref() != Some(OPENED)));
        if used || held || loops.contains(piece) || in_btrfs(&at.sys, piece) {
            return Err("something on it is in use: eject it first".into());
        }
        if swaps.lines().skip(1).any(|l| l.split_whitespace().next() == Some(&node)) {
            return Err("this computer uses it as memory (swap)".into());
        }
        match std::fs::read_to_string(at.udev.join(format!("b{dev}"))) {
            Ok(udev) => holds.extend(held_words(&udev, piece == name)),
            Err(_) => holds.push("something that could not be read".into()),
        }
        if piece != name {
            let at = |f: &str| number(&at_piece.join(f)).and_then(|n| n.checked_mul(512));
            let (start, len) = at("start").zip(at("size")).ok_or_else(|| unknown("what is on it"))?;
            parts.push(Stretch { start, len });
        }
    }
    holds.dedup();
    let of = |f: &str| line(&dir.join("device").join(f)).unwrap_or_default();
    let model = shown(&if name.starts_with("mmcblk") {
        of("name")
    } else {
        format!("{} {}", vendor(&of("vendor")), of("model"))
    });
    let udev = std::fs::read_to_string(at.udev.join(format!("b{}", line(&dir.join("dev")).unwrap_or_default())));
    let serial =
        udev.ok().and_then(|u| property(&u, "ID_SERIAL_SHORT").map(shown)).or_else(|| Some(shown(&of("serial"))));
    let serial = serial.unwrap_or_default();
    Ok(Found {
        name: name.into(),
        sequence,
        bytes,
        sector: sector as u32,
        model: if model.is_empty() { "a disk with no name".into() } else { model },
        serial: serial.chars().skip(serial.chars().count().saturating_sub(6)).collect(),
        usb,
        holds,
        parts,
    })
}

/// "ATA" is not a maker, and a virtual disk or an NVMe one has a number there.
fn vendor(v: &str) -> &str {
    if v == "ATA" || v.starts_with("0x") { "" } else { v }
}

pub(crate) fn property<'a>(udev: &'a str, key: &str) -> Option<&'a str> {
    udev.lines().find_map(|l| l.strip_prefix("E:")?.strip_prefix(key)?.strip_prefix('='))
}

/// A name as it was given: udev keeps all but the plainest signs as "\x2c".
fn plain(kept: &str) -> String {
    let mut parts = kept.split("\\x");
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        match part.get(..2).and_then(|n| u8::from_str_radix(n, 16).ok()) {
            Some(b) => {
                out.push(b);
                out.extend_from_slice(&part.as_bytes()[2..]);
            }
            None => {
                out.extend_from_slice(b"\\x");
                out.extend_from_slice(part.as_bytes());
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a disk or partition holds, from what udev found out about it.
fn held_words(udev: &str, whole: bool) -> Option<String> {
    if property(udev, "ID_PART_ENTRY_NAME").map(plain).as_deref() == Some(crate::layout::UNFINISHED) {
        return Some("an installation of Vergence that was not finished".into());
    }
    let label = property(udev, "ID_FS_LABEL").map(shown).filter(|l| !l.is_empty());
    let named = |what: &str| match &label {
        Some(l) => format!("{what} named \u{201c}{l}\u{201d}"),
        None => what.to_string(),
    };
    Some(match property(udev, "ID_FS_TYPE") {
        Some("linux_raid_member" | "isw_raid_member" | "ddf_raid_member") => {
            "a part of a RAID: the disks it belongs with may stop working".into()
        }
        Some("LVM2_member") => "a part of a volume group: the disks it belongs with may stop working".into(),
        Some("zfs_member") => "a part of a ZFS pool: the disks it belongs with may stop working".into(),
        Some("crypto_LUKS") => "an encrypted volume".into(),
        Some("BitLocker") => "an encrypted Windows volume (BitLocker)".into(),
        Some("ntfs") => named("a Windows volume"),
        Some("vfat") if property(udev, "ID_PART_ENTRY_TYPE") == Some("c12a7328-f81f-11d2-ba4b-00a0c93ec93b") => {
            "what another system starts with".into()
        }
        Some("swap") => return None,
        Some(kind) => named(&format!("a volume ({})", shown(kind))),
        None if whole => return None,
        // Microsoft's reserved part and the one GRUB is in say nothing to a
        // person. Any other may hold what nobody here can read.
        None => match property(udev, "ID_PART_ENTRY_TYPE") {
            Some("e3c9e316-0b5c-4db8-817d-f92df00215ae" | "21686148-6449-6e6f-744e-656564454649") => return None,
            _ => "a part with something unknown, or nothing, on it".into(),
        },
    })
}

fn in_btrfs(sys: &Path, piece: &str) -> bool {
    std::fs::read_dir(sys.join("fs/btrfs"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().join("devices").join(piece).exists())
}

/// What the loop devices stand on, by the last word of its path.
fn loops(sys: &Path) -> Option<Vec<String>> {
    let all = std::fs::read_dir(sys.join("block")).ok()?.flatten();
    Some(
        all.filter(|e| e.file_name().to_string_lossy().starts_with("loop"))
            .filter_map(|e| line(&e.path().join("loop/backing_file")))
            .filter_map(|p| p.strip_prefix("/dev/").map(str::to_string))
            .collect(),
    )
}

/// The disk the plan names, looked at now.
pub fn chosen(at: &Places, plan: &Plan, stick: Option<&[String]>) -> Result<Found, String> {
    let f = look(at, &plan.disk, stick).map_err(|why| format!("the disk cannot be used: {why}"))?;
    if f.sequence != plan.sequence || f.bytes != plan.bytes {
        return Err("another disk is there now than the one that was chosen".into());
    }
    Ok(f)
}

/// Whether the disk of this name is still the one that was looked at.
pub fn still(sys: &Path, f: &Found) -> bool {
    number(&sys.join("block").join(&f.name).join("diskseq")) == Some(f.sequence)
}

/// A partition's device by the number the table gave it, once it is there and
/// on this disk. A tool is given that and never "sdb4", which can pass to
/// another disk.
pub fn part(sys: &Path, f: &Found, guid: &str) -> Result<String, String> {
    let link = Path::new("/dev/disk/by-partuuid").join(guid);
    for _ in 0..100 {
        if !still(sys, f) {
            return Err("the disk was taken out".into());
        }
        if let Some(name) = std::fs::canonicalize(&link).ok().and_then(|p| Some(p.file_name()?.to_str()?.to_string())) {
            let disk = std::fs::canonicalize(sys.join("class/block").join(&name)).ok();
            let of = disk.as_deref().and_then(Path::parent).and_then(Path::file_name).and_then(|n| n.to_str());
            return if of == Some(&f.name) {
                Ok(link.to_string_lossy().into_owned())
            } else {
                Err("a part of the new table turned up on another disk".into())
            };
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Err("the disk's new parts did not appear".into())
}

#[cfg(target_os = "linux")]
mod asks {
    //! linux/fs.h.
    use std::ffi::c_ulong;
    pub const BLKRRPART: c_ulong = 0x125F;
    pub const BLKDISCARD: c_ulong = 0x1277;
    pub const BLKSSZGET: c_ulong = 0x1268;
    pub const BLKGETSIZE64: c_ulong = 0x8008_1272;
    pub const BLKGETDISKSEQ: c_ulong = 0x8008_1280;
}

/// The disk open for writing, held by this process alone.
pub struct Open(pub File);

#[cfg(target_os = "linux")]
impl Open {
    pub fn new(f: &Found) -> Result<Open, String> {
        use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
        const O_EXCL: i32 = 0o200;
        #[cfg(not(any(target_arch = "arm", target_arch = "aarch64")))]
        const O_NOFOLLOW: i32 = 0o400000;
        #[cfg(any(target_arch = "arm", target_arch = "aarch64"))]
        const O_NOFOLLOW: i32 = 0o100000;
        let path = Path::new("/dev").join(&f.name);
        // On a block device O_EXCL is refused while it, or a part of it, is
        // mounted or built on, and holds those off while it is open.
        let mut wait = 0;
        let file = loop {
            match OpenOptions::new().read(true).write(true).custom_flags(O_EXCL | O_NOFOLLOW).open(&path) {
                Ok(file) => break file,
                // udev and its like open a disk for a moment whenever it changes.
                Err(e) if e.raw_os_error() == Some(16) && wait < 30 => wait += 1,
                Err(e) if e.raw_os_error() == Some(16) => return Err("the disk is in use".into()),
                Err(e) => return Err(format!("the disk could not be opened ({e})")),
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        let open = Open(file);
        let is = open.0.metadata().is_ok_and(|m| m.file_type().is_block_device())
            && open.number(asks::BLKGETDISKSEQ) == Some(f.sequence)
            && open.number(asks::BLKGETSIZE64) == Some(f.bytes)
            && open.number(asks::BLKSSZGET) == Some(u64::from(f.sector));
        if is { Ok(open) } else { Err("another disk is there now than the one that was chosen".into()) }
    }

    fn number(&self, what: std::ffi::c_ulong) -> Option<u64> {
        use std::os::fd::AsRawFd;
        // One of these writes 32 bits, the others 64: zeros first, and room for both.
        let mut n = [0u8; 8];
        // SAFETY: each writes at most eight bytes, there.
        let r = unsafe { ioctl(self.0.as_raw_fd(), what, n.as_mut_ptr()) };
        (r == 0).then(|| {
            if what == asks::BLKSSZGET {
                u64::from(u32::from_ne_bytes([n[0], n[1], n[2], n[3]]))
            } else {
                u64::from_ne_bytes(n)
            }
        })
    }

    /// Tells an SSD that nothing on it is needed any more, for as much of it
    /// as goes in a few seconds: a large disk can take minutes. Many disks do
    /// not know this; nothing depends on it. How many bytes were told.
    pub fn discard(&self, bytes: u64) -> u64 {
        use std::os::fd::AsRawFd;
        const PIECE: u64 = 1 << 30;
        let (begun, mut at) = (std::time::Instant::now(), 0);
        while at < bytes && begun.elapsed().as_secs() < 5 {
            let range = [at, PIECE.min(bytes - at)];
            // SAFETY: reads two 64-bit numbers.
            if unsafe { ioctl(self.0.as_raw_fd(), asks::BLKDISCARD, range.as_ptr()) } != 0 {
                break;
            }
            at += range[1];
        }
        at
    }

    /// Has the kernel read the new table.
    pub fn read_again(&self) -> Result<(), String> {
        use std::os::fd::AsRawFd;
        self.0.sync_all().map_err(|e| format!("the disk did not take what was written ({e})"))?;
        for _ in 0..50 {
            // SAFETY: takes nothing.
            if unsafe { ioctl(self.0.as_raw_fd(), asks::BLKRRPART) } == 0 {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Err("the disk's new table was not read".into())
    }
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn ioctl(fd: i32, what: std::ffi::c_ulong, ...) -> i32;
}

#[cfg(not(target_os = "linux"))]
impl Open {
    pub fn new(_: &Found) -> Result<Open, String> {
        let _ = OpenOptions::new();
        Err("installing is not on this system yet".into())
    }
    pub fn discard(&self, _: u64) -> u64 {
        0
    }
    pub fn read_again(&self) -> Result<(), String> {
        Err("installing is not on this system yet".into())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up computer in a folder of its own.
    pub(crate) struct Computer(PathBuf);

    impl Computer {
        pub fn new(test: &str) -> Computer {
            let d = std::env::temp_dir().join(format!("vergence-install-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            for f in ["sys/block", "sys/devices", "udev"] {
                std::fs::create_dir_all(d.join(f)).unwrap();
            }
            std::fs::write(d.join("mounts"), "").unwrap();
            std::fs::write(d.join("swaps"), "Filename Type Size Used Priority\n").unwrap();
            Computer(d)
        }

        pub fn at(&self) -> Places {
            Places {
                sys: self.0.join("sys"),
                udev: self.0.join("udev"),
                mounts: self.0.join("mounts"),
                swaps: self.0.join("swaps"),
                efi: self.0.join("efi"),
            }
        }

        pub fn put(&self, file: &str, text: &str) {
            self.put_bytes(file, text.as_bytes());
        }

        pub fn put_bytes(&self, file: &str, text: &[u8]) {
            let p = self.0.join(file);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }

        /// A disk of 25 GB on `bus` ("pci/nvme", "pci/usb1/1-2"), with one partition.
        pub fn disk(&self, name: &str, bus: &str, minor: u32) {
            let d = format!("sys/devices/{bus}/{name}");
            for (f, t) in [
                ("diskseq", "9"),
                ("size", "50331648"),
                ("ro", "0"),
                ("queue/logical_block_size", "512"),
                ("dev", &format!("8:{minor}")),
                ("device/model", "Fine  Disk\n"),
                ("device/vendor", "ATA"),
            ] {
                self.put(&format!("{d}/{f}"), t);
            }
            let p = format!("{d}/{name}1");
            for (f, t) in
                [("partition", "1"), ("dev", &format!("8:{}", minor + 1)), ("start", "2048"), ("size", "4096")]
            {
                self.put(&format!("{p}/{f}"), t);
            }
            for h in [&d, &p] {
                std::fs::create_dir_all(self.0.join(h).join("holders")).unwrap();
            }
            std::os::unix::fs::symlink(self.0.join(&d), self.0.join("sys/block").join(name)).unwrap();
            self.put(&format!("udev/b8:{minor}"), "E:ID_SERIAL_SHORT=ABC123456789\n");
            self.put(&format!("udev/b8:{}", minor + 1), "E:ID_FS_TYPE=ntfs\nE:ID_FS_LABEL=Work\n");
        }
    }

    impl Drop for Computer {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_disk_and_what_it_holds() {
        let c = Computer::new("holds");
        c.disk("sda", "pci/ata1", 0);
        let f = look(&c.at(), "sda", Some(&[])).unwrap();
        assert_eq!(
            (f.model.as_str(), f.serial.as_str(), f.bytes, f.usb),
            ("Fine Disk", "456789", 25_769_803_776, false)
        );
        assert_eq!(f.holds, ["a Windows volume named \u{201c}Work\u{201d}"]);
        assert_eq!(f.parts, [Stretch { start: 1 << 20, len: 2 << 20 }]);
        for (udev, says) in [
            ("E:ID_FS_TYPE=linux_raid_member\n", "RAID"),
            ("E:ID_FS_TYPE=zfs_member\n", "ZFS"),
            ("E:ID_FS_TYPE=LVM2_member\n", "volume group"),
            ("E:ID_FS_TYPE=BitLocker\n", "BitLocker"),
            ("E:ID_PART_ENTRY_NAME=Vergence\\x2c\\x20not\\x20finished\nE:ID_FS_TYPE=crypto_LUKS\n", "not finished"),
        ] {
            c.put("udev/b8:1", udev);
            let holds = look(&c.at(), "sda", Some(&[])).unwrap().holds.join(" ");
            assert!(holds.contains(says), "{holds}");
        }
        for (kind, says) in [("e3c9e316-0b5c-4db8-817d-f92df00215ae", 0), ("0fc63daf-8483-4772-8e79-3d69d8477de4", 1)] {
            c.put("udev/b8:1", &format!("E:ID_PART_ENTRY_TYPE={kind}\n"));
            assert_eq!(look(&c.at(), "sda", Some(&[])).unwrap().holds.len(), says, "{kind}");
        }
    }

    #[test]
    fn the_stick_is_never_offered() {
        let c = Computer::new("stick");
        c.disk("sda", "pci/ata1", 0);
        c.disk("sdb", "pci/usb1/1-2", 16);
        c.disk("sdc", "pci/usb1/1-3", 32);
        let fit = |stick: Option<&[String]>| -> Vec<String> {
            all(&c.at(), stick).into_iter().filter(|(_, f)| f.is_ok()).map(|(n, _)| n).collect()
        };
        assert_eq!(fit(Some(&["sdb".into()])), ["sda", "sdc"]);
        // Which one it is could not be told: then no USB disk at all.
        assert_eq!(fit(None), ["sda"]);
    }

    #[test]
    fn a_disk_in_use_or_unfit_is_refused() {
        let c = Computer::new("use");
        c.disk("sda", "pci/ata1", 0);
        let no = |what: &str| assert!(look(&c.at(), "sda", Some(&[])).is_err(), "{what}");
        let yes = || assert!(look(&c.at(), "sda", Some(&[])).is_ok());
        yes();
        c.put("mounts", "30 1 8:1 / /mnt rw - ntfs3 /dev/sda1 rw\n");
        no("mounted");
        c.put("mounts", "30 1 0:40 / /mnt rw - btrfs /dev/sda1 rw\n");
        no("mounted, by name");
        c.put("mounts", "");
        c.put("swaps", "Filename Type\n/dev/sda1 partition 1 0 -2\n");
        no("swap");
        c.put("swaps", "Filename Type\n");
        for (file, was, now) in [
            ("ro", "0", "1"),
            ("size", "50331648", "1000000"),
            ("queue/logical_block_size", "512", "520"),
            ("diskseq", "9", ""),
        ] {
            c.put(&format!("sys/devices/pci/ata1/sda/{file}"), now);
            no(file);
            c.put(&format!("sys/devices/pci/ata1/sda/{file}"), was);
        }
        c.put("sys/fs/btrfs/x/devices/sda1/dev", "");
        no("one of a Btrfs's disks");
        std::fs::remove_dir_all(c.0.join("sys/fs")).unwrap();
        c.put("sys/block/loop0/loop/backing_file", "/dev/sda1\n");
        no("a loop on it");
        std::fs::remove_dir_all(c.0.join("sys/block/loop0")).unwrap();
        yes();
        c.put("sys/devices/pci/ata1/sda/sda1/holders/dm-0/dm/name", "home\n");
        no("held");
        c.put("sys/devices/pci/ata1/sda/sda1/holders/dm-0/dm/name", "vergence-install\n");
        yes();
        c.put("sys/devices/pci/ata1/sda/sda1/holders/dm-1/dm/name", "home\n");
        no("held by another too");
    }

    #[test]
    fn another_disk_of_the_same_name_is_not_it() {
        let c = Computer::new("another");
        c.disk("vdb", "pci/virtio1", 0);
        let plan = Plan::parse(crate::PLAN).unwrap();
        let f = chosen(&c.at(), &plan, Some(&[])).unwrap();
        assert!(still(&c.at().sys, &f));
        c.put("sys/devices/pci/virtio1/vdb/diskseq", "10");
        assert!(chosen(&c.at(), &plan, Some(&[])).unwrap_err().contains("another disk"));
        assert!(!still(&c.at().sys, &f));
    }
}
