//! Vergence's power: the batteries and mains power, and whether each GPU is awake.
//!
//! Used by the settings app's Battery page, the server (the battery's history, battery.rs),
//! the dock's battery tile (vergence-shell's tiles.rs) and System Monitor. No dependencies;
//! [`history`] keeps the battery's longer history for the charts.
//!
//! Where the systems differ, and how:
//! - Linux: `/sys/class/power_supply/*` (type Battery, Mains), energy in µWh or charge in µAh
//!   with the voltage in µV, power in µW or current in µA; the GPUs are the display-class PCI
//!   devices in `/sys/bus/pci/devices`, awake or asleep by their runtime power state. A battery
//!   with scope Device (a wireless mouse's, a headset's) powers only that device and is left out.
//! - FreeBSD: ACPI's sysctls `hw.acpi.battery.{life,time,state,rate}` and `hw.acpi.acline`; no
//!   per-GPU sleep (the GPU list is empty there).
//! - The lid ([`lid_closed`]): Linux's `/proc/acpi/button/lid/*/state`; FreeBSD does not say
//!   (None there, as on a machine with no lid).
//!
//! Start reading: [`Power`] and [`Battery`], then the `sys` module for your system, then
//! [`history`].
//!
//! Rule: the platform code stays behind this crate's types; callers never read /sys or sysctls
//! themselves.

pub mod history;

/// What a battery is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    Charging,
    Discharging,
    Full,
    /// Plugged in, neither charging nor running down (held at a limit).
    NotCharging,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Battery {
    pub name: String,
    pub state: State,
    /// 0 to 100.
    pub percent: Option<u8>,
    /// Watts going in (charging) or out (discharging).
    pub watts: Option<f64>,
    /// Watt-hours held now, when full, and when new.
    pub energy_wh: Option<f64>,
    pub full_wh: Option<f64>,
    pub design_wh: Option<f64>,
    /// Charge in milliamp-hours, where the battery speaks in charge.
    pub full_mah: Option<f64>,
    pub design_mah: Option<f64>,
    pub volts: Option<f64>,
    pub cycles: Option<u32>,
    pub model: String,
    pub technology: String,
    /// Minutes until empty (discharging) or full (charging), as the system
    /// reports or as worked out from the energy and the power.
    pub minutes: Option<u32>,
}

impl Battery {
    /// How much it holds now against when new, 0 to 100.
    pub fn health(&self) -> Option<u8> {
        // The battery's own units first (charge-based ones' watt-hours depend on the voltage now).
        let (now, new) = match (self.full_mah, self.design_mah, self.full_wh, self.design_wh) {
            (Some(f), Some(d), _, _) => (f, d),
            (_, _, Some(f), Some(d)) => (f, d),
            _ => return None,
        };
        (new > 0.0).then(|| (now / new * 100.0).round().clamp(0.0, 200.0) as u8)
    }
}

/// The machine's power: on mains or not, and its batteries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Power {
    pub on_mains: Option<bool>,
    pub batteries: Vec<Battery>,
}

impl Power {
    /// Running on the battery now: the mains say so, or (where nothing
    /// reports the mains) a battery is running down.
    pub fn on_battery(&self) -> bool {
        match self.on_mains {
            Some(m) => !m,
            None => self.batteries.iter().any(|b| b.state == State::Discharging),
        }
    }
}

/// A GPU and whether it is awake.
#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    /// Its PCI slot ("0000:01:00.0").
    pub slot: String,
    /// "Intel", "NVIDIA", "AMD", or the vendor's number.
    pub vendor: String,
    /// The kernel driver bound to it ("i915", "nouveau").
    pub driver: String,
    /// Awake (true), asleep (false), or the system does not say.
    pub awake: Option<bool>,
    /// Vendor and device numbers, "8086:3e92".
    pub pci_id: String,
}

/// A field of a PCI device's FreeBSD `%pnpinfo` ("vendor=0x8086 device=0x3e92 class=0x030000").
pub fn pnp_field(pnp: &str, key: &str) -> Option<u32> {
    let v = pnp.split_whitespace().find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))?;
    u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()
}

/// FreeBSD's `%location` ("slot=2 function=0 dbsf=pci0:0:2:0") as Linux names a slot,
/// "0000:00:02.0", so both systems' slots read alike.
pub fn dbsf_slot(location: &str) -> Option<String> {
    let d = location.split_whitespace().find_map(|kv| kv.strip_prefix("dbsf=pci"))?;
    let n: Vec<u32> = d.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [dom, bus, dev, func] = n[..] else { return None };
    Some(format!("{dom:04x}:{bus:02x}:{dev:02x}.{func:x}"))
}

