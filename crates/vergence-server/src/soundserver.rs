// The session's sound server on Linux: PipeWire, with WirePlumber and its
// PulseAudio side (pipewire-pulse). Most Linux programs play through the
// PulseAudio protocol (AlbumWall, games, browsers that prefer it), and a
// system without systemd has no user service to start one (Void: a fresh
// install with Vergence had no sound server at all, so AlbumWall was silent).
// Vergence's own sound needs none (vergence-sound: ALSA, or the
// PulseAudio protocol when a server runs), so this is for other programs.
//
// Started here, by the server, right after the D-Bus edge is up and before
// the session's apps are restored, so they find it; stopped when the server
// ends, since a PipeWire that outlives its session bus loses its outputs
// (WirePlumber's device reservation goes with the bus). Only for a session
// on the real monitors, never at the login screen or in a headless test
// session (it would take the sound card from the person's session). Off with
// desktop.toml `[sound] pipewire = false`; nothing is started when a sound
// server already runs for the user or PipeWire is not installed. FreeBSD
// keeps OSS (PipeWire there is the user's choice).
//
// Each record at its own rate (a session-scoped
// config): a PipeWire started here is told, at run time
// through its own tool (pw-metadata, settings clock.allowed-rates), that the
// card may follow the music's rate (44.1 to 192 kHz, as the card allows), so
// a CD rip plays at 44.1 kHz instead of resampled to 48. Nothing is written
// to any file: it lives as long as this session's PipeWire and touches no
// other session. A rate list in the person's own PipeWire configuration is
// left as it is; desktop.toml `[sound] native-rates = false` asks for none
// (whitepaper principle 8: the system's own tool, the person's own
// configuration first).
//
// A digital output's volume locked at full (`[sound] fixed-digital`, on
// unless set false): optical S/PDIF goes into a DAC or receiver that has
// its own knob, so the stream stays bit-perfect and there is one knob, not
// two in series (a software level left at 40% is -24 dB nobody sees), as
// macOS does for such outputs. HDMI and analog outputs keep their volume.
// The WirePlumber started here is given a rule (PipeWire's
// `channelmix.lock-volumes` on every ALSA sink named *iec958*, or *SPDIF*
// where the card is described by an ALSA UCM profile, as USB codecs such as
// Realtek's ALC4080 are: "HiFi__SPDIF__sink") through a
// configuration directory of the session's own in the runtime directory,
// put ahead in its XDG_CONFIG_DIRS: gone with the session, nothing in the
// person's home, and their own ~/.config/wireplumber still read first (a
// rule of theirs setting it false wins). A WirePlumber that PipeWire's own
// configuration starts does not get it; the log says so. For tests,
// VERGENCE_SOUND_SERVER=on starts it in any session (a headless one too) and
// =off never.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The server is ending: the keepers start nothing more.
static STOPPING: AtomicBool = AtomicBool::new(false);
/// The processes started, by pid, to stop at the end.
static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// PipeWire and its two companions, if this session should have them.
pub fn start() {
    let forced = std::env::var("VERGENCE_SOUND_SERVER").unwrap_or_default();
    if !cfg!(target_os = "linux") || crate::greeter() || forced == "off" {
        return;
    }
    if forced != "on" && !std::env::args().any(|a| a == "--drm") {
        return;
    }
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    if !wanted(&text) {
        return tracing::info!("sound server: off ([sound] pipewire = false)");
    }
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from) else { return };
    if answers(&dir.join("pipewire-0")) || answers(&dir.join("pulse/native")) {
        return tracing::info!("sound server: one already runs for this user; not starting PipeWire");
    }
    if which("pipewire").is_none() {
        return tracing::info!("sound server: PipeWire is not installed; programs that need one get no sound");
    }
    std::thread::spawn(move || {
        keep("pipewire", Vec::new());
        // The companions once PipeWire answers, unless its own configuration
        // starts them (Void's documented setup links them into
        // pipewire.conf.d, and PipeWire then runs them itself).
        let up = Instant::now();
        while !answers(&dir.join("pipewire-0")) {
            if up.elapsed() > Duration::from_secs(10) || STOPPING.load(Ordering::Relaxed) {
                return tracing::warn!("sound server: PipeWire did not come up");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(1500));
        let rules = session_rules(&dir, fixed_digital(&text));
        for program in ["wireplumber", "pipewire-pulse"] {
            if running_for_me(program) {
                tracing::info!("sound server: {program} runs already (PipeWire's configuration starts it)");
                if program == "wireplumber" && rules.is_some() {
                    tracing::info!("sound server: digital outputs' volume not locked (not our WirePlumber)");
                }
            } else if which(program).is_some() {
                let env = match (program, &rules) {
                    ("wireplumber", Some(d)) => vec![("XDG_CONFIG_DIRS", config_dirs(d))],
                    _ => Vec::new(),
                };
                keep(program, env);
            } else {
                tracing::warn!("sound server: {program} is not installed");
            }
        }
        if native_rates(&text) {
            allow_rates();
        }
    });
}

