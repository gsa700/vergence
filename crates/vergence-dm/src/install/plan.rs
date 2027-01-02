//! What the person chose, as the installer's window hands it over: `key=value`
//! lines. No password is ever among them; a plan that has one is refused, so
//! that nobody comes to rely on it. Read by this one function wherever it
//! arrives: in vdm before anything is asked, and in the engine before anything
//! is done.

use crate::elevate::LOGIN_SHELLS;
use crate::keyboard;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The kernel's name for the disk ("nvme0n1"), the number it gave it when it
    /// appeared, and its size: all three have to be right.
    pub disk: String,
    pub sequence: u64,
    pub bytes: u64,
    pub encrypt: bool,
    /// A second key for the encrypted disk, to be written down.
    pub recovery: bool,
    /// The account's name, and the person's own.
    pub user: String,
    pub full_name: String,
    /// What their terminals run, one of [`LOGIN_SHELLS`].
    pub shell: &'static str,
    pub computer: String,
    pub zone: String,
    pub keyboard: &'static keyboard::Choice,
    /// Take along the Wi-Fi networks joined in the live session.
    pub networks: bool,
    /// A Windows that is on another disk in our loader's menu, and first in the
    /// computer's own list of what it starts.
    pub windows_menu: bool,
    pub windows_first: bool,
}

/// Names that are, or may become, an account of the system's.
const TAKEN: [&str; 12] =
    ["root", "anon", "nobody", "daemon", "bin", "sys", "adm", "wheel", "users", "guest", "void", "vergence"];

/// 1 to 32 of a-z, 0-9, '-' and '_', a letter first: what every tool takes.
pub fn user_name(name: &str) -> Result<(), String> {
    let mut c = name.chars();
    if !c.next().is_some_and(|c| c.is_ascii_lowercase()) {
        return Err("the account's name has to begin with a small letter a to z".into());
    }
    if name.len() > 32 || !c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_')) {
        return Err("the account's name can have small letters, digits, - and _, 32 at most".into());
    }
    if TAKEN.contains(&name) {
        return Err(format!("the name {name} is the system's own: choose another"));
    }
    Ok(())
}

/// Not one the system that is installed has already, as an account or a group:
/// making the account comes after the disk is erased, and would fail there.
/// `accounts`: its etc/passwd and its etc/group.
pub fn free_name(name: &str, accounts: &[&str]) -> Result<(), String> {
    if accounts.iter().flat_map(|a| a.lines()).any(|l| l.split(':').next() == Some(name)) {
        return Err(format!("the name {name} is the system's own: choose another"));
    }
    Ok(())
}

/// A host name's one part: letters, digits, '-', not at an end.
pub fn computer_name(name: &str) -> Result<(), String> {
    let fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if name.is_empty() || name.len() > 63 || !name.chars().all(fine) || name.starts_with('-') || name.ends_with('-') {
        return Err("the computer's name can have letters, digits and -, 63 at most".into());
    }
    Ok(())
}

/// The name goes into a line of /etc/passwd, where ':' and ',' part fields.
pub fn full_name(name: &str) -> Result<(), String> {
    if name.chars().count() > 80 || name.chars().any(|c| c.is_control() || matches!(c, ':' | ',' | '=')) {
        return Err("the person's name can have no : , or = in it, and 80 letters at most".into());
    }
    Ok(())
}

/// What the kernel calls a whole disk that can hold a system.
pub fn disk_name(name: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit());
    let letters = |s: &str| !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_lowercase());
    ["sd", "vd", "xvd"].iter().any(|p| name.strip_prefix(p).is_some_and(letters))
        || name.strip_prefix("mmcblk").is_some_and(digits)
        || name
            .strip_prefix("nvme")
            .and_then(|r| r.split_once('n'))
            .is_some_and(|(controller, space)| digits(controller) && digits(space))
}

/// The fewest characters of a disk's password.
pub const DISK_LEAST: usize = 8;

/// A password as it may be: something, on one line, within what a tool takes.
pub fn password(p: &[u8]) -> Result<(), String> {
    match std::str::from_utf8(p) {
        Ok("") => Err("a password is missing".into()),
        Ok(s) if s.len() > 500 || s.chars().any(char::is_control) => Err("a password cannot be used as it is".into()),
        Ok(_) => Ok(()),
        Err(_) => Err("a password cannot be used as it is".into()),
    }
}

