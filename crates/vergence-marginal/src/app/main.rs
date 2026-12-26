//! Marginal for Vergence: the window (marginal milestone 1, step 4). A
//! music library's tags, art and lyrics: every album marked clean, fixable
//! or missing something; each album's fields across its files with the key
//! each is stored under; the tracks with their checks; the raw frames of any
//! file; the art beside the tracks and inside them. Edits go to Pending and
//! nothing is written until Write; Undo takes back a whole write.
//!
//! The Avalonia Marginal is the reference for what it shows and how it is
//! laid out (library | album | art); docs/app-spec.md is what it keeps to.
//! The engine (reading, the checks, Write and Undo) is this crate's library;
//! the window's long work runs in work.rs.
//!
//! Start reading: `Marginal::view`, then `album_page` and `art_column`.

mod art;
mod lookup;
mod lyrics;
mod panes;
mod work;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use std::cell::Cell;
use vergence_marginal::album::{Album, Tone};
use vergence_marginal::change::Change;
use vergence_marginal::cleanup::Cleanup;
use vergence_marginal::fields::{self, Field};
use vergence_marginal::lyrics::Where;
use vergence_marginal::read::Lyrics;
use vergence_marginal::{pending, write};
use vergence_scene::Image;

use vergence_ui::{AppCommand as C, BarStyle, Role};
use vergence_widgets::ask::{self, Said};
use vergence_widgets::prefs::{Choice, Control, Page, Part, Prefs, PrefsMsg, Row, Rows, keys};
use vergence_widgets::{
    Align, ButtonLook, Chip, Element, Input, Length, Padding, Program, Theme, Waker, Window, button, chip, column,
    field, grid, label, panel, picture, row, rule, scroll, space,
};
use vergence_widgets::{Axis, Divide, Pulled, divider};
use work::{Art, Event, Work};

const APP_ID: &str = "vergence-marginal";
const SECTION: &str = "[marginal]";
const SIDEBAR: f32 = 270.0;
/// The page tabs' ids in the bar.
const TAB_TAGS: u32 = 1;
const TAB_LYRICS: u32 = 2;
const ART_COLUMN: f32 = 340.0;
/// How far each column may be pulled: the library list, the art column, the
/// Lyrics tab's tracks and its side column.
const SIDE_LIMITS: (f32, f32) = (200.0, 480.0);
const ART_LIMITS: (f32, f32) = (240.0, 720.0);
const TRACKS_LIMITS: (f32, f32) = (200.0, 420.0);
const LYRICS_SIDE_LIMITS: (f32, f32) = (280.0, 560.0);
/// The album page's least width: narrower, the art column gives way, then
/// the library list.
const PAGE_MIN: f32 = 460.0;
/// A page narrower than this leaves "Stored as" out of the album's fields:
/// the values need the room.
const STORED_FULL: f32 = 620.0;
/// The Lyrics tab's editor's least width, beside its tracks and side column.
const EDITOR_MIN: f32 = 380.0;
/// Below this, the tracks table leaves out Tags, Art and Lyrics (the
/// selected file's facts still say them).
const TABLE_FULL: f32 = 680.0;

/// A column whose width is pulled by its divider and kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Side,
    Art,
    Tracks,
    LyricsSide,
}
const ROW_H: f32 = 46.0;

mod cmd {
    pub const OPEN: u32 = 1;
    pub const REREAD: u32 = 2;
    pub const WRITE: u32 = 3;
    pub const UNDO: u32 = 4;
    pub const DISCARD: u32 = 5;
    pub const FIELDS: u32 = 6;
    pub const RAW: u32 = 7;
    pub const FIND: u32 = 8;
    pub const SETTINGS: u32 = 9;
    pub const ABOUT: u32 = 10;
    pub const CLOSE: u32 = 11;
    pub const FIND_ART: u32 = 12;
    pub const LOOKUP: u32 = 13;
    pub const KEYS: u32 = 14;
    /// The whole library's clean-ups: CLEAN + their place in Cleanup::LIBRARY.
    pub const CLEAN: u32 = 20;
    /// This album's: CLEAN_ALBUM + their place in Cleanup::LIBRARY, then Mark as compilation.
    pub const CLEAN_ALBUM: u32 = 30;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Show {
    All,
    Flac,
    Mp3,
    M4a,
    NeedsWork,
    /// Albums with changes in Pending (after a clean-up of the whole library).
    Pending,
}

impl Show {
    const ALL: [Show; 5] = [Show::All, Show::Flac, Show::Mp3, Show::M4a, Show::NeedsWork];
    fn words(self) -> &'static str {
        match self {
            Show::All => "All",
            Show::Flac => "FLAC",
            Show::Mp3 => "MP3",
            Show::M4a => "M4A",
            Show::NeedsWork => "Needs work",
            Show::Pending => "Pending",
        }
    }
    fn takes(self, a: &Album) -> bool {
        match self {
            Show::All => true,
            Show::Flac | Show::Mp3 | Show::M4a => a.formats().contains(self.words()),
            Show::NeedsWork => matches!(a.status(), Tone::Fixable | Tone::Missing),
            // Decided with Pending, in shown_albums.
            Show::Pending => true,
        }
    }
}

/// One line of the library list: title, artist and year, formats, the
/// summary, its tone, whether it is the open album, and its folder.
type LibraryRow = (String, String, String, String, Tone, bool, PathBuf);

/// What is being typed into: an album-wide field, or one of the chosen file's.
#[derive(Debug, Clone, PartialEq)]
struct Editing {
    field: Field,
    /// None: every file of the album.
    track: Option<PathBuf>,
    text: String,
}

#[derive(Debug, Clone)]
enum Msg {
    Divide(Pane, vergence_widgets::Divide),
    Open,
    Filter(String),
    Show(Show),
    Pick(PathBuf),
    Track(usize),
    Raw(bool),
    Edit(Field, Option<PathBuf>),
    Typed(String),
    Commit,
    Discard(usize),
    DiscardAll,
    Write,
    Undo,
    FindArt(art::Slot),
    Lookup,
    /// A clean-up: for the whole library (true) or this album.
    Clean(Cleanup, bool),
    /// The toolbar's Clean up ▾: its menu, where it was pressed.
    CleanMenu,
    /// The Lyrics tab (true) or Tags & art.
    Tab(bool),
    Lyr(lyrics::L),
}

/// What the app keeps between runs (APP-1 to 3), owner-only in the state
/// folder: its window token, the library, and, only while a session ends or
/// after a crash, the album that was open; and the Lyrics tab's choices
/// (where lyrics are written, the volume), as the Avalonia Marginal kept them.
#[derive(Debug, Clone, PartialEq)]
struct Kept {
    token: String,
    root: Option<PathBuf>,
    album: Option<PathBuf>,
    raw: bool,
    /// Still open when last written: a crash or a logout, so the album comes back.
    open: bool,
    lyrics_to: Where,
    volume: f32,
    side_w: f32,
    art_w: f32,
    tracks_w: f32,
    lyrics_side_w: f32,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            token: String::new(),
            root: None,
            album: None,
            raw: false,
            open: false,
            lyrics_to: Where::default(),
            volume: 0.8,
            side_w: SIDEBAR,
            art_w: ART_COLUMN,
            tracks_w: lyrics::TRACKS,
            lyrics_side_w: lyrics::SIDE,
        }
    }
}

fn kept_path() -> Option<PathBuf> {
    vergence_widgets::session::state_dir().map(|d| d.join("marginal/session"))
}

impl Kept {
    fn load() -> Kept {
        let Some(text) = kept_path().and_then(|p| std::fs::read_to_string(p).ok()) else { return Kept::default() };
        let mut k = Kept::default();
        // A file from before the columns were widened holds the widths they
        // had then, pulled or not: those that match were never pulled.
        let newer = text.lines().any(|l| l == "columns=2");
        let own = |value: &str, was: &str| !newer && value == was;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            match key {
                "token" => k.token = value.into(),
                "root" if !value.is_empty() => k.root = Some(value.into()),
                "album" if !value.is_empty() => k.album = Some(value.into()),
                "raw" => k.raw = value == "true",
                "open" => k.open = value == "true",
                "lyrics_to_tag" => k.lyrics_to.tag = value == "true",
                "lyrics_to_lrc" => k.lyrics_to.lrc = value == "true",
                "lyrics_times_in_tag" => k.lyrics_to.times_in_tag = value == "true",
                "side_width" if !own(value, "260") => k.side_w = width(value, SIDEBAR, SIDE_LIMITS),
                "art_width" if !own(value, "300") => k.art_w = width(value, ART_COLUMN, ART_LIMITS),
                "tracks_width" if !own(value, "200") => k.tracks_w = width(value, lyrics::TRACKS, TRACKS_LIMITS),
                "lyrics_side_width" => k.lyrics_side_w = width(value, lyrics::SIDE, LYRICS_SIDE_LIMITS),
                "volume" => {
                    if let Ok(v) = value.parse::<f32>()
                        && (0.0..=1.0).contains(&v)
                    {
                        k.volume = v;
                    }
                }
                _ => {}
            }
        }
        k
    }

    fn save(&self) {
        let Some(path) = kept_path() else { return };
        let line = |p: &Option<PathBuf>| {
            // A path with a line break in it is not kept (it would split the file).
            p.as_ref().map(|p| p.to_string_lossy().into_owned()).filter(|s| !s.contains('\n')).unwrap_or_default()
        };
        let text = format!(
            "token={}\nroot={}\nalbum={}\nraw={}\nopen={}\nlyrics_to_tag={}\nlyrics_to_lrc={}\n\
             lyrics_times_in_tag={}\nvolume={:.2}\nside_width={}\nart_width={}\ntracks_width={}\n\
             lyrics_side_width={}\ncolumns=2\n",
            self.token,
            line(&self.root),
            line(&self.album),
            self.raw,
            self.open,
            self.lyrics_to.tag,
            self.lyrics_to.lrc,
            self.lyrics_to.times_in_tag,
            self.volume,
            self.side_w,
            self.art_w,
            self.tracks_w,
            self.lyrics_side_w
        );
        if let Err(e) = vergence_widgets::session::write_private(&path, &text) {
            eprintln!("{APP_ID}: the session could not be kept: {e}");
        }
    }
}

