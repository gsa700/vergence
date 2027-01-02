//! Whether this computer has Wi-Fi and Bluetooth, and their services in the new
//! system turned off where it has not. One added later: vergence-setup, which
//! looks for the same, turns its service on.

use std::path::Path;

pub const WIFI: &str = "wpa_supplicant";
pub const BLUETOOTH: &str = "bluetoothd";

/// A network interface that is a Wi-Fi card's. `sys`: the kernel's /sys.
pub fn wifi(sys: &Path) -> bool {
    std::fs::read_dir(sys.join("class/net"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|d| d.path().join("wireless").exists() || d.path().join("phy80211").exists())
}

/// A Bluetooth radio, switched off or on.
pub fn bluetooth(sys: &Path) -> bool {
    std::fs::read_dir(sys.join("class/rfkill"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|d| std::fs::read_to_string(d.path().join("type")).is_ok_and(|t| t.trim() == "bluetooth"))
}

/// The service no longer starts with the system in `root`; it stays installed.
pub fn off(root: &Path, service: &str) -> std::io::Result<()> {
    match std::fs::remove_file(root.join("etc/runit/runsvdir/default").join(service)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radios_found_and_services_turned_off() {
        let d = std::env::temp_dir().join(format!("vergence-install-radio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert!(!wifi(&d) && !bluetooth(&d), "no folders at all");
        std::fs::create_dir_all(d.join("class/net/enp1s0")).unwrap();
        std::fs::create_dir_all(d.join("class/rfkill/rfkill0")).unwrap();
        std::fs::write(d.join("class/rfkill/rfkill0/type"), "wlan\n").unwrap();
        assert!(!wifi(&d) && !bluetooth(&d), "a cable, and a radio of another kind");
        std::fs::create_dir_all(d.join("class/net/wlp2s0/phy80211")).unwrap();
        std::fs::create_dir_all(d.join("class/rfkill/rfkill1")).unwrap();
        std::fs::write(d.join("class/rfkill/rfkill1/type"), "bluetooth\n").unwrap();
        assert!(wifi(&d) && bluetooth(&d));

        let on = d.join("etc/runit/runsvdir/default");
        std::fs::create_dir_all(&on).unwrap();
        for s in [WIFI, BLUETOOTH, "dbus"] {
            // As in the image: to a folder that is not there from outside it.
            std::os::unix::fs::symlink(format!("/etc/sv/{s}-not-here"), on.join(s)).unwrap();
        }
        off(&d, WIFI).unwrap();
        off(&d, BLUETOOTH).unwrap();
        off(&d, BLUETOOTH).unwrap();
        let left: Vec<_> = std::fs::read_dir(&on).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["dbus"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
