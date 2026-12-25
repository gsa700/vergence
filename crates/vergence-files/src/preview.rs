//! Space's preview (preview milestone 1): a
//! window of its own over FileView's, shaped for what it shows, as macOS's
//! Quick Look. A picture fills a
//! window of its proportions, a PDF's pages scroll beside their thumbnails,
//! text is shown whole in the fixed-width font, a sound plays over its
//! waveform, a video plays in its picture, and anything else is a large icon
//! and its facts. Its title is the file's name; its bar's one button
//! opens the file with the app chosen for its type.
//!
//! What decodes the data (whitepaper §6.10): never this process. Pictures
//! are decoded by `vergence-decode`'s confined helper and PDFs drawn by
//! `vergence-pdf`'s; sound by Hymie's; a video, and a sound in a format
//! Hymie lacks, by the system's GStreamer in vergence-play's helper, which
//! puts the pictures into a region of this window itself; text is only read
//! and checked for UTF-8.
//!
//! The window and FileView's share a [`Link`]: FileView puts the file its
//! cursor is on there, and the preview passes back the keys that move the
//! cursor or open the file (the arrows and Enter go to FileView even while
//! the preview has the keyboard, as in Finder). Space or Escape closes it.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use vergence_scene::{Image, Rect};
use vergence_ui::keyboard::sym;
use vergence_widgets::files::{self, Entry, Kind};
use vergence_widgets::textarea::{AreaOptions, TextDoc, text_area};
use vergence_widgets::toolbar::{Icon, tool};
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Region, Theme, Waker, Window, button, column, drawing,
    label, panel, region_view, row, scroll, slider, space, stack,
};

/// What the preview and the window it came from share.
pub struct Link {
    /// The file to show (FileView's cursor), and a count that changes with it.
    pub entry: Option<Entry>,
    pub serial: u64,
    /// Keys pressed in the preview for FileView: the arrows and Enter.
    pub keys: Vec<u32>,
    /// The preview is open; FileView asks it to close with `close`.
    pub open: bool,
    pub close: bool,
}

pub type LinkRef = Rc<RefCell<Link>>;

pub fn link(entry: Entry) -> LinkRef {
    Rc::new(RefCell::new(Link { entry: Some(entry), serial: 1, keys: Vec::new(), open: true, close: false }))
}

/// The most of a text file shown, and of a PDF's pages drawn.
const TEXT_MAX: u64 = 1 << 20;
const PAGES_MAX: usize = 24;
/// A PDF page's width when drawn, in pixels, and the thumbnail strip's width.
/// Pages are drawn at twice their width in points (sharp at 133% and 200%;
/// drawn once at a fixed 900 px, a larger window blurs them), and again when
/// the window grows by a quarter (preview milestone 1).
const PAGE_SHARP: f32 = 2.0;
const PAGE_REDRAW: f32 = 1.25;
const STRIP_W: f32 = 112.0;
/// A thumbnail in the strip and its button's padding: the strip's width less
/// the room its scroll bar takes when widened, so the bar never covers one.
const THUMB_PAD: f32 = 3.0;
const THUMB_W: f32 =
    STRIP_W - 2.0 * THUMB_PAD - vergence_widgets::scrollbar::WIDE - 2.0 * vergence_widgets::scrollbar::INSET;
const PAD: f32 = 12.0;
/// The frost shown around the content card, below the bar too, and the
/// card's corners: Quick Look's look, made with the toolkit's frost
/// (preview milestone 1, step 6b). The window has no ground of its own: the server frosts
/// what is behind it, and the content stands on that as an inset card.
const MARGIN: f32 = 8.0;
const CARD_R: f32 = 8.0;

/// What the preview shows of the file.
enum Shows {
    Facts,
    Picture,
    Pages,
    Text(TextDoc),
    /// A sound file, through Hymie's helper (listen.rs).
    Sound(vergence_play::listen::Listen),
    /// A video, or a sound in a format Hymie lacks, through vergence-play's helper.
    Video(Box<Watch>),
}

/// A file playing in vergence-play's helper.
struct Watch {
    /// None: the helper could not be started (`problem` says why).
    video: Option<vergence_play::Video>,
    problem: Option<String>,
    /// Where the helper puts the pictures.
    region: Region,
    /// What the helper last told, as the view shows it.
    state: vergence_play::State,
    /// The slider while it is dragged, in seconds.
    dragging: Option<f32>,
}

/// The room under a video for its controls.
const CONTROLS_H: f32 = 46.0;

/// The waveform's slices, and its height.
const SLICES: u32 = 1000;
const WAVE_H: f32 = 150.0;

/// A picture decoded apart: for which file, and the picture (None: it would not decode).
type Decoded = Arc<Mutex<Option<(PathBuf, Option<Arc<Image>>)>>>;

/// How long a picture may take before the preview says it is waiting: until
/// then the one before stays up, so stepping through a folder does not flash.
const PATIENCE: Duration = Duration::from_millis(400);

/// How a file's picture stands.
enum Look {
    Waiting,
    Here(Arc<Image>),
    /// It would not decode.
    Failed,
}

/// The most pictures decoded at once. A key held down steps past many files,
/// each large one a helper of its own at work for a second; those that wait
/// here and are stepped past meanwhile are never begun.
const AT_ONCE: usize = 3;
static DECODING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

/// One of the [`AT_ONCE`] places, given back when dropped.
struct Place;

