//! Deadwax's settings: Library, Filing, Drive, Keys, and On this desktop.
//!
//! The window is the toolkit's. Each part is one of its cards. The choices
//! are kept in the `[deadwax]` table, one key per row, and a key that is
//! absent means the Avalonia app's default on a fresh install. Measuring the
//! offset from this window is not a row: that work is not built, so no
//! switch here does nothing.
//!
//! No page opens a drive. The drive's name is read from sysfs, and with no
//! drive the page says so. The picture build does not ask the machine.
//! New rips only: nothing here renames an album already in the library.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use vergence_deadwax::drive::offset_key;
use vergence_deadwax::filing::{Filing, FolderStyle, TrackStyle};
use vergence_deadwax::names;
use vergence_ui::Waker;
use vergence_widgets::prefs::{
    Choice, Control, Page, Part, PrefsMsg, Row, Rows, Value, app_msg, desktop_path, keys, set_key,
};
use vergence_widgets::{Element, Length, Padding, Theme, Window, button, column, label, panel, radio, row, space};

use super::{APP_ID, SECTION};

const VIEW_LIBRARY: u32 = 1;
const VIEW_EXAMPLE: u32 = 2;
const VIEW_DRIVE: u32 = 3;
const VIEW_OFFSET: u32 = 4;
const VIEW_READING: u32 = 5;
const VIEW_KEYS_MAIN: u32 = 6;
const VIEW_KEYS_DIALOGS: u32 = 7;
/// The desktop's "Forget…" for window places. A button id, not a drawn row.
const FORGET: u32 = 1;

const LIBRARY_HELP: &str = "Each disc becomes a folder, laid out as chosen on the Filing page, with the FLAC \
files, the cover and the rip log inside. If an artist is already in the library, their name is spelled the \
way it is there.";

const POST_RIP: &str = "A disc from a set, when you chose to file it as the album it originally was, is \
retagged with that album's own title, year and front cover, and its folder renamed. Then, if chosen on the Filing page, the back cover is \
fetched from the Cover Art Archive as back.jpg: this pressing's when it has one, otherwise another edition's \
of the same album. Runs only after a rip \
where every track was proven: by AccurateRip, or by two reads that agree.";

const NEW_RIPS: &str = "For new rips only: albums already in the library are never renamed.";

const EMBED: &str = "The front cover is always saved as cover.jpg in the album's folder, where most players look \
for it. Phones, car stereos and some players show only a cover stored inside the file. Adds the size of \
cover.jpg to every track, usually 50 to 300 KB.";

const BACK: &str = "The back of the CD case, usually the track list as printed. AlbumWall turns the sleeve over \
to show it when you open an album; other players may not use it.";

const LYRICS: &str = "From LRCLIB, a free lyrics library, once the album is filed, while you get on with the \
next disc. Only lyrics that match a track's artist, title and length are used: synced lyrics as a .lrc file \
beside the track (AlbumWall shows them line by line) and their words in the track's tags. Nothing already \
there is replaced. When LRCLIB does not answer, Deadwax asks again later.";

const REPLAY: &str = "Deadwax measures how loud each track and the whole album are while it rips, so players \
that read ReplayGain play one album as loud as the next, with no volume to adjust between discs. The audio \
itself is not changed.";

const BESIDE: &str = "The rip log (.log) and table of contents (.toc) are always written: they are the record \
that the rip was verified, and how Deadwax knows a disc is already in your library.";

const OFFSET_HELP: &str = "Every drive hands back audio a few samples early or late, always by the same \
amount. Correcting it makes your rips identical to everyone else's, which is what lets them be verified. \
Deadwax measures it once, from a well-known commercial CD (sometimes it needs two), and remembers it for \
this drive.";

const ONCE: &str = "Once, when AccurateRip confirms it (faster)";
const ONCE_HELP: &str = "A track whose first read matches at least two other people's rips of the same \
pressing in AccurateRip is proven, and is not read again. The first and last few sectors of the disc, which \
AccurateRip leaves out, are read a second time and must match. A track AccurateRip cannot confirm is read \
twice, as below.";
const TWICE: &str = "Always twice";
const TWICE_HELP: &str = "Every track is read twice and kept only when both reads agree. Slower; it does not \
depend on AccurateRip. Every track is still checked against AccurateRip and the result is in the log, as \
with the first choice.";
const EITHER: &str = "Either way, the rip log says how each track was proven.";

