//! vergence-calibrate: a screen's brightness and white set with a meter, what
//! it then shows measured and kept as a color profile, and its colors
//! corrected by it from then on.
//!
//!   vergence-calibrate                    the screen the meter is on: all of it, and checked
//!   vergence-calibrate set                only its brightness and white set
//!   vergence-calibrate profile            only measured, as it is
//!   vergence-calibrate check              what it shows, corrected
//!   vergence-calibrate drift              whether it still shows what it did when it was calibrated, in seconds
//!   vergence-calibrate on|off SCREEN      corrected or as it is, to compare
//!   vergence-calibrate remove SCREEN      its profile gone, its monitor as it was before the first time
//!   vergence-calibrate find               which screen that is
//!   vergence-calibrate measure RRGGBB...  the light of these colors on it
//!   vergence-calibrate corrected RRGGBB... the same, its colors corrected
//!   vergence-calibrate show SCREEN RRGGBB one color on a screen, until Escape or Ctrl+C
//!   vergence-calibrate controls SCREEN    what its monitor lets be set
//!   vergence-calibrate turn SCREEN CONTROL VALUE  one of those set
//!
//! The meter reads a screen's colors right only if it knows what its light is
//! made of. That is guessed from what the monitor says of itself; a last word
//! `light=white`, `light=fluoride`, `light=dots` or `light=unknown` says it.
//!
//! `screen=DP-1` says which screen it is to be: with the meter on another,
//! nothing is done. `--told` is for a program that runs this one (Settings):
//! where it is comes as lines that begin with @ (`@measuring 60 119`, and
//! `@done` or `@failed` and why at the end), and it stops once its input ends.
//! `drift` says which screen it was (`@on DP-1`) and what it found: `@drift`,
//! then `held`, `moved` or `none` (never calibrated), then a sentence.
//!
//! Escape, or Ctrl+C here, stops it at any time: the monitor is then put
//! back as it was.

use std::ffi::{c_int, c_short, c_ulong};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use vergence_calibrate::{
    Desk, Rgb, Stop, WHITE, adjust, color, drift, find, first, icc, patches, report, screen::Screen, screen::Seen,
};
use vergence_color::{Drift, Facts, Off, Panel};
use vergence_dm::brightness;
use vergence_dm::monitor::{self, At, Knob};
use vergence_edid::{Edid, MadeIn};
use vergence_meter::{Meter, hid, lights::Light, sensors::Sensors, sensors::Xyz, unlock};
use vergence_protocol::Client;
use vergence_protocol::bus::{ClientMsg, ServerMsg};

/// How long the server has to show a color: ages, for a screen that is on.
const SHOWN_WITHIN: Duration = Duration::from_secs(5);
/// A panel's own time to change after the frame is sent.
const PANEL: Duration = Duration::from_millis(200);
/// A monitor's time to do what it is told over DDC/CI.
const MONITOR: Duration = Duration::from_millis(400);
/// And to change its color preset, dark for a moment meanwhile on some.
const PRESET: Duration = Duration::from_millis(1500);

/// How often Ctrl+C was pressed.
static STOPPED: AtomicU32 = AtomicU32::new(0);
/// Another program listens (`--told`).
static TOLD: AtomicBool = AtomicBool::new(false);

/// A line printed. Whoever read it may be gone: the monitor is still to be put
/// back, so that is no reason to end, as println! would.
macro_rules! say {
    ($($what:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), $($what)*);
    }};
}

/// Where it is, for a program that listens.
fn tell(what: std::fmt::Arguments) {
    if TOLD.load(Ordering::SeqCst) {
        say!("@{what}");
    }
}