impl Place {
    fn take() -> Place {
        let (count, freed) = &DECODING;
        let mut n = count.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= AT_ONCE {
            n = freed.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        *n += 1;
        Place
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let (count, freed) = &DECODING;
        *count.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        // All of them: the one woken may be one no longer wanted.
        freed.notify_all();
    }
}

/// A PDF's pages as the helper draws them: for which file, each page's size
/// in points, the pages drawn so far, and how many the document has.
#[derive(Default)]
struct Pages {
    /// Which drawing this is: a drawing started again (another file, or the
    /// same once the waker came) stops the one before.
    run: u64,
    /// The file drawn, and the width its pages were drawn at, in pixels.
    path: PathBuf,
    px: f32,
    sizes: Vec<(f32, f32)>,
    drawn: Vec<Arc<Image>>,
    count: usize,
}

pub struct Peek {
    link: LinkRef,
    seen: u64,
    entry: Option<Entry>,
    shows: Shows,
    picture: Decoded,
    /// The file whose picture is wanted now. Each file stepped to is decoded
    /// on a thread of its own and they end in any order: only the wanted
    /// one's picture is kept (a larger file stepped past, done after the one
    /// shown, took its place, and the one shown stayed three dots).
    wanted: Arc<Mutex<Option<PathBuf>>>,
    /// The picture before, by its file's name, up until the wanted one is
    /// here or [`PATIENCE`] is over; and since when one has been waited for.
    held: Option<(String, Arc<Image>)>,
    since: Option<Instant>,
    pages: Arc<Mutex<Pages>>,
    /// The app chosen for the file's type: its desktop id and name.
    app: Option<(String, String)>,
    waker: Option<Waker>,
    theme: Theme,
    /// The screen's pixels to a point: a picture is shown a pixel a pixel, as
    /// Close-Up shows it (a pixel a point was too large on a scaled screen,
    /// and blurred).
    scale: f32,
    /// The window's size, and the last size asked for.
    size: (f32, f32),
    asked: Option<(u32, u32)>,
    /// The size the server gave for the last ask (None: an ask is under
    /// way); and whether the person has resized the window since, which
    /// keeps their size for the files that follow, as macOS's Quick Look
    /// can be resized.
    given: Option<(f32, f32)>,
    by_hand: bool,
    /// A thumbnail clicked: the page scroll's place to go to.
    jump: Option<f32>,
    /// What had come from the workers when last drawn: how the picture
    /// stood (`stand`), how many pages, and the sound's state (a wake with nothing new
    /// draws nothing).
    had: (u8, usize, (bool, usize, bool, u64, bool)),
}

#[derive(Clone, Debug)]
pub enum Msg {
    Page(usize),
    /// Play or pause the sound; the waveform clicked at this x.
    PlayPause,
    Seek(f32),
    /// A video's slider dragged to this many seconds, and let go.
    Drag(f32),
    Dropped,
}

impl Peek {
    /// `scale`: the screen's pixels to a point, as FileView's window has it.
    pub fn new(link: LinkRef, theme: Theme, scale: f32) -> Peek {
        let mut p = Peek {
            link,
            seen: 0,
            entry: None,
            shows: Shows::Facts,
            picture: Arc::default(),
            wanted: Arc::default(),
            held: None,
            since: None,
            pages: Arc::default(),
            app: None,
            waker: None,
            theme,
            scale: scale.max(0.25),
            size: (0.0, 0.0),
            asked: None,
            given: None,
            by_hand: false,
            jump: None,
            had: (0, 0, (false, 0, false, 0, false)),
        };
        p.follow();
        p
    }

    /// Takes the link's file if it changed: what to show, and its decoding started.
    fn follow(&mut self) -> bool {
        let (serial, entry) = {
            let l = self.link.borrow();
            (l.serial, l.entry.clone())
        };
        if serial == self.seen {
            return false;
        }
        self.seen = serial;
        // The picture shown stays up while the next one is decoded. One
        // stepped past before it came leaves things as they were, the time
        // waited too: the wait is told however many are stepped past.
        match (&self.shows, self.look()) {
            (Shows::Picture, Look::Here(img)) => {
                self.held = self.entry.as_ref().map(|e| (e.name.clone(), img));
                self.since = None;
            }
            (Shows::Picture, Look::Waiting) => {}
            _ => (self.held, self.since) = (None, None),
        }
        self.entry = entry;
        self.jump = None;
        self.app = self.entry.as_ref().filter(|e| !e.dir).and_then(|e| app_for(&e.path));
        self.shows = match &self.entry {
            None => Shows::Facts,
            Some(e) if e.dir => Shows::Facts,
            Some(e) if e.mime == Some("application/pdf") => {
                self.draw_pages(e.path.clone());
                Shows::Pages
            }
            Some(e) if vergence_thumbs::has_thumbnail(e.mime) => {
                self.decode(e.path.clone());
                self.since.get_or_insert_with(Instant::now);
                Shows::Picture
            }
            Some(e) if e.kind() == Kind::Sound && vergence_play::hymie_plays(e.mime) => self.listen(e.path.clone()),
            Some(e) if matches!(e.kind(), Kind::Sound | Kind::Video) => self.watch(&e.path),
            Some(e) if e.kind() == Kind::Text => match read_text(&e.path) {
                Some(text) => {
                    let options = AreaOptions {
                        editable: false,
                        wrap: true,
                        line_numbers: false,
                        current_line: false,
                        complete: false,
                        spell: false,
                        ..AreaOptions::default()
                    };
                    Shows::Text(TextDoc::with_options(&text, options))
                }
                None => Shows::Facts,
            },
            Some(_) => Shows::Facts,
        };
        true
    }

