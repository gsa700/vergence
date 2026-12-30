//! An app's About window (tools milestone 1): its name, version, what it
//! is and its license, the same in every app of ours. The About role of the
//! app menu opens it; a dialog over the app's window.
//!
//! Only an app with a version of its own has one (Navigate, AlbumWall, Edit,
//! Terminal...: released when they change). A core app (FileView, Hardware,
//! Disks, Force Quit) is part of Vergence and has Vergence's version: its
//! menu says "About Vergence" and opens Settings › About ([`open_vergence_about`]).

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use vergence_scene::Image;

use crate::{
    Align, ButtonLook, Element, Length, Padding, Program, Theme, Waker, Window, button, column, label, panel, picture,
    row, scroll, space,
};

/// The icon's side, in points, and the space between it and the words.
const ICON: f32 = 96.0;
const GAP: f32 = 20.0;
/// The window's least width with no icon; with one it is wider by the icon
/// and the gap, so the words wrap where they would without it.
const WIDTH: f32 = 380.0;
/// The largest icon file read, and the most pixels to a side it may decode to.
const MAX_FILE: u64 = 4 << 20;
const MAX_SIDE: u32 = 1024;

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
    icon: Icon,
    waker: Option<Waker>,
}

/// The app's icon: found as the window is made, so the window opens at its
/// size and nothing moves when the picture comes.
enum Icon {
    /// None is installed, or it could not be read: no place is kept for it.
    None,
    /// Its place kept while it is decoded, `pixels` to a side.
    Coming { file: PathBuf, pixels: u32, answer: Answer },
    /// Shown, decoded for `pixels` to a side.
    Shown { file: PathBuf, pixels: u32, image: Arc<Image> },
}

/// What the decoding thread leaves: nothing yet, or what it made of the file.
type Answer = Arc<Mutex<Option<Option<Arc<Image>>>>>;

/// The icon file decoded at `pixels` to a side, in the confined decoder: a
/// theme's files are anyone's.
fn decode(file: &Path, pixels: u32) -> Option<Arc<Image>> {
    if std::fs::metadata(file).ok()?.len() > MAX_FILE {
        return None;
    }
    let p = vergence_decode::decode_file(file, Some((pixels, pixels)))
        .map_err(|e| eprintln!("the icon {}: {e}", file.display()))
        .ok()?;
    let sound = (1..=MAX_SIDE).contains(&p.width) && (1..=MAX_SIDE).contains(&p.height);
    let frame = p.frames.into_iter().next().filter(|_| sound)?;
    Some(Arc::new(Image { width: p.width, height: p.height, rgba: frame.rgba }))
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
            // As the dock finds it: by the app's id, in the chosen theme, else
            // the app's own. The size matters only among a theme's pictures of
            // fixed sizes: large enough for a 2x screen.
            icon: vergence_shell::icons::find(&vergence_shell::icons::chosen_theme(), app_id, 2 * ICON as u32)
                .map_or(Icon::None, |file| Icon::Coming { file, pixels: 0, answer: Answer::default() }),
            waker: None,
        }
    }

    /// The window's least width, the icon's place in it if there is one.
    fn width(&self) -> f32 {
        if matches!(self.icon, Icon::None) { WIDTH } else { WIDTH + ICON + GAP }
    }

    /// The icon's place at the left, if there is one.
    fn icon(&self) -> Option<Element<Close>> {
        let side = Length::Fixed(ICON);
        match &self.icon {
            Icon::None => None,
            Icon::Coming { .. } => Some(space().width(side).height(side)),
            Icon::Shown { image, .. } => {
                Some(picture(image.clone()).width(side).height(side).name(format!("{} icon", self.name)))
            }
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

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /// Decoded for the pixels this screen shows it at; again on a screen of
    /// another scale, the old picture gone until then.
    fn scale(&mut self, scale: f32) -> bool {
        let want = ((ICON * scale).ceil() as u32).clamp(1, MAX_SIDE);
        let file = match &self.icon {
            Icon::Coming { file, pixels, .. } | Icon::Shown { file, pixels, .. } if *pixels != want => file.clone(),
            _ => return false,
        };
        let answer = Answer::default();
        self.icon = Icon::Coming { file: file.clone(), pixels: want, answer: answer.clone() };
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let image = decode(&file, want);
            *answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(image);
            if let Some(w) = waker {
                w.wake();
            }
        });
        true
    }

    fn woken(&mut self, _: &mut Window) -> bool {
        let Icon::Coming { file, pixels, answer } = &self.icon else { return false };
        let Some(image) = answer.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        self.icon = match image {
            Some(image) => Icon::Shown { file: file.clone(), pixels: *pixels, image },
            None => Icon::None,
        };
        true
    }

    fn view(&self, _: &Theme) -> Element<Close> {
        let words = column(vec![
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
        .width(Length::FILL);
        let content = match self.icon() {
            Some(icon) => row(vec![icon, words]).spacing(GAP).width(Length::FILL),
            None => words,
        };
        panel(scroll(content).name(self.title()).width(Length::FILL).height(Length::FILL))
            .padding(20.0)
            .radius(0.0)
            .width(Length::FILL)
            .height(Length::FILL)
    }

    fn update(&mut self, _: Close, window: &mut Window) {
        window.close();
    }

    /// As tall as its words need: a long sentence, or larger text.
    fn fit_content(&self) -> bool {
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: false,
            min: (self.width() as f64, 210.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(icon: Icon) -> About {
        About {
            app_id: "vergence-edit".into(),
            name: "Edit".into(),
            version: "1.0".into(),
            what: "A text editor.".into(),
            theme: Theme::default(),
            core: "1.0".into(),
            icon,
            waker: None,
        }
    }

    #[test]
    fn an_icon_has_its_place_before_it_comes_and_none_if_there_is_none() {
        let file = PathBuf::from("/nowhere/vergence-edit.svg");
        let none = about(Icon::None);
        assert!(none.icon().is_none());
        assert_eq!(none.width(), WIDTH);
        let coming = about(Icon::Coming { file: file.clone(), pixels: 96, answer: Answer::default() });
        let image = Arc::new(Image { width: 1, height: 1, rgba: vec![0; 4] });
        let shown = about(Icon::Shown { file, pixels: 96, image });
        for a in [&coming, &shown] {
            assert!(a.icon().is_some());
            assert_eq!(a.width(), WIDTH + ICON + GAP);
        }
    }

    #[test]
    fn it_is_decoded_once_for_a_scale() {
        let file = PathBuf::from("/nowhere/vergence-edit.svg");
        let mut a = about(Icon::Coming { file, pixels: 0, answer: Answer::default() });
        assert!(a.scale(1.5));
        assert!(matches!(a.icon, Icon::Coming { pixels: 144, .. }));
        assert!(!a.scale(1.5), "the same scale asks for nothing");
        assert!(!about(Icon::None).scale(2.0));
    }

    #[test]
    fn a_file_that_is_no_picture_is_no_icon() {
        assert!(decode(Path::new("/nowhere/vergence-edit.svg"), 96).is_none());
    }

    #[test]
    fn a_version_file_is_read_as_a_version_or_not_at_all() {
        assert_eq!(version_in("0.6.1pre2\n").as_deref(), Some("0.6.1pre2"));
        assert_eq!(version_in("  0.6.0  \nmore").as_deref(), Some("0.6.0"));
        assert_eq!(version_in(""), None);
        assert_eq!(version_in("<html>"), None);
        assert_eq!(version_in("0.6.0; rm -rf"), None);
    }
}