/// The disk's: typed before the system runs, on a console, where a letter with
/// an accent may come out as other bytes than the window gave. Being shut out of
/// the disk is worse than doing without one. And not a short one: nothing slows
/// down who has the disk and tries one after another.
pub fn disk_password(p: &[u8]) -> Result<(), String> {
    password(p)?;
    if !p.iter().all(|b| matches!(b, 0x20..=0x7e)) {
        Err("the disk's password can have only plain letters a to z, digits and signs: \
             it is typed before the computer has started, where others may come out differently"
            .into())
    } else if p.len() < DISK_LEAST {
        Err(format!(
            "the disk's password needs {DISK_LEAST} characters or more: whoever has the disk can try as many as they like"
        ))
    } else {
        Ok(())
    }
}

impl Plan {
    /// Its lines, as [`Plan::parse`] reads them.
    pub fn lines(&self) -> Vec<String> {
        let yes = |b: bool| if b { "yes" } else { "no" };
        let keys = format!("{} {}", self.keyboard.layout, self.keyboard.variant);
        vec![
            format!("disk={}", self.disk),
            format!("sequence={}", self.sequence),
            format!("bytes={}", self.bytes),
            format!("encrypt={}", yes(self.encrypt)),
            format!("recovery={}", yes(self.recovery)),
            format!("user={}", self.user),
            format!("name={}", self.full_name),
            format!("shell={}", self.shell),
            format!("computer={}", self.computer),
            format!("zone={}", self.zone),
            format!("keyboard={}", keys.trim_end()),
            format!("networks={}", yes(self.networks)),
            format!("windows-menu={}", yes(self.windows_menu)),
            format!("windows-first={}", yes(self.windows_first)),
        ]
    }

