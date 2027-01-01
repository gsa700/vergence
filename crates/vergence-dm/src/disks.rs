//! Erasing a removable drive, or writing an image to one: what a program may ask
//! for, and vdm's own look at the drive before anyone is asked for a password.
//!
//! Which drive it is comes from the kernel and never from the program: the
//! program names one as the kernel does, with the number the kernel gave it when
//! it appeared (`diskseq`: a drive plugged in later has another, the same model
//! in the same port too) and its size. [`look`] refuses whatever is not a USB
//! drive or a memory card, is in use, or is not that one; what it cannot find
//! out is a refusal. It reads what the kernel and udev already know, never the
//! drive.
//!
//! In use is said here for the person's sake. What decides is opening the drive
//! for oneself alone, when it is erased or written.
//!
//! An image comes as an open file, after the yes (run.rs): nothing here opens a
//! file somebody named. Its size is checked against that file; its name is the
//! program's word for it, and is only shown.

use std::path::{Path, PathBuf};

pub mod run;
mod write;

/// What the one volume is to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    ExFat,
    Fat32,
}

impl Format {
    pub fn word(self) -> &'static str {
        match self {
            Format::ExFat => "exfat",
            Format::Fat32 => "fat32",
        }
    }

    fn from_word(w: &str) -> Option<Format> {
        [Format::ExFat, Format::Fat32].into_iter().find(|f| f.word() == w)
    }

    fn label(self) -> &'static str {
        match self {
            Format::ExFat => "exFAT",
            Format::Fat32 => "FAT32",
        }
    }
}

/// The drive a program means.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Named {
    /// The kernel's name, "sdb": never a path.
    disk: String,
    sequence: u64,
    bytes: u64,
}

impl Named {
    fn parse(disk: &str, sequence: &str, bytes: &str) -> Result<Named, String> {
        if !disk_name(disk) {
            return Err(NOT_REMOVABLE.into());
        }
        let bytes = number(bytes).ok_or("a size in bytes")?;
        Ok(Named { disk: disk.to_string(), sequence: number(sequence).ok_or("a disk's sequence number")?, bytes })
    }

    fn words(&self) -> [String; 3] {
        [self.disk.clone(), self.sequence.to_string(), self.bytes.to_string()]
    }
}

const NOT_REMOVABLE: &str = "only a USB drive or a memory card can be erased or written";

/// What a drive is opened for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Erase(Erase),
    Write(WriteImage),
}

impl Job {
    /// The action's name and its words, or why not.
    pub fn parse(action: &str, words: &[&str]) -> Result<Job, String> {
        match action {
            ERASE => Erase::parse(words).map(Job::Erase),
            WRITE => WriteImage::parse(words).map(Job::Write),
            _ => Err("no such action".into()),
        }
    }

    pub fn action(&self) -> &'static str {
        match self {
            Job::Erase(_) => ERASE,
            Job::Write(_) => WRITE,
        }
    }

    fn drive(&self) -> &Named {
        match self {
            Job::Erase(e) => &e.drive,
            Job::Write(w) => &w.drive,
        }
    }

    fn words(&self) -> [String; 5] {
        match self {
            Job::Erase(e) => e.words(),
            Job::Write(w) => w.words(),
        }
    }

    /// What the prompt says, of the drive as vdm found it.
    pub fn describe(&self, found: Option<&Found>) -> String {
        match self {
            Job::Erase(e) => e.describe(found),
            Job::Write(w) => w.describe(found),
        }
    }

    /// For the log: which drive it was, and what for.
    pub fn logged(&self) -> String {
        let [disk, sequence, bytes, what, _] = self.words();
        format!("{} {disk} {sequence} {bytes} {what}", self.action())
    }
}

/// The two actions' names.
pub const ERASE: &str = "disks.erase";
pub const WRITE: &str = "disks.write";

/// How far the writing of an image is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Writing = 1,
    /// All of it is written; it is read back and compared.
    Checking,
    /// Its beginning, which makes the drive one that starts. Not canceled any
    /// more.
    Finishing,
}

impl Step {
    pub fn from_number(n: u8) -> Option<Step> {
        [Step::Writing, Step::Checking, Step::Finishing].into_iter().find(|s| *s as u8 == n)
    }
}