const KEYS_NOTE: &str = "Tab and Shift+Tab move from control to control; Space or Enter presses the one in \
focus. Each release on the Disc screen is a button: Tab to it and press Space to choose it.";

const MAIN_KEYS: &[(&str, &str)] = &[("Ctrl+,", "Settings."), ("F1", "This page.")];

const DIALOG_KEYS: &[(&str, &str)] = &[("Esc", "Close Settings; in a question, the answer that changes nothing.")];

/// The Keys page, by the name the sidebar shows.
pub(crate) const KEYS_PAGE: &str = "Keys";

#[derive(Clone, Copy)]
enum LibraryAsk {
    Choose,
    UseMusic,
}

#[derive(Clone, Copy)]
enum ReadingAsk {
    Once,
    Twice,
}

/// What the Drive page says. Built from a name, a device path and saved
/// offsets, so a test does not ask the machine.
pub(crate) struct DriveShown {
    pub name: String,
    pub device: String,
    pub offset: String,
    pub others: String,
}

/// What the settings window is asked while it is open: to turn to Keys.
#[derive(Default)]
pub(crate) struct PrefsAsk {
    pub(crate) keys: Cell<bool>,
    pub(crate) waker: RefCell<Option<Waker>>,
}

/// A library listing running off the window's thread.
struct FolderRead {
    /// The path a worker is listing. A second ask for that path does not start another.
    pending: Option<PathBuf>,
    /// A listing finished, not yet taken onto the window's thread.
    ready: Option<(PathBuf, String)>,
    /// Wakes the window when a listing finishes. None until the window has one.
    waker: Option<Waker>,
}

pub(crate) struct DeadwaxRows {
    text: RefCell<String>,
    /// The library note for one path, so a redraw does not list the folder again.
    noted: RefCell<Option<(PathBuf, String)>>,
    ask: Rc<PrefsAsk>,
    folders: Arc<Mutex<FolderRead>>,
}

impl DeadwaxRows {
    pub(crate) fn new(ask: Rc<PrefsAsk>) -> Self {
        Self {
            text: RefCell::new(String::new()),
            noted: RefCell::new(None),
            ask,
            folders: Arc::new(Mutex::new(FolderRead { pending: None, ready: None, waker: None })),
        }
    }

    fn wake(&self) {
        if let Some(waker) = self.ask.waker.borrow().as_ref() {
            waker.wake();
        }
    }

    /// The note for `path`. While a listing is still running the note says so:
    /// a missing folder is not reported until the read has finished.
    fn folder_note(&self, path: &Path) -> String {
        {
            let mut state = self.folders.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(found) = state.ready.take() {
                *self.noted.borrow_mut() = Some(found);
            }
        }
        if let Some((kept, words)) = self.noted.borrow().as_ref()
            && kept == path
        {
            return words.clone();
        }
        self.noted.borrow_mut().take();
        self.start_listing(path);
        LOOKING.into()
    }

