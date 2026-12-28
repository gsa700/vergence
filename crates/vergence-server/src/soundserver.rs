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
// session (it would take the sound card from the person's session). A session
// with no monitors has one too, of its own: no device in it, but one output
// that Vergence Remote carries to the viewer (vergence-remote --sound). Off with
// desktop.toml `[sound] pipewire = false`; nothing is started when a sound
// server already runs for the user or PipeWire is not installed. FreeBSD
// keeps OSS (PipeWire there is the user's choice).
//
// A server started again (an update, a crash) can come up while the last
// one's sound programs are still ending. They are not taken for this
// session's: they are waited for, then ours are started. Counted as
// running, they left the session with nobody to open the sound card once
// they had gone.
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
//
// A digital output's rate fixed (`[sound] rates = ["<output>=96000"]`, none
// unless set): a receiver on S/PDIF that does not follow the source's rate
// (an audio interface slaved to its own clock) plays noise unless what
// reaches it is at its rate exactly. The same rule file gives that output's
// sink `audio.rate`: its device runs at that rate whatever plays, sound at
// other rates converted to it, while every other output goes on following
// the source. Set in Settings > Sound; when it changes, the WirePlumber
// started here is started again with the new rule (a moment's silence), so
// it holds from then on and at every start.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// The server is ending: the keepers start nothing more.
static STOPPING: AtomicBool = AtomicBool::new(false);
/// The processes started, by pid, to stop at the end.
static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// The WirePlumber started here (0: none), started again when its rules change.
static WIREPLUMBER: AtomicU32 = AtomicU32::new(0);
/// The rules its WirePlumber was last given: digital outputs' volume fixed,
/// and each output's own rate. None until the sound server is started here.
type Rules = (bool, Vec<(String, u32)>);
static APPLIED: Mutex<Option<Rules>> = Mutex::new(None);

/// Its programs are started, or will not be.
static SETTLED: AtomicBool = AtomicBool::new(false);

/// Whether programs that look for a sound server need wait for it no longer.
pub fn settled() -> bool {
    SETTLED.load(Ordering::Relaxed)
}

/// Says so once dropped, however the start ends.
struct Settles;

impl Drop for Settles {
    fn drop(&mut self) {
        SETTLED.store(true, Ordering::Relaxed);
    }
}

/// PipeWire and its two companions, if this session should have them.
pub fn start() {
    let settles = Settles;
    let forced = std::env::var("VERGENCE_SOUND_SERVER").unwrap_or_default();
    if !cfg!(target_os = "linux") || crate::greeter() || forced == "off" {
        return;
    }
    if forced != "on" && !crate::monitorless() && !std::env::args().any(|a| a == "--drm") {
        return;
    }
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    if !wanted(&text) {
        return tracing::info!("sound server: off ([sound] pipewire = false)");
    }
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from) else { return };
    if which("pipewire").is_none() {
        return tracing::info!("sound server: PipeWire is not installed; programs that need one get no sound");
    }
    std::thread::spawn(move || {
        let _settles = settles;
        // One that answers may be the last session's, on its way out.
        let gone = || !answers(&dir.join("pipewire-0")) && !answers(&dir.join("pulse/native"));
        if !within(LAST_SESSION_ENDS, gone) {
            return tracing::info!("sound server: one already runs for this user; not starting PipeWire");
        }
        if STOPPING.load(Ordering::Relaxed) {
            return;
        }
        // A session with no monitors: a sound server of its own, with one
        // output that is no device, for Vergence Remote to take the sound from.
        let own = match crate::monitorless().then(|| own_sound(&dir)) {
            Some(Err(e)) => return tracing::warn!("sound server: this session's configuration not written: {e}"),
            Some(Ok(env)) => Some(env),
            None => None,
        };
        keep("pipewire", own.clone().unwrap_or_default());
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
        // Only PipeWire has been started so far.
        let pipewire = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).first().copied();
        let since = pipewire.and_then(started).unwrap_or(0);
        let wanted: Rules = (fixed_digital(&text), rates(&text));
        // Rules are for a card's outputs.
        let (mut rules, mut any) = (None, false);
        if own.is_none() {
            rules = session_rules(&dir, &wanted);
            any = wanted.0 || !wanted.1.is_empty();
            *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(wanted);
        }
        for program in ["wireplumber", "pipewire-pulse"] {
            let found = running_here(program, &dir);
            if found.iter().any(|s| *s >= since) {
                tracing::info!("sound server: {program} runs already (PipeWire's configuration starts it)");
                if program == "wireplumber" && any {
                    tracing::info!("sound server: digital outputs' volume and rate not set (not our WirePlumber)");
                }
            } else if which(program).is_some() {
                // Its rules' folder always, so rules set later reach it too.
                let env = match (program, &rules) {
                    _ if own.is_some() => own.clone().unwrap_or_default(),
                    ("wireplumber", Some(d)) => vec![("XDG_CONFIG_DIRS", config_dirs(d))],
                    _ => Vec::new(),
                };
                if found.is_empty() {
                    keep(program, env);
                    continue;
                }
                tracing::info!("sound server: {program} of the last session is still ending; ours after it");
                let dir = dir.clone();
                std::thread::spawn(move || {
                    if !within(LAST_SESSION_ENDS, || running_here(program, &dir).iter().all(|s| *s >= since)) {
                        tracing::warn!("sound server: {program} of the last session has not ended; starting ours");
                    }
                    if !STOPPING.load(Ordering::Relaxed) {
                        keep(program, env);
                    }
                });
            } else {
                tracing::warn!("sound server: {program} is not installed");
            }
        }
        if own.is_none() && native_rates(&text) {
            allow_rates();
        }
    });
}