struct Marginal {
    desktop: String,
    stamp: Option<vergence_config::Stamp>,
    waker: Option<Waker>,
    /// The dividers' pulls, one a pane.
    pulls: [vergence_widgets::Pull; 4],
    /// The window's width, so the columns leave the page its room.
    width: f32,
    /// "Discard N pending changes?" asked as the window closes: its answer.
    asking: Option<Rc<Cell<Option<Said>>>>,
    /// What an Undo left because it was changed since, to be asked about; then
    /// the question open about it.
    refused: Option<work::Refused>,
    skipping: Option<(work::Refused, Rc<Cell<Option<Said>>>)>,
    work: Option<Work>,
    kept: Kept,
    /// A folder named on the command line: opened whatever the setting says.
    asked: bool,
    ending: Option<std::time::Instant>,
    /// The library being shown, its albums in library order.
    albums: Vec<Album>,
    generation: u64,
    /// Albums listed and read so far; None once read whole.
    reading: Option<(usize, usize)>,
    /// Why Write is off for this library (a network share).
    read_only: Option<String>,
    filter: String,
    show: Show,
    album: Option<PathBuf>,
    track: usize,
    raw: bool,
    editing: Option<Editing>,
    pending: Vec<Change>,
    /// A write or undo is under way.
    writing: bool,
    /// The last outcome to say: a write's problems, an undo done.
    note: Option<String>,
    art: HashMap<Art, Option<Arc<Image>>>,
    backups: (u64, usize),
    undoable: bool,
    chosen: Arc<std::sync::Mutex<Option<PathBuf>>>,
    prefs_open: Rc<std::cell::Cell<bool>>,
    prefs_ask: Rc<PrefsAsk>,
    /// What the art picker hands back for Pending.
    picked: Rc<RefCell<Option<Vec<Change>>>>,
    focus_wanted: Option<Option<String>>,
    focus: Option<String>,
    lyrics: lyrics::LyricsTab,
    /// Where the last press was (window points), for a menu opened by a button.
    press_at: (f32, f32),
}

fn desktop_text() -> (String, Option<vergence_config::Stamp>) {
    let path = vergence_widgets::prefs::desktop_path();
    (vergence_config::effective_text_with(path.as_deref()), path.map(|p| vergence_config::stamp_with(Some(&p))))
}

impl Marginal {
    fn new(root: Option<PathBuf>) -> Marginal {
        let (desktop, stamp) = desktop_text();
        let mut kept = Kept::load();
        let restoring = kept.open && vergence_widgets::session::restore();
        if !restoring {
            kept.album = None;
            kept.raw = false;
        }
        let (lyrics_to, volume) = (kept.lyrics_to, kept.volume);
        let asked = root.is_some();
        if asked {
            kept.root = root;
            kept.album = None;
        }
        Marginal {
            desktop,
            stamp,
            waker: None,
            pulls: Default::default(),
            width: 1280.0,
            asking: None,
            refused: None,
            skipping: None,
            work: None,
            raw: kept.raw,
            album: kept.album.clone(),
            kept,
            asked,
            ending: None,
            albums: Vec::new(),
            generation: 0,
            reading: None,
            read_only: None,
            filter: String::new(),
            show: Show::All,
            track: 0,
            editing: None,
            pending: Vec::new(),
            writing: false,
            note: None,
            art: HashMap::new(),
            backups: (0, 0),
            undoable: false,
            chosen: Default::default(),
            prefs_open: Default::default(),
            prefs_ask: Default::default(),
            picked: Default::default(),
            focus_wanted: None,
            focus: None,
            lyrics: lyrics::LyricsTab::kept(lyrics_to, volume),
            press_at: (0.0, 0.0),
        }
    }

    fn reopen_last(&self) -> bool {
        vergence_ui::table_value(&self.desktop, SECTION, "reopen").as_deref() != Some("false")
    }

    /// Reads the library at `root`, the one shown until now put away.
    fn open_library(&mut self, root: PathBuf) {
        self.read_only = write::on_network_share(&root)
            .then(|| "This library is on a network share, so it opens read only: a rename there is not always safe. Copy the edits from a local library.".to_string());
        self.albums.clear();
        self.pending.clear();
        self.editing = None;
        self.note = None;
        self.art.clear();
        if self.kept.root.as_ref() != Some(&root) {
            self.album = None;
        }
        self.kept.root = Some(root.clone());
        self.keep();
        if let Some(w) = &self.work {
            self.generation = w.read(&root);
            self.reading = Some((0, 0));
        }
    }

    fn keep(&mut self) {
        self.kept.album = self.album.clone();
        self.kept.raw = self.raw;
        self.kept.open = true;
        self.kept.save();
    }

    fn choose_folder(&mut self, window: &mut Window) {
        let chosen = self.chosen.clone();
        let waker = self.waker.clone();
        let d = vergence_widgets::filedialog::FileDialog::choose_folder(
            APP_ID,
            "Open a music folder",
            self.theme(),
            move |paths| {
                if let Some(p) = paths.into_iter().next() {
                    *chosen.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
                    if let Some(w) = &waker {
                        w.wake();
                    }
                }
            },
        );
        window.open_window(vergence_widgets::window(d));
    }

    /// Settings, at its Keys page when `keys`: turned to it if it is open.
    fn open_settings(&mut self, keys: bool, window: &mut Window) {
        self.prefs_ask.keys.set(keys);
        if self.prefs_open.get() {
            if let Some(w) = self.prefs_ask.waker.borrow().as_ref() {
                w.wake();
            }
            return;
        }
        let waker = self.waker.clone();
        let rows = Box::new(MarginalRows(self.prefs_ask.clone()));
        let prefs = Prefs::new("Marginal", APP_ID, SECTION, false, rows, self.prefs_open.clone()).on_write(move || {
            if let Some(w) = &waker {
                w.wake();
            }
        });
        let prefs = if self.prefs_ask.keys.take() { prefs.at(KEYS_PAGE) } else { prefs };
        window.open_window(vergence_widgets::window(prefs));
    }

    fn open_about(&self, window: &mut Window) {
        let about = vergence_widgets::about::About::new(
            APP_ID,
            "Marginal for Vergence",
            env!("CARGO_PKG_VERSION"),
            "Notes in the margins of your music library: the tags, cover art and lyrics of FLAC, MP3 and M4A files, written safely.",
            self.theme(),
        );
        window.open_window(vergence_widgets::window(about));
    }

    fn reread_desktop(&mut self) -> bool {
        let (text, stamp) = desktop_text();
        if stamp == self.stamp {
            return false;
        }
        (self.desktop, self.stamp) = (text, stamp);
        true
    }

    fn current(&self) -> Option<&Album> {
        let a = self.album.as_ref()?;
        self.albums.iter().find(|x| &x.folder == a)
    }

    fn shown_albums(&self) -> Vec<usize> {
        let words = self.filter.trim().to_lowercase();
        (0..self.albums.len())
            .filter(|&i| {
                let a = &self.albums[i];
                self.show.takes(a)
                    && (self.show != Show::Pending || self.pending.iter().any(|c| c.path.starts_with(&a.folder)))
                    && (words.is_empty()
                        || a.title().to_lowercase().contains(&words)
                        || a.artist().to_lowercase().contains(&words))
            })
            .collect()
    }

    /// The pictures this album shows, asked of the worker once each.
    fn want_art(&mut self) {
        let Some(a) = self.current() else { return };
        let mut wanted = Vec::new();
        for img in [&a.cover, &a.back].into_iter().flatten() {
            wanted.push(Art::File(a.folder.join(&img.name)));
        }
        if a.cover.is_none()
            && let Some(t) = a.tracks.iter().find(|t| t.tags().and_then(|g| g.cover()).is_some())
        {
            wanted.push(Art::Embedded(t.path.clone()));
        }
        for w in wanted {
            if !self.art.contains_key(&w) {
                self.art.insert(w.clone(), None);
                if let Some(work) = &self.work {
                    work.art(w);
                }
            }
        }
    }

    fn take_mail(&mut self) -> bool {
        let Some(work) = &self.work else { return false };
        let mail: Vec<Event> = work.mail().collect();
        if mail.is_empty() {
            return false;
        }
        for e in mail {
            match e {
                Event::Listed { generation, total } if generation == self.generation => {
                    self.reading = Some((0, total));
                }
                Event::Album { generation, album } if generation == self.generation => {
                    let at = self.albums.partition_point(|x| x.sort_key() <= album.sort_key());
                    self.albums.insert(at, *album);
                    if let Some((done, total)) = &mut self.reading {
                        *done += 1;
                        *total = (*total).max(*done);
                    }
                }
                Event::Read { generation } if generation == self.generation => {
                    self.reading = None;
                    if self.album.is_none() {
                        self.album = self.shown_albums().first().map(|&i| self.albums[i].folder.clone());
                    }
                }
                Event::Art { art, image } => {
                    self.art.insert(art, image);
                }
                Event::Written { undo, problems, albums, refused } => {
                    self.writing = false;
                    self.refused = refused;
                    for a in albums {
                        if let Some(slot) = self.albums.iter_mut().find(|x| x.folder == a.folder) {
                            *slot = a;
                        }
                    }
                    self.art.clear();
                    if self.lyrics.on {
                        let track = self.lyrics.track.clone();
                        self.lyrics_show(track);
                    }
                    self.note = Some(if problems.is_empty() {
                        if undo {
                            "Undone: every file is as it was before that write.".into()
                        } else {
                            "Written.".into()
                        }
                    } else {
                        let list: Vec<String> = problems.iter().map(|(f, why)| format!("{f}: {why}")).collect();
                        format!(
                            "{} for {} file{}, which {} as {} was: {}",
                            if undo { "Undo did not finish" } else { "Not written" },
                            problems.len(),
                            if problems.len() == 1 { "" } else { "s" },
                            if problems.len() == 1 { "is left" } else { "are left" },
                            if problems.len() == 1 { "it" } else { "they" },
                            list.join("; ")
                        )
                    });
                    if let Some(w) = &self.work {
                        w.backups();
                    }
                }
                Event::Skipped { refused, problem } => {
                    self.writing = false;
                    self.note = Some(match problem {
                        None => refused.skipped(),
                        Some(why) => format!("Not skipped: {why} No file was changed."),
                    });
                    if let Some(w) = &self.work {
                        w.backups();
                    }
                }
                Event::Backups { bytes, writes, undoable } => {
                    self.backups = (bytes, writes);
                    self.undoable = undoable;
                }
                _ => {}
            }
        }
        self.want_art();
        true
    }