unsafe extern "C" {
    fn signal(signum: c_int, handler: usize) -> usize;
    fn poll(fds: *mut PollFd, n: c_ulong, timeout: c_int) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

extern "C" fn on_stop(_: c_int) {
    // Only this: little else may be done in a signal's handler.
    STOPPED.fetch_add(1, Ordering::SeqCst);
}

fn stopped() -> Result<(), Stop> {
    if STOPPED.load(Ordering::SeqCst) > 0 { Err("stopped".into()) } else { Ok(()) }
}

/// The server, filling screens.
struct Screens {
    bus: Client,
}

impl Screens {
    fn open() -> Result<Self, Stop> {
        let bus = Client::connect("vergence-calibrate").map_err(|e| e.to_string())?;
        if !bus.speaks(75) {
            return Err("this session is older than the program: log out and in again".into());
        }
        Ok(Screens { bus })
    }

    /// The screens: connector, identity, and make and model.
    fn all(&mut self) -> Result<Vec<(String, String, String)>, Stop> {
        match self.bus.request(|serial| ClientMsg::GetOutputs { serial }).map_err(|e| e.to_string())? {
            ServerMsg::Outputs { outputs, .. } => {
                Ok(outputs.into_iter().map(|o| (o.name, o.id, o.description)).collect())
            }
            other => Err(format!("an answer to something else: {other:?}")),
        }
    }

    /// What has come from the server by `until`, waited for a little at a
    /// time so that Ctrl+C is heard.
    fn next(&mut self, until: Option<Instant>) -> Result<Option<ServerMsg>, Stop> {
        loop {
            stopped()?;
            if let Some(m) = self.bus.try_event().map_err(|e| e.to_string())? {
                return Ok(Some(m));
            }
            // Time up: what has come already is still read, but not waited for.
            let over = until.is_some_and(|t| Instant::now() >= t);
            const POLLIN: c_short = 1;
            let mut p = PollFd { fd: self.bus.raw_fd(), events: POLLIN, revents: 0 };
            // SAFETY: one valid pollfd, for the length of the call.
            if unsafe { poll(&mut p, 1, if over { 0 } else { 100 }) } > 0 {
                if !self.bus.read_ready().map_err(|e| e.to_string())? {
                    return Err("the session ended".into());
                }
            } else if over {
                return Ok(None);
            }
        }
    }

    /// Fills a screen, and returns once it shows.
    fn fill(&mut self, screen: &str, color: Rgb) -> Result<(), Stop> {
        // Escape since the last color, while the monitor was being set: asking
        // for another would fill the screen again, and Escape be needed twice.
        self.still_ours()?;
        let serial = self.bus.next_serial();
        let ask = ClientMsg::Measure { serial, screen: screen.into(), color: Some(color) };
        self.bus.send(&ask).map_err(|e| e.to_string())?;
        let until = Instant::now() + SHOWN_WITHIN;
        loop {
            match self.next(Some(until))? {
                Some(ServerMsg::Done { serial: s }) if s == serial => return Ok(()),
                Some(ServerMsg::Error { serial: s, message, .. }) if s == serial => return Err(message),
                Some(ServerMsg::MeasureEnded { why, .. }) => return Err(why),
                Some(_) => {}
                None => return Err(format!("{screen} did not show the color")),
            }
        }
    }

    /// Every screen shows the desktop again, whatever filled it. One that
    /// cannot be given back now is when this program ends.
    fn give_back(&mut self) {
        for (screen, ..) in self.all().unwrap_or_default() {
            let _ = self.bus.request(|serial| ClientMsg::Measure { serial, screen, color: None });
        }
    }

    /// A screen's colors corrected by its profile, or not (`ClientMsg::Correct`).
    fn correct(&mut self, screen: &str, on: bool, filled: bool) -> Result<(), Stop> {
        if !self.bus.speaks(76) {
            return Err("this session is older than the program and corrects no colors: log out and in again".into());
        }
        match self.bus.request(|serial| ClientMsg::Correct { serial, screen: screen.into(), on, filled }) {
            Ok(ServerMsg::Done { .. }) => Ok(()),
            Ok(ServerMsg::Error { message, .. }) => Err(message),
            Ok(other) => Err(format!("an answer to something else: {other:?}")),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Said where the screen may still be warming up; it is measured all the same.
    fn warm(&mut self, screen: &str) {
        if !self.bus.speaks(77) {
            return;
        }
        let answer = self.bus.request(|serial| ClientMsg::LitFor { serial, screen: screen.into() });
        if let Ok(ServerMsg::LitFor { seconds, .. }) = answer
            && let Some(words) = vergence_color::warming(Duration::from_secs(seconds.into()))
        {
            say!("{words}");
        }
    }

    /// Whether a screen was taken back meanwhile (Escape), without waiting.
    fn still_ours(&mut self) -> Result<(), Stop> {
        while let Some(m) = self.next(Some(Instant::now()))? {
            if let ServerMsg::MeasureEnded { why, .. } = m {
                return Err(why);
            }
        }
        Ok(())
    }
}

/// The meter, unlocked and ready.
struct Eye {
    meter: Meter<hid::Hid>,
    sensors: Sensors,
    /// The screen's kind of light, in words.
    light: &'static str,
}

impl Eye {
    fn open() -> Result<Self, Stop> {
        let open = || -> Result<Meter<hid::Hid>, Stop> {
            let path = hid::found().into_iter().next().ok_or("no meter is plugged in")?;
            Ok(Meter::new(hid::Hid::open(&path).map_err(|e| format!("the meter cannot be opened: {e}"))?))
        };
        let mut meter = open()?;
        if meter.locked().map_err(|e| e.to_string())? {
            drop(meter);
            say!("Unlocking the meter...");
            unlock::with_argyll().map_err(|e| match e {
                vergence_meter::MeterError::Io(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    "the meter is locked, and ArgyllCMS, which unlocks it, is not installed. Install it, then try again"
                        .to_string()
                }
                e => format!("the meter is locked, and Argyll's spotread, which unlocks it, cannot run: {e}"),
            })?;
            meter = open()?;
        }
        if meter.dome_over().map_err(|e| e.to_string())? {
            return Err("the white dome is over the meter: swing it out of the way".into());
        }
        let memory = meter.memory().map_err(|e| e.to_string())?.1;
        let sensors = Sensors::from_memory(&memory).map_err(|e| e.to_string())?;
        Ok(Eye { meter, sensors, light: "unknown" })
    }

    /// Suits the readings to a screen's kind of light: the one said, or the
    /// likely one.
    fn suit(&mut self, screen: &str, said: Option<Option<Light>>) {
        let light = said.unwrap_or_else(|| likely(screen));
        let suited = light.filter(|l| self.sensors.suit(&l.spectra()));
        self.light = suited.map_or("unknown, read as an ordinary meter would", Light::name);
        say!("Its light: {}{}.", self.light, if said.is_none() && suited.is_some() { " (likely)" } else { "" });
    }

    fn once(&mut self) -> Result<Xyz, Stop> {
        stopped()?;
        Ok(self.sensors.color(&self.meter.raw().map_err(|e| format!("the meter: {e}"))?))
    }

    /// The light once it holds still: two glances alike, then a reading.
    fn settled(&mut self) -> Result<Xyz, Stop> {
        let mut last = None;
        for _ in 0..12 {
            stopped()?;
            let now = self.meter.glance().map_err(|e| format!("the meter: {e}"))?;
            // Pulses come whole: a few more or less are none.
            let alike = |was: [u32; 3]| was.iter().zip(now).all(|(a, b)| a.abs_diff(b) <= 3 + b / 100);
            if last.is_some_and(alike) {
                return self.once();
            }
            last = Some(now);
        }
        Err("the light does not hold still: is the meter flat on the screen?".into())
    }
}

/// A screen's likely light, from its monitor's EDID where the system gives it.
fn likely(screen: &str) -> Option<Light> {
    let made = |bytes: Vec<u8>| {
        let edid = Edid::parse(&bytes).ok()?;
        let (MadeIn::Week { year, .. } | MadeIn::ModelYear(year)) = edid.made;
        Light::likely(edid.primaries, year)
    };
    // One folder a connector: card1-DP-1.
    let cards = std::fs::read_dir("/sys/class/drm").ok()?;
    let folder = cards.flatten().find(|e| {
        let name = e.file_name();
        name.to_str().and_then(|n| n.split_once('-')).is_some_and(|(_, connector)| connector == screen)
    })?;
    made(std::fs::read(folder.path().join("edid")).ok()?)
}

/// One screen under the meter.
struct Here<'a> {
    screens: &'a mut Screens,
    eye: &'a mut Eye,
    screen: String,
}

impl Desk for Here<'_> {
    fn look(&mut self, color: Rgb) -> Result<Xyz, Stop> {
        self.screens.fill(&self.screen, color)?;
        std::thread::sleep(PANEL);
        let seen = self.eye.settled()?;
        self.screens.still_ours()?;
        Ok(seen)
    }

    fn knobs(&mut self) -> Result<Vec<At>, Stop> {
        Ok(knobs(&self.screen))
    }

    fn turn(&mut self, knob: Knob, value: u16) -> Result<(), Stop> {
        if knob != Knob::Preset {
            say!("  {} {value}", knob.word());
        }
        turn(&self.screen, knob, value)
    }
}

/// A screen's controls: its monitor's, or a built-in panel's backlight. One
/// with none is no error: its picture alone can be corrected.
fn knobs(screen: &str) -> Vec<At> {
    if brightness::is_internal(screen) {
        let panel = brightness::controls().into_iter().find(|c| c.connector == screen);
        let level = panel.and_then(|c| brightness::level(&c));
        return level.map(|l| At { knob: Knob::Brightness, now: l as u16, max: 100 }).into_iter().collect();
    }
    monitor::ask(screen).unwrap_or_else(|why| {
        say!("The monitor's own controls cannot be used: {why}");
        Vec::new()
    })
}

/// The screen's own brightness in percent, as everything else counts it.
fn brightness_now(screen: &str) -> Option<u32> {
    let at = knobs(screen).into_iter().find(|a| a.knob == Knob::Brightness && a.max > 0)?;
    Some((u32::from(at.now) * 100 + u32::from(at.max) / 2) / u32::from(at.max))
}

/// Settings shows a brightness of its own, and would show the old one.
fn tell_brightness(percent: Option<u32>) {
    if let Some(b) = percent {
        tell(format_args!("brightness {b}"));
    }
}

fn turn(screen: &str, knob: Knob, value: u16) -> Result<(), Stop> {
    if brightness::is_internal(screen) {
        brightness::ask(screen, value.into())?;
    } else {
        monitor::ask_set(screen, knob, value)?;
    }
    std::thread::sleep(if knob == Knob::Preset { PRESET } else { MONITOR });
    Ok(())
}

/// A monitor's controls alone, with no meter.
struct Controls<'a>(&'a str);

