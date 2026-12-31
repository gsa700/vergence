//! What is installed from: the image on the stick this session was started
//! from. The session runs on a changed copy of it kept in memory; the image
//! itself is as it was made.

use std::path::Path;

/// Where the start-up image leaves the stick mounted.
pub const STICK: &str = "/run/initramfs/live";
/// The compressed image there, and in it the file system.
pub const IMAGE: &str = "LiveOS/squashfs.img";
pub const SYSTEM: &str = "LiveOS/rootfs.img";
/// In the system: what kind of image this is. build.sh writes it.
pub const KIND: &str = "etc/vergence/live-image";

/// The whole disks that the mount at `point` is on. None: not found out, or
/// it is not on a disk (an image read into memory, or one inside another stick).
pub fn disks(mounts: &str, sys: &Path, point: &str) -> Option<Vec<String>> {
    let l = mounts.lines().rfind(|l| l.split(' ').nth(4) == Some(point))?;
    let dir = std::fs::canonicalize(sys.join("dev/block").join(l.split(' ').nth(2)?)).ok()?;
    let whole = if dir.join("partition").exists() { dir.parent()? } else { &dir };
    let name = whole.file_name()?.to_str()?;
    crate::plan::disk_name(name).then(|| vec![name.to_string()])
}

/// What build.sh says of the image.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Kind {
    /// One with a way in for the lab: never to be installed.
    pub lab: bool,
    /// Its start-up image is ready for any computer and an encrypted disk.
    pub starts: bool,
}

pub fn kind(text: &str) -> Kind {
    let says = |w: &str| text.lines().any(|l| l.trim() == w);
    Kind { lab: says("kind=lab"), starts: says("start-up=ready") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stick_by_its_mount() {
        let d = std::env::temp_dir().join(format!("vergence-install-source-{}", std::process::id()));
        for (at, to) in [("8:17", "usb1/sdb/sdb1"), ("8:16", "usb1/sdb"), ("7:0", "virtual/loop0")] {
            let dir = d.join("devices").join(to);
            std::fs::create_dir_all(&dir).unwrap();
            if to.ends_with('1') {
                std::fs::write(dir.join("partition"), "1").unwrap();
            }
            std::fs::create_dir_all(d.join("dev/block")).unwrap();
            let _ = std::os::unix::fs::symlink(&dir, d.join("dev/block").join(at));
        }
        let mounted = |n: &str| disks(&format!("30 1 {n} / /run/initramfs/live ro - iso9660 /dev/x ro\n"), &d, STICK);
        assert_eq!(mounted("8:17"), Some(vec!["sdb".into()]));
        assert_eq!(mounted("8:16"), Some(vec!["sdb".into()]));
        assert_eq!(mounted("7:0"), None);
        assert_eq!(disks("", &d, STICK), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn what_kind_of_image() {
        assert_eq!(kind("kind=release\nstart-up=ready\n"), Kind { lab: false, starts: true });
        assert!(kind("kind=lab\n").lab);
    }
}
