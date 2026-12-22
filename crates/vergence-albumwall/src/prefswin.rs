//! AlbumWall's settings window: the toolkit's (vergence_widgets::prefs),
//! with AlbumWall's pages (Library, Playback, Appearance, Keys and search)
//! in its sidebar, each in parts under their headings, every part drawn by
//! AlbumWall: the libraries and their numbers are AlbumWall's own, not a
//! switch or a choice. Light or dark as the desktop is. Choices are written
//! straight through to desktop.toml's `[albumwall]` (no OK button); the
//! wall follows at once. Light and Tint show on the wall as they move and
//! are written when let go.
//!
//! The window and the wall share a [`Link`]: the wall puts there what the
//! window shows of it (the libraries, the numbers, the hue), the window puts
//! there what it asks of the wall (switch to a library, add a folder, read
//! it again, search, a page to show), and each wakes the other.
//!
//! Not ported here: Updates (Vergence's package updates AlbumWall), the
//! Navidrome button and the equalizer (milestone 2), the Start Menu and
//! install sections (Windows).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use vergence_albumwall::colors;
use vergence_albumwall::player::Loudness;
use vergence_albumwall::settings::{AfterAlbum, Settings};
use vergence_albumwall::stats::{self, Stats};
use vergence_scene::Color;
use vergence_widgets::prefs::{Drawn, DrawnRows, Sections};
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Program, Theme, Waker, Window, button, checkbox, choice, column,
    field, label, panel, radio, row, slider, space,
};

/// The pages, in the sidebar's order (the Page enum of PrefsWindow.axaml.cs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Library,
    Playback,
    Appearance,
    Keys,
}

impl Page {
    const ALL: [Page; 4] = [Page::Library, Page::Playback, Page::Appearance, Page::Keys];

    pub fn name(self) -> &'static str {
        match self {
            Page::Library => "Library",
            Page::Playback => "Playback",
            Page::Appearance => "Appearance",
            Page::Keys => "Keys and search",
        }
    }
}

/// One library as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub folder: PathBuf,
    /// A music server's address (its folder is then the server's key).
    pub server: Option<String>,
}

/// What the window asks of the wall.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    SwitchTo(usize),
    AddFolder,
    /// The library on the wall read again (every file opened).
    Rescan,
    Rename(usize, String),
    Forget(usize),
    /// The wall searched for this (the numbers' "show on the wall").
    Search(String),
    /// desktop.toml changed: read it again.
    Reread,
    /// Music servers signed in to: each a library, named.
    AddServers(Vec<(String, vergence_albumwall::subsonic::Login)>),
}

/// Shared between the wall and its settings windows (one thread: the
/// toolkit runs a program's windows together).
#[derive(Default)]
pub struct Link {
    // From the wall.
    pub libraries: Vec<Line>,
    pub current: usize,
    /// The library on the wall being read now.
    pub reading: bool,
    /// The numbers of the library on the wall, as it is now.
    pub live: Option<(PathBuf, Stats)>,
    /// The hue the wall is built from, and whether it is the library's own
    /// (false: the warm fallback, the covers leaning no one way yet).
    pub hue: f64,
    pub hue_is_library: bool,
    /// The last Rescan's word ("Read again: 4,581 tracks").
    pub rescanned: Option<String>,
    // From the windows.
    pub asks: Vec<Ask>,
    /// Light and Tint while a slider is held (shown on the wall, not yet written).
    pub preview: Option<(u32, u32)>,
    // The windows.
    pub open: bool,
    /// A page for the open settings window to show (Keys, from the menu).
    pub asked: Option<Page>,
    /// The library whose numbers are shown (None: the one on the wall).
    pub selected: Option<PathBuf>,
    pub lib_open: Option<usize>,
    pub wall: Option<Waker>,
    pub prefs: Option<Waker>,
    pub lib: Option<Waker>,
}

pub type Shared = Rc<RefCell<Link>>;

impl Link {
    /// The wall told something changed.
    pub fn ask(shared: &Shared, a: Ask) {
        let w = {
            let mut l = shared.borrow_mut();
            l.asks.push(a);
            l.wall.clone()
        };
        if let Some(w) = w {
            w.wake();
        }
    }

    /// The settings windows told the wall changed.
    pub fn tell_windows(&self) {
        for w in [&self.prefs, &self.lib].into_iter().flatten() {
            w.wake();
        }
    }
}

/// The notes under a check box or radio button start under its words.
const UNDER: f32 = 24.0;

/// The settings windows' theme: the desktop's, light or dark.
pub fn sheet_theme(desktop: &str) -> Theme {
    Theme::from_desktop(desktop, false, "[settings window]")
}

/// Their title bars, as the toolkit's settings window's.
pub fn sheet_bar(desktop: &str) -> Option<vergence_ui::BarStyle> {
    Some(vergence_ui::bar_style_setting(desktop, "[settings window]", vergence_ui::BarStyle::Light))
}

fn panel_button<M: Clone>(words: &str) -> Element<M> {
    button(label(words.to_string())).name(words.to_string())
}

fn note<M>(words: impl Into<String>) -> Element<M> {
    label(words).dim().wrap().width(Length::FILL)
}