/// The DRM driver FreeBSD's `hw.dri.N` names for a slot, from (busid, name) pairs such as
/// ("pci:0000:00:02.0", "i915 0x6d"): "i915". Empty when no DRM driver holds the card.
pub fn dri_driver(slot: &str, dri: &[(String, String)]) -> String {
    let want = format!("pci:{slot}");
    dri.iter()
        .find(|(bus, _)| bus.trim() == want)
        .and_then(|(_, name)| name.split_whitespace().next())
        .unwrap_or_default()
        .to_string()
}

pub fn vendor_name(id: u32) -> String {
    match id {
        0x8086 => "Intel".into(),
        0x10de => "NVIDIA".into(),
        0x1002 => "AMD".into(),
        _ => format!("{id:04x}"),
    }
}

/// Minutes to empty or to full from watt-hours and watts (Linux; FreeBSD reports them).
#[cfg(target_os = "linux")]
fn minutes_from(state: State, energy: Option<f64>, full: Option<f64>, watts: Option<f64>) -> Option<u32> {
    let w = watts.filter(|w| *w > 0.1)?;
    let wh = match state {
        State::Discharging => energy?,
        State::Charging => (full? - energy?).max(0.0),
        _ => return None,
    };
    Some((wh / w * 60.0).round() as u32)
}

#[cfg(target_os = "linux")]
mod sys {
    use super::*;
    use std::path::Path;

    fn read(dir: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(dir.join(name))
            .ok()
            .map(|s| s.trim().chars().filter(|c| !c.is_control()).take(64).collect())
    }

    fn num(dir: &Path, name: &str) -> Option<f64> {
        read(dir, name)?.parse::<f64>().ok()
    }

    /// Read the power supplies under `root` (`/sys/class/power_supply`).
    pub fn power_in(root: &Path) -> Power {
        let mut p = Power::default();
        let Ok(entries) = std::fs::read_dir(root) else { return p };
        let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for d in dirs {
            match read(&d, "type").as_deref() {
                Some("Mains") => {
                    let online = read(&d, "online").as_deref() == Some("1");
                    p.on_mains = Some(p.on_mains.unwrap_or(false) || online);
                }
                // A mouse's or headset's battery (scope Device) sits in the same folder but powers
                // only its device: counted as the machine's, it would raise low-battery warnings and
                // read as "on battery" on a desktop with none of its own.
                Some("Battery")
                    if read(&d, "present").as_deref() != Some("0")
                        && read(&d, "scope").as_deref() != Some("Device") =>
                {
                    let state = match read(&d, "status").as_deref() {
                        Some("Charging") => State::Charging,
                        Some("Discharging") => State::Discharging,
                        Some("Full") => State::Full,
                        Some("Not charging") => State::NotCharging,
                        _ => State::Unknown,
                    };
                    let volts = num(&d, "voltage_now").map(|v| v / 1e6);
                    // Energy in µWh, or charge in µAh times the voltage.
                    let wh =
                        |e: &str, c: &str| num(&d, e).map(|v| v / 1e6).or_else(|| Some(num(&d, c)? / 1e6 * volts?));
                    let watts = num(&d, "power_now")
                        .map(|v| v / 1e6)
                        .or_else(|| Some(num(&d, "current_now")? / 1e6 * volts?))
                        .map(f64::abs);
                    let energy = wh("energy_now", "charge_now");
                    let full = wh("energy_full", "charge_full");
                    let mut b = Battery {
                        name: d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                        state,
                        percent: num(&d, "capacity").map(|v| v.clamp(0.0, 100.0) as u8),
                        watts,
                        energy_wh: energy,
                        full_wh: full,
                        design_wh: wh("energy_full_design", "charge_full_design"),
                        full_mah: num(&d, "charge_full").map(|v| v / 1e3),
                        design_mah: num(&d, "charge_full_design").map(|v| v / 1e3),
                        volts,
                        cycles: num(&d, "cycle_count").map(|v| v as u32).filter(|c| *c > 0),
                        model: [read(&d, "manufacturer"), read(&d, "model_name")]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .trim()
                            .to_string(),
                        technology: read(&d, "technology").unwrap_or_default(),
                        minutes: None,
                    };
                    b.minutes = minutes_from(b.state, b.energy_wh, b.full_wh, b.watts);
                    p.batteries.push(b);
                }
                _ => {}
            }
        }
        p
    }

