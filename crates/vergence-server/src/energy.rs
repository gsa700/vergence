// Energy: what happens when nobody has touched the machine for a while
// (desktop.toml [energy], the settings app's Energy page):
//
//   [energy]
//   screens-off = 15          minutes without input before every monitor is turned off (0: never)
//   sleep = 60                minutes without input before the machine is put to sleep (0: never)
//   sleep-command = "..."     what puts it to sleep; empty: vdm does it as root (its power
//                             socket, as the session dialog's Sleep; defaults milestone 1),
//                             and only where vdm is not running `systemctl suspend` where
//                             systemd runs the machine, else `sudo -n zzz` (which needs a
//                             sudoers line `user ALL=(root) NOPASSWD: /usr/bin/zzz`)
//
//   [energy.battery]          the same two times while the machine runs on its battery
//   screens-off = 5           (settings milestone 2); a key left out, or the
//   sleep = 20                whole table, means the same as on power
//
//   lid = "sleep"             a laptop awake with its lid shut and no other screen is put
//                             (back) to sleep; "nothing": left to the system (see below)
//
// On battery or on power comes from vergence-power, read on a thread every 30 s
// (/sys or sysctls, never on the server's frame); the matching pair applies
// from the current idle clock, so pulling the plug can turn the screens off at
// once if the battery's time has already passed.
// Idle is counted from the last key, button, pointer or wheel event (input.rs).
// Screens off means each monitor's CRTC is disabled (DPMS off, through the DRM
// compositor's clear), so drawing stops: no VBlank comes, the watchdog keeps
// quiet, the GPU idles. The next input brings every monitor back with a full
// frame; the key or button that woke them is swallowed, pointer motion is not.
// Before the machine sleeps the screens are turned off the same way, so waking
// draws everything afresh. Apps cannot ask to keep the screens on yet: that
// arrives with the session bus's inhibit (whitepaper §6.8): see Holds below.
//
// Holds (screen hold milestone 1): a program playing something the person
// watches or listens to without touching anything keeps the screens on
// (a video where it can be seen) or only the machine awake (sound). A native
// window asks (WinRequest::Hold, bus v71); a D-Bus program through
// org.freedesktop.ScreenSaver or the portal's Inhibit (dbus.rs). While the
// screens are held the idle clock stands still for screens off, the idle
// lock and sleep; while only the machine is, for sleep. It starts again
// from the moment the last hold ends, so a film's end gives the whole idle
// time before the screens go. A hold never stops what the person asks for
// (Lock, Sleep, the lid), and at the lock screen only the machine hold
// counts: nothing there is being watched. They work on battery too. A hold
// ends with its window or its connection.
//
// While the lock screen shows, the screens go off after LOCKED_SCREENS_OFF
// without input (or the setting's time, if shorter): woken to the lock and
// left there, they go dark again soon, as macOS's do, rather than after the
// whole idle time. Typing at the lock is input, so trying to log in keeps them on.
//
// The lid. Closing it is the system's to act on (acpid's handler on Void,
// logind where systemd runs the machine): it sleeps on the close itself, and
// only then. A machine that wakes afterwards with the lid still shut (the
// charger pulled out, a USB device, the firmware) is told of no second close,
// and stayed awake in its bag until the battery was empty. So the server
// keeps the lid's state (libinput's switch, input.rs) and, while the lid is
// shut with no screen but the laptop's own lit and nobody viewing remotely,
// asks for sleep after LID_GRACE awake: at the first close that is long after
// the system's own sleep began (the clock here does not run while asleep),
// and after a wake it is 20 s in which opening the lid still finds the
// machine up. With another screen lit the lid may be shut for as long as the
// person likes. Each asking in a row that left the machine awake waits twice
// as long (to LID_WAIT_MOST), so a machine that cannot sleep is not asked
// every 20 s all night; one that did sleep and was woken again (the wall
// clock went on while the clock here stood still) is given LID_GRACE afresh.
// This one applies at the login screen too (vdm lets its server ask for sleep).
// Asked this way, vdm first takes the waking from whichever USB device woke
// the machine, until the lid opens (vergence-dm's wakers.rs): without that a
// device that wakes it every few seconds has it asleep for seconds and awake
// for twenty, all night.
//
// Both files are re-read within a second of a change (settings.rs), so the
// settings app's choices apply live. Nothing here runs in a nested session.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use smithay::{
    backend::session::Session,
    reexports::calloop::timer::{TimeoutAction, Timer},
};

use crate::state::Server;

