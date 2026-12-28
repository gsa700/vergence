//! A screen page's Color group (Page::Screen): the screen calibrated with a
//! colorimeter, how true its colors are, and the switch to compare.
//!
//! All the measuring is vergence-calibrate's, run here with `--told`: it says
//! where it is a line at a time, and stops, putting the monitor back, once its
//! input is closed. So it does when Settings itself is closed. What it finds
//! it keeps beside the person's settings (vergence-color's `Facts`), and here
//! that is read and shown.
//!
//! While a screen is measured it is filled with color: how far it is can be
//! seen here only with a second screen.

use std::io::{BufRead, BufReader};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::time::SystemTime;

use vergence_color::{Facts, Off};
use vergence_widgets::ask::{Ask, Said};

use super::*;

/// How often a meter is looked for while a screen's page is open.
const LOOK_EVERY: Duration = Duration::from_secs(2);

const LIGHT_NAMES: [&str; 5] = ["Automatic", "White LED", "LED with a fluoride red", "Quantum dots", "Unknown"];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[derive(Debug, Clone)]
pub enum ColorMsg {
    /// A meter plugged in, or out.
    Meter(bool),
    /// What is kept of the calibrations changed: checked from elsewhere.
    Kept,
    /// A screen (its connector) has been on since then.
    Lit(String, Instant),
    Calibrate,
    Check,
    Stop,
    /// A line vergence-calibrate said.
    Told(String),
    /// It ended: why, if not because it was done.
    Ended(Option<String>),
    Correct(bool),
    /// Remove was pressed; then it was meant.
    RemoveAsk,
    Remove(String),
    /// The kind of light, by its place in `disp::LIGHTS`.
    Light(usize),
    ShowProfile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Calibrate,
    Check,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Starting,
    Finding,
    Setting,
    /// Stopped: the monitor put back.
    Restoring,
    Colors {
        done: u32,
        of: u32,
        checking: bool,
    },
}

/// What is being done, to one screen at a time.
struct Job {
    /// The monitor's identity.
    id: String,
    work: Work,
    step: Step,
    /// When this step's first color was.
    since: Instant,
    /// Closed: it is to stop.
    input: Option<ChildStdin>,
}

#[derive(Default)]
pub struct ColorState {
    meter: bool,
    /// The thread that looks for a meter ends once this is dropped.
    looking: Option<Sender<()>>,
    job: Option<Job>,
    /// Since when a screen, by its connector, is on.
    lit: Option<(String, Instant)>,
    /// A monitor's calibration, as last read: its identity, and None if it has none.
    kept: Option<(String, Option<Facts>)>,
    /// How the last work ended, and on which monitor.
    said: Option<(String, String)>,
    ask: bool,
}

/// The profile kept for a monitor, whether or not there is one.
fn profile(id: &str) -> PathBuf {
    desktop_path().with_file_name("color").join(vergence_color::file_name(id))
}

fn read_kept(id: &str) -> Option<Facts> {
    let file = profile(id);
    let made = std::fs::metadata(&file).ok()?.modified();
    let text = std::fs::read_to_string(file.with_extension("facts")).unwrap_or_default();
    let mut facts = Facts::read(&text);
    if facts.when == 0 {
        // A profile from before these were kept.
        facts.when = made.ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    }
    Some(facts)
}

fn date(when: u64) -> String {
    let local = i64::try_from(when).ok().and_then(vergence_widgets::files::local);
    local.map_or_else(String::new, |l| format!("{} {}, {}", MONTHS[l.month.clamp(0, 11) as usize], l.mday, l.year))
}

fn off_words(off: Off) -> String {
    format!("off by {:.1} on average and {:.1} at worst", off.mean, off.worst)
}

fn how_true(off: Off) -> String {
    let word = match off {
        Off { mean, worst } if mean < 1.0 && worst < 3.0 => "Very close",
        Off { mean, .. } if mean < 2.0 => "Close",
        _ => "Not close",
    };
    format!("{word}: {}. Under 1 is hard to see side by side, 3 is plain.", off_words(off))
}

fn sentence(words: &str) -> String {
    let mut c = words.trim().trim_end_matches('.').chars();
    c.next().map_or_else(String::new, |first| format!("{}{}.", first.to_uppercase(), c.as_str()))
}

