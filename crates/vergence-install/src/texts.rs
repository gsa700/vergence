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
    // The start-up screen is there to ask for the disk's password. Without one
    // to ask for, a start is as it is on any Void.
    let line = if encrypt {
        format!("loglevel=3 quiet splash rd.luks.uuid={}", n.luks)
    } else {
        "loglevel=4 plymouth.enable=0".to_string()
    };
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

/// The system's Windows in the menu, after Vergence. In a file of its own in
/// etc/grub.d, so that it is there again when the menu is made anew with each
/// kernel. Windows' own program is started, where it is; nothing is mounted.
pub fn windows_menu(starts: &[crate::windows::Start]) -> String {
    let mut out = String::from("#!/bin/sh\n# Written when Vergence was installed.\ncat <<'EOF'\n");
    out += "if [ \"$grub_platform\" = efi ]; then\n";
    for (n, s) in starts.iter().enumerate() {
        let name = if n == 0 { "Windows".to_string() } else { format!("Windows ({})", n + 1) };
        out += &format!(
            "menuentry '{name}' --class windows --id windows-{fat} {{\n\tinsmod part_gpt\n\tinsmod fat\n\tinsmod chain\n\
             \tsearch --no-floppy --fs-uuid --set=root {fat}\n\tchainloader /EFI/Microsoft/Boot/bootmgfw.efi\n}}\n",
            fat = s.fat
        );
    }
    out + "fi\nEOF\n"
}

/// /etc/rc.conf with the computer's clock in local time, as Windows has it.
/// The start goes by the zone that is named here, before it knows the other.
pub fn local_clock(given: &str, zone: &str) -> String {
    let ours = |l: &str| ["HARDWARECLOCK=", "TIMEZONE="].iter().any(|k| l.trim_start().starts_with(k));
    let mut out: String = given.lines().filter(|l| !ours(l)).map(|l| format!("{l}\n")).collect();
    out += &format!("HARDWARECLOCK=\"localtime\"\nTIMEZONE=\"{zone}\"\n");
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
        assert!(t.contains(" splash "));
        let t = grub(given, &numbers(), false);
        assert!(!t.contains("luks") && !t.contains("splash") && t.contains("plymouth.enable=0"));
    }

    #[test]
    fn windows_in_the_menu_and_its_clock() {
        let start = |fat: &str| crate::windows::Start { part: String::new(), fat: fat.into(), listed: true };
        let t = windows_menu(&[start("5A80-60FA"), start("1111-2222")]);
        assert!(t.starts_with("#!/bin/sh\n") && t.contains("menuentry 'Windows' ") && t.contains("'Windows (2)'"));
        assert!(t.contains("--set=root 5A80-60FA\n\tchainloader /EFI/Microsoft/Boot/bootmgfw.efi\n}"));
        assert_eq!(t.matches('{').count(), t.matches('}').count());
        let t = local_clock("#HARDWARECLOCK=\"UTC\"\nTIMEZONE=UTC\nKEYMAP=us", "Asia/Tokyo");
        assert_eq!(t, "#HARDWARECLOCK=\"UTC\"\nKEYMAP=us\nHARDWARECLOCK=\"localtime\"\nTIMEZONE=\"Asia/Tokyo\"\n");
    }

    #[test]
    fn networks_and_nothing_else() {
        let given = "ctrl_interface=/tmp/x\nopensc_engine_path=/tmp/evil.so\n\nnetwork={\n\tssid=\"home\"\n\tpsk=\"a}b\"\n}\nload=1\nnetwork={\n\tssid=\"b\"\n}\n";
        let t = networks(given);
        assert_eq!(t.matches("network={").count(), 2);
        assert!(t.contains("psk=\"a}b\"") && !t.contains("evil") && !t.contains("load=1") && !t.contains("/tmp"));
        assert_eq!(networks("").lines().count(), 2);
    }
}
