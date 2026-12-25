//! FileView's settings: its rows in the settings window (FilesRows), the
//! window opened, and a key written to desktop.toml's `[files]`. The window
//! itself is in main.rs.

use vergence_widgets::Window;
use vergence_widgets::prefs::{Choice, Control, Part, Prefs, Row, Rows};

use crate::{APP_ID, SECTION, Viewer};

pub(crate) struct FilesRows;

impl Rows for FilesRows {
    fn parts(&self, text: &str) -> Vec<Part> {
        let opacity = vergence_ui::opacity_setting(text, "[appearance]");
        let locked = vergence_ui::desktop_pick(text).map(|light| {
            format!("{} for every app: Settings > Appearance > Style", if light { "Light" } else { "Dark" })
        });
        let solid = (vergence_ui::opacity_setting(text, SECTION) >= 1.0)
            .then(|| "The frame is solid: Opacity below 100 makes it glass".to_string());
        let styles = vec![Choice::text("Dark", "dark"), Choice::text("Light", "light")];
        vec![
            Part {
                title: "FileView".into(),
                rows: vec![
                    Row::new(
                        "view",
                        "New windows show",
                        "A folder as a list or as icons.",
                        Control::Choose {
                            choices: vec![Choice::text("A list", "list"), Choice::text("Icons", "icons")],
                            desktop: None,
                            app_default: 0,
                        },
                    ),
                    Row::new(
                        "preview-pane",
                        "Preview pane",
                        "The chosen file at the window's right.",
                        Control::Switch { default: false },
                    ),
                    Row::new(
                        "preview-autoplay",
                        "Play sounds in the preview",
                        "Space on a sound file plays it at once.",
                        Control::Switch { default: true },
                    ),
                    Row::new(
                        "hidden",
                        "Hidden files",
                        "Names that start with a dot.",
                        Control::Switch { default: false },
                    ),
                    Row::new(
                        "row-size",
                        "Row size",
                        "How tall the list's rows are.",
                        Control::Choose {
                            choices: vec![
                                Choice::text("Small", "small"),
                                Choice::text("Medium", "medium"),
                                Choice::text("Large", "large"),
                            ],
                            desktop: None,
                            app_default: 1,
                        },
                    ),
                    Row::new(
                        "group-by",
                        "Group by",
                        "The list under headings: by kind (Folders, Documents, Pictures…), by date (Today, Yesterday…), by size, or none.",
                        Control::Choose {
                            choices: vec![
                                Choice::text("Kind", "kind"),
                                Choice::text("Date", "date"),
                                Choice::text("Size", "size"),
                                Choice::text("None", "none"),
                            ],
                            desktop: None,
                            app_default: 0,
                        },
                    ),
                    Row::new(
                        "recent",
                        "Recent in the sidebar",
                        "The files opened most lately, under the sidebar's Locations.",
                        Control::Switch { default: true },
                    ),
                ],
            },
            Part {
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
                        Control::Choose { choices: styles, desktop: Some("Built-in (Dark)".into()), app_default: 0 },
                    )
                    .locked(locked),
                    Row::new(
                        "opacity",
                        "Opacity",
                        "30 to 100: below 100 the frame around the files is frosted glass; the files keep a solid page.",
                        Control::Percent {
                            min: 30,
                            desktop: format!("Desktop default ({:.0})", opacity * 100.0),
                            now: (opacity * 100.0).round() as u32,
                        },
                    ),
                    Row::new(
                        "frost",
                        "Frost",
                        "0 to 100: how milky the glass frame is.",
                        Control::Percent {
                            min: 0,
                            desktop: format!("Built-in ({:.0})", crate::view::FROST * 100.0),
                            now: (crate::view::FROST * 100.0).round() as u32,
                        },
                    )
                    .locked(solid),
                    Row::new(
                        "",
                        "Window places",
                        "Where the desktop puts FileView's windows, for each set of screens.",
                        Control::Button { label: "Forget…".into(), id: 1 },
                    ),
                ],
            },
        ]
    }

    fn button(&self, id: u32) {
        if id == 1 {
            let _ = crate::start(
                std::process::Command::new("vergence-settings").args(["--page", "windows", "--forget", APP_ID]),
            );
        }
    }
}

impl Viewer {
    pub(crate) fn write_key(&mut self, key: &str, value: Option<&str>) {
        let Some(path) = vergence_widgets::prefs::desktop_path() else { return };
        match vergence_config::change_text(&path, |text| Some(vergence_config::set_key(text, SECTION, key, value))) {
            // Seen at once, not at the next look at the file: what is in effect, as it is read.
            Ok(Some(_)) => self.desktop = vergence_config::effective_text_with(Some(&path)),
            Ok(None) => {}
            // Said in the window (APP-30).
            Err(e) => self.notice = Some(vergence_widgets::words::not_kept(&e)),
        }
    }

    pub(crate) fn open_settings(&mut self, window: &mut Window) {
        if self.prefs_open.get() {
            return;
        }
        let waker = self.waker.clone();
        let prefs = Prefs::new("FileView", APP_ID, SECTION, false, Box::new(FilesRows), self.prefs_open.clone())
            .on_write(move || {
                if let Some(w) = &waker {
                    w.wake();
                }
            });
        window.open_window(vergence_widgets::window(prefs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why the Frost row takes no change, from desktop.toml's text.
    fn frost_locked(text: &str) -> bool {
        let parts = FilesRows.parts(text);
        parts.iter().flat_map(|p| &p.rows).find(|r| r.key == "frost").expect("a Frost row").locked.is_some()
    }

    /// Frost is offered only while there is glass, by FileView's own opacity
    /// or the desktop's.
    #[test]
    fn frost_waits_for_a_glass_frame() {
        assert!(frost_locked(""));
        assert!(!frost_locked("[files]\nopacity = 0.3\n"));
        assert!(!frost_locked("[appearance]\nwindow-opacity = 0.8\n"));
        assert!(frost_locked("[files]\nopacity = 1\n[appearance]\nwindow-opacity = 0.8\n"));
    }

    #[test]
    fn frost_is_a_fraction_and_the_built_in_when_not_said() {
        use crate::view::{FROST, frost_setting};
        assert_eq!(frost_setting(""), FROST);
        assert_eq!(frost_setting("[files]\nfrost = 0.25\n"), 0.25);
        assert_eq!(frost_setting("[files]\nfrost = 7\n"), 1.0);
        assert_eq!(frost_setting("[files]\nfrost = milky\n"), FROST);
    }
}
