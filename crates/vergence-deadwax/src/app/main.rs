//! Deadwax's window. The desktop draws the bar: the name, then Disc, Rip
//! and Intake as steps that are only shown, and the drive as quiet text.
//! A screen reader cannot read that bar, so the page is named Disc and the
//! empty tray says so. Preferences is in the app menu (the toolkit's
//! Settings). This window draws no bar of its own.
//!
//! Startup may name a drive from sysfs. It does not open one.

mod bar;
/// The drive and the lookups. Tests and the picture build leave both out.
#[cfg(not(any(test, feature = "show")))]
mod device;
mod disc;
/// Letters from workers. The picture build has no workers.
#[cfg(any(test, not(feature = "show")))]
mod inbox;
mod intake;
/// The window's worker. Tests and the picture build leave it out, so a
/// scenario never opens the drive.
#[cfg(not(any(test, feature = "show")))]
mod live;
/// Lyrics after a rip. The picture build asks for none.
#[cfg(any(test, not(feature = "show")))]
mod lyrics;
mod rip;
/// The rip a window asked for. The picture build does not carry it: that
/// binary never files an album. Tests still run it, including under `show`.
#[cfg(any(test, not(feature = "show")))]
mod run;
mod settings;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use vergence_ui::{AppCommand as C, BarStyle, Role};
use vergence_widgets::prefs::Prefs;
use vergence_widgets::{Element, Program, Theme, Window};

use bar::bar_for;

/// The content size to open at: the Avalonia window's width, and a height that
/// leaves room above and below on a 1920×1080 screen (AlbumWall's too). The
/// server centers it, and fits it to a smaller screen.
const OPENING: (u32, u32) = (1444, 968);
/// Small enough that the window, its bar and the dock still fit on a
/// 1920×1080 screen at 1.25 (1536×864 points).
const MIN: (f64, f64) = (1000.0, 640.0);

const APP_ID: &str = "vergence-deadwax";
const SECTION: &str = "[deadwax]";

mod cmd {
    pub const SETTINGS: u32 = 1;
    pub const ABOUT: u32 = 2;
    pub const KEYS: u32 = 3;
}

struct Deadwax {
    /// Disc from the moment the window opens.
    step: u32,
    /// The bar's drive line. Empty until a drive is named from sysfs.
    note: String,
    disc: disc::Disc,
    prefs_open: Rc<Cell<bool>>,
    /// Asks an open Settings window to turn to Keys.
    prefs_ask: Rc<settings::PrefsAsk>,
    /// The content width, so the right column can be laid out to it. The
    /// toolkit reports the size before asking for the view.
    content_w: f32,
    /// The rip being shown. None until one starts, or a picture names one.
    rip: Option<rip::Rip>,
    /// What was filed.
    intake: Option<intake::Intake>,
    /// Open the stop question once the window is on screen. Pictures only.
    #[cfg(any(test, feature = "show"))]
    ask_on_open: bool,
    #[cfg(any(test, feature = "show"))]
    asking: bool,
    #[cfg(any(test, feature = "show"))]
    stop_said: Rc<Cell<Option<vergence_widgets::ask::Said>>>,
    waker: Option<vergence_widgets::Waker>,
    /// The track list's viewport the last time it was followed, and which track.
    tracks_view: Option<f32>,
    tracks_index: Option<usize>,
    /// Where that list sits. A hand's move is left alone for [`HANDS_OFF`].
    track_offset: f32,
    placed: Option<f32>,
    hand_at: Option<Instant>,
    /// Where to put that list, taken once at the next layout.
    track_at: Option<f32>,
    /// Where the engine log sits, and where to put it so its newest line shows.
    log_offset: f32,
    log_placed: Option<f32>,
    log_hand_at: Option<Instant>,
    log_at: Option<f32>,
    /// The worker. Tests and the picture build have none.
    #[cfg(not(any(test, feature = "show")))]
    seat: live::Seat,
}