    /// A sound file's worker, playing at once, as Quick Look does
    /// (preview milestone 1), unless
    /// `[files] preview-autoplay = false`. Not before the waker has come:
    /// the worker started without it is replaced at once, and would click.
    fn listen(&self, path: PathBuf) -> Shows {
        let wake = self.waker.clone().map(|w| std::sync::Arc::new(move || w.wake()) as vergence_play::listen::Wake);
        let l = vergence_play::listen::Listen::start(path, SLICES, wake, "FileView");
        let off = vergence_ui::table_value(&crate::desktop_text().0, crate::SECTION, "preview-autoplay").as_deref()
            == Some("false");
        if self.waker.is_some() && !off {
            l.ask(vergence_play::listen::Ask::Play);
        }
        Shows::Sound(l)
    }

    /// A video's helper, playing at once as a sound does. Not before the
    /// waker has come (`waker` starts it): until then, the file's facts.
    fn watch(&self, path: &Path) -> Shows {
        let Some(waker) = self.waker.clone() else { return Shows::Facts };
        let off = vergence_ui::table_value(&crate::desktop_text().0, crate::SECTION, "preview-autoplay").as_deref()
            == Some("false");
        let (video, problem) = match vergence_play::Video::open(path, move || waker.wake()) {
            Ok(mut v) => {
                if !off {
                    v.ask(vergence_play::Ask::Play);
                }
                (Some(v), None)
            }
            Err(why) => (None, Some(why)),
        };
        Shows::Video(Box::new(Watch {
            video,
            problem,
            region: Region::new(),
            state: Default::default(),
            dragging: None,
        }))
    }