/// A note under a check box or radio button, in line with its words.
fn under<M>(words: impl Into<String>) -> Element<M> {
    panel(note(words)).padding(Padding { left: UNDER, ..Padding::all(0.0) }).width(Length::FILL)
}

/// A check box or radio button with its note under it.
fn with_note<M>(control: Element<M>, words: &str) -> Element<M> {
    column(vec![control, under(words.to_string())]).spacing(4.0).width(Length::FILL)
}

#[derive(Debug, Clone)]
pub enum Msg {
    Resume(bool),
    AutoPlay(bool),
    After(AfterAlbum),
    Gain(Loudness),
    MetersAfterGain(bool),
    Light(f32),
    Tint(f32),
    LetGo,
    Bars(usize),
    Meters(bool),
    PeakHold(bool),
    Defaults,
    Select(PathBuf),
    SwitchTo(usize),
    LibrarySettings(usize),
    AddFolder,
    AddServer,
    Search(String),
}

/// AlbumWall's pages, drawn for the toolkit's settings window.
struct Pages {
    link: Shared,
    app_id: String,
    stamp: Option<vergence_config::Stamp>,
    settings: Settings,
    /// The sliders while held.
    held: Option<(u32, u32)>,
}

/// The settings window, opened at `page` (the one last left on if none).
pub fn window(link: Shared, app_id: &str, page: Option<Page>) -> vergence_widgets::prefs::Prefs {
    link.borrow_mut().open = true;
    let mut pages = Pages { link, app_id: app_id.into(), stamp: None, settings: Settings::default(), held: None };
    pages.reread();
    let w = vergence_widgets::prefs::Prefs::new(
        "AlbumWall",
        app_id,
        "[albumwall]",
        false,
        Box::new(DrawnRows(AlbumPages(RefCell::new(pages)))),
        Rc::new(std::cell::Cell::new(false)),
    );
    match page {
        Some(p) => w.at(p.name()),
        None => w,
    }
}

impl Pages {
    fn reread(&mut self) -> bool {
        let Some(path) = vergence_widgets::prefs::desktop_path() else { return false };
        let stamp = Some(vergence_config::stamp_with(Some(&path)));
        if stamp == self.stamp && self.stamp.is_some() {
            return false;
        }
        self.stamp = stamp;
        self.settings = Settings::from_text(&vergence_config::effective_text_with(Some(&path)));
        true
    }

    /// The choices written to the person's own desktop.toml, and the wall told.
    fn write(&mut self, s: Settings) {
        let Some(path) = vergence_widgets::prefs::desktop_path() else { return };
        if let Err(e) = vergence_config::change_text(&path, |text| Some(s.write_into(text))) {
            // Said in this settings window (APP-30).
            vergence_widgets::prefs::tell(vergence_widgets::words::not_kept(&e));
            return;
        }
        self.settings = s;
        self.stamp = None;
        self.reread();
        Link::ask(&self.link, Ask::Reread);
    }

    fn page(&self, page: Page, t: &Theme) -> Sections<Msg> {
        match page {
            Page::Library => self.library_page(t),
            Page::Playback => self.playback_page(),
            Page::Appearance => self.appearance_page(t),
            Page::Keys => keys_page(),
        }
    }

    fn playback_page(&self) -> Sections<Msg> {
        let s = &self.settings;
        let after = |a: AfterAlbum, words: &str, about: &str| {
            with_note(radio(s.after == a, words).on_press(Msg::After(a)), about)
        };
        // Until chosen, the choice shown is what an album plays at: by album.
        let gain = s.gain.unwrap_or(Loudness::Album);
        let gain_row =
            |g: Loudness, words: &str, about: &str| with_note(radio(gain == g, words).on_press(Msg::Gain(g)), about);
        let mut out = Sections::headed(
            "When AlbumWall opens",
            vec![
                with_note(
                    checkbox(s.resume, "Pick up where I left off").on_press(Msg::Resume(!s.resume)),
                    "Brings back the album you had open, the track, and how far into it you were.",
                ),
                with_note(
                    {
                        let c = checkbox(s.auto_play, "…and start playing straight away");
                        if s.resume { c.on_press(Msg::AutoPlay(!s.auto_play)) } else { c }
                    },
                    "Off, it comes back paused and waits for you. Nothing is heard until you press play.",
                ),
            ],
        );
        out.heading("When an album ends");
        for line in [
            after(AfterAlbum::Stop, "Stop", "The music ends with the record, as it would on a turntable."),
            after(
                AfterAlbum::NextAlbum,
                "Play the next album",
                "The one after it on the wall, and on round to the first. With a search in the box, only the albums it shows.",
            ),
            after(
                AfterAlbum::RandomAlbum,
                "Play a random album",
                "Each album whole and in its own order; none comes round twice until every one on the wall has played.",
            ),
            after(
                AfterAlbum::ShuffleSongs,
                "Shuffle all songs",
                "Every song on the wall in a random order, each at its own level (by track, unless you have chosen a ReplayGain setting below).",
            ),
            note(
                "While the music goes on, the wall opens each album as it starts, and in a shuffle the album of each song.",
            ),
        ] {
            out.push(line);
        }
        out.heading("Loudness");
        for line in [
            note(
                "Records are mastered at different levels. ReplayGain evens them out using the loudness a tagger has measured and written into each file; a file without that plays as it is. Until you choose, albums play by album and a shuffle plays by track.",
            ),
            gain_row(
                Loudness::Album,
                "By album",
                "A whole record at one level, so its quiet songs stay quiet. For playing an album through.",
            ),
            gain_row(Loudness::Track, "By track", "Every song to the same level. For shuffling across the collection."),
            gain_row(Loudness::Off, "Off", "Everything plays at exactly the level it was encoded at."),
            with_note(
                checkbox(s.meters_after_gain, "Meters read after ReplayGain")
                    .on_press(Msg::MetersAfterGain(!s.meters_after_gain)),
                "Off, the meters show the record as it was mastered, so a quiet master reads quiet. On, they show what ReplayGain sends on, closer to what you hear.",
            ),
        ] {
            out.push(line);
        }
        out
    }