    /// The zone is only looked at for its form here: whether it is one is
    /// asked of the system that is installed.
    pub fn parse(text: &str) -> Result<Plan, String> {
        let mut had = std::collections::BTreeMap::new();
        for l in text.lines().filter(|l| !l.is_empty()) {
            let (k, v) = l.split_once('=').ok_or("the plan has a line that is not a choice")?;
            if had.insert(k, v).is_some() {
                return Err(format!("the plan says {k} twice"));
            }
        }
        let mut take = |k: &str| had.remove(k).ok_or(format!("the plan does not say {k}"));
        let number = |k: &str, v: &str| v.parse::<u64>().map_err(|_| format!("the plan's {k} is not a number"));
        let yes = |k: &str, v: &str| match v {
            "yes" => Ok(true),
            "no" => Ok(false),
            _ => Err(format!("the plan's {k} is neither yes nor no")),
        };
        let disk = take("disk")?.to_string();
        if !disk_name(&disk) {
            return Err("the plan's disk is not one a system can be installed on".into());
        }
        let keys = take("keyboard")?;
        let (layout, variant) = keys.split_once(' ').unwrap_or((keys, ""));
        let zone = take("zone")?.to_string();
        if zone.is_empty()
            || zone.len() > 64
            || !zone.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
            || zone.split('/').any(str::is_empty)
        {
            return Err("the plan's time zone is not one".into());
        }
        let shell = take("shell")?;
        let plan = Plan {
            disk,
            sequence: number("sequence", take("sequence")?)?,
            bytes: number("bytes", take("bytes")?)?,
            encrypt: yes("encrypt", take("encrypt")?)?,
            recovery: yes("recovery", take("recovery")?)?,
            user: take("user")?.to_string(),
            full_name: take("name")?.to_string(),
            shell: LOGIN_SHELLS.into_iter().find(|s| *s == shell).ok_or("the plan's shell is not one offered")?,
            computer: take("computer")?.to_string(),
            zone,
            keyboard: keyboard::offered(layout, variant).ok_or("the plan's keyboard layout is not one offered")?,
            networks: yes("networks", take("networks")?)?,
            windows_menu: yes("windows-menu", take("windows-menu")?)?,
            windows_first: yes("windows-first", take("windows-first")?)?,
        };
        if let Some(k) = had.keys().next() {
            return Err(format!("the plan has something that does not belong there ({k})"));
        }
        user_name(&plan.user)?;
        full_name(&plan.full_name)?;
        computer_name(&plan.computer)?;
        if plan.recovery && !plan.encrypt {
            return Err("a recovery key is for an encrypted disk".into());
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "disk=vdb\nsequence=9\nbytes=25769803776\nencrypt=yes\nrecovery=yes\nuser=ada\n\
name=Ada Lovelace\nshell=bash\ncomputer=engine\nzone=America/Chicago\nkeyboard=de\nnetworks=no\nwindows-menu=yes\nwindows-first=no\n";

    #[test]
    fn a_plan_is_read() {
        let p = Plan::parse(PLAN).unwrap();
        assert_eq!((p.disk.as_str(), p.sequence, p.keyboard.console), ("vdb", 9, "de-latin1"));
        assert_eq!(p.shell, "bash");
        assert!(p.encrypt && p.recovery && !p.networks && p.windows_menu && !p.windows_first);
        let p = Plan::parse(&PLAN.replace("keyboard=de", "keyboard=us dvorak")).unwrap();
        assert_eq!(p.keyboard.console, "dvorak");
        assert_eq!(Plan::parse(&p.lines().join("\n")), Ok(p));
    }

    #[test]
    fn a_plan_with_a_fault_is_refused() {
        for (from, to) in [
            ("disk=vdb", "disk=/dev/vdb"),
            ("disk=vdb", "disk=vdb1"),
            ("disk=vdb", "disk=loop0"),
            ("disk=vdb", "disk=dm-0"),
            ("sequence=9", "sequence="),
            ("encrypt=yes", "encrypt=true"),
            ("encrypt=yes", "encrypt=no"),
            ("user=ada", "user=root"),
            ("user=ada", "user=anon"),
            ("user=ada", "user=Ada"),
            ("user=ada", "user=-ada"),
            ("user=ada", "user=a:b"),
            ("user=ada", "user="),
            ("name=Ada Lovelace", "name=a:b"),
            ("shell=bash", "shell=fish"),
            ("shell=bash", "shell=/bin/bash"),
            ("computer=engine", "computer=a.b"),
            ("computer=engine", "computer=-a"),
            ("zone=America/Chicago", "zone=../../etc/passwd"),
            ("zone=America/Chicago", "zone=/etc/passwd"),
            ("keyboard=de", "keyboard=xx"),
            ("networks=no\n", ""),
            ("networks=no\n", "networks=no\npassword=secret\n"),
            ("networks=no\n", "networks=no\nnetworks=no\n"),
        ] {
            assert!(PLAN.contains(from));
            assert!(Plan::parse(&PLAN.replacen(from, to, 1)).is_err(), "{to}");
        }
    }

    #[test]
    fn whole_disks_by_name() {
        for n in ["sda", "sdaa", "vdb", "nvme0n1", "nvme10n2", "mmcblk0"] {
            assert!(disk_name(n), "{n}");
        }
        for n in ["sda1", "nvme0n1p1", "nvme0", "mmcblk0p1", "mmcblk0boot0", "sr0", "zram0", "md0", "fd0", "", "sd"] {
            assert!(!disk_name(n), "{n}");
        }
    }

    #[test]
    fn a_name_the_system_has_is_not_free() {
        let (passwd, group) = ("root:x:0:0:root:/root:/bin/sh\ndbus:x:22:22::/:/bin/false\n", "audio:x:12:ada\n");
        for n in ["dbus", "audio"] {
            assert!(free_name(n, &[passwd, group]).is_err(), "{n}");
        }
        for n in ["ada", "dbu", "audio2"] {
            assert!(free_name(n, &[passwd, group]).is_ok(), "{n}");
        }
    }

    #[test]
    fn passwords_that_can_be_used() {
        assert!(password("p\u{e9}ch\u{e9} 1".as_bytes()).is_ok());
        for p in [&b""[..], b"a\nb", b"a\0b", b"\xff", &[b'a'; 501]] {
            assert!(password(p).is_err());
        }
        assert!(disk_password(b"Zebra 7! ~").is_ok());
        for p in ["", "p\u{e9}ch\u{e9}-and-more", "gr\u{fc}n-and-more", "a\tb-and-more", "1234567"] {
            assert!(disk_password(p.as_bytes()).is_err(), "{p}");
        }
    }
}