    fn decode(&self, path: PathBuf) {
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
        let (out, wanted, waker) = (self.picture.clone(), self.wanted.clone(), self.waker.clone());
        // A large one at no more than a preview shows of it, in this screen's pixels.
        let k = self.scale.clamp(1.0, 2.0);
        let most = ((2400.0 * k) as u32, (1800.0 * k) as u32);
        if out.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(p, _)| *p == path) {
            return;
        }
        // Woken when the patience is over, to say it is waiting.
        if let Some(w) = waker.clone() {
            std::thread::spawn(move || {
                std::thread::sleep(PATIENCE + Duration::from_millis(10));
                w.wake();
            });
        }
        std::thread::spawn(move || {
            let place = Place::take();
            if wanted.lock().unwrap_or_else(|e| e.into_inner()).as_ref() != Some(&path) {
                return;
            }
            let img = vergence_decode::decode_file(&path, Some(most)).ok().and_then(|p| {
                let f = p.frames.into_iter().next()?;
                Some(Arc::new(Image { width: p.width, height: p.height, rgba: f.rgba }))
            });
            drop(place);
            // Kept only if it is still the one wanted (held while it is put
            // there, so a step in between cannot be overtaken).
            let wanted = wanted.lock().unwrap_or_else(|e| e.into_inner());
            if wanted.as_ref() != Some(&path) {
                return;
            }
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some((path, img));
            drop(wanted);
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    /// The PDF's pages drawn by the helper, one after another, each told as it comes.
    fn draw_pages(&self, path: PathBuf) {
        let px = self.pages_px();
        let (out, waker) = (self.pages.clone(), self.waker.clone());
        let run = {
            let mut p = out.lock().unwrap_or_else(|e| e.into_inner());
            let run = p.run + 1;
            // Drawn again larger: the old pages stay up until each new one
            // replaces it. Another file starts clean.
            if p.path != path {
                *p = Pages::default();
                p.path = path.clone();
            }
            p.run = run;
            p.px = px;
            run
        };
        std::thread::spawn(move || {
            let Ok(mut v) = vergence_pdf::helper::Viewer::open(&path) else { return };
            if v.info.needs_password {
                return;
            }
            let sizes = v.info.pages.clone();
            {
                let mut p = out.lock().unwrap_or_else(|e| e.into_inner());
                if p.run != run {
                    return;
                }
                p.count = sizes.len();
                p.sizes = sizes.iter().take(PAGES_MAX).copied().collect();
            }
            for (i, (w, _)) in sizes.iter().take(PAGES_MAX).enumerate() {
                let Ok(t) = v.render(i, (px / w.max(1.0)).clamp(0.05, 8.0), None) else { break };
                let mut p = out.lock().unwrap_or_else(|e| e.into_inner());
                // Started again meanwhile (another file): stop.
                if p.run != run {
                    return;
                }
                let img = Arc::new(Image { width: t.width, height: t.height, rgba: t.rgba });
                if i < p.drawn.len() {
                    p.drawn[i] = img;
                } else {
                    p.drawn.push(img);
                }
                drop(p);
                if let Some(w) = &waker {
                    w.wake();
                }
            }
        });
    }

    fn look(&self) -> Look {
        let Some(e) = &self.entry else { return Look::Waiting };
        match self.picture.lock().unwrap_or_else(|x| x.into_inner()).as_ref() {
            Some((p, img)) if *p == e.path => img.clone().map_or(Look::Failed, Look::Here),
            _ => Look::Waiting,
        }
    }

    /// Waited for longer than [`PATIENCE`].
    fn late(&self) -> bool {
        self.since.is_some_and(|s| s.elapsed() >= PATIENCE)
    }

    /// How the picture stands, as a number that changes when the view does.
    fn stand(&self) -> u8 {
        match self.look() {
            Look::Waiting if !self.late() => 0,
            Look::Waiting => 1,
            Look::Here(_) => 2,
            Look::Failed => 3,
        }
    }

    /// The size the window wants for what it shows, in points (the server
    /// keeps it within 80% of the screen, both sides alike).
    fn wanted(&self) -> (u32, u32) {
        let (w, h) = match &self.shows {
            Shows::Facts => (440.0, 300.0),
            Shows::Picture => match self.look() {
                Look::Here(img) => {
                    let (w, h) = (img.width as f32 / self.scale, img.height as f32 / self.scale);
                    // Small pictures shown at least this big; large ones as they are, the server shrinks them.
                    let up = (360.0 / w.max(h)).max(1.0);
                    (w * up, h * up)
                }
                Look::Failed => (440.0, 300.0),
                // The window keeps its size until the picture's is known.
                Look::Waiting => match self.asked {
                    Some(size) => return size,
                    None => (640.0, 480.0),
                },
            },
            Shows::Pages => {
                let first = self
                    .pages
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .sizes
                    .first()
                    .copied()
                    .unwrap_or((612.0, 792.0));
                let page_w = 720.0;
                (page_w + STRIP_W + 3.0 * PAD, page_w * first.1 / first.0.max(1.0) + 2.0 * PAD)
            }
            Shows::Sound(_) => (720.0, 2.0 * PAD + 160.0 + 12.0 + WAVE_H + 12.0 + 46.0),
            Shows::Video(w) => match w.state.video {
                // As a picture: small ones shown larger, the server shrinks large ones.
                Some((vw, vh)) => {
                    let (vw, vh) = (vw as f32, vh as f32);
                    let up = (480.0 / vw.max(vh)).max(1.0);
                    (vw * up, vh * up + CONTROLS_H)
                }
                None if w.state.ready || w.problem.is_some() || w.state.failed.is_some() => (520.0, 150.0 + CONTROLS_H),
                None => (640.0, 360.0 + CONTROLS_H),
            },
            Shows::Text(doc) => {
                let lines = doc.borrow().buffer().line_count() as f32;
                let line_h = self.theme.mono_size * 1.45;
                (
                    self.theme.mono_size * 0.6 * 100.0 + 2.0 * PAD + 16.0,
                    (lines * line_h + 2.0 * PAD).clamp(200.0, 1100.0),
                )
            }
        };
        // The frost's margin around the card.
        ((w + 2.0 * MARGIN).round() as u32, (h + 2.0 * MARGIN).round() as u32)
    }

    /// The card's width: the window's less the frost's margins.
    /// The width to draw pages at, in pixels: the shown width in points (720
    /// before the window has a size) times [`PAGE_SHARP`].
    fn pages_px(&self) -> f32 {
        let shown = if self.size.0 > 0.0 { (self.card_w() - STRIP_W - 3.0 * PAD).max(100.0) } else { 720.0 };
        (shown * PAGE_SHARP).clamp(600.0, 4000.0)
    }

    fn card_w(&self) -> f32 {
        self.size.0 - 2.0 * MARGIN
    }

    fn pages_view(&self) -> Element<Msg> {
        let p = self.pages.lock().unwrap_or_else(|e| e.into_inner());
        if p.drawn.is_empty() {
            return panel(label("…").size(14.0).dim()).width(Length::FILL).height(Length::FILL);
        }
        let page_w = (self.card_w() - STRIP_W - 3.0 * PAD).max(100.0);
        let mut pages: Vec<Element<Msg>> = Vec::new();
        let mut thumbs: Vec<Element<Msg>> = Vec::new();
        for (i, img) in p.drawn.iter().enumerate() {
            let (w, h) = p.sizes.get(i).copied().unwrap_or((img.width as f32, img.height as f32));
            pages.push(page(img.clone(), page_w, page_w * h / w.max(1.0)));
            thumbs.push(
                button(page(img.clone(), THUMB_W, THUMB_W * h / w.max(1.0)))
                    .padding(THUMB_PAD)
                    .width(Length::Fixed(THUMB_W + 2.0 * THUMB_PAD))
                    .on_press(Msg::Page(i))
                    .name(format!("Page {}", i + 1)),
            );
        }
        if p.count > p.drawn.len() && p.drawn.len() == PAGES_MAX {
            let more = p.count - PAGES_MAX;
            pages.push(
                label(format!("{more} more page{} in the document", if more == 1 { "" } else { "s" })).size(12.0).dim(),
            );
        }
        row(vec![
            scroll(column(thumbs).spacing(8.0).width(Length::FILL)).width(Length::Fixed(STRIP_W)).name("Thumbnails"),
            scroll(column(pages).spacing(PAD).width(Length::FILL)).name("Pages"),
        ])
        .spacing(PAD)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    /// A sound: its cover and words, the waveform (played in the accent
    /// color, a click plays from there), Play or Pause and the time.
    fn sound_view(&self, l: &vergence_play::listen::Listen, theme: &Theme) -> Element<Msg> {
        let s = l.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(e) = &self.entry else { return space() };
        let cover: Element<Msg> = match &s.cover {
            Some(img) => fitted(img.clone()).width(Length::Fixed(160.0)).height(Length::Fixed(160.0)).name("Cover art"),
            None => panel(files::entry_icon_sized(e, 8.0).width(Length::Fixed(150.0)).height(Length::Fixed(150.0)))
                .width(Length::Fixed(160.0))
                .height(Length::Fixed(160.0)),
        };
        let mut words = vec![
            label(s.info.as_ref().and_then(|i| i.title.clone()).unwrap_or_else(|| e.name.clone()))
                .size(17.0)
                .weight(600)
                .wrap()
                .width(Length::FILL),
        ];
        if let Some(i) = &s.info {
            for w in [&i.artist, &i.album].into_iter().flatten() {
                words.push(label(w.clone()).size(13.0).wrap().width(Length::FILL));
            }
            let ch = match i.channels {
                1 => "mono".to_string(),
                2 => "stereo".to_string(),
                n => format!("{n} channels"),
            };
            let bits = if i.bits > 0 { format!(" · {}-bit", i.bits) } else { String::new() };
            words.push(
                label(format!("{} · {} kHz{bits} · {ch}", clock(i.seconds()), i.rate as f32 / 1000.0)).size(12.0).dim(),
            );
        }
        if let Some(why) = &s.error {
            words.push(label(why.clone()).size(12.0).dim().wrap().width(Length::FILL));
        }
        let (frames, at) = (s.info.as_ref().map_or(0, |i| i.frames), s.at);
        let played = if frames > 0 { (at as f64 / frames as f64) as f32 } else { 0.0 };
        let peaks = s.peaks.clone();
        let stereo = s.info.as_ref().is_some_and(|i| i.channels >= 2);
        let (on, off, edge) = (theme.accent, theme.dim, theme.line);
        let wave = drawing(move |scene, _, r: Rect, _t: &Theme| {
            let lanes = if stereo { 2 } else { 1 };
            let lane_h = r.h / lanes as f32;
            for lane in 0..lanes {
                let mid = r.y + lane_h * (lane as f32 + 0.5);
                scene.fill(Rect::new(r.x, mid, r.w, 1.0), edge);
                for (i, p) in peaks.iter().enumerate() {
                    let x = r.x + r.w * i as f32 / SLICES as f32;
                    let w = (r.w / SLICES as f32).max(1.0);
                    let (lo, hi) = p[lane];
                    let (top, bottom) =
                        (mid - hi.clamp(-1.0, 1.0) * lane_h * 0.48, mid - lo.clamp(-1.0, 1.0) * lane_h * 0.48);
                    let color = if (i as f32 / SLICES as f32) < played { on } else { off };
                    scene.fill(Rect::new(x, top, w, (bottom - top).max(1.0)), color);
                }
            }
            scene.fill(Rect::new(r.x + r.w * played - 1.0, r.y, 2.0, r.h), on);
        })
        .on_touch(|t| match t {
            vergence_widgets::Touch::Press { x, .. } => Some(Msg::Seek(x)),
            _ => None,
        })
        .width(Length::FILL)
        .height(Length::Fixed(WAVE_H))
        .name(if s.peaks.len() >= SLICES as usize { "Waveform" } else { "Waveform (drawing)" });
        let seconds = s.info.as_ref().map_or(0.0, |i| i.seconds());
        let now = s.info.as_ref().map_or(0.0, |i| at as f64 / i.rate.max(1) as f64);
        // Play at the bottom, centered and large, the time
        // played on its left and the length on its right.
        let play = button(label(if s.playing { "Pause" } else { "Play" }).size(16.0).weight(600))
            .look(vergence_widgets::ButtonLook::Accent)
            .padding(vergence_widgets::Padding::hv(10.0, 36.0))
            .on_press(Msg::PlayPause)
            .name(if s.playing { "Pause" } else { "Play" });
        column(vec![
            row(vec![cover, column(words).spacing(4.0).width(Length::FILL)]).spacing(PAD).width(Length::FILL),
            wave,
            row(vec![
                label(clock(now)).size(13.0).dim().width(Length::FILL),
                play,
                label(clock(seconds)).size(13.0).dim().align(vergence_widgets::Align::End).width(Length::FILL),
            ])
            .spacing(PAD)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
        ])
        .spacing(12.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    /// A video: its picture (the helper's region, pressed to play or pause)
    /// over Play or Pause, the time and a slider through it; a sound Hymie
    /// lacks: its words in the picture's place; or why it cannot be played.
    fn video_view(&self, w: &Watch) -> Element<Msg> {
        let s = &w.state;
        let name = self.entry.as_ref().map(|e| e.name.clone()).unwrap_or_default();
        let words = |lines: Vec<Element<Msg>>| -> Element<Msg> {
            panel(column(lines).spacing(6.0).align(Align::Center).width(Length::Fixed(440.0)))
                .align(Align::Center)
                .width(Length::FILL)
                .height(Length::FILL)
        };
        if let Some(why) = w.problem.clone().or_else(|| s.trouble()) {
            return words(vec![
                label(name).size(15.0).weight(600).wrap().width(Length::FILL),
                label(format!("This cannot be played. {why}")).size(12.0).dim().wrap().width(Length::FILL),
            ]);
        }
        let stage: Element<Msg> = if s.video.is_some() {
            stack(vec![
                region_view(&w.region).name("Video"),
                // Nothing to see: the picture itself is what is pressed.
                button(space())
                    .look(ButtonLook::Clear)
                    .width(Length::FILL)
                    .height(Length::FILL)
                    .over_pages()
                    .on_press(Msg::PlayPause)
                    .name(if s.playing { "Pause the video" } else { "Play the video" }),
            ])
            .width(Length::FILL)
            .height(Length::FILL)
        } else if !s.ready {
            words(vec![label("…").size(14.0).dim()])
        } else {
            let mut lines =
                vec![label(if s.title.is_empty() { name } else { s.title.clone() }).size(17.0).weight(600).wrap()];
            for w in [&s.artist, &s.album].into_iter().filter(|w| !w.is_empty()) {
                lines.push(label(w.clone()).size(13.0).wrap());
            }
            words(lines)
        };
        let length = s.duration.unwrap_or(0) as f32 / 1e9;
        let at = w.dragging.unwrap_or(s.at as f32 / 1e9).min(length.max(0.0));
        let mut controls: Vec<Element<Msg>> = vec![
            tool(
                if s.playing { Icon::Pause } else { Icon::Play },
                if s.playing { "Pause" } else { "Play" },
                Some(Msg::PlayPause),
            ),
            label(clock(at as f64)).size(12.0).dim(),
        ];
        if s.seekable && length > 0.0 {
            controls.push(
                slider(0.0, length, at, Msg::Drag)
                    .on_release(Msg::Dropped)
                    .width(Length::FILL)
                    .name("Position")
                    .value(clock(at as f64)),
            );
        } else {
            controls.push(space().width(Length::FILL));
        }
        controls.push(label(clock(length as f64)).size(12.0).dim());
        column(vec![
            stage,
            row(controls)
                .spacing(10.0)
                .align(Align::Center)
                .padding(Padding::hv(0.0, PAD))
                .width(Length::FILL)
                .height(Length::Fixed(CONTROLS_H)),
        ])
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn facts_view(&self) -> Element<Msg> {
        let Some(e) = &self.entry else { return space() };
        let kind = if e.dir {
            "Folder".to_string()
        } else {
            vergence_types::describe(e.mime.unwrap_or(vergence_types::of_file(&e.path)))
        };
        let mut lines =
            vec![label(e.name.clone()).size(15.0).weight(600).wrap().width(Length::FILL), label(kind).size(12.0).dim()];
        if e.dir {
            let n = std::fs::read_dir(&e.path).map(|r| r.count()).unwrap_or(0);
            lines.push(label(format!("{n} item{}", if n == 1 { "" } else { "s" })).size(12.0).dim());
        } else {
            lines.push(label(files::size_words(e.size)).size(12.0).dim());
        }
        if matches!(self.shows, Shows::Picture) {
            lines.push(label("This picture cannot be shown.").size(12.0).dim().wrap().width(Length::FILL));
        }
        if let Some(c) = e.changed {
            lines.push(label(format!("Changed {}", files::when(c))).size(12.0).dim());
        }
        row(vec![
            panel(files::entry_icon_sized(e, 8.0).width(Length::Fixed(150.0)).height(Length::Fixed(150.0)))
                .width(Length::Fixed(170.0)),
            column(lines).spacing(4.0).width(Length::FILL),
        ])
        .spacing(PAD)
        .width(Length::FILL)
        .height(Length::FILL)
    }
}

/// A page (or a picture) drawn at a fixed size.
fn page<M: 'static>(img: Arc<Image>, w: f32, h: f32) -> Element<M> {
    drawing(move |scene, _, r: Rect, _t: &Theme| {
        let id = scene.image(img.clone());
        scene.draw_image(id, Rect::new(r.x, r.y, r.w, r.h), 1.0);
    })
    .width(Length::Fixed(w))
    .height(Length::Fixed(h))
}

/// A picture fitted in its place, at its proportions.
fn fitted<M: 'static>(img: Arc<Image>) -> Element<M> {
    drawing(move |scene, _, r: Rect, _t: &Theme| {
        let s = (r.w / img.width as f32).min(r.h / img.height as f32);
        let (w, h) = (img.width as f32 * s, img.height as f32 * s);
        let id = scene.image(img.clone());
        scene.draw_image(id, Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h), 1.0);
    })
    .width(Length::FILL)
    .height(Length::FILL)
}

/// A picture fitted in its place, at its proportions, its corners rounded
/// to `radius` (the card's: preview milestone 1, step 6b).
fn rounded<M: 'static>(img: Arc<Image>, radius: f32) -> Element<M> {
    drawing(move |scene, _, r: Rect, _t: &Theme| {
        let s = (r.w / img.width as f32).min(r.h / img.height as f32);
        let (w, h) = (img.width as f32 * s, img.height as f32 * s);
        let at = Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h);
        let id = scene.image(img.clone());
        scene.push_clip(at, radius);
        scene.draw_image(id, at, 1.0);
        scene.pop_clip();
    })
    .width(Length::FILL)
    .height(Length::FILL)
}

/// A text file's text, the first [`TEXT_MAX`] bytes, if it is text: no NUL,
/// UTF-8 (cut at a character's edge where the read ended).
fn read_text(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(TEXT_MAX).read_to_end(&mut buf).ok()?;
    if buf.contains(&0) {
        return None;
    }
    match std::str::from_utf8(&buf) {
        Ok(s) => Some(s.to_string()),
        Err(e) if e.valid_up_to() + 4 >= buf.len() => {
            Some(String::from_utf8_lossy(&buf[..e.valid_up_to()]).into_owned())
        }
        Err(_) => None,
    }
}

/// The app chosen for a file's type: its desktop id and name.
fn app_for(path: &Path) -> Option<(String, String)> {
    let mime = vergence_types::of_file(path);
    let entries = vergence_shell::apps::installed();
    let id = vergence_shell::open::apps_for(mime, &entries, &vergence_types::lists()).into_iter().next()?;
    let name = entries
        .iter()
        .find(|e| vergence_shell::open::desktop_id(&e.id) == id)
        .map(|e| e.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| id.trim_end_matches(".desktop").to_string());
    Some((id, name))
}

/// The bar button's id.
const OPEN_WITH: u32 = 1;

impl Program for Peek {
    type Message = Msg;

