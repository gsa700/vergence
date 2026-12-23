//! Properties (the Avalonia app's PropertiesWindow): what an album or a
//! track is, from its right-click menu. In the form of FileView's
//! Properties: a window of its own with tabs, labelled facts on a card.
//!
//! - **An album**: Album (year, tracks, length, format, size, library,
//!   folders), Sleeve (the front and back pictures, which file each is,
//!   their sizes), and Rip when a ripper's log lies beside it (whipper's
//!   and Deadwax's say how it went in the same words).
//! - **A track**: Track (its place, length, format, size, file), Tags
//!   (every tag the file holds, read in Hymie's confined helper as every
//!   tag is), and Lyrics (shown, never changed here: Edit in Marginal… is
//!   under them). The arrows step to the tracks either side of it, on the
//!   same tab: lyrics are read a song after a song.
//! - **A server's song**: what the library knows, and its lyrics as the
//!   server has them; its file is not on this computer to be read.
//!
//! One window: asking for another album's or track's fills it again where
//! it stands. What a file says is read on a worker when asked for and
//! forgotten when the window closes; nothing here writes.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vergence_albumwall::covers::{self, Covers};
use vergence_albumwall::itemmenu::{self, Target};
use vergence_albumwall::library::{Album, Art};
use vergence_albumwall::{lyrics, panel as wallpanel};
use vergence_widgets::files::size_words;
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Theme, Waker, Window, button, column, label, panel,
    picture, row, scroll, space,
};

/// What the window is asked to show.
#[derive(Clone)]
pub struct Ask {
    pub album: Album,
    pub target: Target,
    /// The library's name.
    pub library: String,
}

/// Between the main window and this one: what to show next, and how to
/// wake it; whether it is open.
#[derive(Default)]
pub struct Shared {
    pub ask: Option<Ask>,
    pub waker: Option<Waker>,
    pub open: bool,
}

pub type Link = Rc<RefCell<Shared>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Album,
    Sleeve,
    Rip,
    Track,
    Tags,
    Lyrics,
}

impl Page {
    fn word(self) -> &'static str {
        match self {
            Page::Album => "Album",
            Page::Sleeve => "Sleeve",
            Page::Rip => "Rip",
            Page::Track => "Track",
            Page::Tags => "Tags",
            Page::Lyrics => "Lyrics",
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Page(Page),
    /// To the track before (-1) or after (1) in the album.
    Step(i32),
    Marginal,
}

/// What a worker read: a track's format and tags, its lyrics, or an album's
/// rip log; the ask it answers (a later ask's reading wins).
#[derive(Debug, Clone, Default)]
struct Reading {
    ask: u64,
    /// The worker has answered.
    done: bool,
    audio: Vec<(String, String)>,
    tags: Vec<(String, String)>,
    /// Why the tags could not be read, or why there are none to read.
    tags_note: Option<String>,
    lyrics: Option<String>,
    rip: Vec<(String, String)>,
}

/// The facts' text, and the lyrics', to be read across a room.
const TEXT: f32 = 14.0;
const LYRICS_TEXT: f32 = 17.0;
/// The size it opens at the first time.
const OPENS: (u32, u32) = (660, 740);
/// Around the card, and inside it.
const MARGIN: f32 = 14.0;
const CARD: f32 = 20.0;
/// Between a fact's name and what it says.
const GAP: f32 = 18.0;
/// The names' column at its widest: a longer name is cut.
const NAMES_MOST: f32 = 280.0;
/// The front, beside the title.
const THUMB: f32 = 72.0;
/// The pictures on the Sleeve tab: no smaller than this, and what the
/// window's height needs for all that is not them.
const PICTURE_LEAST: f32 = 120.0;
const AROUND_PICTURES: f32 = 300.0;
const BETWEEN_PICTURES: f32 = 18.0;
/// Looked for again while a cover is being decoded.
const COVER_POLL: Duration = Duration::from_millis(250);
const COVER_TIMER: u64 = 1;
/// The longest tag value shown whole.
const VALUE_MOST: usize = 400;

pub struct PropsWindow {
    link: Link,
    covers: Option<Arc<Covers>>,
    theme: Theme,
    ask: Ask,
    page: Page,
    asked: u64,
    read: Arc<Mutex<Option<Reading>>>,
    shown: Reading,
    waker: Option<Waker>,
    /// The window's size now, in points.
    size: (f32, f32),
}

impl PropsWindow {
    pub fn new(link: Link, ask: Ask, covers: Option<Arc<Covers>>, theme: Theme) -> PropsWindow {
        link.borrow_mut().open = true;
        let page = first_page(ask.target);
        PropsWindow {
            link,
            covers,
            theme,
            ask,
            page,
            asked: 0,
            read: Arc::default(),
            shown: Reading::default(),
            waker: None,
            size: (OPENS.0 as f32, OPENS.1 as f32),
        }
    }