/// An image to be written, as a program asks for it, its words checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteImage {
    drive: Named,
    /// The image's size.
    image: u64,
    /// Its file's name, for the prompt.
    name: String,
}

/// Below this a drive has no room for what is cleared and kept apart.
const LEAST_WRITTEN: u64 = 8 * 1024 * 1024;

impl WriteImage {
    /// `disk sequence bytes image-bytes name`, or why not.
    pub fn parse(words: &[&str]) -> Result<WriteImage, String> {
        let [disk, sequence, bytes, image, name] = words else {
            return Err("an image is a disk, its sequence, its size, the image's size and its name".into());
        };
        let drive = Named::parse(disk, sequence, bytes)?;
        if drive.bytes < LEAST_WRITTEN || !drive.bytes.is_multiple_of(512) {
            return Err("that drive is too small to write an image to".into());
        }
        let image = number(image).ok_or("the image's size in bytes")?;
        if image == 0 {
            return Err("the image is empty".into());
        }
        if image > drive.bytes {
            let (is, has) = (size_words(image), size_words(drive.bytes));
            return Err(if is == has {
                format!("the image is a little larger than the drive ({is})")
            } else {
                format!("the image is {is} and the drive {has}: it does not fit")
            });
        }
        if name.is_empty() || name.len() > 255 || name.contains('/') || name.contains(char::is_control) {
            return Err("an image's name is a file's name".into());
        }
        Ok(WriteImage { drive, image, name: name.to_string() })
    }

    /// The words [`WriteImage::parse`] reads.
    pub fn words(&self) -> [String; 5] {
        let [disk, sequence, bytes] = self.drive.words();
        [disk, sequence, bytes, self.image.to_string(), self.name.clone()]
    }

    /// The image's size.
    pub fn bytes(&self) -> u64 {
        self.image
    }

    fn describe(&self, found: Option<&Found>) -> String {
        let image = format!("Write \u{201c}{}\u{201d}, {},", shown_to(&self.name, 60), size_words(self.image));
        let Some(f) = found else { return format!("{image} to a drive. Everything on it is lost") };
        format!(
            "{image} to \u{201c}{}\u{201d}, {}, {}. Everything on it is lost{}",
            f.model,
            size_words(self.drive.bytes),
            f.bus,
            f.holding()
        )
    }
}

/// An erase as a program asks for it, its words checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Erase {
    drive: Named,
    pub format: Format,
    /// The new volume's name; may be empty.
    pub name: String,
}

/// The smallest drive that is erased: below it FAT32 has no room for itself.
const LEAST: u64 = 64 * 1000 * 1000;

impl Erase {
    /// `disk sequence bytes format name`, or why not.
    pub fn parse(words: &[&str]) -> Result<Erase, String> {
        let [disk, sequence, bytes, format, name] = words else {
            return Err("an erase is a disk, its sequence, its size, a format and a name".into());
        };
        let format = Format::from_word(format).ok_or("no such format")?;
        let drive = Named::parse(disk, sequence, bytes)?;
        if drive.bytes < LEAST {
            return Err("that drive is too small to erase here".into());
        }
        // FAT32 counts its sectors in 32 bits.
        if format == Format::Fat32 && drive.bytes / 512 > u64::from(u32::MAX) {
            return Err("that drive is too large for FAT32: choose exFAT".into());
        }
        volume_name(name, format)?;
        Ok(Erase { drive, format, name: name.to_string() })
    }

    /// The words [`Erase::parse`] reads.
    pub fn words(&self) -> [String; 5] {
        let [disk, sequence, bytes] = self.drive.words();
        [disk, sequence, bytes, self.format.word().to_string(), self.name.clone()]
    }

    fn describe(&self, found: Option<&Found>) -> String {
        let volume = match self.name.as_str() {
            "" => format!("one empty {} volume with no name", self.format.label()),
            n => format!("one empty {} volume named \u{201c}{n}\u{201d}", self.format.label()),
        };
        let Some(f) = found else { return format!("Erase a drive and make {volume}. Everything on it is lost") };
        format!(
            "Erase \u{201c}{}\u{201d}, {}, {}, and make {volume}. Everything on it is lost{}",
            f.model,
            size_words(self.drive.bytes),
            f.bus,
            f.holding()
        )
    }
}