    /// Lists `path` on a worker. A sleeping network share must not freeze the window.
    fn start_listing(&self, path: &Path) {
        {
            let mut state = self.folders.lock().unwrap_or_else(|e| e.into_inner());
            if state.pending.as_deref() == Some(path) {
                return;
            }
            state.pending = Some(path.to_path_buf());
            state.ready = None;
        }
        let folders = Arc::clone(&self.folders);
        let path = path.to_path_buf();
        let started = std::thread::Builder::new().name("deadwax-library".into()).spawn({
            let folders = Arc::clone(&folders);
            let path = path.clone();
            move || {
                let words = folder_words(&path);
                let waker = {
                    let mut state = folders.lock().unwrap_or_else(|e| e.into_inner());
                    if state.pending.as_deref() != Some(path.as_path()) {
                        return;
                    }
                    state.pending = None;
                    state.ready = Some((path, words));
                    state.waker.clone()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
        });
        if started.is_err() {
            let mut state = folders.lock().unwrap_or_else(|e| e.into_inner());
            if state.pending.as_deref() == Some(path.as_path()) {
                state.pending = None;
                state.ready = Some((path, "That folder could not be read.".into()));
            }
            self.wake();
        }
    }

    /// Drops a listing, including one still running, so the next draw starts again.
    fn forget_listing(&self) {
        self.noted.borrow_mut().take();
        let mut state = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        state.pending = None;
        state.ready = None;
    }

    fn library_view(&self, theme: &Theme) -> Element<PrefsMsg> {
        let path = library_dir(&self.text.borrow());
        let note = self.folder_note(&path);
        column(vec![
            label(LIBRARY_HELP).dim().size(13.0).wrap().width(Length::FILL),
            panel(label(path.display().to_string()).mono().size(13.0).wrap().width(Length::FILL))
                .color(theme.page)
                .radius(4.0)
                .padding(Padding::hv(11.0, 13.0))
                .width(Length::FILL),
            label(note).dim().size(13.0).wrap().width(Length::FILL),
            row(vec![
                button(label("Choose folder…").size(12.0))
                    .padding(Padding::hv(4.0, 12.0))
                    .on_press(app_msg(VIEW_LIBRARY, LibraryAsk::Choose)),
                button(label("Use my Music folder").size(12.0))
                    .padding(Padding::hv(4.0, 12.0))
                    .on_press(app_msg(VIEW_LIBRARY, LibraryAsk::UseMusic)),
            ])
            .spacing(9.0),
        ])
        .spacing(12.0)
        .width(Length::FILL)
    }

    fn choose_library(&self, window: &mut Window) {
        let waker = self.ask.waker.borrow().clone();
        let theme = Theme::from_desktop(&self.text.borrow(), false, "[settings window]");
        let dialog =
            vergence_widgets::filedialog::FileDialog::choose_folder(APP_ID, "Library folder", theme, move |paths| {
                let Some(path) = paths.into_iter().next() else { return };
                let written = (path != music_folder()).then(|| Value::Text(path.display().to_string()).written());
                write_key("library", written.as_deref());
                if let Some(waker) = &waker {
                    waker.wake();
                }
            });
        window.open_window(vergence_widgets::window(dialog));
    }
}

impl Rows for DeadwaxRows {
    fn pages(&self, desktop: &str) -> Vec<Page> {
        *self.text.borrow_mut() = desktop.to_string();
        vec![
            Page::new("Library", library_parts()),
            Page::new("Filing", filing_parts()),
            Page::new("Drive", drive_parts()),
            Page::new("Keys", keys_parts()),
            Page::new("On this desktop", vec![Part { title: String::new(), rows: desktop_rows(desktop) }]),
        ]
    }

    fn button(&self, id: u32) {
        if id == FORGET {
            let _ =
                std::process::Command::new("vergence-settings").args(["--page", "windows", "--forget", APP_ID]).spawn();
        }
    }

    fn view(&self, id: u32, theme: &Theme) -> Element<PrefsMsg> {
        let text = self.text.borrow().clone();
        match id {
            VIEW_LIBRARY => self.library_view(theme),
            VIEW_EXAMPLE => example_view(&text, theme),
            VIEW_DRIVE => drive_view(&this_drive()),
            VIEW_OFFSET => offset_view(&this_drive()),
            VIEW_READING => reading_view(&text),
            VIEW_KEYS_MAIN => keys_block(MAIN_KEYS, Some(KEYS_NOTE)),
            VIEW_KEYS_DIALOGS => keys_block(DIALOG_KEYS, None),
            _ => space(),
        }
    }

    fn message(&self, id: u32, message: &dyn Any, window: &mut Window) {
        match id {
            VIEW_LIBRARY => {
                let Some(ask) = message.downcast_ref::<LibraryAsk>() else { return };
                match ask {
                    LibraryAsk::UseMusic => {
                        write_key("library", None);
                        self.forget_listing();
                        self.wake();
                    }
                    LibraryAsk::Choose => self.choose_library(window),
                }
            }
            VIEW_READING => {
                let Some(ask) = message.downcast_ref::<ReadingAsk>() else { return };
                match ask {
                    ReadingAsk::Once => write_key("reading", None),
                    ReadingAsk::Twice => write_key("reading", Some(&Value::Text("twice".into()).written())),
                }
                self.wake();
            }
            _ => {}
        }
    }

    fn waker(&self, waker: Waker) {
        *self.ask.waker.borrow_mut() = Some(waker.clone());
        let ready = {
            let mut state = self.folders.lock().unwrap_or_else(|e| e.into_inner());
            state.waker = Some(waker);
            state.ready.is_some()
        };
        // The listing finished before the window could be woken. Wake it now.
        if ready {
            self.wake();
        }
    }

    fn page_asked(&self) -> Option<String> {
        self.ask.keys.take().then(|| KEYS_PAGE.into())
    }
}

/// The filing a new rip uses. Absent keys are what the Avalonia app gives a
/// fresh install: lyrics are off until they are asked for.
pub(crate) fn filing_from(text: &str) -> Filing {
    Filing {
        folder: folder_of(table(text, "folder-style").as_deref()),
        track: track_of(table(text, "track-style").as_deref()),
        embed_cover: flag(text, "embed-cover", true),
        back_cover: flag(text, "back-cover", true),
        cue: flag(text, "cue", true),
        m3u: flag(text, "m3u", true),
        replay_gain: flag(text, "replay-gain", true),
        lyrics: flag(text, "lyrics", false),
        plain_lyrics: flag(text, "plain-lyrics", true),
    }
}

/// Whether a finished rip retags a set disc as its own album. A rip reads
/// this. The window's switch writes the same key.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn post_rip(text: &str) -> bool {
    flag(text, "post-rip", true)
}

/// Whether the tray opens when a rip is done. A rip reads this. The window's
/// switch writes the same key.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn eject_after(text: &str) -> bool {
    flag(text, "eject", true)
}