    fn appearance_page(&self, t: &Theme) -> Sections<Msg> {
        let s = &self.settings;
        let (light, tint) = self.held.unwrap_or((s.light, s.tint));
        let (hue, own) = {
            let l = self.link.borrow();
            (l.hue, l.hue_is_library)
        };
        let swatch = colors::from_hsl(hue, 0.60, 0.52);
        let swatch = Color::rgb(swatch.0, swatch.1, swatch.2);
        let (line, about) = if own {
            (
                format!("Your collection leans {}", hue_name(hue)),
                "AlbumWall has no color scheme of its own. It looks at the covers in your library, finds the color they lean toward, and builds the window from that — so it is different for every collection, and changes if yours does. The controls below do not pick a color. They decide what is done with yours.",
            )
        } else {
            (
                "Your covers do not lean any one way".to_string(),
                "AlbumWall builds its colors from the covers in your library. Yours are spread evenly around the color wheel, or there are none yet, so it is using a neutral warm amber instead. That will change by itself as the collection does. The controls below decide what is done with the color.",
            )
        };
        let found = panel(
            column(vec![
                row(vec![
                    panel(space()).color(swatch).radius(9.0).width(Length::Fixed(18.0)).height(Length::Fixed(18.0)),
                    label(line).size(14.0).weight(600),
                ])
                .spacing(10.0)
                .align(Align::Center),
                note(about),
            ])
            .spacing(8.0)
            .width(Length::FILL),
        )
        .color(t.page)
        .radius(6.0)
        .padding(Padding::hv(12.0, 14.0))
        .width(Length::FILL);
        let slider_row = |name: &str, min: u32, max: u32, at: u32, f: fn(f32) -> Msg, about: &str| {
            column(vec![
                row(vec![
                    label(name.to_string()).size(14.0).weight(600).width(Length::Fixed(70.0)),
                    slider(min as f32, max as f32, at as f32, f)
                        .step(1.0)
                        .on_release(Msg::LetGo)
                        .width(Length::FILL)
                        .name(name.to_string()),
                    panel(label(at.to_string()).size(12.0).dim()).align_x(Align::End).width(Length::Fixed(34.0)),
                ])
                .align(Align::Center)
                .width(Length::FILL),
                panel(note(about.to_string())).padding(Padding { left: 70.0, ..Padding::all(0.0) }).width(Length::FILL),
            ])
            .spacing(2.0)
            .width(Length::FILL)
        };
        let names: Vec<String> = colors::CHROMES.iter().map(|c| capital(c.name)).collect();
        let mut out = Sections::from(vec![
            found,
            slider_row(
                "Light",
                colors::MIN_LIGHT,
                colors::MAX_LIGHT,
                light,
                Msg::Light,
                "How light or dark the window is. The color stays your collection's; only its brightness moves.",
            ),
            slider_row(
                "Tint",
                0,
                colors::MAX_TINT,
                tint,
                Msg::Tint,
                "How much of your collection's color comes through. At 0 the window is a plain neutral; turn it up and more of that color shows.",
            ),
            column(vec![
                row(vec![
                    label("Bars").size(14.0).weight(600).width(Length::Fixed(70.0)),
                    choice(names, Some(s.bars), Msg::Bars).width(Length::Fixed(170.0)).name("Bars"),
                ])
                .align(Align::Center),
                panel(note(about_bars(colors::CHROMES[s.bars].name)))
                    .padding(Padding { left: 70.0, ..Padding::all(0.0) })
                    .width(Length::FILL),
            ])
            .spacing(6.0)
            .width(Length::FILL),
        ]);
        out.heading("Meters");
        out.push(with_note(
            checkbox(s.meters, "Show meters in the play controls").on_press(Msg::Meters(!s.meters)),
            "At the end of the play bar. Click them to change between the VU meters, LED bars, a 31-band analyzer and the blue output meters.",
        ));
        out.push(with_note(
            checkbox(s.peak_hold, "Peak hold").on_press(Msg::PeakHold(!s.peak_hold)),
            "The loudest moment held a little on the LED bars and the analyzer.",
        ));
        out.heading("");
        out.push(
            row(vec![
                note("Light, Tint, Bars and the meters as they first were."),
                panel_button("Back to the defaults").on_press(Msg::Defaults),
            ])
            .spacing(12.0)
            .align(Align::Center)
            .width(Length::FILL),
        );
        out
    }

