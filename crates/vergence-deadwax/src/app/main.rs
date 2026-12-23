//! Deadwax's window. The desktop draws the bar: the name, then Disc, Rip
//! and Intake as steps that are only shown, and the drive as quiet text.
//! A screen reader cannot read that bar, so the page is named Disc and the
//! empty tray says so. Preferences is in the app menu (the toolkit's
//! Settings). This window draws no bar of its own.
//!
//! Startup may name a drive from sysfs. It does not open one.

mod bar;
mod disc;
#[cfg(any(test, feature = "show"))]
mod intake;
#[cfg(any(test, feature = "show"))]
mod rip;

use std::cell::Cell;
use std::rc::Rc;
#[cfg(any(test, feature = "show"))]
use std::time::{Duration, Instant};

use vergence_ui::{AppCommand as C, BarStyle, Role};
use vergence_widgets::prefs::{Choice, Control, Part, Prefs, Row, Rows};
use vergence_widgets::{Element, Program, Theme, Window};

use bar::bar_for;

/// The content size to open at. The server draws the bar above it.
const OPENING: (u32, u32) = (1200, 800);
/// Small enough that the window, its bar and the dock still fit on a
/// 1920×1080 screen at 1.25 (1536×864 points).
const MIN: (f64, f64) = (1000.0, 640.0);

const APP_ID: &str = "vergence-deadwax";
const SECTION: &str = "[deadwax]";

mod cmd {
    pub const SETTINGS: u32 = 1;
    pub const ABOUT: u32 = 2;
}

struct Deadwax {
    /// Disc from the moment the window opens.
    step: u32,
    /// The bar's drive line. Empty until a drive is named from sysfs.
    note: String,
    disc: disc::Disc,
    prefs_open: Rc<Cell<bool>>,
    /// The content width, so the right column can be laid out to it. The
    /// toolkit reports the size before asking for the view.
    content_w: f32,
    /// The rip being shown. A normal build has none: the page is a picture.
    #[cfg(any(test, feature = "show"))]
    rip: Option<rip::Rip>,
    /// What was filed. A normal build has none.
    #[cfg(any(test, feature = "show"))]
    intake: Option<intake::Intake>,
    /// Open the stop question once the window is on screen.
    #[cfg(any(test, feature = "show"))]
    ask_on_open: bool,
    #[cfg(any(test, feature = "show"))]
    asking: bool,
    #[cfg(any(test, feature = "show"))]
    stop_said: Rc<Cell<Option<vergence_widgets::ask::Said>>>,
    #[cfg(any(test, feature = "show"))]
    waker: Option<vergence_widgets::Waker>,
    /// The track list's viewport the last time it was followed, and which track.
    #[cfg(any(test, feature = "show"))]
    tracks_view: Option<f32>,
    #[cfg(any(test, feature = "show"))]
    tracks_index: Option<usize>,
    /// Where that list sits. A hand's move is left alone for [`HANDS_OFF`].
    #[cfg(any(test, feature = "show"))]
    track_offset: f32,
    #[cfg(any(test, feature = "show"))]
    placed: Option<f32>,
    #[cfg(any(test, feature = "show"))]
    hand_at: Option<Instant>,
    /// Where to put that list, taken once at the next layout.
    #[cfg(any(test, feature = "show"))]
    track_at: Option<f32>,
}

/// After a hand moves the track list, leave it there this long.
#[cfg(any(test, feature = "show"))]
const HANDS_OFF: Duration = Duration::from_secs(15);
/// The drive a picture names, so the bar has one on a machine with no drive.
/// A normal build names the drive it finds, and names none when there is none.
#[cfg(any(test, feature = "show"))]
const SHOW_DRIVE: &str = "BD-RW BDR-209D";

impl Deadwax {
    fn new() -> Deadwax {
        Deadwax {
            step: bar::DISC,
            note: String::new(),
            disc: disc::Disc::empty(),
            prefs_open: Rc::new(Cell::new(false)),
            content_w: OPENING.0 as f32,
            #[cfg(any(test, feature = "show"))]
            rip: None,
            #[cfg(any(test, feature = "show"))]
            intake: None,
            #[cfg(any(test, feature = "show"))]
            ask_on_open: false,
            #[cfg(any(test, feature = "show"))]
            asking: false,
            #[cfg(any(test, feature = "show"))]
            stop_said: Rc::new(Cell::new(None)),
            #[cfg(any(test, feature = "show"))]
            waker: None,
            #[cfg(any(test, feature = "show"))]
            tracks_view: None,
            #[cfg(any(test, feature = "show"))]
            tracks_index: None,
            #[cfg(any(test, feature = "show"))]
            track_offset: 0.0,
            #[cfg(any(test, feature = "show"))]
            placed: None,
            #[cfg(any(test, feature = "show"))]
            hand_at: None,
            #[cfg(any(test, feature = "show"))]
            track_at: None,
        }
    }

