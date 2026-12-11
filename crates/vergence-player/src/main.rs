//! The media player: a video or sound file opened and played in full.
//!
//! - **Playing**: the file is decoded apart (vergence-play's helper, by the
//!   system's GStreamer: Vergence ships no codecs), never in this process.
//!   A video's pictures go from the helper straight into a region of the
//!   window; the window holds the controls.
//! - **The window**: the picture on a dark ground, and under it play and
//!   pause, the time and a slider through the file, the volume, the whole
//!   screen. Space plays and pauses; Left and Right step five seconds; Up
//!   and Down the volume; M mutes; F the whole screen.
//! - **A decoder missing**: said in the window, naming what is missing.
//!
//! Start reading: `Player` (the state), its `view`, then `woken` (what the
//! helper told since the last look).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vergence_play::{Ask, State, Video};
use vergence_ui::{AppCommand as C, BarStyle, Role};
use vergence_widgets::toolbar::{Icon, tool};
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Region, Theme, Waker, Window, button, column, label,
    panel, region_view, row, slider, space, stack,
};

const APP_ID: &str = "vergence-player";
const SECTION: &str = "[player]";
/// A step by the arrow keys, in nanoseconds.
const STEP: u64 = 5_000_000_000;

mod cmd {
    pub const OPEN: u32 = 1;
    pub const CLOSE: u32 = 2;
    pub const PLAY: u32 = 10;
    pub const BACK: u32 = 11;
    pub const FORWARD: u32 = 12;
    pub const MUTE: u32 = 13;
    pub const FULLSCREEN: u32 = 14;
    pub const ABOUT: u32 = 41;
}

#[derive(Debug, Clone)]
enum Msg {
    Toggle,
    /// The slider dragged to this many seconds.
    Drag(f32),
    /// The slider let go.
    Dropped,
    Volume(f32),
    Mute,
    Fullscreen,
}

struct Player {
    desktop: String,
    waker: Option<Waker>,
    /// Files chosen in Open, for the window's thread to take.
    inbox: Arc<Mutex<Vec<PathBuf>>>,
    /// A file to open once the window can be woken.
    pending: Option<PathBuf>,
    path: Option<PathBuf>,
    video: Option<Video>,
    /// What the helper last told, as the view shows it.
    state: State,
    /// Why the file could not be opened at all.
    problem: Option<String>,
    /// Where the video's pictures go.
    region: Region,
    /// The slider while it is dragged, in seconds.
    dragging: Option<f32>,
    volume: f32,
    muted: bool,
    fullscreen: bool,
}

