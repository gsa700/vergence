//! What wakes a laptop whose lid is shut, and taking that from it until the lid opens.
//!
//! A machine put to sleep by its lid is told of no second close, so the server puts one that
//! is awake with the lid shut back to sleep (vergence-server's energy.rs). That alone only
//! shortens each waking: a device that woke it once wakes it again (a wireless mouse's USB
//! receiver did, four seconds into every sleep, its mouse switched off), and the machine goes
//! round, asleep for seconds and awake for twenty, until the battery is empty. So vdm, the part
//! that runs as root, notes each USB device's count of wakings before every sleep
//! ([`counts`], at `vdm before-sleep`); asked to sleep for the shut lid it finds whose count
//! has [`risen`] and turns their waking off ([`mute`]); told the lid is open it turns them on
//! again ([`restore`]).
//!
//! Only what offended: a device that has woken nothing keeps its waking. Only USB devices, so
//! the lid's switch and the power button always wake the machine. Linux's
//! `/sys/bus/usb/devices/*/power/{wakeup,wakeup_active_count}`; where that is not there
//! (FreeBSD) every list is empty and nothing is done.
//!
//! A device unplugged and put back is a new device to the kernel, its waking as the system sets
//! it: [`restore`] writes only to the device it muted, still muted.

use std::collections::BTreeMap;
use std::path::Path;

/// Where the kernel lists USB devices.
pub const USB: &str = "/sys/bus/usb/devices";

/// A device as the kernel names it ("1-3"), with who made it and what it is ("046d:c548") and
/// how many times it has signaled a waking.
pub type Counts = BTreeMap<String, (String, u64)>;

/// A device whose waking was turned off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Muted {
    pub name: String,
    pub id: String,
}

fn read(dir: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(name)).ok().map(|s| s.trim().chars().take(64).collect())
}

fn id(dir: &Path) -> Option<String> {
    Some(format!("{}:{}", read(dir, "idVendor")?, read(dir, "idProduct")?))
}

/// Every USB device under `root` that may wake the machine, with its count of wakings.
pub fn counts(root: &Path) -> Counts {
    let mut all = Counts::new();
    for d in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let dir = d.path();
        if read(&dir, "power/wakeup").as_deref() != Some("enabled") {
            continue;
        }
        let (Some(id), Some(n)) = (id(&dir), read(&dir, "power/wakeup_active_count").and_then(|n| n.parse().ok()))
        else {
            continue;
        };
        all.insert(d.file_name().to_string_lossy().into_owned(), (id, n));
    }
    all
}

/// The devices that have signaled a waking since `before`: the same device (its name and its
/// id), counted further. One plugged in since is not among them: it woke nothing from a sleep
/// it was not there for.
pub fn risen(before: &Counts, now: &Counts) -> Vec<Muted> {
    now.iter()
        .filter(|(name, (id, n))| before.get(*name).is_some_and(|(was, m)| was == id && n > m))
        .map(|(name, (id, _))| Muted { name: name.clone(), id: id.clone() })
        .collect()
}

/// Turn a device's waking off.
pub fn mute(root: &Path, m: &Muted) -> std::io::Result<()> {
    std::fs::write(root.join(&m.name).join("power/wakeup"), "disabled\n")
}

/// Turn a muted device's waking on again. False (and nothing written) when the device is gone,
/// is another device now, or is no longer muted (someone set it since).
pub fn restore(root: &Path, m: &Muted) -> std::io::Result<bool> {
    let dir = root.join(&m.name);
    if id(&dir).as_deref() != Some(m.id.as_str()) || read(&dir, "power/wakeup").as_deref() != Some("disabled") {
        return Ok(false);
    }
    std::fs::write(dir.join("power/wakeup"), "enabled\n").map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn fake(files: &[(&str, &str)]) -> std::path::PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "vergence-wakers-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        for (path, text) in files {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("{text}\n")).unwrap();
        }
        root
    }

    /// A receiver that may wake the machine, a camera that says nothing of waking, Bluetooth
    /// with its waking off, and an interface (no ids of its own).
    fn machine(receiver_count: &str) -> std::path::PathBuf {
        fake(&[
            ("1-3/idVendor", "046d"),
            ("1-3/idProduct", "c548"),
            ("1-3/power/wakeup", "enabled"),
            ("1-3/power/wakeup_active_count", receiver_count),
            ("1-7/idVendor", "322e"),
            ("1-7/idProduct", "202c"),
            ("1-7/power/wakeup", ""),
            ("1-14/idVendor", "8087"),
            ("1-14/idProduct", "0032"),
            ("1-14/power/wakeup", "disabled"),
            ("1-14/power/wakeup_active_count", ""),
            ("1-3:1.0/power/wakeup", "enabled"),
        ])
    }

    #[test]
    fn only_devices_that_may_wake_are_counted() {
        let c = counts(&machine("8"));
        assert_eq!(c.len(), 1);
        assert_eq!(c["1-3"], ("046d:c548".to_string(), 8));
        assert!(counts(&std::env::temp_dir().join("vergence-wakers-nothing-here")).is_empty());
    }

    #[test]
    fn the_one_that_woke_the_machine_is_found() {
        let before = counts(&machine("8"));
        assert_eq!(risen(&before, &counts(&machine("8"))), vec![]);
        let woke = risen(&before, &counts(&machine("10")));
        assert_eq!(woke, vec![Muted { name: "1-3".into(), id: "046d:c548".into() }]);
        // Nothing was noted before the sleep (vdm started since): nobody is blamed.
        assert_eq!(risen(&Counts::new(), &counts(&machine("10"))), vec![]);
        // Another device in the same port since: not the one that was counted.
        let mut other = counts(&machine("10"));
        other.get_mut("1-3").unwrap().0 = "045e:07fd".into();
        assert_eq!(risen(&before, &other), vec![]);
    }

    #[test]
    fn muted_and_given_back() {
        let root = machine("10");
        let m = Muted { name: "1-3".into(), id: "046d:c548".into() };
        mute(&root, &m).unwrap();
        assert!(counts(&root).is_empty(), "a muted device is not one that may wake the machine");
        assert!(restore(&root, &m).unwrap());
        assert_eq!(counts(&root).len(), 1);
        // Not muted any more: left as it is.
        assert!(!restore(&root, &m).unwrap());
        // Gone, or another device in its port: nothing is written.
        mute(&root, &m).unwrap();
        assert!(!restore(&root, &Muted { name: "1-3".into(), id: "045e:07fd".into() }).unwrap());
        assert!(!restore(&root, &Muted { name: "1-9".into(), id: "046d:c548".into() }).unwrap());
        assert_eq!(read(&root.join("1-3"), "power/wakeup").as_deref(), Some("disabled"));
    }
}
