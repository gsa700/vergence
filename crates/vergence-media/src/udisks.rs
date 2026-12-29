// udisks2 over the system bus (Linux).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use vergence_dbus::client::{Client, bytes_str, lookup};
use vergence_dbus::{Message, Value};

const DEST: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const FS: &str = "org.freedesktop.UDisks2.Filesystem";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const LOOP: &str = "org.freedesktop.UDisks2.Loop";
/// How often it looks when nothing happens.
const LOOK: Duration = Duration::from_secs(60);
/// How long after each failed mount it is tried again; then no more, until the
/// drive is plugged in again. A mount refused because polkit was not up yet
/// works by the second or third; one of a file system this kernel cannot mount
/// never does.
const AGAIN: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(10), Duration::from_secs(60)];

/// The mounts that failed: how often each did, and when it is tried again
/// (None: not any more). Kept by time and not by what udisks tells: each try is
/// itself told of (udisks adds a job and takes it away), so trying whenever
/// something was told never ended.
#[derive(Default)]
struct Failed(HashMap<String, (usize, Option<Instant>)>);

impl Failed {
    fn may_try(&self, volume: &str, now: Instant) -> bool {
        self.0.get(volume).is_none_or(|(_, at)| at.is_some_and(|at| now >= at))
    }

    /// Whether it will be tried again.
    fn add(&mut self, volume: String, now: Instant) -> bool {
        let f = self.0.entry(volume).or_default();
        f.1 = AGAIN.get(f.0).map(|wait| now + *wait);
        f.0 += 1;
        f.1.is_some()
    }

    /// How long until the next is tried, or it is time to look anyway.
    fn wait(&self, now: Instant) -> Duration {
        self.0
            .values()
            .filter_map(|(_, at)| *at)
            .map(|at| at.saturating_duration_since(now))
            .min()
            .unwrap_or(LOOK)
            .min(LOOK)
    }
}

/// A volume by its object and the kernel's number for its drive: another drive
/// in its place, or the same plugged in again, is another volume.
fn volume(path: &str, ifaces: &Value) -> String {
    format!("{path} {}", device(ifaces).and_then(|d| sequence(&d)).unwrap_or_default())
}

/// Every object udisks has: (path, its interfaces' properties).
fn objects(c: &mut Client) -> Result<Vec<(String, Value)>, String> {
    let r = c
        .call(
            Message::method_call(DEST, ROOT, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &[]),
            super::CALL,
        )
        .map_err(|e| e.to_string())?;
    let args = r.args().map_err(|e| format!("{e:?}"))?;
    let Some(Value::Array(_, items)) = args.into_iter().next() else { return Err("udisks gave no objects".into()) };
    Ok(items
        .into_iter()
        .filter_map(|e| match e {
            Value::Entry(k, v) => match *k {
                Value::Path(p) => Some((p, *v)),
                _ => None,
            },
            _ => None,
        })
        .collect())
}

/// How long letting go of a drive may take: what was copied to it is written
/// first, which on a slow stick is minutes.
const WRITTEN: Duration = Duration::from_secs(15 * 60);

/// Options that keep udisks from asking for a password (polkit says yes or no).
fn quiet() -> Value {
    Value::Array("{sv}".into(), vec![opt("auth.no_user_interaction", Value::Bool(true))])
}

fn opt(key: &str, v: Value) -> Value {
    Value::Entry(Box::new(Value::Str(key.into())), Box::new(Value::Variant(Box::new(v))))
}

/// Mount options: as quiet, and noexec on removable drives: nothing on a
/// drive runs as a program. udisks adds its own
/// nosuid and nodev, and allows noexec for any file system by default.
fn mount_options() -> Value {
    Value::Array(
        "{sv}".into(),
        vec![opt("auth.no_user_interaction", Value::Bool(true)), opt("options", Value::Str("noexec".into()))],
    )
}

fn flag(dict: &Value, key: &str) -> bool {
    matches!(lookup(dict, key), Some(Value::Bool(true)))
}