    /// The art picker's and the lookup's changes, into Pending: the same
    /// field, picture or file again replaces the one pending for it.
    fn take_picked(&mut self) -> bool {
        let Some(changes) = self.picked.borrow_mut().take() else { return false };
        let n = changes.len();
        self.pending.retain(|p| !changes.iter().any(|c| c.path == p.path && c.op == p.op && c.key == p.key));
        self.pending.extend(changes);
        self.note = Some(format!("Added {n} change{} to Pending", if n == 1 { "" } else { "s" }));
        true
    }

    fn open_art(&mut self, slot: art::Slot, window: &mut Window) {
        let Some(a) = self.current() else { return };
        let picker = art::ArtPicker::new(a, slot, self.theme(), APP_ID, self.picked.clone());
        window.open_window(vergence_widgets::window(picker));
    }

    fn open_lookup(&mut self, window: &mut Window) {
        let Some(a) = self.current() else { return };
        let l = lookup::Lookup::new(a, self.theme(), APP_ID, self.picked.clone());
        window.open_window(vergence_widgets::window(l));
    }

    fn take_chosen(&mut self) -> bool {
        let Some(folder) = self.chosen.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        self.open_library(folder);
        true
    }

    fn commit(&mut self) {
        let Some(e) = self.editing.take() else { return };
        let Some(a) = self.albums.iter().find(|x| Some(&x.folder) == self.album.as_ref()) else { return };
        let tracks: Vec<&vergence_marginal::album::TrackFile> = match &e.track {
            Some(p) => a.tracks.iter().filter(|t| &t.path == p).collect(),
            None => a.tracks.iter().collect(),
        };
        pending::edit_field(&mut self.pending, &tracks, e.field, Some(e.text));
        self.note = None;
    }

    /// Pending after any change to it: an MP3 changed loses its ID3v1 tag,
    /// said as its own line (pending::drop_id3v1).
    fn tidy_pending(&mut self) {
        let albums = &self.albums;
        let has_v1 = |p: &Path| {
            p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3"))
                && p.parent().and_then(|f| albums.iter().find(|a| a.folder == f)).is_some_and(|a| {
                    a.tracks
                        .iter()
                        .any(|t| t.path == p && t.tags().is_some_and(|g| g.has_id3v1 && g.read_only.is_none()))
                })
        };
        pending::drop_id3v1(&mut self.pending, has_v1);
    }

    fn write(&mut self) {
        self.tidy_pending();
        if self.pending.is_empty() || self.writing || self.read_only.is_some() {
            return;
        }
        if let Some(w) = &self.work {
            self.writing = true;
            self.note = Some("Writing…".into());
            w.write(std::mem::take(&mut self.pending));
        }
    }

    fn undo(&mut self) {
        // Asked about the last one still: that comes first.
        if !self.undoable || self.writing || self.read_only.is_some() || self.skipping.is_some() {
            return;
        }
        if let Some(w) = &self.work {
            self.writing = true;
            self.note = Some("Undoing the last write…".into());
            w.undo();
        }
    }

    /// An Undo left files changed since that write, or gone: Skip, or leave it at that.
    fn ask_to_skip(&mut self, window: &mut Window) {
        // One question at a time: asked once the other is answered.
        if self.asking.is_some() {
            return;
        }
        let Some(refused) = self.refused.take() else { return };
        let answer = Rc::new(Cell::new(None));
        let (said, waker) = (answer.clone(), self.waker.clone());
        let (words, detail) = refused.question();
        let q = ask::Ask::choices(APP_ID, &words, &detail, &["Skip"], "Cancel").answer(move |a| {
            said.set(Some(a));
            if let Some(w) = &waker {
                w.wake();
            }
        });
        self.skipping = Some((refused, answer));
        window.open_window(vergence_widgets::window(q));
    }

    fn escape(&mut self) -> bool {
        if self.lyrics_tapping_stop() {
            return true;
        }
        if self.editing.take().is_some() {
            return true;
        }
        if !self.filter.is_empty() && self.focus.as_deref() == Some("Filter albums") {
            self.filter.clear();
            return true;
        }
        false
    }

    // ---- the view ---------------------------------------------------------------

    fn library_list(&self, t: &Theme) -> Element<Msg> {
        let shown = self.shown_albums();
        let (clean, fixable, missing) = self.albums.iter().fold((0, 0, 0), |n, a| match a.status() {
            Tone::Clean | Tone::Note => (n.0 + 1, n.1, n.2),
            Tone::Fixable => (n.0, n.1 + 1, n.2),
            Tone::Missing => (n.0, n.1, n.2 + 1),
        });
        let count = match self.reading {
            Some((done, total)) if total > 0 => format!("reading {done} of {total}"),
            Some(_) => "reading…".into(),
            None => format!("{} album{}", self.albums.len(), if self.albums.len() == 1 { "" } else { "s" }),
        };
        let mut chips: Vec<Element<Msg>> = Show::ALL
            .iter()
            .map(|&s| {
                let n = self.albums.iter().filter(|a| s.takes(a)).count();
                let words = if self.albums.is_empty() { s.words().to_string() } else { format!("{} {n}", s.words()) };
                button(label(words).size(11.0))
                    .look(if self.show == s { ButtonLook::Chosen } else { ButtonLook::Normal })
                    .padding(Padding::hv(2.0, 8.0))
                    .on_press(Msg::Show(s))
                    .name(format!("Show {}", s.words()))
            })
            .collect();
        let rows: Rc<Vec<LibraryRow>> = Rc::new(
            shown
                .iter()
                .map(|&i| {
                    let a = &self.albums[i];
                    let sub = if a.year().is_empty() {
                        a.artist().to_string()
                    } else {
                        format!("{} · {}", a.artist(), a.year())
                    };
                    (
                        a.title(),
                        sub,
                        a.formats(),
                        a.summary(),
                        a.status(),
                        Some(&a.folder) == self.album.as_ref(),
                        a.folder.clone(),
                    )
                })
                .collect(),
        );
        let th = t.clone();
        let list_rows = rows.clone();
        let list = grid(
            rows.len(),
            |w| (1, w, ROW_H),
            0.0,
            2.0,
            move |i, _| {
                let (title, sub, formats, summary, tone, here, folder) = list_rows[i].clone();
                let soft = |l: Element<Msg>| l.dim();
                let mark = tone_chip(&th, &summary, tone);
                // Two lines, each with its words and its mark: a long check
                // ("embedded art differs from cover.jpg") is cut, never the title.
                button(
                    column(vec![
                        row(vec![label(title.clone()).elide().width(Length::FILL), chip(&th, formats, Chip::Kind)])
                            .spacing(8.0)
                            .align(Align::Center)
                            .width(Length::FILL),
                        row(vec![soft(label(sub).size(11.0).elide().width(Length::FILL)), mark])
                            .spacing(8.0)
                            .align(Align::Center)
                            .width(Length::FILL),
                    ])
                    .spacing(1.0)
                    .width(Length::FILL),
                )
                .look(if here { ButtonLook::Selected } else { ButtonLook::Plain })
                .padding(Padding::hv(5.0, 10.0))
                .width(Length::FILL)
                .height(Length::Fixed(ROW_H))
                .on_press(Msg::Pick(folder))
                .name(format!("{title}, {summary}"))
            },
        );
        // Pending's own chip, while anything is pending.
        if !self.pending.is_empty() || self.show == Show::Pending {
            let albums =
                self.albums.iter().filter(|a| self.pending.iter().any(|c| c.path.starts_with(&a.folder))).count();
            let on = self.show == Show::Pending;
            chips.push(
                button(label(format!("Pending · {albums} album{}", if albums == 1 { "" } else { "s" })).size(11.0))
                    .look(if on { ButtonLook::Chosen } else { ButtonLook::Normal })
                    .padding(Padding::hv(2.0, 8.0))
                    .on_press(Msg::Show(if on { Show::All } else { Show::Pending }))
                    .name(format!("Show the {albums} albums with pending changes")),
            );
        }
        let mut top = vec![
            row(vec![label("Library").size(11.0).dim().weight(600).width(Length::FILL), label(count).size(11.0).dim()])
                .width(Length::FILL),
            field(self.filter.clone(), Msg::Filter)
                .placeholder("Filter by artist or album")
                .search()
                .name("Filter albums")
                .width(Length::FILL),
            // On as many lines as the column's width makes of them.
            row(chips).spacing(4.0).wrap().width(Length::FILL),
        ];
        if !self.albums.is_empty() {
            top.push(label(format!("{clean} clean · {fixable} fixable · {missing} missing")).size(11.0).dim());
        }
        let body: Element<Msg> = if self.kept.root.is_none() {
            column(vec![
                label("Open a folder of music to see what its files hold.").dim().wrap().width(Length::FILL),
                button(label("Open folder…")).look(ButtonLook::Accent).on_press(Msg::Open).name("Open folder"),
            ])
            .spacing(10.0)
            .width(Length::FILL)
        } else if rows.is_empty() && self.reading.is_none() {
            label(if self.albums.is_empty() { "No music files in this folder." } else { "No album matches." })
                .dim()
                .wrap()
                .width(Length::FILL)
        } else {
            scroll(list).name("Library")
        };
        // As tall as the sidebar, so the list scrolls within it (not past the window).
        panel(
            column(vec![column(top).spacing(8.0).width(Length::FILL), body])
                .spacing(10.0)
                .width(Length::FILL)
                .height(Length::FILL),
        )
        .color(t.sidebar)
        .padding(Padding { top: 16.0, bottom: 10.0, left: 14.0, right: 14.0 })
        .radius(0.0)
        .width(Length::Fixed(self.shown_widths().0))
        .height(Length::FILL)
    }