/// The one output of a session with no monitors, as the person sees it named.
const REMOTE_OUTPUT: &str = r#"# Written by Vergence for this session, which has no monitors.
context.objects = [
  { factory = adapter
    args = {
      factory.name = support.null-audio-sink
      node.name = "vergence_remote"
      node.description = "Vergence Remote"
      media.class = "Audio/Sink"
      audio.position = [ FL FR ]
      audio.rate = 48000
      monitor.channel-volumes = true
      object.linger = true
    }
  }
]
"#;

/// WirePlumber opens nothing of this computer's: its card, and what is
/// plugged into it or paired with it, belong to whoever sits at it.
const NO_DEVICES: &str = r#"# Written by Vergence for this session, which has no monitors.
wireplumber.profiles = {
  main = {
    monitor.alsa = disabled
    monitor.alsa-midi = disabled
    monitor.bluez = disabled
    monitor.bluez-midi = disabled
    monitor.libcamera = disabled
    monitor.v4l2 = disabled
  }
}
"#;

/// The configuration of a session with no monitors' own sound server, in its
/// runtime directory, and the environment that has the three programs read it.
/// The person's own configuration and saved volumes are for the desk's outputs,
/// and are neither read nor written.
fn own_sound(runtime: &std::path::Path) -> std::io::Result<Vec<(&'static str, String)>> {
    let dir = runtime.join("vergence/sound");
    let parts = [
        ("config", "pipewire/pipewire.conf.d", REMOTE_OUTPUT),
        ("config", "wireplumber/wireplumber.conf.d", NO_DEVICES),
    ];
    for (base, folder, text) in parts {
        let folder = dir.join(base).join(folder);
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("50-vergence-remote.conf"), text)?;
    }
    Ok(vec![
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_STATE_HOME", dir.join("state").display().to_string()),
    ])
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

/// `[sound] rates`: the digital outputs given a rate of their own.
fn rates(text: &str) -> Vec<(String, u32)> {
    let table = text.parse::<toml::Table>().ok();
    let items = table.as_ref().and_then(|t| t.get("sound")?.get("rates")?.as_array());
    vergence_sound::parse_rates(items.into_iter().flatten().filter_map(|v| v.as_str()))
}

/// The session's rules in WirePlumber's configuration language (one file:
/// one list of rules): digital outputs' volume and mute locked, and each
/// output's own rate. Empty when there is nothing to say.
fn rules_text((fixed, rates): &Rules) -> String {
    if !fixed && rates.is_empty() {
        return String::new();
    }
    let mut text = String::from(
        "# Written by Vergence for this session (desktop.toml [sound]: fixed-digital, rates).\nmonitor.alsa.rules = [\n",
    );
    if *fixed {
        text.push_str(
            "  # Digital outputs (optical S/PDIF) play at full volume, untouched; the\n  \
             # receiving device's knob sets the level.\n  {\n    \
             matches = [ { node.name = \"~alsa_output.*iec958.*\" }, { node.name = \"~alsa_output.*SPDIF.*\" } ]\n    \
             actions = { update-props = { channelmix.lock-volumes = true } }\n  }\n",
        );
    }
    for (id, rate) in rates {
        // The id holds a name's characters alone (vergence_sound::parse_rates).
        text.push_str(&format!(
            "  # This output's device runs at {rate} Hz whatever plays: its receiver does not\n  \
             # follow the source's rate.\n  {{\n    \
             matches = [ {{ node.name = \"{id}\" }} ]\n    \
             actions = {{ update-props = {{ audio.rate = {rate}, audio.allowed-rates = [ {rate} ] }} }}\n  }}\n"
        ));
    }
    text.push_str("]\n");
    text
}