    /// Stop was answered by going ahead. Back to the disc, with the rip's
    /// folder offered for removal. Clearing that offer does not delete it.
    #[cfg(any(test, feature = "show"))]
    fn stopped(&mut self) {
        self.rip = None;
        self.intake = None;
        self.step = bar::DISC;
        self.ask_on_open = false;
        self.disc.page = disc::page_named(Some("match"));
        self.disc.notice = Some(disc::STOPPED.into());
        self.disc.partial = Some("~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)".into());
    }

    /// Asks before a stop. Keep ripping is the safe answer, taken by Return
    /// and Escape. The answer comes back through [`Program::woken`].
    #[cfg(any(test, feature = "show"))]
    fn ask_stop(&mut self, window: &mut Window) {
        if self.asking {
            return;
        }
        self.asking = true;
        let said = self.stop_said.clone();
        let waker = self.waker.clone();
        let ask = vergence_widgets::ask::Ask::new(
            APP_ID,
            "Stop this rip?",
            "The tracks read so far stay in your library until you remove them.",
            "Stop",
            "Keep ripping",
        )
        .answer(move |s| {
            said.set(Some(s));
            if let Some(w) = &waker {
                w.wake();
            }
        });
        window.open_window(vergence_widgets::window(ask));
    }

    fn open_settings(&self, window: &mut Window) {
        if self.prefs_open.get() {
            return;
        }
        let prefs = Prefs::new("Deadwax", APP_ID, SECTION, false, Box::new(DeadwaxRows), self.prefs_open.clone());
        window.open_window(vergence_widgets::window(prefs));
    }
}

impl Program for Deadwax {
    type Message = disc::Msg;