impl Desk for Controls<'_> {
    fn look(&mut self, _: Rgb) -> Result<Xyz, Stop> {
        Err("there is no meter here".into())
    }

    fn knobs(&mut self) -> Result<Vec<At>, Stop> {
        Ok(knobs(self.0))
    }

    fn turn(&mut self, knob: Knob, value: u16) -> Result<(), Stop> {
        turn(self.0, knob, value)
    }
}

/// The monitor as it was, whatever happened since. The preset first: choosing
/// one may bring its own colors along. Whether all of it was done.
fn put_back(screen: &str, was: &[At]) -> bool {
    let mut was = was.to_vec();
    was.sort_by_key(|a| std::cmp::Reverse(a.knob));
    let mut all = true;
    for a in was {
        let now = knobs(screen).into_iter().find(|n| n.knob == a.knob);
        let done = match now {
            Some(n) if n.now == a.now => Ok(()),
            Some(_) => turn(screen, a.knob, a.now),
            None => Err("the monitor does not answer".into()),
        };
        if let Err(why) = done {
            say!("{} could not be put back to {}: {why}", a.knob.word(), a.now);
            all = false;
        }
    }
    if let Err(why) = adjust::settle(&mut Controls(screen)) {
        say!("The monitor may still change a little: {why}");
        all = false;
    }
    all
}

