//! Deadwax's window. The desktop draws the bar: the name, then Disc, Rip
//! and Intake as steps that are only shown, and the drive as quiet text
//! once one is open. A screen reader cannot read that bar, so the window
//! says the step. Preferences is in the app menu (the toolkit's Settings).
//! This window draws no bar of its own, and it does not open a drive.

mod bar;

use std::cell::Cell;
use std::rc::Rc;

use vergence_ui::{AppCommand as C, BarStyle, Role};
use vergence_widgets::prefs::{Choice, Control, Part, Prefs, Row, Rows};
use vergence_widgets::{Element, Length, Padding, Program, Theme, Window, column, label};

use bar::{BUS_NEEDS, bar_for, spoken_step};

const APP_ID: &str = "vergence-deadwax";
const SECTION: &str = "[deadwax]";

mod cmd {
    pub const SETTINGS: u32 = 1;
    pub const ABOUT: u32 = 2;
}

/// No widget sends one yet.
#[derive(Debug, Clone)]
enum Msg {}

struct Deadwax {
    /// 0 until something has begun.
    step: u32,
    /// The open drive's name and sample offset. None until one is open.
    /// Nothing here opens a drive.
    drive: Option<(String, i32)>,
    prefs_open: Rc<Cell<bool>>,
}

impl Deadwax {
    fn new() -> Deadwax {
        Deadwax { step: 0, drive: None, prefs_open: Rc::new(Cell::new(false)) }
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
    type Message = Msg;

    fn title(&self) -> String {
        "Deadwax".into()
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    fn bus_needs(&self) -> u32 {
        BUS_NEEDS
    }

    fn theme(&self) -> Theme {
        Theme::from_desktop(&vergence_widgets::desktop_text(), false, SECTION)
    }

    fn bar_style(&self) -> Option<BarStyle> {
        Some(vergence_ui::bar_style_setting(&vergence_widgets::desktop_text(), SECTION, BarStyle::Light))
    }

    /// The desktop draws this. No lead and no trail: no gear, no strip of our own.
    fn bar_row(&self) -> Option<vergence_ui::BarRow> {
        let drive = self.drive.as_ref().map(|(name, offset)| (name.as_str(), *offset));
        Some(bar_for(self.step, drive))
    }

    fn view(&self, _t: &Theme) -> Element<Msg> {
        column(vec![label(spoken_step(self.step)).size(22.0).weight(600)])
            .padding(Padding::all(24.0))
            .width(Length::FILL)
            .height(Length::FILL)
    }

    fn update(&mut self, message: Msg, _window: &mut Window) {
        match message {}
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
                        desktop: Some("Built-in (Light)".into()),
                        app_default: 0,
                    },
                )
                .locked(locked.clone()),
                Row::new(
                    "bar-style",
                    "Title bar",
                    "",
                    Control::Choose { choices: styles, desktop: Some("Built-in (Light)".into()), app_default: 0 },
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
    if let Err(e) = vergence_widgets::run(Deadwax::new(), (720, 480)) {
        eprintln!("vergence-deadwax: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use vergence_ui::Role;

    use super::*;

    #[test]
    fn the_window_starts_with_nothing_begun() {
        let app = Deadwax::new();
        assert_eq!(app.bus_needs(), 72);
        assert!(vergence_protocol::bus::VERSION >= app.bus_needs());
        assert!(!app.under_bar());
        assert_eq!(app.title(), "Deadwax");
        assert_eq!(app.bar_row(), Some(bar_for(0, None)));
        assert_eq!(spoken_step(app.step), "Nothing has begun");
        let Some((terminal, commands)) = app.commands() else { panic!("the app menu") };
        assert!(!terminal);
        assert!(commands.iter().any(|c| c.role == Role::Settings));
        assert!(commands.iter().any(|c| c.role == Role::About));
        assert!(commands.iter().all(|c| c.role != Role::NewTab));
    }
}