/// Every process started here, stopped (the server is ending).
pub fn stop() {
    STOPPING.store(true, Ordering::Relaxed);
    let pids = std::mem::take(&mut *RUNNING.lock().unwrap_or_else(|e| e.into_inner()));
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    for pid in pids.into_iter().rev() {
        // SAFETY: kill only sends a signal; the pids are our own children.
        unsafe { kill(pid as i32, 15) };
    }
}

/// The rates the card may follow: CD's and DAT's families, as far as 192 kHz.
const RATES: &str = "[ 44100 48000 88200 96000 176400 192000 ]";

/// `[sound] native-rates`, true unless set false.
fn native_rates(text: &str) -> bool {
    text.parse::<toml::Table>().ok().and_then(|t| t.get("sound")?.get("native-rates")?.as_bool()).unwrap_or(true)
}

/// The allowed rates in pw-metadata's listing of the settings, if listed:
/// `update: id:0 key:'clock.allowed-rates' value:'[ 48000 ]' type:''`.
fn listed_rates(listing: &str) -> Option<Vec<u32>> {
    let line = listing.lines().find(|l| l.contains("key:'clock.allowed-rates'"))?;
    let value = line.split("value:'").nth(1)?.split('\'').next()?;
    // "[ 44100, 48000, 88200, 96000 ]": PipeWire separates them with commas.
    Some(
        value
            .split(|c: char| c == ',' || c.is_whitespace() || c == '[' || c == ']')
            .filter_map(|v| v.parse().ok())
            .collect(),
    )
}

/// The card allowed to follow the music's rate, unless the person's own
/// configuration already lists rates (more than PipeWire's one default).
fn allow_rates() {
    let Some(tool) = which("pw-metadata") else {
        return tracing::info!("sound server: pw-metadata is not installed; every rate is resampled to the card's");
    };
    let listing = std::process::Command::new(&tool).args(["-n", "settings"]).output();
    let rates = listing.ok().and_then(|o| listed_rates(&String::from_utf8_lossy(&o.stdout)));
    if rates.as_ref().is_some_and(|r| r.len() > 1) {
        return tracing::info!("sound server: allowed rates already set ({rates:?}); left as they are");
    }
    let set = std::process::Command::new(&tool)
        .args(["-n", "settings", "0", "clock.allowed-rates", RATES])
        .stdout(std::process::Stdio::null())
        .status();
    match set {
        Ok(s) if s.success() => tracing::info!("sound server: the card may follow the music's rate ({RATES})"),
        other => tracing::warn!("sound server: allowed rates not set: {other:?}"),
    }
}

/// `[sound] fixed-digital`, true unless set false.
fn fixed_digital(text: &str) -> bool {
    text.parse::<toml::Table>().ok().and_then(|t| t.get("sound")?.get("fixed-digital")?.as_bool()).unwrap_or(true)
}