impl Job {
    /// The step a line of vergence-calibrate's says, if it says one.
    fn told(&mut self, line: &str) {
        let mut words = line.split(' ');
        let step = match (words.next(), words.next(), words.next()) {
            (Some("@finding"), ..) => Step::Finding,
            (Some("@setting"), ..) => Step::Setting,
            (Some("@restoring"), ..) => Step::Restoring,
            (Some(what @ ("@measuring" | "@checking")), Some(done), Some(of)) => {
                let (Ok(done), Ok(of)) = (done.parse(), of.parse()) else { return };
                if done == 0 {
                    self.since = Instant::now();
                }
                Step::Colors { done, of, checking: what == "@checking" }
            }
            _ => return,
        };
        self.step = step;
    }

    /// By its button here, or by Escape on the screen being measured.
    fn stopping(&self) -> bool {
        self.input.is_none() || self.step == Step::Restoring
    }

    fn words(&self) -> String {
        if self.stopping() && self.work != Work::Remove {
            return "Stopping, and putting the monitor back as it was. This takes some seconds.".into();
        }
        let what = match self.step {
            _ if self.work == Work::Remove => return "Putting the monitor back as it was before.".into(),
            Step::Restoring => return String::new(),
            Step::Starting => "Starting the colorimeter.".to_string(),
            Step::Finding => "Looking for the colorimeter on this screen.".into(),
            Step::Setting => "Setting the monitor's own brightness and white.".into(),
            Step::Colors { done, of, checking } => {
                let what = if checking { "Checking" } else { "Measuring" };
                let left = minutes_left(self.since.elapsed(), done, of).map_or_else(String::new, |m| match m {
                    0 | 1 => ", about a minute left".into(),
                    m => format!(", about {m} minutes left"),
                });
                format!("{what} colors: {done} of {of}{left}.")
            }
        };
        format!("{what} Escape stops it.")
    }
}

/// For the rest of these colors at the pace so far; None until there is one.
fn minutes_left(so_far: Duration, done: u32, of: u32) -> Option<u64> {
    (done >= 5)
        .then(|| (so_far.as_secs_f64() / f64::from(done) * f64::from(of.saturating_sub(done)) / 60.0).ceil() as u64)
}

/// Runs vergence-calibrate and mails what it says. Its input, which stops it.
fn start(args: &[String], mail: Mail) -> Result<ChildStdin, String> {
    let mut child = Command::new("vergence-calibrate")
        .arg("--told")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| vergence_widgets::words::not_started("vergence-calibrate", &e))?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("vergence-calibrate could not be spoken with".into());
    };
    std::thread::spawn(move || {
        let mut end = Some("it ended before it was done".to_string());
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if line == "@done" {
                end = None;
            } else if let Some(why) = line.strip_prefix("@failed ") {
                end = Some(why.into());
            } else if line.starts_with('@') {
                mail.send(Message::Color(ColorMsg::Told(line)));
            }
        }
        let _ = child.wait();
        mail.send(Message::Color(ColorMsg::Ended(end)));
    });
    Ok(input)
}

/// The server asked how long a screen has been on: its colors shift until it
/// is warm.
fn ask_lit(screen: String, mail: Mail) {
    std::thread::spawn(move || {
        let Ok(mut bus) = vergence_protocol::Client::connect("vergence-settings") else { return };
        if !bus.speaks(77) {
            return;
        }
        let answer = bus.request(|serial| ClientMsg::LitFor { serial, screen: screen.clone() });
        if let Ok(ServerMsg::LitFor { seconds, .. }) = answer
            && let Some(since) = Instant::now().checked_sub(Duration::from_secs(seconds.into()))
        {
            mail.send(Message::Color(ColorMsg::Lit(screen, since)));
        }
    });
}

/// The server told now, so that comparing shows at once; it reads the switch
/// itself only a moment after it is written. Why not is said on the page.
fn correct_now(screen: String, on: bool, mail: Mail) {
    std::thread::spawn(move || {
        let Ok(mut bus) = vergence_protocol::Client::connect("vergence-settings") else { return };
        if !bus.speaks(76) {
            return;
        }
        let answer = bus.request(|serial| ClientMsg::Correct { serial, screen, on, filled: false });
        if let Ok(ServerMsg::Error { message, .. }) = answer {
            mail.send(Message::Said(sentence(&message)));
        }
    });
}