/// A time as a clock shows it: 1:05, 1:02:05.
fn clock(ns: u64) -> String {
    let s = ns / 1_000_000_000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

impl Player {
    fn new(file: Option<PathBuf>) -> Player {
        let p = vergence_widgets::prefs::desktop_path();
        Player {
            desktop: vergence_config::effective_text_with(p.as_deref()),
            waker: None,
            inbox: Arc::default(),
            pending: file,
            path: None,
            video: None,
            state: State::default(),
            problem: None,
            region: Region::new(),
            dragging: None,
            volume: 1.0,
            muted: false,
            fullscreen: false,
        }
    }

    fn name(&self) -> Option<String> {
        if !self.state.title.is_empty() {
            return Some(self.state.title.clone());
        }
        self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
    }

    /// Opens `path` in a helper of its own, in place of what played, and
    /// plays it.
    fn open(&mut self, path: &Path) {
        // A region of its own: the last file's helper filled the old one.
        self.region = Region::new();
        self.state = State::default();
        self.dragging = None;
        self.path = Some(path.to_path_buf());
        let waker = self.waker.clone();
        let wake = move || {
            if let Some(w) = &waker {
                w.wake();
            }
        };
        match Video::open(path, wake) {
            Ok(mut v) => {
                v.ask(Ask::Volume(self.volume));
                v.ask(Ask::Mute(self.muted));
                v.ask(Ask::Play);
                self.video = Some(v);
                self.problem = None;
            }
            Err(why) => {
                self.video = None;
                self.problem = Some(why);
            }
        }
    }

    fn toggle(&mut self) {
        let playing = self.state.playing;
        if let Some(v) = self.video.as_mut() {
            v.ask(if playing { Ask::Pause } else { Ask::Play });
        }
    }

    /// To `ns`, kept inside the file.
    fn seek(&mut self, ns: u64, exact: bool) {
        let ns = self.state.duration.map_or(ns, |d| ns.min(d));
        if let Some(v) = self.video.as_mut().filter(|_| self.state.seekable) {
            v.ask(Ask::Seek { ns, exact });
        }
    }

    fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        if let Some(video) = self.video.as_mut() {
            // The slider is what is heard: loudness goes with the cube.
            video.ask(Ask::Volume(self.volume.powi(3)));
        }
    }

    fn mute(&mut self) {
        self.muted = !self.muted;
        if let Some(v) = self.video.as_mut() {
            v.ask(Ask::Mute(self.muted));
        }
    }

    fn set_fullscreen(&mut self, on: bool, window: &mut Window) {
        self.fullscreen = on;
        window.set_fullscreen(on);
    }

    fn open_dialog(&mut self, window: &mut Window) {
        let (inbox, waker) = (self.inbox.clone(), self.waker.clone());
        let mut d = vergence_widgets::filedialog::FileDialog::open(APP_ID, "Open", self.theme(), move |paths| {
            if let Some(p) = paths.into_iter().next() {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).push(p);
                if let Some(w) = &waker {
                    w.wake();
                }
            }
        })
        .filters(vec![
            vergence_widgets::filedialog::Filter::of_types("Video and sound", &["video/*", "audio/*"]),
            vergence_widgets::filedialog::Filter::new("All files", &[]),
        ]);
        if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
            d = d.folder(dir);
        }
        window.open_window(vergence_widgets::window(d));
    }

    fn run(&mut self, id: u32, window: &mut Window) {
        match id {
            cmd::OPEN => self.open_dialog(window),
            cmd::CLOSE => window.close(),
            cmd::PLAY => self.toggle(),
            cmd::BACK => self.seek(self.state.at.saturating_sub(STEP), true),
            cmd::FORWARD => self.seek(self.state.at.saturating_add(STEP), true),
            cmd::MUTE => self.mute(),
            cmd::FULLSCREEN => self.set_fullscreen(!self.fullscreen, window),
            cmd::ABOUT => {
                let about = vergence_widgets::about::About::new(
                    APP_ID,
                    "Media Player",
                    env!("CARGO_PKG_VERSION"),
                    "Opens and plays video and sound files. Files are decoded apart from the app by the system's GStreamer: what its plugins play, this plays.",
                    self.theme(),
                );
                window.open_window(vergence_widgets::window(about));
            }
            _ => {}
        }
        window.redraw();
    }

    /// Where the picture goes: the helper's region, with the window's own
    /// part over it so a click there is the window's; or words.
    fn stage(&self) -> Element<Msg> {
        let words = |s: String| -> Element<Msg> {
            panel(label(s).size(13.0).dim().wrap().max_width(460.0))
                .align(Align::Center)
                .width(Length::FILL)
                .height(Length::FILL)
        };
        if let Some(why) = self.problem.clone().or_else(|| self.state.trouble()) {
            return words(format!("{} cannot be played. {why}", self.name().unwrap_or_else(|| "This file".into())));
        }
        if self.video.is_none() {
            return words("Nothing open: Ctrl+O opens a video or a sound file.".into());
        }
        if !self.state.ready {
            return words("Opening…".into());
        }
        if self.state.video.is_none() {
            let mut lines = vec![label(self.name().unwrap_or_default()).size(18.0)];
            let by = [self.state.artist.as_str(), self.state.album.as_str()];
            let by: Vec<&str> = by.into_iter().filter(|s| !s.is_empty()).collect();
            if !by.is_empty() {
                lines.push(label(by.join(" · ")).size(13.0).dim());
            }
            return panel(column(lines).spacing(6.0).align(Align::Center))
                .align(Align::Center)
                .width(Length::FILL)
                .height(Length::FILL);
        }
        stack(vec![
            region_view(&self.region).name("Video"),
            // Nothing to see: the picture itself is what is pressed.
            button(space())
                .look(ButtonLook::Custom { fill: None, edge: None, radius: 0.0 })
                .width(Length::FILL)
                .height(Length::FILL)
                .over_pages()
                .on_press(Msg::Toggle)
                .name(if self.state.playing { "Pause the video" } else { "Play the video" }),
        ])
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn controls(&self) -> Element<Msg> {
        let open = self.video.is_some() && self.state.failed.is_none();
        let length = self.state.duration.unwrap_or(0) as f32 / 1e9;
        let at = self.dragging.unwrap_or(self.state.at as f32 / 1e9).min(length.max(0.0));
        let at_words = clock((at as f64 * 1e9) as u64);
        let (play_icon, play_name) = if self.state.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        let mut items: Vec<Element<Msg>> = vec![
            tool(play_icon, play_name, open.then_some(Msg::Toggle)),
            label(at_words.clone()).size(12.0).mono().dim(),
        ];
        if open && self.state.seekable && length > 0.0 {
            items.push(
                slider(0.0, length, at, Msg::Drag)
                    .on_release(Msg::Dropped)
                    .width(Length::FILL)
                    .name("Position")
                    .value(at_words),
            );
        } else {
            items.push(space().width(Length::FILL));
        }
        items.push(label(self.state.duration.map(clock).unwrap_or_else(|| "–:––".into())).size(12.0).mono().dim());
        items.push(tool(
            if self.muted { Icon::Muted } else { Icon::Sound },
            if self.muted { "Sound on" } else { "Mute" },
            Some(Msg::Mute),
        ));
        items.push(
            slider(0.0, 1.0, self.volume, Msg::Volume)
                .width(Length::Fixed(90.0))
                .name("Volume")
                .value(format!("{}%", (self.volume * 100.0).round())),
        );
        items.push(tool(
            Icon::Fullscreen,
            if self.fullscreen { "Leave the whole screen" } else { "Whole screen" },
            Some(Msg::Fullscreen),
        ));
        row(items).spacing(10.0).align(Align::Center).padding(Padding::hv(8.0, 12.0)).width(Length::FILL)
    }
}