/// The screen the meter is on: the one `wanted`, if one is.
fn found(screens: &mut Screens, eye: &mut Eye, wanted: Option<&str>) -> Result<String, Stop> {
    tell(format_args!("finding"));
    let screen = found_any(screens, eye)?;
    if wanted.is_none_or(|w| w == screen) {
        return Ok(screen);
    }
    let all = screens.all()?;
    let name =
        all.into_iter().find(|(n, ..)| *n == screen).map(|(n, _, model)| if model.is_empty() { n } else { model });
    Err(format!("the meter is on another screen ({}): hang it on this one", name.unwrap_or(screen)))
}

/// Stopped halfway: the desktop first, for whoever pressed Escape waits for
/// it, then the monitor, which takes some seconds.
fn undo(screens: &mut Screens, screen: &str, was: &[At]) {
    say!("Putting the monitor back as it was.");
    tell(format_args!("restoring"));
    screens.give_back();
    put_back(screen, was);
    tell_brightness(brightness_now(screen));
}

fn found_any(screens: &mut Screens, eye: &mut Eye) -> Result<String, Stop> {
    let names: Vec<String> = screens.all()?.into_iter().map(|(name, ..)| name).collect();
    let mut both = (screens, eye);
    find::find(
        &mut both,
        &names,
        |(s, _), screen, color| s.fill(screen, color),
        |(s, eye)| {
            std::thread::sleep(PANEL);
            s.still_ours()?;
            Ok(eye.settled()?.nits())
        },
    )?
    .ok_or_else(|| "the meter is not on a screen: hang it flat on the glass".into())
}