    fn card(t: &Theme, heading: Vec<Element<Msg>>, rows: Vec<Element<Msg>>) -> Element<Msg> {
        let mut inner = vec![
            panel(row(heading).spacing(12.0).width(Length::FILL)).padding(Padding::hv(7.0, 12.0)).width(Length::FILL),
        ];
        for r in rows {
            inner.push(rule());
            inner.push(r);
        }
        panel(column(inner).width(Length::FILL)).color(t.card).radius(8.0).padding(1.0).width(Length::FILL)
    }

    fn head(words: &str, width: Length) -> Element<Msg> {
        label(words).size(11.0).dim().weight(600).width(width)
    }

    /// An album-wide field: its value across the files (or how many values
    /// it has), the pending value if any, and the key it is stored under.
    fn field_row(&self, a: &Album, f: Field) -> Element<Msg> {
        let s = a.summary_of(f);
        let n = a.tracks.len();
        let pending_to: Vec<Option<&str>> =
            a.tracks.iter().filter_map(|tr| pending::pending_value(&self.pending, &tr.path, f)).collect();
        let editing = self.editing.as_ref().filter(|e| e.field == f && e.track.is_none());
        let value: Element<Msg> = if let Some(e) = editing {
            field(e.text.clone(), Msg::Typed).name(format!("New {}", f.name)).on_submit(Msg::Commit).width(Length::FILL)
        } else {
            let (words, dim) = match (pending_to.first(), s) {
                (Some(to), _) => (format!("{} (pending)", to.unwrap_or("removed")), false),
                (None, Some(s)) if s.values.len() > 1 => (
                    format!(
                        "{} values: {}",
                        s.values.len(),
                        s.values.iter().map(|v| v.0.as_str()).collect::<Vec<_>>().join(" / ")
                    ),
                    false,
                ),
                (None, Some(s)) if s.values.len() == 1 && s.missing > 0 => {
                    (format!("{} (on {} of {n} files)", s.values[0].0, s.values[0].1), false)
                }
                (None, Some(s)) => match s.common() {
                    Some(v) => (v.to_string(), false),
                    None => ("—".into(), true),
                },
                (None, None) => ("—".into(), true),
            };
            // Whole, on more lines if it must be; a MusicBrainz id, one long
            // word, in smaller letters, so it is not cut short.
            let l = label(words.clone()).width(Length::FILL);
            let l = if words.len() > 30 && !words.contains(' ') { l.size(11.0).elide() } else { l.wrap() };
            let l = if dim { l.dim() } else { l };
            let editable = self.read_only.is_none() && !self.writing;
            button(l)
                .look(ButtonLook::Plain)
                .padding(Padding::hv(2.0, 4.0))
                .width(Length::FILL)
                .on_press_if(editable, Msg::Edit(f, None))
                .name(format!("{}: {words}", f.name))
        };
        let stored =
            a.tracks.iter().filter_map(|t| t.tags()?.format).map(|fm| fm.key(f)).fold(Vec::new(), |mut v, k| {
                if !v.contains(&k) {
                    v.push(k);
                }
                v
            });
        let mut parts = vec![label(f.name).width(Length::Fixed(166.0)), value];
        if self.page_width() >= STORED_FULL {
            parts.push(label(stored.join(" · ")).size(11.0).mono().dim().elide().width(Length::Fixed(190.0)));
        }
        panel(row(parts).spacing(12.0).align(Align::Center).width(Length::FILL))
            .padding(Padding::hv(5.0, 12.0))
            .width(Length::FILL)
    }

