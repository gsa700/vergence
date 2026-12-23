//! Deadwax's window. The desktop draws the bar: the name, then Disc, Rip
//! and Intake as steps that are only shown, and the drive as quiet text.
//! A screen reader cannot read that bar, so the page is named Disc and the
//! empty tray says so. Preferences is in the app menu (the toolkit's
//! Settings). This window draws no bar of its own.
//!
//! Startup may name a drive from sysfs. It does not open one.

mod bar;
mod disc;

use std::cell::Cell;
use std::rc::Rc;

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
}

impl Deadwax {
    fn new() -> Deadwax {
        Deadwax {
            step: bar::DISC,
            note: String::new(),
            disc: disc::Disc::empty(),
            prefs_open: Rc::new(Cell::new(false)),
            content_w: OPENING.0 as f32,
        }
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
        disc::view(&self.disc, theme, self.content_w).name(bar::spoken_step(self.step))
    }

    fn update(&mut self, message: Self::Message, _window: &mut Window) {
        disc::update(&mut self.disc, message);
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
    app.disc.page = disc::page_from_env();
    app.note = startup_note(&app.disc.page);
    if let Err(e) = vergence_widgets::run(app, OPENING) {
        eprintln!("vergence-deadwax: {e}");
        std::process::exit(1);
    }
}

/// The drive's name from sysfs, for the bar. `found_device` and `identity`
/// do not open the device. None when the machine shows no drive.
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
}
