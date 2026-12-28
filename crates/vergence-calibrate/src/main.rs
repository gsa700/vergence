//! vergence-calibrate: a screen's brightness and white set with a meter, what
//! it then shows measured and kept as a color profile, and its colors
//! corrected by it from then on.
//!
//!   vergence-calibrate                    the screen the meter is on: all of it, and checked
//!   vergence-calibrate set                only its brightness and white set
//!   vergence-calibrate profile            only measured, as it is
//!   vergence-calibrate check              what it shows, corrected
//!   vergence-calibrate on|off SCREEN      corrected or as it is, to compare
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
//! Escape, or Ctrl+C here, stops it at any time: the monitor is then put
//! back as it was.

use std::ffi::{c_int, c_short, c_ulong};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use vergence_calibrate::{
    Desk, Rgb, Stop, WHITE, adjust, color, find, icc, patches, report, screen::Screen, screen::Seen,
};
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
            if until.is_some_and(|t| Instant::now() >= t) {
                return Ok(None);
            }
            const POLLIN: c_short = 1;
            let mut p = PollFd { fd: self.bus.raw_fd(), events: POLLIN, revents: 0 };
            // SAFETY: one valid pollfd, for the length of the call.
            if unsafe { poll(&mut p, 1, 100) } > 0 && !self.bus.read_ready().map_err(|e| e.to_string())? {
                return Err("the session ended".into());
            }
        }
    }

    /// Fills a screen, and returns once it shows.
    fn fill(&mut self, screen: &str, color: Rgb) -> Result<(), Stop> {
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
            println!("Unlocking the meter...");
            unlock::with_argyll().map_err(|e| {
                format!("the meter is locked, and Argyll's spotread, which unlocks it, cannot run: {e}")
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
        println!("Its light: {}{}.", self.light, if said.is_none() && suited.is_some() { " (likely)" } else { "" });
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
            println!("  {} {value}", knob.word());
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
        println!("The monitor's own controls cannot be used: {why}");
        Vec::new()
    })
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
/// one may bring its own colors along.
fn put_back(screen: &str, was: &[At]) {
    let mut was = was.to_vec();
    was.sort_by_key(|a| std::cmp::Reverse(a.knob));
    for a in was {
        let differs = knobs(screen).iter().any(|n| n.knob == a.knob && n.now != a.now);
        if differs && let Err(why) = turn(screen, a.knob, a.now) {
            println!("{} could not be put back to {}: {why}", a.knob.word(), a.now);
        }
    }
    if let Err(why) = adjust::settle(&mut Controls(screen)) {
        println!("The monitor may still change a little: {why}");
    }
}

fn found(screens: &mut Screens, eye: &mut Eye) -> Result<String, Stop> {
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

/// The brightness and white set. What the monitor was at before.
fn set(screens: &mut Screens, eye: &mut Eye, screen: &str) -> Result<Vec<At>, Stop> {
    let target = adjust::Target::default();
    let was = knobs(screen);
    for a in &was {
        println!("  {} is at {} of {}", a.knob.word(), a.now, a.max);
    }
    let done = adjust::adjust(&mut Here { screens, eye, screen: screen.into() }, target);
    let o = match done {
        Ok(o) => o,
        Err(why) => {
            println!("Putting the monitor back as it was.");
            put_back(screen, &was);
            return Err(why);
        }
    };
    println!("White was  {}, {:.4} from D65", line(&o.before), color::apart(&o.before, target.white));
    println!("White is   {}, {:.4} from D65", line(&o.after), color::apart(&o.after, target.white));
    for (what, turned) in [("color", o.color), ("brightness", o.brightness)] {
        let words = match turned {
            adjust::Turned::Done => continue,
            adjust::Turned::AtItsEnd => "goes no further",
            adjust::Turned::Dead => "is held by the monitor (its picture mode, most likely): left as it was",
            adjust::Turned::Missing => "is not the monitor's to set",
        };
        println!("The {what} {words}.");
    }
    Ok(was)
}

/// How many times the colors are begun again where the light changed meanwhile.
const AGAIN: usize = 2;

/// Each of these colors' light. White is looked at again now and then: a
/// meter that slipped or a backlight that changed makes what came before and
/// after it two different screens, so it all starts over.
fn read(screens: &mut Screens, eye: &mut Eye, screen: &str, colors: &[Rgb]) -> Result<Vec<Seen>, Stop> {
    println!("Measuring {} colors...", colors.len());
    let mut here = Here { screens, eye, screen: screen.into() };
    for _ in 0..=AGAIN {
        let first = here.look(WHITE)?.nits();
        let mut seen: Vec<Seen> = Vec::with_capacity(colors.len());
        let mut steady = true;
        for (i, c) in colors.iter().enumerate() {
            seen.push((*c, here.look(*c)?));
            if (i + 1) % 20 == 0 || i + 1 == colors.len() {
                println!("  {} of {}", i + 1, colors.len());
                steady = report::steady(first, here.look(WHITE)?.nits());
            }
            if !steady {
                println!("The light changed meanwhile (the meter slipped, or the screen dimmed itself): again.");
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
    let seen = read(screens, eye, screen, &patches::some())?;
    let (_, words) = report::check(&seen).ok_or("white and black were not measured")?;
    println!("\n{words}");
    Ok(())
}

/// The screen measured as it is; its profile and report kept, by the
/// monitor's identity, beside the person's other settings.
fn measure(screens: &mut Screens, eye: &mut Eye, screen: &str) -> Result<(), Stop> {
    let (_, id, model) = screens.all()?.into_iter().find(|(n, ..)| n == screen).ok_or("the screen went")?;
    let seen = read(screens, eye, screen, &patches::all())?;
    let is = Screen::from_seen(&seen)?;
    let words = report::Report::of(&is, &seen).words();
    println!("\n{words}");

    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let model = if model.is_empty() { screen } else { &model };
    let profile = icc::profile(&is, &format!("{model}, measured by Vergence"), when);
    let folder = vergence_config::user_path().ok_or("there is no home folder to keep the profile in")?;
    let file = folder.with_file_name("color").join(vergence_color::file_name(&id));
    let keep = |path: &std::path::Path, bytes: &[u8]| {
        vergence_config::write_private(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    keep(&file, &profile)?;
    let told = format!("{model}\nIts light: {}\n\n{words}\n{}", eye.light, report::readings(&seen));
    keep(&file.with_extension("txt"), told.as_bytes())?;
    println!("Kept in {}, with a report beside it.", file.display());
    Ok(())
}

fn rgb(hex: &str) -> Result<Rgb, Stop> {
    let v = (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok()).flatten();
    let v = v.ok_or_else(|| format!("{hex}: a color is six digits, as ff8000"))?;
    Ok([v >> 16, v >> 8 & 255, v & 255].map(|c| c as u16 * 257))
}

fn run() -> Result<(), Stop> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (args, said) = match args.split_last() {
        Some((last, before)) if last.starts_with("light=") => {
            let word = &last["light=".len()..];
            let light = Light::from_word(word);
            if light.is_none() && word != "unknown" {
                return Err(format!("{word}: a light is white, fluoride, dots or unknown"));
            }
            (before.to_vec(), Some(light))
        }
        _ => (args, None),
    };
    match args[..] {
        [] | ["set"] | ["profile"] => {
            let (mut screens, mut eye) = (Screens::open()?, Eye::open()?);
            let screen = found(&mut screens, &mut eye)?;
            println!("The meter is on {screen}.");
            eye.suit(&screen, said);
            let was = if args[..] == ["profile"] { Vec::new() } else { set(&mut screens, &mut eye, &screen)? };
            if args[..] == ["set"] {
                println!("A profile measured before this is no longer true: \"vergence-calibrate profile\" makes a new one.");
                return Ok(());
            }
            if let Err(why) = measure(&mut screens, &mut eye, &screen) {
                // The profile there is, if any, is of the monitor as it was.
                if !was.is_empty() {
                    println!("Putting the monitor back as it was.");
                    put_back(&screen, &was);
                }
                return Err(why);
            }
            check(&mut screens, &mut eye, &screen)
        }
        ["check"] => {
            let (mut screens, mut eye) = (Screens::open()?, Eye::open()?);
            let screen = found(&mut screens, &mut eye)?;
            println!("The meter is on {screen}.");
            eye.suit(&screen, said);
            check(&mut screens, &mut eye, &screen)
        }
        [how @ ("on" | "off"), screen] => Screens::open()?.correct(screen, how == "on", false),
        ["find"] => {
            println!("{}", found(&mut Screens::open()?, &mut Eye::open()?)?);
            Ok(())
        }
        [how @ ("measure" | "corrected"), ref colors @ ..] if !colors.is_empty() => {
            let wanted = colors.iter().map(|c| rgb(c)).collect::<Result<Vec<Rgb>, Stop>>()?;
            let (mut screens, mut eye) = (Screens::open()?, Eye::open()?);
            let screen = found(&mut screens, &mut eye)?;
            eye.suit(&screen, said);
            if how == "corrected" {
                screens.fill(&screen, WHITE)?;
                screens.correct(&screen, true, true)?;
            }
            let mut here = Here { screens: &mut screens, eye: &mut eye, screen };
            for (name, c) in colors.iter().zip(wanted) {
                println!("{name}  {}", line(&here.look(c)?));
            }
            Ok(())
        }
        ["show", screen, color] => {
            let color = rgb(color)?;
            let mut screens = Screens::open()?;
            screens.fill(screen, color)?;
            println!("shown");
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
                println!("{} {} of {}", a.knob.word(), a.now, a.max);
            }
            Ok(())
        }
        _ => {
            Err("vergence-calibrate [set | profile | check | on SCREEN | off SCREEN | find | measure RRGGBB... | corrected RRGGBB... | show SCREEN RRGGBB | controls SCREEN | turn SCREEN CONTROL VALUE] [light=...]"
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
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("vergence-calibrate: {why}");
            std::process::ExitCode::FAILURE
        }
    }
}
