//! The library loaded into a probe (src/bin/vergence-faults-probe.rs) that
//! makes its file calls through Rust's std, as Vergence's programs do: each
//! effect does what it says under its prefix, and nothing elsewhere.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PROBE: &str = env!("CARGO_BIN_EXE_vergence-faults-probe");

/// The library a test build leaves: in deps/ beside the probe, or, in
/// cargo's newer layout, in build/vergence-faults/<hash>/out/; beside the
/// probe after a `cargo build`. The newest where there are several: a copy
/// beside the probe from an earlier `cargo build` is not rebuilt by a test.
fn library() -> PathBuf {
    let dir = Path::new(PROBE).parent().unwrap();
    let name = "libvergence_faults.so";
    let mut found = vec![dir.join(name), dir.join("deps").join(name)];
    if let Ok(builds) = std::fs::read_dir(dir.join("build/vergence-faults")) {
        found.extend(builds.flatten().map(|e| e.path().join("out").join(name)));
    }
    found
        .into_iter()
        .filter(|p| p.is_file())
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        .unwrap_or_else(|| panic!("{name} not built beside {dir:?}"))
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vergence-faults-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn probe(rules: &str, args: &[&str]) -> String {
    let out =
        Command::new(PROBE).args(args).env("LD_PRELOAD", library()).env("VERGENCE_FAULTS", rules).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn a_full_disk_refuses_the_write_that_does_not_fit() {
    let d = scratch("full");
    let usb = d.join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    let f = usb.join("f").to_string_lossy().into_owned();
    let rule = format!("{}=full@65536", usb.display());
    assert_eq!(probe(&rule, &["write", &f, "100000"]), "err 28 after 65536");
    // Elsewhere, and with no rule, the same write goes through.
    let g = d.join("g").to_string_lossy().into_owned();
    assert_eq!(probe(&rule, &["write", &g, "100000"]), "ok 100000");
    assert_eq!(probe("", &["write", &f, "100000"]), "ok 100000");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_read_error_in_the_middle_of_a_file() {
    let d = scratch("eio");
    let f = d.join("photo.jpg");
    std::fs::write(&f, vec![1u8; 20_000]).unwrap();
    let rule = format!("{}=eio@4096", d.display());
    assert_eq!(probe(&rule, &["read", &f.to_string_lossy()]), "err 5 after 4096");
    assert_eq!(probe("", &["read", &f.to_string_lossy()]), "ok 20000");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_drive_pulled_with_a_file_open() {
    let d = scratch("pull");
    let usb = d.join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    let f = usb.join("song.flac");
    std::fs::write(&f, vec![2u8; 100]).unwrap();
    let trigger = d.join("pulled");
    let rule = format!("{}=gone:{}", usb.display(), trigger.display());
    let said = probe(&rule, &["pull", &f.to_string_lossy(), &trigger.to_string_lossy()]);
    // Read before, EIO after on the open file, and the file no longer there.
    assert_eq!(said.lines().collect::<Vec<_>>(), ["ok 8", "err 5 after 8", "err 2 after 0"]);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_descriptor_given_open_is_known_by_its_path() {
    // A helper is handed its file open (Player's vergence-play reads its
    // descriptor 3): the rule still finds it.
    let d = scratch("given");
    let usb = d.join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    let f = usb.join("clip.webm");
    std::fs::write(&f, vec![4u8; 100]).unwrap();
    let trigger = d.join("pulled");
    let out = Command::new("sh")
        .args(["-c", "exec 3<\"$1\"; exec \"$2\" givenfd 3 \"$3\"", "sh"])
        .args([f.as_os_str(), PROBE.as_ref(), trigger.as_os_str()])
        .env("LD_PRELOAD", library())
        .env("VERGENCE_FAULTS", format!("{}=gone:{}", usb.display(), trigger.display()))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert_eq!(said.trim().lines().collect::<Vec<_>>(), ["ok 8", "err 5 after 8"]);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_hung_mount_never_answers() {
    let d = scratch("hang");
    let nfs = d.join("nfs");
    std::fs::create_dir_all(&nfs).unwrap();
    let rule = format!("{}=hang", nfs.display());
    for op in ["list", "space"] {
        let mut child = Command::new(PROBE)
            .args([op, &nfs.to_string_lossy()])
            .env("LD_PRELOAD", library())
            .env("VERGENCE_FAULTS", &rule)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        assert!(child.try_wait().unwrap().is_none(), "{op}: answered");
        child.kill().unwrap();
        child.wait().unwrap();
    }
    // Beside it, the same calls answer.
    assert_eq!(probe(&rule, &["list", &d.to_string_lossy()]), "ok 1");
    assert_eq!(probe(&rule, &["space", &d.to_string_lossy()]), "ok 0");
    std::fs::remove_dir_all(&d).unwrap();
}

/// A helper the app under test started (System Monitor's df) hangs with it;
/// once the app is gone, the helper ends instead of hanging on, orphaned.
#[test]
fn a_hang_ends_when_its_parent_is_gone() {
    let d = scratch("orphan");
    let nfs = d.join("nfs");
    std::fs::create_dir_all(&nfs).unwrap();
    // The shell starts the probe, says its pid, and leaves.
    let out = Command::new("sh")
        .args(["-c", "LD_PRELOAD=\"$LIB\" VERGENCE_FAULTS=\"$RULE\" \"$PROBE\" space \"$NFS\" >/dev/null 2>&1 & echo $!; sleep 1"])
        .env("LIB", library())
        .env("RULE", format!("{}=hang", nfs.display()))
        .env("PROBE", PROBE)
        .env("NFS", &nfs)
        .output()
        .unwrap();
    let pid: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
    let alive = || {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|s| s.rsplit(')').next().is_some_and(|r| !r.trim_start().starts_with('Z')))
    };
    let t = Instant::now();
    while alive() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let ended = !alive();
    if !ended {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
    assert!(ended, "the orphaned probe still hangs after {:?}", t.elapsed());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_slow_disk_denied_files_and_a_failing_sync() {
    let d = scratch("slow");
    let f = d.join("a").to_string_lossy().into_owned();
    std::fs::write(&f, vec![3u8; 10]).unwrap();
    let t = Instant::now();
    assert_eq!(probe(&format!("{}=slow=300", d.display()), &["read", &f]), "ok 10");
    assert!(t.elapsed() >= Duration::from_millis(600), "an open and a read, 300 ms each: {:?}", t.elapsed());
    assert_eq!(probe(&format!("{}=deny", d.display()), &["read", &f]), "err 13 after 0");
    // Written in full, then the sync fails.
    assert_eq!(probe(&format!("{}=syncfail", d.display()), &["write", &f, "5000"]), "err 5 after 5000");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_prefix_is_whole_parts_and_rules_are_read_strictly() {
    let d = scratch("prefix");
    std::fs::create_dir_all(d.join("ab")).unwrap();
    let f = d.join("ab/f").to_string_lossy().into_owned();
    // /…/a does not take /…/ab.
    assert_eq!(probe(&format!("{}=deny", d.join("a").display()), &["write", &f, "10"]), "ok 10");
    let rules = vergence_faults::parse("/x=deny,slow=5; relative=deny; /y=nonsense; /z=full@12,gone:/t");
    assert_eq!(rules.len(), 2, "{rules:?}");
    assert_eq!(rules[0].prefix, "/x");
    assert!(rules[0].effects.deny && rules[0].effects.slow_ms == 5);
    assert_eq!(rules[1].effects.full_at, Some(12));
    assert_eq!(rules[1].effects.gone_when.as_deref(), Some("/t"));
    assert!(vergence_faults::under("/x/y", "/x") && vergence_faults::under("/x", "/x"));
    assert!(!vergence_faults::under("/xy", "/x"));
    std::fs::remove_dir_all(&d).unwrap();
}

/// A rule not understood is said on standard error while the rules are being
/// read, through a write the library takes itself: the program goes on with
/// the rule left out, rather than waiting forever on its own first look.
#[test]
fn a_rule_not_understood_is_said_without_hanging() {
    let d = scratch("bogus");
    let mut child = Command::new(PROBE)
        .args(["list", &d.to_string_lossy()])
        .env("LD_PRELOAD", library())
        .env("VERGENCE_FAULTS", format!("{}=bogus", d.display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let since = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if since.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the probe hung reading its rules");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not understood: bogus"));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok 0");
    std::fs::remove_dir_all(&d).unwrap();
}