    /// The card's width inside.
    fn inside(&self) -> f32 {
        self.size.0 - 2.0 * (MARGIN + CARD)
    }

    /// The Sleeve tab's pictures: two fill the card's width, both whole in
    /// the window's height.
    fn picture_size(&self) -> f32 {
        ((self.inside() - BETWEEN_PICTURES) / 2.0).min(self.size.1 - AROUND_PICTURES).max(PICTURE_LEAST).floor()
    }

    /// The thing's own words: its title, and who and where.
    fn heading(&self) -> (String, String) {
        let a = &self.ask.album;
        match self.ask.target {
            Target::Track(_, t) => match a.tracks.get(t) {
                Some(t) => (t.title.clone(), format!("{}  ·  {}", t.artist, a.title)),
                None => (a.title.clone(), a.album_artist.clone()),
            },
            Target::Album(_) => (a.title.clone(), a.album_artist.clone()),
        }
    }

    /// Reads what the files say, on a worker.
    fn read(&mut self) {
        self.asked += 1;
        self.shown = Reading { ask: self.asked, ..Reading::default() };
        let (Some(waker), ask, n, out) = (self.waker.clone(), self.ask.clone(), self.asked, self.read.clone()) else {
            return;
        };
        let _ = std::thread::Builder::new().name("properties".into()).spawn(move || {
            let r = reading(&ask, n);
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            waker.wake();
        });
    }

    fn pages(&self) -> Vec<Page> {
        match self.ask.target {
            Target::Album(_) if self.shown.rip.is_empty() => vec![Page::Album, Page::Sleeve],
            Target::Album(_) => vec![Page::Album, Page::Sleeve, Page::Rip],
            Target::Track(..) => vec![Page::Track, Page::Tags, Page::Lyrics],
        }
    }

    /// About as many characters of a path as fit beside names as wide as
    /// `name`: labels break lines only at spaces, and a path has few.
    fn path_line(&self, name: &str) -> usize {
        let room = self.inside() - names_width([name], self.theme.text_factor) - GAP;
        ((room / (TEXT * 0.56 * self.theme.text_factor)) as usize).max(20)
    }

    fn album_facts(&self) -> Vec<(String, String)> {
        let a = &self.ask.album;
        let server = a.tracks.first().is_some_and(|t| itemmenu::on_server(&t.path));
        let mut out = Vec::new();
        let mut put = |k: &str, v: String| {
            if !v.trim().is_empty() {
                out.push((k.to_string(), v));
            }
        };
        put("Year", if a.year > 0 { a.year.to_string() } else { String::new() });
        let discs = a.discs();
        put(
            "Tracks",
            if discs > 1 { format!("{} on {discs} discs", a.tracks.len()) } else { a.tracks.len().to_string() },
        );
        put("Length", wallpanel::duration(a.millis()));
        put("Format", format_of(a));
        let bytes: u64 = a.tracks.iter().map(|t| t.size).sum();
        put("Size", if bytes > 0 { size_words(bytes) } else { String::new() });
        put("Library", self.ask.library.clone());
        let folders = if server {
            "On a server: there is no folder on this computer".to_string()
        } else {
            a.folders.iter().map(|f| path_lines(f, self.path_line("Folders"))).collect::<Vec<_>>().join("\n")
        };
        put(if a.folders.len() > 1 { "Folders" } else { "Folder" }, folders);
        out
    }