fn line(seen: &Xyz) -> String {
    let (x, y) = seen.xy().unwrap_or_default();
    format!("{:.2} nits, x {x:.4} y {y:.4}", seen.nits())
}

/// A screen's make and model, and the file its profile is kept in, by the
/// monitor's identity, beside the person's other settings.
fn kept(screens: &mut Screens, screen: &str) -> Result<(String, std::path::PathBuf), Stop> {
    let (name, id, model) = screens.all()?.into_iter().find(|(n, ..)| n == screen).ok_or("the screen went")?;
    let settings = vergence_config::user_path().ok_or("there is no home folder to keep the profile in")?;
    let file = settings.with_file_name("color").join(vergence_color::file_name(&id));
    Ok((if model.is_empty() { name } else { model }, file))
}

/// The colors back up to what they were before the monitor was first
/// calibrated (first.rs); at the first calibration, that kept.
fn from_first(screens: &mut Screens, screen: &str, was: &[At]) -> Result<(), Stop> {
    let file = kept(screens, screen)?.1.with_extension("first");
    let wrong = |e: std::io::Error| format!("{}: {e}", file.display());
    let first = match std::fs::read_to_string(&file) {
        Ok(first) => first,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            vergence_config::write_private(&file, first::words(was).as_bytes()).map_err(wrong)?;
            return Ok(());
        }
        Err(e) => return Err(wrong(e)),
    };
    let up = first::back_up(&first, was);
    for (knob, value) in &up {
        say!("  {} back to {value}, as it was at first", knob.word());
        turn(screen, *knob, *value)?;
    }
    if up.is_empty() { Ok(()) } else { adjust::settle(&mut Controls(screen)) }
}

/// The brightness and white set. What the monitor was at before.
fn set(screens: &mut Screens, eye: &mut Eye, screen: &str) -> Result<Vec<At>, Stop> {
    tell(format_args!("setting"));
    let target = adjust::Target::default();
    let was = knobs(screen);
    for a in &was {
        say!("  {} is at {} of {}", a.knob.word(), a.now, a.max);
    }
    let done = from_first(screens, screen, &was)
        .and_then(|()| adjust::adjust(&mut Here { screens, eye, screen: screen.into() }, target));
    let o = match done {
        Ok(o) => o,
        Err(why) => {
            undo(screens, screen, &was);
            return Err(why);
        }
    };
    say!("White was  {}, {:.4} from D65", line(&o.before), color::apart(&o.before, target.white));
    say!("White is   {}, {:.4} from D65", line(&o.after), color::apart(&o.after, target.white));
    for (what, turned) in [("color", o.color), ("brightness", o.brightness)] {
        let words = match turned {
            adjust::Turned::Done => continue,
            adjust::Turned::AtItsEnd => "goes no further",
            adjust::Turned::Dead => "is held by the monitor (its picture mode, most likely): left as it was",
            adjust::Turned::Missing => "is not the monitor's to set",
        };
        say!("The {what} {words}.");
    }
    Ok(was)
}

/// How many times the colors are begun again where the light changed meanwhile.
const AGAIN: usize = 2;

/// Each of these colors' light. White is looked at again now and then: a
/// meter that slipped or a backlight that changed makes what came before and
/// after it two different screens, so it all starts over.
fn read(screens: &mut Screens, eye: &mut Eye, screen: &str, colors: &[Rgb], doing: &str) -> Result<Vec<Seen>, Stop> {
    say!("Measuring {} colors...", colors.len());
    let mut here = Here { screens, eye, screen: screen.into() };
    for _ in 0..=AGAIN {
        let first = here.look(WHITE)?.nits();
        let mut seen: Vec<Seen> = Vec::with_capacity(colors.len());
        let mut steady = true;
        for (i, c) in colors.iter().enumerate() {
            tell(format_args!("{doing} {i} {}", colors.len()));
            seen.push((*c, here.look(*c)?));
            if (i + 1) % 20 == 0 || i + 1 == colors.len() {
                say!("  {} of {}", i + 1, colors.len());
                steady = report::steady(first, here.look(WHITE)?.nits());
            }
            if !steady {
                say!("The light changed meanwhile (the meter slipped, or the screen dimmed itself): again.");
                break;
            }
        }
        if steady {
            return Ok(seen);
        }
    }
    Err("the light keeps changing: is the meter flat and still, and the monitor's own dimming off?".into())
}