/// A drive as vdm found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its maker's words for it, cleaned.
    model: String,
    /// "connected by USB", "a memory card".
    bus: &'static str,
    /// What is on it now, each in words.
    holds: Vec<String>,
}

impl Found {
    /// The end of the prompt.
    fn holding(&self) -> String {
        match self.holds.as_slice() {
            [] => String::new(),
            h => format!(". It now holds {}", listed(h)),
        }
    }
}

/// Where the kernel and udev say these things: other folders in tests.
pub struct Places {
    /// /sys.
    pub sys: PathBuf,
    /// /run/udev/data.
    pub udev: PathBuf,
    /// /proc/self/mountinfo and /proc/swaps.
    pub mounts: PathBuf,
    pub swaps: PathBuf,
}

impl Places {
    pub fn system() -> Places {
        Places {
            sys: "/sys".into(),
            udev: "/run/udev/data".into(),
            mounts: "/proc/self/mountinfo".into(),
            swaps: "/proc/swaps".into(),
        }
    }
}

/// The drive a job names, if it is there, is that one, and may be erased or
/// written.
pub fn look(at: &Places, job: &Job) -> Result<Found, String> {
    if !cfg!(target_os = "linux") {
        return Err("erasing or writing a drive is not on this system yet".into());
    }
    let ask = job.drive();
    let gone = || "that drive is not here any more".to_string();
    let unknown = |what: &str| format!("the drive was not changed: {what} could not be found out");
    let dir = std::fs::canonicalize(at.sys.join("block").join(&ask.disk)).map_err(|_| gone())?;

    let sequence = number(&line(&dir.join("diskseq")).ok_or_else(|| unknown("which drive it is"))?);
    let sectors = number(&line(&dir.join("size")).ok_or_else(|| unknown("its size"))?);
    // The kernel counts a disk in 512s, whatever its own sectors are.
    if sequence != Some(ask.sequence) || sectors.and_then(|n| n.checked_mul(512)) != Some(ask.bytes) {
        return Err("this is not the drive that was chosen; nothing was changed".into());
    }

    let card = ask.disk.starts_with("mmcblk");
    let bus = if card {
        // "MMC" is flash soldered into the computer.
        match line(&dir.join("device/type")).as_deref() {
            Some("SD") => "a memory card",
            _ => return Err(NOT_REMOVABLE.into()),
        }
    } else if on_usb(&at.sys, &dir) {
        "connected by USB"
    } else {
        return Err(NOT_REMOVABLE.into());
    };
    match line(&dir.join("ro")).as_deref() {
        Some("0") => {}
        Some(_) if card => return Err("this card is locked: slide its switch and try again".into()),
        Some(_) => return Err("this drive can only be read".into()),
        None => return Err(unknown("whether it can be written")),
    }

    let parts = parts(&dir, &ask.disk).ok_or_else(|| unknown("what is on it"))?;
    let mounts = std::fs::read_to_string(&at.mounts).map_err(|_| unknown("what is in use"))?;
    let swaps = std::fs::read_to_string(&at.swaps).map_err(|_| unknown("what is in use"))?;
    let mut holds = Vec::new();
    for p in &parts {
        let held = match std::fs::read_to_string(at.udev.join(format!("b{}", p.number))) {
            Ok(udev) => held(&udev),
            Err(_) => Some("something that could not be read".into()),
        };
        let name = held.clone().unwrap_or_else(|| "something on it".into());
        let points = mounted_at(&mounts, p);
        if points.iter().any(|m| system_place(m)) {
            return Err("this computer runs from that drive".into());
        }
        if !points.is_empty() {
            return Err(format!("{name} is still in use: close what is using it and try again"));
        }
        if swaps.lines().skip(1).any(|l| l.split_whitespace().next() == Some(&format!("/dev/{}", p.name))) {
            return Err("this computer uses that drive as memory (swap)".into());
        }
        // An unlocked encrypted volume, a RAID's member, a volume group's; a
        // Btrfs of several disks names only one of them where it is mounted.
        if p.held || btrfs_has(&at.sys, &p.name) {
            return Err(format!("{name} is still in use: lock or stop it and try again"));
        }
        // A disk image's device, on the drive or a part of it: nothing else tells.
        if loops(&at.sys).ok_or_else(|| unknown("what is in use"))?.contains(&p.name) {
            return Err(format!("{name} is still in use as a disk image: close it and try again"));
        }
        holds.extend(held);
    }
    // Said now and not after the password; the writer decides for itself.
    let sector = line(&dir.join("queue/logical_block_size")).and_then(|s| s.parse::<u32>().ok());
    match (job, sector) {
        (Job::Erase(e), Some(sector)) if write::Plan::new(e, sector, [0; 40]).is_err() => {
            return Err(format!("the drive cannot hold a volume of the format {}", e.format.label()));
        }
        // Images are laid out for sectors of 512.
        (Job::Write(_), Some(sector)) if sector != write::SECTOR => {
            return Err("a computer could not start from this drive: its sectors are larger than an image's".into());
        }
        (Job::Write(_), None) => return Err(unknown("the size of its sectors")),
        _ => {}
    }
    let model = if card {
        line(&dir.join("device/name")).unwrap_or_default()
    } else {
        ["vendor", "model"].map(|f| line(&dir.join("device").join(f)).unwrap_or_default()).join(" ")
    };
    let model = shown(&model);
    Ok(Found { model: if model.is_empty() { "a drive with no name".into() } else { model }, bus, holds })
}