    fn track_facts(&self) -> Vec<(String, String)> {
        let a = &self.ask.album;
        let Target::Track(_, i) = self.ask.target else { return Vec::new() };
        let Some(t) = a.tracks.get(i) else { return Vec::new() };
        let mut out = Vec::new();
        let place = if a.discs() > 1 { format!("{}, disc {}", t.number, t.disc) } else { t.number.to_string() };
        if t.number > 0 {
            out.push(("Track".to_string(), place));
        }
        out.push(("Length".to_string(), wallpanel::duration(t.millis)));
        out.extend(self.shown.audio.iter().cloned());
        if self.shown.audio.is_empty() {
            out.push(("Format".to_string(), track_format(t.rate, t.bits, 0, t.bitrate, &t.path)));
        }
        if t.size > 0 {
            out.push(("Size".to_string(), size_words(t.size)));
        }
        out.push((
            "File".to_string(),
            if itemmenu::on_server(&t.path) {
                "On a server: there is no file on this computer".to_string()
            } else {
                path_lines(&t.path, self.path_line("Sample rate"))
            },
        ));
        out
    }

    /// A picture `side` points wide, decoded by the wall's covers (asked
    /// for, and looked for again shortly, if not decoded yet: the small one
    /// stands in for it).
    fn art(&self, art: &Art, side: f32, waiting: &mut bool) -> Element<Msg> {
        let key = |side: f32| covers::Key::of(art, covers::bucket(side * 2.0));
        let shown = self.covers.as_ref().and_then(|c| {
            c.get(&key(side)).or_else(|| {
                *waiting |= !c.failed(&key(side));
                c.get(&key(THUMB))
            })
        });
        match shown {
            Some(c) => picture(c.image).radius(4.0),
            None => panel(space()).color(self.theme.card).radius(4.0),
        }
        .width(Length::Fixed(side))
        .height(Length::Fixed(side))
    }

    /// One of the sleeve's pictures, its name under it.
    fn sleeve_picture(&self, art: &Art, caption: &str, waiting: &mut bool) -> Element<Msg> {
        column(vec![self.art(art, self.picture_size(), waiting), label(caption.to_string()).size(13.0).dim()])
            .spacing(6.0)
            .align(Align::Center)
    }

    fn sleeve(&self) -> (Vec<Element<Msg>>, bool) {
        let a = &self.ask.album;
        let server = a.tracks.first().is_some_and(|t| itemmenu::on_server(&t.path));
        let mut waiting = false;
        let mut pictures = Vec::new();
        if let Some(f) = &a.front {
            pictures.push(self.sleeve_picture(f, "Front", &mut waiting));
        }
        if let Some(b) = &a.back {
            pictures.push(self.sleeve_picture(b, "Back", &mut waiting));
        }
        let describe = |art: Option<&Art>| match art {
            None => "none".to_string(),
            Some(art) => {
                let what = if server {
                    "kept from the server".to_string()
                } else if art.embedded {
                    "inside the tracks".to_string()
                } else {
                    art.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                };
                let mut parts = vec![what];
                if art.width > 0 {
                    parts.push(format!("{} × {}", art.width, art.height));
                }
                if art.size > 0 && !art.embedded {
                    parts.push(size_words(art.size));
                }
                parts.join(", ")
            }
        };
        let mut out = Vec::new();
        if !pictures.is_empty() {
            out.push(row(pictures).spacing(BETWEEN_PICTURES));
            out.push(space().height(Length::Fixed(4.0)));
        }
        let mut files = vec![("Front".to_string(), describe(a.front.as_ref()))];
        if !server {
            files.push(("Back".to_string(), describe(a.back.as_ref())));
        }
        out.extend(facts(files, self.theme.text_factor));
        (out, waiting)
    }

    /// Edit in Marginal…, or why it cannot be (the menu's own words).
    fn marginal_button(&self) -> Element<Msg> {
        let lines = itemmenu::lines(&self.ask.album, self.ask.target, itemmenu::installed(itemmenu::MARGINAL));
        let Some(line) = lines.into_iter().find(|l| l.action == itemmenu::Action::Marginal) else {
            return space();
        };
        let b = button(label(line.label).size(13.0)).padding(Padding::hv(4.0, 12.0));
        if line.enabled { b.on_press(Msg::Marginal) } else { b }
    }