pub(crate) fn two_passes(text: &str) -> bool {
    table(text, "reading").as_deref() == Some("twice")
}

/// Where albums go. Absent is the Music folder.
pub(crate) fn library_dir(text: &str) -> PathBuf {
    match table(text, "library") {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => music_folder(),
    }
}

/// The example under the filing choices: Thin Lizzy, Jailbreak, 1976.
pub(crate) fn example_path(filing: &Filing) -> String {
    let dir = names::album_path(filing.folder, Path::new(""), "Thin Lizzy", "1976", "Jailbreak");
    dir.join(names::track(filing.track, "Thin Lizzy", 1, "Jailbreak")).display().to_string()
}

/// The Drive page's words from a drive the caller already named. `saved` is
/// `(key, samples)` as drives.json holds them.
pub(crate) fn drive_shown(id: Option<(&str, &str, &str)>, device: Option<&str>, saved: &[(String, i32)]) -> DriveShown {
    let Some((vendor, model, revision)) = id else {
        return DriveShown {
            name: "No drive found.".into(),
            device: device.unwrap_or("").into(),
            offset: "\u{2014}".into(),
            others: others_line(None, saved),
        };
    };
    let key = offset_key(vendor, model, revision);
    let offset = saved
        .iter()
        .find(|(name, _)| same_drive(name, &key))
        .map(|(_, n)| format!("{} samples", signed(*n)))
        .unwrap_or_else(|| "Not measured yet.".into());
    DriveShown {
        name: key.clone(),
        device: device.unwrap_or("").into(),
        offset,
        others: others_line(Some(&key), saved),
    }
}

fn library_parts() -> Vec<Part> {
    vec![
        Part { title: "Where the music goes".into(), rows: vec![Row::wide(VIEW_LIBRARY)] },
        Part {
            title: "After a rip".into(),
            rows: vec![Row::new(
                "post-rip",
                "Finish the new album for the library",
                POST_RIP,
                Control::Switch { default: true },
            )],
        },
    ]
}

fn filing_parts() -> Vec<Part> {
    vec![
        Part {
            title: "Folders and file names".into(),
            rows: vec![
                Row::new("folder-style", "Album folder", "", folder_choices()),
                Row::new("track-style", "Track files", "", track_choices()),
                Row::wide(VIEW_EXAMPLE),
            ],
        },
        Part {
            title: "Cover art".into(),
            rows: vec![
                Row::new(
                    "embed-cover",
                    "Also embed the front cover in each file",
                    EMBED,
                    Control::Switch { default: true },
                ),
                Row::new("back-cover", "Fetch the back cover as back.jpg", BACK, Control::Switch { default: true }),
            ],
        },
        Part {
            title: "Volume".into(),
            rows: vec![Row::new("replay-gain", "Write ReplayGain tags", REPLAY, Control::Switch { default: true })],
        },
        Part {
            title: "Lyrics".into(),
            rows: vec![
                Row::new("lyrics", "Look up lyrics after each rip", LYRICS, Control::Switch { default: false }),
                Row::new(
                    "plain-lyrics",
                    "Lyrics without times too, when there are no synced ones",
                    "",
                    Control::Switch { default: true },
                ),
            ],
        },
        Part {
            title: "Beside the music".into(),
            rows: vec![
                Row::new(
                    "cue",
                    "A .cue sheet (the disc's exact layout, for burning a copy)",
                    "",
                    Control::Switch { default: true },
                ),
                Row::new("m3u", "An .m3u playlist of the tracks in order", BESIDE, Control::Switch { default: true }),
            ],
        },
    ]
}