    fn title(&self) -> String {
        self.entry.as_ref().map(|e| e.name.clone()).unwrap_or_default()
    }

    fn app_id(&self) -> String {
        crate::APP_ID.into()
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: false,
            min: (240.0, 160.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: true,
            glass: 0.0,
        }
    }

    fn scale(&mut self, scale: f32) -> bool {
        self.scale = scale.max(0.25);
        // Another size may be wanted now: asked for when woken.
        if let Some(w) = &self.waker {
            w.wake();
        }
        true
    }

    /// The glass is the bar's, bar and body one sheet: light or dark as the
    /// preview's own content is, whatever the title bars of the desktop or of
    /// FileView's windows are.
    fn bar_style(&self) -> Option<vergence_ui::BarStyle> {
        Some(if self.theme.dark { vergence_ui::BarStyle::Dark } else { vergence_ui::BarStyle::Light })
    }

    /// Its own place in window memory, apart from FileView's windows.
    fn role(&self) -> String {
        "preview".into()
    }

    fn opening_size(&self) -> Option<(u32, u32)> {
        Some(self.wanted())
    }

    fn resized(&mut self, width: f32, height: f32) {
        self.size = (width, height);
        // Grown by a quarter or more: the pages drawn again at the new size.
        if let (Shows::Pages, Some(e)) = (&self.shows, &self.entry) {
            let drawn_at = self.pages.lock().unwrap_or_else(|e| e.into_inner()).px;
            if self.pages_px() > drawn_at * PAGE_REDRAW {
                self.draw_pages(e.path.clone());
            }
        }
        match self.given {
            // The answer to the window's own ask (or its opening size).
            None => self.given = Some((width, height)),
            // Another size with no ask under way: pulled by its edges.
            Some(g) if (g.0 - width).abs() > 1.0 || (g.1 - height).abs() > 1.0 => self.by_hand = true,
            Some(_) => {}
        }
    }