impl Program for Player {
    type Message = Msg;

    fn title(&self) -> String {
        self.name().unwrap_or_else(|| "Media Player".into())
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    /// Dark under App default: pictures read best on a dark ground.
    fn theme(&self) -> Theme {
        Theme::from_desktop(&self.desktop, true, SECTION)
    }

    fn bar_style(&self) -> Option<BarStyle> {
        Some(vergence_ui::bar_style_setting(&self.desktop, SECTION, BarStyle::Dark))
    }

    fn view(&self, _: &Theme) -> Element<Msg> {
        column(vec![panel(self.stage()).radius(0.0).width(Length::FILL).height(Length::FILL), self.controls()])
            .width(Length::FILL)
            .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Toggle => self.toggle(),
            Msg::Drag(s) => {
                self.dragging = Some(s);
                self.seek((s.max(0.0) as f64 * 1e9) as u64, false);
            }
            Msg::Dropped => {
                if let Some(s) = self.dragging.take() {
                    self.seek((s.max(0.0) as f64 * 1e9) as u64, true);
                }
            }
            Msg::Volume(v) => self.set_volume(v),
            Msg::Mute => self.mute(),
            Msg::Fullscreen => self.set_fullscreen(!self.fullscreen, window),
        }
    }

    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        let Input::Key { sym, pressed: true, modifiers: m, .. } = input else { return false };
        const LEFT: u32 = 0xff51;
        const UP: u32 = 0xff52;
        const RIGHT: u32 = 0xff53;
        const DOWN: u32 = 0xff54;
        const ESCAPE: u32 = 0xff1b;
        const F11: u32 = 0xffc8;
        if m.ctrl {
            match *sym {
                0x6f | 0x4f => self.run(cmd::OPEN, window),
                0x77 | 0x57 => self.run(cmd::CLOSE, window),
                _ => return false,
            }
            return true;
        }
        match *sym {
            0x20 => self.run(cmd::PLAY, window),
            LEFT => self.run(cmd::BACK, window),
            RIGHT => self.run(cmd::FORWARD, window),
            UP => self.set_volume(self.volume + 0.05),
            DOWN => self.set_volume(self.volume - 0.05),
            0x6d | 0x4d => self.run(cmd::MUTE, window),
            0x66 | 0x46 | F11 => self.run(cmd::FULLSCREEN, window),
            ESCAPE if self.fullscreen => self.set_fullscreen(false, window),
            _ => return false,
        }
        true
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
        if let Some(p) = self.pending.take() {
            self.open(&p);
        }
    }

    fn woken(&mut self, _window: &mut Window) -> bool {
        let chosen = self.inbox.lock().unwrap_or_else(|e| e.into_inner()).pop();
        if let Some(p) = chosen {
            self.open(&p);
        }
        // The region's token to the helper, which fills it from then on.
        if let (Some(v), Some(token)) = (self.video.as_mut(), self.region.take_token()) {
            v.ask(Ask::Join(token));
        }
        let now = self.video.as_ref().map(|v| v.state().clone()).unwrap_or_default();
        let changed = now != self.state;
        self.state = now;
        changed
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        Some((
            false,
            vec![
                C::role(cmd::OPEN, Role::Open).featured(),
                C::role(cmd::CLOSE, Role::CloseWindow),
                C::own(cmd::PLAY, "Playing", if self.state.playing { "Pause" } else { "Play" }, "Space").featured(),
                C::own(cmd::BACK, "Playing", "Back five seconds", "Left"),
                C::own(cmd::FORWARD, "Playing", "Forward five seconds", "Right"),
                C::own(cmd::MUTE, "Playing", "Mute", "M").checked(self.muted),
                C::own(cmd::FULLSCREEN, "View", "Whole screen", "F").checked(self.fullscreen),
                C::role(cmd::ABOUT, Role::About),
            ],
        ))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        self.run(id, window);
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { min: (360.0, 240.0), ..Default::default() }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("vergence-player {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let file = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(|a| vergence_types::path_of_link(a).unwrap_or_else(|| PathBuf::from(a)))
        .map(|p| std::path::absolute(&p).unwrap_or(p));
    if let Err(e) = vergence_widgets::run(Player::new(file), (960, 620)) {
        eprintln!("vergence-player: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn a_time_reads_as_a_clock() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(65_000_000_000), "1:05");
        assert_eq!(clock(3_725_999_999_999), "1:02:05");
    }
}