    fn title(&self) -> String {
        "Deadwax".into()
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    fn theme(&self) -> Theme {
        look(&vergence_widgets::desktop_text()).0
    }

    fn bar_style(&self) -> Option<BarStyle> {
        Some(look(&vergence_widgets::desktop_text()).1)
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { min: MIN, ..Default::default() }
    }

    fn opening_size(&self) -> Option<(u32, u32)> {
        Some(OPENING)
    }

    /// The desktop draws this. No lead and no trail: no gear, no strip of our own.
    fn bar_row(&self) -> Option<vergence_ui::BarRow> {
        Some(bar_for(self.step, &self.note))
    }

    fn resized(&mut self, width: f32, _height: f32) {
        self.content_w = width;
    }

    fn view(&self, theme: &Theme) -> Element<Self::Message> {
        // The bar's step is drawn by the desktop, which a screen reader does not read.
        #[cfg(any(test, feature = "show"))]
        if let Some(page) = &self.intake {
            return intake::view(page, theme).name(bar::spoken_step(self.step));
        }
        #[cfg(any(test, feature = "show"))]
        if let Some(rip) = &self.rip {
            return rip::view(rip, theme, self.content_w).name(bar::spoken_step(self.step));
        }
        disc::view(&self.disc, theme, self.content_w).name(bar::spoken_step(self.step))
    }

    fn update(&mut self, message: Self::Message, window: &mut Window) {
        #[cfg(any(test, feature = "show"))]
        match message {
            disc::Msg::ToggleLog => {
                if let Some(rip) = &mut self.rip {
                    rip.toggle_log();
                }
            }
            disc::Msg::AskStop => self.ask_stop(window),
            other => disc::update(&mut self.disc, other),
        }
        #[cfg(not(any(test, feature = "show")))]
        {
            let _ = window;
            disc::update(&mut self.disc, message);
        }
    }

    #[cfg(any(test, feature = "show"))]
    fn waker(&mut self, waker: vergence_widgets::Waker) {
        self.waker = Some(waker);
    }

    #[cfg(any(test, feature = "show"))]
    fn seen(&mut self, seen: bool, window: &mut Window) {
        if seen && self.ask_on_open {
            self.ask_on_open = false;
            self.ask_stop(window);
        }
    }

    #[cfg(any(test, feature = "show"))]
    fn woken(&mut self, _window: &mut Window) -> bool {
        if let Some(said) = self.stop_said.take() {
            self.asking = false;
            if said == vergence_widgets::ask::Said::Go {
                self.stopped();
            }
            return true;
        }
        // The list's place was worked out after this frame was laid out.
        self.track_at.is_some()
    }

    /// The list follows the track in hand: the row above it, that row, and
    /// up to three after it, when the window cannot show them all. Again
    /// when the list's height changes, or the track in hand does. A hand's
    /// own move is left where it was put for [`HANDS_OFF`].
    #[cfg(any(test, feature = "show"))]
    fn scroll_to(&mut self) -> Vec<(String, f32)> {
        self.track_at.take().map(|offset| vec![("Tracks".into(), offset)]).unwrap_or_default()
    }

    #[cfg(any(test, feature = "show"))]
    fn scroll_span(&mut self, name: &str, span: vergence_widgets::ScrollSpan) {
        if name != "Tracks" || span.view < 1.0 {
            return;
        }
        let Some(rip) = &self.rip else { return };
        let Some(index) = rip.active_index() else { return };
        let view_changed = match self.tracks_view {
            Some(view) => (view - span.view).abs() > 0.5,
            None => true,
        };
        let track_changed = self.tracks_index != Some(index);
        if !view_changed && !track_changed {
            return;
        }
        self.tracks_view = Some(span.view);
        self.tracks_index = Some(index);
        if self.hand_at.is_some_and(|at| at.elapsed() < HANDS_OFF) {
            return;
        }
        self.track_at = rip.follow_offset(span.view, self.track_offset);
        if let Some(offset) = self.track_at {
            self.placed = Some(offset);
            if let Some(waker) = &self.waker {
                waker.wake();
            }
        }
    }

    /// A move this window asked for is not a hand. The list starting at the
    /// top is not one either.
    #[cfg(any(test, feature = "show"))]
    fn scrolled(&mut self, name: &str, offset: f32) {
        if name != "Tracks" {
            return;
        }
        self.track_offset = offset;
        if let Some(want) = self.placed {
            if (want - offset).abs() < 1.0 {
                self.placed = None;
            }
            return;
        }
        if offset < 0.5 && self.hand_at.is_none() && self.tracks_index.is_none() {
            return;
        }
        self.hand_at = Some(Instant::now());
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        Some((false, vec![C::role(cmd::SETTINGS, Role::Settings), C::role(cmd::ABOUT, Role::About)]))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        match id {
            cmd::SETTINGS => self.open_settings(window),
            cmd::ABOUT => {
                let about = vergence_widgets::about::About::new(
                    APP_ID,
                    "Deadwax",
                    env!("CARGO_PKG_VERSION"),
                    "Shows where a rip stands: the disc, the rip, and filing it.",
                    self.theme(),
                );
                window.open_window(vergence_widgets::window(about));
            }
            _ => {}
        }
    }
}

/// The look on this desktop. A rip's own choices are not in this window yet.
struct DeadwaxRows;

impl Rows for DeadwaxRows {
    fn parts(&self, text: &str) -> Vec<Part> {
        let opacity = vergence_ui::opacity_setting(text, "[appearance]");
        let locked = vergence_ui::desktop_pick(text).map(|light| {
            format!("{} for every app: Settings > Appearance > Style", if light { "Light" } else { "Dark" })
        });
        let styles = vec![Choice::text("Dark", "dark"), Choice::text("Light", "light")];
        vec![Part {
            title: "On this desktop".into(),
            rows: vec![
                Row::new(
                    "style",
                    "Style",
                    "While the desktop's Style is App default.",
                    Control::Choose {
                        choices: styles.clone(),
                        desktop: Some("Built-in (Dark)".into()),
                        app_default: 0,
                    },
                )
                .locked(locked.clone()),
                Row::new(
                    "bar-style",
                    "Title bar",
                    "",
                    Control::Choose { choices: styles, desktop: Some("Built-in (Dark)".into()), app_default: 0 },
                )
                .locked(locked),
                Row::new(
                    "opacity",
                    "Opacity",
                    "30 to 100: how much of the window's ground shows; the text stays as it is.",
                    Control::Percent {
                        min: 30,
                        desktop: format!("Desktop default ({:.0})", opacity * 100.0),
                        now: (opacity * 100.0).round() as u32,
                    },
                ),
                Row::new(
                    "",
                    "Window places",
                    "Where the desktop puts Deadwax's windows, for each set of screens.",
                    Control::Button { label: "Forget…".into(), id: 1 },
                ),
            ],
        }]
    }