/// The screens' idle time while the lock screen shows.
const LOCKED_SCREENS_OFF: Duration = Duration::from_secs(30);
/// How long a machine may be awake with its lid shut and no other screen
/// before it is put to sleep, and the most that grows to between askings.
const LID_GRACE: Duration = Duration::from_secs(20);
const LID_WAIT_MOST: Duration = Duration::from_secs(5 * 60);
use crate::wake::InsertMarked;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Zero: never.
    pub screens_off: Duration,
    pub sleep: Duration,
    /// Empty: the platform's default command.
    pub sleep_command: String,
    /// [energy.battery]: None for a key left out (the same as on power).
    pub battery_screens_off: Option<Duration>,
    pub battery_sleep: Option<Duration>,
    /// `[lock]` (VDM step 8): lock when the screens go off (default on), after
    /// this long with no input (zero: not on its own), before sleep (default on).
    pub lock_on_screens_off: bool,
    /// After the screens went off by their timeout, how long before the
    /// lock comes on (10 s, 30 s, 1 minute; the apps roadmap): a
    /// touch within it brings them back with no password. A lock asked for,
    /// and the lock before sleep, are immediate whatever this says.
    pub lock_grace: Duration,
    pub lock_after: Duration,
    pub lock_before_sleep: bool,
    /// `lid`: awake with the lid shut and no other screen, the machine is put
    /// to sleep (default on; "nothing" turns it off).
    pub lid_sleep: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            screens_off: Duration::ZERO,
            sleep: Duration::ZERO,
            sleep_command: String::new(),
            battery_screens_off: None,
            battery_sleep: None,
            lock_on_screens_off: true,
            lock_grace: Duration::ZERO,
            lock_after: Duration::ZERO,
            lock_before_sleep: true,
            lid_sleep: true,
        }
    }
}

impl Config {
    /// The screens-off and sleep times that apply on battery or on power.
    pub fn times(&self, on_battery: bool) -> (Duration, Duration) {
        if on_battery {
            (self.battery_screens_off.unwrap_or(self.screens_off), self.battery_sleep.unwrap_or(self.sleep))
        } else {
            (self.screens_off, self.sleep)
        }
    }
}

pub struct Energy {
    pub config: Config,
    pub last_input: Instant,
    /// Every monitor is off; the next input turns them on.
    pub screens_off: bool,
    /// Sleep was requested in this idle stretch (once per stretch).
    pub slept: bool,
    /// On battery, as the power thread last read it, and the battery's
    /// charge then (low_battery.rs; NO_BATTERY where there is none).
    pub on_battery: Arc<AtomicBool>,
    pub percent: Arc<AtomicU8>,
    /// What energy_tick last used (to log a change once).
    pub was_on_battery: bool,
    /// The lid is shut: libinput's switch (input.rs), what the system said at
    /// the start, and the sleep thread's last look (open after all).
    pub lid_closed: Arc<AtomicBool>,
    /// Since when the lid has been shut with no other screen (or since sleep
    /// was last asked for it), and how many askings in a row.
    pub lid_since: Option<Instant>,
    pub lid_asked: u32,
    /// When sleep was last asked for the lid, on both clocks: the machine
    /// slept if the wall clock has since gone further than the other.
    pub lid_asked_at: Option<(Instant, SystemTime)>,
    /// What keeps the screens on or the machine awake now, and when each
    /// kind was last held (the idle clocks restart from there).
    pub holds: Holds,
}

/// Who holds: a native window, a D-Bus connection's cookie, or a program
/// measuring a screen (measure.rs, which ends it).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    Window {
        client: u32,
        window: u32,
    },
    Dbus {
        connection: String,
        cookie: u32,
    },
    Measure {
        client: u32,
    },
    /// Copies and downloads (transfers.rs, which ends it).
    Transfers,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// Screens (and machine), or the machine only.
    pub screens: bool,
    /// The program, as the person knows it.
    pub app: String,
    pub why: String,
    /// The processes of the Vergence apps this hold belongs to: a window's
    /// client, or for a D-Bus hold every app among the caller and its
    /// ancestors (inhibit.rs). While one of them holds through its own
    /// window, the D-Bus hold is not counted: WebKit asks through its
    /// sandbox's proxy for every playing media element, and the app's own
    /// judgment (Navigate: a watched video holds the screens, sound only the
    /// machine) is the one that stands.
    pub app_pids: Vec<u32>,
}

#[derive(Default)]
pub struct Holds {
    /// Changed since subscribers were last told (Server::holds_changed).
    pub dirty: bool,
    pub now: std::collections::BTreeMap<Holder, Hold>,
    /// D-Bus holds' cookies, and the portal's Request paths (inhibit.rs).
    pub dbus_next: u32,
    pub handles: std::collections::BTreeMap<String, Holder>,
    pub screens_last: Option<Instant>,
    pub machine_last: Option<Instant>,
}