/// What the screen shows, its colors corrected.
fn check(screens: &mut Screens, eye: &mut Eye, screen: &str) -> Result<(), Stop> {
    // Filled first: only a filled screen is checked, and keeps to it.
    screens.fill(screen, WHITE)?;
    screens.correct(screen, true, true)?;
    let seen = read(screens, eye, screen, &patches::some(), "checking")?;
    let (off, words) = report::check(&seen).ok_or("white and black were not measured")?;
    say!("\n{words}");
    let file = kept(screens, screen)?.1.with_extension("facts");
    // None beside a profile from before these were kept: a new one, with what is known.
    let mut facts = std::fs::read_to_string(&file).map(|t| Facts::read(&t)).unwrap_or_default();
    facts.after = Some(Off { mean: off.mean, worst: off.worst });
    vergence_config::write_private(&file, facts.words().as_bytes()).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(())
}

/// A few colors held against the screen's profile.
fn drifted(screens: &mut Screens, eye: &mut Eye, screen: &str, said: Option<Option<Light>>) -> Result<(), Stop> {
    let file = kept(screens, screen)?.1;
    let wrong = |e: std::io::Error| format!("{}: {e}", file.display());
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            const NOT_YET: &str = "It has not been calibrated, so there is nothing to hold it against.";
            say!("{NOT_YET}");
            tell(format_args!("drift none {NOT_YET}"));
            return Ok(());
        }
        Err(e) => return Err(wrong(e)),
    };
    let panel = Panel::read(&bytes).map_err(|why| format!("{}: {why}", file.display()))?;
    let beside = file.with_extension("facts");
    let mut facts = std::fs::read_to_string(&beside).map(|t| Facts::read(&t)).unwrap_or_default();
    // Read as it was read then: another kind of light would look like a change.
    let light = if facts.light.is_empty() { said } else { Some(Light::from_name(&facts.light)) };
    eye.suit(screen, light);
    let was = Some(facts.white).filter(|w| *w > 0.0).or(panel.nits);
    let was = was.ok_or("its profile does not say how bright it was: calibrate it again")?;

    let mut here = Here { screens, eye, screen: screen.into() };
    let seen = drift::COLORS.iter().map(|c| Ok((*c, here.look(*c)?))).collect::<Result<Vec<Seen>, Stop>>()?;
    // The desktop back at once: asking the monitor takes a moment more.
    screens.give_back();
    let (white, off) = drift::compare(&panel, was, facts.black, &seen).ok_or("the screen gave no light")?;
    let level = facts.brightness.zip(brightness_now(screen)).map(|(then, now)| then == now);
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let found = Drift { when, white, was, off, level };
    say!("{}", found.words());
    facts.drift = Some(found);
    vergence_config::write_private(&beside, facts.words().as_bytes()).map_err(wrong)?;
    tell(format_args!("drift {} {}", if found.moved() { "moved" } else { "held" }, found.words()));
    Ok(())
}