/// The disk itself, or one of its partitions.
struct Piece {
    name: String,
    /// The kernel's number for it, "8:17".
    number: String,
    /// Something is built on it.
    held: bool,
}

fn parts(dir: &Path, disk: &str) -> Option<Vec<Piece>> {
    let piece = |dir: &Path, name: &str| {
        Some(Piece {
            name: name.to_string(),
            number: line(&dir.join("dev"))?,
            held: std::fs::read_dir(dir.join("holders")).ok()?.next().is_some(),
        })
    };
    let mut all = vec![piece(dir, disk)?];
    let mut inside: Vec<String> = Vec::new();
    for e in std::fs::read_dir(dir).ok()? {
        let e = e.ok()?;
        if e.path().join("partition").exists() {
            inside.push(e.file_name().into_string().ok()?);
        }
    }
    inside.sort_by_key(|n| (n.len(), n.clone()));
    for n in inside {
        all.push(piece(&dir.join(&n), &n)?);
    }
    Some(all)
}

/// Where a piece is mounted, by its number or, for file systems that have a
/// number of their own (Btrfs), by its name.
fn mounted_at(mounts: &str, p: &Piece) -> Vec<String> {
    let node = format!("/dev/{}", p.name);
    mounts
        .lines()
        .filter_map(|l| {
            let (before, after) = l.split_once(" - ")?;
            let mut f = before.split(' ').skip(2);
            let (number, _, point) = (f.next()?, f.next()?, f.next()?);
            (number == p.number || after.split(' ').nth(1) == Some(&node)).then(|| point.to_string())
        })
        .collect()
}

fn system_place(point: &str) -> bool {
    ["/", "/boot", "/boot/efi", "/efi", "/usr", "/var", "/home"].contains(&point)
}