impl Holds {
    /// Sets or (None) ends a hold; the clocks note the moment either way.
    pub fn set(&mut self, who: Holder, hold: Option<Hold>) {
        self.touch();
        if self.now.get(&who) != hold.as_ref() {
            self.dirty = true;
        }
        match hold {
            Some(h) => {
                if self.now.get(&who) != Some(&h) {
                    tracing::info!(
                        "energy: {} keeps the {} on: {}",
                        h.app,
                        if h.screens { "screens" } else { "machine" },
                        h.why
                    );
                }
                self.now.insert(who, h);
            }
            None => {
                if let Some(h) = self.now.remove(&who) {
                    tracing::info!("energy: {} lets the {} go", h.app, if h.screens { "screens" } else { "machine" });
                }
            }
        }
    }

    /// Ends every hold `gone` says is no longer there.
    pub fn retain(&mut self, mut keep: impl FnMut(&Holder) -> bool) {
        let gone: Vec<Holder> = self.now.keys().filter(|k| !keep(k)).cloned().collect();
        for k in gone {
            self.set(k, None);
        }
    }

    /// The holds that count: all but D-Bus holds of an app that holds
    /// through its own window (Hold::app_pids).
    pub fn counted(&self) -> impl Iterator<Item = &Hold> {
        let by_window: std::collections::BTreeSet<u32> = self
            .now
            .iter()
            .filter(|(k, _)| matches!(k, Holder::Window { .. }))
            .flat_map(|(_, h)| h.app_pids.iter().copied())
            .collect();
        self.now.iter().filter_map(move |(k, h)| match k {
            Holder::Dbus { .. } if h.app_pids.iter().any(|p| by_window.contains(p)) => None,
            _ => Some(h),
        })
    }

    pub fn screens(&self) -> bool {
        self.counted().any(|h| h.screens)
    }

    pub fn machine(&self) -> bool {
        self.counted().next().is_some()
    }

    /// Notes that the holds standing now held until this moment.
    pub fn touch(&mut self) {
        let now = Instant::now();
        if self.screens() {
            self.screens_last = Some(now);
        }
        if self.machine() {
            self.machine_last = Some(now);
        }
    }

    /// How long idle counts as, from the last input, for the screens (and
    /// the idle lock) and for sleep: no longer than since the last hold of
    /// that kind.
    pub fn idle(&self, last_input: Instant, locked: bool) -> (Duration, Duration) {
        let since = |held: Option<Instant>| {
            let input = last_input.elapsed();
            held.map_or(input, |t| input.min(t.elapsed()))
        };
        let screens = if locked {
            last_input.elapsed()
        } else if self.screens() {
            Duration::ZERO
        } else {
            since(self.screens_last)
        };
        let sleep = if self.machine() { Duration::ZERO } else { since(self.machine_last) };
        (screens, sleep)
    }

    /// Lines for `vctl energy` and Settings: "screens Navigate: playing a video".
    pub fn describe(&self) -> Vec<String> {
        self.counted()
            .map(|h| format!("{} {}: {}", if h.screens { "screens" } else { "machine" }, h.app, h.why))
            .collect()
    }
}

impl Energy {
    pub fn new() -> Self {
        Energy {
            config: load(),
            last_input: Instant::now(),
            screens_off: false,
            slept: false,
            on_battery: Arc::new(AtomicBool::new(false)),
            percent: Arc::new(AtomicU8::new(crate::low_battery::NO_BATTERY)),
            was_on_battery: false,
            lid_closed: Arc::new(AtomicBool::new(false)),
            lid_since: None,
            lid_asked: 0,
            holds: Holds::default(),
            lid_asked_at: None,
        }
    }
}

