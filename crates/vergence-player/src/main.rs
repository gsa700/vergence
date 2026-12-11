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
//! - **One player** (hand.rs): started again with a file, the running one
//!   plays it in place of what played.
//! - **Now Playing**: it is on the session bus as a media player (MPRIS,
//!   vergence-dbus), so the dock's card and the media keys work.
//! - **What it keeps** (keep.rs): its window's place; the file open when a
//!   session ends, which comes back paused where it was; and where a long
//!   file was left, picked up when it is opened again.
//! - **Its settings** (Ctrl+,): whether long files are picked up where they
//!   were left, and its look; desktop.toml `[player]`.
//!
//! Start reading: `Player` (the state), its `view`, then `woken` (what the
//! helper told since the last look).

mod hand;
mod keep;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use vergence_dbus::mpris;

use vergence_play::{Ask, State, Video};
use vergence_ui::{AppCommand as C, BarStyle, Role};
use vergence_widgets::prefs::{Choice, Control, Part, Prefs, Row, Rows};
use vergence_widgets::toolbar::{Icon, tool};
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Region, Theme, Waker, Window, button, column, label,
    panel, region_view, row, slider, space, stack,
};

const APP_ID: &str = "vergence-player";
const SECTION: &str = "[player]";
/// A step by the arrow keys, in nanoseconds.
const STEP: u64 = 5_000_000_000;
/// The player on the session bus.
const WHO: mpris::Who = mpris::Who { name: "vergenceplayer", identity: "Media Player", desktop_entry: APP_ID };