    fn button(&self, id: u32) {
        if id == 1 {
            let _ =
                std::process::Command::new("vergence-settings").args(["--page", "windows", "--forget", APP_ID]).spawn();
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("vergence-deadwax {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let mut app = Deadwax::new();
    #[cfg(feature = "show")]
    apply_show(&mut app, std::env::var("DEADWAX_SHOW").ok().as_deref());
    #[cfg(not(feature = "show"))]
    {
        app.disc.page = disc::page_from_env();
        app.note = startup_note(&app.disc.page);
    }
    if let Err(e) = vergence_widgets::run(app, OPENING) {
        eprintln!("vergence-deadwax: {e}");
        std::process::exit(1);
    }
}

/// The drive's name from sysfs, for the bar. `found_device` and `identity`
/// do not open the device. None when the machine shows no drive. The
/// picture build names a drive of its own and does not ask the machine.
#[cfg(not(feature = "show"))]
fn startup_note(page: &disc::Page) -> String {
    note_for(page, probed_model().as_deref())
}

/// The bar's drive line. Until a drive is read, the model alone: nothing
/// here has looked in the tray, and no offset is shown that was not
/// measured or saved. A disc with no saved offset says so.
fn note_for(page: &disc::Page, model: Option<&str>) -> String {
    match page {
        disc::Page::Measure => bar::drive_unmeasured(model.unwrap_or("CD in")),
        _ => model.unwrap_or("").into(),
    }
}

/// Dark while the desktop's Style is App default. A desktop Light or Dark
/// still forces the window, and so does this app's own style.
fn look(text: &str) -> (Theme, BarStyle) {
    (Theme::from_desktop(text, true, SECTION), vergence_ui::bar_style_setting(text, SECTION, BarStyle::Dark))
}

/// `DEADWAX_SHOW` for the picture build. `rip` and `reread` are the rip in
/// progress. `stop` is that page with the question open. The others are the
/// Disc page. None of them opens a drive, and none invents an offset.
#[cfg(any(test, feature = "show"))]
fn apply_show(app: &mut Deadwax, name: Option<&str>) {
    app.tracks_view = None;
    app.tracks_index = None;
    app.track_offset = 0.0;
    app.placed = None;
    app.hand_at = None;
    app.track_at = None;
    app.ask_on_open = false;
    match name {
        Some("rip" | "reread" | "stop") => {
            app.step = bar::RIP;
            app.rip = Some(rip::reread());
            app.intake = None;
            app.ask_on_open = name == Some("stop");
            // An unknown name is an empty tray. The bar names the picture's drive.
            app.disc.page = disc::page_from_env();
        }
        Some("intake") => {
            app.step = bar::INTAKE;
            app.rip = None;
            app.intake = Some(intake::done());
            app.disc.page = disc::Page::Empty;
        }
        other => {
            app.step = bar::DISC;
            app.rip = None;
            app.intake = None;
            app.disc.page = disc::page_named(other);
        }
    }
    app.note = note_for(&app.disc.page, Some(SHOW_DRIVE));
}

#[cfg(not(feature = "show"))]
fn probed_model() -> Option<String> {
    let device = vergence_deadwax::drive::found_device()?;
    let id = vergence_deadwax::drive::identity(&device)?;
    let model = bar::model_words(&id.model);
    (!model.is_empty()).then_some(model)
}

#[cfg(test)]
mod tests {
    use vergence_ui::{BarStyle, Role};
    use vergence_widgets::prefs::{Control, Rows};

    use super::*;

    #[test]
    fn the_window_opens_on_disc() {
        let app = Deadwax::new();
        assert_eq!(app.bus_needs(), vergence_protocol::bus::OLDEST_SERVER);
        assert!(vergence_protocol::bus::VERSION >= app.bus_needs());
        assert!(!app.under_bar());
        assert_eq!(app.title(), "Deadwax");
        assert_eq!(app.opening_size(), Some(OPENING));
        assert_eq!(app.style().min, MIN);
        assert_eq!(app.bar_row(), Some(bar_for(bar::DISC, "")));
        assert_eq!(disc::status(&app.disc.page), Some(disc::INSERT));
        assert_eq!(disc::actions(&app.disc.page).rip, None);
        let Some((terminal, commands)) = app.commands() else { panic!("the app menu") };
        assert!(!terminal);
        assert!(commands.iter().any(|c| c.role == Role::Settings));
        assert!(commands.iter().any(|c| c.role == Role::About));
        assert!(commands.iter().all(|c| c.role != Role::NewTab));
    }

    #[test]
    fn an_unread_window_names_the_drive_and_no_offset() {
        assert_eq!(note_for(&disc::Page::Empty, Some("BD-RW BDR-209D")), "BD-RW BDR-209D");
        assert_eq!(note_for(&disc::Page::Reading, None), "");
        assert_eq!(note_for(&disc::page_named(Some("match")), Some("BD-RW BDR-209D")), "BD-RW BDR-209D");
        assert_eq!(note_for(&disc::Page::Measure, Some("BD-RW BDR-209D")), "BD-RW BDR-209D · offset not measured yet");
    }

    #[test]
    fn dark_while_the_desktop_leaves_the_choice() {
        let (theme, bar) = look("");
        assert!(theme.dark);
        assert_eq!(bar, BarStyle::Dark);
        let (forced, bar) = look("[appearance]\ncolor-scheme = \"light\"\n");
        assert!(!forced.dark);
        assert_eq!(bar, BarStyle::Desktop);
        let (forced, _) = look("[appearance]\ncolor-scheme = \"dark\"\n");
        assert!(forced.dark);
        let (own, bar) = look("[deadwax]\nstyle = \"light\"\nbar-style = \"light\"\n");
        assert!(!own.dark);
        assert_eq!(bar, BarStyle::Light);

        let parts = DeadwaxRows.parts("");
        for key in ["style", "bar-style"] {
            let row = parts.iter().flat_map(|p| &p.rows).find(|r| r.key == key).unwrap();
            let Control::Choose { desktop, .. } = &row.control else { panic!("{key}") };
            assert_eq!(desktop.as_deref(), Some("Built-in (Dark)"));
        }
    }

    #[test]
    fn a_shown_rip_is_the_rip_step_and_stopping_returns_to_the_disc() {
        let mut app = Deadwax::new();
        apply_show(&mut app, Some("reread"));
        assert!(app.rip.is_some());
        assert!(app.intake.is_none());
        assert_eq!(app.step, bar::RIP);
        assert_eq!(app.note, SHOW_DRIVE);
        let _ = app.view(&look("").0);

        apply_show(&mut app, Some("stop"));
        assert!(app.ask_on_open);
        app.stopped();
        assert!(app.rip.is_none());
        assert_eq!(app.step, bar::DISC);
        assert_eq!(app.disc.page.kind(), disc::Kind::Match);
        assert_eq!(app.disc.notice.as_deref(), Some(disc::STOPPED));
        assert_eq!(app.disc.partial.as_deref(), Some("~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)"));
        let _ = app.view(&look("").0);
    }

    #[test]
    fn the_list_follows_the_track_in_hand_once() {
        let mut app = Deadwax::new();
        apply_show(&mut app, Some("reread"));
        let span = vergence_widgets::ScrollSpan { content: 384.0, view: 305.0, across: 1120.0 };
        app.scroll_span("Tracks", span);
        let place = app.scroll_to();
        assert_eq!(place.len(), 1);
        assert_eq!(place[0].0, "Tracks");
        assert!((place[0].1 - 79.0).abs() < 0.5, "{}", place[0].1);
        assert!(app.scroll_to().is_empty());
        app.scroll_span("Tracks", span);
        assert!(app.scroll_to().is_empty());
    }

    #[test]
    fn the_list_follows_again_when_it_gets_shorter_unless_a_hand_moved_it() {
        let mut app = Deadwax::new();
        apply_show(&mut app, Some("reread"));
        let tall = vergence_widgets::ScrollSpan { content: 384.0, view: 305.0, across: 1120.0 };
        let short = vergence_widgets::ScrollSpan { content: 384.0, view: 125.0, across: 1120.0 };
        app.scroll_span("Tracks", tall);
        let at = app.scroll_to()[0].1;
        app.scrolled("Tracks", at);
        app.scroll_span("Tracks", short);
        let again = app.scroll_to()[0].1;
        assert!(again > at + 1.0, "{again} after {at}");

        let mut app = Deadwax::new();
        apply_show(&mut app, Some("reread"));
        app.scroll_span("Tracks", tall);
        let at = app.scroll_to()[0].1;
        app.scrolled("Tracks", at);
        app.scrolled("Tracks", at - 30.0);
        app.scroll_span("Tracks", short);
        assert!(app.scroll_to().is_empty());
    }

    #[test]
    fn a_shown_intake_is_the_intake_step_and_names_the_picture_drive() {
        let mut app = Deadwax::new();
        apply_show(&mut app, Some("intake"));
        assert!(app.intake.is_some());
        assert!(app.rip.is_none());
        assert_eq!(app.step, bar::INTAKE);
        assert_eq!(app.note, SHOW_DRIVE);
        let _ = app.view(&look("").0);
        apply_show(&mut app, Some("measure"));
        assert!(app.intake.is_none());
        assert_eq!(app.step, bar::DISC);
        assert_eq!(app.note, format!("{SHOW_DRIVE} · offset not measured yet"));
    }
}