    fn bar_row(&self) -> Option<vergence_widgets::BarRow> {
        let row = vergence_widgets::BarRow::title();
        Some(match &self.app {
            Some((_, name)) => row.trail(vergence_widgets::BarRow::label(OPEN_WITH, &format!("Open with {name}"))),
            None => row,
        })
    }

    fn bar_button(&mut self, id: u32, window: &mut Window) {
        if id == OPEN_WITH
            && let (Some(e), Some((app, _))) = (&self.entry, &self.app)
        {
            let _ = crate::open_files_with(std::slice::from_ref(&e.path), Some(app));
            // Handed over: the preview gets out of the app's way, as Quick
            // Look does (otherwise it stays over Close-Up).
            window.close();
        }
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
        // The first file's decoding started before the waker came: again, to be woken.
        if let Some(e) = self.entry.clone() {
            match self.shows {
                Shows::Picture => {
                    *self.picture.lock().unwrap_or_else(|x| x.into_inner()) = None;
                    self.decode(e.path);
                }
                Shows::Pages => self.draw_pages(e.path),
                Shows::Sound(_) => self.shows = self.listen(e.path),
                Shows::Facts if !e.dir && matches!(e.kind(), Kind::Sound | Kind::Video) => {
                    self.shows = self.watch(&e.path)
                }
                _ => {}
            }
        }
    }

