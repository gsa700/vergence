//! An app's About window (tools milestone 1): its name, version, what it
//! is and its license, the same in every app of ours. The About role of the
//! app menu opens it; a dialog over the app's window.
//!
//! Only an app with a version of its own has one (Navigate, AlbumWall, Edit,
//! Terminal...: released when they change). A core app (FileView, Hardware,
//! Disks, Force Quit) is part of Vergence and has Vergence's version: its
//! menu says "About Vergence" and opens Settings › About ([`open_vergence_about`]).

use crate::{
    Align, ButtonLook, Element, Length, Padding, Program, Theme, Window, button, column, label, panel, row, space,
};

/// Vergence's version: the installed core's, read when asked. Never one
/// written into an app: an app package built against one core runs on the
/// next, and would name the old one. The core installs it as
/// `share/vergence/version` (tools/install.sh); from a checkout, with no
/// core installed beside the program, the toolkit's own is the answer.
pub fn vergence_version() -> String {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        candidates.push(bin.join("../share/vergence/version"));
    }
    candidates.push("/usr/local/share/vergence/version".into());
    candidates.push("/usr/share/vergence/version".into());
    candidates
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok().and_then(|s| version_in(&s)))
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

/// The version a version file holds: its first line, if it reads as one.
fn version_in(text: &str) -> Option<String> {
    let v = text.lines().next()?.trim();
    let ok = !v.is_empty()
        && v.len() <= 32
        && v.starts_with(|c: char| c.is_ascii_digit())
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    ok.then(|| v.to_string())
}

/// The core app's About: Settings › About, with Vergence's version and the
/// computer.
pub fn open_vergence_about() {
    if let Err(e) = std::process::Command::new("vergence-settings").args(["--page", "about"]).spawn() {
        eprintln!("Settings could not be opened: {e}");
    }
}

pub struct About {
    pub app_id: String,
    pub name: String,
    pub version: String,
    /// A sentence or two: what the app is.
    pub what: String,
    pub theme: Theme,
    /// The installed core's version, read as the window opens.
    core: String,
}

impl About {
    pub fn new(app_id: &str, name: &str, version: &str, what: &str, theme: Theme) -> About {
        About {
            app_id: app_id.into(),
            name: name.into(),
            version: version.into(),
            what: what.into(),
            theme,
            core: vergence_version(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Close;

impl Program for About {
    type Message = Close;

    fn title(&self) -> String {
        format!("About {}", self.name)
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn view(&self, _: &Theme) -> Element<Close> {
        panel(
            column(vec![
                label(self.name.clone()).size(20.0).weight(700),
                label(format!("Version {}", self.version)).size(12.0).dim(),
                label(self.what.clone()).wrap().width(Length::FILL),
                label(format!("For Vergence {}. Apache-2.0 OR GPL-2.0-or-later.", self.core))
                    .size(11.0)
                    .dim()
                    .wrap()
                    .width(Length::FILL),
                row(vec![
                    space().width(Length::FILL),
                    button(label("Close").size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press(Close)
                        .name("Close")
                        .takes_enter(),
                ])
                .align(Align::Center)
                .width(Length::FILL),
            ])
            .spacing(8.0)
            .width(Length::FILL),
        )
        .padding(20.0)
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
        .into()
    }

    fn update(&mut self, _: Close, window: &mut Window) {
        window.close();
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: false,
            min: (380.0, 210.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            glass: 0.0,
        }
    }
}

#[cfg(test)]
mod version_tests {
    use super::version_in;

    #[test]
    fn a_version_file_is_read_as_a_version_or_not_at_all() {
        assert_eq!(version_in("0.6.1pre2\n").as_deref(), Some("0.6.1pre2"));
        assert_eq!(version_in("  0.6.0  \nmore").as_deref(), Some("0.6.0"));
        assert_eq!(version_in(""), None);
        assert_eq!(version_in("<html>"), None);
        assert_eq!(version_in("0.6.0; rm -rf"), None);
    }
}