    fn body(&self) -> (Vec<Element<Msg>>, bool) {
        let rows = |list: Vec<(String, String)>| facts(list, self.theme.text_factor);
        match self.page {
            Page::Album => (rows(self.album_facts()), false),
            Page::Sleeve => self.sleeve(),
            Page::Rip => (rows(self.shown.rip.clone()), false),
            Page::Track => (rows(self.track_facts()), false),
            Page::Tags => {
                let mut out = rows(self.shown.tags.clone());
                if let Some(n) = &self.shown.tags_note {
                    out.push(label(n.clone()).size(TEXT).dim().wrap().width(Length::FILL));
                } else if !self.shown.done {
                    out.push(label("Reading…").size(TEXT).dim());
                }
                (out, false)
            }
            Page::Lyrics => {
                let words = match &self.shown.lyrics {
                    Some(l) => verse(l),
                    None if self.shown.done => vec![label("None.").size(TEXT).dim()],
                    None => vec![label("Reading…").size(TEXT).dim()],
                };
                (words, false)
            }
        }
    }
}

fn first_page(t: Target) -> Page {
    match t {
        Target::Album(_) => Page::Album,
        Target::Track(..) => Page::Track,
    }
}

/// Facts, a line each: its name, and what it says beside it. The names'
/// column is as wide as the longest: a file's tags have long ones.
fn facts(list: Vec<(String, String)>, text: f32) -> Vec<Element<Msg>> {
    let names = names_width(list.iter().map(|(k, _)| k.as_str()), text);
    list.into_iter()
        .map(|(what, value)| {
            row(vec![
                label(what).size(TEXT).dim().elide().width(Length::Fixed(names)),
                label(value).size(TEXT).wrap().width(Length::FILL),
            ])
            .spacing(GAP)
            .width(Length::FILL)
        })
        .collect()
}

/// About the width of the longest of `names`, never less than it is: a
/// program has no fonts to measure with before its view is laid out.
fn names_width<'a>(names: impl IntoIterator<Item = &'a str>, text: f32) -> f32 {
    let wide = |c: char| match c {
        'i' | 'l' | 'j' | 'I' | ' ' | '.' | ':' => 0.36,
        'm' | 'w' | 'M' | 'W' => 0.95,
        c if c.is_uppercase() || !c.is_ascii() => 0.72,
        _ => 0.62,
    };
    let longest = names.into_iter().map(|n| n.chars().map(wide).sum::<f32>()).fold(0.0, f32::max);
    (longest * TEXT * text).min(NAMES_MOST).ceil()
}

/// Lyrics, a label a line, the lines well apart.
fn verse(words: &str) -> Vec<Element<Msg>> {
    words
        .lines()
        .map(|l| match l.trim() {
            "" => space().height(Length::Fixed(LYRICS_TEXT)),
            _ => label(l.to_string()).size(LYRICS_TEXT).wrap().width(Length::FILL),
        })
        .collect()
}