    fn key_first(&mut self, input: &Input, window: &mut Window) -> Option<bool> {
        let Input::Key { sym: key, pressed: true, modifiers, .. } = input else { return None };
        if modifiers.ctrl || modifiers.alt {
            return None;
        }
        match *key {
            sym::ESCAPE | 0x20 => {
                window.close();
                Some(false)
            }
            sym::UP | sym::DOWN | sym::LEFT | sym::RIGHT | sym::RETURN | sym::KP_ENTER => {
                self.link.borrow_mut().keys.push(*key);
                if let Some(w) = &self.waker {
                    w.wake();
                }
                Some(false)
            }
            _ => None,
        }
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        if self.link.borrow().close {
            window.close();
            return false;
        }
        // A video: the region's token to its helper, which fills it from
        // then on; and what the helper has told since.
        if let Shows::Video(w) = &mut self.shows
            && let Some(v) = w.video.as_mut()
        {
            if let Some(token) = w.region.take_token() {
                v.ask(vergence_play::Ask::Join(token));
            }
            w.state = v.state().clone();
        }
        let sound = match &self.shows {
            Shows::Video(w) => {
                let s = &w.state;
                let seen = s.video.map_or(0, |v| v.0 as usize) + s.joined as usize;
                (s.ready, seen, s.playing, s.at / 100_000_000, s.failed.is_some())
            }
            Shows::Sound(l) => {
                let s = l.state.lock().unwrap_or_else(|e| e.into_inner());
                let rate = s.info.as_ref().map_or(1, |i| i.rate.max(1)) as u64;
                (s.info.is_some(), s.peaks.len(), s.playing, s.at * 10 / rate, s.error.is_some())
            }
            _ => (false, 0, false, 0, false),
        };
        let now = (self.stand(), self.pages.lock().unwrap_or_else(|e| e.into_inner()).drawn.len(), sound);
        let changed = self.follow() | (now != self.had);
        self.had = (self.stand(), now.1, now.2);
        let want = self.wanted();
        if !self.by_hand && self.asked != Some(want) {
            self.asked = Some(want);
            self.given = None;
            window.request_size(want.0, want.1);
        }
        changed
    }