/// After a hand moves a list, leave it there this long.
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
            prefs_ask: Rc::new(settings::PrefsAsk::default()),
            content_w: OPENING.0 as f32,
            rip: None,
            intake: None,
            #[cfg(any(test, feature = "show"))]
            ask_on_open: false,
            #[cfg(any(test, feature = "show"))]
            asking: false,
            #[cfg(any(test, feature = "show"))]
            stop_said: Rc::new(Cell::new(None)),
            waker: None,
            tracks_view: None,
            tracks_index: None,
            track_offset: 0.0,
            placed: None,
            hand_at: None,
            track_at: None,
            log_offset: 0.0,
            log_placed: None,
            log_hand_at: None,
            log_at: None,
            #[cfg(not(any(test, feature = "show")))]
            seat: live::Seat::new(),
        }
    }

    /// Moves the track list to the track in hand when it is another track
    /// than last time, or the list changed size.
    fn follow_track(&mut self, resized: bool) {
        let Some(view) = self.tracks_view else { return };
        let still = self.theme().reduced_motion;
        let Some(rip) = &mut self.rip else { return };
        let Some(index) = rip.active_index() else { return };
        if !resized && self.tracks_index == Some(index) {
            return;
        }
        let first = self.tracks_index.replace(index).is_none();
        let hand = self.hand_at.is_some_and(|at| at.elapsed() < HANDS_OFF);
        let to = if hand { None } else { rip.follow_offset(view, self.track_offset) };
        if resized || first {
            // No track went by, so nothing is shown to move.
            rip.turn_to(index, None, true);
            self.track_at = to;
            self.placed = to.or(self.placed);
        } else {
            rip.turn_to(index, to.map(|to| (self.track_offset, to)), still);
        }
    }

    /// The engine log follows its newest line. A short log stays where it
    /// is, and a hand's move is left alone for [`HANDS_OFF`].
    fn follow_log(&mut self, span: vergence_widgets::ScrollSpan) {
        if span.view < 1.0 {
            return;
        }
        if self.log_hand_at.is_some_and(|at| at.elapsed() < HANDS_OFF) {
            return;
        }
        let want = (span.content - span.view).max(0.0);
        if (want - self.log_offset).abs() < 0.5 {
            return;
        }
        self.log_at = Some(want);
        self.log_placed = Some(want);
        if let Some(waker) = &self.waker {
            waker.wake();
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

    /// Settings, at its Keys page when `keys`: turned to it if it is open.
    fn open_settings(&self, keys: bool, window: &mut Window) {
        self.prefs_ask.keys.set(keys);
        if self.prefs_open.get() {
            if let Some(waker) = self.prefs_ask.waker.borrow().as_ref() {
                waker.wake();
            }
            return;
        }
        let rows = Box::new(settings::DeadwaxRows::new(self.prefs_ask.clone()));
        let prefs = Prefs::new("Deadwax", APP_ID, SECTION, false, rows, self.prefs_open.clone());
        let prefs = if self.prefs_ask.keys.take() { prefs.at(settings::KEYS_PAGE) } else { prefs };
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
        if let Some(page) = &self.intake {
            return intake::view(page, theme).name(bar::spoken_step(self.step));
        }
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
        live::on_message(self, message, window);
    }

    fn waker(&mut self, waker: vergence_widgets::Waker) {
        self.waker = Some(waker);
        #[cfg(not(any(test, feature = "show")))]
        live::on_waker(self);
    }

    fn seen(&mut self, seen: bool, window: &mut Window) {
        #[cfg(any(test, feature = "show"))]
        if seen && self.ask_on_open {
            self.ask_on_open = false;
            self.ask_stop(window);
        }
        #[cfg(not(any(test, feature = "show")))]
        {
            let _ = window;
            live::on_seen(self, seen);
        }
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        #[cfg(any(test, feature = "show"))]
        if let Some(said) = self.stop_said.take() {
            self.asking = false;
            if said == vergence_widgets::ask::Said::Go {
                self.stopped();
            }
            return true;
        }
        #[cfg(not(any(test, feature = "show")))]
        let from_live = live::on_woken(self, window);
        #[cfg(any(test, feature = "show"))]
        let from_live = {
            let _ = window;
            false
        };
        // The next track is news of the rip, not of the list's size.
        self.follow_track(false);
        // A list's place was worked out after this frame was laid out.
        from_live || self.track_at.is_some() || self.log_at.is_some() || self.animating()
    }

    fn animating(&self) -> bool {
        self.rip.as_ref().is_some_and(rip::Rip::moving)
    }

    /// The track list follows the track in hand. The engine log follows its
    /// newest line. A hand's own move is left where it was put for [`HANDS_OFF`].
    fn scroll_to(&mut self) -> Vec<(String, f32)> {
        let mut places = Vec::new();
        if let Some(offset) = self.track_at.take() {
            places.push(("Tracks".into(), offset));
        } else if let Some(offset) = self.rip.as_mut().and_then(|rip| rip.list_place(Instant::now())) {
            self.placed = Some(offset);
            places.push(("Tracks".into(), offset));
        }
        if let Some(offset) = self.log_at.take() {
            places.push(("Engine log".into(), offset));
        }
        places
    }

    fn scroll_span(&mut self, name: &str, span: vergence_widgets::ScrollSpan) {
        if name == "Engine log" {
            self.follow_log(span);
            return;
        }
        if name != "Tracks" || span.view < 1.0 {
            return;
        }
        let resized = self.tracks_view.is_none_or(|view| (view - span.view).abs() > 0.5);
        self.tracks_view = Some(span.view);
        self.follow_track(resized);
        if self.track_at.is_some()
            && let Some(waker) = &self.waker
        {
            waker.wake();
        }
    }

    /// A move this window asked for is not a hand. A list starting at the
    /// top is not one either.
    fn close_asked(&mut self, window: &mut Window) -> bool {
        #[cfg(not(any(test, feature = "show")))]
        {
            live::close_asked(self, window)
        }
        #[cfg(any(test, feature = "show"))]
        {
            let _ = window;
            true
        }
    }

    fn scrolled(&mut self, name: &str, offset: f32) {
        if name == "Engine log" {
            self.log_offset = offset;
            if let Some(want) = self.log_placed {
                if (want - offset).abs() < 1.0 {
                    self.log_placed = None;
                }
                return;
            }
            if offset < 0.5 && self.log_hand_at.is_none() {
                return;
            }
            self.log_hand_at = Some(Instant::now());
            return;
        }
        if name != "Tracks" {
            return;
        }
        let before = std::mem::replace(&mut self.track_offset, offset);
        if let Some(want) = self.placed {
            if (want - offset).abs() < 1.0 {
                self.placed = None;
            }
            return;
        }
        // Where it was already: a list's first place is told too, and no hand
        // put it there. (Taken for one, the list stopped following.)
        if (offset - before).abs() < 0.5 {
            return;
        }
        self.hand_at = Some(Instant::now());
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        Some((
            false,
            vec![
                C::own(cmd::KEYS, "View", "Keys…", "F1"),
                C::role(cmd::SETTINGS, Role::Settings),
                C::role(cmd::ABOUT, Role::About),
            ],
        ))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        match id {
            cmd::SETTINGS => self.open_settings(false, window),
            cmd::KEYS => self.open_settings(true, window),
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
    let ran = vergence_widgets::run(app, OPENING);
    #[cfg(all(not(test), not(feature = "show")))]
    device::leave();
    if let Err(e) = ran {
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
    app.log_offset = 0.0;
    app.log_placed = None;
    app.log_hand_at = None;
    app.log_at = None;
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
        assert!(commands.iter().any(|c| c.keys == "F1"));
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

        let pages = settings::DeadwaxRows::new(Rc::new(settings::PrefsAsk::default())).pages("");
        let desktop = pages.iter().find(|page| page.title == "On this desktop").unwrap();
        for key in ["style", "bar-style"] {
            let row = desktop.parts.iter().flat_map(|part| &part.rows).find(|row| row.key == key).unwrap();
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

    /// The list keeps its size for a whole rip, so its size is told once.
    #[test]
    fn the_list_follows_the_next_track_when_its_size_stays() {
        use vergence_deadwax::toc::{Toc, TocTrack};
        let tracks = (0..16).map(|i| TocTrack { number: i + 1, start_lsn: i * 9_000, is_audio: true }).collect();
        let toc = Toc::new(tracks, 16 * 9_000).unwrap();
        let rows = (1..=16).map(|n| (n, format!("Track {n}"), "2:00".into())).collect();
        let mut app = Deadwax::new();
        app.rip = Some(rip::Rip::begin("Long".into(), "Act".into(), rows, &toc));
        let span = vergence_widgets::ScrollSpan { content: 768.0, view: 200.0, across: 1120.0 };
        app.scroll_span("Tracks", span);
        let mut at = 0.0;
        for number in 1..=16 {
            let state = run::State { current: format!("Track {number}: reading."), ..Default::default() };
            app.rip.as_mut().unwrap().show(&state);
            app.follow_track(false);
            app.rip.as_mut().unwrap().settle();
            for (_, offset) in app.scroll_to() {
                at = offset;
                app.scrolled("Tracks", offset);
            }
            let top = (number - 1) as f32 * 48.0;
            assert!(top >= at && top + 48.0 <= at + 200.0, "track {number} at {top}, list at {at}");
        }
        assert_eq!(at, 568.0);
    }

    /// The words must not be swapped under the mark: the mark goes down its
    /// row exactly as fast as the list goes up.
    #[test]
    fn the_mark_holds_still_on_the_screen_while_the_list_moves() {
        let mut page = rip::reread();
        page.turn_to(5, None, true);
        page.turn_to(6, Some((192.0, 240.0)), false);
        let start = Instant::now();
        for ms in [0, 40, 90, 160, 230, 300, 400] {
            let now = start + Duration::from_millis(ms);
            let mark = page.marked_row(now).unwrap() * rip::ROW_H;
            let Some(list) = page.list_place(now) else { panic!("no place at {ms} ms") };
            assert!((mark - list - 48.0).abs() < 0.1, "at {ms} ms: mark {mark}, list {list}");
        }
        assert!(page.list_place(start + Duration::from_millis(500)).is_none(), "the last place is given once");
        assert_eq!(page.marked_row(start + Duration::from_millis(500)), Some(6.0));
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

    /// A list that fits is told of at its top; the log then takes its room.
    #[test]
    fn the_first_place_told_is_not_a_hand() {
        let mut app = Deadwax::new();
        apply_show(&mut app, Some("reread"));
        let fits = vergence_widgets::ScrollSpan { content: 384.0, view: 473.0, across: 1120.0 };
        app.scroll_span("Tracks", fits);
        assert!(app.scroll_to().is_empty());
        app.scrolled("Tracks", 0.0);
        app.scroll_span("Tracks", vergence_widgets::ScrollSpan { view: 305.0, ..fits });
        assert!((app.scroll_to()[0].1 - 79.0).abs() < 0.5);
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

    #[test]
    fn the_log_follows_its_newest_line_unless_a_hand_moved_it() {
        let mut app = Deadwax::new();
        apply_show(&mut app, Some("reread"));
        let short = vergence_widgets::ScrollSpan { content: 40.0, view: 160.0, across: 400.0 };
        app.scroll_span("Engine log", short);
        assert!(app.scroll_to().is_empty());

        let long = vergence_widgets::ScrollSpan { content: 400.0, view: 160.0, across: 400.0 };
        app.scroll_span("Engine log", long);
        let place = app.scroll_to();
        assert_eq!(place.len(), 1);
        assert_eq!(place[0].0, "Engine log");
        assert!((place[0].1 - 240.0).abs() < 0.5, "{}", place[0].1);
        assert!(app.scroll_to().is_empty());

        app.scrolled("Engine log", place[0].1);
        app.scroll_span("Engine log", long);
        assert!(app.scroll_to().is_empty());

        app.scrolled("Engine log", 10.0);
        let longer = vergence_widgets::ScrollSpan { content: 800.0, view: 160.0, across: 400.0 };
        app.scroll_span("Engine log", longer);
        assert!(app.scroll_to().is_empty());
    }
}