/// "FLAC, 16 bit, 44.1 kHz, 2 channels, 1,411 kbps".
fn track_format(rate: u32, bits: u16, channels: u16, kbps: u32, path: &Path) -> String {
    let kind = path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
    let mut parts = vec![kind];
    if bits > 0 {
        parts.push(format!("{bits} bit"));
    }
    if rate > 0 {
        parts.push(format!("{} kHz", (rate as f64 / 100.0).round() / 10.0));
    }
    if channels > 0 {
        parts.push(if channels == 1 { "mono".to_string() } else { format!("{channels} channels") });
    }
    if kbps > 0 {
        parts.push(format!("{} kbps", grouped(kbps as u64)));
    }
    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// An album's kinds and resolutions: "FLAC · 16/44.1 kHz".
fn format_of(a: &Album) -> String {
    let mut kinds: Vec<String> =
        a.tracks.iter().filter_map(|t| t.path.extension().map(|e| e.to_string_lossy().to_uppercase())).collect();
    kinds.dedup();
    kinds.sort();
    kinds.dedup();
    let mut res: Vec<String> = a
        .tracks
        .iter()
        .filter(|t| t.rate > 0)
        .map(|t| {
            let khz = (t.rate as f64 / 100.0).round() / 10.0;
            if t.bits > 0 { format!("{}/{khz} kHz", t.bits) } else { format!("{khz} kHz") }
        })
        .collect();
    res.sort();
    res.dedup();
    [kinds.join(", "), res.join(", ")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn grouped(n: u64) -> String {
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

/// What the files say for `ask` (on a worker).
fn reading(ask: &Ask, n: u64) -> Reading {
    let mut r = Reading { ask: n, done: true, ..Reading::default() };
    match ask.target {
        Target::Album(_) => {
            if !ask.album.tracks.first().is_some_and(|t| itemmenu::on_server(&t.path)) {
                r.rip = rip_log(&ask.album.folders);
            }
        }
        Target::Track(_, i) => {
            let Some(t) = ask.album.tracks.get(i) else { return r };
            if itemmenu::on_server(&t.path) {
                r.tags_note = Some("This song is on a server: its tags are the server's, not read here.".into());
                r.lyrics = vergence_albumwall::subsonic::song_lyrics(&t.path, crate::tls()).map(|l| words(&l));
                return r;
            }
            match vergence_hymie::helper::Scanner::new().and_then(|mut s| s.facts(&t.path)) {
                Ok(f) => {
                    r.audio.push(("Format".into(), track_format(f.rate, f.bits, f.channels, t.bitrate, &t.path)));
                    let mut tags: Vec<(String, String)> = f
                        .tags
                        .values
                        .iter()
                        .filter(|(k, _)| !matches!(k.as_str(), "LYRICS" | "UNSYNCEDLYRICS"))
                        .map(|(k, v)| (k.clone(), shortened(v)))
                        .collect();
                    tags.sort();
                    if tags.is_empty() {
                        r.tags_note = Some("None.".into());
                    }
                    r.tags = tags;
                }
                Err(e) => r.tags_note = Some(format!("The file could not be read: {e}")),
            }
            r.lyrics = lyrics::Lyrics::for_file(&t.path).map(|l| words(&l));
        }
    }
    r
}

/// Lyrics as read: their lines, without their times.
fn words(l: &lyrics::Lyrics) -> String {
    l.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// A path in lines of about `most` characters, each broken after a "/".
fn path_lines(p: &Path, most: usize) -> String {
    let text = p.to_string_lossy();
    let mut out = String::new();
    let mut line = 0;
    for (i, part) in text.split_inclusive('/').enumerate() {
        let n = part.chars().count();
        if i > 0 && line > 0 && line + n > most {
            out.push('\n');
            line = 0;
        }
        out.push_str(part);
        line += n;
    }
    out
}

fn shortened(v: &str) -> String {
    if v.chars().count() <= VALUE_MOST {
        return v.to_string();
    }
    let cut: String = v.chars().take(VALUE_MOST).collect();
    format!("{cut}…")
}

/// What a ripper's log beside the album concluded: whipper's and Deadwax's
/// say how it went in the same words. The first few logs, small ones.
fn rip_log(folders: &std::collections::BTreeSet<PathBuf>) -> Vec<(String, String)> {
    const KEYS: [(&str, &str); 3] =
        [("Log created by:", "Ripped with"), ("AccurateRip summary:", "AccurateRip"), ("Health status:", "Health")];
    let mut out = Vec::new();
    let logs = folders
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|it| it.flatten().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("log")))
        .take(4);
    for log in logs {
        if std::fs::metadata(&log).map_or(true, |m| m.len() > 4 << 20) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&log) else { continue };
        for line in String::from_utf8_lossy(&bytes).lines() {
            let text = line.trim();
            for (key, label) in KEYS {
                if let Some(rest) = text.strip_prefix(key) {
                    out.push((label.to_string(), rest.trim().to_string()));
                }
            }
        }
    }
    out
}

impl Program for PropsWindow {
    type Message = Msg;

    fn title(&self) -> String {
        format!("{} Properties", self.heading().0)
    }

    fn app_id(&self) -> String {
        crate::APP_ID.into()
    }

    fn theme(&self) -> Theme {
        Theme { spell: false, ..self.theme.clone() }
    }

    fn opening_size(&self) -> Option<(u32, u32)> {
        Some(OPENS)
    }

    fn resized(&mut self, width: f32, height: f32) {
        if width > 0.0 && height > 0.0 && (width, height) != self.size {
            self.size = (width, height);
            // The Sleeve tab's pictures at the new size, which only a wake can wait for.
            if self.page == Page::Sleeve
                && let Some(w) = &self.waker
            {
                w.wake();
            }
        }
    }

    /// Alt+Left and Alt+Right: the tracks either side.
    fn key_first(&mut self, input: &Input, window: &mut Window) -> Option<bool> {
        let Input::Key { sym, pressed: true, composing: false, modifiers: m, .. } = *input else { return None };
        if !m.alt || m.ctrl || m.shift || m.logo {
            return None;
        }
        match sym {
            vergence_ui::sym::LEFT => self.step(-1, window),
            vergence_ui::sym::RIGHT => self.step(1, window),
            _ => return None,
        }
        Some(true)
    }

    /// Its own place in window memory, apart from the wall's. Not
    /// "properties": places kept under that are of a smaller window.
    fn role(&self) -> String {
        "facts".into()
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            alone: true,
            min: (460.0, 440.0),
            ..Default::default()
        }
    }

    fn waker(&mut self, waker: Waker) {
        self.link.borrow_mut().waker = Some(waker.clone());
        self.waker = Some(waker);
        self.read();
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        // Another album or track asked for: filled again, on the same kind of tab.
        let asked = self.link.borrow_mut().ask.take();
        if let Some(ask) = asked {
            let same_kind = matches!(
                (ask.target, self.ask.target),
                (Target::Album(_), Target::Album(_)) | (Target::Track(..), Target::Track(..))
            );
            self.ask = ask;
            if !same_kind || self.page == Page::Rip {
                self.page = first_page(self.ask.target);
            }
            self.read();
            window.set_title(&self.title());
            // Asked for again from the wall: brought to the front, where it is seen.
            window.activate();
        }
        if let Some(r) = self.read.lock().unwrap_or_else(|e| e.into_inner()).take()
            && r.ask == self.asked
        {
            self.shown = r;
        }
        self.cover_wait(window);
        true
    }

    fn timer(&mut self, id: u64, window: &mut Window) -> bool {
        if id != COVER_TIMER {
            return false;
        }
        self.cover_wait(window);
        true
    }

    fn closed(&mut self) {
        let mut l = self.link.borrow_mut();
        l.open = false;
        l.waker = None;
        l.ask = None;
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let (title, subtitle) = self.heading();
        let mut head = Vec::new();
        if let Some(f) = &self.ask.album.front {
            head.push(self.art(f, THUMB, &mut false));
        }
        head.push(
            column(vec![
                label(title).size(19.0).weight(600).wrap().width(Length::FILL),
                label(subtitle).size(TEXT).dim().wrap().width(Length::FILL),
            ])
            .spacing(3.0)
            .width(Length::FILL),
        );
        // A track's neighbors in the album, and where it stands among them.
        if let Target::Track(_, i) = self.ask.target {
            let n = self.ask.album.tracks.len();
            let arrow = |word: &str, m: Msg, on: bool| {
                let b = button(label(word.to_string()).size(18.0))
                    .look(ButtonLook::Custom { fill: Some(t.card), edge: Some((t.line, 1.0)), radius: 6.0 })
                    .padding(Padding { top: 1.0, bottom: 4.0, left: 11.0, right: 11.0 });
                (if on { b.on_press(m) } else { b }).name(if word == "‹" { "Previous track" } else { "Next track" })
            };
            head.push(
                row(vec![
                    arrow("‹", Msg::Step(-1), i > 0),
                    label(format!("{} of {n}", i + 1)).size(13.0).dim(),
                    arrow("›", Msg::Step(1), i + 1 < n),
                ])
                .spacing(9.0)
                .align(Align::Center),
            );
        }
        let pages = self.pages();
        let chosen = pages.iter().position(|p| *p == self.page).unwrap_or(0);
        let tabs = row(vec![
            vergence_widgets::toolbar::tabs(pages.iter().map(|p| (p.word(), Msg::Page(*p))).collect(), chosen, t),
            space().width(Length::FILL),
        ])
        .width(Length::FILL);
        let (body, _) = self.body();
        let mut held =
            vec![scroll(column(body).spacing(7.0).width(Length::FILL)).width(Length::FILL).height(Length::FILL)];
        // Under the lyrics however long they are: where they are written.
        if self.page == Page::Lyrics {
            held.push(
                row(vec![
                    self.marginal_button(),
                    label("Lyrics are written in Marginal, which can also find them with timing.")
                        .size(13.0)
                        .dim()
                        .wrap()
                        .width(Length::FILL),
                ])
                .spacing(12.0)
                .align(Align::Center)
                .width(Length::FILL),
            );
        }
        let card = panel(column(held).spacing(12.0).width(Length::FILL).height(Length::FILL))
            .color(t.card)
            .radius(8.0)
            .padding(CARD)
            .width(Length::FILL)
            .height(Length::FILL);
        panel(
            column(vec![row(head).spacing(16.0).align(Align::Center).width(Length::FILL), tabs, card])
                .spacing(12.0)
                .width(Length::FILL)
                .height(Length::FILL),
        )
        .padding(Padding { top: t.top + MARGIN, bottom: MARGIN, left: MARGIN, right: MARGIN })
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Page(p) => self.page = p,
            Msg::Step(d) => self.step(d, window),
            Msg::Marginal => {
                if let Some(f) = itemmenu::marginal_folder(&self.ask.album.folders) {
                    crate::start(itemmenu::MARGINAL, &[f.as_os_str()]);
                }
            }
        }
        self.cover_wait(window);
        window.redraw();
    }
}