    fn closed(&mut self) {
        self.link.borrow_mut().open = false;
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    fn scroll_to(&mut self) -> Vec<(String, f32)> {
        self.jump.take().map(|y| vec![("Pages".to_string(), y)]).unwrap_or_default()
    }

    fn update(&mut self, message: Msg, _window: &mut Window) {
        let i = match message {
            Msg::Page(i) => i,
            Msg::PlayPause => {
                if let Shows::Video(w) = &mut self.shows
                    && let Some(v) = w.video.as_mut()
                {
                    v.ask(if w.state.playing { vergence_play::Ask::Pause } else { vergence_play::Ask::Play });
                }
                if let Shows::Sound(l) = &self.shows {
                    let playing = l.state.lock().unwrap_or_else(|e| e.into_inner()).playing;
                    l.ask(if playing { vergence_play::listen::Ask::Pause } else { vergence_play::listen::Ask::Play });
                }
                return;
            }
            Msg::Drag(_) | Msg::Dropped => {
                if let Shows::Video(w) = &mut self.shows
                    && let Some(v) = w.video.as_mut()
                {
                    // Dragged: the nearest picture that decodes alone, to
                    // keep up; let go: the very picture.
                    let (to, exact) = match message {
                        Msg::Drag(s) => (Some(s), false),
                        _ => (w.dragging, true),
                    };
                    w.dragging = if exact { None } else { to };
                    if let Some(s) = to {
                        v.ask(vergence_play::Ask::Seek { ns: (s.max(0.0) as f64 * 1e9) as u64, exact });
                    }
                }
                return;
            }
            Msg::Seek(x) => {
                if let Shows::Sound(l) = &self.shows {
                    let frames =
                        l.state.lock().unwrap_or_else(|e| e.into_inner()).info.as_ref().map_or(0, |i| i.frames);
                    let w = (self.card_w() - 2.0 * PAD).max(1.0);
                    l.ask(vergence_play::listen::Ask::Seek(((x / w).clamp(0.0, 1.0) as f64 * frames as f64) as u64));
                    l.ask(vergence_play::listen::Ask::Play);
                }
                return;
            }
        };
        let p = self.pages.lock().unwrap_or_else(|e| e.into_inner());
        let page_w = (self.card_w() - STRIP_W - 3.0 * PAD).max(100.0);
        let y: f32 = p.sizes.iter().take(i).map(|(w, h)| page_w * h / w.max(1.0) + PAD).sum();
        drop(p);
        self.jump = Some(y);
    }

    fn view(&self, theme: &Theme) -> Element<Msg> {
        // The card: the content on a ground of its own with rounded corners,
        // inset in the frost (no ground around it: the window's is clear).
        let card = match &self.shows {
            Shows::Facts => panel(self.facts_view()).color(theme.card).padding(PAD),
            // A picture is the card itself, its own corners rounded; the frost
            // shows where the window is not of its proportions.
            Shows::Picture => match (self.look(), &self.held) {
                (Look::Here(img), _) => {
                    panel(rounded(img, CARD_R).name(self.entry.as_ref().map(|e| e.name.clone()).unwrap_or_default()))
                }
                (Look::Failed, _) => panel(self.facts_view()).color(theme.card).padding(PAD),
                (Look::Waiting, _) if self.late() => {
                    panel(label("…").size(14.0).dim()).align(Align::Center).color(theme.page).padding(PAD)
                }
                (Look::Waiting, Some((name, img))) => panel(rounded(img.clone(), CARD_R).name(name.clone())),
                (Look::Waiting, None) => panel(space()).color(theme.page),
            },
            Shows::Pages => panel(self.pages_view()).color(theme.card).padding(PAD),
            // The text area has no ground of its own: the page color under it.
            Shows::Text(doc) => panel(text_area(doc)).color(theme.page).padding(Padding::all(CARD_R / 2.0)),
            Shows::Sound(l) => panel(self.sound_view(l, theme)).color(theme.card).padding(PAD),
            Shows::Video(w) => panel(self.video_view(w)).color(theme.card),
        };
        let card = card.radius(CARD_R).width(Length::FILL).height(Length::FILL);
        panel(card).radius(0.0).padding(MARGIN).width(Length::FILL).height(Length::FILL)
    }
}

/// Seconds as m:ss (h:mm:ss past an hour).
fn clock(seconds: f64) -> String {
    let t = seconds.max(0.0) as u64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}
