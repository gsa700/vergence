//! The new system looked over before its disk can start: nothing of the live
//! session in it, and nobody can get in but the person it is for.

use std::path::Path;

/// What the image has for the live session alone, taken away from the copy; the
/// last three are then written anew (steps.rs), being this computer's own.
pub const ONLY_LIVE: [&str; 13] = [
    "etc/sv/chronyd/conf",
    "etc/vergence/live-chrony.conf",
    "var/lib/vdm/autologin",
    "etc/vergence/desktop.toml",
    "etc/vergence/live-image",
    "etc/skel/Desktop/About This Live Session.txt",
    "etc/skel/Desktop/Install Vergence.desktop",
    "etc/skel/.config/autostart/vergence-welcome.desktop",
    "etc/machine-id",
    "var/lib/random-seed",
    "etc/hostname",
    "etc/issue",
    "var/lib/dbus/machine-id",
];
const ANEW: [&str; 3] = ["etc/hostname", "etc/issue", "var/lib/dbus/machine-id"];

/// What must not be there at all: made by the live start, or in a lab's image.
const NEVER: [&str; 8] = [
    "etc/sudoers.d/99-void-live",
    "etc/polkit-1/rules.d/void-live.rules",
    "etc/default/live.conf",
    "etc/skel/.ssh",
    "etc/runit/runsvdir/default/sshd",
    "root/.ssh",
    "home/anon",
    "var/lib/vdm/autologin",
];