/// A file system's mount points.
fn mount_points(ifaces: &Value) -> Vec<String> {
    match lookup(ifaces, FS).and_then(|fs| lookup(fs, "MountPoints")) {
        Some(Value::Array(_, pts)) => pts.iter().filter_map(bytes_str).collect(),
        _ => Vec::new(),
    }
}

/// Whether udisks means a file system to be mounted for the user, and it is not yet.
fn wants_mount(ifaces: &Value) -> bool {
    let Some(block) = lookup(ifaces, BLOCK) else { return false };
    lookup(ifaces, FS).is_some()
        && flag(block, "HintAuto")
        && !flag(block, "HintIgnore")
        && !flag(block, "HintSystem")
        && mount_points(ifaces).is_empty()
}

/// Whether it is on a drive an image was written to ([`super::leave_alone`]).
fn left_alone(ifaces: &Value) -> bool {
    let list = super::left_alone_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    !list.is_empty() && device(ifaces).and_then(|d| sequence(&d)).is_some_and(|s| list.lines().any(|l| l == s))
}

/// The kernel's number for the drive this device ("/dev/sdb1") is or is on.
pub fn sequence(device: &str) -> Option<String> {
    let dir = std::fs::canonicalize(Path::new("/sys/class/block").join(device.strip_prefix("/dev/")?)).ok()?;
    let read = |d: &Path| std::fs::read_to_string(d.join("diskseq")).ok();
    read(&dir).or_else(|| read(dir.parent()?)).map(|s| s.trim().to_string())
}