impl App {
    /// A screen's page is open and seen: its calibration read, a meter looked for.
    pub(crate) fn color_open(&mut self) {
        self.color_read();
        if let Some(o) = self.current_output() {
            ask_lit(o.name.clone(), self.mail.clone());
        }
        if self.color.looking.is_some() {
            return;
        }
        let mut there = !vergence_meter::hid::found().is_empty();
        self.color.meter = there;
        let (tx, rx) = channel::<()>();
        let mail = self.mail.clone();
        // Each file is written beside and moved into place, which the folder shows.
        let changed = || std::fs::metadata(desktop_path().with_file_name("color")).and_then(|m| m.modified()).ok();
        let mut kept = changed();
        let started = std::thread::Builder::new().name("meter".into()).spawn(move || {
            while rx.recv_timeout(LOOK_EVERY) == Err(RecvTimeoutError::Timeout) {
                let at = changed();
                if at != kept {
                    kept = at;
                    if !mail.send(Message::Color(ColorMsg::Kept)) {
                        return;
                    }
                }
                let now = !vergence_meter::hid::found().is_empty();
                if now != there {
                    there = now;
                    if !mail.send(Message::Color(ColorMsg::Meter(now))) {
                        return;
                    }
                }
            }
        });
        self.color.looking = started.is_ok().then_some(tx);
    }

    pub(crate) fn color_close(&mut self) {
        self.color.looking = None;
    }

    pub(crate) fn color_read(&mut self) {
        self.color.kept = self.current_output().map(|o| (o.id.clone(), read_kept(&o.id)));
    }

    fn color_start(&mut self, work: Work) {
        let Some((id, screen)) = self.current_output().map(|o| (o.id.clone(), o.name.clone())) else { return };
        if self.color.job.is_some() {
            return;
        }
        let mut args = match work {
            Work::Calibrate => vec![format!("screen={screen}")],
            Work::Check => vec!["check".into(), format!("screen={screen}")],
            Work::Remove => vec!["remove".into(), screen],
        };
        let light = disp::LIGHTS[disp::light(&self.desktop, &id)];
        if !light.is_empty() {
            args.push(format!("light={light}"));
        }
        self.color.said = None;
        match start(&args, self.mail.clone()) {
            Ok(input) => {
                let (step, since) = (Step::Starting, Instant::now());
                self.color.job = Some(Job { id, work, step, since, input: Some(input) });
            }
            Err(why) => self.color.said = Some((id, why)),
        }
    }

    pub(crate) fn color_message(&mut self, m: ColorMsg) {
        match m {
            ColorMsg::Meter(there) => {
                self.color.meter = there;
                if let Some(o) = self.current_output().filter(|_| there) {
                    ask_lit(o.name.clone(), self.mail.clone());
                }
            }
            ColorMsg::Kept => self.color_read(),
            ColorMsg::Lit(screen, since) => self.color.lit = Some((screen, since)),
            ColorMsg::Calibrate => self.color_start(Work::Calibrate),
            ColorMsg::Check => self.color_start(Work::Check),
            ColorMsg::Stop => {
                if let Some(j) = &mut self.color.job {
                    j.input = None;
                }
            }
            ColorMsg::Told(line) => {
                if let Some(level) = line.strip_prefix("@brightness ").and_then(|b| b.parse::<u32>().ok()) {
                    let id = self.color.job.as_ref().map(|j| j.id.as_str());
                    let screen = self.outputs.iter().find(|o| Some(o.id.as_str()) == id).map(|o| o.name.clone());
                    if let Some(screen) = screen.filter(|_| level <= 100) {
                        self.brightness.retain(|(c, _)| *c != screen);
                        self.brightness.push((screen, level));
                    }
                } else if let Some(j) = &mut self.color.job {
                    j.told(&line);
                }
            }
            ColorMsg::Ended(why) => {
                if let Some(j) = self.color.job.take() {
                    self.color.said = why.map(|why| match j.work {
                        // Stopped here, by whoever pressed it: they know.
                        _ if j.input.is_none() => (j.id.clone(), "Stopped.".into()),
                        Work::Remove => (j.id.clone(), sentence(&why)),
                        _ => (j.id.clone(), format!("Not finished: {}.", why.trim_end_matches('.'))),
                    });
                }
                self.reread();
                self.color_read();
            }
            ColorMsg::Correct(on) => {
                let Some(o) = self.current_output() else { return };
                let (id, label, screen) = (o.id.clone(), screen_label(o), o.name.clone());
                self.save(|d| disp::set_correct_colors(d, &id, &label, on));
                correct_now(screen, on, self.mail.clone());
            }
            ColorMsg::RemoveAsk => self.color.ask = true,
            // The page may have changed while it was asked.
            ColorMsg::Remove(id) => {
                if self.current_output().is_some_and(|o| o.id == id) {
                    self.color_start(Work::Remove);
                }
            }
            ColorMsg::Light(i) => {
                let Some(o) = self.current_output() else { return };
                let (id, label) = (o.id.clone(), screen_label(o));
                self.save(|d| disp::set_light(d, &id, &label, i));
            }
            ColorMsg::ShowProfile => {
                let Some(o) = self.current_output() else { return };
                if let Err(e) = Command::new("vergence-files").arg(profile(&o.id)).spawn() {
                    self.status = vergence_widgets::words::not_started("FileView", &e);
                }
            }
        }
    }