/// Everything found wrong with the system in the folder `root`. `networks`:
/// saved ones were asked for.
pub fn over(root: &Path, user: &str, networks: bool) -> Vec<String> {
    let mut wrong = Vec::new();
    let there = |p: &str| root.join(p).symlink_metadata().is_ok();
    wrong.extend(NEVER.iter().filter(|p| there(p)).map(|p| format!("{p} is there")));
    wrong.extend(
        ONLY_LIVE
            .iter()
            .filter(|p| !ANEW.contains(p) && !NEVER.contains(p) && there(p))
            .map(|p| format!("{p} is still there")),
    );
    if let Ok(keys) = std::fs::read_dir(root.join("etc/ssh")) {
        wrong.extend(
            keys.flatten()
                .filter(|k| k.file_name().to_string_lossy().starts_with("ssh_host_"))
                .map(|k| format!("a key of another computer, {}", k.file_name().to_string_lossy())),
        );
    }

    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_default();
    let (accounts, passwords) = (read("etc/passwd"), read("etc/shadow"));
    let mut theirs = false;
    for l in passwords.lines() {
        let mut f = l.split(':');
        let (name, kept) = (f.next().unwrap_or_default(), f.next().unwrap_or_default());
        if name == user {
            theirs = kept.starts_with('$') && kept.len() > 20;
        } else if kept.is_empty() || kept.contains('$') {
            // Empty: no password is asked for. One behind a "!" is locked, and
            // a single command from being one again.
            wrong.push(format!("the account {name} can log in"));
        }
    }
    if !theirs {
        wrong.push("the person's account has no password".into());
    }
    let people = accounts.lines().filter_map(|l| l.split(':').nth(2)?.parse::<u32>().ok());
    if people.filter(|n| (1000..60_000).contains(n)).count() != 1 {
        wrong.push("there is another person's account than the one asked for".into());
    }
    for (file, text) in [("sudoers".to_string(), read("etc/sudoers"))].into_iter().chain(
        std::fs::read_dir(root.join("etc/sudoers.d")).into_iter().flatten().flatten().map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let text = read(&format!("etc/sudoers.d/{name}"));
            (name, text)
        }),
    ) {
        if text.lines().any(|l| !l.trim_start().starts_with('#') && l.contains("NOPASSWD")) {
            wrong.push(format!("sudo asks for no password ({file})"));
        }
        if !matches!(file.as_str(), "sudoers" | "wheel") {
            wrong.push(format!("sudo has a rule nobody here made ({file})"));
        }
    }
    let root_accounts = accounts.lines().filter(|l| l.split(':').nth(2) == Some("0")).count();
    if root_accounts != 1 {
        wrong.push(format!("{root_accounts} accounts are root"));
    }
    if read("var/lib/dbus/machine-id").trim().len() != 32 {
        wrong.push("the computer has no number of its own".into());
    }
    if read("etc/issue").contains("anon") {
        wrong.push("the live session's greeting is there".into());
    }
    if accounts.lines().any(|l| l.starts_with("anon:")) {
        wrong.push("the live session's account is there".into());
    }
    if !networks && read("etc/wpa_supplicant/wpa_supplicant.conf").contains("network={") {
        wrong.push("saved networks nobody asked for".into());
    }
    let kernels = |start: &str| {
        std::fs::read_dir(root.join("boot"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(start))
            .filter(|e| e.metadata().is_ok_and(|m| m.len() > 1_000_000))
            .count()
    };
    if kernels("vmlinuz-") == 0 || kernels("initramfs-") == 0 {
        wrong.push("there is no kernel to start".into());
    }
    if read("boot/grub/grub.cfg").contains("root=live:") {
        wrong.push("it would start as a live session".into());
    }
    wrong
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_system_and_what_spoils_it() {
        let d = std::env::temp_dir().join(format!("vergence-install-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let put = |p: &str, t: &str| {
            let p = d.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        let hash = "$y$j9T$abcdefghijklmnop$abcdefghijklmnop";
        let shadow = format!("root:!x:1::::::\nbin:*:1::::::\nada:{hash}:1::::::\n");
        let passwd = "root:x:0:0:root:/root:/bin/bash\nada:x:1000:1000::/home/ada:/bin/zsh\n";
        put("etc/passwd", passwd);
        put("etc/shadow", &shadow);
        put("var/lib/dbus/machine-id", &"a".repeat(32));
        let big = "x".repeat(1_000_001);
        put("boot/vmlinuz-6.18", &big);
        put("boot/initramfs-6.18.img", &big);
        assert_eq!(over(&d, "ada", false), Vec::<String>::new());

        for p in NEVER.iter().chain(&ONLY_LIVE).filter(|p| !ANEW.contains(p)) {
            put(p, "x");
            assert!(!over(&d, "ada", false).is_empty(), "{p}");
            std::fs::remove_file(d.join(p)).unwrap();
        }
        for (file, text) in [
            ("etc/shadow", format!("root:{hash}:1::::::\nada:{hash}:1::::::\n")),
            ("etc/shadow", format!("root::1::::::\nada:{hash}:1::::::\n")),
            ("etc/shadow", "root:!x:1::::::\nada:!:1::::::\n".into()),
            ("etc/passwd", format!("{passwd}toor:x:0:0::/:/bin/sh\n")),
            ("etc/passwd", format!("{passwd}anon:x:1001:1001::/:/bin/sh\n")),
            ("etc/shadow", format!("root:!{hash}:1::::::\nada:{hash}:1::::::\n")),
            ("etc/passwd", format!("{passwd}bob:x:1001:1001::/:/bin/sh\n")),
            ("etc/sudoers.d/wheel", "%wheel ALL=(ALL) NOPASSWD: ALL\n".into()),
            ("etc/sudoers.d/other", "x ALL=(ALL) ALL\n".into()),
            ("etc/issue", "- anon:voidlinux".into()),
            ("var/lib/dbus/machine-id", "".into()),
            ("etc/ssh/ssh_host_rsa_key", "x".into()),
            ("etc/wpa_supplicant/wpa_supplicant.conf", "network={\n}\n".into()),
            ("boot/initramfs-6.18.img", "cut".into()),
            ("boot/grub/grub.cfg", "linux root=live:CDLABEL=x".into()),
        ] {
            let was = std::fs::read_to_string(d.join(file)).ok();
            put(file, &text);
            assert!(!over(&d, "ada", false).is_empty(), "{file}: {text}");
            match was {
                Some(t) => put(file, &t),
                None => std::fs::remove_file(d.join(file)).unwrap(),
            }
        }
        assert_eq!(over(&d, "ada", false), Vec::<String>::new());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