/// What the loop devices stand on, by the last word of its path ("sdb1").
/// None: it could not be found out.
fn loops(sys: &Path) -> Option<Vec<String>> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(sys.join("block")).ok()? {
        let e = e.ok()?;
        if !e.file_name().to_string_lossy().starts_with("loop") {
            continue;
        }
        // One that stands on nothing has no such file.
        match std::fs::read_to_string(e.path().join("loop/backing_file")) {
            Ok(p) => all.extend(Path::new(p.trim_end()).file_name().map(|n| n.to_string_lossy().into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(all)
}

fn btrfs_has(sys: &Path, name: &str) -> bool {
    std::fs::read_dir(sys.join("fs/btrfs"))
        .is_ok_and(|all| all.flatten().any(|e| e.path().join("devices").join(name).exists()))
}

/// Below a USB controller, as its real path in /sys says.
fn on_usb(sys: &Path, dir: &Path) -> bool {
    let Ok(sys) = std::fs::canonicalize(sys) else { return false };
    dir.strip_prefix(sys.join("devices")).is_ok_and(|p| {
        p.components()
            .any(|c| c.as_os_str().to_str().and_then(|c| c.strip_prefix("usb")).is_some_and(|n| number(n).is_some()))
    })
}

/// What udev's record says a piece holds, in words; None for nothing known.
fn held(udev: &str) -> Option<String> {
    let field = |k: &str| {
        udev.lines().find_map(|l| l.strip_prefix("E:")?.strip_prefix(k)?.strip_prefix('=')).filter(|v| !v.is_empty())
    };
    let kind = field("ID_FS_TYPE")?;
    let fixed = match kind {
        "crypto_LUKS" | "BitLocker" => Some("an encrypted volume"),
        "zfs_member" => Some("part of a ZFS pool"),
        "linux_raid_member" => Some("part of a RAID"),
        "LVM2_member" => Some("part of a volume group"),
        _ => None,
    };
    if let Some(f) = fixed {
        return Some(f.into());
    }
    let label = shown(&unescaped(field("ID_FS_LABEL_ENC").or(field("ID_FS_LABEL")).unwrap_or_default()));
    Some(if label.is_empty() { "a volume with no name".into() } else { format!("\u{201c}{label}\u{201d}") })
}

/// udev's "\x20" undone.
fn unescaped(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let code = (b[i] == b'\\' && b.get(i + 1) == Some(&b'x'))
            .then(|| s.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 4 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Words that came with the drive, whoever wrote them there: one line, short,
/// and nothing that hides or reorders the prompt's own.
fn shown(s: &str) -> String {
    shown_to(s, 40)
}

fn shown_to(s: &str, most: usize) -> String {
    let words = s.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::elevate::shortened(&crate::elevate::shown_name(&words), most)
}

fn listed(all: &[String]) -> String {
    match all {
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
        [] => String::new(),
    }
}

/// A size as it is printed on the drive.
pub(crate) fn size_words(bytes: u64) -> String {
    let (n, unit) = match bytes {
        b if b >= 1_000_000_000_000 => (b as f64 / 1e12, "TB"),
        b if b >= 1_000_000_000 => (b as f64 / 1e9, "GB"),
        b if b >= 1_000_000 => (b as f64 / 1e6, "MB"),
        b if b >= 1000 => (b as f64 / 1e3, "kB"),
        1 => return "1 byte".into(),
        b => return format!("{b} bytes"),
    };
    if n < 9.95 && (n - n.round()).abs() >= 0.05 { format!("{n:.1} {unit}") } else { format!("{n:.0} {unit}") }
}

/// A whole disk's name that can be a USB drive's or a card's: "sdb",
/// "mmcblk0"; not a partition's, nor an eMMC's boot part ("mmcblk0boot0").
fn disk_name(n: &str) -> bool {
    let all = |s: &str, ok: fn(&u8) -> bool| (1..=8).contains(&s.len()) && s.as_bytes().iter().all(ok);
    n.strip_prefix("sd").is_some_and(|r| all(r, u8::is_ascii_lowercase))
        || n.strip_prefix("mmcblk").is_some_and(|r| all(r, u8::is_ascii_digit))
}

fn volume_name(n: &str, format: Format) -> Result<(), String> {
    if n.encode_utf16().count() > 11 {
        return Err("a volume's name has at most 11 characters".into());
    }
    if n.starts_with(' ') || n.ends_with(' ') {
        return Err("a volume's name does not begin or end with a space".into());
    }
    let ok = match format {
        Format::Fat32 => {
            n.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, b' ' | b'_' | b'-'))
        }
        // What Windows allows in one; and the prompt shows it.
        Format::ExFat => {
            !n.chars().any(|c| c.is_control() || "\"*/:<>?\\|".contains(c)) && crate::elevate::shown_name(n) == n
        }
    };
    match (ok, format) {
        (true, _) => Ok(()),
        (false, Format::Fat32) => Err("a FAT32 volume's name has capital letters, digits, spaces, - and _".into()),
        (false, Format::ExFat) => Err("a character in the volume's name is not allowed".into()),
    }
}

/// Digits only: no sign, no spaces, no leading zero.
fn number(s: &str) -> Option<u64> {
    let plain = !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    plain.then(|| s.parse().ok()).flatten()
}

fn line(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