    /// Remove's question, once it was pressed.
    pub(crate) fn color_dialog(&mut self, window: &mut Window) {
        if !std::mem::take(&mut self.color.ask) {
            return;
        }
        let Some(o) = self.current_output() else { return };
        let (id, mail) = (o.id.clone(), self.mail.clone());
        let ask = Ask::new(
            "vergence-settings",
            &format!("Remove {}'s calibration?", screen_label(o)),
            "Its colors are no longer corrected, and the monitor's own brightness and colors go back to what they were before it was first calibrated.",
            "Remove",
            "Cancel",
        )
        .answer(move |said| {
            if said == Said::Go {
                mail.send(Message::Color(ColorMsg::Remove(id.clone())));
            }
        });
        window.open_window(vergence_widgets::window(ask));
    }

    /// The brightness this screen was calibrated at, if it was.
    pub(crate) fn calibrated_brightness(&self, o: &OutputInfo) -> Option<u32> {
        self.color.kept.as_ref().filter(|(id, _)| *id == o.id)?.1.as_ref()?.brightness
    }

    /// The group, and its report where the screen has been calibrated.
    pub(crate) fn color_group(&self, o: &OutputInfo) -> Vec<Element<Message>> {
        let small = |t: &str, m: ColorMsg| {
            let b = button(label(t).size(12.0)).padding(Padding::hv(4.0, 12.0)).on_press(Message::Color(m)).name(t);
            // One at a time, whichever screen it is on.
            if self.color.job.is_some() { b.disabled() } else { b }
        };
        let facts = self.color.kept.as_ref().filter(|(id, _)| *id == o.id).and_then(|(_, f)| f.as_ref());
        let mut rows = Vec::new();
        if let Some(f) = facts {
            rows.push(setting(
                "Correct colors",
                "By this screen's calibration. Switch it off to compare.",
                switch(disp::correct_colors(&self.desktop, &o.id), |on| Message::Color(ColorMsg::Correct(on)))
                    .name("Correct colors"),
            ));
            let how = f.after.map_or("Not checked yet: the colorimeter tells.".into(), how_true);
            rows.push(setting("How true its colors are", &how, space()));
            if let Some(d) = &f.drift {
                rows.push(setting(&format!("Quick check, {}", date(d.when)), &d.words(), space()));
            }
            let mut about = String::new();
            if f.white > 0.0 {
                // What two whites side by side may differ by and look the same.
                let neutral = if f.apart.is_some_and(|a| a < 0.005) { ", neutral" } else { "" };
                about = format!("White {:.0} nits{neutral}. ", f.white);
            }
            about += "Changing the monitor's own color settings makes this untrue. Its brightness may be changed: that is mostly how bright white is.";
            if !self.color.meter {
                about += " Plug in the colorimeter to check it or calibrate again.";
            }
            rows.push(setting(
                &format!("Calibrated {}", date(f.when)),
                &about,
                small("Remove\u{2026}", ColorMsg::RemoveAsk),
            ));
        }
        let job = self.color.job.as_ref().filter(|j| j.id == o.id);
        if let Some(j) = job {
            let name = match j.work {
                Work::Calibrate => "Calibrating",
                Work::Check => "Checking",
                Work::Remove => "Removing",
            };
            let stop = if !j.stopping() && j.work != Work::Remove {
                button(label("Stop").size(12.0))
                    .padding(Padding::hv(4.0, 12.0))
                    .on_press(Message::Color(ColorMsg::Stop))
                    .name("Stop")
            } else {
                space()
            };
            rows.push(setting(name, &j.words(), stop));
        } else if self.color.meter {
            let mut buttons = Vec::new();
            if facts.is_some() {
                buttons.push(small("Check", ColorMsg::Check));
            }
            buttons.push(small("Calibrate", ColorMsg::Calibrate));
            let mut about = String::from(if facts.is_some() {
                "A colorimeter is plugged in. Hang it flat on this screen and leave it. Check sees how true the colors still are; Calibrate does all of it again, in 5 to 10 minutes. Escape stops either."
            } else {
                "A colorimeter is plugged in. Hang it flat on this screen and leave it: the screen shows one color after another for 5 to 10 minutes, and the monitor's own brightness and colors are set too. Escape stops it and puts everything back."
            });
            let on = self.color.lit.as_ref().filter(|(screen, _)| *screen == o.name).map(|(_, since)| since.elapsed());
            if let Some(words) = on.and_then(vergence_color::warming) {
                about += " ";
                about += &words;
            }
            let name = if facts.is_some() { "Colorimeter" } else { "Calibration" };
            rows.push(setting(name, &about, row(buttons).spacing(8.0)));
        } else if facts.is_none() {
            rows.push(setting(
                "Calibration",
                "Not calibrated: colors are as the monitor makes them. Plug in a colorimeter (Calibrite Display or i1Display Pro) to make them true.",
                space(),
            ));
        }
        if let Some((_, why)) = self.color.said.as_ref().filter(|(id, _)| *id == o.id) {
            rows.push(setting("Last time", why, space()));
        }
        let mut parts = vec![self.group(Some("Color"), rows)];
        if let Some(f) = facts {
            parts.push(self.disclosure("color", "Calibration report", self.report_rows(o, f)));
        }
        parts
    }