    fn library_page(&self, t: &Theme) -> Sections<Msg> {
        let l = self.link.borrow();
        let mut lines: Vec<Element<Msg>> = Vec::new();
        let selected = l.selected.clone().filter(|p| l.libraries.iter().any(|x| &x.folder == p));
        let picked_folder = selected.or_else(|| l.libraries.get(l.current).map(|x| x.folder.clone()));
        if l.libraries.is_empty() {
            lines.push(note("No library yet. Add a folder, or answer the welcome in the main window."));
        }
        for (i, lib) in l.libraries.iter().enumerate() {
            let shown = i == l.current;
            let picked = picked_folder.as_ref() == Some(&lib.folder);
            let name = if shown { format!("{}  — on the wall", lib.name) } else { lib.name.clone() };
            let mut parts = vec![
                label(name).weight(if shown { 600 } else { 400 }),
                label(lib.server.clone().unwrap_or_else(|| lib.folder.to_string_lossy().into_owned()))
                    .dim()
                    .elide()
                    .width(Length::FILL),
            ];
            if shown && l.reading {
                parts.push(label("reading…").dim());
            }
            // A list row as every list's: a press selects it, the one picked
            // in the Selected look; its buttons beside it.
            let line = button(row(parts).spacing(10.0).align(Align::Center).width(Length::FILL))
                .look(if picked { ButtonLook::Selected } else { ButtonLook::Plain })
                .padding(Padding::hv(7.0, 12.0))
                .width(Length::FILL)
                .on_press(Msg::Select(lib.folder.clone()))
                .name(lib.name.clone());
            let mut buttons = vec![line];
            if !shown {
                buttons
                    .push(panel_button("Switch to").on_press(Msg::SwitchTo(i)).name(format!("Switch to {}", lib.name)));
            }
            buttons.push(
                panel_button("Settings…").on_press(Msg::LibrarySettings(i)).name(format!("Settings for {}", lib.name)),
            );
            lines.push(row(buttons).spacing(10.0).align(Align::Center).width(Length::FILL));
        }
        let mut page = Sections::headed(
            "Libraries",
            vec![
                note(
                    "The wall shows one library at a time and never mixes them. Switch to puts a library on the wall, as the name in the bottom bar does. Settings is everything about one library; click a line to see its numbers below.",
                ),
                column(lines).spacing(4.0).width(Length::FILL),
                row(vec![
                    panel_button("Add a folder…").on_press(Msg::AddFolder),
                    panel_button("Add a music server…").on_press(Msg::AddServer),
                ])
                .spacing(9.0),
            ],
        );
        if let Some(folder) = picked_folder {
            let name = l.libraries.iter().find(|x| x.folder == folder).map(|x| x.name.clone()).unwrap_or_default();
            let live = l.live.as_ref().filter(|(f, _)| *f == folder).map(|(_, s)| s.clone());
            let (s, as_of) = match live {
                Some(s) => (Some(s), "as it is now".to_string()),
                None => match stats::load(&folder) {
                    Some((s, when)) => (Some(s), format!("as of {}", when_words(when))),
                    None => (None, "not read yet".to_string()),
                },
            };
            page.heading(&format!("{name}, {as_of}"));
            page.push(numbers(s.as_ref(), t));
        }
        page
    }
}