mod cmd {
    pub const OPEN: u32 = 1;
    pub const CLOSE: u32 = 2;
    pub const PLAY: u32 = 10;
    pub const BACK: u32 = 11;
    pub const FORWARD: u32 = 12;
    pub const MUTE: u32 = 13;
    pub const FULLSCREEN: u32 = 14;
    pub const SETTINGS: u32 = 40;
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
    stamp: Option<vergence_config::Stamp>,
    prefs_open: Rc<Cell<bool>>,
    /// The window's token, for window memory.
    token: String,
    /// The session is ending: the close that follows is not the person's.
    ending: bool,
    /// Where long files were left.
    places: keep::Places,
    /// Where to go once the file is open (a place kept), and whether to
    /// play from there (a file the person opened) or rest there (one that
    /// came back with the session).
    resume: Option<(u64, bool)>,
    waker: Option<Waker>,
    /// Files chosen in Open or handed over by another start (an empty list:
    /// only come forward), for the window's thread to take.
    inbox: Arc<Mutex<Vec<Vec<PathBuf>>>>,
    /// The session bus, if this start won the player's name there; then
    /// the service on it, what it asks, and what it was last told.
    bus: Option<vergence_dbus::client::Client>,
    mpris: Option<mpris::Service>,
    mpris_cmds: Option<Receiver<mpris::Cmd>>,
    mpris_said: Option<mpris::State>,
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
    /// With `file` to open; with none, the file the last session ended on
    /// comes back, paused where it was.
    fn new(file: Option<PathBuf>) -> Player {
        let (desktop, stamp) = desktop_text();
        let session = keep::Session::load();
        let back = if file.is_none() { session.file.clone() } else { None };
        Player {
            desktop,
            stamp,
            prefs_open: Rc::new(Cell::new(false)),
            token: session.token,
            ending: false,
            places: keep::Places::load(),
            resume: back.as_ref().map(|(_, at)| (*at, false)),
            waker: None,
            inbox: Arc::default(),
            bus: None,
            mpris: None,
            mpris_cmds: None,
            mpris_said: None,
            pending: file.or(back.map(|(p, _)| p)),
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

    fn setting(&self, key: &str) -> Option<String> {
        vergence_ui::table_value(&self.desktop, SECTION, key)
    }

    fn reread(&mut self) -> bool {
        let (text, stamp) = desktop_text();
        if stamp == self.stamp {
            return false;
        }
        (self.desktop, self.stamp) = (text, stamp);
        true
    }

    /// The window's token kept, and with it the file open and its place
    /// when the session is ending.
    fn keep_session(&self) {
        let file = self.path.clone().filter(|_| self.ending && self.video.is_some()).map(|p| (p, self.state.at));
        keep::Session { token: self.token.clone(), file }.save();
    }

    /// The place of the file open kept if it is a long one left in its
    /// middle, forgotten otherwise (played to its end, or begun again).
    fn keep_place(&mut self) {
        let Some(path) = self.path.clone().filter(|_| self.state.ready) else { return };
        let at = keep::worth_keeping(self.state.duration, self.state.at).filter(|_| !self.state.ended);
        if self.places.set(&path, at) {
            self.places.save();
        }
    }

    /// Opens `path` in a helper of its own, in place of what played, and
    /// plays it: from where it was left, if it is a long file with a place
    /// kept (unless `[player] resume = false`).
    fn open(&mut self, path: &Path) {
        self.keep_place();
        if self.resume.is_none() && self.setting("resume").as_deref() != Some("false") {
            self.resume = self.places.get(path).map(|at| (at, true));
        }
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
                v.ask(Ask::Volume(self.volume.powi(3)));
                v.ask(Ask::Mute(self.muted));
                // With a place to go to first, it plays once it is there (`woken`).
                if self.resume.is_none() {
                    v.ask(Ask::Play);
                }
                self.video = Some(v);
                self.problem = None;
            }
            Err(why) => {
                self.video = None;
                self.resume = None;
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
            // A jump is told to the bus: clients run the time on by themselves.
            if let Some(m) = self.mpris.as_ref().filter(|_| exact) {
                m.send(mpris::Out::Seeked((ns / 1000) as i64));
            }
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
            if !paths.is_empty() {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).push(paths);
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

    /// What the bus asked since the last look.
    fn bus_asked(&mut self, window: &mut Window) {
        let asked: Vec<mpris::Cmd> = self.mpris_cmds.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for c in asked {
            match c {
                mpris::Cmd::Raise => window.activate(),
                mpris::Cmd::Quit => window.close(),
                mpris::Cmd::PlayPause => self.toggle(),
                mpris::Cmd::Play if !self.state.playing => self.toggle(),
                mpris::Cmd::Pause if self.state.playing => self.toggle(),
                mpris::Cmd::Stop => {
                    if self.state.playing {
                        self.toggle();
                    }
                    self.seek(0, true);
                }
                mpris::Cmd::SeekTo(s) => self.seek((s.max(0.0) * 1e9) as u64, true),
                // One file at a time until there is a queue.
                mpris::Cmd::Play | mpris::Cmd::Pause | mpris::Cmd::Next | mpris::Cmd::Previous => {}
            }
        }
    }

    /// What the bus is told: the file open, announced when it changes (the
    /// time never: clients run it on, and a jump is told as it is made).
    fn tell_bus(&mut self) {
        let Some(service) = &self.mpris else { return };
        let mut s = mpris::State { volume: self.volume as f64, ..Default::default() };
        if let (Some(path), true) = (&self.path, self.video.is_some() && self.state.ready) {
            s.has_track = true;
            s.playing = self.state.playing;
            s.title = self.name().unwrap_or_default();
            s.artist = self.state.artist.clone();
            s.album = self.state.album.clone();
            s.length_us = (self.state.duration.unwrap_or(0) / 1000) as i64;
            s.position_us = (self.state.at / 1000) as i64;
            s.track_key = path.to_string_lossy().into_owned();
        }
        let said = mpris::State { position_us: 0, ..s.clone() };
        service.set(s);
        if self.mpris_said.as_ref() != Some(&said) {
            self.mpris_said = Some(said);
            service.send(mpris::Out::Changed);
        }
    }

    fn open_settings(&mut self, window: &mut Window) {
        if self.prefs_open.get() {
            return;
        }
        let waker = self.waker.clone();
        let prefs = Prefs::new("Media Player", APP_ID, SECTION, true, Box::new(PlayerRows), self.prefs_open.clone())
            .on_write(move || {
                if let Some(w) = &waker {
                    w.wake();
                }
            });
        window.open_window(vergence_widgets::window(prefs));
    }

    fn run(&mut self, id: u32, window: &mut Window) {
        match id {
            cmd::SETTINGS => self.open_settings(window),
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
                .look(ButtonLook::Clear)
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
                0x2c => self.run(cmd::SETTINGS, window),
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
        // Other starts hand their files here; the bus asks here.
        let w = waker.clone();
        let _ = hand::listen(self.inbox.clone(), move || w.wake());
        if let Some(client) = self.bus.take() {
            let (tx, rx) = std::sync::mpsc::channel();
            let w = waker.clone();
            self.mpris = Some(mpris::Service::start(WHO, client, tx, move || w.wake()));
            self.mpris_cmds = Some(rx);
        }
        self.waker = Some(waker);
        if let Some(p) = self.pending.take() {
            self.open(&p);
        }
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        // Chosen in Open, or handed over by another start: the first file
        // plays in place of what played, and the window comes forward.
        let taken: Vec<Vec<PathBuf>> = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        for files in taken {
            if let Some(p) = files.first() {
                self.open(p);
            }
            window.activate();
        }
        self.bus_asked(window);
        // The region's token to the helper, which fills it from then on.
        if let (Some(v), Some(token)) = (self.video.as_mut(), self.region.take_token()) {
            v.ask(Ask::Join(token));
        }
        let now = self.video.as_ref().map(|v| v.state().clone()).unwrap_or_default();
        let changed = now != self.state;
        self.state = now;
        // Open now: to the place kept for it, if there is one.
        if self.state.ready
            && let Some((at, play)) = self.resume.take()
            && let Some(v) = self.video.as_mut()
        {
            if self.state.seekable && self.state.duration.is_some_and(|d| at < d) {
                v.ask(Ask::Seek { ns: at, exact: true });
            }
            if play {
                v.ask(Ask::Play);
            }
        }
        // Played to its end: it has no place any more.
        if self.state.ended {
            self.keep_place();
        }
        self.tell_bus();
        self.reread() | changed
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
                C::role(cmd::SETTINGS, Role::Settings),
                C::role(cmd::ABOUT, Role::About),
            ],
        ))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        self.run(id, window);
    }

    fn token(&self) -> String {
        if self.token.is_empty() { "new".into() } else { self.token.clone() }
    }

    fn token_given(&mut self, token: &str) {
        self.token = token.to_string();
        self.keep_session();
    }

    fn session_ending(&mut self) {
        self.ending = true;
        self.keep_session();
        self.keep_place();
    }

    /// Closed: by the person (the file is not kept for the next start, its
    /// place is, if it is a long one), or by the session's end (both kept
    /// already). The helper goes with the file.
    fn closed(&mut self) {
        if !self.ending {
            self.keep_place();
            self.keep_session();
        }
        self.video = None;
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { min: (360.0, 240.0), ..Default::default() }
    }
}

/// desktop.toml as in effect (the shipped defaults and the machine's under
/// the person's own), and its stamp, to see when it changes.
fn desktop_text() -> (String, Option<vergence_config::Stamp>) {
    let p = vergence_widgets::prefs::desktop_path();
    (vergence_config::effective_text_with(p.as_deref()), Some(vergence_config::stamp_with(p.as_deref())))
}

/// Its settings window's rows.
struct PlayerRows;

impl Rows for PlayerRows {
    fn parts(&self, text: &str) -> Vec<Part> {
        let locked = vergence_ui::desktop_pick(text).map(|light| {
            format!("{} for every app: Settings > Appearance > Style", if light { "Light" } else { "Dark" })
        });
        let styles = vec![Choice::text("Dark", "dark"), Choice::text("Light", "light")];
        vec![
            Part {
                title: "Playing".into(),
                rows: vec![Row::new(
                    "resume",
                    "Pick up long files where they were left",
                    "A file of twenty minutes or more opens where it was stopped.",
                    Control::Switch { default: true },
                )],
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
                        "",
                        "Window places",
                        "Where the desktop puts the player's window, for each set of screens.",
                        Control::Button { label: "Forget…".into(), id: 1 },
                    ),
                ],
            },
        ]
    }

    fn button(&self, id: u32) {
        if id == 1 {
            let _ =
                std::process::Command::new("vergence-settings").args(["--page", "windows", "--forget", APP_ID]).spawn();
        }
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
    // One player: a running one takes the file (or comes forward).
    if hand::hand_over(file.as_slice()) {
        return;
    }
    let mut player = Player::new(file);
    if let mpris::Start::First(client) = mpris::claim(&WHO) {
        player.bus = Some(client);
    }
    if let Err(e) = vergence_widgets::run(player, (960, 620)) {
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
