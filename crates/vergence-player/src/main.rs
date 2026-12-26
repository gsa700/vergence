//! The media player: a video or sound file opened and played in full.
//!
//! - **Playing** (engine.rs): no file is decoded in this process. Sound in
//!   the formats Hymie decodes goes through Hymie's confined helper; video,
//!   and every other sound, through vergence-play's helper (the system's
//!   GStreamer: Vergence ships no codecs). A video's pictures go from the
//!   helper straight into a region of the window; the window holds the
//!   controls.
//! - **The queue**: several files, or a folder's, play one after another
//!   (Hymie's without a gap), listed at the window's side; `--queue FILES`
//!   adds to what plays instead of taking its place.
//! - **The window**: a video fills it. Its controls are one floating piece
//!   over the picture's foot (the volume, the transport's five in the
//!   middle: previous, back ten seconds, play or pause, on ten seconds,
//!   next; subtitles, the queue, the whole screen; under them the time and
//!   the line through the file), gone a few seconds after the pointer last
//!   moved while it plays; any movement, a key, or a pause brings them
//!   back. A sound has them as a bar at its foot, always; its waveform, under
//!   its title, is the line through the file, and its cover the window's
//!   wallpaper (backdrop.rs). A sound Hymie does not decode has its cover
//!   over its title, and the plain line.
//!   With the window to itself the video runs up under the title bar, and
//!   the bar goes and comes with the controls. Space plays and pauses; Left and Right step five seconds; Up
//!   and Down the volume; M mutes; F the whole screen.
//! - **Subtitles**: a file's own, or a subtitle file beside it under its
//!   name (film.srt), shown by the helper in the picture; S turns them off.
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

mod backdrop;
mod engine;
mod hand;
mod keep;
use keep::Kind;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use vergence_dbus::mpris;

use engine::Engine;
use vergence_play::{Ask, State};
use vergence_ui::{AppCommand as C, BarStyle, Role};
use vergence_widgets::prefs::{Choice, Control, Part, Prefs, Row, Rows};
use vergence_widgets::toolbar::flexible;
use vergence_widgets::transport::{self, Glyph, Mark, transport};
use vergence_widgets::waveform::wave_slider;
use vergence_widgets::{
    Align, BarRow, ButtonLook, Element, Input, Length, Padding, Program, Region, Theme, Waker, Window, button, column,
    label, panel, picture, region_view, row, scroll, slider, space, stack, vrule,
};

const APP_ID: &str = "vergence-player";
const SECTION: &str = "[player]";
/// A step by the arrow keys, in nanoseconds.
const STEP: u64 = 10_000_000_000;
/// Two presses on the picture within this are a double press.
const DOUBLE: std::time::Duration = std::time::Duration::from_millis(400);
/// A playing video's controls go this long after the pointer last moved.
const HIDE_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
/// The band at the window's foot where the controls are: the pointer resting
/// there keeps them.
const CONTROLS_H: f32 = 120.0;
/// The queue's list, across.
const LIST_W: f32 = 240.0;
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
    pub const NEXT: u32 = 15;
    pub const PREVIOUS: u32 = 16;
    pub const QUEUE: u32 = 17;
    pub const SUBTITLES: u32 = 18;
    pub const SETTINGS: u32 = 40;
    pub const ABOUT: u32 = 41;
}

#[derive(Debug, Clone)]
enum Msg {
    Toggle,
    /// The picture pressed: twice in a row, the whole screen.
    Picture,
    /// The slider dragged to this many seconds.
    Drag(f32),
    /// The slider let go.
    Dropped,
    Volume(f32),
    Mute,
    Fullscreen,
    Next,
    Previous,
    /// Ten seconds on (true) or back.
    Skip(bool),
    Subtitles,
    /// The queue's list shown or hidden.
    Queue,
    /// A file of the queue chosen.
    Jump(usize),
}

struct Player {
    desktop: String,
    stamp: Option<vergence_config::Stamp>,
    prefs_open: Rc<Cell<bool>>,
    /// The window's token and size, one of each for videos and for sounds.
    session: keep::Session,
    /// The kind the window opened for, whose token it has; and the kind it
    /// is now, by the file playing.
    born: Kind,
    kind: Kind,
    /// Its size now, in points, the strip under the title bar in it, the
    /// whole screen aside (None: not told since it last asked for one); and
    /// that strip's height, as the view was last told.
    size: Option<(f32, f32)>,
    strip: Cell<f32>,
    /// A size to ask for, when it is not the whole screen.
    asked: Option<(u32, u32)>,
    /// How much of its width was added for the queue.
    added: u32,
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
    inbox: Arc<Mutex<Vec<hand::Handed>>>,
    /// The session bus, if this start won the player's name there; then
    /// the service on it, what it asks, and what it was last told.
    bus: Option<vergence_dbus::client::Client>,
    mpris: Option<mpris::Service>,
    mpris_cmds: Option<Receiver<mpris::Cmd>>,
    mpris_said: Option<mpris::State>,
    /// The file's cover, as a file the bus can name.
    art: Option<mpris::ArtFile>,
    /// Files to open once the window can be woken.
    pending: Vec<PathBuf>,
    /// The files to play, in order, and which of them plays.
    queue: Vec<PathBuf>,
    index: usize,
    /// The queue's list is hidden (it shows by itself with more than one file).
    queue_hidden: bool,
    /// How many files the engine has gone on to by itself (Hymie, without a gap).
    followed: u64,
    path: Option<PathBuf>,
    video: Option<Engine>,
    /// What the helper last told, as the view shows it.
    state: State,
    /// Why the file could not be opened at all.
    problem: Option<String>,
    /// Where the video's pictures go.
    region: Region,
    /// The slider while it is dragged, in seconds.
    dragging: Option<f32>,
    /// A place just asked for, and when: the slider and the time show it
    /// until the playing is told to be there (what the engine tells in
    /// between is still the old place, and the slider would snap back).
    sought: Option<(u64, std::time::Instant)>,
    volume: f32,
    muted: bool,
    fullscreen: bool,
    /// Subtitles are shown where a file has them (`[player] subtitles`).
    subtitles: bool,
    /// The file's cover was there when the view was last made.
    covered: bool,
    /// How much of the waveform was there then (None: the sound has none).
    waved: Option<usize>,
    /// The cover as the window's wallpaper, made when a cover comes.
    backdrop: Option<backdrop::Backdrop>,
    /// The screen's pixels to a point.
    scale: f32,
    /// The keyboard is on the position (the waveform, once pressed).
    on_position: bool,
    /// When the picture was last pressed (a second press soon after makes
    /// a double press).
    pressed: Option<std::time::Instant>,
    /// A video's controls coming with the pointer and going after it
    /// rests. And the window's height, to know the band they are in.
    reveal: vergence_widgets::motion::Reveal,
    height: f32,
    /// The window cannot be seen (minimized, or the session locked).
    unseen: bool,
}