fn label(ifaces: &Value) -> String {
    lookup(ifaces, BLOCK)
        .and_then(|b| lookup(b, "IdLabel"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "a drive".into())
}

/// Mounts the file systems that are new since `seen` (and, the first time,
/// those already there), and returns what is there now, less those whose
/// mount failed: `failed` says when they are tried again.
fn mount_new(
    c: &mut Client,
    seen: Option<&HashSet<String>>,
    failed: &mut Failed,
    told: &dyn Fn(&str),
) -> Result<HashSet<String>, String> {
    let all = objects(c)?;
    let there: HashMap<&String, String> = all.iter().map(|(p, i)| (p, volume(p, i))).collect();
    failed.0.retain(|v, _| there.values().any(|t| t == v));
    for (path, ifaces) in &all {
        if seen.is_some_and(|s| s.contains(path)) || !wants_mount(ifaces) || left_alone(ifaces) {
            continue;
        }
        let volume = &there[path];
        if !failed.may_try(volume, Instant::now()) {
            continue;
        }
        let m = Message::method_call(DEST, path, FS, "Mount", &[mount_options()]);
        match c.call(m, super::CALL) {
            Ok(r) => {
                let at = r
                    .args()
                    .ok()
                    .and_then(|a| a.first().and_then(|v| v.as_str().map(str::to_string)))
                    .unwrap_or_default();
                told(&format!("media: {} mounted at {at}", label(ifaces)));
                failed.0.remove(volume);
            }
            Err(e) => {
                let then = if failed.add(volume.clone(), Instant::now()) { "" } else { "; it is left alone now" };
                told(&format!("media: {} could not be mounted: {e}{then}", label(ifaces)));
            }
        }
    }
    Ok(there.into_iter().filter(|(_, v)| !failed.0.contains_key(v)).map(|(p, _)| p.clone()).collect())
}

pub fn automount(told: &dyn Fn(&str)) {
    // udisks may start after us, or restart: try again now and then.
    loop {
        match watch(told) {
            Ok(()) => {}
            Err(e) => told(&format!("media: udisks2: {e}")),
        }
        std::thread::sleep(Duration::from_secs(30));
    }
}

fn watch(told: &dyn Fn(&str)) -> Result<(), String> {
    let mut c = Client::system().map_err(|e| e.to_string())?;
    c.add_match(&format!("type='signal',sender='{DEST}',interface='org.freedesktop.DBus.ObjectManager'"))
        .map_err(|e| e.to_string())?;
    // What is plugged in at the session's start is mounted too.
    let mut failed = Failed::default();
    let mut seen = mount_new(&mut c, None, &mut failed, told)?;
    told(&format!("media: watching udisks2 ({} objects)", seen.len()));
    loop {
        // Quiet: a mount that failed is tried again when it is time.
        let Some(sig) = c.next_signal(failed.wait(Instant::now())).map_err(|e| e.to_string())? else {
            seen = mount_new(&mut c, Some(&seen), &mut failed, told)?;
            continue;
        };
        if sig.member.as_deref() == Some("InterfacesAdded") || sig.member.as_deref() == Some("InterfacesRemoved") {
            // A drive's partitions and file systems come one after another.
            std::thread::sleep(Duration::from_millis(400));
            while c.next_signal(Duration::from_millis(100)).map_err(|e| e.to_string())?.is_some() {}
            seen = mount_new(&mut c, Some(&seen), &mut failed, told)?;
        }
    }
}

pub fn eject(path: &Path) -> Result<bool, String> {
    let_go(path, true)
}

/// Unmounts it, and with `power` powers the drive off.
pub fn let_go(path: &Path, power: bool) -> Result<bool, String> {
    let mut c = Client::system().map_err(|e| e.to_string())?;
    let all = objects(&mut c)?;
    let want = path.to_string_lossy();
    let Some((obj, ifaces)) = all.iter().find(|(_, i)| mount_points(i).iter().any(|m| *m == want)) else {
        return Ok(false);
    };
    c.call(Message::method_call(DEST, obj, FS, "Unmount", &[quiet()]), WRITTEN).map_err(|e| plain(&e.to_string()))?;
    // Then the drive itself is powered off, if it can be (best effort: the
    // file system is let go of already, so it is safe to pull out).
    // A disk image's loop device is taken away (files milestone 3, step 7).
    if lookup(ifaces, LOOP).is_some() {
        let _ = c.call(Message::method_call(DEST, obj, LOOP, "Delete", &[quiet()]), super::CALL);
        return Ok(true);
    }
    if power {
        drive_off(&mut c, &all, ifaces);
    }
    Ok(true)
}

/// Powers off the drive a volume is on, if it can be; best effort.
fn drive_off(c: &mut Client, all: &[(String, Value)], ifaces: &Value) {
    if let Some(Value::Path(drive)) = lookup(ifaces, BLOCK).and_then(|b| lookup(b, "Drive"))
        && let Some((_, d)) = all.iter().find(|(p, _)| p == drive)
        && lookup(d, DRIVE).is_some_and(|d| flag(d, "CanPowerOff"))
    {
        let _ = c.call(Message::method_call(DEST, drive, DRIVE, "PowerOff", &[quiet()]), WRITTEN);
    }
}

/// The volume on this device, if the drive is still the one of that number.
fn same<'a>(all: &'a [(String, Value)], dev: &str, seq: Option<&str>) -> Option<&'a (String, Value)> {
    let there = all.iter().find(|(_, i)| device(i).as_deref() == Some(dev))?;
    (sequence(dev).as_deref() == seq).then_some(there)
}

/// Mounts a volume let go of with the drive left on: where. It may be mounted
/// already, by somebody else.
pub fn mount_again(dev: &str, seq: Option<&str>) -> Result<std::path::PathBuf, String> {
    let mut c = Client::system().map_err(|e| e.to_string())?;
    let all = objects(&mut c)?;
    let (obj, ifaces) = same(&all, dev, seq).ok_or("it is not plugged in any more.")?;
    if let Some(at) = mount_points(ifaces).into_iter().next() {
        return Ok(at.into());
    }
    let r = c
        .call(Message::method_call(DEST, obj, FS, "Mount", &[mount_options()]), super::CALL)
        .map_err(|e| plain(&e.to_string()))?;
    let at = r.args().ok().and_then(|a| a.first().and_then(|v| v.as_str().map(str::to_string)));
    at.map(Into::into).ok_or_else(|| "udisks did not say where it is mounted.".into())
}