/// The session's own WirePlumber configuration directory, under the runtime
/// directory, with the rules in it (and no file when there are none, so an
/// old session's rules do not linger). None when it cannot be made.
fn session_rules(runtime: &std::path::Path, rules: &Rules) -> Option<std::path::PathBuf> {
    let dir = runtime.join("vergence/xdg");
    let conf = dir.join("wireplumber/wireplumber.conf.d");
    let file = conf.join("50-vergence-sound.conf");
    // The file's name before it held the rates too.
    let _ = std::fs::remove_file(conf.join("50-vergence-fixed-digital.conf"));
    if !rules.0 {
        tracing::info!("sound server: digital outputs keep their volume ([sound] fixed-digital = false)");
    }
    for (id, rate) in &rules.1 {
        tracing::info!("sound server: {id} fixed at {rate} Hz ([sound] rates)");
    }
    let text = rules_text(rules);
    let written = std::fs::create_dir_all(&conf).and_then(|_| {
        if text.is_empty() {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            std::fs::write(&file, text)
        }
    });
    match written {
        Ok(()) => Some(dir),
        Err(e) => {
            tracing::warn!("sound server: the digital outputs' rules not written ({e}); they play as any output");
            None
        }
    }
}

/// desktop.toml changed: if the digital outputs' rules did, they are
/// written again and the WirePlumber started here is ended, to be started
/// again with them (its keeper does that at once; a moment's silence).
/// Nothing when the sound server was not started here.
pub fn desktop_changed() {
    let Some(was) = APPLIED.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    let now: Rules = (fixed_digital(&text), rates(&text));
    if now == was {
        return;
    }
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from) else { return };
    if session_rules(&dir, &now).is_none() {
        return;
    }
    *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
    let pid = WIREPLUMBER.load(Ordering::Relaxed);
    // Ours and still running: the keeper clears the number once it has
    // waited for its WirePlumber, and the name is checked as well, so a
    // number the system has given to another program since is left alone.
    let ours =
        pid != 0 && std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c.trim_end() == "wireplumber");
    if !ours {
        return tracing::info!("sound server: the outputs' rules changed; not our WirePlumber, so at its next start");
    }
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    tracing::info!("sound server: the outputs' rules changed; WirePlumber started again with them");
    // SAFETY: kill only sends a signal; the pid is our own running child's (above).
    unsafe { kill(pid as i32, 15) };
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
            if program == "wireplumber" {
                WIREPLUMBER.store(pid, Ordering::Relaxed);
            }
            tracing::info!("sound server: {program} started (pid {pid})");
            let status = child.wait();
            if program == "wireplumber" {
                let _ = WIREPLUMBER.compare_exchange(pid, 0, Ordering::Relaxed, Ordering::Relaxed);
            }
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

/// How long the last session's sound programs are given to end.
const LAST_SESSION_ENDS: Duration = Duration::from_secs(10);

/// Waits until `done`, at most `time` (or until the server is ending):
/// whether it was.
fn within(time: Duration, done: impl Fn() -> bool) -> bool {
    let from = Instant::now();
    while !done() {
        if from.elapsed() > time || STOPPING.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// When each process of this name that this user runs in this runtime
/// directory was started (Linux's /proc). One of another session of theirs,
/// with a runtime directory of its own (a test's), is not counted.
fn running_here(program: &str, runtime: &std::path::Path) -> Vec<u64> {
    use std::os::unix::fs::MetadataExt;
    let me = unsafe { getuid() };
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let named = std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == program);
            if !named || !e.metadata().is_ok_and(|m| m.uid() == me) {
                return None;
            }
            let elsewhere = std::fs::read(e.path().join("environ")).is_ok_and(|env| other_runtime(&env, runtime));
            if elsewhere { None } else { started(pid) }
        })
        .collect()
}

/// Whether an environment (/proc's, its entries ended by NULs) names a
/// runtime directory other than `runtime`.
fn other_runtime(env: &[u8], runtime: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    env.split(|b| *b == 0)
        .find_map(|v| v.strip_prefix(b"XDG_RUNTIME_DIR="))
        .is_some_and(|v| std::path::Path::new(std::ffi::OsStr::from_bytes(v)) != runtime)
}