    fn report_rows(&self, o: &OutputInfo, f: &Facts) -> Vec<Element<Message>> {
        let mut rows = Vec::new();
        if let Some(b) = f.before {
            rows.push(setting("Without the correction", &sentence(&off_words(b)), space()));
        }
        if f.white > 0.0 && f.black > 0.0 {
            let words = format!("{:.0} to 1: white {:.0} nits, black {:.2}.", f.white / f.black, f.white, f.black);
            rows.push(setting("Contrast", &words, space()));
        }
        let was = if f.light.is_empty() { String::new() } else { format!("Measured as: {}. ", f.light) };
        rows.push(setting(
            "Kind of light",
            &format!("{was}The colorimeter reads colors by it. Automatic guesses it from the monitor; another choice counts from the next calibration."),
            choice(
                LIGHT_NAMES.iter().map(|s| s.to_string()).collect(),
                Some(disp::light(&self.desktop, &o.id)),
                |i| Message::Color(ColorMsg::Light(i)),
            )
            .width(Length::Fixed(200.0))
            .name("Kind of light"),
        ));
        rows.push(setting(
            "Profile",
            "A standard ICC profile, for programs that manage colors themselves.",
            button(label("Show in FileView").size(12.0))
                .padding(Padding::hv(4.0, 12.0))
                .on_press(Message::Color(ColorMsg::ShowProfile))
                .name("Show the profile in FileView"),
        ));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_a_step_and_nonsense_is_none() {
        let mut j =
            Job { id: "a".into(), work: Work::Calibrate, step: Step::Starting, since: Instant::now(), input: None };
        j.told("@measuring 60 119");
        let there = Step::Colors { done: 60, of: 119, checking: false };
        assert_eq!(j.step, there);
        for l in ["@measuring", "@measuring x 3", "@measuring 1", "@else", ""] {
            j.told(l);
            assert_eq!(j.step, there);
        }
        j.told("@checking 0 42");
        assert_eq!(j.step, Step::Colors { done: 0, of: 42, checking: true });
        assert!(j.words().starts_with("Stopping"), "its input is closed");
        j.told("@restoring");
        assert!(j.stopping() && j.words().starts_with("Stopping"));
    }

    #[test]
    fn in_words() {
        assert_eq!(minutes_left(Duration::from_secs(60), 4, 100), None);
        assert_eq!(minutes_left(Duration::from_secs(120), 60, 119), Some(2));
        assert_eq!(minutes_left(Duration::from_secs(120), 120, 119), Some(0));
        assert!(how_true(Off { mean: 0.27, worst: 1.31 }).starts_with("Very close: off by 0.3 on average and 1.3"));
        assert!(how_true(Off { mean: 0.5, worst: 4.0 }).starts_with("Close"));
        assert!(how_true(Off { mean: 2.5, worst: 4.0 }).starts_with("Not close"));
        assert_eq!(sentence("the meter is locked"), "The meter is locked.");
        assert_eq!(sentence(""), "");
    }
}