/// Powers off the drive of a volume let go of; udisks refuses one in use.
pub fn power_off(dev: &str, seq: Option<&str>) {
    let Ok(mut c) = Client::system() else { return };
    let Ok(all) = objects(&mut c) else { return };
    if let Some((_, ifaces)) = same(&all, dev, seq) {
        drive_off(&mut c, &all, ifaces);
    }
}

/// Unmounts what is mounted of these devices ("/dev/sdb1"), the drive left on:
/// those that were. If one cannot be, the others are mounted again.
pub fn unmount(devices: &[String]) -> Result<Vec<String>, String> {
    let mut c = Client::system().map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    for (obj, ifaces) in &objects(&mut c)? {
        let Some(device) = device(ifaces).filter(|d| devices.contains(d)) else { continue };
        // One for each place it is mounted at.
        for _ in mount_points(ifaces) {
            if let Err(e) = c.call(Message::method_call(DEST, obj, FS, "Unmount", &[quiet()]), WRITTEN) {
                mount(&done);
                return Err(plain(&e.to_string()));
            }
            if !done.contains(&device) {
                done.push(device.clone());
            }
        }
    }
    Ok(done)
}

/// Mounts these devices as a drive plugged in is; one that cannot be is left.
pub fn mount(devices: &[String]) {
    let Ok(mut c) = Client::system() else { return };
    let Ok(all) = objects(&mut c) else { return };
    for (obj, _) in all.iter().filter(|(_, i)| device(i).is_some_and(|d| devices.contains(&d))) {
        let _ = c.call(Message::method_call(DEST, obj, FS, "Mount", &[mount_options()]), super::CALL);
    }
}

/// Lets go of a whole drive ("sdb"): everything of it unmounted, then powered
/// off where it can be, mounted or not to begin with.
pub fn eject_drive(disk: &str) -> Result<(), String> {
    let mut c = Client::system().map_err(|e| e.to_string())?;
    let all = objects(&mut c)?;
    let devices: Vec<String> = all.iter().filter_map(|(_, i)| device(i)).filter(|d| is_of(d, disk)).collect();
    unmount(&devices)?;
    let whole = format!("/dev/{disk}");
    let drive = all.iter().find(|(_, i)| device(i).as_ref() == Some(&whole)).and_then(|(_, i)| {
        match lookup(i, BLOCK).and_then(|b| lookup(b, "Drive")) {
            Some(Value::Path(p)) => Some(p),
            _ => None,
        }
    });
    if let Some(drive) = drive
        && let Some((_, d)) = all.iter().find(|(p, _)| p == drive)
        && lookup(d, DRIVE).is_some_and(|d| flag(d, "CanPowerOff"))
    {
        c.call(Message::method_call(DEST, drive, DRIVE, "PowerOff", &[quiet()]), WRITTEN)
            .map_err(|e| plain(&e.to_string()))?;
    }
    Ok(())
}