fn drive_parts() -> Vec<Part> {
    vec![
        Part { title: "This drive".into(), rows: vec![Row::wide(VIEW_DRIVE)] },
        Part { title: "Read offset".into(), rows: vec![Row::wide(VIEW_OFFSET)] },
        Part { title: "Reading".into(), rows: vec![Row::wide(VIEW_READING)] },
        Part {
            title: "When a rip is done".into(),
            rows: vec![Row::new("eject", "Open the tray", "", Control::Switch { default: true })],
        },
    ]
}

fn keys_parts() -> Vec<Part> {
    vec![
        Part { title: "The main window".into(), rows: vec![Row::wide(VIEW_KEYS_MAIN)] },
        Part { title: "Windows and dialogs".into(), rows: vec![Row::wide(VIEW_KEYS_DIALOGS)] },
    ]
}

fn desktop_rows(text: &str) -> Vec<Row> {
    let opacity = vergence_ui::opacity_setting(text, "[appearance]");
    let locked = vergence_ui::desktop_pick(text)
        .map(|light| format!("{} for every app: Settings > Appearance > Style", if light { "Light" } else { "Dark" }));
    let styles = vec![Choice::text("Dark", "dark"), Choice::text("Light", "light")];
    vec![
        Row::new(
            "style",
            "Style",
            "While the desktop's Style is App default.",
            Control::Choose { choices: styles.clone(), desktop: Some("Built-in (Dark)".into()), app_default: 0 },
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
            Control::Button { label: "Forget…".into(), id: FORGET },
        ),
    ]
}

fn folder_choices() -> Control {
    Control::Choose {
        choices: vec![
            Choice::text("Artist / 1976 - Album", "artist-year-album"),
            Choice::text("Artist / Album (1976)", "artist-album-year"),
            Choice::text("Artist / Album", "artist-album"),
            Choice::text("Artist - Album  (one level)", "artist-dash-album"),
        ],
        desktop: None,
        app_default: 0,
    }
}

fn track_choices() -> Control {
    Control::Choose {
        choices: vec![
            Choice::text("Artist - 01 - Title.flac", "artist-number-title"),
            Choice::text("01 - Title.flac", "number-dash-title"),
            Choice::text("01 Title.flac", "number-title"),
        ],
        desktop: None,
        app_default: 0,
    }
}

fn example_view(text: &str, theme: &Theme) -> Element<PrefsMsg> {
    column(vec![
        panel(label(example_path(&filing_from(text))).mono().size(12.0).wrap().width(Length::FILL))
            .color(theme.page)
            .radius(4.0)
            .padding(Padding::hv(9.0, 13.0))
            .width(Length::FILL),
        label(NEW_RIPS).dim().size(13.0).wrap().width(Length::FILL),
    ])
    .spacing(8.0)
    .width(Length::FILL)
}

fn drive_view(shown: &DriveShown) -> Element<PrefsMsg> {
    let mut lines = vec![label(shown.name.clone()).mono().size(13.0).wrap().width(Length::FILL)];
    if !shown.device.is_empty() {
        lines.push(label(shown.device.clone()).mono().dim().size(12.0).wrap().width(Length::FILL));
    }
    column(lines).spacing(4.0).width(Length::FILL)
}

fn offset_view(shown: &DriveShown) -> Element<PrefsMsg> {
    let mut lines = vec![
        label(OFFSET_HELP).dim().size(13.0).wrap().width(Length::FILL),
        label(shown.offset.clone()).mono().size(13.0).wrap().width(Length::FILL),
    ];
    if !shown.others.is_empty() {
        lines.push(label(shown.others.clone()).dim().mono().size(12.0).wrap().width(Length::FILL));
    }
    column(lines).spacing(8.0).width(Length::FILL)
}