/// The screen measured as it is; its profile and report kept, by the
/// monitor's identity, beside the person's other settings.
fn measure(screens: &mut Screens, eye: &mut Eye, screen: &str) -> Result<(), Stop> {
    let (model, file) = kept(screens, screen)?;
    let seen = read(screens, eye, screen, &patches::all(), "measuring")?;
    let is = Screen::from_seen(&seen)?;
    let report = report::Report::of(&is, &seen);
    let words = report.words();
    say!("\n{words}");

    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let profile = icc::profile(&is, &format!("{model}, measured by Vergence"), when);
    let keep = |path: &std::path::Path, bytes: &[u8]| {
        vergence_config::write_private(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    keep(&file, &profile)?;
    let facts = Facts {
        when,
        light: eye.light.into(),
        white: report.nits,
        black: report.black,
        apart: Some(report.white_apart),
        before: Some(Off { mean: report.now.mean, worst: report.now.worst }),
        after: None,
        brightness: brightness_now(screen),
        drift: None,
    };
    keep(&file.with_extension("facts"), facts.words().as_bytes())?;
    tell_brightness(facts.brightness);
    let told = format!("{model}\nIts light: {}\n\n{words}\n{}", eye.light, report::readings(&seen));
    keep(&file.with_extension("txt"), told.as_bytes())?;
    say!("Kept in {}, with a report beside it.", file.display());
    Ok(())
}

/// A switch turned off for the last calibration (Settings' Correct colors) is
/// not one for this.
fn switched_on(id: &str) -> Result<(), Stop> {
    const KEY: &str = "correct-colors";
    let Some(settings) = vergence_config::user_path() else { return Ok(()) };
    // Looked at first: a file with nothing to change is left as it is.
    let now = vergence_config::effective_with(Some(&settings));
    let all = now.get("displays").and_then(|d| d.get("screen")).and_then(|s| s.as_array());
    if !all.is_some_and(|a| a.iter().any(|s| s.get("id").and_then(|i| i.as_str()) == Some(id) && s.get(KEY).is_some()))
    {
        return Ok(());
    }
    let done = vergence_config::change_table(&settings, |t| {
        let all = t.get_mut("displays").and_then(|d| d.get_mut("screen")).and_then(|s| s.as_array_mut());
        for s in all.into_iter().flatten().filter_map(|s| s.as_table_mut()) {
            if s.get("id").and_then(|i| i.as_str()) == Some(id) {
                s.remove(KEY);
            }
        }
    });
    done.map(|_| ())
}

/// The profile gone, and the monitor as it was before it was ever calibrated.
fn remove(screens: &mut Screens, screen: &str) -> Result<(), Stop> {
    let (_, file) = kept(screens, screen)?;
    let gone = |file: &std::path::Path| match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", file.display())),
        _ => Ok(()),
    };
    for file in [file.clone(), file.with_extension("txt"), file.with_extension("facts")] {
        gone(&file)?;
    }
    // Nothing to correct by: the chip is told so. A screen it never corrected says no.
    if let Err(why) = screens.correct(screen, false, false) {
        say!("{why}");
    }
    let first = file.with_extension("first");
    match std::fs::read_to_string(&first) {
        Ok(kept) if put_back(screen, &first::read(&kept)) => {
            tell_brightness(brightness_now(screen));
            gone(&first)
        }
        // Kept, so that it can be tried again.
        Ok(_) => Err("the calibration is removed, but the monitor could not be put back as it was: is it on?".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", first.display())),
    }
}

fn rgb(hex: &str) -> Result<Rgb, Stop> {
    let v = (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok()).flatten();
    let v = v.ok_or_else(|| format!("{hex}: a color is six digits, as ff8000"))?;
    Ok([v >> 16, v >> 8 & 255, v & 255].map(|c| c as u16 * 257))
}

fn run() -> Result<(), Stop> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut said, mut only) = (None, None);
    let mut words: Vec<&str> = Vec::new();
    for a in &args {
        if let Some(word) = a.strip_prefix("light=") {
            let light = Light::from_word(word);
            if light.is_none() && word != "unknown" {
                return Err(format!("{word}: a light is white, fluoride, dots or unknown"));
            }
            said = Some(light);
        } else if let Some(screen) = a.strip_prefix("screen=") {
            only = Some(screen);
        } else if a == "--told" {
            TOLD.store(true, Ordering::SeqCst);
            // Whoever started this closes our input to stop it, or by ending.
            std::thread::spawn(|| {
                let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
                STOPPED.fetch_add(1, Ordering::SeqCst);
            });
        } else {
            words.push(a);
        }
    }
    let args = words;
    match args[..] {
        [] | ["set"] | ["profile"] => {
            let (mut screens, mut eye) = (Screens::open()?, Eye::open()?);
            let screen = found(&mut screens, &mut eye, only)?;
            say!("The meter is on {screen}.");
            screens.warm(&screen);
            eye.suit(&screen, said);
            let was = if args[..] == ["profile"] { Vec::new() } else { set(&mut screens, &mut eye, &screen)? };
            if args[..] == ["set"] {
                say!("A profile measured before this is no longer true: \"vergence-calibrate profile\" makes a new one.");
                return Ok(());
            }
            if let Err(why) = measure(&mut screens, &mut eye, &screen) {
                // The profile there is, if any, is of the monitor as it was.
                if !was.is_empty() {
                    undo(&mut screens, &screen, &was);
                }
                return Err(why);
            }
            let id = screens.all()?.into_iter().find(|(n, ..)| *n == screen).map(|(_, id, _)| id);
            switched_on(&id.unwrap_or_default())?;
            check(&mut screens, &mut eye, &screen)
        }
        ["check"] => {
            let (mut screens, mut eye) = (Screens::open()?, Eye::open()?);
            let screen = found(&mut screens, &mut eye, only)?;
            say!("The meter is on {screen}.");
            eye.suit(&screen, said);
            check(&mut screens, &mut eye, &screen)
        }
        ["drift"] => {
            let (mut screens, mut eye) = (Screens::open()?, Eye::open()?);
            let screen = found(&mut screens, &mut eye, only)?;
            say!("The meter is on {screen}.");
            tell(format_args!("on {screen}"));
            screens.warm(&screen);
            drifted(&mut screens, &mut eye, &screen, said)
        }
        [how @ ("on" | "off"), screen] => Screens::open()?.correct(screen, how == "on", false),
        ["remove", screen] => remove(&mut Screens::open()?, screen),
        ["find"] => {
            say!("{}", found(&mut Screens::open()?, &mut Eye::open()?, None)?);
            Ok(())
        }
        [how @ ("measure" | "corrected"), ref colors @ ..] if !colors.is_empty() => {
            let wanted = colors.iter().map(|c| rgb(c)).collect::<Result<Vec<Rgb>, Stop>>()?;
            let (mut screens, mut eye) = (Screens::open()?, Eye::open()?);
            let screen = found(&mut screens, &mut eye, only)?;
            eye.suit(&screen, said);
            if how == "corrected" {
                screens.fill(&screen, WHITE)?;
                screens.correct(&screen, true, true)?;
            }
            let mut here = Here { screens: &mut screens, eye: &mut eye, screen };
            for (name, c) in colors.iter().zip(wanted) {
                say!("{name}  {}", line(&here.look(c)?));
            }
            Ok(())
        }
        ["show", screen, color] => {
            let color = rgb(color)?;
            let mut screens = Screens::open()?;
            screens.fill(screen, color)?;
            say!("shown");
            loop {
                if let Some(ServerMsg::MeasureEnded { why, .. }) = screens.next(None)? {
                    return Err(why);
                }
            }
        }
        ["turn", screen, knob, value] => {
            let to = Knob::from_word(knob).zip(value.parse().ok());
            let (knob, value) = to.ok_or("a control's name and a number, as \"controls\" lists them")?;
            turn(screen, knob, value)?;
            if matches!(knob, Knob::Red | Knob::Green | Knob::Blue) { adjust::settle(&mut Controls(screen)) } else { Ok(()) }
        }
        ["controls", screen] => {
            for a in knobs(screen) {
                say!("{} {} of {}", a.knob.word(), a.now, a.max);
            }
            Ok(())
        }
        _ => {
            Err("vergence-calibrate [set | profile | check | drift | on SCREEN | off SCREEN | remove SCREEN | find | measure RRGGBB... | corrected RRGGBB... | show SCREEN RRGGBB | controls SCREEN | turn SCREEN CONTROL VALUE] [light=...] [screen=...] [--told]"
                .into())
        }
    }
}

fn main() -> std::process::ExitCode {
    const SIGINT: c_int = 2;
    const SIGTERM: c_int = 15;
    for s in [SIGINT, SIGTERM] {
        // SAFETY: the handler only counts.
        unsafe { signal(s, on_stop as extern "C" fn(c_int) as usize) };
    }
    match run() {
        Ok(()) => {
            tell(format_args!("done"));
            std::process::ExitCode::SUCCESS
        }
        Err(why) => {
            tell(format_args!("failed {}", why.replace('\n', " ")));
            eprintln!("vergence-calibrate: {why}");
            std::process::ExitCode::FAILURE
        }
    }
}