/// The room a sound's window has added for its queue: the list's width, so
/// the waveform keeps its own. A video's window is wide enough for both.
fn room_for_queue(kind: Kind, files: usize) -> u32 {
    if kind == Kind::Sound && files > 1 { LIST_W as u32 } else { 0 }
}

fn with_room((w, h): (u32, u32), added: u32) -> (u32, u32) {
    (w + added, h)
}

/// A time as a clock shows it: 1:05, 1:02:05.
fn clock(ns: u64) -> String {
    let s = ns / 1_000_000_000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

impl Player {
    /// What the window keeps from going idle (screen hold milestone 1):
    /// the screens, while a video plays where it can be seen; the machine
    /// alone, while it plays sound that is heard (a video minimized too).
    /// The toolkit tells the server only when this changes.
    fn keep_awake(&self, window: &mut Window) {
        let playing = self.state.playing && !self.state.ended && self.problem.is_none();
        let (hold, why) = if playing && self.showing() && !self.unseen {
            (vergence_ui::Hold::Screens, "playing a video")
        } else if playing && !self.muted && self.volume > 0.0 {
            (vergence_ui::Hold::Machine, "playing")
        } else {
            (vergence_ui::Hold::None, "")
        };
        window.hold(hold, why);
    }

    /// With `file` to open; with none, the file the last session ended on
    /// comes back, paused where it was.
    fn new(files: Vec<PathBuf>) -> Player {
        let (desktop, stamp) = desktop_text();
        let session = keep::Session::load();
        let back = if files.is_empty() { session.file.clone() } else { None };
        let pending = if files.is_empty() { back.iter().map(|(p, _)| p.clone()).collect() } else { files };
        let first = Player::spread(&pending);
        let kind = first.first().and_then(|p| Kind::of(p)).unwrap_or(Kind::Video);
        let added = room_for_queue(kind, first.len());
        let place = session.place(kind);
        // Window memory's size, unless it is not this kind's own.
        let asked = (place.ask || added > 0).then(|| with_room(place.size.unwrap_or(kind.size()), added));
        Player {
            desktop,
            stamp,
            prefs_open: Rc::new(Cell::new(false)),
            session,
            born: kind,
            kind,
            size: None,
            strip: Cell::new(0.0),
            asked,
            added,
            ending: false,
            places: keep::Places::load(),
            resume: back.as_ref().map(|(_, at)| (*at, false)),
            waker: None,
            inbox: Arc::default(),
            bus: None,
            mpris: None,
            mpris_cmds: None,
            mpris_said: None,
            art: None,
            pending,
            queue: Vec::new(),
            index: 0,
            queue_hidden: false,
            followed: 0,
            path: None,
            video: None,
            state: State::default(),
            problem: None,
            region: Region::new(),
            dragging: None,
            sought: None,
            volume: 1.0,
            muted: false,
            fullscreen: false,
            covered: false,
            waved: None,
            backdrop: None,
            scale: 1.0,
            on_position: false,
            pressed: None,
            reveal: vergence_widgets::motion::Reveal::new(HIDE_AFTER),
            height: 0.0,
            unseen: false,
            subtitles: vergence_ui::table_value(&desktop_text().0, SECTION, "subtitles").as_deref() != Some("false"),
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

    /// The window's tokens and sizes kept, and with them the file open and
    /// its place when the session is ending.
    fn keep_session(&self) {
        let file = self.path.clone().filter(|_| self.ending && self.video.is_some()).map(|p| (p, self.state.at));
        keep::Session { file, ..self.session.clone() }.save();
    }

    /// The window's size noted as its kind's.
    fn note_size(&mut self) {
        let (Some((w, h)), None) = (self.size, self.asked) else { return };
        let w = (w.round() as u32).saturating_sub(self.added).max(keep::LEAST.0);
        let place = self.session.place_mut(self.kind);
        place.size = Some((w, ((h - self.strip.get()).round() as u32).max(keep::LEAST.1)));
        // Until it closes as it opened (`keep_size`), memory has another.
        place.ask = true;
    }

    /// The same as the window goes: window memory keeps the size it has now
    /// under the token it opened with, which is right if it is that kind's.
    fn keep_size(&mut self) {
        self.note_size();
        self.session.place_mut(self.born).ask = self.kind != self.born || self.added > 0;
    }

    /// The window turned to what the file playing is: from a sound to a
    /// video or back it takes that kind's size. Between two of a kind it
    /// stays as it is.
    fn turn(&mut self) {
        let Some(kind) = self.path.as_deref().and_then(Kind::of).filter(|k| *k != self.kind) else { return };
        self.note_size();
        self.kind = kind;
        self.added = if self.queue_hidden { 0 } else { room_for_queue(kind, self.queue.len()) };
        self.asked = Some(with_room(self.session.place(kind).size.unwrap_or(kind.size()), self.added));
    }

    /// Asks for the size waiting, if there is one; the whole screen stays,
    /// and it waits until that is left.
    fn ask_size(&mut self, window: &mut Window) {
        if !self.fullscreen
            && let Some((w, h)) = self.asked.take()
        {
            self.size = None;
            window.request_size(w, h);
        }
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
        self.sought = None;
        self.path = Some(path.to_path_buf());
        self.turn();
        let waker = self.waker.clone();
        let wake = move || {
            if let Some(w) = &waker {
                w.wake();
            }
        };
        self.followed = 0;
        match Engine::open(path, wake) {
            Ok(mut v) => {
                v.ask(Ask::Volume(self.volume.powi(3)));
                v.ask(Ask::Mute(self.muted));
                if !self.subtitles {
                    v.ask(Ask::Subtitles(false));
                }
                // With a place to go to first, it plays once it is there (`woken`).
                if self.resume.is_none() {
                    v.ask(Ask::Play);
                }
                self.video = Some(v);
                self.problem = None;
                self.follow();
            }
            Err(why) => {
                self.video = None;
                self.resume = None;
                self.problem = Some(why);
            }
        }
    }

    /// The files to play: each folder among them is its sound and video
    /// files, by name.
    fn spread(files: &[PathBuf]) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for f in files {
            if !f.is_dir() {
                out.push(f.clone());
                continue;
            }
            let mut inside: Vec<PathBuf> =
                std::fs::read_dir(f).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
            inside.retain(|p| {
                let t = vergence_types::of_file(p);
                p.is_file() && (t.starts_with("audio/") || t.starts_with("video/"))
            });
            inside.sort_by(|a, b| vergence_widgets::files::natural(&a.to_string_lossy(), &b.to_string_lossy()));
            out.extend(inside);
        }
        out
    }

    /// Files to play: in place of the queue, the first at once; or (`add`)
    /// after it, playing the first of them if nothing was open.
    fn take(&mut self, files: &[PathBuf], add: bool) {
        let files = Player::spread(files);
        if files.is_empty() {
            return;
        }
        if add && self.video.is_some() && !self.queue.is_empty() {
            self.queue.extend(files);
            self.follow();
        } else {
            self.queue = files;
            self.go(0);
        }
    }

    /// Plays the queue's file `i`.
    fn go(&mut self, i: usize) {
        let Some(path) = self.queue.get(i).cloned() else { return };
        self.index = i;
        self.open(&path);
    }

    /// The engine told what follows the file playing, so it can go on
    /// without a gap where it is able to.
    fn follow(&mut self) {
        let next = self.queue.get(self.index + 1).cloned();
        if let Some(v) = self.video.as_mut() {
            v.follow(next.as_deref());
        }
    }

    /// The next file of the queue, or the one before: before, a file more
    /// than three seconds in starts again instead, as players do.
    fn step(&mut self, by: isize) {
        if by < 0 && (self.state.at > 3_000_000_000 || self.index == 0) {
            return self.seek(0, true);
        }
        let to = self.index as isize + by;
        if to >= 0 && (to as usize) < self.queue.len() {
            self.go(to as usize);
        }
    }

    /// Where the playing is: the place just asked for, until it is there.
    fn place(&self) -> u64 {
        self.sought.map_or(self.state.at, |(ns, _)| ns)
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
            if exact {
                self.sought = Some((ns, std::time::Instant::now()));
            }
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
        self.ask_size(window);
    }

    fn open_dialog(&mut self, window: &mut Window) {
        let (inbox, waker) = (self.inbox.clone(), self.waker.clone());
        let mut d = vergence_widgets::filedialog::FileDialog::open(APP_ID, "Open", self.theme(), move |paths| {
            if !paths.is_empty() {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).push((false, paths));
                if let Some(w) = &waker {
                    w.wake();
                }
            }
        })
        .multiple(true)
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
                mpris::Cmd::Next => self.step(1),
                mpris::Cmd::Previous => self.step(-1),
                mpris::Cmd::Play | mpris::Cmd::Pause => {}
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
            // The cover is kept inside the file: written out as a file of its
            // own, so the dock's Now Playing (or any MPRIS client) can show it.
            if let Some(c) = self.video.as_ref().and_then(|v| v.cover()) {
                if self.art.is_none() {
                    self.art = mpris::ArtFile::new(&WHO);
                }
                if let Some(file) = self.art.as_mut() {
                    s.art_url = file.url(&s.track_key, c.width, c.height, &c.rgba);
                }
            }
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
            cmd::BACK => self.seek(self.place().saturating_sub(STEP), true),
            cmd::FORWARD => self.seek(self.place().saturating_add(STEP), true),
            cmd::MUTE => self.mute(),
            cmd::NEXT => self.step(1),
            cmd::PREVIOUS => self.step(-1),
            cmd::QUEUE => self.queue_hidden = !self.queue_hidden,
            cmd::SUBTITLES => {
                self.subtitles = !self.subtitles;
                if let Some(v) = self.video.as_mut() {
                    v.ask(Ask::Subtitles(self.subtitles));
                }
            }
            cmd::FULLSCREEN => self.set_fullscreen(!self.fullscreen, window),
            cmd::ABOUT => {
                let about = vergence_widgets::about::About::new(
                    APP_ID,
                    "Media Player",
                    env!("CARGO_PKG_VERSION"),
                    "Opens and plays video and sound files, one after another. Files are decoded apart from the app: sound by Hymie where it can, video and the rest by the system's GStreamer (what its plugins play, this plays).",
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
        if self.stopped()
            && let Some(why) = self.state.trouble()
        {
            let name = self.name().unwrap_or_else(|| "This file".into());
            return words(format!("{name} stopped at {}. {why}", clock(self.state.at)));
        }
        if let Some(why) = self.problem.clone().or_else(|| self.state.trouble()) {
            return words(format!("{} cannot be played. {why}", self.name().unwrap_or_else(|| "This file".into())));
        }
        if self.video.is_none() {
            return words("Nothing open: Ctrl+O opens a video or a sound file.".into());
        }
        if !self.state.ready {
            return words("Opening…".into());
        }
        if let Some(wave) = self.wave() {
            return self.sound(wave);
        }
        if self.state.video.is_none() {
            // Sound without a waveform: its cover, where there is one, over its words.
            let mut lines: Vec<Element<Msg>> = Vec::new();
            if let Some(cover) = self.video.as_ref().and_then(|v| v.cover()) {
                lines.push(
                    picture(cover)
                        .width(Length::Fixed(240.0))
                        .height(Length::Fixed(240.0))
                        .radius(6.0)
                        .name("Cover art"),
                );
            }
            lines.push(label(self.name().unwrap_or_default()).size(18.0));
            let by = [self.state.artist.as_str(), self.state.album.as_str()];
            let by: Vec<&str> = by.into_iter().filter(|s| !s.is_empty()).collect();
            if !by.is_empty() {
                lines.push(label(by.join(" · ")).size(13.0).dim());
            }
            return panel(column(lines).spacing(8.0).align(Align::Center))
                .align(Align::Center)
                .width(Length::FILL)
                .height(Length::FILL);
        }
        self.picture(None)
    }

    /// The sound's waveform, which is its position too; None for a video, a
    /// sound that has none, and one that cannot be played.
    fn wave(&self) -> Option<Element<Msg>> {
        if self.problem.is_some() || self.state.failed.is_some() || !self.state.ready || !self.state.seekable {
            return None;
        }
        let length = self.state.duration.filter(|d| *d > 0)? as f32 / 1e9;
        let (have, stereo) = self.video.as_ref()?.wave()?;
        let at = self.dragging.unwrap_or(self.place() as f32 / 1e9).clamp(0.0, length);
        let words = clock((at as f64 * 1e9) as u64);
        Some(wave_slider(
            have,
            engine::SLICES,
            stereo,
            length,
            at,
            Msg::Drag,
            Msg::Dropped,
            self.scale,
            ("Position", words),
        ))
    }

    /// A sound with its waveform: its words, and under them the waveform in
    /// all the room left (its cover is the window's wallpaper: `view`).
    fn sound(&self, wave: Element<Msg>) -> Element<Msg> {
        let mut words = vec![label(self.name().unwrap_or_default()).size(20.0).weight(600).wrap().width(Length::FILL)];
        for w in [&self.state.artist, &self.state.album].into_iter().filter(|w| !w.is_empty()) {
            words.push(label(w.clone()).size(14.0).dim().wrap().width(Length::FILL));
        }
        // The waveform's ends stand under the head's: the slider keeps half a
        // thumb of its own at each.
        let head = panel(column(words).spacing(4.0).width(Length::FILL))
            .radius(0.0)
            .padding(Padding::hv(0.0, 8.0))
            .width(Length::FILL);
        panel(column(vec![head, wave]).spacing(16.0).width(Length::FILL).height(Length::FILL))
            .radius(0.0)
            .padding(Padding { top: 16.0, bottom: 12.0, left: 16.0, right: 16.0 })
            .width(Length::FILL)
            .height(Length::FILL)
    }

    /// The video: the helper's region, and over it the window's own parts,
    /// so a press there is the window's: the picture itself (pressed twice,
    /// the whole screen, and again, back; playing and pausing are the
    /// controls' and Space's, so a press has nothing to wait for), and at
    /// its foot `over`, the controls.
    fn picture(&self, over: Option<Element<Msg>>) -> Element<Msg> {
        let mut layers = vec![
            region_view(&self.region).name("Video"),
            button(space())
                .look(ButtonLook::Clear)
                .padding(0.0)
                .width(Length::FILL)
                .height(Length::FILL)
                .over_pages()
                .on_press(Msg::Picture)
                .name(if self.fullscreen {
                    "The video: press twice to leave the whole screen"
                } else {
                    "The video: press twice for the whole screen"
                }),
        ];
        if let Some(over) = over {
            layers.push(column(vec![space().height(Length::FILL), over]).width(Length::FILL).height(Length::FILL));
        }
        stack(layers).width(Length::FILL).height(Length::FILL)
    }

    /// Whether the file opened and something stopped it part way: it can be
    /// played from there again, or from past the damage.
    fn stopped(&self) -> bool {
        self.problem.is_none() && self.video.as_ref().is_some_and(|v| v.goes_on(&self.state))
    }

    /// Whether a video is being shown (the helper fills its region).
    fn showing(&self) -> bool {
        self.state.video.is_some() && self.state.joined && self.problem.is_none() && self.state.failed.is_none()
    }

    /// Whether a video has the whole window, bar and all: shown, with no
    /// queue beside it, in a session whose server can leave the bar out
    /// (with an older one the bar would stay over the picture's top).
    fn alone(&self) -> bool {
        vergence_ui::bar_hides() && self.showing() && !(self.queue.len() > 1 && !self.queue_hidden && !self.fullscreen)
    }

    /// Looks whether the controls have just come or gone, and starts their
    /// fade if so (none with reduced motion). True if they turned.
    fn controls_turned(&mut self) -> bool {
        let (shown, reduced) = (self.controls_shown(), self.theme().reduced_motion);
        self.reveal.turned(shown, reduced)
    }

    /// How much of the controls shows now, 0 to 1: all or nothing, but
    /// while they fade.
    fn controls_opacity(&self) -> f32 {
        self.reveal.opacity(self.controls_shown())
    }

    /// Whether a video's controls show now: always while it is paused, the
    /// slider is held, or the pointer rests on them; else for a while after
    /// the pointer last moved.
    fn controls_shown(&self) -> bool {
        let kept = !self.state.playing
            || self.dragging.is_some()
            || self.reveal.pointer().is_some_and(|(_, y)| y >= self.height - CONTROLS_H);
        self.reveal.shown(kept)
    }

    /// The controls, as a floating piece (`pill`: a video's) or a bar (a
    /// sound's): the transport's five in the middle, the volume, subtitles,
    /// the queue's list and the whole screen about them, the time and the
    /// line through the file.
    fn controls(&self, t: &Theme, pill: bool) -> Element<Msg> {
        let open = self.video.is_some() && (self.state.failed.is_none() || self.stopped());
        let length = self.state.duration.unwrap_or(0) as f32 / 1e9;
        let at = self.dragging.unwrap_or(self.place() as f32 / 1e9).min(length.max(0.0));
        let at_words = clock((at as f64 * 1e9) as u64);
        let (play_glyph, play_name) = if self.state.playing { (Glyph::Pause, "Pause") } else { (Glyph::Play, "Play") };
        let several = self.queue.len() > 1;
        let line: Element<Msg> = if open && self.state.seekable && length > 0.0 {
            slider(0.0, length, at, Msg::Drag)
                .on_release(Msg::Dropped)
                .width(Length::FILL)
                .name("Position")
                .value(at_words.clone())
        } else {
            space().width(Length::FILL).height(Length::Fixed(20.0))
        };
        // The transport, as AlbumWall's, in the middle: previous, back ten
        // seconds, play or pause, on ten seconds, next.
        let seconds = (STEP / 1_000_000_000) as u8;
        // All five always there, in their places; one that does not apply
        // now (no queue, nowhere to step to) is faint.
        let seekable = open && self.state.seekable;
        let next = (several && self.index + 1 < self.queue.len()).then_some(Msg::Next);
        let middle: Vec<Element<Msg>> = vec![
            transport(Glyph::Previous, transport::SIZE, "Previous", several.then_some(Msg::Previous), t),
            transport(
                Mark::Back(seconds),
                transport::SIZE,
                "Back ten seconds",
                seekable.then_some(Msg::Skip(false)),
                t,
            ),
            transport(play_glyph, transport::PLAY_SIZE, play_name, open.then_some(Msg::Toggle), t),
            transport(
                Mark::Forward(seconds),
                transport::SIZE,
                "Forward ten seconds",
                seekable.then_some(Msg::Skip(true)),
                t,
            ),
            transport(Glyph::Next, transport::SIZE, "Next", next, t),
        ];
        let whole = self.state.duration.map(clock).unwrap_or_else(|| "–:––".into());
        let sound: Vec<Element<Msg>> = vec![
            transport(
                if self.muted { Mark::Muted } else { Mark::Sound },
                transport::SIZE,
                if self.muted { "Sound on" } else { "Mute" },
                Some(Msg::Mute),
                t,
            ),
            slider(0.0, 1.0, self.volume, Msg::Volume)
                .width(Length::Fixed(84.0))
                .name("Volume")
                .value(format!("{}%", (self.volume * 100.0).round())),
        ];
        let mut ends: Vec<Element<Msg>> = Vec::new();
        if self.state.subtitles {
            ends.push(transport(
                Mark::Subtitles,
                transport::SIZE,
                if self.subtitles { "Hide the subtitles" } else { "Show the subtitles" },
                Some(Msg::Subtitles),
                t,
            ));
        }
        if several {
            ends.push(transport(
                Mark::Queue,
                transport::SIZE,
                if self.queue_hidden { "Show the queue" } else { "Hide the queue" },
                Some(Msg::Queue),
                t,
            ));
        }
        ends.push(transport(
            if self.fullscreen { Mark::Windowed } else { Mark::Fullscreen },
            transport::SIZE,
            if self.fullscreen { "Leave the whole screen" } else { "Whole screen" },
            Some(Msg::Fullscreen),
            t,
        ));
        let group = |items: Vec<Element<Msg>>| row(items).spacing(6.0).align(Align::Center);
        if pill {
            // Everything in one floating piece: sound, the transport, the
            // rest; under them the time on either side of the line.
            let mut right = vec![flexible()];
            right.extend(ends);
            let mut left = sound;
            left.push(flexible());
            let top = row(vec![group(left).width(Length::FILL), group(middle), group(right).width(Length::FILL)])
                .align(Align::Center)
                .width(Length::FILL);
            let under = row(vec![
                label(at_words.clone()).size(12.0).mono().name("Time played"),
                line,
                label(whole).size(12.0).mono().name("Length"),
            ])
            .spacing(10.0)
            .align(Align::Center)
            .width(Length::FILL);
            return panel(column(vec![top, under]).spacing(4.0).width(Length::FILL))
                .padding(Padding { top: 10.0, right: 16.0, bottom: 8.0, left: 16.0 })
                .width(Length::Fixed(600.0));
        }
        // A bar: the line across the whole width; under it the time at the
        // left, the transport in the middle, sound and the rest at the right.
        let mut right = vec![flexible()];
        right.extend(sound);
        right.push(space().width(Length::Fixed(6.0)));
        right.extend(ends);
        let left = vec![label(format!("{at_words} / {whole}")).size(13.0).mono().name("Time"), flexible()];
        let items = vec![group(left).width(Length::FILL), group(middle), group(right).width(Length::FILL)];
        // A row takes no padding of its own: the room around it is a panel's.
        let bar = panel(row(items).spacing(6.0).align(Align::Center).width(Length::FILL))
            .padding(Padding { top: 2.0, bottom: 10.0, left: 16.0, right: 12.0 })
            .width(Length::FILL);
        // A waveform is the position itself: no line under it.
        if self.wave().is_some() {
            return bar;
        }
        column(vec![panel(line).padding(Padding::hv(0.0, 14.0)).width(Length::FILL), bar]).width(Length::FILL)
    }

    /// The controls as they lie over a video's foot: one floating piece in
    /// its middle, the picture showing round it.
    fn controls_over(&self, t: &Theme, veil: vergence_scene::Color) -> Element<Msg> {
        let piece = panel(self.controls(t, true))
            .radius(16.0)
            .color(veil)
            .edge(vergence_scene::Color { a: 40, ..t.text }, 1.0)
            .over_pages();
        column(vec![row(vec![flexible(), piece, flexible()]).width(Length::FILL), space().height(Length::Fixed(18.0))])
            .width(Length::FILL)
    }

    /// The queue down the window's side: each file by name, the one
    /// playing marked; one pressed plays.
    fn queue_list(&self) -> Element<Msg> {
        let rows: Vec<Element<Msg>> = self
            .queue
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                button(label(name.clone()).size(12.0).elide().width(Length::FILL))
                    .look(if i == self.index { ButtonLook::Selected } else { ButtonLook::Plain })
                    .padding(Padding::hv(5.0, 10.0))
                    .width(Length::FILL)
                    .on_press(Msg::Jump(i))
                    .name(format!("Play {name}"))
            })
            .collect();
        scroll(column(rows).width(Length::FILL)).width(Length::Fixed(LIST_W)).height(Length::FILL).name("Queue")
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

    fn view(&self, t: &Theme) -> Element<Msg> {
        if !self.fullscreen {
            self.strip.set(t.top);
        }
        // The window paints its own ground (see `style`) everywhere but
        // where the helper's pictures show through: under a video that is
        // being shown, nothing is painted.
        let shown = self.showing();
        // A video fills its place, its controls over its foot on a veil
        // of the window's ground while they show; anything else stands on
        // the ground with the controls under it.
        let veil = vergence_scene::Color { a: 214, ..t.ground() };
        // Without a video there is one ground, behind everything, and nothing
        // in front of it paints another: two side by side show what is
        // behind the window between them, where their edge falls inside a
        // pixel. A sound with a waveform has its cover there too.
        let wall = self.backdrop.as_ref().filter(|_| !shown && self.wave().is_some());
        let ground = if shown { t.ground() } else { vergence_scene::Color::rgba(0, 0, 0, 0) };
        let stage = if shown {
            // There while they show, and while they fade away.
            let opacity = self.controls_opacity();
            let over = (opacity > 0.0).then(|| self.controls_over(t, veil).opacity(opacity));
            self.picture(over)
        } else {
            panel(self.stage()).radius(0.0).color(ground).width(Length::FILL).height(Length::FILL)
        };
        let top = if self.queue.len() > 1 && !self.queue_hidden && !self.fullscreen {
            let list = panel(self.queue_list()).radius(0.0).color(ground).height(Length::FILL);
            row(vec![stage, vrule(), list]).width(Length::FILL).height(Length::FILL)
        } else {
            stage
        };
        // The strip under the server's bar: the window's ground, as the rest;
        // a video with the window to itself runs up under the bar, which is
        // glass over it while it shows.
        let mut all = Vec::new();
        if !self.alone() {
            all.push(panel(space()).radius(0.0).color(ground).width(Length::FILL).height(Length::Fixed(t.top)));
        }
        all.push(top);
        if !shown {
            all.push(panel(self.controls(t, false)).radius(0.0).color(ground).width(Length::FILL));
        }
        let all = column(all).width(Length::FILL).height(Length::FILL);
        if shown {
            return all;
        }
        let Some(wall) = wall else {
            return panel(all).radius(0.0).color(t.ground()).width(Length::FILL).height(Length::FILL);
        };
        stack(vec![
            picture(wall.picture.clone())
                .fit(vergence_widgets::Fit::Cover)
                .width(Length::FILL)
                .height(Length::FILL)
                .name("Cover art"),
            panel(space())
                .radius(0.0)
                .color(wall.veil(vergence_scene::Color { a: 255, ..t.ground() }, t.dark))
                .width(Length::FILL)
                .height(Length::FILL),
            all,
        ])
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Toggle => self.toggle(),
            Msg::Picture => {
                if self.pressed.take().is_some_and(|t| t.elapsed() < DOUBLE) {
                    self.set_fullscreen(!self.fullscreen, window);
                } else {
                    self.pressed = Some(std::time::Instant::now());
                }
            }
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
            Msg::Queue => self.queue_hidden = !self.queue_hidden,
            Msg::Skip(on) => self.run(if on { cmd::FORWARD } else { cmd::BACK }, window),
            Msg::Subtitles => self.run(cmd::SUBTITLES, window),
            Msg::Next => self.step(1),
            Msg::Previous => self.step(-1),
            Msg::Jump(i) => self.go(i),
        }
    }

    /// The pointer moving, a press or a key brings a video's controls back
    /// (and keeps them a while); the pointer gone, they go.
    fn saw(&mut self, input: &Input) {
        self.reveal.saw(input);
    }

    fn saw_changed(&mut self) -> bool {
        self.controls_turned()
    }

    fn resized(&mut self, width: f32, height: f32) {
        self.height = height;
        if !self.fullscreen {
            self.size = Some((width, height));
        }
    }

    /// Only while the controls fade.
    fn animating(&self) -> bool {
        self.reveal.animating()
    }

    fn scale(&mut self, scale: f32) -> bool {
        self.scale = scale;
        true
    }

    fn focus_moved(&mut self, name: Option<String>) {
        self.on_position = name.as_deref() == Some("Position");
    }

    /// The arrows go on being the player's own after the waveform is pressed,
    /// which gives it the keyboard (a slider's keys step a hundredth).
    fn key_first(&mut self, input: &Input, window: &mut Window) -> Option<bool> {
        let Input::Key { sym: 0xff51..=0xff54, pressed: true, .. } = input else { return None };
        (self.on_position && self.waved.is_some()).then(|| self.input(input, window))
    }

    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        let Input::Key { sym, pressed: true, modifiers: m, .. } = input else { return false };
        const LEFT: u32 = 0xff51;
        const UP: u32 = 0xff52;
        const RIGHT: u32 = 0xff53;
        const DOWN: u32 = 0xff54;
        const ESCAPE: u32 = 0xff1b;
        // The commands' keys (Ctrl+O, Ctrl+W, Ctrl+L, Ctrl+Left and Right,
        // F11) come as commands, from the table in `commands`; here are
        // the plain keys, a player's own.
        if m.ctrl || m.alt || m.logo {
            return false;
        }
        match *sym {
            0x20 => self.run(cmd::PLAY, window),
            LEFT => self.run(cmd::BACK, window),
            RIGHT => self.run(cmd::FORWARD, window),
            UP => self.set_volume(self.volume + 0.05),
            DOWN => self.set_volume(self.volume - 0.05),
            0x6d | 0x4d => self.run(cmd::MUTE, window),
            0x73 | 0x53 if self.state.subtitles => self.run(cmd::SUBTITLES, window),
            0x66 | 0x46 => self.run(cmd::FULLSCREEN, window),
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
        let pending = std::mem::take(&mut self.pending);
        self.take(&pending, false);
        // The size waiting is asked for then (`woken`).
        if self.asked.is_some()
            && let Some(w) = &self.waker
        {
            w.wake();
        }
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        // Chosen in Open, or handed over by another start: the first file
        // plays in place of what played, and the window comes forward.
        let taken: Vec<hand::Handed> = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        for (add, files) in taken {
            self.take(&files, add);
            // Added to the queue: what plays goes on, where it is.
            if !add {
                window.activate();
            }
        }
        self.bus_asked(window);
        // The region's token to the helper, which fills it from then on.
        if let (Some(v), Some(token)) = (self.video.as_mut(), self.region.take_token()) {
            v.ask(Ask::Join(token));
        }
        // Gone on to the next file by itself (Hymie, without a gap): the
        // queue follows, and the file after is told in its turn.
        if let Some((followed, Some(path))) = self.video.as_ref().map(|v| v.followed())
            && followed > self.followed
        {
            self.index = (self.index + (followed - self.followed) as usize).min(self.queue.len().saturating_sub(1));
            self.followed = followed;
            self.path = Some(path);
            self.turn();
            self.follow();
        }
        self.ask_size(window);
        // A cover the helper found in the file: decoded apart, shown when it comes.
        if let Some(v) = self.video.as_mut() {
            let waker = self.waker.clone();
            v.decode_cover(move || {
                if let Some(w) = &waker {
                    w.wake();
                }
            });
        }
        let now = self.video.as_ref().map(|v| v.now()).unwrap_or_default();
        // A cover comes after the rest, with nothing else new.
        let covered = self.video.as_ref().is_some_and(|v| v.cover().is_some());
        // So does the waveform, a piece at a time.
        let waved = self.video.as_ref().and_then(|v| v.waved());
        let changed = now != self.state || covered != self.covered || waved != self.waved;
        (self.covered, self.waved) = (covered, waved);
        match self.video.as_ref().and_then(|v| v.cover()) {
            Some(c) if self.backdrop.as_ref().is_some_and(|b| b.is_of(&c)) => {}
            cover => self.backdrop = cover.map(backdrop::Backdrop::new),
        }
        self.state = now;
        // There, where it was asked to go (or it never said so: two seconds
        // is long enough to wait): the slider follows the playing again.
        if let Some((ns, when)) = self.sought
            && (self.state.at.abs_diff(ns) < 1_500_000_000 || when.elapsed() > std::time::Duration::from_secs(2))
        {
            self.sought = None;
        }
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
        // Played to its end: it has no place any more, and the next of the
        // queue plays.
        if self.state.ended {
            self.keep_place();
            if self.index + 1 < self.queue.len() {
                self.go(self.index + 1);
            }
        }
        self.tell_bus();
        // Told here, as the helper tells what plays (ten times a second while it does).
        self.keep_awake(window);
        // The controls' time ran out (the helper wakes the window ten times
        // a second while it plays: no timer of its own is kept for this).
        let hid = self.controls_turned();
        self.reread() | changed | hid
    }

    fn seen(&mut self, seen: bool, window: &mut Window) {
        self.unseen = !seen;
        self.keep_awake(window);
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        Some((
            false,
            vec![
                C::role(cmd::OPEN, Role::Open).featured(),
                C::role(cmd::CLOSE, Role::CloseWindow),
                C::own(cmd::PLAY, "Playing", if self.state.playing { "Pause" } else { "Play" }, "Space").featured(),
                C::own(cmd::BACK, "Playing", "Back ten seconds", "Left"),
                C::own(cmd::FORWARD, "Playing", "Forward ten seconds", "Right"),
                C::own(cmd::NEXT, "Playing", "Next in the queue", "Ctrl+Right"),
                C::own(cmd::PREVIOUS, "Playing", "Previous in the queue", "Ctrl+Left"),
                C::own(cmd::MUTE, "Playing", "Mute", "M").checked(self.muted),
                C::own(cmd::SUBTITLES, "View", "Subtitles", "S").checked(self.subtitles && self.state.subtitles),
                C::own(cmd::QUEUE, "View", "Queue", "Ctrl+L").checked(self.queue.len() > 1 && !self.queue_hidden),
                // F11, as in every app (F too, a player's key).
                C::own(cmd::FULLSCREEN, "View", "Whole screen", "F11").checked(self.fullscreen),
                C::role(cmd::SETTINGS, Role::Settings),
                C::role(cmd::ABOUT, Role::About),
            ],
        ))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        self.run(id, window);
    }

    /// Under its bar, for the glass (`style`): the strip there is its ground.
    fn under_bar(&self) -> bool {
        true
    }

    /// A plain bar with the title; over a video that has the window to
    /// itself it goes with the controls (the server shows it again whenever
    /// the pointer is where it belongs).
    fn bar_row(&self) -> Option<BarRow> {
        Some(BarRow::title().hidden(self.alone() && !self.controls_shown()))
    }

    /// A sound's window is another to window memory: its first opens at its
    /// own size, not where the last video was.
    fn role(&self) -> String {
        match self.born {
            Kind::Video => "main".into(),
            Kind::Sound => "sound".into(),
        }
    }

    fn token(&self) -> String {
        let token = &self.session.place(self.born).token;
        if token.is_empty() { "new".into() } else { token.clone() }
    }

    fn token_given(&mut self, token: &str) {
        self.session.place_mut(self.born).token = token.to_string();
        self.keep_session();
    }

    fn session_ending(&mut self) {
        self.ending = true;
        self.keep_size();
        self.keep_session();
        self.keep_place();
    }

    /// Closed: by the person (the file is not kept for the next start, its
    /// place is, if it is a long one), or by the session's end (both kept
    /// already). The helper goes with the file.
    fn closed(&mut self) {
        if !self.ending {
            self.keep_place();
            self.keep_size();
            self.keep_session();
        }
        self.video = None;
    }

    fn style(&self) -> vergence_ui::Style {
        // Any glass at all puts the helper's pictures behind the window's
        // own (in front otherwise), so the mark can stand on the video; the
        // server takes it only from a window drawing under its bar
        // (`under_bar`), and the window then paints its own ground
        // wherever the video is not.
        vergence_ui::Style { min: (keep::LEAST.0.into(), keep::LEAST.1.into()), glass: 1.0, ..Default::default() }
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
                rows: vec![
                    Row::new(
                        "resume",
                        "Pick up long files where they were left",
                        "A file of twenty minutes or more opens where it was stopped.",
                        Control::Switch { default: true },
                    ),
                    Row::new(
                        "subtitles",
                        "Show subtitles",
                        "A file's own, or a subtitle file beside it under its name. S turns them on and off while playing.",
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
    // `--queue`: the files go after what plays, not in its place.
    let queue = args.iter().any(|a| a == "--queue");
    let files: Vec<PathBuf> = args
        .iter()
        .filter(|a| !a.starts_with("--"))
        .map(|a| vergence_types::path_of_link(a).unwrap_or_else(|| PathBuf::from(a)))
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .collect();
    // One player: a running one takes the files (or comes forward).
    if hand::hand_over(queue, &files) {
        return;
    }
    let mut player = Player::new(files);
    if let mpris::Start::First(client) = mpris::claim(&WHO) {
        player.bus = Some(client);
    }
    let size = with_room(player.kind.size(), player.added);
    if let Err(e) = vergence_widgets::run(player, size) {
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