    fn tracks_card(&self, t: &Theme, a: &Album) -> Element<Msg> {
        let many_discs = a.summary_of(fields::DISC).is_some_and(|s| s.values.len() > 1);
        let heading = vec![
            Self::head("#", Length::Fixed(28.0)),
            Self::head("Title", Length::FILL),
            Self::head("Time", Length::Fixed(44.0)),
            Self::head("Tags", Length::Fixed(90.0)),
            Self::head("Art", Length::Fixed(70.0)),
            Self::head("Lyrics", Length::Fixed(60.0)),
            Self::head("Check", Length::Fixed(130.0)),
        ];
        // A narrow page keeps the title readable: Tags, Art and Lyrics go.
        let full = self.page_width() >= TABLE_FULL;
        let heading = if full { heading } else { thin(heading) };
        let rows = a
            .tracks
            .iter()
            .enumerate()
            .map(|(i, tr)| {
                let here = i == self.track;
                let soft = |l: Element<Msg>| l.dim();
                let name = tr.name();
                let found: Vec<_> = a.checks.iter().filter(|c| c.track.as_deref() == Some(name.as_str())).collect();
                let checks: Vec<&str> = found.iter().map(|c| c.text.as_str()).collect();
                let tone = if tr.read.is_err() {
                    Tone::Missing
                } else {
                    found.iter().map(|c| c.tone).max().unwrap_or(Tone::Clean)
                };
                let check = if tr.read.is_err() {
                    "unreadable".to_string()
                } else if checks.is_empty() {
                    "clean".into()
                } else {
                    checks.join(", ")
                };
                let title = tr.get(fields::TITLE).map_or_else(|| name.clone(), str::to_string);
                let n = tr.get(fields::TRACK).map(|n| n.split('/').next().unwrap_or(n).to_string()).unwrap_or_default();
                // On an album of more than one disc, the disc before the number.
                let number = match tr.get(fields::DISC).map(|d| d.split('/').next().unwrap_or(d)) {
                    Some(d) if many_discs && !n.is_empty() => format!("{d}·{n}"),
                    _ => n,
                };
                let art = tr
                    .tags()
                    .and_then(|g| g.cover())
                    .and_then(|c| c.size)
                    .map_or("none".into(), |(w, h)| format!("{w}×{h}"));
                let lyrics = match tr.lyrics() {
                    Lyrics::None => "none",
                    Lyrics::Plain => "plain",
                    Lyrics::Synced => "synced",
                };
                let mark = row(vec![tone_chip(t, &check, tone)]).width(Length::Fixed(130.0));
                button(
                    row(vec![
                        soft(label(number).width(Length::Fixed(28.0))),
                        label(title.clone()).elide().width(Length::FILL),
                        soft(label(clock(tr.seconds)).size(12.0).mono().width(Length::Fixed(44.0))),
                        soft(
                            label(tr.tags().map(|g| g.tags.clone()).unwrap_or_default())
                                .size(11.0)
                                .elide()
                                .width(Length::Fixed(90.0)),
                        ),
                        soft(label(art).size(11.0).width(Length::Fixed(70.0))),
                        row(vec![if lyrics == "synced" {
                            chip(t, lyrics, Chip::Good)
                        } else {
                            soft(label(lyrics).size(11.0))
                        }])
                        .width(Length::Fixed(60.0)),
                        mark,
                    ]
                    .into_iter()
                    .enumerate()
                    .filter_map(|(k, e)| (full || !(3..=5).contains(&k)).then_some(e))
                    .collect())
                    .spacing(12.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                )
                .look(if here { ButtonLook::Selected } else { ButtonLook::Plain })
                .padding(Padding::hv(7.0, 12.0))
                .width(Length::FILL)
                .on_press(Msg::Track(i))
                .name(format!("Track {}: {title}, {check}", i + 1))
            })
            .collect();
        Self::card(t, heading, rows)
    }

    fn raw_card(&self, t: &Theme, a: &Album) -> Element<Msg> {
        let Some(tr) = a.tracks.get(self.track) else { return space() };
        let heading =
            vec![Self::head("Key", Length::Fixed(220.0)), Self::head(&format!("Value in {}", tr.name()), Length::FILL)];
        let rows: Vec<Element<Msg>> = match &tr.read {
            Err(why) => vec![
                panel(label(format!("Not read: {why}")).wrap().width(Length::FILL)).padding(8.0).width(Length::FILL),
            ],
            Ok(g) => g
                .raw
                .iter()
                .map(|r| {
                    let value = r.value.lines().next().unwrap_or("").to_string();
                    let more = if r.value.lines().count() > 1 { " …" } else { "" };
                    let key = label(r.key.clone()).size(12.0).elide().width(Length::Fixed(220.0));
                    let mut cells = vec![
                        if r.junk { key.dim() } else { key },
                        label(format!("{value}{more}")).elide().width(Length::FILL),
                    ];
                    if r.junk {
                        cells.push(label("junk").size(11.0).dim());
                    }
                    panel(row(cells).spacing(12.0).align(Align::Center).width(Length::FILL))
                        .padding(Padding::hv(4.0, 12.0))
                        .width(Length::FILL)
                        .name(format!("{} = {value}", r.key))
                })
                .collect(),
        };
        let mut rows = rows;
        if let Ok(g) = &tr.read
            && let Some(why) = &g.read_only
        {
            rows.insert(
                0,
                panel(label(format!("Read only: {why}.")).wrap().dim().width(Length::FILL))
                    .padding(8.0)
                    .width(Length::FILL),
            );
        }
        Self::card(t, heading, rows)
    }

    /// The clean-ups this album would take, each with what it changes, not
    /// counting what is already pending.
    fn cleanup_card(&self, t: &Theme, a: &Album) -> Option<Element<Msg>> {
        let writable = self.read_only.is_none() && !self.writing;
        let rows: Vec<Element<Msg>> = Cleanup::ALL
            .iter()
            .filter(|&&k| k != Cleanup::Compilation || a.looks_like_compilation)
            .filter_map(|&k| {
                let n = k.changes(a).iter().filter(|c| !self.pending.contains(c)).count();
                (n > 0).then(|| {
                    panel(
                        row(vec![
                            label(k.words()).elide().width(Length::FILL),
                            label(format!("{n} change{}", if n == 1 { "" } else { "s" })).size(11.0).dim(),
                            button(label("This album").size(12.0))
                                .on_press_if(writable, Msg::Clean(k, false))
                                .name(format!("Clean up this album: {}, {n} changes", k.words())),
                            button(label("Every album").size(12.0))
                                .on_press_if(writable && k != Cleanup::Compilation, Msg::Clean(k, true))
                                .name(format!("Clean up every album: {}", k.words())),
                        ])
                        .spacing(12.0)
                        .align(Align::Center)
                        .width(Length::FILL),
                    )
                    .padding(Padding::hv(4.0, 12.0))
                    .width(Length::FILL)
                })
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        let heading = vec![label("Clean up").weight(600).width(Length::FILL)];
        Some(Self::card(t, heading, rows))
    }

    /// A clean-up into Pending, for this album or every album; the same
    /// changes already pending are not added twice.
    fn clean(&mut self, k: Cleanup, library: bool) {
        let albums: Vec<&Album> =
            if library { self.albums.iter().collect() } else { self.current().into_iter().collect() };
        let mut changes: Vec<Change> = Vec::new();
        let mut touched = 0;
        for a in albums {
            let new: Vec<Change> = k.changes(a).into_iter().filter(|c| !self.pending.contains(c)).collect();
            if !new.is_empty() {
                touched += 1;
                changes.extend(new);
            }
        }
        let n = changes.len();
        if n == 0 {
            self.note =
                Some(format!("No {} {}.", k.plural(), if library { "in this library" } else { "on this album" }));
            return;
        }
        self.pending.retain(|p| !changes.iter().any(|c| c.path == p.path && c.op == p.op && c.key == p.key));
        self.pending.extend(changes);
        self.note = Some(if library {
            self.show = Show::Pending;
            format!(
                "{n} change{} in {touched} album{} added to Pending: the list shows those albums; look at each before Write.",
                if n == 1 { "" } else { "s" },
                if touched == 1 { "" } else { "s" }
            )
        } else {
            format!("Added {n} change{} to Pending", if n == 1 { "" } else { "s" })
        });
    }

    fn pending_card(&self, t: &Theme) -> Option<Element<Msg>> {
        if self.pending.is_empty() {
            return None;
        }
        let groups = pending::groups(&self.pending);
        let files: std::collections::BTreeSet<&Path> = self.pending.iter().map(|c| c.path.as_path()).collect();
        let heading = vec![
            label(format!(
                "Pending: {} change{} to {} file{}",
                self.pending.len(),
                if self.pending.len() == 1 { "" } else { "s" },
                files.len(),
                if files.len() == 1 { "" } else { "s" }
            ))
            .weight(600)
            .width(Length::FILL),
            button(label("Discard all")).on_press(Msg::DiscardAll).name("Discard all pending changes"),
            button(label("Write"))
                .look(ButtonLook::Accent)
                .on_press_if(self.read_only.is_none() && !self.writing, Msg::Write)
                .name("Write the pending changes"),
        ];
        let rows = groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let from = if g.from.is_empty() { String::new() } else { format!("{} → ", g.from.join(" / ")) };
                let to = g.to.clone().unwrap_or_else(|| "(removed)".into());
                let n = g.changes.len();
                panel(
                    row(vec![
                        label(g.mark()).size(12.0).weight(600).color(t.accent).width(Length::Fixed(80.0)),
                        label(g.what.clone()).width(Length::Fixed(150.0)),
                        label(format!("{from}{to}")).elide().width(Length::FILL),
                        label(format!("{n} file{}", if n == 1 { "" } else { "s" })).size(11.0).dim(),
                        button(label("Discard").size(12.0))
                            .look(ButtonLook::Plain)
                            .on_press(Msg::Discard(i))
                            .name(format!("Discard {} {}", g.mark(), g.what)),
                    ])
                    .spacing(12.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                )
                .padding(Padding::hv(4.0, 12.0))
                .width(Length::FILL)
            })
            .collect();
        Some(Self::card(t, heading, rows))
    }

    /// Open folder, the library's path, Fields or Raw frames, and Undo.
    /// The toolkit's strip across the window, as the Avalonia Marginal's
    /// toolbar: the two tabs, the library, what reaches the network, Clean up;
    /// at the end the album page's view and Undo.
    fn toolbar(&self, t: &Theme) -> Element<Msg> {
        use vergence_widgets::toolbar::{flexible, tabs, toolbar};
        let path = self.kept.root.as_ref().map(|p| vergence_widgets::files::tilde(p)).unwrap_or_default();
        let writable = self.read_only.is_none() && !self.writing;
        let open = self.current().is_some();
        let lyrics = self.lyrics.on;
        let plain = |words: &str, name: &str, on: Option<Msg>| {
            let b = button(label(words).size(12.0)).padding(Padding::hv(3.0, 10.0)).name(name.to_string());
            match on {
                Some(m) => b.on_press(m),
                None => b.on_press_if(false, Msg::Open),
            }
        };
        let mut items = vec![
            plain("Open folder…", "Open folder", Some(Msg::Open)),
            label(path).size(11.0).dim().elide().max_width(240.0),
            plain("Look up on MusicBrainz", "Look up on MusicBrainz", (writable && open).then_some(Msg::Lookup)),
            plain("Find art…", "Find art", (writable && open).then_some(Msg::FindArt(art::Slot::Front))),
            plain("Clean up ▾", "Clean up", (writable && !self.albums.is_empty()).then_some(Msg::CleanMenu)),
            flexible(),
        ];
        if !lyrics {
            items.push(tabs(
                vec![("Fields", Msg::Raw(false)), ("Raw frames", Msg::Raw(true))],
                usize::from(self.raw),
                t,
            ));
        }
        items.push(plain(
            "Undo",
            "Undo the last write",
            (writable && self.undoable && self.pending.is_empty()).then_some(Msg::Undo),
        ));
        toolbar(items, t)
    }

    /// The Clean up menu (the Avalonia Marginal's): each clean-up for this
    /// album or for every album, then Mark as a compilation.
    fn clean_menu(&self) -> Vec<vergence_ui::MenuLine> {
        use vergence_ui::MenuLine;
        let open = self.current().is_some();
        let mut lines: Vec<MenuLine> = Cleanup::LIBRARY
            .iter()
            .enumerate()
            .map(|(i, k)| MenuLine::Sub {
                label: k.words().into(),
                lines: vec![
                    MenuLine::item(cmd::CLEAN_ALBUM + i as u32, "This album", "").enabled(open),
                    MenuLine::item(cmd::CLEAN + i as u32, "Whole library (every change shown first)", ""),
                ],
            })
            .collect();
        lines.push(MenuLine::Separator);
        let marked = self.current().is_some_and(|a| a.compilation);
        lines.push(
            MenuLine::item(cmd::CLEAN_ALBUM + Cleanup::LIBRARY.len() as u32, "Mark as compilation", "")
                .enabled(open && !marked),
        );
        lines
    }

    fn album_page(&self, t: &Theme) -> Element<Msg> {
        let Some(a) = self.current() else {
            let words = match (&self.kept.root, self.reading) {
                (None, _) => "No library open.",
                (_, Some(_)) => "Reading the library…",
                _ => "Choose an album.",
            };
            return panel(label(words).dim())
                .padding(Padding { top: 18.0, bottom: 0.0, left: 22.0, right: 22.0 })
                .width(Length::FILL);
        };
        let mut chips: Vec<Element<Msg>> = Vec::new();
        let mut kinds: Vec<(String, usize)> = Vec::new();
        for tr in &a.tracks {
            let k = tr
                .tags()
                .map(|g| format!("{} {}", tr.tags().and_then(|g| g.format).map_or("", |f| f.name()), g.tags))
                .unwrap_or_else(|| "unreadable".into());
            match kinds.iter_mut().find(|x| x.0 == k) {
                Some(x) => x.1 += 1,
                None => kinds.push((k, 1)),
            }
        }
        for (k, n) in kinds {
            chips.push(chip(t, format!("{k} ×{n}"), Chip::Kind));
        }
        let status = match a.status() {
            Tone::Clean => "clean".to_string(),
            _ => a.summary(),
        };
        chips.push(tone_chip(t, &status, a.status()));
        let sub =
            [a.artist().to_string(), a.year().to_string(), format!("{} tracks", a.tracks.len()), clock(a.seconds())]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
        let mut all = vec![
            label(a.title()).size(20.0).weight(700),
            label(sub).dim(),
            label(a.folder.to_string_lossy().into_owned()).size(11.0).dim().elide(),
            row(chips).spacing(6.0),
        ];
        let album_notes: Vec<String> =
            a.checks.iter().filter(|c| c.track.is_none() && c.tone != Tone::Clean).map(|c| c.text.clone()).collect();
        if !album_notes.is_empty() {
            all.push(label(format!("Album: {}", album_notes.join(", "))).size(12.0).wrap());
        }
        if let Some(p) = self.pending_card(t) {
            all.push(p);
        }
        if let Some(c) = self.cleanup_card(t, a) {
            all.push(c);
        }
        if self.raw {
            all.push(self.raw_card(t, a));
        } else {
            let mut heading = vec![
                Self::head("Album field", Length::Fixed(170.0)),
                Self::head(&format!("Value across {} files", a.tracks.len()), Length::FILL),
            ];
            if self.page_width() >= STORED_FULL {
                heading.push(Self::head("Stored as", Length::Fixed(190.0)));
            }
            let rows = fields::ALBUM_TABLE.iter().map(|&f| self.field_row(a, f)).collect();
            all.push(Self::card(t, heading, rows));
        }
        all.push(self.tracks_card(t, a));
        scroll(
            panel(column(all).spacing(12.0).width(Length::FILL))
                .padding(Padding { top: 18.0, bottom: 22.0, left: 22.0, right: 22.0 })
                .width(Length::FILL),
        )
        .name("Album")
    }

    /// The pictures beside the tracks (or inside them, when none are), and
    /// the chosen file: what it is, and its own fields to edit.
    fn art_column(&self, t: &Theme) -> Element<Msg> {
        let mut col: Vec<Element<Msg>> = vec![Self::head("Art", Length::FILL)];
        let width = self.shown_widths().1 - 36.0;
        let shown = |art: &Art, words: String, ok: Option<bool>, col: &mut Vec<Element<Msg>>| {
            match self.art.get(art).cloned().flatten() {
                Some(img) => {
                    let h = width * img.height as f32 / img.width.max(1) as f32;
                    col.push(picture(img).width(Length::Fixed(width)).height(Length::Fixed(h)).name(words.clone()));
                }
                None => col.push(
                    panel(label(if self.art.contains_key(art) { "…" } else { "" }).dim())
                        .color(t.card)
                        .width(Length::Fixed(width))
                        .height(Length::Fixed(width * 0.6)),
                ),
            }
            // The file's name, then what it is under it.
            let (name, facts) = words.split_once(" · ").unwrap_or((&words, ""));
            let mut caption = vec![
                column(vec![
                    label(name).size(12.0).weight(500).elide().width(Length::FILL),
                    label(facts).size(11.0).dim().elide().width(Length::FILL),
                ])
                .spacing(1.0)
                .width(Length::FILL),
            ];
            if let Some(ok) = ok {
                caption.push(if ok { chip(t, "good", Chip::Good) } else { chip(t, "fixable", Chip::Warn) });
            }
            col.push(row(caption).spacing(8.0).align(Align::Center).width(Length::FILL));
        };
        if let Some(a) = self.current() {
            // The front: cover.jpg (or folder.jpg), else the cover inside the
            // files; then back.jpg.
            match &a.cover {
                Some(img) => {
                    let size = img.size.map_or("unknown size".to_string(), |(w, h)| format!("{w}×{h}"));
                    let ok = img.size.map(|(w, _)| w >= vergence_marginal::album::SMALL_ART && img.square());
                    shown(
                        &Art::File(a.folder.join(&img.name)),
                        format!("{} · {size} · {}", img.name, bytes(img.bytes)),
                        ok,
                        &mut col,
                    );
                }
                None => match a.tracks.iter().find(|t| t.tags().and_then(|g| g.cover()).is_some()) {
                    Some(tr) => {
                        let c = tr.tags().and_then(|g| g.cover()).cloned();
                        let size =
                            c.as_ref().and_then(|c| c.size).map_or("unknown size".into(), |(w, h)| format!("{w}×{h}"));
                        let ok = c.and_then(|c| c.size).map(|(w, h)| {
                            w >= vergence_marginal::album::SMALL_ART && vergence_marginal::album::nearly_square(w, h)
                        });
                        shown(
                            &Art::Embedded(tr.path.clone()),
                            format!("In the files · {size} · no cover.jpg"),
                            ok,
                            &mut col,
                        );
                    }
                    None => col.push(label("No cover beside the tracks or in them.").dim().wrap().width(Length::FILL)),
                },
            }
            if let Some(img) = &a.back {
                let size = img.size.map_or("unknown size".to_string(), |(w, h)| format!("{w}×{h}"));
                shown(
                    &Art::File(a.folder.join(&img.name)),
                    format!("{} · {size} · {}", img.name, bytes(img.bytes)),
                    Some(true),
                    &mut col,
                );
            }
            if let Some(tr) = a.tracks.get(self.track) {
                col.push(rule());
                col.push(Self::head("Selected file", Length::Shrink));
                col.push(label(tr.name()).size(12.0).wrap().width(Length::FILL));
                let mut facts = Vec::new();
                if let Some(g) = tr.tags() {
                    let f = g.format.map_or("", |f| f.name());
                    facts.push(("format", if tr.kbps > 0 { format!("{f} · {} kbps", tr.kbps) } else { f.to_string() }));
                    facts.push(("length", clock(tr.seconds)));
                    facts.push(("tags", g.tags.clone()));
                    facts.push(("frames", g.raw.len().to_string()));
                    facts.push(("pictures", g.pictures.len().to_string()));
                }
                facts.push((
                    "lyrics",
                    match tr.lyrics() {
                        Lyrics::None => "none",
                        Lyrics::Plain => "plain",
                        Lyrics::Synced => "synced",
                    }
                    .into(),
                ));
                for (k, v) in facts {
                    col.push(
                        row(vec![
                            label(k).size(11.0).dim().width(Length::Fixed(64.0)),
                            label(v).size(11.0).elide().width(Length::FILL),
                        ])
                        .spacing(8.0)
                        .width(Length::FILL),
                    );
                }
                if tr.read.is_ok() {
                    for f in [fields::TITLE, fields::ARTIST, fields::TRACK] {
                        col.push(self.track_field(tr, f));
                    }
                }
            }
        }
        // The margins are inside the scroll, so its bar runs clear of the art.
        let page = panel(column(col).spacing(8.0).width(Length::Fixed(width)))
            .padding(Padding { top: 16.0, bottom: 16.0, left: 18.0, right: 0.0 })
            .radius(0.0)
            .width(Length::FILL);
        panel(scroll(page).width(Length::FILL).height(Length::FILL).name("Art"))
            .width(Length::Fixed(self.shown_widths().1))
            .height(Length::FILL)
    }

    fn track_field(&self, tr: &vergence_marginal::album::TrackFile, f: Field) -> Element<Msg> {
        let editing = self.editing.as_ref().filter(|e| e.field == f && e.track.as_ref() == Some(&tr.path));
        let value: Element<Msg> = match editing {
            Some(e) => field(e.text.clone(), Msg::Typed)
                .name(format!("New {}", f.name))
                .on_submit(Msg::Commit)
                .width(Length::FILL),
            None => {
                let (words, pending) = match pending::pending_value(&self.pending, &tr.path, f) {
                    Some(to) => (to.unwrap_or("removed").to_string(), true),
                    None => (tr.get(f).unwrap_or("—").to_string(), false),
                };
                let editable =
                    self.read_only.is_none() && !self.writing && tr.tags().is_some_and(|g| g.read_only.is_none());
                button(
                    label(if pending { format!("{words} (pending)") } else { words.clone() })
                        .size(12.0)
                        .elide()
                        .width(Length::FILL),
                )
                .look(ButtonLook::Plain)
                .padding(Padding::hv(2.0, 4.0))
                .width(Length::FILL)
                .on_press_if(editable, Msg::Edit(f, Some(tr.path.clone())))
                .name(format!("File's {}: {words}", f.name))
            }
        };
        row(vec![label(f.name).size(11.0).dim().width(Length::Fixed(64.0)), value])
            .spacing(8.0)
            .align(Align::Center)
            .width(Length::FILL)
    }

    fn status_bar(&self, t: &Theme) -> Element<Msg> {
        let (b, n) = self.backups;
        let dotted = |words: String| {
            row(vec![label("●").size(9.0).color(t.green), label(words).size(11.0).dim()])
                .spacing(6.0)
                .align(Align::Center)
        };
        let mut items = vec![
            dotted(format!("backups: {} from {n} write{}", bytes(b), if n == 1 { "" } else { "s" })),
            dotted("audio data: never touched".into()),
        ];
        if let Some(why) = &self.read_only {
            items.push(label(why.clone()).size(11.0).color(t.accent).elide().width(Length::FILL));
        } else if let Some(note) = &self.note {
            items.push(label(note.clone()).size(11.0).elide().width(Length::FILL).name(format!("Outcome: {note}")));
        } else {
            items.push(space().width(Length::FILL));
        }
        items.push(label("FLAC · ID3v2 · MP4").size(11.0).dim());
        panel(row(items).spacing(18.0).align(Align::Center).width(Length::FILL))
            .padding(Padding::hv(5.0, 12.0))
            .width(Length::FILL)
    }
}

/// "3:07", "54:08", "1:02:03".
fn clock(seconds: f64) -> String {
    let s = seconds.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn bytes(n: u64) -> String {
    match n {
        n if n < 1024 => format!("{n} B"),
        n if n < 1 << 20 => format!("{:.1} KB", n as f64 / 1024.0),
        n => format!("{:.1} MB", n as f64 / 1048576.0),
    }
}

impl Program for Marginal {
    type Message = Msg;

    fn title(&self) -> String {
        match self.current() {
            Some(a) => format!("{} — Marginal", a.title()),
            None => "Marginal".into(),
        }
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    fn theme(&self) -> Theme {
        Theme::from_desktop(&self.desktop, false, SECTION)
    }

    fn bar_style(&self) -> Option<BarStyle> {
        Some(vergence_ui::bar_style_setting(&self.desktop, SECTION, BarStyle::Light))
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        column(vec![
            self.toolbar(t),
            row(if self.lyrics.on {
                vec![self.library_list(t), side_divider(), self.lyrics_page(t)]
            } else {
                vec![
                    self.library_list(t),
                    side_divider(),
                    self.album_page(t),
                    divider(Axis::Side, "Art column width", |e| Msg::Divide(Pane::Art, e)),
                    self.art_column(t),
                ]
            })
            .width(Length::FILL)
            .height(Length::FILL),
            rule().color(t.line),
            self.status_bar(t),
        ])
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Open => self.choose_folder(window),
            Msg::Divide(p, e) => self.divide(p, e),
            Msg::Filter(s) => self.filter = s,
            Msg::Show(s) => self.show = s,
            Msg::Pick(folder) => {
                if self.album.as_ref() != Some(&folder) {
                    self.album = Some(folder);
                    self.track = 0;
                    self.editing = None;
                    self.keep();
                    self.want_art();
                    if self.lyrics.on {
                        self.lyrics_follow();
                    }
                }
            }
            Msg::Track(i) => {
                self.track = i;
                self.editing = None;
            }
            Msg::Raw(on) => {
                self.raw = on;
                self.keep();
            }
            Msg::Edit(f, track) => {
                self.commit();
                let text = match (&track, self.current()) {
                    (Some(p), Some(a)) => a.tracks.iter().find(|t| &t.path == p).and_then(|t| {
                        pending::pending_value(&self.pending, p, f)
                            .map(|v| v.map(str::to_string))
                            .unwrap_or_else(|| t.get(f).map(str::to_string))
                    }),
                    (None, Some(a)) => a
                        .tracks
                        .iter()
                        .find_map(|t| pending::pending_value(&self.pending, &t.path, f))
                        .map(|v| v.map(str::to_string))
                        .unwrap_or_else(|| a.field(f).map(str::to_string)),
                    _ => None,
                }
                .unwrap_or_default();
                self.focus_wanted = Some(Some(format!("New {}", f.name)));
                self.editing = Some(Editing { field: f, track, text });
            }
            Msg::Typed(s) => {
                if let Some(e) = &mut self.editing {
                    e.text = s;
                }
            }
            Msg::Commit => self.commit(),
            Msg::Discard(i) => {
                if let Some(g) = pending::groups(&self.pending).get(i) {
                    pending::discard(&mut self.pending, g);
                }
            }
            Msg::DiscardAll => self.pending.clear(),
            Msg::Write => {
                self.commit();
                self.write();
            }
            Msg::Undo => self.undo(),
            Msg::FindArt(slot) => self.open_art(slot, window),
            Msg::Lookup => self.open_lookup(window),
            Msg::Clean(k, library) => self.clean(k, library),
            Msg::CleanMenu => {
                let lines = self.clean_menu();
                window.menu(self.press_at.0, self.press_at.1, lines);
            }
            Msg::Tab(on) => {
                self.commit();
                self.lyrics.on = on;
                if on {
                    self.lyrics_follow();
                }
            }
            Msg::Lyr(l) => {
                self.lyrics_update(l, window);
                // The Lyrics tab's choices kept as they change.
                if (self.lyrics.to, self.lyrics.volume) != (self.kept.lyrics_to, self.kept.volume) {
                    self.kept.lyrics_to = self.lyrics.to;
                    self.kept.volume = self.lyrics.volume;
                    self.kept.save();
                }
            }
        }
        self.tidy_pending();
        window.redraw();
    }

    /// Keys before the widgets, for what must come first: tap to time's
    /// Space and Backspace, and Escape. The commands' keys (Ctrl+S, Ctrl+O,
    /// Ctrl+Z and the rest) come as commands, from the table in `commands`,
    /// after the widgets: in a field being typed in, Ctrl+Z is the field's.
    fn key_first(&mut self, input: &Input, _window: &mut Window) -> Option<bool> {
        use vergence_ui::sym;
        let Input::Key { sym: key, pressed: true, composing: false, modifiers: m, .. } = *input else { return None };
        let plain = !m.ctrl && !m.alt && !m.logo && !m.shift;
        match key {
            // Tap to time takes Space and Backspace before the editor does.
            0x20 if plain && self.lyrics.on => self.lyrics_stamp().then_some(true),
            sym::BACKSPACE if plain && self.lyrics.on => self.lyrics_back_line().then_some(true),
            sym::ESCAPE if !m.ctrl && !m.alt => self.escape().then_some(true),
            _ => None,
        }
    }

    fn waker(&mut self, waker: Waker) {
        let work = Work::start(waker.clone());
        work.backups();
        self.work = Some(work);
        self.waker = Some(waker);
        if (self.asked || self.reopen_last())
            && let Some(root) = self.kept.root.clone()
        {
            let album = self.album.clone();
            self.open_library(root);
            self.album = album;
        }
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        if let Some(said) = self.asking.as_ref().and_then(|a| a.take()) {
            self.asking = None;
            if said == Said::Go {
                self.pending.clear();
                window.close();
                return true;
            }
        }
        if let Some(said) = self.skipping.as_ref().and_then(|(_, a)| a.take())
            && let Some((refused, _)) = self.skipping.take()
            && said == Said::Other(0)
            && let Some(w) = &self.work
        {
            self.writing = true;
            w.skip(refused);
        }
        let desktop = self.reread_desktop();
        let chosen = self.take_chosen();
        let picked = self.take_picked();
        let lyrics = self.lyrics_mail();
        let changed = self.take_mail() || chosen || desktop || picked || lyrics;
        self.ask_to_skip(window);
        if changed {
            self.tidy_pending();
        }
        changed
    }

    fn desktop_changed(&mut self, window: &mut Window) {
        if self.reread_desktop() {
            window.redraw();
        }
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        let open = self.kept.root.is_some();
        let writable = self.read_only.is_none() && !self.writing;
        Some((
            false,
            vec![
                C::own(cmd::OPEN, "File", "Open folder…", "Ctrl+O").featured(),
                C::own(cmd::REREAD, "File", "Read the library again", "Ctrl+R, F5").enabled(open),
                C::own(cmd::WRITE, "File", "Write", "Ctrl+S").enabled(writable && !self.pending.is_empty()).featured(),
                C::role(cmd::CLOSE, Role::CloseWindow),
                // The last pending change, then the rest of them, then the
                // last write.
                C::role(cmd::UNDO, Role::Undo).enabled(!self.pending.is_empty() || writable && self.undoable),
                C::own(cmd::DISCARD, "Edit", "Discard pending changes", "").enabled(!self.pending.is_empty()),
                C::role(cmd::FIND, Role::Find).labeled("Filter albums").enabled(open),
                C::own(cmd::FIND_ART, "Edit", "Find art…", "Ctrl+Shift+A")
                    .enabled(writable && self.current().is_some()),
                C::own(cmd::LOOKUP, "Edit", "Look up on MusicBrainz…", "Ctrl+L")
                    .enabled(writable && self.current().is_some()),
                C::own(cmd::CLEAN, "Clean up", "Junk tags in every album", "").enabled(writable && open),
                C::own(cmd::CLEAN + 1, "Clean up", "Dates in different forms in every album", "")
                    .enabled(writable && open),
                C::own(cmd::CLEAN + 2, "Clean up", "Genres that are numbers in every album", "")
                    .enabled(writable && open),
                C::own(cmd::CLEAN + 3, "Clean up", "Purchase info in every album", "").enabled(writable && open),
                C::own(cmd::FIELDS, "View", "Fields", "").checked(!self.raw),
                C::own(cmd::RAW, "View", "Raw frames", "").checked(self.raw),
                C::own(cmd::KEYS, "View", "Keys…", "F1"),
                C::role(cmd::SETTINGS, Role::Settings),
                C::role(cmd::ABOUT, Role::About),
            ],
        ))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        match id {
            cmd::OPEN => self.choose_folder(window),
            cmd::REREAD => {
                if let Some(r) = self.kept.root.clone() {
                    self.open_library(r);
                }
            }
            cmd::WRITE => {
                self.commit();
                self.write();
            }
            cmd::UNDO => {
                // The last change made, not a line that only goes along with others.
                if let Some(i) = self.pending.iter().rposition(|c| c.from.as_deref() != Some(pending::ID3V1_ALONG)) {
                    self.pending.remove(i);
                } else if !self.pending.is_empty() {
                    self.pending.clear();
                } else {
                    self.undo();
                }
            }
            cmd::DISCARD => self.pending.clear(),
            cmd::FIND => self.focus_wanted = Some(Some("Filter albums".into())),
            cmd::FIELDS | cmd::RAW => {
                self.raw = id == cmd::RAW;
                self.keep();
            }
            cmd::SETTINGS => self.open_settings(false, window),
            cmd::KEYS => self.open_settings(true, window),
            cmd::FIND_ART => self.open_art(art::Slot::Front, window),
            cmd::LOOKUP => self.open_lookup(window),
            id if (cmd::CLEAN..cmd::CLEAN + Cleanup::LIBRARY.len() as u32).contains(&id) => {
                self.clean(Cleanup::LIBRARY[(id - cmd::CLEAN) as usize], true);
            }
            id if (cmd::CLEAN_ALBUM..=cmd::CLEAN_ALBUM + Cleanup::LIBRARY.len() as u32).contains(&id) => {
                let k = Cleanup::LIBRARY.get((id - cmd::CLEAN_ALBUM) as usize).copied().unwrap_or(Cleanup::Compilation);
                self.clean(k, false);
            }
            cmd::ABOUT => self.open_about(window),
            cmd::CLOSE => window.close(),
            _ => {}
        }
        self.tidy_pending();
        window.redraw();
    }

    fn token(&self) -> String {
        if self.kept.token.is_empty() { "new".into() } else { self.kept.token.clone() }
    }

    fn token_given(&mut self, token: &str) {
        self.kept.token = token.to_string();
        self.keep();
    }

    fn session_ending(&mut self) {
        self.ending = Some(std::time::Instant::now());
        self.keep();
    }

    /// Pending edits are not written by a close: nothing is written until
    /// Write. A close with some pending says so first.
    fn close_asked(&mut self, window: &mut Window) -> bool {
        if self.pending.is_empty() || vergence_widgets::session::ending(self.ending) {
            return true;
        }
        // Work not written: the toolkit's question, and the window stays
        // until it is answered (woken takes the answer).
        if self.asking.is_none() && self.skipping.is_none() {
            let answer = Rc::new(Cell::new(None));
            let (said, waker) = (answer.clone(), self.waker.clone());
            let q = ask::discard(APP_ID, self.pending.len(), "pending change").answer(move |a| {
                said.set(Some(a));
                if let Some(w) = &waker {
                    w.wake();
                }
            });
            self.asking = Some(answer);
            window.open_window(vergence_widgets::window(q));
        }
        false
    }

    fn resized(&mut self, width: f32, _height: f32) {
        self.width = width;
    }

    /// The program's name and its two pages in the bar the server draws; the
    /// window's title stays for the dock and the switcher.
    fn bar_row(&self) -> Option<vergence_widgets::BarRow> {
        let front = if self.lyrics.on { TAB_LYRICS } else { TAB_TAGS };
        Some(
            vergence_widgets::BarRow::named("Marginal")
                .views(&[(TAB_TAGS, "Tags & art"), (TAB_LYRICS, "Lyrics")], front),
        )
    }

    fn tab(&mut self, event: vergence_ui::TabEvent, window: &mut Window) {
        // Chosen alone: the pages are not documents to close, move or tear off.
        if let vergence_ui::TabEvent::Chosen(id) = event {
            self.update(Msg::Tab(id == TAB_LYRICS), window);
        }
    }

    fn closed(&mut self) {
        // Closed for the session's end: kept, the album comes back.
        if vergence_widgets::session::ending(self.ending) {
            return;
        }
        // Closed by the person: the library is kept, the album is not.
        self.kept.album = None;
        self.kept.open = false;
        self.kept.save();
    }

    fn focus_to(&mut self) -> Option<Option<String>> {
        self.focus_wanted.take()
    }

    fn focus_moved(&mut self, name: Option<String>) {
        // Typing ends when the field is left: what was typed goes to Pending.
        if self.editing.is_some() && !name.as_deref().is_some_and(|n| n.starts_with("New ")) {
            self.commit();
        }
        self.focus = name;
    }

    fn under_bar(&self) -> bool {
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { min: (1080.0, 580.0), ..Default::default() }
    }

    /// Where the last press was: the Clean up menu opens there.
    fn saw(&mut self, input: &Input) {
        if let Input::Button { pressed: true, x, y, .. } = input {
            self.press_at = (*x, *y);
        }
    }
}

const KEYS_PAGE: &str = "Keys";

/// What the settings window is asked while it is open: to turn to Keys.
#[derive(Default)]
struct PrefsAsk {
    keys: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

struct MarginalRows(Rc<PrefsAsk>);

impl Rows for MarginalRows {
    fn pages(&self, text: &str) -> Vec<Page> {
        let part = |title: &str, id| Part { title: title.into(), rows: vec![Row::wide(id)] };
        vec![
            Page::new("General", self.parts(text)),
            Page::new(
                KEYS_PAGE,
                vec![part("The main window", 10), part("Timing lyrics", 11), part("Windows and questions", 12)],
            ),
        ]
    }

    fn view(&self, id: u32, _: &Theme) -> Element<PrefsMsg> {
        let mut lines = keys(match id {
            10 => &[
                ("Ctrl+O", "Open a folder of albums."),
                ("Ctrl+R   or   F5", "Read the library again."),
                ("Ctrl+F", "Go to the library's filter."),
                ("Ctrl+L", "Look up the album on MusicBrainz."),
                ("Ctrl+Shift+A", "Find cover art for the album."),
                ("Ctrl+S", "Write the pending changes."),
                (
                    "Ctrl+Z",
                    "Undo the last pending change, or with none the last write. In a field, undo the typing instead.",
                ),
                ("Ctrl+,", "Settings."),
                ("F1", "This page."),
            ][..],
            11 => &[
                ("Space", "With Tap to time on: stamp the line, as the track plays."),
                ("Backspace", "With Tap to time on: back a line, its stamp taken off."),
            ],
            _ => &[("Esc", "Close Find art, Look up or Settings; in a question, the answer that changes nothing.")],
        });
        if id == 10 {
            lines.push(
                label("Tab and Shift+Tab move from control to control, and Space or Enter presses the one in focus.")
                    .dim()
                    .wrap()
                    .width(Length::FILL),
            );
        }
        column(lines).spacing(10.0).width(Length::FILL)
    }

    fn page_asked(&self) -> Option<String> {
        self.0.keys.take().then(|| KEYS_PAGE.into())
    }

    fn waker(&self, waker: Waker) {
        *self.0.waker.borrow_mut() = Some(waker);
    }

    fn parts(&self, text: &str) -> Vec<Part> {
        let opacity = vergence_ui::opacity_setting(text, "[appearance]");
        let locked = vergence_ui::desktop_pick(text).map(|light| {
            format!("{} for every app: Settings > Appearance > Style", if light { "Light" } else { "Dark" })
        });
        let styles = vec![Choice::text("Dark", "dark"), Choice::text("Light", "light")];
        vec![
            Part {
                title: "Marginal".into(),
                rows: vec![Row::new(
                    "reopen",
                    "Open the last library",
                    "When Marginal starts, read the folder it had open last time.",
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
                        "Where the desktop puts Marginal's window, for each set of screens.",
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
        println!("vergence-marginal {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // `vergence-marginal FOLDER`: that library, read as the window opens.
    let root = args.iter().find(|a| !a.starts_with('-')).map(PathBuf::from).filter(|p| p.is_dir());
    if let Err(e) = vergence_widgets::run(Marginal::new(root), (1360, 860)) {
        eprintln!("vergence-marginal: {e}");
        std::process::exit(1);
    }
}

/// A table's columns less Tags, Art and Lyrics (the 4th to 6th).
fn thin<E>(cols: Vec<E>) -> Vec<E> {
    cols.into_iter().enumerate().filter_map(|(k, e)| (!(3..=5).contains(&k)).then_some(e)).collect()
}

/// A kept width read back: within its limits, else the column's own.
fn width(value: &str, own: f32, (min, max): (f32, f32)) -> f32 {
    value.parse::<f32>().ok().filter(|w| w.is_finite()).map_or(own, |w| w.clamp(min, max))
}

/// The line between the library list and the page.
fn side_divider() -> Element<Msg> {
    divider(Axis::Side, "Library width", |e| Msg::Divide(Pane::Side, e))
}

/// A divider's place across, its grip included.
const DIVIDER: f32 = 9.0;

impl Marginal {
    /// What the library list and the art column may share: the window less
    /// the page's least width and the two lines.
    fn room(&self) -> f32 {
        (self.width - PAGE_MIN - 2.0 * DIVIDER).max(SIDE_LIMITS.0 + ART_LIMITS.0)
    }

    /// The library list's and the art column's widths as drawn: as kept, or
    /// less while the window is too narrow for them (the art column first).
    /// What is kept is not changed by a narrow window.
    fn shown_widths(&self) -> (f32, f32) {
        let room = self.room();
        let art = self.kept.art_w.min(room - self.kept.side_w).max(ART_LIMITS.0);
        // On the Lyrics tab two more columns and the editor share the window.
        let most = if self.lyrics.on {
            self.width - 3.0 * DIVIDER - EDITOR_MIN - TRACKS_LIMITS.0 - LYRICS_SIDE_LIMITS.0
        } else {
            room - art
        };
        let side = self.kept.side_w.min(most).max(SIDE_LIMITS.0);
        (side, art)
    }

    /// The Lyrics tab's tracks column as drawn, so its editor keeps room.
    fn shown_tracks(&self) -> f32 {
        let room = self.lyrics_room() - self.shown_side();
        self.kept.tracks_w.min(room).max(TRACKS_LIMITS.0)
    }

    /// Its side column as drawn: in a narrow window it gives way first.
    fn shown_side(&self) -> f32 {
        self.kept.lyrics_side_w.min(self.lyrics_room() - TRACKS_LIMITS.0).max(LYRICS_SIDE_LIMITS.0)
    }

    /// The Lyrics tab's editor as drawn.
    fn editor_width(&self) -> f32 {
        self.width - self.shown_widths().0 - self.shown_tracks() - self.shown_side() - 3.0 * DIVIDER
    }

    /// What the Lyrics tab's tracks and side column may share.
    fn lyrics_room(&self) -> f32 {
        self.width - self.shown_widths().0 - 3.0 * DIVIDER - EDITOR_MIN
    }

    /// The album page's width as drawn.
    fn page_width(&self) -> f32 {
        let (side, art) = self.shown_widths();
        self.width - side - art - 2.0 * DIVIDER
    }

    /// A divider pulled: its column follows, and the width is kept when the
    /// pulling ends (double-clicked, back to the column's own).
    fn divide(&mut self, pane: Pane, e: Divide) {
        let (side, art) = self.shown_widths();
        let room = self.room();
        // Pulled no further than leaves the page (or the lyrics editor) its room.
        let (size, own, (min, max)) = match pane {
            Pane::Side => (side, SIDEBAR, (SIDE_LIMITS.0, SIDE_LIMITS.1.min(room - art))),
            Pane::Art => (art, ART_COLUMN, (ART_LIMITS.0, ART_LIMITS.1.min(room - side))),
            Pane::Tracks => (
                self.shown_tracks(),
                lyrics::TRACKS,
                (TRACKS_LIMITS.0, TRACKS_LIMITS.1.min(self.lyrics_room() - self.shown_side())),
            ),
            Pane::LyricsSide => (
                self.shown_side(),
                lyrics::SIDE,
                (LYRICS_SIDE_LIMITS.0, LYRICS_SIDE_LIMITS.1.min(self.lyrics_room() - self.shown_tracks())),
            ),
        };
        // These columns are after their line: pulled to the left, they grow.
        let e = match (pane, e) {
            (Pane::Art | Pane::LyricsSide, Divide::Press(at)) => Divide::Press(-at),
            (Pane::Art | Pane::LyricsSide, Divide::Move(at)) => Divide::Move(-at),
            (_, e) => e,
        };
        let w = match self.pulls[pane as usize].apply(e, size, min, max) {
            Pulled::Nothing => return,
            Pulled::To(w) => w,
            Pulled::Done(w) => w,
            Pulled::Reset => own,
        };
        match pane {
            Pane::Side => self.kept.side_w = w,
            Pane::Art => self.kept.art_w = w,
            Pane::Tracks => self.kept.tracks_w = w,
            Pane::LyricsSide => self.kept.lyrics_side_w = w,
        }
        if !self.pulls[pane as usize].pulling() {
            self.kept.save();
        }
    }
}

/// A finding's words as the toolkit's chip, colored by how much it asks:
/// missing or unreadable red, fixable orange, a note dim, clean green. Long
/// words are cut; the row's name keeps them whole.
fn tone_chip(t: &Theme, words: &str, tone: Tone) -> Element<Msg> {
    const MOST: usize = 22;
    let words = if words.chars().count() > MOST {
        format!("{}…", words.chars().take(MOST - 1).collect::<String>().trim_end())
    } else {
        words.to_string()
    };
    let kind = match tone {
        Tone::Clean => Chip::Good,
        Tone::Note => Chip::Note,
        Tone::Fixable => Chip::Warn,
        Tone::Missing => Chip::Bad,
    };
    chip(t, words, kind)
}
