//! Btrfs volumes from what any user may read: `/sys/fs/btrfs` on Linux.
//!
//! The kernel already parsed the volume. This never opens a device and never
//! reads a disk's bytes. Scrub progress is left out: the detailed scrub state
//! is not in that folder, and asking the `btrfs` tool can need root.

use std::path::{Path, PathBuf};

/// One Btrfs volume: its devices, how its data and metadata are kept, and
/// what is allocated and used.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BtrfsFs {
    pub uuid: String,
    pub label: String,
    /// Device names as the kernel lists them ("nvme0n1p3", "sdb1").
    pub devices: Vec<String>,
    /// "single", "mirrored", "striped", ...
    pub data_profile: String,
    pub metadata_profile: String,
    pub system_profile: String,
    /// Bytes the volume has set aside on its devices, and bytes of that in use.
    pub allocated: u64,
    pub used: u64,
    /// What the volume is doing now, in words for the page. Empty when idle.
    /// sysfs names balance, device add and the like; a scrub is not among them.
    pub doing: String,
}

/// Every mounted Btrfs volume sysfs knows. Empty when the folder is absent
/// (no Btrfs, or not Linux).
pub fn volumes() -> Vec<BtrfsFs> {
    if let Some(dir) = fixture_dir() {
        return volumes_in(&dir.join("btrfs"));
    }
    volumes_in(Path::new("/sys/fs/btrfs"))
}

/// The volume a partition belongs to, by UUID, else by device name.
pub fn volume_for<'a>(volumes: &'a [BtrfsFs], uuid: &str, device: &str) -> Option<&'a BtrfsFs> {
    if !uuid.is_empty()
        && let Some(v) = volumes.iter().find(|v| v.uuid == uuid)
    {
        return Some(v);
    }
    volumes.iter().find(|v| v.devices.iter().any(|d| d == device))
}

fn fixture_dir() -> Option<PathBuf> {
    std::env::var_os("VERGENCE_DISKS_FIXTURE").map(PathBuf::from)
}

/// Read every UUID folder under `root`. `features` is not a volume.
pub fn volumes_in(root: &Path) -> Vec<BtrfsFs> {
    let Ok(dir) = std::fs::read_dir(root) else { return Vec::new() };
    let mut out = Vec::new();
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == "features" || !e.path().is_dir() {
            continue;
        }
        if let Some(v) = read_volume(&e.path(), &name) {
            out.push(v);
        }
    }
    out.sort_by(|a, b| a.uuid.cmp(&b.uuid));
    out
}

fn read_volume(dir: &Path, uuid: &str) -> Option<BtrfsFs> {
    let devices = device_names(&dir.join("devices"));
    if devices.is_empty() && !dir.join("allocation").is_dir() {
        return None;
    }
    let data = space(&dir.join("allocation/data"));
    let metadata = space(&dir.join("allocation/metadata"));
    let system = space(&dir.join("allocation/system"));
    Some(BtrfsFs {
        uuid: uuid.to_string(),
        label: read(dir.join("label")).trim().to_string(),
        devices,
        data_profile: profile_word(&data.profile),
        metadata_profile: profile_word(&metadata.profile),
        system_profile: profile_word(&system.profile),
        allocated: data.disk_total.saturating_add(metadata.disk_total).saturating_add(system.disk_total),
        used: data.disk_used.saturating_add(metadata.disk_used).saturating_add(system.disk_used),
        doing: doing_word(&read(dir.join("exclusive_operation"))),
    })
}

struct Space {
    profile: String,
    disk_total: u64,
    disk_used: u64,
}

fn space(dir: &Path) -> Space {
    let profile = profile_dir(dir);
    Space { profile, disk_total: read_u64(dir.join("disk_total")), disk_used: read_u64(dir.join("disk_used")) }
}

/// The profile is the folder under data, metadata or system: `single`, `dup`,
/// `raid1`. Flags alone do not name it: a DUP metadata chunk can still show
/// only the metadata bit.
fn profile_dir(dir: &Path) -> String {
    let Ok(entries) = std::fs::read_dir(dir) else { return String::new() };
    let mut names: Vec<String> =
        entries.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names.join(",")
}

fn device_names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// Profile names in the words the page uses. DUP is two copies on one disk,
/// which is the mirrored case a single-disk volume has.
pub fn profile_word(profile: &str) -> String {
    if profile.is_empty() {
        return String::new();
    }
    profile
        .split(',')
        .map(|p| match p {
            "single" => "single",
            "dup" | "raid1" => "mirrored",
            "raid1c3" => "mirrored, three copies",
            "raid1c4" => "mirrored, four copies",
            "raid0" => "striped",
            "raid10" => "striped and mirrored",
            "raid5" => "parity",
            "raid6" => "double parity",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn doing_word(text: &str) -> String {
    match text.trim() {
        "" | "none" => String::new(),
        "balance" => "Balancing".into(),
        "balance paused" => "Balance paused".into(),
        "device add" => "Adding a device".into(),
        "device remove" => "Removing a device".into(),
        "device replace" => "Replacing a device".into(),
        "resize" => "Resizing".into(),
        "swap activate" => "Activating swap".into(),
        other => other.to_string(),
    }
}

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

fn read_u64(p: impl AsRef<Path>) -> u64 {
    read(p).trim().parse().unwrap_or(0)
}