fn reading_view(text: &str) -> Element<PrefsMsg> {
    let twice = two_passes(text);
    column(vec![
        radio(!twice, ONCE).on_press(app_msg(VIEW_READING, ReadingAsk::Once)),
        help_under(ONCE_HELP),
        radio(twice, TWICE).on_press(app_msg(VIEW_READING, ReadingAsk::Twice)),
        help_under(TWICE_HELP),
        label(EITHER).dim().size(13.0).wrap().width(Length::FILL),
    ])
    .spacing(6.0)
    .width(Length::FILL)
}

fn help_under(words: &str) -> Element<PrefsMsg> {
    panel(label(words).dim().size(13.0).wrap().width(Length::FILL))
        .padding(Padding { top: 0.0, right: 0.0, bottom: 0.0, left: 28.0 })
        .width(Length::FILL)
}

fn keys_block(rows: &[(&str, &str)], note: Option<&str>) -> Element<PrefsMsg> {
    let mut lines = keys(rows);
    if let Some(note) = note {
        lines.push(label(note).dim().size(13.0).wrap().width(Length::FILL));
    }
    column(lines).spacing(10.0).width(Length::FILL)
}

fn folder_of(value: Option<&str>) -> FolderStyle {
    match value {
        Some("artist-album-year") => FolderStyle::ArtistAlbumYear,
        Some("artist-album") => FolderStyle::ArtistAlbum,
        Some("artist-dash-album") => FolderStyle::ArtistDashAlbum,
        _ => FolderStyle::ArtistYearAlbum,
    }
}

fn track_of(value: Option<&str>) -> TrackStyle {
    match value {
        Some("number-dash-title") => TrackStyle::NumberDashTitle,
        Some("number-title") => TrackStyle::NumberTitle,
        _ => TrackStyle::ArtistNumberTitle,
    }
}

fn flag(text: &str, key: &str, default: bool) -> bool {
    match table(text, key).as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn table(text: &str, key: &str) -> Option<String> {
    vergence_ui::table_value(text, SECTION, key)
}

fn music_folder() -> PathBuf {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Music")).unwrap_or_else(|| PathBuf::from("Music"))
}

/// Said while the library folder is being listed. A slow share stays on this
/// line; it is not reported as missing.
const LOOKING: &str = "Looking in that folder\u{2026}";

/// What the Library page says about `path`. Only a folder that is not there
/// yet is called missing. Any other read error is said as such.
fn folder_words(path: &Path) -> String {
    match std::fs::read_dir(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            "That folder does not exist yet; the first rip creates it.".into()
        }
        Err(_) => "That folder could not be read.".into(),
        Ok(entries) => {
            let n = entries.filter(|entry| entry.as_ref().ok().is_some_and(|entry| entry.path().is_dir())).count();
            format!("{n} artist folders there now.")
        }
    }
}

fn write_key(key: &str, value: Option<&str>) {
    let Some(path) = desktop_path() else { return };
    if let Err(error) = vergence_config::change_text(&path, |text| Some(set_key(text, SECTION, key, value))) {
        eprintln!("vergence-deadwax settings: {error}");
    }
}

fn signed(n: i32) -> String {
    if n > 0 { format!("+{n}") } else { n.to_string() }
}

fn same_drive(saved: &str, key: &str) -> bool {
    offset_key(saved, "", "") == key
}

fn others_line(current: Option<&str>, saved: &[(String, i32)]) -> String {
    let lines: Vec<_> = saved
        .iter()
        .filter(|(name, _)| current.is_none_or(|key| !same_drive(name, key)))
        .map(|(name, n)| format!("{name}   {}", signed(*n)))
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let head = if current.is_some() { "Also remembered:" } else { "Remembered:" };
    format!("{head}\n{}", lines.join("\n"))
}

#[cfg(not(any(test, feature = "show")))]
fn this_drive() -> DriveShown {
    let device = vergence_deadwax::drive::found_device();
    let id = device.as_ref().and_then(|path| vergence_deadwax::drive::identity(path));
    let device = device.as_deref().map(|path| path.to_string_lossy().into_owned());
    let saved = offsets_path().map(|path| saved_offsets(&path)).unwrap_or_default();
    match id {
        Some(id) => drive_shown(Some((&id.vendor, &id.model, &id.revision)), device.as_deref(), &saved),
        None => drive_shown(None, device.as_deref(), &saved),
    }
}