/// The selected library's numbers (PrefsWindow.Statistics.cs, LibraryNumbers.cs).
fn numbers(s: Option<&Stats>, t: &Theme) -> Element<Msg> {
    let mut out = Vec::new();
    let Some(s) = s.filter(|s| s.tracks > 0) else {
        out.push(note("Nothing to count yet. This fills in once the library has been read."));
        return column(out).spacing(10.0).width(Length::FILL);
    };
    let total = |figure: String, words: &str, w: f32| {
        column(vec![label(figure).size(20.0).weight(600), label(words.to_string()).size(12.0).dim()])
            .spacing(1.0)
            .width(Length::Fill((w * 100.0) as u16))
    };
    out.push(
        panel(
            row(vec![
                total(group(s.albums), "albums", 1.0),
                total(group(s.tracks), "tracks", 1.0),
                total(group(s.artists), "artists", 1.0),
                total(stats::spoken(s.millis), "of music", 1.35),
                total(stats::bytes(s.bytes), "on disk", 1.0),
            ])
            .width(Length::FILL),
        )
        .padding(Padding { top: 2.0, bottom: 6.0, ..Padding::all(0.0) })
        .width(Length::FILL),
    );
    let ink = if t.high_contrast { t.text } else { t.accent };
    // A table row: the first cell, a bar for its share, then figures right-aligned.
    let figure = |text: String, w: f32| panel(label(text).size(12.0)).align_x(Align::End).width(Length::Fixed(w));
    let bar = |fraction: f32| -> Element<Msg> {
        let f = fraction.clamp(0.004, 1.0);
        panel(
            row(vec![
                panel(space())
                    .color(Color { a: 217, ..ink })
                    .radius(3.0)
                    .width(Length::Fill(((f * 1000.0) as u16).max(4)))
                    .height(Length::Fixed(6.0)),
                space().width(Length::Fill((((1.0 - f) * 1000.0) as u16).max(1))),
            ])
            .width(Length::FILL),
        )
        .color(t.line)
        .radius(3.0)
        .padding(Padding::all(0.0))
        .width(Length::FILL)
        .height(Length::Fixed(6.0))
    };
    let table_row = |first: Element<Msg>, first_w: f32, fraction: Option<f32>, rest: Vec<Element<Msg>>| {
        let mut cells = vec![panel(first).width(Length::Fixed(first_w))];
        cells.push(match fraction {
            Some(f) => {
                panel(bar(f)).padding(Padding { left: 6.0, right: 10.0, ..Padding::all(0.0) }).width(Length::FILL)
            }
            None => space().width(Length::FILL),
        });
        cells.extend(rest);
        row(cells).align(Align::Center).width(Length::FILL).height(Length::Fixed(22.0))
    };
    let section = |heading_words: &str, rows: Vec<Element<Msg>>| {
        let mut v = vec![label(heading_words.to_string()).size(14.0).weight(600)];
        v.extend(rows);
        panel(column(v).spacing(4.0).width(Length::FILL))
            .padding(Padding { top: 6.0, ..Padding::all(0.0) })
            .width(Length::FILL)
    };
    let small_dim = |w: &str, width: f32| {
        panel(label(w.to_string()).size(11.0).dim()).align_x(Align::End).width(Length::Fixed(width))
    };
    let mut types = vec![table_row(
        space(),
        58.0,
        None,
        vec![
            small_dim("tracks", 62.0),
            small_dim("share", 52.0),
            small_dim("size", 74.0),
            small_dim("time", 92.0),
            small_dim("typical", 84.0),
        ],
    )];
    for r in &s.types {
        types.push(table_row(
            label(r.kind.clone()).size(13.0).weight(600),
            58.0,
            Some(r.tracks as f32 / s.tracks as f32),
            vec![
                figure(group(r.tracks), 62.0),
                figure(stats::share(r.tracks, s.tracks), 52.0),
                figure(stats::bytes(r.bytes), 74.0),
                figure(stats::spoken(r.millis), 92.0),
                figure(if r.bitrate > 0 { format!("{} kbps", r.bitrate) } else { "—".into() }, 84.0),
            ],
        ));
    }
    out.push(section("File types", types));
    if !s.lossy.is_empty() {
        let lossy: usize = s.lossy.iter().map(|b| b.tracks).sum();
        let lossless: usize = s.lossless.iter().map(|b| b.tracks).sum();
        let silent = s.tracks.saturating_sub(lossy + lossless);
        let mut words = format!(
            "The {} lossy tracks, by the rate each file reports for itself in kbps. For a variable-rate file that is its average. ",
            group(lossy)
        );
        if silent > 0 {
            words += &if silent == 1 {
                "One track reports no rate and is left out. ".to_string()
            } else {
                format!("{} tracks report no rate and are left out. ", group(silent))
            };
        }
        words += "“Typical” above is the middle track of its type, not the mean, so a few low-rate files do not drag it down.";
        let mut rows = vec![label(words).size(12.0).dim().wrap().width(Length::FILL)];
        for b in &s.lossy {
            rows.push(table_row(
                label(b.label.clone()).size(13.0),
                120.0,
                Some(b.tracks as f32 / lossy as f32),
                vec![figure(group(b.tracks), 62.0), figure(stats::share(b.tracks, lossy), 52.0)],
            ));
        }
        out.push(section("Bitrates", rows));
    }
    if !s.lossless.is_empty() {
        let lossless: usize = s.lossless.iter().map(|b| b.tracks).sum();
        let rows = s
            .lossless
            .iter()
            .map(|b| {
                table_row(
                    label(b.label.clone()).size(13.0),
                    120.0,
                    Some(b.tracks as f32 / lossless as f32),
                    vec![figure(group(b.tracks), 62.0), figure(stats::share(b.tracks, lossless), 52.0)],
                )
            })
            .collect();
        out.push(section("Lossless", rows));
    }
    let n = |count: usize, one: &str, many: &str| format!("{} {}", group(count), if count == 1 { one } else { many });
    let art_line = |words: String, query: Option<&str>| -> Element<Msg> {
        let mut v = vec![label(words).size(13.0)];
        if let Some(q) = query {
            v.push(
                button(label("show on the wall").size(13.0).color(ink))
                    .look(ButtonLook::Plain)
                    .padding(Padding::all(0.0))
                    .on_press(Msg::Search(q.to_string()))
                    .name(format!("Show on the wall: {q}")),
            );
        }
        row(v).spacing(10.0).align(Align::Center)
    };
    let mut art = vec![art_line(
        if s.embedded == 0 {
            "No album carries its cover inside the files".into()
        } else {
            n(s.embedded, "album carries its", "albums carry their") + " cover inside the files"
        },
        None,
    )];
    if s.sidecar > 0 {
        art.push(art_line(n(s.sidecar, "album uses", "albums use") + " a cover file beside the tracks", None));
    }
    art.push(if s.missing == 0 {
        art_line("No album is missing a cover".into(), None)
    } else {
        art_line(n(s.missing, "album has", "albums have") + " no cover at all", Some("art:missing"))
    });
    if s.small > 0 {
        art.push(art_line(
            n(s.small, "album has", "albums have") + &format!(" a cover smaller than {} px", stats::SMALL_COVER),
            Some("art:small"),
        ));
    }
    out.push(section("Cover art", art));
    column(out).spacing(10.0).width(Length::FILL)
}