/// Mounts the volume just made on a drive, of this type ("vfat") and name. The
/// automounter does not: to it this is the volume that was there before, let
/// go of on purpose. udisks may still tell of that one, and would mount the
/// new one under its name, so the new one is waited for, up to ten seconds.
pub fn mount_made(disk: &str, kind: &str, name: &str) -> bool {
    let Ok(mut c) = Client::system() else { return false };
    for _ in 0..40 {
        for (obj, ifaces) in &objects(&mut c).unwrap_or_default() {
            if !is_made(ifaces, disk, kind, name) {
                continue;
            }
            if !mount_points(ifaces).is_empty()
                || c.call(Message::method_call(DEST, obj, FS, "Mount", &[mount_options()]), super::CALL).is_ok()
            {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

fn is_made(ifaces: &Value, disk: &str, kind: &str, name: &str) -> bool {
    let is = |key: &str, want: &str| {
        lookup(ifaces, BLOCK).and_then(|b| lookup(b, key)).and_then(|v| v.as_str()).unwrap_or_default() == want
    };
    lookup(ifaces, FS).is_some()
        && device(ifaces).is_some_and(|d| is_of(&d, disk))
        && is("IdType", kind)
        && is("IdLabel", name)
}

/// Whether a device ("/dev/sdb1", "/dev/mmcblk0p1") is the disk or a part of it.
fn is_of(device: &str, disk: &str) -> bool {
    device.strip_prefix("/dev/").and_then(|d| d.strip_prefix(disk)).is_some_and(|rest| {
        let number = if disk.ends_with(|c: char| c.is_ascii_digit()) { rest.strip_prefix('p') } else { Some(rest) };
        rest.is_empty() || number.is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    })
}

fn device(ifaces: &Value) -> Option<String> {
    lookup(ifaces, BLOCK).and_then(|b| lookup(b, "Device")).and_then(bytes_str)
}

/// A disk image mounted (files milestone 3, step 7): a read-only loop device
/// for it, set up by `udisksctl loop-setup`, udisks2's own tool (udisks takes
/// the file as an open descriptor, which our client cannot hand over yet),
/// then its file system mounted as a drive's is (noexec; udisks adds nosuid
/// and nodev). Where it is mounted.
pub fn mount_image(image: &Path) -> Result<std::path::PathBuf, String> {
    let out = std::process::Command::new("udisksctl")
        .args(["loop-setup", "--read-only", "--no-user-interaction", "-f"])
        .arg(image)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "udisksctl is not installed (it comes with udisks2)".to_string()
            } else {
                e.to_string()
            }
        })?;
    let said = String::from_utf8_lossy(&out.stdout);
    // "Mapped file /x/y.iso as /dev/loop0."
    let Some(dev) = said
        .split_whitespace()
        .last()
        .map(|d| d.trim_end_matches('.').to_string())
        .filter(|d| d.starts_with("/dev/loop"))
    else {
        return Err(plain(String::from_utf8_lossy(&out.stderr).trim()));
    };
    let mut c = Client::system().map_err(|e| e.to_string())?;
    // Its file system shows a moment after the loop device; the session's
    // automounter may mount it first, which is as good.
    for _ in 0..30 {
        let all = objects(&mut c)?;
        if let Some((obj, ifaces)) = all.iter().find(|(_, i)| {
            lookup(i, BLOCK).and_then(|b| lookup(b, "Device")).and_then(bytes_str).as_deref() == Some(dev.as_str())
        }) {
            if let Some(at) = mount_points(ifaces).into_iter().next() {
                return Ok(at.into());
            }
            if lookup(ifaces, FS).is_some() {
                let r = c
                    .call(Message::method_call(DEST, obj, FS, "Mount", &[mount_options()]), super::CALL)
                    .map_err(|e| plain(&e.to_string()))?;
                let at = r
                    .args()
                    .ok()
                    .and_then(|a| a.first().and_then(|v| v.as_str().map(str::to_string)))
                    .unwrap_or_default();
                return Ok(at.into());
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{dev} has no file system udisks can mount"))
}

/// udisks's error, in words: "busy" is the usual one.
fn plain(e: &str) -> String {
    if e.contains("DeviceBusy") || e.contains("target is busy") {
        "something is still using it (a window showing it, or a file open).".into()
    } else if e.contains("NotAuthorized") {
        "this session is not allowed to (polkit said no).".into()
    } else {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(items: Vec<(&str, Value)>) -> Value {
        Value::Array(
            "{sv}".into(),
            items
                .into_iter()
                .map(|(k, v)| Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::Variant(Box::new(v)))))
                .collect(),
        )
    }

    fn ifaces(auto: bool, system: bool, mounted: Option<&str>) -> Value {
        let pts = Value::Array(
            "ay".into(),
            mounted
                .into_iter()
                .map(|m| Value::Array("y".into(), m.bytes().chain([0]).map(Value::Byte).collect()))
                .collect(),
        );
        Value::Array(
            "{sa{sv}}".into(),
            vec![
                Value::Entry(
                    Box::new(Value::Str(BLOCK.into())),
                    Box::new(dict(vec![
                        ("HintAuto", Value::Bool(auto)),
                        ("HintSystem", Value::Bool(system)),
                        ("HintIgnore", Value::Bool(false)),
                        ("Device", Value::Array("y".into(), b"/dev/sdb1\0".iter().copied().map(Value::Byte).collect())),
                        ("IdType", Value::Str("vfat".into())),
                        ("IdLabel", Value::Str("STICK".into())),
                    ])),
                ),
                Value::Entry(Box::new(Value::Str(FS.into())), Box::new(dict(vec![("MountPoints", pts)]))),
            ],
        )
    }

    #[test]
    fn only_drives_meant_for_the_user_and_not_mounted_are_mounted() {
        assert!(wants_mount(&ifaces(true, false, None)));
        assert!(!wants_mount(&ifaces(false, false, None)), "not HintAuto");
        assert!(!wants_mount(&ifaces(true, true, None)), "a system disk");
        assert!(!wants_mount(&ifaces(true, false, Some("/run/media/u/STICK"))), "mounted already");
        assert_eq!(mount_points(&ifaces(true, false, Some("/run/media/u/STICK"))), vec!["/run/media/u/STICK"]);
        assert_eq!(label(&ifaces(true, false, None)), "STICK");
    }

    #[test]
    fn a_volume_that_cannot_be_mounted_is_left_alone_after_a_few_tries() {
        let (mut f, start) = (Failed::default(), Instant::now());
        let v = || "/block_devices/sda5 41".to_string();
        assert!(f.may_try(&v(), start));
        assert_eq!(f.wait(start), LOOK);
        let mut now = start;
        for wait in AGAIN {
            assert!(f.add(v(), now));
            assert!(!f.may_try(&v(), now + Duration::from_millis(500)), "not at the next thing told");
            assert_eq!(f.wait(now), wait);
            now += wait;
            assert!(f.may_try(&v(), now));
        }
        assert!(!f.add(v(), now));
        assert!(!f.may_try(&v(), now + Duration::from_secs(86_400)), "no more");
        assert_eq!(f.wait(now), LOOK);
        assert!(f.may_try("/block_devices/sda5 42", now), "plugged in again");
    }

    #[test]
    fn the_volume_that_was_there_is_not_the_one_just_made() {
        let now = ifaces(true, false, None);
        assert!(is_made(&now, "sdb", "vfat", "STICK"));
        assert!(!is_made(&now, "sdb", "vfat", "PHOTOS"));
        assert!(!is_made(&now, "sdb", "exfat", "STICK"));
        assert!(!is_made(&now, "sdc", "vfat", "STICK"));
    }

    #[test]
    fn a_part_belongs_to_its_own_disk() {
        for (device, disk) in [("/dev/sdb", "sdb"), ("/dev/sdb1", "sdb"), ("/dev/mmcblk0p12", "mmcblk0")] {
            assert!(is_of(device, disk), "{device}");
        }
        for (device, disk) in
            [("/dev/sdba", "sdb"), ("/dev/sdba1", "sdb"), ("/dev/mmcblk01", "mmcblk0"), ("/dev/mmcblk0p", "mmcblk0")]
        {
            assert!(!is_of(device, disk), "{device}");
        }
    }

    #[test]
    fn drives_are_mounted_noexec_without_asking() {
        let o = mount_options();
        assert_eq!(lookup(&o, "options").and_then(|v| v.as_str()), Some("noexec"));
        assert_eq!(lookup(&o, "auth.no_user_interaction"), Some(&Value::Bool(true)));
    }

    /// Against the real daemon where it runs: its objects can be listed.
    #[test]
    fn lists_udisks_objects_if_it_runs() {
        let Ok(mut c) = Client::system() else { return };
        if let Ok(all) = objects(&mut c) {
            assert!(all.iter().all(|(p, _)| p.starts_with(ROOT)));
        }
    }
}