/// The picture build names no drive of the machine's. A test does not either.
#[cfg(any(test, feature = "show"))]
fn this_drive() -> DriveShown {
    drive_shown(None, None, &[])
}

#[cfg(not(any(test, feature = "show")))]
pub(crate) fn offsets_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/deadwax/drives.json"))
}

#[cfg(not(any(test, feature = "show")))]
fn saved_offsets(path: &Path) -> Vec<(String, i32)> {
    use vergence_deadwax::json::{Json, JsonRead};
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(value) = vergence_deadwax::json::parse(&text) else { return Vec::new() };
    let Json::Object(entries) = value else { return Vec::new() };
    entries.into_iter().filter_map(|(name, value)| value.as_i32().map(|n| (name, n))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_keys_are_the_avalonia_defaults() {
        let filing = filing_from("");
        assert_eq!(filing.folder, FolderStyle::ArtistYearAlbum);
        assert_eq!(filing.track, TrackStyle::ArtistNumberTitle);
        assert!(filing.cue && filing.m3u && filing.replay_gain);
        assert!(filing.embed_cover && filing.back_cover && !filing.lyrics && filing.plain_lyrics);
        assert!(filing_from("[deadwax]\nlyrics = true\n").lyrics);
        let off = filing_from("[deadwax]\nembed-cover = false\nback-cover = false\n");
        assert!(!off.embed_cover && !off.back_cover);
        assert!(post_rip(""));
        assert!(eject_after(""));
        assert!(!two_passes(""));
        let example = example_path(&filing);
        assert!(example.contains("Thin Lizzy/1976 - Jailbreak"), "{example}");
        assert!(example.contains("Thin Lizzy - 01 - Jailbreak.flac"), "{example}");
    }

    #[test]
    fn a_chosen_style_changes_the_example_and_a_false_flag_is_off() {
        let text = "[deadwax]\nfolder-style = \"artist-dash-album\"\ntrack-style = \"number-title\"\n\
                     eject = false\npost-rip = false\nreading = \"twice\"\n";
        let filing = filing_from(text);
        assert_eq!(filing.folder, FolderStyle::ArtistDashAlbum);
        assert_eq!(filing.track, TrackStyle::NumberTitle);
        let example = example_path(&filing);
        assert!(example.contains("Thin Lizzy - Jailbreak"), "{example}");
        assert!(example.contains("01 Jailbreak.flac"), "{example}");
        assert!(!example.contains("1976 - Jailbreak"), "{example}");
        assert!(!eject_after(text));
        assert!(!post_rip(text));
        assert!(two_passes(text));
    }

    #[test]
    fn the_pages_leave_out_what_is_not_built() {
        let rows = DeadwaxRows::new(std::rc::Rc::new(PrefsAsk::default()));
        let pages = rows.pages("");
        let titles: Vec<_> = pages.iter().map(|page| page.title.as_str()).collect();
        assert_eq!(titles, ["Library", "Filing", "Drive", "Keys", "On this desktop"]);
        let keys: Vec<_> = pages
            .iter()
            .flat_map(|page| &page.parts)
            .flat_map(|part| &part.rows)
            .map(|row| row.key.as_str())
            .filter(|key| !key.is_empty())
            .collect();
        assert!(!keys.contains(&"measure"), "{keys:?}");
        assert!(keys.contains(&"lyrics") && keys.contains(&"plain-lyrics"));
        let blob: Vec<_> = pages
            .iter()
            .flat_map(|page| &page.parts)
            .flat_map(|part| &part.rows)
            .map(|row| format!("{} {}", row.name, row.help))
            .collect();
        let blob = blob.join("\n");
        assert!(!blob.contains("Measure"));
        assert!(keys.contains(&"embed-cover") && keys.contains(&"back-cover"));
        let desktop = pages.iter().find(|page| page.title == "On this desktop").unwrap();
        for key in ["style", "bar-style"] {
            let row = desktop.parts.iter().flat_map(|part| &part.rows).find(|row| row.key == key).unwrap();
            let Control::Choose { desktop, .. } = &row.control else { panic!("{key}") };
            assert_eq!(desktop.as_deref(), Some("Built-in (Dark)"));
        }
        let theme = Theme::from_desktop("", true, SECTION);
        let _ = rows.view(VIEW_LIBRARY, &theme);
        let _ = rows.view(VIEW_READING, &theme);
        let _ = rows.view(VIEW_DRIVE, &theme);
        let _ = rows.view(VIEW_OFFSET, &theme);
        let _ = rows.view(VIEW_EXAMPLE, &theme);
        let _ = rows.view(VIEW_KEYS_MAIN, &theme);
    }

    #[test]
    fn a_drive_with_no_name_says_so_and_a_saved_offset_is_shown() {
        let none = drive_shown(None, None, &[]);
        assert_eq!(none.name, "No drive found.");
        assert_eq!(none.offset, "\u{2014}");
        assert!(none.others.is_empty());
        let saved = vec![("PIONEER BD-RW   BDR-209D 1.10".into(), 667), ("ASUS DRW-24D5MT 1.00".into(), 6)];
        let shown = drive_shown(Some(("PIONEER", "BD-RW   BDR-209D", "1.10")), Some("/dev/cdrom"), &saved);
        assert_eq!(shown.name, "PIONEER BD-RW BDR-209D 1.10");
        assert_eq!(shown.device, "/dev/cdrom");
        assert_eq!(shown.offset, "+667 samples");
        assert!(shown.others.contains("Also remembered:"));
        assert!(shown.others.contains("ASUS DRW-24D5MT 1.00   +6"));
        assert!(!shown.others.contains("667"));
        let remembered = drive_shown(None, None, &saved);
        assert!(remembered.others.starts_with("Remembered:"));
        assert!(remembered.others.contains("+667"));
    }

    #[test]
    fn the_keys_page_lists_only_keys_that_work_and_says_settings() {
        let listed: Vec<_> = MAIN_KEYS.iter().chain(DIALOG_KEYS).map(|(key, _)| *key).collect();
        assert!(listed.contains(&"Ctrl+,"));
        assert!(listed.contains(&"F1"));
        assert!(listed.contains(&"Esc"));
        assert!(!listed.iter().any(|key| *key == "Ctrl+R" || *key == "Ctrl+E" || *key == "Enter"));
        let said = MAIN_KEYS.iter().chain(DIALOG_KEYS).map(|(_, does)| *does).collect::<Vec<_>>().join("\n");
        assert!(said.contains("Settings"));
        assert!(!said.contains("Preferences"));
        assert!(POST_RIP.contains("back.jpg"));
    }

    #[test]
    fn keys_is_asked_once() {
        let ask = std::rc::Rc::new(PrefsAsk::default());
        let rows = DeadwaxRows::new(ask.clone());
        assert_eq!(rows.page_asked(), None);
        ask.keys.set(true);
        assert_eq!(rows.page_asked().as_deref(), Some(KEYS_PAGE));
        assert_eq!(rows.page_asked(), None);
    }

    #[test]
    fn a_missing_folder_is_named_and_another_error_is_not() {
        let missing = std::env::temp_dir().join(format!("deadwax-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&missing);
        assert!(folder_words(&missing).contains("does not exist yet"), "{}", folder_words(&missing));

        let file = std::env::temp_dir().join(format!("deadwax-not-a-folder-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let read = folder_words(&file);
        let _ = std::fs::remove_file(&file);
        assert!(read.contains("could not be read"), "{read}");

        let dir = std::env::temp_dir().join(format!("deadwax-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Harbor")).unwrap();
        std::fs::write(dir.join("note.txt"), b"x").unwrap();
        let counted = folder_words(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(counted, "1 artist folders there now.");
    }

    #[test]
    fn a_listing_says_it_is_looking_and_not_that_the_folder_is_missing() {
        let ask = std::rc::Rc::new(PrefsAsk::default());
        let rows = DeadwaxRows::new(ask);
        let missing = std::env::temp_dir().join(format!("deadwax-looking-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&missing);
        let first = rows.folder_note(&missing);
        assert!(first.contains("Looking"), "{first}");
        assert!(!first.contains("does not exist"), "{first}");
        let mut settled = String::new();
        for _ in 0..50 {
            settled = rows.folder_note(&missing);
            if settled.contains("does not exist") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(settled.contains("does not exist yet"), "{settled}");
        assert!(!settled.contains("Looking"), "{settled}");
    }
}