fn keys_page() -> Sections<Msg> {
    let rows = |list: &[(&str, &str)]| -> Vec<Element<Msg>> {
        list.iter()
            .map(|(keys, does)| {
                row(vec![
                    label(keys.to_string()).size(13.0).width(Length::Fixed(160.0)),
                    label(does.to_string()).size(13.0).wrap().width(Length::FILL),
                ])
                .width(Length::FILL)
            })
            .collect()
    };
    let mut v = Sections::headed("Keys", Vec::new());
    for line in rows(&[
        ("Space", "Play or pause."),
        ("Ctrl+→   Ctrl+←", "Next track, previous track."),
        ("Shift+→   Shift+←", "Forward or back ten seconds."),
        ("Ctrl+F   or   /", "Go to the search box."),
        ("Esc", "Back out of the tracks; or leave full screen; or clear the search; or fold the open album."),
        ("Ctrl+L", "Go to the album that is playing, and open it."),
        ("F11", "Full screen, and back."),
        ("Ctrl+,", "Settings."),
    ]) {
        v.push(line);
    }
    v.push(note(
        "The arrow keys move from cover to cover; Page Up and Page Down by a screen, Home and End to either end. Enter opens an album, ↓ from the open one goes into its tracks, Enter plays one and Esc comes back out. From the search box, ↓ goes to the first album found. How loud is the dock's mixer's: AlbumWall plays at full level, untouched.",
    ));
    v.heading("Searching");
    v.push(note(
        "Type part of an artist's name or an album's title and the wall narrows as you type. Three searches look at the cover art instead:",
    ));
    for line in rows(&[
        ("art:missing", "Albums with no cover at all."),
        ("art:small", "Albums whose cover is smaller than 300 pixels."),
        ("art:nonsquare", "Albums whose cover is not square."),
    ]) {
        v.push(line);
    }
    v.push(note(
        "Covers are never fetched from the internet. Better art belongs in the files themselves, put there with a tagger; these searches say which albums to look at.",
    ));
    v
}

/// A plain word for a hue, in degrees (PrefsWindow.HueName).
fn hue_name(hue: f64) -> &'static str {
    match hue.rem_euclid(360.0) {
        h if h < 15.0 => "red",
        h if h < 45.0 => "orange",
        h if h < 70.0 => "yellow",
        h if h < 160.0 => "green",
        h if h < 200.0 => "teal",
        h if h < 255.0 => "blue",
        h if h < 290.0 => "violet",
        h if h < 335.0 => "pink",
        _ => "red",
    }
}

