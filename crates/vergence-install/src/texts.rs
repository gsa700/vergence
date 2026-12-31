//! The files written for the new system.

use crate::layout::Numbers;

/// How the system's Btrfs is mounted, and its parts: each apart, so that a
/// snapshot of the system holds neither a person's files nor logs and caches.
pub const OPTIONS: &str = "noatime,compress=zstd:1";
pub const PARTS: [(&str, &str); 5] =
    [("@", ""), ("@home", "home"), ("@log", "var/log"), ("@cache", "var/cache"), ("@snapshots", ".snapshots")];

pub fn fstab(n: &Numbers) -> String {
    let mut out = String::from("# Written when Vergence was installed.\n");
    for (part, at) in PARTS {
        out += &format!("UUID={} /{at} btrfs {OPTIONS},subvol={part} 0 0\n", n.root);
    }
    out += &format!("UUID={} /boot ext4 noatime 0 2\n", n.boot);
    out += &format!("UUID={} /boot/efi vfat umask=0077 0 2\n", n.efi_written());
    out + "tmpfs /tmp tmpfs defaults,nosuid,nodev 0 0\n"
}

/// /etc/default/grub with what this system needs on the kernel's line.
pub fn grub(given: &str, n: &Numbers, encrypt: bool) -> String {
    let mut line = "loglevel=4".to_string();
    if encrypt {
        line += &format!(" rd.luks.uuid={}", n.luks);
    }
    let ours = [
        ("GRUB_DISTRIBUTOR", "Vergence"),
        ("GRUB_CMDLINE_LINUX_DEFAULT", line.as_str()),
        // It would mount every file system on every other disk to look for others.
        ("GRUB_DISABLE_OS_PROBER", "true"),
    ];
    let mut out: String = given
        .lines()
        .filter(|l| !ours.iter().any(|(k, _)| l.trim_start().strip_prefix(k).is_some_and(|r| r.starts_with('='))))
        .map(|l| format!("{l}\n"))
        .collect();
    for (k, v) in ours {
        out += &format!("{k}=\"{v}\"\n");
    }
    out
}

/// How a start-up image is made from now on. The live image's own was made
/// the same way (tools/live-image/postsetup.sh).
pub const START_UP: &str = include_str!("../../../tools/live-image/start-up.conf");

/// Over the login on a text console: the live image's own names an account and
/// its password. getty puts in the computer's name and the console's.
pub const GREETING: &str = "Vergence, on Void Linux. This is \\n, \\l.\n\n";

/// The networks of a wpa_supplicant.conf, under the lines Vergence's own has.
/// Not the rest of the file: it can name programs' files to load, as root, and
/// the live session's is any program's to change.
pub fn networks(given: &str) -> String {
    let mut out = String::from("ctrl_interface=/run/wpa_supplicant\nupdate_config=1\n");
    let mut inside = false;
    for l in given.lines() {
        inside |= l.trim() == "network={";
        if inside {
            out += l;
            out.push('\n');
        }
        inside &= l.trim() != "}";
    }
    out
}

pub const ADMINISTRATORS: &str = "%wheel ALL=(ALL:ALL) ALL\n";

/// The recovery key: digits, which every layout can type, 48 of them (159
/// bits). Bytes that would make some digits likelier are passed over.
pub fn recovery(mut random: impl FnMut() -> std::io::Result<u8>) -> std::io::Result<String> {
    let mut key = String::with_capacity(48);
    while key.len() < 48 {
        let b = random()?;
        if b < 250 {
            key.push(char::from(b'0' + b % 10));
        }
    }
    Ok(key)
}

/// It as shown to be written down: in eight groups.
pub fn in_groups(key: &str) -> String {
    key.as_bytes().chunks(6).map(|c| String::from_utf8_lossy(c)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::numbers;

    #[test]
    fn what_is_mounted_where() {
        let n = numbers();
        let t = fstab(&n);
        assert!(t.contains(&format!("UUID={} / btrfs noatime,compress=zstd:1,subvol=@ 0 0\n", n.root)));
        assert!(t.contains("/boot/efi vfat"));
        // Never a name that can pass to another disk.
        assert!(!t.contains("/dev/"));
        assert!(t.lines().skip(1).all(|l| l.split(' ').count() == 6));
    }

    #[test]
    fn the_kernels_line() {
        let given = "GRUB_DEFAULT=0\nGRUB_DISTRIBUTOR=\"Void\"\nGRUB_CMDLINE_LINUX_DEFAULT=\"loglevel=4\"\n#GRUB_X=1\n";
        let t = grub(given, &numbers(), true);
        assert_eq!(t.matches("GRUB_CMDLINE_LINUX_DEFAULT").count(), 1);
        assert!(t.contains("rd.luks.uuid=") && t.contains("GRUB_DISTRIBUTOR=\"Vergence\"") && t.contains("#GRUB_X=1"));
        assert!(!grub(given, &numbers(), false).contains("luks"));
    }

    #[test]
    fn networks_and_nothing_else() {
        let given = "ctrl_interface=/tmp/x\nopensc_engine_path=/tmp/evil.so\n\nnetwork={\n\tssid=\"home\"\n\tpsk=\"a}b\"\n}\nload=1\nnetwork={\n\tssid=\"b\"\n}\n";
        let t = networks(given);
        assert_eq!(t.matches("network={").count(), 2);
        assert!(t.contains("psk=\"a}b\"") && !t.contains("evil") && !t.contains("load=1") && !t.contains("/tmp"));
        assert_eq!(networks("").lines().count(), 2);
    }

    #[test]
    fn a_recovery_key() {
        let mut b = 240u8;
        let k = recovery(|| {
            b = b.wrapping_add(1);
            Ok(b)
        })
        .unwrap();
        assert!(k.len() == 48 && k.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(in_groups(&k).split(' ').count(), 8);
        assert!(k.starts_with("123456789012"), "250 to 255 are passed over: {k}");
    }
}