/// When a process was started, in the clock ticks since boot of /proc's stat.
fn started(pid: u32) -> Option<u64> {
    start_time(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// The 22nd field of /proc's stat. The second is the program's name in
/// parentheses, which may hold spaces and parentheses itself.
fn start_time(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

unsafe extern "C" {
    fn getuid() -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_with_no_monitors_has_no_devices() {
        let dir = std::env::temp_dir().join(format!("vergence-own-sound-{}", std::process::id()));
        let env = own_sound(&dir).unwrap();
        let config = &env.iter().find(|(k, _)| *k == "XDG_CONFIG_HOME").unwrap().1;
        let read = |p: &str| std::fs::read_to_string(std::path::Path::new(config).join(p)).unwrap();
        assert!(read("pipewire/pipewire.conf.d/50-vergence-remote.conf").contains("support.null-audio-sink"));
        let rules = read("wireplumber/wireplumber.conf.d/50-vergence-remote.conf");
        for m in ["alsa", "bluez", "v4l2", "libcamera"] {
            assert!(rules.contains(&format!("monitor.{m} = disabled")), "{m}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
        let ours = session_rules(&dir, &(true, Vec::new())).unwrap();
        let file = ours.join("wireplumber/wireplumber.conf.d/50-vergence-sound.conf");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("channelmix.lock-volumes = true") && text.contains("iec958"));
        // A UCM card's optical output is named for S/PDIF, not IEC958.
        assert!(text.contains("~alsa_output.*SPDIF.*"));
        assert!(!text.contains("audio.rate"), "no output has a rate of its own unless given one");
        assert!(config_dirs(&ours).starts_with(&format!("{}:", ours.display())));
        // Switched off, and no rate set: the old session's rules go; the
        // folder stays, for rules set later.
        assert!(session_rules(&dir, &(false, Vec::new())).is_some());
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_digital_output_given_its_own_rate() {
        let optical = "alsa_output.pci-0000_00_1f.3.iec958-stereo";
        assert!(rates("").is_empty());
        let text = format!(
            "[sound]\nrates = [\"{optical}=96000\", \"alsa_output.usb-x.analog-stereo=96000\", \"{optical}x=12345\"]\n"
        );
        assert_eq!(rates(&text), vec![(optical.to_string(), 96000)], "a digital output, a rate S/PDIF carries");
        let rules = rules_text(&(true, rates(&text)));
        assert!(rules.contains("channelmix.lock-volumes = true"));
        assert!(rules.contains(&format!("node.name = \"{optical}\"")));
        assert!(rules.contains("audio.rate = 96000, audio.allowed-rates = [ 96000 ]"));
        assert_eq!(rules.matches("monitor.alsa.rules").count(), 1, "one list of rules in the file");
        // The file whole, as WirePlumber is given it.
        assert_eq!(
            rules,
            concat!(
                "# Written by Vergence for this session (desktop.toml [sound]: fixed-digital, rates).\n",
                "monitor.alsa.rules = [\n",
                "  # Digital outputs (optical S/PDIF) play at full volume, untouched; the\n",
                "  # receiving device's knob sets the level.\n",
                "  {\n",
                "    matches = [ { node.name = \"~alsa_output.*iec958.*\" }, { node.name = \"~alsa_output.*SPDIF.*\" } ]\n",
                "    actions = { update-props = { channelmix.lock-volumes = true } }\n",
                "  }\n",
                "  # This output's device runs at 96000 Hz whatever plays: its receiver does not\n",
                "  # follow the source's rate.\n",
                "  {\n",
                "    matches = [ { node.name = \"alsa_output.pci-0000_00_1f.3.iec958-stereo\" } ]\n",
                "    actions = { update-props = { audio.rate = 96000, audio.allowed-rates = [ 96000 ] } }\n",
                "  }\n",
                "]\n",
            )
        );
        // The rate alone, the volume left free.
        let rules = rules_text(&(false, rates(&text)));
        assert!(rules.contains("audio.rate = 96000") && !rules.contains("lock-volumes"));
        assert_eq!(rules_text(&(false, Vec::new())), "");
        // Written, changed, and taken away again.
        let dir = std::env::temp_dir().join(format!("vergence-rates-{}", std::process::id()));
        let ours = session_rules(&dir, &(false, rates(&text))).unwrap();
        let file = ours.join("wireplumber/wireplumber.conf.d/50-vergence-sound.conf");
        assert!(std::fs::read_to_string(&file).unwrap().contains("audio.rate = 96000"));
        session_rules(&dir, &(false, vec![(optical.to_string(), 44100)])).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("audio.rate = 44100"));
        session_rules(&dir, &(false, Vec::new())).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
        // Before the sound server is started here, a changed file starts nothing.
        desktop_changed();
    }

    #[test]
    fn the_last_sessions_programs_told_from_this_ones() {
        let stat = "1608 (wire (x) y) S 1514 1492 1492 0 -1 4194304 2000 0 0 0 5 3 0 0 20 0 4 0 98765 1000 2000";
        assert_eq!(start_time(stat), Some(98765));
        assert_eq!(start_time("nothing"), None);
        let here = std::path::Path::new("/run/user/1000");
        assert!(!other_runtime(b"HOME=/home/a\0XDG_RUNTIME_DIR=/run/user/1000\0", here));
        assert!(other_runtime(b"HOME=/home/a\0XDG_RUNTIME_DIR=/tmp/test/run\0", here));
        // One that does not say is counted, as it may well be this one's.
        assert!(!other_runtime(b"HOME=/home/a\0", here));
        assert!(within(Duration::from_millis(300), || true));
        assert!(!within(Duration::from_millis(150), || false));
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