impl PropsWindow {
    /// To the track `by` places on in the album, if there is one.
    fn step(&mut self, by: i32, window: &mut Window) {
        let Target::Track(a, i) = self.ask.target else { return };
        let Some(j) = i.checked_add_signed(by as isize).filter(|j| *j < self.ask.album.tracks.len()) else { return };
        self.ask.target = Target::Track(a, j);
        self.read();
        window.set_title(&self.title());
        window.redraw();
    }

    /// A picture still being decoded: looked for again shortly.
    fn cover_wait(&self, window: &mut Window) {
        let mut waiting = self.page == Page::Sleeve && self.sleeve().1;
        if let Some(f) = &self.ask.album.front {
            self.art(f, THUMB, &mut waiting);
        }
        if waiting {
            window.wake_after(COVER_TIMER, COVER_POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_path_breaks_after_its_slashes() {
        let p = Path::new("/home/someone/Music/Aqua Group/1992 - Deep Water/02 Two.flac");
        let s = path_lines(p, 24);
        assert_eq!(s.replace('\n', ""), p.to_string_lossy());
        assert!(s.lines().all(|l| l.ends_with('/') || l.ends_with(".flac")), "{s}");
        assert!(s.lines().count() > 1);
        // Short enough: one line.
        assert_eq!(path_lines(Path::new("/m/a.flac"), 24), "/m/a.flac");
    }

    #[test]
    fn the_names_column_holds_a_long_tag_name() {
        // Measured at 14 points: 182 wide.
        assert!(names_width(["TITLE", "REPLAYGAIN_ALBUM_GAIN"], 1.0) >= 182.0);
        assert!(names_width(["Year", "Library"], 1.0) < 70.0);
        assert_eq!(names_width(["X".repeat(200).as_str()], 1.0), NAMES_MOST);
    }

    #[test]
    fn formats_in_words() {
        assert_eq!(
            track_format(44100, 16, 2, 1411, Path::new("a.flac")),
            "FLAC, 16 bit, 44.1 kHz, 2 channels, 1,411 kbps"
        );
        assert_eq!(track_format(48000, 0, 1, 0, Path::new("a.mp3")), "MP3, 48 kHz, mono");
        assert_eq!(grouped(1234567), "1,234,567");
    }
}