/// The rule locking digital outputs' volume and mute, in WirePlumber's
/// configuration language.
const FIXED_DIGITAL: &str = "\
# Written by Vergence for this session ([sound] fixed-digital in desktop.toml).
# Digital outputs (optical S/PDIF) play at full volume, untouched; the
# receiving device's knob sets the level.
monitor.alsa.rules = [
  {
    matches = [ { node.name = \"~alsa_output.*iec958.*\" }, { node.name = \"~alsa_output.*SPDIF.*\" } ]
    actions = { update-props = { channelmix.lock-volumes = true } }
  }
]
";

/// The session's own WirePlumber configuration directory, under the runtime
/// directory, with the rule in it when wanted (and none when not, so an old
/// session's rule does not linger). None when there is no rule.
fn session_rules(runtime: &std::path::Path, wanted: bool) -> Option<std::path::PathBuf> {
    let dir = runtime.join("vergence/xdg");
    let conf = dir.join("wireplumber/wireplumber.conf.d");
    let file = conf.join("50-vergence-fixed-digital.conf");
    if !wanted {
        let _ = std::fs::remove_file(&file);
        tracing::info!("sound server: digital outputs keep their volume ([sound] fixed-digital = false)");
        return None;
    }
    match std::fs::create_dir_all(&conf).and_then(|_| std::fs::write(&file, FIXED_DIGITAL)) {
        Ok(()) => Some(dir),
        Err(e) => {
            tracing::warn!("sound server: the digital outputs' rule not written ({e}); their volume stays free");
            None
        }
    }
}

/// XDG_CONFIG_DIRS with ours first, the system's after (the spec's default
/// when unset).
fn config_dirs(ours: &std::path::Path) -> String {
    let rest = std::env::var("XDG_CONFIG_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
    format!("{}:{rest}", ours.display())
}

/// `[sound] pipewire`, true unless set false.
fn wanted(text: &str) -> bool {
    text.parse::<toml::Table>().ok().and_then(|t| t.get("sound")?.get("pipewire")?.as_bool()).unwrap_or(true)
}

/// A program kept running on a thread of its own: started again when it
/// exits, at most five times a minute (as the desktop's icons are).
fn keep(program: &'static str, env: Vec<(&'static str, String)>) {
    std::thread::spawn(move || {
        let mut starts: Vec<Instant> = Vec::new();
        while !STOPPING.load(Ordering::Relaxed) {
            starts.retain(|t| t.elapsed() < Duration::from_secs(60));
            if starts.len() >= 5 {
                return tracing::warn!("sound server: {program} exited five times in a minute; not started again");
            }
            starts.push(Instant::now());
            let mut cmd = std::process::Command::new(program);
            cmd.envs(env.iter().map(|(k, v)| (k, v)));
            ends_with_us(&mut cmd);
            let mut child = match crate::spawn_child(&mut cmd) {
                Ok(c) => c,
                Err(e) => return tracing::warn!("sound server: {program} could not be started: {e}"),
            };
            let pid = child.id();
            RUNNING.lock().unwrap_or_else(|e| e.into_inner()).push(pid);
            tracing::info!("sound server: {program} started (pid {pid})");
            let status = child.wait();
            RUNNING.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| *p != pid);
            if STOPPING.load(Ordering::Relaxed) {
                return;
            }
            tracing::info!("sound server: {program} exited ({status:?}); starting it again");
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// The child is sent SIGTERM by the kernel when the server ends, however it
/// ends (a crash, or a test session killed, never reaches [`stop`]). Linux's
/// parent-death signal follows the thread that started the child; the keeper
/// thread lives as long as its child, so it holds.
fn ends_with_us(cmd: &mut std::process::Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        unsafe extern "C" {
            fn prctl(option: i32, arg2: u64, arg3: u64, arg4: u64, arg5: u64) -> i32;
        }
        const PR_SET_PDEATHSIG: i32 = 1;
        // SAFETY: prctl is async-signal-safe and changes only the new child.
        unsafe {
            cmd.pre_exec(|| {
                prctl(PR_SET_PDEATHSIG, 15, 0, 0, 0);
                Ok(())
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
}

/// Something listens on this socket (a file left by a crash does not count).
fn answers(path: &std::path::Path) -> bool {
    std::os::unix::net::UnixStream::connect(path).is_ok()
}

/// The program in PATH.
fn which(program: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("PATH")?.to_str()?.split(':').map(|d| std::path::Path::new(d).join(program)).find(|p| p.is_file())
}

/// A process of this name runs as this user (Linux's /proc).
fn running_for_me(program: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    let me = unsafe { getuid() };
    let Ok(dir) = std::fs::read_dir("/proc") else { return false };
    dir.flatten().any(|e| {
        e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            && e.metadata().is_ok_and(|m| m.uid() == me)
            && std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == program)
    })
}

unsafe extern "C" {
    fn getuid() -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_unless_switched_off() {
        assert!(wanted(""));
        assert!(wanted("[sound]\nvolume-step = 5\n"));
        assert!(!wanted("[sound]\npipewire = false\n"));
        assert!(wanted("[sound]\npipewire = true\n"));
    }

    #[test]
    fn native_rates_unless_switched_off_and_the_listing_read() {
        assert!(native_rates(""));
        assert!(!native_rates("[sound]\nnative-rates = false\n"));
        let listing = "Found \"settings\" metadata 31\nupdate: id:0 key:'log.level' value:'2' type:''\nupdate: id:0 key:'clock.allowed-rates' value:'[ 48000 ]' type:''\n";
        assert_eq!(listed_rates(listing), Some(vec![48000]));
        // As PipeWire lists a person's own rates.
        let mine = "update: id:0 key:'clock.allowed-rates' value:'[ 44100, 48000, 88200, 96000 ]' type:''";
        assert_eq!(listed_rates(mine), Some(vec![44100, 48000, 88200, 96000]));
        assert_eq!(listed_rates("nothing here"), None);
    }

    #[test]
    fn digital_outputs_locked_unless_switched_off() {
        assert!(fixed_digital(""));
        assert!(!fixed_digital("[sound]\nfixed-digital = false\n"));
        let dir = std::env::temp_dir().join(format!("vergence-rules-{}", std::process::id()));
        let ours = session_rules(&dir, true).unwrap();
        let file = ours.join("wireplumber/wireplumber.conf.d/50-vergence-fixed-digital.conf");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("channelmix.lock-volumes = true") && text.contains("iec958"));
        // A UCM card's optical output is named for S/PDIF, not IEC958.
        assert!(text.contains("~alsa_output.*SPDIF.*"));
        assert!(config_dirs(&ours).starts_with(&format!("{}:", ours.display())));
        // Switched off: the old session's rule goes.
        assert!(session_rules(&dir, false).is_none());
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_is_not_a_listener() {
        let dir = std::env::temp_dir().join(format!("vergence-sound-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("pipewire-0");
        std::fs::write(&stale, b"").unwrap();
        assert!(!answers(&stale));
        let live = dir.join("live");
        let _l = std::os::unix::net::UnixListener::bind(&live).unwrap();
        assert!(answers(&live));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