/// What each way of setting the bars apart does (PrefsWindow.AboutBars).
fn about_bars(name: &str) -> &'static str {
    match name {
        "recede" => "The bars sink below the wall and lose their color, so the wall is the lit thing in the room.",
        "lift" => "The bars rise as a neutral panel, like a toolbar laid over the wall.",
        "ink" => "Near-black and fully neutral: the most separation, and the wall floats.",
        "warm" => "The bars keep your library's warmth, pushed well apart from the wall in lightness.",
        _ => "",
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// 4581 as "4,581".
pub fn group(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Seconds since 1970 as "Nov 26, 6:05 PM", local time (the Avalonia
/// app's "d MMM, HH:mm" in American form).
fn when_words(secs: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let Some(l) = vergence_widgets::files::local(secs) else { return "an earlier read".into() };
    let (h, half) = match l.hour {
        0 => (12, "AM"),
        1..=11 => (l.hour, "AM"),
        12 => (12, "PM"),
        _ => (l.hour - 12, "PM"),
    };
    format!("{} {}, {h}:{:02} {half}", MONTHS[l.month.clamp(0, 11) as usize], l.mday, l.min)
}

impl Pages {
    fn update(&mut self, m: Msg, window: &mut Window) {
        let s = self.settings.clone();
        match m {
            Msg::Resume(b) => self.write(Settings { resume: b, ..s }),
            Msg::AutoPlay(b) => self.write(Settings { auto_play: b, ..s }),
            Msg::After(a) => self.write(Settings { after: a, ..s }),
            Msg::Gain(g) => self.write(Settings { gain: Some(g), ..s }),
            Msg::MetersAfterGain(b) => self.write(Settings { meters_after_gain: b, ..s }),
            Msg::Meters(b) => self.write(Settings { meters: b, ..s }),
            Msg::PeakHold(b) => self.write(Settings { peak_hold: b, ..s }),
            Msg::Bars(i) => self.write(Settings { bars: i.min(colors::CHROMES.len() - 1), ..s }),
            Msg::Light(v) | Msg::Tint(v) => {
                let (mut light, mut tint) = self.held.unwrap_or((s.light, s.tint));
                if matches!(m, Msg::Light(_)) {
                    light = v.round().clamp(colors::MIN_LIGHT as f32, colors::MAX_LIGHT as f32) as u32;
                } else {
                    tint = v.round().clamp(0.0, colors::MAX_TINT as f32) as u32;
                }
                self.held = Some((light, tint));
                // Shown on the wall as it moves; written when let go.
                let w = {
                    let mut l = self.link.borrow_mut();
                    l.preview = Some((light, tint));
                    l.wall.clone()
                };
                if let Some(w) = w {
                    w.wake();
                }
            }
            Msg::LetGo => {
                if let Some((light, tint)) = self.held.take() {
                    self.link.borrow_mut().preview = None;
                    self.write(Settings { light, tint, ..s });
                }
            }
            Msg::Defaults => {
                let d = Settings::default();
                self.write(Settings {
                    light: d.light,
                    tint: d.tint,
                    bars: d.bars,
                    meters: d.meters,
                    meter: d.meter,
                    peak_hold: d.peak_hold,
                    ..s
                });
            }
            Msg::Select(folder) => self.link.borrow_mut().selected = Some(folder),
            Msg::SwitchTo(i) => {
                let folder = self.link.borrow().libraries.get(i).map(|l| l.folder.clone());
                self.link.borrow_mut().selected = folder;
                Link::ask(&self.link, Ask::SwitchTo(i));
            }
            Msg::LibrarySettings(i) => {
                let folder = self.link.borrow().libraries.get(i).map(|l| l.folder.clone());
                let already = {
                    let mut l = self.link.borrow_mut();
                    l.selected = folder;
                    let was = l.lib_open.is_some();
                    l.lib_open = Some(i);
                    was
                };
                if already {
                    self.link.borrow().tell_windows();
                } else {
                    window.open_window(vergence_widgets::window(LibrarySettings::new(self.link.clone(), &self.app_id)));
                }
            }
            Msg::AddFolder => Link::ask(&self.link, Ask::AddFolder),
            Msg::AddServer => window.open_window(vergence_widgets::window(crate::serverwin::ServerWindow::new(
                self.link.clone(),
                &self.app_id,
            ))),
            Msg::Search(q) => Link::ask(&self.link, Ask::Search(q)),
        }
    }
}

/// [`Pages`] as the toolkit's settings window draws them.
struct AlbumPages(RefCell<Pages>);

impl Drawn for AlbumPages {
    type Msg = Msg;

    fn page_names(&self) -> Vec<String> {
        Page::ALL.iter().map(|p| p.name().to_string()).collect()
    }

    fn page(&self, page: usize, t: &Theme) -> Sections<Msg> {
        match Page::ALL.get(page) {
            Some(&p) => self.0.borrow().page(p, t),
            None => Sections(Vec::new()),
        }
    }

    fn update(&self, m: Msg, window: &mut Window) {
        self.0.borrow_mut().update(m, window);
    }

    /// The wall changed (a library read, the hue measured), or desktop.toml did.
    fn refresh(&self, _desktop: &str) {
        self.0.borrow_mut().reread();
    }

    fn waker(&self, waker: Waker) {
        self.0.borrow().link.borrow_mut().prefs = Some(waker);
    }

    fn page_asked(&self) -> Option<String> {
        self.0.borrow().link.borrow_mut().asked.take().map(|p| p.name().to_string())
    }
}

impl Drop for AlbumPages {
    fn drop(&mut self) {
        let p = self.0.borrow();
        let mut l = p.link.borrow_mut();
        l.open = false;
        l.prefs = None;
        l.preview = None;
    }
}

/// One library's settings (LibrarySettingsWindow.cs, milestone 1's part):
/// its name, its folder, reading it again, forgetting it.
pub struct LibrarySettings {
    link: Shared,
    app_id: String,
    desktop: String,
    /// The name as typed, until it is kept.
    name: Option<String>,
}

#[derive(Debug, Clone)]
pub enum LibMsg {
    Name(String),
    KeepName,
    Rescan,
    Forget,
    Close,
}

impl LibrarySettings {
    fn new(link: Shared, app_id: &str) -> LibrarySettings {
        let desktop = vergence_widgets::prefs::desktop_path()
            .map(|p| vergence_config::effective_text_with(Some(&p)))
            .unwrap_or_default();
        LibrarySettings { link, app_id: app_id.into(), desktop, name: None }
    }

    fn library(&self) -> Option<(usize, Line, bool)> {
        let l = self.link.borrow();
        let i = l.lib_open?;
        l.libraries.get(i).map(|x| (i, x.clone(), i == l.current))
    }
}

impl Program for LibrarySettings {
    type Message = LibMsg;

    fn title(&self) -> String {
        match self.library() {
            Some((_, l, _)) => format!("{}: settings", l.name),
            None => "Library settings".into(),
        }
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    fn role(&self) -> String {
        "library".into()
    }

    /// A library's name is not prose: no spelling marks under it.
    fn theme(&self) -> Theme {
        Theme { spell: false, ..sheet_theme(&self.desktop) }
    }

    fn bar_style(&self) -> Option<vergence_ui::BarStyle> {
        sheet_bar(&self.desktop)
    }

    fn view(&self, t: &Theme) -> Element<LibMsg> {
        let Some((_, lib, on_wall)) = self.library() else {
            return panel(note("This library has been forgotten."))
                .padding(20.0)
                .width(Length::FILL)
                .height(Length::FILL);
        };
        let (reading, rescanned) = {
            let l = self.link.borrow();
            (l.reading && on_wall, l.rescanned.clone())
        };
        let typed = self.name.clone().unwrap_or_else(|| lib.name.clone());
        let mut v = vec![
            label(if on_wall { format!("{}  — on the wall", lib.name) } else { lib.name.clone() })
                .size(18.0)
                .weight(600),
            row(vec![
                label("Name").size(13.0),
                field(typed, LibMsg::Name).on_submit(LibMsg::KeepName).width(Length::FILL).name("Name"),
            ])
            .spacing(10.0)
            .align(Align::Center)
            .width(Length::FILL),
            panel(
                label(lib.server.clone().unwrap_or_else(|| lib.folder.to_string_lossy().into_owned()))
                    .size(12.0)
                    .wrap()
                    .width(Length::FILL),
            )
            .color(t.card)
            .edge(t.line, 1.0)
            .radius(4.0)
            .padding(Padding::hv(6.0, 10.0))
            .width(Length::FILL),
            note(if lib.server.is_some() {
                "The albums are the server's, and so is the art. The files are played as they are, and nothing on the server is changed. Its album list and covers are kept on this computer so the wall opens at once."
            } else {
                "Everything under this folder is scanned. Album art is taken from the tags, or from a cover file beside the tracks if there is none."
            }),
        ];
        if on_wall {
            v.push(row(vec![
                panel_button(if reading { "Reading…" } else { "Rescan" }).on_press_if(!reading, LibMsg::Rescan),
            ]));
            v.push(note(
                "Reads every track again. Only needed if a tag edit hasn't shown up: files that look unchanged are not read again. Keep listening.",
            ));
            if let Some(r) = rescanned.filter(|_| !reading) {
                v.push(note(r));
            }
        } else {
            v.push(note("It can be read again once it is on the wall: Switch to, in Settings."));
        }
        v.push(panel(space().height(Length::Fixed(1.0))).color(t.line).width(Length::FILL).height(Length::Fixed(1.0)));
        v.push(row(vec![panel_button("Forget this library").on_press(LibMsg::Forget)]));
        v.push(note(if lib.server.is_some() {
            "Removes it from the list, with its sign-in and the covers kept here. Nothing on the server is touched."
        } else {
            "Removes it from the list. Nothing on disk is touched."
        }));
        v.push(
            row(vec![
                space().width(Length::FILL),
                button(label("Close").size(13.0))
                    .look(ButtonLook::Accent)
                    .padding(Padding::hv(5.0, 14.0))
                    .on_press(LibMsg::Close),
            ])
            .width(Length::FILL),
        );
        panel(column(v).spacing(12.0).width(Length::FILL))
            .color(t.page)
            .radius(0.0)
            .padding(Padding::hv(20.0, 22.0))
            .width(Length::FILL)
            .height(Length::FILL)
    }

    fn update(&mut self, m: LibMsg, window: &mut Window) {
        let Some((i, lib, _)) = self.library() else {
            window.close();
            return;
        };
        match m {
            LibMsg::Name(t) => self.name = Some(t),
            LibMsg::KeepName => {
                if let Some(n) = self.name.take() {
                    let n = n.trim().replace(['\t', '\n'], " ");
                    if !n.is_empty() && n != lib.name {
                        Link::ask(&self.link, Ask::Rename(i, n));
                    }
                }
            }
            LibMsg::Rescan => {
                self.link.borrow_mut().rescanned = None;
                Link::ask(&self.link, Ask::Rescan);
            }
            LibMsg::Forget => {
                self.link.borrow_mut().lib_open = None;
                Link::ask(&self.link, Ask::Forget(i));
                window.close();
            }
            LibMsg::Close => {
                self.update(LibMsg::KeepName, window);
                window.close();
            }
        }
        window.redraw();
    }

    fn waker(&mut self, waker: Waker) {
        self.link.borrow_mut().lib = Some(waker);
    }

    fn woken(&mut self, _window: &mut Window) -> bool {
        true
    }

    fn close_asked(&mut self, window: &mut Window) -> bool {
        // A name typed and not yet kept is kept as the window closes.
        if let Some((i, lib, _)) = self.library()
            && let Some(n) = self.name.take()
        {
            let n = n.trim().replace(['\t', '\n'], " ");
            if !n.is_empty() && n != lib.name {
                Link::ask(&self.link, Ask::Rename(i, n));
            }
        }
        let _ = window;
        true
    }

    fn closed(&mut self) {
        let mut l = self.link.borrow_mut();
        l.lib_open = None;
        l.lib = None;
    }

    fn opening_size(&self) -> Option<(u32, u32)> {
        Some((560, 460))
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: false,
            min: (460.0, 360.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            glass: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hue_words() {
        assert_eq!(hue_name(11.0), "red");
        assert_eq!(hue_name(22.0), "orange");
        assert_eq!(hue_name(220.0), "blue");
        assert_eq!(hue_name(-10.0), "red");
    }

    #[test]
    fn every_bars_choice_is_explained() {
        for c in colors::CHROMES {
            assert!(!about_bars(c.name).is_empty(), "{}", c.name);
        }
    }

    #[test]
    fn written_keys_are_the_sections() {
        // The window writes only [albumwall].
        let s = Settings { light: 30, ..Settings::default() };
        let text = s.write_into("");
        assert!(text.starts_with(vergence_albumwall::settings::SECTION));
    }
}