    pub fn power() -> Power {
        power_in(Path::new("/sys/class/power_supply"))
    }

    /// The lid under `root` (`/proc/acpi/button/lid`): each lid's `state` file is one line,
    /// "state:      open" or "state:      closed". Closed when any lid says so; None with no
    /// lid, or none that can be read.
    pub fn lid_in(root: &Path) -> Option<bool> {
        let mut closed = None;
        for d in std::fs::read_dir(root).ok()?.flatten() {
            match read(&d.path(), "state")?.rsplit(' ').next() {
                Some("closed") => closed = Some(true),
                Some("open") => closed = closed.or(Some(false)),
                _ => {}
            }
        }
        closed
    }

    pub fn lid_closed() -> Option<bool> {
        lid_in(Path::new("/proc/acpi/button/lid"))
    }

    /// The display-class PCI devices under `root` (`/sys/bus/pci/devices`).
    pub fn gpus_in(root: &Path) -> Vec<Gpu> {
        let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
        let mut out = Vec::new();
        let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for d in dirs {
            let class =
                read(&d, "class").and_then(|c| u32::from_str_radix(c.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
            if class >> 16 != 0x03 {
                continue;
            }
            let vendor =
                read(&d, "vendor").and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
            let driver = std::fs::read_link(d.join("driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default();
            let awake = match read(&d, "power/runtime_status").as_deref() {
                Some("active") | Some("resuming") => Some(true),
                Some("suspended") | Some("suspending") => Some(false),
                _ => None,
            };
            let device =
                read(&d, "device").and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
            out.push(Gpu {
                slot: d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                vendor: vendor_name(vendor),
                driver,
                awake,
                pci_id: format!("{vendor:04x}:{device:04x}"),
            });
        }
        out
    }

    pub fn gpus() -> Vec<Gpu> {
        gpus_in(Path::new("/sys/bus/pci/devices"))
    }
}

#[cfg(target_os = "freebsd")]
mod sys {
    use super::*;

    unsafe extern "C" {
        fn sysctlbyname(
            name: *const std::ffi::c_char,
            old: *mut u8,
            oldlen: *mut usize,
            new: *const u8,
            newlen: usize,
        ) -> i32;
    }

    fn int(name: &std::ffi::CStr) -> Option<i32> {
        let mut v: i32 = 0;
        let mut len = std::mem::size_of::<i32>();
        // SAFETY: a NUL-terminated name and an int-sized buffer.
        let r = unsafe { sysctlbyname(name.as_ptr(), &mut v as *mut i32 as *mut u8, &mut len, std::ptr::null(), 0) };
        (r == 0).then_some(v)
    }

    pub fn power() -> Power {
        let on_mains = int(c"hw.acpi.acline").map(|v| v == 1);
        let mut p = Power { on_mains, batteries: Vec::new() };
        // No battery: the sysctl is missing, or reports -1.
        let Some(life) = int(c"hw.acpi.battery.life").filter(|l| *l >= 0) else { return p };
        let st = int(c"hw.acpi.battery.state").unwrap_or(0);
        // ACPI_BATT_STAT_DISCHARG 1, ACPI_BATT_STAT_CHARGING 2.
        let state = if st & 1 != 0 {
            State::Discharging
        } else if st & 2 != 0 {
            State::Charging
        } else if life >= 100 {
            State::Full
        } else if on_mains == Some(true) {
            State::NotCharging
        } else {
            State::Unknown
        };
        p.batteries.push(Battery {
            name: "battery".into(),
            state,
            percent: Some(life.clamp(0, 100) as u8),
            // hw.acpi.battery.rate is in mW where present.
            watts: int(c"hw.acpi.battery.rate").filter(|r| *r > 0).map(|r| r as f64 / 1000.0),
            minutes: int(c"hw.acpi.battery.time").filter(|t| *t >= 0).map(|t| t as u32),
            ..Default::default()
        });
        p
    }

    /// A sysctl's text (`%pnpinfo`, `hw.dri.0.name`), None when there is no such sysctl.
    fn text(name: &str) -> Option<String> {
        let c = std::ffi::CString::new(name).ok()?;
        let mut len = 0usize;
        // SAFETY: a NUL-terminated name; the first call asks only for the length.
        if unsafe { sysctlbyname(c.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null(), 0) } != 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        // SAFETY: a buffer of the length the first call gave.
        if unsafe { sysctlbyname(c.as_ptr(), buf.as_mut_ptr(), &mut len, std::ptr::null(), 0) } != 0 {
            return None;
        }
        buf.truncate(len);
        Some(String::from_utf8_lossy(&buf).trim_end_matches('\0').to_string())
    }

    /// ACPI tells devd when the lid moves but keeps no state to read.
    pub fn lid_closed() -> Option<bool> {
        None
    }

    /// Each display device the kernel's vgapci driver holds (any user may read these sysctls),
    /// with the DRM driver hw.dri names for its slot. Whether it sleeps: FreeBSD does not say.
    pub fn gpus() -> Vec<Gpu> {
        let dri: Vec<(String, String)> = (0..8)
            .filter_map(|i| Some((text(&format!("hw.dri.{i}.busid"))?, text(&format!("hw.dri.{i}.name"))?)))
            .collect();
        (0..16)
            .filter_map(|i| {
                let pnp = text(&format!("dev.vgapci.{i}.%pnpinfo"))?;
                let slot = dbsf_slot(&text(&format!("dev.vgapci.{i}.%location"))?)?;
                let vendor = pnp_field(&pnp, "vendor").unwrap_or(0);
                let device = pnp_field(&pnp, "device").unwrap_or(0);
                Some(Gpu {
                    vendor: vendor_name(vendor),
                    driver: dri_driver(&slot, &dri),
                    awake: None,
                    pci_id: format!("{vendor:04x}:{device:04x}"),
                    slot,
                })
            })
            .collect()
    }
}

/// The machine's power now.
pub fn power() -> Power {
    sys::power()
}

/// Its GPUs and whether each is awake (Linux says; FreeBSD lists them without).
pub fn gpus() -> Vec<Gpu> {
    sys::gpus()
}

/// Whether the laptop's lid is closed now. None where there is no lid, or the system does not
/// say (FreeBSD): a caller takes None as "not known", never as open or closed.
pub fn lid_closed() -> Option<bool> {
    sys::lid_closed()
}

/// "3 h 20 min", "45 min".
pub fn duration_text(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod pci_tests {
    use super::*;

    /// An Intel UHD 630 as FreeBSD's sysctls give it.
    #[test]
    fn freebsd_gpu_readings() {
        let pnp = "vendor=0x8086 device=0x3e92 subvendor=0x17aa subdevice=0x3136 class=0x030000";
        assert_eq!(pnp_field(pnp, "vendor"), Some(0x8086));
        assert_eq!(pnp_field(pnp, "device"), Some(0x3e92));
        assert_eq!(pnp_field(pnp, "subvendor"), Some(0x17aa));
        assert_eq!(pnp_field(pnp, "nothing"), None);
        let slot = dbsf_slot("slot=2 function=0 dbsf=pci0:0:2:0 handle=\\_SB_.PCI0.GFX0").unwrap();
        assert_eq!(slot, "0000:00:02.0");
        assert_eq!(dbsf_slot("dbsf=pci0:1:0:0").as_deref(), Some("0000:01:00.0"));
        assert_eq!(dbsf_slot("slot=2"), None);
        let dri = vec![("pci:0000:00:02.0".to_string(), "i915 0x6d".to_string())];
        assert_eq!(dri_driver(&slot, &dri), "i915");
        assert_eq!(dri_driver("0000:01:00.0", &dri), "");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn fake_sys(files: &[(&str, &str)]) -> std::path::PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "vergence-power-test-{}-{}",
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

    #[test]
    fn the_lid_open_closed_or_not_there() {
        assert_eq!(sys::lid_in(&fake_sys(&[("LID0/state", "state:      open")])), Some(false));
        assert_eq!(sys::lid_in(&fake_sys(&[("LID0/state", "state:      closed")])), Some(true));
        // Two lids (a dock's): closed when either is.
        let two = fake_sys(&[("LID0/state", "state:      open"), ("LID1/state", "state:      closed")]);
        assert_eq!(sys::lid_in(&two), Some(true));
        // A desktop has no such directory; a line that says neither is not an answer.
        assert_eq!(sys::lid_in(&fake_sys(&[]).join("nothing-here")), None);
        assert_eq!(sys::lid_in(&fake_sys(&[("LID0/state", "state:      ajar")])), None);
    }

    #[test]
    fn a_battery_that_speaks_in_charge() {
        // An ASUS A32-K55, discharging at 1.2 A.
        let root = fake_sys(&[
            ("ACAD/type", "Mains"),
            ("ACAD/online", "0"),
            ("BAT1/type", "Battery"),
            ("BAT1/status", "Discharging"),
            ("BAT1/capacity", "80"),
            ("BAT1/charge_now", "2192800"),
            ("BAT1/charge_full", "2741000"),
            ("BAT1/charge_full_design", "4400000"),
            ("BAT1/current_now", "1200000"),
            ("BAT1/voltage_now", "12000000"),
            ("BAT1/manufacturer", "ASUS"),
            ("BAT1/model_name", "A32-K55"),
            ("BAT1/technology", "Li-ion"),
        ]);
        let p = sys::power_in(&root);
        assert_eq!(p.on_mains, Some(false));
        let b = &p.batteries[0];
        assert_eq!((b.state, b.percent), (State::Discharging, Some(80)));
        assert!((b.watts.unwrap() - 14.4).abs() < 1e-6, "{:?}", b.watts);
        assert!((b.energy_wh.unwrap() - 26.3136).abs() < 1e-3);
        assert_eq!(b.minutes, Some(110), "26.3 Wh at 14.4 W");
        assert_eq!(b.health(), Some(62), "2741 of 4400 mAh");
        assert_eq!(b.model, "ASUS A32-K55");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_battery_that_speaks_in_energy_charging() {
        let root = fake_sys(&[
            ("AC/type", "Mains"),
            ("AC/online", "1"),
            ("BAT0/type", "Battery"),
            ("BAT0/status", "Charging"),
            ("BAT0/capacity", "50"),
            ("BAT0/energy_now", "25000000"),
            ("BAT0/energy_full", "50000000"),
            ("BAT0/energy_full_design", "57000000"),
            ("BAT0/power_now", "20000000"),
            ("BAT0/cycle_count", "312"),
            ("hidpp_battery_0/type", "Battery"),
            ("hidpp_battery_0/present", "0"),
        ]);
        let p = sys::power_in(&root);
        assert_eq!(p.on_mains, Some(true));
        assert_eq!(p.batteries.len(), 1, "a battery that is not there is left out");
        let b = &p.batteries[0];
        assert_eq!(b.minutes, Some(75), "25 Wh to go at 20 W");
        assert_eq!(b.health(), Some(88));
        assert_eq!(b.cycles, Some(312));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_device_battery_is_not_the_machines() {
        // A desktop with no battery or mains entry of its own, and a wireless mouse.
        let root = fake_sys(&[
            ("hidpp_battery_0/type", "Battery"),
            ("hidpp_battery_0/scope", "Device"),
            ("hidpp_battery_0/status", "Discharging"),
            ("hidpp_battery_0/capacity", "5"),
        ]);
        let p = sys::power_in(&root);
        assert!(p.batteries.is_empty(), "a mouse's battery is not the machine's");
        assert!(!p.on_battery(), "a mouse running down does not put the machine on battery");
        std::fs::remove_dir_all(&root).ok();

        // A laptop beside it keeps its own battery; a System-scope battery counts.
        let root = fake_sys(&[
            ("BAT1/type", "Battery"),
            ("BAT1/scope", "System"),
            ("BAT1/status", "Charging"),
            ("BAT1/capacity", "4"),
            ("hidpp_battery_2/type", "Battery"),
            ("hidpp_battery_2/scope", "Device"),
            ("hidpp_battery_2/capacity", "55"),
        ]);
        let p = sys::power_in(&root);
        assert_eq!(p.batteries.len(), 1);
        assert_eq!(p.batteries[0].name, "BAT1");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn gpus_awake_and_asleep() {
        let root = fake_sys(&[
            ("0000:00:02.0/class", "0x030000"),
            ("0000:00:02.0/vendor", "0x8086"),
            ("0000:00:02.0/power/runtime_status", "active"),
            ("0000:01:00.0/class", "0x030000"),
            ("0000:01:00.0/vendor", "0x10de"),
            ("0000:01:00.0/power/runtime_status", "suspended"),
            ("0000:00:1f.3/class", "0x040300"),
            ("0000:00:1f.3/vendor", "0x8086"),
        ]);
        let g = sys::gpus_in(&root);
        assert_eq!(g.len(), 2, "the sound card is no GPU");
        assert_eq!((g[0].vendor.as_str(), g[0].awake), ("Intel", Some(true)));
        assert_eq!((g[1].vendor.as_str(), g[1].awake), ("NVIDIA", Some(false)));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn durations() {
        assert_eq!(duration_text(45), "45 min");
        assert_eq!(duration_text(120), "2 h");
        assert_eq!(duration_text(200), "3 h 20 min");
    }
}