/// `[energy]` from desktop.toml (missing file or table: everything off).
pub fn load() -> Config {
    Some(crate::wallpaper::desktop_text()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn parse(text: &str) -> Config {
    let table = text
        .parse::<toml::Table>()
        .ok()
        .and_then(|t| t.get("energy").and_then(|e| e.as_table()).cloned())
        .unwrap_or_default();
    let read = |t: &toml::Table, k: &str| {
        t.get(k)
            .and_then(|v| v.as_integer().or_else(|| v.as_float().map(|f| f.round() as i64)))
            .map(|v| Duration::from_secs(v.clamp(0, 24 * 60) as u64 * 60))
    };
    let battery = table.get("battery").and_then(|b| b.as_table()).cloned().unwrap_or_default();
    let lock = text
        .parse::<toml::Table>()
        .ok()
        .and_then(|t| t.get("lock").and_then(|e| e.as_table()).cloned())
        .unwrap_or_default();
    let on = |k: &str| lock.get(k).and_then(|v| v.as_bool()).unwrap_or(true);
    Config {
        lock_on_screens_off: on("screens-off"),
        lock_grace: Duration::from_secs(
            lock.get("grace").and_then(|v| v.as_integer()).unwrap_or(0).clamp(0, 300) as u64
        ),
        lock_after: read(&lock, "after").unwrap_or_default(),
        lock_before_sleep: on("before-sleep"),
        screens_off: read(&table, "screens-off").unwrap_or_default(),
        sleep: read(&table, "sleep").unwrap_or_default(),
        sleep_command: table
            .get("sleep-command")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        battery_screens_off: read(&battery, "screens-off"),
        battery_sleep: read(&battery, "sleep"),
        lid_sleep: table.get("lid").and_then(|v| v.as_str()).map(str::trim) != Some("nothing"),
    }
}

/// Whether a machine in this state should not be awake: its lid shut, no
/// screen lit but its own, nobody viewing it remotely, and the rule on.
pub fn lid_wants_sleep(on: bool, lid_closed: bool, other_screens: usize, remote_views: usize) -> bool {
    on && lid_closed && other_screens == 0 && remote_views == 0
}

/// How long to be awake with the lid shut before the next asking: LID_GRACE,
/// doubled for each asking in a row that left the machine awake, to LID_WAIT_MOST.
/// Whether the machine slept between an asking and now: `awake` on the clock
/// that stands still in sleep, `wall` on the one that does not. A second's
/// slack for the two being read apart; a sleep is never that short.
pub fn slept_between(awake: Duration, wall: Duration) -> bool {
    wall > awake + Duration::from_secs(1)
}

pub fn lid_wait(asked: u32) -> Duration {
    LID_GRACE.saturating_mul(1 << asked.min(8)).min(LID_WAIT_MOST)
}

/// Read battery or mains every 30 s; a machine with no battery is read once.
/// The lid is read once, before the first of its events: a server started
/// with it shut (a session begun over the network, a restart) knows.
fn follow_power(flag: Arc<AtomicBool>, percent: Arc<AtomicU8>, lid: Arc<AtomicBool>) {
    if vergence_power::lid_closed() == Some(true) {
        lid.store(true, Ordering::Relaxed);
    }
    loop {
        let p = vergence_power::power();
        flag.store(p.on_battery(), Ordering::Relaxed);
        let charge = p.batteries.first().and_then(|b| b.percent);
        percent.store(charge.unwrap_or(crate::low_battery::NO_BATTERY), Ordering::Relaxed);
        if p.batteries.is_empty() && p.on_mains.is_none_or(|m| m) {
            return;
        }
        std::thread::sleep(Duration::from_secs(30));
    }
}

/// The command that puts this machine to sleep when none is configured.
pub fn default_sleep_command() -> &'static str {
    if std::path::Path::new("/run/systemd/system").is_dir() { "systemctl suspend" } else { "sudo -n zzz" }
}

impl Server {
    /// The holds as the bus tells them (Topic::Holds).
    pub fn bus_holds(&self) -> vergence_protocol::bus::ServerMsg {
        let holds = self
            .energy
            .holds
            .counted()
            .map(|h| vergence_protocol::bus::HoldInfo { screens: h.screens, app: h.app.clone(), why: h.why.clone() })
            .collect();
        vergence_protocol::bus::ServerMsg::Holds { serial: 0, holds }
    }

    /// Holds of windows that are gone end; and if anything changed, the
    /// programs that follow them (Settings > Energy) are told.
    pub fn holds_changed(&mut self) {
        let natives = &self.natives;
        self.energy.holds.retain(|h| match h {
            Holder::Window { client, window } => natives.contains_key(&(*client, *window)),
            Holder::Dbus { .. } | Holder::Measure { .. } | Holder::Transfers => true,
        });
        if !std::mem::take(&mut self.energy.holds.dirty) {
            return;
        }
        let ids = self.bus_subscribers(vergence_protocol::bus::Topic::Holds);
        if ids.is_empty() {
            return;
        }
        let m = self.bus_holds();
        for id in ids {
            self.bus_send(id, m.clone());
        }
    }

    /// Check the idle clock every second (the DRM session only).
    pub fn start_energy(&mut self) {
        let res = self.loop_handle.insert_marked(Timer::from_duration(Duration::from_secs(1)), |_, _, state| {
            state.energy_tick();
            TimeoutAction::ToDuration(Duration::from_secs(1))
        });
        if let Err(e) = res {
            tracing::warn!("energy: {e}");
        }
        let flag = self.energy.on_battery.clone();
        let lid = self.energy.lid_closed.clone();
        let percent = self.energy.percent.clone();
        if let Err(e) =
            std::thread::Builder::new().name("energy-power".into()).spawn(move || follow_power(flag, percent, lid))
        {
            tracing::warn!("energy: can't follow the power: {e}");
        }
        log_config(&self.energy.config);
    }

    /// desktop.toml changed: new times apply from the current idle clock.
    pub fn energy_reload(&mut self) {
        let new = load();
        if new != self.energy.config {
            log_config(&new);
            self.energy.config = new;
        }
    }

    /// Input arrived. Returns true when it woke the screens (the caller swallows a
    /// key or button that only did that).
    pub fn energy_activity(&mut self) -> bool {
        self.energy.last_input = Instant::now();
        self.energy.slept = false;
        if !self.energy.screens_off {
            return false;
        }
        self.energy.screens_off = false;
        tracing::info!("energy: input; screens on");
        crate::drm::screens_on(self);
        true
    }

    /// The lid moved (input.rs). Opening it is a person at the machine: the
    /// caller counts it as input, which brings the screens back.
    pub fn energy_lid(&mut self, closed: bool) {
        tracing::info!("energy: the lid is {}", if closed { "shut" } else { "open" });
        self.energy.lid_closed.store(closed, Ordering::Relaxed);
        if !closed {
            self.energy.lid_since = None;
            self.energy.lid_asked = 0;
            self.energy.lid_asked_at = None;
            // vdm gives back the waking it took from what woke the machine
            // with the lid shut (wakers.rs). Told at every opening: it is the
            // one that knows whether anything was taken. Not on the frame.
            if std::env::args().any(|a| a == "--drm") {
                std::thread::spawn(|| {
                    if let Err(e) = vergence_dm::power::tell_lid_open()
                        && e != "not understood"
                    {
                        tracing::debug!("energy: vdm was not told the lid opened: {e}");
                    }
                });
            }
        }
    }

    /// Awake with the lid shut and no other screen: asked to sleep once
    /// lid_wait has passed awake (see the top of this file).
    fn energy_lid_tick(&mut self, c: &Config) {
        let closed = self.energy.lid_closed.load(Ordering::Relaxed);
        let others = crate::drm::other_screens(self);
        if !lid_wants_sleep(c.lid_sleep, closed, others, crate::drm::remote_count(self)) {
            self.energy.lid_since = None;
            self.energy.lid_asked = 0;
            self.energy.lid_asked_at = None;
            return;
        }
        // The last asking put it to sleep, and something has woken it again:
        // not a machine that cannot sleep, so no longer wait than the first.
        if let Some((awake, wall)) = self.energy.lid_asked_at
            && slept_between(awake.elapsed(), wall.elapsed().unwrap_or_default())
        {
            self.energy.lid_asked = 0;
            self.energy.lid_asked_at = None;
        }
        let since = *self.energy.lid_since.get_or_insert_with(Instant::now);
        if since.elapsed() < lid_wait(self.energy.lid_asked) {
            return;
        }
        self.energy.lid_since = Some(Instant::now());
        self.energy.lid_asked = self.energy.lid_asked.saturating_add(1);
        self.energy.lid_asked_at = Some((Instant::now(), SystemTime::now()));
        tracing::info!("energy: awake with the lid shut and no other screen; sleep");
        self.energy_sleep(c, true);
    }

    /// Put the machine to sleep: locked first if the settings say so, the
    /// screens off, then vdm (or the settings' own command). `for_lid`: the
    /// thread looks at the lid once more before asking, and if the system
    /// says it is open (an opening that reached nobody as an event) only
    /// notes that, so a machine someone is at is never put to sleep under them.
    pub fn energy_sleep(&mut self, c: &Config, for_lid: bool) {
        if c.lock_before_sleep {
            self.lock_for_idle("sleep");
        }
        // No command of the user's: vdm (root, already locking every session
        // before sleep), so a new account's machine sleeps with no sudoers line.
        let through_vdm = c.sleep_command.is_empty();
        let cmd = sleep_command(c).to_string();
        tracing::info!("energy: sleep: {}", if through_vdm { "through vdm" } else { cmd.as_str() });
        if !self.energy.screens_off {
            self.energy.screens_off = true;
            crate::drm::screens_off(self);
            self.input_screens_off();
        }
        let lid = self.energy.lid_closed.clone();
        // The command may block until the machine wakes (zzz does); its
        // result is only logged, the wake comes through input like any other.
        // In a session of its own, with no terminal (review C6; elevation
        // review, finding 5: started from the console's session, it could
        // register with vdm as if it were the server).
        std::thread::spawn(move || {
            if for_lid && vergence_power::lid_closed() == Some(false) {
                lid.store(false, Ordering::Relaxed);
                return tracing::info!("energy: the lid is open after all; not put to sleep");
            }
            if through_vdm {
                // vdm starts the system's command and answers at once. For the
                // lid it first takes the waking from whatever woke the machine
                // (vergence-dm's wakers.rs).
                let asked = if for_lid {
                    vergence_dm::power::ask_lid_sleep()
                } else {
                    vergence_dm::power::ask(vergence_dm::power::Power::Sleep)
                };
                match asked {
                    Ok(()) => return tracing::info!("energy: vdm puts the machine to sleep"),
                    Err(e) => tracing::warn!("energy: vdm could not ({e}); trying {cmd}"),
                }
            }
            let mut c = std::process::Command::new("sh");
            c.args(["-c", &cmd]).stdin(std::process::Stdio::null());
            crate::no_terminal(&mut c);
            let res = c.output();
            match res {
                Ok(o) if o.status.success() => tracing::info!("energy: back from sleep ({cmd})"),
                Ok(o) => {
                    tracing::warn!("energy: {cmd}: {} {}", o.status, String::from_utf8_lossy(&o.stderr).trim())
                }
                Err(e) => tracing::warn!("energy: {cmd}: {e}"),
            }
        });
    }

    fn energy_tick(&mut self) {
        if self.energy.last_input.elapsed() < Duration::from_secs(2) {
            self.lock.passwords.away = false;
        }
        self.passwords_tell();
        if self.backend.is_none() || self.session.as_ref().is_some_and(|s| !s.is_active()) {
            return;
        }
        // Only the session on the real monitors: a headless one (tests, its
        // screens in memory) must never turn screens off, lock, or put the
        // machine to sleep (headless milestone 1).
        if !std::env::args().any(|a| a == "--drm") {
            return;
        }
        // Holds of windows that are gone end (D-Bus ones end in inhibit.rs).
        self.holds_changed();
        self.energy.holds.touch();
        let (idle, idle_sleep) = self.energy.holds.idle(self.energy.last_input, self.lock.on);
        let c = self.energy.config.clone();
        let battery = self.energy.on_battery.load(Ordering::Relaxed);
        if battery != self.energy.was_on_battery {
            self.energy.was_on_battery = battery;
            let (off, sleep) = c.times(battery);
            tracing::info!(
                "energy: on {}; screens off after {}, sleep after {}",
                if battery { "battery" } else { "power" },
                minutes(off),
                minutes(sleep)
            );
        }
        let (screens_off, sleep) = c.times(battery);
        // [lock] after: locked after this long with no input, screens on or off.
        if !c.lock_after.is_zero() && idle >= c.lock_after && !self.lock.on {
            self.lock_for_idle("no input for the lock's time");
        }
        // The grace after the screens went off has passed with no input: locked.
        if c.lock_on_screens_off
            && !c.lock_grace.is_zero()
            && self.energy.screens_off
            && !screens_off.is_zero()
            && idle >= screens_off + c.lock_grace
            && !self.lock.on
        {
            self.lock_for_idle("the screens went off, and the grace passed");
        }
        // At the lock screen: dark again soon (LOCKED_SCREENS_OFF).
        let screens_off_now = if self.lock.on {
            if screens_off.is_zero() { LOCKED_SCREENS_OFF } else { screens_off.min(LOCKED_SCREENS_OFF) }
        } else {
            screens_off
        };
        if !screens_off_now.is_zero() && !self.energy.screens_off && idle >= screens_off_now {
            tracing::info!(
                "energy: no input for {}{}; screens off",
                minutes(idle),
                if self.lock.on { " at the lock screen" } else { "" }
            );
            // Locked first (VDM milestone 1): the screens come back to the lock;
            // or, with a grace set, once it has passed (below).
            if c.lock_on_screens_off && c.lock_grace.is_zero() {
                self.lock_for_idle("the screens went off");
            }
            self.energy.screens_off = true;
            crate::drm::screens_off(self);
            self.input_screens_off();
        }
        // The login screen does not put the machine to sleep itself (vdm, step 6).
        // Not while someone views it remotely (remote milestone 1): sleep would
        // cut them off mid-session; the screens may still go off.
        if !sleep.is_zero()
            && !self.energy.slept
            && idle_sleep >= sleep
            && !crate::greeter()
            && crate::drm::remote_count(self) == 0
        {
            self.energy.slept = true;
            tracing::info!("energy: no input for {}", minutes(idle_sleep));
            self.energy_sleep(&c, false);
        }
        self.energy_lid_tick(&c);
        self.low_battery_tick(battery, self.energy.percent.load(Ordering::Relaxed));
    }
}

fn log_config(c: &Config) {
    let (boff, bsleep) = c.times(true);
    tracing::info!(
        "energy: on power screens off after {}, sleep after {}; on battery {}, {} ({})",
        minutes(c.screens_off),
        minutes(c.sleep),
        minutes(boff),
        minutes(bsleep),
        if c.sleep_command.is_empty() { "through vdm" } else { c.sleep_command.as_str() }
    );
}

fn sleep_command(c: &Config) -> &str {
    if c.sleep_command.is_empty() { default_sleep_command() } else { &c.sleep_command }
}

fn minutes(d: Duration) -> String {
    if d.is_zero() {
        return "never".into();
    }
    let m = d.as_secs() / 60;
    if m >= 60 && m % 60 == 0 { format!("{} h", m / 60) } else { format!("{m} min") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_table() {
        let c = parse("[energy]\nscreens-off = 15\nsleep = 90\nsleep-command = \" systemctl suspend \"\n");
        assert_eq!(c.screens_off, Duration::from_secs(15 * 60));
        assert_eq!(c.sleep, Duration::from_secs(90 * 60));
        assert_eq!(c.sleep_command, "systemctl suspend");
        assert_eq!(minutes(c.sleep), "90 min");
        assert_eq!(minutes(Duration::from_secs(7200)), "2 h");
    }

    #[test]
    fn missing_or_odd_values_mean_never() {
        assert_eq!(parse(""), Config::default());
        assert_eq!(parse("[wallpaper]\nmode = \"fill\"\n"), Config::default());
        let c = parse("[energy]\nscreens-off = -5\nsleep = 100000\n");
        assert_eq!(c.screens_off, Duration::ZERO);
        assert_eq!(c.sleep, Duration::from_secs(24 * 3600));
        assert_eq!(minutes(Duration::ZERO), "never");
        assert!(!default_sleep_command().is_empty());
    }

    #[test]
    fn the_lid_rule_is_on_unless_turned_off() {
        assert!(parse("").lid_sleep);
        assert!(parse("[energy]\nlid = \"sleep\"\n").lid_sleep);
        assert!(!parse("[energy]\nlid = \"nothing\"\n").lid_sleep);
        // Anything else is not a way to turn it off.
        assert!(parse("[energy]\nlid = \"off\"\n").lid_sleep);
    }

    #[test]
    fn a_shut_lid_with_no_other_screen_wants_sleep() {
        assert!(lid_wants_sleep(true, true, 0, 0));
        // Open; another screen lit (the lid shut at a desk); viewed remotely; turned off.
        assert!(!lid_wants_sleep(true, false, 0, 0));
        assert!(!lid_wants_sleep(true, true, 1, 0));
        assert!(!lid_wants_sleep(true, true, 0, 1));
        assert!(!lid_wants_sleep(false, true, 0, 0));
    }

    #[test]
    fn each_asking_in_a_row_waits_longer() {
        assert_eq!(lid_wait(0), LID_GRACE);
        assert_eq!(lid_wait(1), LID_GRACE * 2);
        assert_eq!(lid_wait(2), LID_GRACE * 4);
        assert_eq!(lid_wait(4), LID_WAIT_MOST);
        assert_eq!(lid_wait(u32::MAX), LID_WAIT_MOST);
    }

    #[test]
    fn a_sleep_shows_as_the_wall_clock_running_ahead() {
        let s = Duration::from_secs;
        // Asked, asleep within a second, woken 8 s later and looked at 2 s after that.
        assert!(slept_between(s(2), s(10)));
        // Asked and still awake 20 s later: both clocks agree.
        assert!(!slept_between(s(20), s(20)));
        assert!(!slept_between(s(20), Duration::from_millis(20_400)));
        // The wall clock set back meanwhile is not a sleep.
        assert!(!slept_between(s(20), s(0)));
    }

    #[test]
    fn battery_times_fall_back_to_power() {
        let c = parse("[energy]\nscreens-off = 15\nsleep = 60\n");
        assert_eq!(c.times(true), c.times(false));
        let c = parse("[energy]\nscreens-off = 15\nsleep = 60\n[energy.battery]\nscreens-off = 5\n");
        assert_eq!(c.times(false), (Duration::from_secs(900), Duration::from_secs(3600)));
        assert_eq!(c.times(true), (Duration::from_secs(300), Duration::from_secs(3600)));
        let c = parse("[energy]\nsleep = 60\n[energy.battery]\nsleep = 0\n");
        assert_eq!(c.times(true).1, Duration::ZERO);
    }

    #[test]
    fn on_battery_from_mains_or_discharging() {
        use vergence_power::{Battery, Power, State};
        let bat = |state| Battery { state, ..Default::default() };
        assert!((Power { on_mains: Some(false), batteries: vec![] }).on_battery());
        assert!(!(Power { on_mains: Some(true), batteries: vec![bat(State::Discharging)] }).on_battery());
        assert!((Power { on_mains: None, batteries: vec![bat(State::Discharging)] }).on_battery());
        assert!(!(Power { on_mains: None, batteries: vec![bat(State::Charging)] }).on_battery());
        assert!(!(Power::default()).on_battery());
    }
}

#[cfg(test)]
mod hold_tests {
    use super::*;

    fn video() -> Hold {
        Hold { screens: true, app: "Navigate".into(), why: "playing a video".into(), app_pids: Vec::new() }
    }

    fn sound() -> Hold {
        Hold { screens: false, app: "AlbumWall".into(), why: "playing".into(), app_pids: Vec::new() }
    }

    fn ago(s: u64) -> Instant {
        Instant::now() - Duration::from_secs(s)
    }

    #[test]
    fn no_hold_counts_input_only() {
        let h = Holds::default();
        let (screens, sleep) = h.idle(ago(600), false);
        assert!(screens >= Duration::from_secs(600) && sleep >= Duration::from_secs(600));
    }

    #[test]
    fn a_screens_hold_stops_both_clocks() {
        let mut h = Holds::default();
        h.set(Holder::Window { client: 1, window: 1 }, Some(video()));
        let (screens, sleep) = h.idle(ago(600), false);
        assert!(screens < Duration::from_secs(1) && sleep < Duration::from_secs(1));
        assert_eq!(h.describe(), vec!["screens Navigate: playing a video".to_string()]);
    }

    #[test]
    fn a_machine_hold_stops_only_sleep() {
        let mut h = Holds::default();
        h.set(Holder::Dbus { connection: ":1.4".into(), cookie: 7 }, Some(sound()));
        let (screens, sleep) = h.idle(ago(600), false);
        assert!(screens >= Duration::from_secs(600));
        assert!(sleep < Duration::from_secs(1));
    }

    #[test]
    fn at_the_lock_screen_only_the_machine_counts() {
        let mut h = Holds::default();
        h.set(Holder::Window { client: 1, window: 1 }, Some(video()));
        let (screens, sleep) = h.idle(ago(600), true);
        assert!(screens >= Duration::from_secs(600));
        assert!(sleep < Duration::from_secs(1));
    }

    #[test]
    fn the_clock_restarts_when_the_last_hold_ends() {
        let mut h = Holds::default();
        let w = Holder::Window { client: 1, window: 1 };
        h.set(w.clone(), Some(video()));
        h.set(w, None);
        assert!(h.now.is_empty());
        let (screens, _) = h.idle(ago(600), false);
        assert!(screens < Duration::from_secs(1), "counted from the hold's end, not the last input");
    }

    #[test]
    fn retain_ends_holds_of_windows_gone() {
        let mut h = Holds::default();
        h.set(Holder::Window { client: 1, window: 1 }, Some(video()));
        h.set(Holder::Window { client: 2, window: 1 }, Some(sound()));
        h.retain(|k| matches!(k, Holder::Window { client: 2, .. }));
        assert!(!h.screens() && h.machine());
    }

    /// WebKit's own D-Bus hold (through its sandbox proxy) beside Navigate's.
    fn proxied(app_pids: &[u32]) -> Hold {
        Hold {
            screens: true,
            app: "Navigate".into(),
            why: "com.apple.WebCore: HTMLMediaElement playback".into(),
            app_pids: app_pids.to_vec(),
        }
    }

    #[test]
    fn an_apps_own_hold_stands_for_its_childrens_dbus_holds() {
        let mut h = Holds::default();
        let window = Holder::Window { client: 1, window: 1 };
        h.set(window.clone(), Some(Hold { app_pids: vec![100], ..video() }));
        // The web service (101, an app of its own) between them.
        h.set(Holder::Dbus { connection: ":1.9".into(), cookie: 1 }, Some(proxied(&[101, 100])));
        assert_eq!(h.describe(), vec!["screens Navigate: playing a video".to_string()]);
        // The app's judgment wins: sound holds the machine only, though
        // WebKit asked for the screens.
        h.set(window.clone(), Some(Hold { app_pids: vec![100], ..sound() }));
        assert!(!h.screens() && h.machine());
        assert_eq!(h.describe().len(), 1);
        // With the app holding nothing, the child's hold counts again.
        h.set(window, None);
        assert!(h.screens());
        assert_eq!(h.describe(), vec!["screens Navigate: com.apple.WebCore: HTMLMediaElement playback".to_string()]);
    }

    #[test]
    fn another_apps_hold_hides_nothing() {
        let mut h = Holds::default();
        h.set(Holder::Window { client: 1, window: 1 }, Some(Hold { app_pids: vec![100], ..sound() }));
        h.set(Holder::Dbus { connection: ":1.9".into(), cookie: 1 }, Some(proxied(&[200])));
        h.set(Holder::Dbus { connection: ":1.10".into(), cookie: 2 }, Some(proxied(&[])));
        assert!(h.screens());
        assert_eq!(h.describe().len(), 3);
    }
}
