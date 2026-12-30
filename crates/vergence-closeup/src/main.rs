//! Close-Up, the picture viewer: pictures in full, in a standalone app.
//!
//! The step after FileView's Preview (files milestone 1, step 5
//! §4), connected to the file manager by file type association (see the apps roadmap).
//!
//! - **Pictures** (decoded apart by vergence-decode's helper, never in this process): fitted to
//!   the window, or at any zoom (scroll or the keys, about the pointer), panned by dragging, a
//!   double click between fitted and actual size; turned a quarter either way; GIF and WebP
//!   animations played; transparency over a checkerboard.
//! - **Edits saved** so that an original is replaced only where nothing is lost: a JPEG only
//!   turned, in its place by its orientation tag (vergence-decode's helper sets it); anything
//!   else as a copy beside it. The button says which.
//! - **A set and a place in it** (set.rs): one picture opened stands for its folder, and Left
//!   and Right go through the folder's pictures in FileView's order; several opened together
//!   (or a folder) are the set themselves. The pictures either side of the one shown are
//!   decoded ahead, so a step shows at once.
//! - **One window** (hand.rs): started again, Close-Up hands its files to the window there is,
//!   which shows them in place of what it showed, as it does with files dropped on it.
//!   What was open when the session ended comes back with the next (keep.rs).
//! - **Pictures only**: a PDF goes to Reader, text to Text Editor, video and sound to Media
//!   Player; anything else says what it is and offers the app chosen for it.
//! - **Its tools** are in its title bar (the server draws them in the bar's row); with a
//!   server too old for that, in a toolbar of the window's own.
//! - **Its settings** (Ctrl+,): the ground around a picture, whether small pictures stay at
//!   actual size, animations; desktop.toml `[closeup]`.
//!
//! Uses vergence-widgets and vergence-ui for the window, vergence-decode for pictures and
//! vergence-types for what a file is. Start reading: this file (the app and its messages), then
//! set.rs (what is open), pictures.rs (zoom levels and drawing), hand.rs (one process).
//!
//! Rule: no file's bytes are parsed in this process; pictures go through vergence-decode.

mod hand;
mod keep;
mod pictures;
mod set;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use vergence_scene::{Color, Image, Rect};
use vergence_ui::{AppCommand as C, BarRow, BarStyle, GesturePhase, Role};
use vergence_widgets::motion::Reveal;
use vergence_widgets::prefs::{Choice, Control, Part, Prefs, Row, Rows};
use vergence_widgets::transport::{Mark, transport};
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Over, Padding, Program, Theme, Touch, Waker, Window, button, column,
    drawing, label, panel, picture, row, rule, scroll, space, stack,
};

const APP_ID: &str = "vergence-closeup";
const SECTION: &str = "[closeup]";
/// The most a picture decoded and not shown may hold, in bytes of pixels
/// (all its frames and levels): a larger one is decoded when it is shown.
const AHEAD_MAX: usize = 256 << 20;
/// Zoom limits, as image pixels per screen pixel.
const MIN_ZOOM: f32 = 0.02;
const MAX_ZOOM: f32 = 32.0;
/// The animation's timer.
const ANIM_TIMER: u64 = 1;
/// The timer for what lies over the picture going, once the pointer has rested.
const REVEAL_TIMER: u64 = 2;
/// What lies over the picture goes this long after the pointer last moved.
const HIDE_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
/// The band at each side of the picture where its arrows are: the pointer
/// resting there keeps them.
const SIDE: f32 = 96.0;
/// Whether a zoom is the picture's actual size (one of its points a point
/// of the screen): the Actual size tool is on then, as Fit is while fitted.
fn actual(zoom: Option<f32>) -> bool {
    zoom.is_some_and(|z| (z - 1.0).abs() < 0.001)
}

/// The bar's height, in points at the Standard size: AlbumWall's.
const BAR_POINTS: u8 = 44;
/// A cropped JPEG's copy: high, since it is made from pixels that were a
/// JPEG's once already.
const JPEG_QUALITY: u8 = 92;
/// A thumbnail of the strip: this tall.
const THUMB: f32 = 64.0;
/// An arrow over the picture: a round button this far across.
const ARROW: f32 = 40.0;

mod cmd {
    pub const OPEN: u32 = 2;
    pub const CLOSE_TAB: u32 = 3;
    pub const ZOOM_IN: u32 = 4;
    pub const ZOOM_OUT: u32 = 5;
    pub const FIT: u32 = 6;
    pub const ACTUAL: u32 = 7;
    pub const TURN_RIGHT: u32 = 8;
    pub const TURN_LEFT: u32 = 9;
    pub const NEXT: u32 = 10;
    pub const PREVIOUS: u32 = 11;
    pub const OPEN_WITH: u32 = 14;
    pub const CROP: u32 = 15;
    pub const SAVE: u32 = 16;
    pub const FULLSCREEN: u32 = 17;
    pub const THUMBNAILS: u32 = 18;
    pub const SETTINGS: u32 = 40;
    pub const ABOUT: u32 = 41;
}

/// A picture's frames: each one's delay and its levels (pictures.rs).
type Frames = Vec<(u32, Vec<Arc<Image>>)>;

/// What a picture file turned out to be, from the worker that read it.
enum Loaded {
    /// Its size, its frames, and the file's time when it was read.
    Picture { width: u32, height: u32, frames: Frames, stamp: Option<SystemTime> },
    /// The file's own smaller picture (a JPEG's), the whole one's size:
    /// shown until the whole one comes.
    Preview { width: u32, height: u32, frames: Frames },
    /// Why it cannot be shown here, and whether another app might.
    Problem { why: String, elsewhere: bool },
}

/// What the workers have read: each reading's number and what it was.
type Results = Arc<Mutex<Vec<(u32, Loaded)>>>;

/// Files to show, from other starts (hand.rs) and the Open dialog.
type Inbox = Arc<Mutex<Vec<Vec<PathBuf>>>>;

/// The file shown.
struct Shown {
    path: PathBuf,
    content: Content,
    /// The file's time when it was read: a picture kept to step back to
    /// is read again if its file has changed since.
    stamp: Option<SystemTime>,
    /// None: fitted. Some: image pixels per screen pixel.
    zoom: Option<f32>,
    /// Offset of the picture's center from the place's, in points.
    pan: (f32, f32),
    /// The frame shown (animations).
    frame: usize,
    /// Turned or cropped since it was read or saved (step 6 of
    /// screenshots milestone 1: Close-Up's minor edits).
    edited: bool,
    /// The quarter turns to the right since it was read or saved (0 to 3),
    /// and whether it was cropped: a JPEG only turned is saved in place by
    /// its orientation tag, with nothing lost; cropped, as a copy.
    turns: u8,
    cropped: bool,
    /// Whether a JPEG's orientation tag can be set (asked of the helper when
    /// the picture is first turned; None until then): where it cannot (EXIF
    /// data without the tag), a turn too is saved as a copy, and the button
    /// says so before it is pressed.
    tag_settable: Option<bool>,
    /// Cropping: the part to keep, in the picture's pixels, while it is
    /// dragged out (None until it is).
    crop: Option<Option<(f32, f32, f32, f32)>>,
    /// The part was dragged out by the person. Crop mode begins with a part
    /// of its own (the middle half), which shows what a crop is and which
    /// Enter keeps; the Crop tool pressed again there only leaves crop mode,
    /// where with a part of the person's own it crops.
    crop_drawn: bool,
}

/// A part of a picture, in its pixels: left, top, right, bottom.
type CropPart = (f32, f32, f32, f32);

/// A part with its left and top the lesser, however it was dragged out.
fn upright(p: CropPart) -> CropPart {
    (p.0.min(p.2), p.1.min(p.3), p.0.max(p.2), p.1.max(p.3))
}

/// A point of the picture area `r` (`x`, `y` from its corner) as the
/// picture's pixel, clamped to it, with the picture `size` drawn as
/// [`placed`] puts it; and how many of its pixels ten points are (as near
/// as counts for a crop part's edge).
fn picture_pixel(
    r: Rect,
    scale: f32,
    size: (u32, u32),
    zoom: Option<f32>,
    pan: (f32, f32),
    small: bool,
    (x, y): (f32, f32),
) -> ((f32, f32), f32) {
    let (_, px, py, dw, dh) = placed(r, scale, size, zoom, pan, small);
    let (w, h) = (size.0 as f32, size.1 as f32);
    let (kx, ky) = (w / dw.max(1.0), h / dh.max(1.0));
    ((((r.x + x - px) * kx).clamp(0.0, w), ((r.y + y - py) * ky).clamp(0.0, h)), 10.0 * kx)
}

/// What a press in crop mode took hold of.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    /// Nothing of the part there is: a new one begins at the press.
    New,
    /// Edges of the part (a corner is two of them): each follows the pointer.
    Edges { left: bool, right: bool, top: bool, bottom: bool },
    /// The part whole, to move: where the press was, and the part then.
    Whole { at: (f32, f32), part: CropPart },
}

/// What a press at `at` takes hold of, `reach` pixels being as near as
/// counts for an edge: an edge or a corner of `part`, the part whole from
/// inside it, or nothing (outside it: a new part).
fn grab_at(part: CropPart, at: (f32, f32), reach: f32) -> Grab {
    let p = upright(part);
    let within = |v: f32, a: f32, b: f32| v >= a - reach && v <= b + reach;
    let (across, down) = (within(at.0, p.0, p.2), within(at.1, p.1, p.3));
    let near = |v: f32, edge: f32| (v - edge).abs() <= reach;
    let (mut left, mut right) = (down && near(at.0, p.0), down && near(at.0, p.2));
    let (mut top, mut bottom) = (across && near(at.1, p.1), across && near(at.1, p.3));
    // A part narrower than two reaches: the nearer edge of the two.
    if left && right {
        left = (at.0 - p.0).abs() <= (at.0 - p.2).abs();
        right = !left;
    }
    if top && bottom {
        top = (at.1 - p.1).abs() <= (at.1 - p.3).abs();
        bottom = !top;
    }
    if left || right || top || bottom {
        Grab::Edges { left, right, top, bottom }
    } else if at.0 > p.0 && at.0 < p.2 && at.1 > p.1 && at.1 < p.3 {
        Grab::Whole { at, part: p }
    } else {
        Grab::New
    }
}

/// The part after the pointer has come to `at` holding `grab`, in a
/// picture `w` by `h`: an edge stops short of the one facing it, a part
/// moved whole stays inside the picture. `part` is upright but for a new
/// one, whose far corner is the pointer.
fn dragged(grab: Grab, part: CropPart, at: (f32, f32), (w, h): (f32, f32)) -> CropPart {
    /// The least a part keeps of width or height, in pixels.
    const LEAST: f32 = 2.0;
    match grab {
        Grab::New => (part.0, part.1, at.0, at.1),
        Grab::Edges { left, right, top, bottom } => {
            let mut p = part;
            if left {
                p.0 = at.0.clamp(0.0, p.2 - LEAST);
            }
            if right {
                p.2 = at.0.clamp(p.0 + LEAST, w);
            }
            if top {
                p.1 = at.1.clamp(0.0, p.3 - LEAST);
            }
            if bottom {
                p.3 = at.1.clamp(p.1 + LEAST, h);
            }
            p
        }
        Grab::Whole { at: from, part: was } => {
            let dx = (at.0 - from.0).clamp(-was.0, (w - was.2).max(-was.0));
            let dy = (at.1 - from.1).clamp(-was.1, (h - was.3).max(-was.1));
            (was.0 + dx, was.1 + dy, was.2 + dx, was.3 + dy)
        }
    }
}

/// The frame of what a crop keeps: a line round `r` (white over a dark
/// one, to read on any picture) and a heavier mark at each corner. Round
/// the whole picture when crop mode begins, round the part once one is
/// dragged out.
fn crop_frame(scene: &mut vergence_scene::Scene, r: Rect) {
    let (white, dark) = (Color::rgb(255, 255, 255), Color::rgba(0, 0, 0, 150));
    // Thirds, faint, where there is room for them: for placing what matters.
    if r.w > 90.0 && r.h > 90.0 {
        let faint = Color::rgba(255, 255, 255, 70);
        for k in [1.0f32, 2.0] {
            scene.fill(Rect::new(r.x + r.w * k / 3.0, r.y, 1.0, r.h), faint);
            scene.fill(Rect::new(r.x, r.y + r.h * k / 3.0, r.w, 1.0), faint);
        }
    }
    scene.stroke(Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), 0.0, 1.0, dark);
    scene.stroke(r, 0.0, 1.0, white);
    // Each corner: two short bars, inside the line.
    let (long, thick) = (18.0f32.min(r.w / 2.0).min(r.h / 2.0), 3.0f32.min(r.w / 2.0).min(r.h / 2.0));
    for (right, low) in [(false, false), (true, false), (false, true), (true, true)] {
        let x = if right { r.x + r.w - long } else { r.x };
        let y = if low { r.y + r.h - thick } else { r.y };
        scene.fill(Rect::new(x, y, long, thick), white);
        let x = if right { r.x + r.w - thick } else { r.x };
        let y = if low { r.y + r.h - long } else { r.y };
        scene.fill(Rect::new(x, y, thick, long), white);
    }
    // And at the middle of each edge, where an edge is taken hold of.
    if r.w > 3.0 * long && r.h > 3.0 * long {
        for low in [false, true] {
            let y = if low { r.y + r.h - thick } else { r.y };
            scene.fill(Rect::new(r.x + (r.w - long) / 2.0, y, long, thick), white);
        }
        for right in [false, true] {
            let x = if right { r.x + r.w - thick } else { r.x };
            scene.fill(Rect::new(x, r.y + (r.h - long) / 2.0, thick, long), white);
        }
    }
}

/// How a picture's edits are saved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SaveWay {
    /// A JPEG only turned: its orientation tag set, in its place, the
    /// picture's data untouched.
    JpegTag,
    /// A JPEG cropped: a JPEG copy beside it (made again once, from the
    /// pixels; the original kept).
    JpegCopy,
    /// Any other kind: a PNG copy beside it. A PNG too: what is written is
    /// the picture as decoded, 8 bits a color and one frame, without the
    /// color profile, the text and the animation the file may have.
    PngCopy,
}

impl SaveWay {
    /// A new file is made and the original kept.
    fn copy(self) -> bool {
        matches!(self, SaveWay::JpegCopy | SaveWay::PngCopy)
    }

    /// The button's word: Save changes the file itself, with nothing lost.
    fn word(self) -> &'static str {
        if self.copy() { "Save a Copy" } else { "Save" }
    }
}

enum Content {
    Loading,
    /// The file's own smaller picture, drawn where the whole one will be and
    /// at its size, until it comes: sharper then, never moved. The tools wait
    /// for the whole one.
    Preview {
        width: u32,
        height: u32,
        frames: Frames,
    },
    Picture {
        width: u32,
        height: u32,
        frames: Frames,
    },
    Problem {
        why: String,
        elsewhere: bool,
    },
}

impl Content {
    /// The whole picture not in yet.
    fn waiting(&self) -> bool {
        matches!(self, Content::Loading | Content::Preview { .. })
    }
}

impl Shown {
    /// A file not read yet.
    fn loading(path: PathBuf) -> Shown {
        Shown {
            path,
            content: Content::Loading,
            stamp: None,
            zoom: None,
            pan: (0.0, 0.0),
            frame: 0,
            edited: false,
            turns: 0,
            cropped: false,
            tag_settable: None,
            crop: None,
            crop_drawn: false,
        }
    }

    /// How its edits would be saved, by its kind and what was done to it.
    fn save_way(&self) -> SaveWay {
        match vergence_types::of_file(&self.path) {
            "image/jpeg" if !self.cropped && self.tag_settable != Some(false) => SaveWay::JpegTag,
            "image/jpeg" => SaveWay::JpegCopy,
            _ => SaveWay::PngCopy,
        }
    }

    fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

/// A picture decoded and not shown: one beside the place read ahead, or
/// the one just left.
struct Kept {
    path: PathBuf,
    stamp: Option<SystemTime>,
    width: u32,
    height: u32,
    frames: Frames,
}

/// The bytes of pixels a picture's frames hold.
fn weight(frames: &Frames) -> usize {
    frames.iter().flat_map(|f| f.1.iter()).map(|l| l.rgba.len()).sum()
}

fn time_of(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// What follows once the picture shown may be left: its edits saved or
/// let go.
enum Then {
    Close,
    Step(isize),
    Go(usize),
    Open(set::Set),
}

/// How long a picture may take before its file's own smaller picture is
/// shown in its place: one that comes within it needs none (a preview a
/// frame before it would only flicker), and within it a change still feels
/// at once (the perception budget).
const PREVIEW_AFTER: std::time::Duration = std::time::Duration::from_millis(100);

/// Reads a picture in a worker, through the helper (its pyramid made
/// here, off the window's thread), or says why not. `quick`: the picture
/// to show now; a JPEG's own smaller picture is read beside it, and shown
/// if the whole one has not come within PREVIEW_AFTER.
fn load(path: PathBuf, id: u32, out: Results, waker: Waker, quick: bool) {
    let whole_in = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if quick && vergence_types::of_file(&path) == "image/jpeg" {
        let (path, out, waker, whole_in) = (path.clone(), out.clone(), waker.clone(), whole_in.clone());
        let started = std::time::Instant::now();
        std::thread::spawn(move || {
            let Ok(p) = vergence_decode::decode_preview(&path) else { return };
            let Some(f) = p.picture.frames.into_iter().next() else { return };
            let img = Image { width: p.picture.width, height: p.picture.height, rgba: f.rgba };
            let frames = vec![(0, pictures::pyramid(img))];
            std::thread::sleep(PREVIEW_AFTER.saturating_sub(started.elapsed()));
            // Under the results' lock, as the whole one is put in: never after it.
            let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
            if !whole_in.load(std::sync::atomic::Ordering::Relaxed) {
                out.push((id, Loaded::Preview { width: p.width, height: p.height, frames }));
                drop(out);
                waker.wake();
            }
        });
    }
    std::thread::spawn(move || {
        let stamp = time_of(&path);
        let loaded = match vergence_decode::decode_file(&path, None) {
            Ok(p) => {
                let (w, h) = (p.width, p.height);
                let still = p.frames.len() == 1;
                let frames = p
                    .frames
                    .into_iter()
                    .map(|f| {
                        let img = Image { width: w, height: h, rgba: f.rgba };
                        // Animations are small as a rule: one level each.
                        (f.delay_ms, if still { pictures::pyramid(img) } else { vec![Arc::new(img)] })
                    })
                    .collect();
                Loaded::Picture { width: w, height: h, frames, stamp }
            }
            Err(e) => Loaded::Problem {
                why: format!(
                    "“{}” could not be shown. {}.",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    sentence(&match &e {
                        vergence_decode::Error::Io(io) => vergence_widgets::words::io_problem(io),
                        other => other.to_string(),
                    })
                ),
                elsewhere: !matches!(e, vergence_decode::Error::Io(_)),
            },
        };
        {
            let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
            whole_in.store(true, std::sync::atomic::Ordering::Relaxed);
            out.push((id, loaded));
        }
        waker.wake();
    });
}

/// A reason as a sentence of its own: its first letter a capital, no full
/// stop at its end (the decoder's reasons are written to follow a colon).
fn sentence(why: &str) -> String {
    let why = why.trim().trim_end_matches('.');
    let mut letters = why.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// The app a file that is no picture belongs to: its program and its name.
fn app_for(mime: &str) -> Option<(&'static str, &'static str)> {
    if mime == "application/pdf" {
        // Documents are Reader's (Reader milestone 1).
        Some(("vergence-reader", "Reader"))
    } else if mime.starts_with("video/") || mime.starts_with("audio/") {
        Some(("vergence-player", "Media Player"))
    } else if vergence_types::is_a(mime, vergence_types::TEXT) {
        Some(("vergence-edit", "Text Editor"))
    } else {
        None
    }
}

/// A file that is no picture, given to the app it belongs to (by name: the
/// app chosen for its type may be Close-Up itself, which would hand it
/// back here for ever). Err: why it is still here, and whether the app
/// chosen for it might take it.
fn pass_on(path: &Path) -> Result<(), (String, bool)> {
    let mime = vergence_types::of_file(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match app_for(mime) {
        Some((program, app)) => match std::process::Command::new(program).arg(path).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                Ok(())
            }
            Err(e) => Err((format!("“{name}” opens in {app}, which could not be started: {e}"), false)),
        },
        None => {
            Err((format!("Close-Up shows pictures: “{name}” is {} ({mime}).", vergence_types::describe(mime)), true))
        }
    }
}

/// What was asked for, dealt out: the pictures as a set; the rest given to
/// their apps. With no pictures, the first file that could not be given
/// away (or a folder with no pictures in it), why, and whether the app
/// chosen for it might take it.
fn deal(paths: &[PathBuf]) -> (Option<set::Set>, Option<(PathBuf, String, bool)>) {
    let (set, others) = set::Set::sort(paths);
    let mut said = None;
    for p in &others {
        if let Err((why, elsewhere)) = pass_on(p) {
            eprintln!("vergence-closeup: {why}");
            said.get_or_insert((p.clone(), why, elsewhere));
        }
    }
    if set.is_none()
        && said.is_none()
        && let Some(dir) = paths.iter().find(|p| p.is_dir())
    {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        said = Some((dir.clone(), format!("There are no pictures in “{name}”."), false));
    }
    (set, said)
}

/// ~/.config/vergence/desktop.toml.
fn desktop_text() -> (String, Option<vergence_config::Stamp>) {
    // As in effect (the shipped defaults and the machine's under the
    // person's own); the writers here read the person's file alone.
    let p = vergence_widgets::prefs::desktop_path();
    (vergence_config::effective_text_with(p.as_deref()), Some(vergence_config::stamp_with(p.as_deref())))
}

/// The picture's place and the zoom it is drawn at: (zoom, x, y, w, h) in
/// points, for a place `r` at `scale`.
fn placed(
    r: Rect,
    scale: f32,
    (w, h): (u32, u32),
    zoom: Option<f32>,
    pan: (f32, f32),
    small_actual: bool,
) -> (f32, f32, f32, f32, f32) {
    let scale = scale.max(0.25);
    let z = zoom.unwrap_or_else(|| {
        let fit = (r.w * scale / w as f32).min(r.h * scale / h as f32);
        if small_actual { fit.min(1.0) } else { fit }
    });
    let (dw, dh) = (w as f32 * z / scale, h as f32 * z / scale);
    (z, r.x + (r.w - dw) / 2.0 + pan.0, r.y + (r.h - dh) / 2.0 + pan.1, dw, dh)
}

/// A pan kept so the picture cannot be lost: centered on an axis where it
/// is smaller than the place, else no edge further in than the place's.
fn clamp_pan(r: Rect, dw: f32, dh: f32, pan: (f32, f32)) -> (f32, f32) {
    let axis = |room: f32, size: f32, p: f32| {
        if size <= room { 0.0 } else { p.clamp(-(size - room) / 2.0, (size - room) / 2.0) }
    };
    (axis(r.w, dw, pan.0), axis(r.h, dh, pan.1))
}

/// The strip's thumbnails to ask for, of `n` with the picture shown at `at`:
/// as many as are kept, the nearest to the middle of what shows of the strip
/// first. `span`: its scroll's offset, all its content and what shows of it, in
/// points; unknown before the first layout, when it goes to the picture shown.
fn strip_order(n: usize, at: usize, span: Option<(f32, f32, f32)>) -> Vec<usize> {
    let middle = match span {
        // By its share of the content: the thumbnails are not all one width,
        // but far more are asked for than show.
        Some((offset, content, view)) if content > view => ((offset + view / 2.0) / content * n as f32) as usize,
        _ => at,
    };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|i| i.abs_diff(middle));
    order.truncate(vergence_thumbs::KEEP);
    order
}

struct Viewer {
    /// Why the last save did not happen, in words, shown under the picture
    /// until the next save or another picture (APP-30: never only stderr).
    not_saved: Option<String>,
    inbox: Inbox,
    loaded: Results,
    /// Readings asked for and not back yet: each one's number and file.
    asked: Vec<(u32, PathBuf)>,
    next_ask: u32,
    /// The pictures open and the place among them; None with nothing
    /// open, or one file that is no picture (the window says so).
    set: Option<set::Set>,
    shown: Option<Shown>,
    /// Pictures decoded and not shown: the ones either side of the place.
    kept: Vec<Kept>,
    /// Pictures beside the place whose reading ahead came to nothing (too
    /// large to keep, or not readable): not read ahead again.
    not_ahead: Vec<PathBuf>,
    desktop: String,
    stamp: Option<vergence_config::Stamp>,
    waker: Option<Waker>,
    /// The strip's thumbnails, made apart (from when the window can be
    /// woken), how many were made when last looked, and each picture's
    /// file time when its thumbnail was first asked for.
    thumbs: Option<vergence_thumbs::Thumbnailer>,
    thumbs_made: usize,
    thumb_stamps: std::cell::RefCell<std::collections::HashMap<PathBuf, Option<SystemTime>>>,
    /// Each thumbnail's width in the strip, once made: its place keeps it
    /// when the thumbnail is let go, so the strip does not shift.
    thumb_widths: std::cell::RefCell<std::collections::HashMap<PathBuf, f32>>,
    /// How far the strip is scrolled, and its size, as last told.
    strip_at: f32,
    strip_span: Option<vergence_widgets::ScrollSpan>,
    /// View > Thumbnails turned off: no strip for this window.
    strip_off: bool,
    scale: f32,
    /// The picture's place as last drawn, and the pointer in it.
    area: Rc<Cell<Rect>>,
    pointer: Rc<Cell<(f32, f32)>>,
    /// A drag: where it started and the pan then.
    drag: Option<((f32, f32), (f32, f32))>,
    /// A pinch begun over the picture: its spread at the last step.
    pinch: Option<f32>,
    /// Cropping: what the press under way took hold of.
    grab: Option<Grab>,
    last_press: Option<std::time::Instant>,
    prefs_open: Rc<Cell<bool>>,
    animating: bool,
    /// The picture has the whole screen.
    fullscreen: bool,
    /// The session is ending: what is open is kept for the next.
    ending: bool,
    /// What lies over the picture (the arrows at its sides; in the whole
    /// screen the tools at its foot) coming with the pointer and going
    /// after it rests.
    reveal: Reveal,
    /// The save question, while it is asked (an edited picture about to be
    /// left), and what follows its answer.
    asking: Option<(Rc<Cell<Option<Answer>>>, Then)>,
}

/// The save question's answers.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Answer {
    Save,
    Discard,
    Cancel,
}

/// "Save changes?", a modal dialog over the window, as Edit's. The answer
/// goes back through `answer` and a wake of the window.
struct SaveQuestion {
    name: String,
    copy: bool,
    answer: Rc<Cell<Option<Answer>>>,
    waker: Option<Waker>,
    theme: Theme,
}

impl Program for SaveQuestion {
    type Message = Answer;
    fn title(&self) -> String {
        "Save changes?".into()
    }
    fn app_id(&self) -> String {
        APP_ID.into()
    }
    fn theme(&self) -> Theme {
        self.theme.clone()
    }
    fn view(&self, _: &Theme) -> Element<Answer> {
        let b = |text: &str, a: Answer, look: ButtonLook| -> Element<Answer> {
            button(label(text).size(12.0)).look(look).padding(Padding::hv(4.0, 12.0)).on_press(a).name(text)
        };
        let save = if self.copy { "Save a Copy" } else { "Save" };
        let how = if self.copy { "Saved as a copy beside it; the original is kept. " } else { "" };
        panel(
            column(vec![
                label(format!("Save the changes to “{}”?", self.name))
                    .size(15.0)
                    .weight(600)
                    .wrap()
                    .width(Length::FILL),
                label(format!("{how}If you don't save them, they are lost.")).dim().wrap().width(Length::FILL),
                row(vec![
                    b("Don't save", Answer::Discard, ButtonLook::Normal),
                    vergence_widgets::space().width(Length::FILL),
                    b("Cancel", Answer::Cancel, ButtonLook::Normal),
                    b(save, Answer::Save, ButtonLook::Accent).takes_enter(),
                ])
                .spacing(8.0)
                .align(Align::Center)
                .width(Length::FILL),
            ])
            .spacing(10.0)
            .width(Length::FILL),
        )
        .padding(20.0)
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }
    fn update(&mut self, a: Answer, window: &mut Window) {
        self.answer.set(Some(a));
        window.close();
    }
    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: true,
            min: (420.0, 150.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            ..Default::default()
        }
    }
}

impl Drop for SaveQuestion {
    /// Answered or closed, the window hears of it.
    fn drop(&mut self) {
        if let Some(w) = &self.waker {
            w.wake();
        }
    }
}

#[derive(Debug, Clone)]
enum Msg {
    Touch(Touch),
    /// A command from the toolbar.
    Run(u32),
    /// A thumbnail of the strip pressed: the set's picture at that place.
    Go(usize),
    OpenWith,
    /// The part dragged out kept.
    Crop,
}

impl Viewer {
    fn new(inbox: Inbox) -> Viewer {
        let (desktop, stamp) = desktop_text();
        Viewer {
            not_saved: None,
            inbox,
            loaded: Arc::default(),
            asked: Vec::new(),
            next_ask: 0,
            set: None,
            shown: None,
            kept: Vec::new(),
            not_ahead: Vec::new(),
            desktop,
            stamp,
            waker: None,
            thumbs: None,
            thumbs_made: 0,
            thumb_stamps: Default::default(),
            thumb_widths: Default::default(),
            strip_at: 0.0,
            strip_span: None,
            strip_off: false,
            scale: 1.0,
            area: Rc::new(Cell::new(Rect::new(0.0, 0.0, 1.0, 1.0))),
            pointer: Rc::new(Cell::new((0.0, 0.0))),
            drag: None,
            pinch: None,
            grab: None,
            last_press: None,
            prefs_open: Rc::new(Cell::new(false)),
            animating: false,
            fullscreen: false,
            ending: false,
            reveal: Reveal::hidden(HIDE_AFTER),
            asking: None,
        }
    }

    fn setting(&self, key: &str) -> Option<String> {
        vergence_ui::table_value(&self.desktop, SECTION, key)
    }

    fn small_actual(&self) -> bool {
        self.setting("small-actual").as_deref() != Some("false")
    }

    fn reread(&mut self) -> bool {
        let (text, stamp) = desktop_text();
        if stamp == self.stamp {
            return false;
        }
        (self.desktop, self.stamp) = (text, stamp);
        true
    }

    /// A reading asked of a worker, unless one of the file is on its way.
    /// Before the window can be woken nothing is asked: `waker` asks then.
    fn ask(&mut self, path: &Path) {
        self.ask_as(path, false);
    }

    /// As `ask`, for the picture to be shown now: its preview too (`load`).
    fn ask_shown(&mut self, path: &Path) {
        self.ask_as(path, true);
    }

    fn ask_as(&mut self, path: &Path, quick: bool) {
        if self.asked.iter().any(|(_, p)| p == path) {
            return;
        }
        let Some(waker) = self.waker.clone() else { return };
        self.next_ask += 1;
        self.asked.push((self.next_ask, path.to_path_buf()));
        load(path.to_path_buf(), self.next_ask, self.loaded.clone(), waker, quick);
    }

    /// The set's place shown: from the pictures kept if it is among them
    /// and its file is as it was, else read. The picture left is kept, if
    /// it is as its file has it.
    fn show(&mut self) {
        let Some(path) = self.set.as_ref().map(|s| s.shown().to_path_buf()) else { return };
        if let Some(was) = self.shown.take()
            && !was.edited
            && let Content::Picture { width, height, frames } = was.content
        {
            self.kept.retain(|k| k.path != was.path);
            self.kept.push(Kept { path: was.path, stamp: was.stamp, width, height, frames });
        }
        let mut shown = Shown::loading(path.clone());
        if let Some(i) = self.kept.iter().position(|k| k.path == path) {
            let k = self.kept.swap_remove(i);
            if k.stamp == time_of(&path) {
                shown.stamp = k.stamp;
                shown.content = Content::Picture { width: k.width, height: k.height, frames: k.frames };
            }
        }
        if matches!(shown.content, Content::Loading) {
            self.ask_shown(&path);
        }
        self.shown = Some(shown);
        // Another picture: what was said of the last one's save goes.
        self.not_saved = None;
        self.drag = None;
        self.read_ahead();
    }

    /// The pictures kept brought down to the ones either side of the
    /// place; those of them not kept are asked for, once the one shown is
    /// in (a run of steps reads what it lands on first).
    fn read_ahead(&mut self) {
        let near = self.set.as_ref().map(|s| s.near()).unwrap_or_default();
        self.kept.retain(|k| near.contains(&k.path));
        if self.shown.as_ref().is_none_or(|s| s.content.waiting()) {
            return;
        }
        for p in near {
            if !self.kept.iter().any(|k| k.path == p) && !self.not_ahead.contains(&p) {
                self.ask(&p);
            }
        }
    }

    /// A set opened in place of what there was.
    fn open(&mut self, set: set::Set) {
        self.set = Some(set);
        self.not_ahead.clear();
        self.show();
    }

    /// A file that is no picture said so in the window, alone.
    fn problem(&mut self, path: PathBuf, why: String, elsewhere: bool) {
        let mut shown = Shown::loading(path);
        shown.content = Content::Problem { why, elsewhere };
        self.set = None;
        self.kept.clear();
        self.shown = Some(shown);
        // Another picture: what was said of the last one's save goes.
        self.not_saved = None;
    }

    /// Files to show (handed over, chosen in Open…, dropped): the pictures
    /// among them take the window, the rest go to their own apps. With no
    /// pictures the window stays as it was, or with nothing in it says
    /// why. True if pictures were taken.
    fn take(&mut self, paths: &[PathBuf], window: &mut Window) -> bool {
        match deal(paths) {
            (Some(set), _) => {
                self.leave(Then::Open(set), window);
                true
            }
            (None, Some((path, why, elsewhere))) if self.set.is_none() => {
                self.problem(path, why, elsewhere);
                false
            }
            _ => false,
        }
    }

    /// `then`, once the picture shown may be left: at once, unless it has
    /// edits not saved, which are asked about first (as Edit asks: a modal
    /// dialog; its answer comes back through `woken`).
    fn leave(&mut self, then: Then, window: &mut Window) {
        let Some(s) = self.shown.as_ref().filter(|s| s.edited) else { return self.act(then, window) };
        if self.asking.is_some() {
            return;
        }
        let answer = Rc::new(Cell::new(None));
        let q = SaveQuestion {
            name: s.name(),
            copy: s.save_way().copy(),
            answer: answer.clone(),
            waker: self.waker.clone(),
            theme: self.theme(),
        };
        self.asking = Some((answer, then));
        window.open_window(vergence_widgets::window(q));
    }

    fn act(&mut self, then: Then, window: &mut Window) {
        match then {
            Then::Close => return window.close(),
            Then::Step(by) => {
                if let Some(set) = self.set.as_mut() {
                    set.refresh();
                    set.step(by);
                }
                self.show();
            }
            Then::Go(to) => {
                if let Some(set) = self.set.as_mut() {
                    set.refresh();
                    set.go(to);
                }
                self.show();
            }
            Then::Open(set) => self.open(set),
        }
        self.arm_animation(window);
        window.redraw();
    }

    /// The next or previous picture of the set, where there is one.
    fn step(&mut self, by: isize, window: &mut Window) {
        if self.set.as_ref().is_some_and(|s| s.len() > 1) {
            self.leave(Then::Step(by), window);
        }
    }

    /// The front picture's zoom as drawn now.
    fn zoom_now(&self) -> Option<f32> {
        let t = self.shown.as_ref()?;
        let Content::Picture { width, height, .. } = &t.content else { return None };
        Some(placed(self.area.get(), self.scale, (*width, *height), t.zoom, t.pan, self.small_actual()).0)
    }

    /// Zoom to `z` keeping the point `at` (in the place) where it is.
    fn zoom_to(&mut self, z: f32, at: Option<(f32, f32)>) {
        let (r, scale, small) = (self.area.get(), self.scale, self.small_actual());
        let Some(now) = self.zoom_now() else { return };
        let Some(t) = self.shown.as_mut() else { return };
        let Content::Picture { width, height, .. } = &t.content else { return };
        let (w, h) = (*width, *height);
        let z = z.clamp(MIN_ZOOM, MAX_ZOOM);
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let (px, py) = at.unwrap_or((cx, cy));
        let k = z / now;
        let pan = ((px - cx) - (px - cx - t.pan.0) * k, (py - cy) - (py - cy - t.pan.1) * k);
        t.zoom = Some(z);
        let (_, _, _, dw, dh) = placed(r, scale, (w, h), Some(z), (0.0, 0.0), small);
        t.pan = clamp_pan(r, dw, dh, pan);
    }

    fn fit(&mut self) {
        if let Some(t) = self.shown.as_mut() {
            t.zoom = None;
            t.pan = (0.0, 0.0);
        }
    }

    fn turn(&mut self, left: bool) {
        let Some(t) = self.shown.as_mut() else { return };
        if let Content::Picture { width, height, frames } = &mut t.content {
            // A still picture's turn can be saved; an animation's is for looking.
            if frames.len() == 1 {
                t.edited = true;
                t.turns = (t.turns + if left { 3 } else { 1 }) % 4;
                // Asked once a picture: a turn of none is the question
                // "can its tag be set?" (the helper walks the file; a
                // moment, on the first turn only).
                if t.tag_settable.is_none() && vergence_types::of_file(&t.path) == "image/jpeg" {
                    t.tag_settable = Some(vergence_decode::jpeg_turned(&t.path, 0).is_ok());
                }
            }
            t.crop = None;
            for (_, levels) in frames.iter_mut() {
                for l in levels.iter_mut() {
                    *l = Arc::new(pictures::turn(l, left));
                }
            }
            std::mem::swap(width, height);
            t.pan = (0.0, 0.0);
        }
    }

    /// In crop mode, a point of the picture area as the picture's pixel
    /// (clamped to it); None when not cropping.
    fn crop_point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let t = self.shown.as_ref()?;
        t.crop?;
        let Content::Picture { width, height, .. } = &t.content else { return None };
        let size = (*width, *height);
        Some(picture_pixel(self.area.get(), self.scale, size, t.zoom, t.pan, self.small_actual(), (x, y)).0)
    }

    /// How near a press must be to an edge of the part to take hold of it,
    /// in the picture's pixels: ten points on the screen, at this zoom.
    fn crop_reach(&self) -> f32 {
        let Some(t) = self.shown.as_ref() else { return 0.0 };
        let Content::Picture { width, height, .. } = &t.content else { return 0.0 };
        let size = (*width, *height);
        picture_pixel(self.area.get(), self.scale, size, t.zoom, t.pan, self.small_actual(), (0.0, 0.0)).1
    }

    /// Crop mode on (or off, letting go of a part dragged out).
    fn crop_toggle(&mut self) {
        // With a part the person dragged out, the tool (and C) is "crop
        // it": the tool is what a hand reaches for after dragging, and
        // letting go of the part is Escape's. With the part crop mode began
        // with, untouched, the tool is its switch: off again.
        if self.shown.as_ref().is_some_and(|t| t.crop_drawn && matches!(t.crop, Some(Some(_)))) {
            return self.crop_apply();
        }
        let Some(t) = self.shown.as_mut() else { return };
        t.crop_drawn = false;
        t.crop = match &t.content {
            // Crop mode begins with the middle half of the picture marked:
            // what a crop looks like, there to keep with Enter or to draw
            // over with a part of one's own.
            Content::Picture { width, height, frames } if t.crop.is_none() && frames.len() == 1 => {
                let (w, h) = (*width as f32, *height as f32);
                Some(Some((w / 4.0, h / 4.0, w * 3.0 / 4.0, h * 3.0 / 4.0)))
            }
            _ => None,
        };
    }

    /// Crop mode left, a part dragged out let go of.
    fn crop_cancel(&mut self) {
        if let Some(t) = self.shown.as_mut() {
            t.crop = None;
            t.crop_drawn = false;
        }
    }

    /// The part dragged out kept, the rest cut away (each level made again
    /// from the whole).
    fn crop_apply(&mut self) {
        let Some(t) = self.shown.as_mut() else { return };
        let Some(Some((ax, ay, bx, by))) = t.crop else { return };
        let Content::Picture { width, height, frames } = &mut t.content else { return };
        // The part is where the drag began and where it ended, whichever way
        // it went (dragged up or to the left, it cropped nothing).
        let (x0, y0) = (ax.min(bx).max(0.0).round() as u32, ay.min(by).max(0.0).round() as u32);
        let (x1, y1) = ((ax.max(bx).round() as u32).min(*width), (ay.max(by).round() as u32).min(*height));
        if x1 <= x0 + 1 || y1 <= y0 + 1 {
            // Too small to be a picture: crop mode stays, for another drag.
            t.crop = Some(None);
            t.crop_drawn = false;
            return;
        }
        let Some(full) = frames.first().and_then(|f| f.1.first()).cloned() else { return };
        let cut = pictures::crop(&full, x0, y0, x1 - x0, y1 - y0);
        *width = cut.width;
        *height = cut.height;
        frames[0].1 = pictures::pyramid(cut);
        t.edited = true;
        t.cropped = true;
        t.crop_drawn = false;
        t.crop = None;
        t.zoom = None;
        t.pan = (0.0, 0.0);
    }

    /// Saves the front picture's edits, the original replaced only where
    /// nothing is lost by it ([`SaveWay`]): a JPEG only turned, turned in its
    /// place by its orientation tag; a JPEG cropped, as a JPEG copy beside it;
    /// any other kind as a PNG copy beside it. A copy is what the window then shows. Err: why not, in words that
    /// say what was left as it was (shown in the window, APP-30).
    fn save(&mut self) -> Result<(), String> {
        let Some(t) = self.shown.as_mut() else { return Ok(()) };
        let Content::Picture { frames, .. } = &t.content else { return Ok(()) };
        let Some(full) = frames.first().and_then(|f| f.1.first()).cloned() else { return Ok(()) };
        // A decoder's or the disk's error, in a person's words.
        let words = |e: vergence_decode::Error| match e {
            vergence_decode::Error::Io(io) => vergence_widgets::words::io_write_problem(&io),
            other => other.to_string(),
        };
        let mut way = t.save_way();
        if way == SaveWay::JpegTag {
            // Turned all the way round: the file is as the picture is.
            let done = if t.turns == 0 {
                Ok(())
            } else {
                match vergence_decode::jpeg_turned(&t.path, t.turns) {
                    Ok(bytes) => {
                        pictures::write_file(&bytes, &t.path).map_err(|e| vergence_widgets::words::io_write_problem(&e))
                    }
                    // A JPEG whose tag cannot be set (EXIF data without one):
                    // a copy, as for a crop.
                    Err(vergence_decode::Error::Refused(why)) => {
                        eprintln!("vergence-closeup: {} is not turned in place ({why}): a copy", t.path.display());
                        way = SaveWay::JpegCopy;
                        t.tag_settable = Some(false);
                        Ok(())
                    }
                    Err(e) => Err(words(e)),
                }
            };
            if let Err(e) = done {
                eprintln!("vergence-closeup: not saved to {}: {e}", t.path.display());
                return Err(format!("{} was not saved: {e} The file is as it was.", t.name()));
            }
        }
        let to = match way {
            SaveWay::JpegTag => t.path.clone(),
            SaveWay::JpegCopy => pictures::copy_name(&t.path, "jpg"),
            SaveWay::PngCopy => pictures::copy_name(&t.path, "png"),
        };
        let wrote = match way {
            SaveWay::JpegTag => Ok(()),
            SaveWay::PngCopy => {
                pictures::save_png(&full, &to).map_err(|e| vergence_widgets::words::io_write_problem(&e))
            }
            SaveWay::JpegCopy => vergence_decode::jpeg_from(full.width, full.height, &full.rgba, JPEG_QUALITY)
                .map_err(words)
                .and_then(|bytes| {
                    pictures::write_file(&bytes, &to).map_err(|e| vergence_widgets::words::io_write_problem(&e))
                }),
        };
        match wrote {
            Ok(()) => {
                // A copy joins the set after its original, so the arrows and
                // the strip reach it.
                if way.copy()
                    && let Some(set) = self.set.as_mut()
                {
                    set.saved_as(&t.path, &to);
                }
                // Its thumbnail in the strip is of the file as it was.
                self.thumb_stamps.borrow_mut().remove(&to);
                t.stamp = time_of(&to);
                t.path = to;
                t.edited = false;
                t.turns = 0;
                t.cropped = false;
                t.tag_settable = None;
                Ok(())
            }
            Err(e) => {
                eprintln!("vergence-closeup: not saved to {}: {e}", to.display());
                let what = if way.copy() { "A copy" } else { "The picture" };
                Err(format!("{what} could not be saved: {e} {} is as it was; the edits are still here.", t.name()))
            }
        }
    }

    /// Saves, and keeps what to say if it did not (shown in the status line).
    fn save_said(&mut self) -> bool {
        match self.save() {
            Ok(()) => {
                self.not_saved = None;
                true
            }
            Err(why) => {
                self.not_saved = Some(why);
                false
            }
        }
    }

    fn open_dialog(&mut self, window: &mut Window) {
        let inbox = self.inbox.clone();
        let waker = self.waker.clone();
        let dir = self.shown.as_ref().and_then(|t| t.path.parent().map(Path::to_path_buf));
        let mut d = vergence_widgets::filedialog::FileDialog::open(APP_ID, "Open", self.theme(), move |paths| {
            if !paths.is_empty() {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).push(paths);
                if let Some(w) = &waker {
                    w.wake();
                }
            }
        })
        .multiple(true)
        .filters(vec![vergence_widgets::filedialog::Filter::of_types("Pictures", &["image/*"])]);
        if let Some(dir) = dir {
            d = d.folder(&dir);
        }
        window.open_window(vergence_widgets::window(d));
    }

    fn open_settings(&mut self, window: &mut Window) {
        if self.prefs_open.get() {
            return;
        }
        let waker = self.waker.clone();
        let prefs = Prefs::new("Close-Up", APP_ID, SECTION, true, Box::new(CloseupRows), self.prefs_open.clone())
            .on_write(move || {
                if let Some(w) = &waker {
                    w.wake();
                }
            });
        window.open_window(vergence_widgets::window(prefs));
    }

    /// The file shown with the app chosen for it (by the server, as FileView will).
    fn open_with(&self) {
        let Some(t) = self.shown.as_ref() else { return };
        let _ = std::process::Command::new("vergence-open").arg(&t.path).spawn();
    }

    /// Animations: the next frame after the front one's delay.
    fn arm_animation(&mut self, window: &mut Window) {
        let animate = self.setting("animate").as_deref() != Some("false");
        let delay = self.shown.as_ref().and_then(|t| match &t.content {
            Content::Picture { frames, .. } if frames.len() > 1 && animate => frames.get(t.frame).map(|f| f.0.max(20)),
            _ => None,
        });
        match delay {
            Some(ms) if !self.animating => {
                self.animating = true;
                window.wake_after(ANIM_TIMER, std::time::Duration::from_millis(ms as u64));
            }
            None if self.animating => {
                self.animating = false;
                window.cancel_timer(ANIM_TIMER);
            }
            _ => {}
        }
    }

    fn run(&mut self, id: u32, window: &mut Window) {
        match id {
            cmd::OPEN => self.open_dialog(window),
            cmd::CLOSE_TAB => window.close(),
            cmd::THUMBNAILS => self.strip_off = !self.strip_off,
            cmd::ZOOM_IN => {
                if let Some(z) = self.zoom_now() {
                    self.zoom_to(z * 1.25, None);
                }
            }
            cmd::ZOOM_OUT => {
                if let Some(z) = self.zoom_now() {
                    self.zoom_to(z / 1.25, None);
                }
            }
            cmd::FIT => self.fit(),
            cmd::ACTUAL => self.zoom_to(1.0, None),
            cmd::TURN_RIGHT => self.turn(false),
            cmd::TURN_LEFT => self.turn(true),
            cmd::CROP => self.crop_toggle(),
            cmd::FULLSCREEN => self.set_fullscreen(!self.fullscreen, window),
            cmd::SAVE => {
                self.save_said();
            }
            cmd::NEXT => self.step(1, window),
            cmd::PREVIOUS => self.step(-1, window),
            cmd::OPEN_WITH => self.open_with(),
            cmd::SETTINGS => self.open_settings(window),
            cmd::ABOUT => {
                let about = vergence_widgets::about::About::new(
                    APP_ID,
                    "Close-Up",
                    env!("CARGO_PKG_VERSION"),
                    "Pictures in full (PNG, JPEG, GIF, WebP, BMP, SVG), decoded apart from the app: one, a folder of them, or the ones you chose. The step after FileView's Preview.",
                    self.theme(),
                );
                window.open_window(vergence_widgets::window(about));
            }
            _ => {}
        }
        self.arm_animation(window);
        window.redraw();
    }

    fn picture_view(&self, t: &Shown, width: u32, height: u32, frames: &[(u32, Vec<Arc<Image>>)]) -> Element<Msg> {
        let levels = frames.get(t.frame).or(frames.first()).map(|f| f.1.clone()).unwrap_or_default();
        let (zoom, pan, scale, small) = (t.zoom, t.pan, self.scale, self.small_actual());
        let crop = t.crop.flatten();
        // Crop mode with nothing dragged out yet: the whole picture framed,
        // so it is plain that a part of it is about to be chosen.
        let about_to_crop = matches!(t.crop, Some(None));
        // In the whole screen the picture stands on black, whatever is chosen for a window.
        let ground = match self.setting("ground").as_deref() {
            _ if self.fullscreen => Some(Color::rgb(0, 0, 0)),
            Some("light") => Some(Color::rgb(0xf2, 0xf2, 0xf2)),
            Some("window") => None,
            _ => Some(Color::rgb(0x1c, 0x1c, 0x1e)),
        };
        let area = self.area.clone();
        let chooser_area = self.area.clone();
        let waker = self.waker.clone();
        let view = drawing(move |scene, _, r, theme| {
            // A new place (the first frame, a resize): the status line's zoom
            // is worked out from it, so the window looks again.
            if area.get() != r {
                area.set(r);
                if let Some(w) = &waker {
                    w.wake();
                }
            }
            scene.push_clip(r, 0.0);
            scene.fill(r, ground.unwrap_or(theme.page));
            let (_, x, y, dw, dh) = placed(r, scale, (width, height), zoom, pan, small);
            let dest = Rect::new(x, y, dw, dh);
            // Transparency shows over a checkerboard, under the picture only.
            let cell = 8.0;
            let vis = Rect::new(
                dest.x.max(r.x),
                dest.y.max(r.y),
                (dest.x + dest.w).min(r.x + r.w) - dest.x.max(r.x),
                (dest.y + dest.h).min(r.y + r.h) - dest.y.max(r.y),
            );
            if vis.w > 0.0 && vis.h > 0.0 {
                scene.push_clip(vis, 0.0);
                scene.fill(vis, Color::rgb(0xcc, 0xcc, 0xcc));
                let (x0, y0) = (((vis.x - dest.x) / cell).floor() as i32, ((vis.y - dest.y) / cell).floor() as i32);
                let (x1, y1) =
                    (((vis.x + vis.w - dest.x) / cell).ceil() as i32, ((vis.y + vis.h - dest.y) / cell).ceil() as i32);
                if ((x1 - x0) as i64 * (y1 - y0) as i64) < 40_000 {
                    for cy in y0..y1 {
                        for cx in x0..x1 {
                            if (cx + cy) % 2 == 0 {
                                let c = Rect::new(dest.x + cx as f32 * cell, dest.y + cy as f32 * cell, cell, cell);
                                scene.fill(c, Color::rgb(0xee, 0xee, 0xee));
                            }
                        }
                    }
                }
                scene.pop_clip();
            }
            if let Some(level) = pictures::level_for(&levels, dw * scale) {
                let id = scene.image(level.clone());
                scene.draw_image(id, dest, 1.0);
            }
            // The part to keep while cropping: the rest dimmed, an outline.
            if let Some((x0, y0, x1, y1)) = crop {
                let (kx, ky) = (dw / width as f32, dh / height as f32);
                let (ax, bx) = (dest.x + x0.min(x1) * kx, dest.x + x0.max(x1) * kx);
                let (ay, by) = (dest.y + y0.min(y1) * ky, dest.y + y0.max(y1) * ky);
                let dim = Color::rgba(0, 0, 0, 140);
                scene.fill(Rect::new(dest.x, dest.y, dest.w, ay - dest.y), dim);
                scene.fill(Rect::new(dest.x, by, dest.w, dest.y + dest.h - by), dim);
                scene.fill(Rect::new(dest.x, ay, ax - dest.x, by - ay), dim);
                scene.fill(Rect::new(bx, ay, dest.x + dest.w - bx, by - ay), dim);
                crop_frame(scene, Rect::new(ax, ay, bx - ax, by - ay));
            } else if about_to_crop {
                crop_frame(scene, dest);
            }
            scene.pop_clip();
        })
        .on_touch(|t| Some(Msg::Touch(t)))
        .width(Length::FILL)
        .height(Length::FILL);
        // In crop mode the pointer says what a press there takes hold of:
        // the crosshair for a new part, the hand for the part whole, an
        // edge's or corner's arrows. Outside it, the arrow.
        let Some(part) = t.crop else { return view };
        view.part_chooser(move |x, y| {
            let (at, reach) = picture_pixel(chooser_area.get(), scale, (width, height), zoom, pan, small, (x, y));
            match part.map(|p| grab_at(p, at, reach)) {
                None | Some(Grab::New) => Over::Outside,
                Some(Grab::Whole { .. }) => Over::Inside,
                Some(Grab::Edges { left, right, top, bottom }) => {
                    Over::Edge(vergence_ui::Edges { left, right, top, bottom })
                }
            }
        })
    }

    /// The toolbar, where the server cannot draw the tools in the bar:
    /// through the set, zoom, turn; Open at the end.
    fn toolbar(&self, t: &Shown, th: &Theme) -> Element<Msg> {
        use vergence_widgets::toolbar::{Icon, flexible, group, toggle, tool, toolbar};
        let picture = matches!(t.content, Content::Picture { .. });
        let still = matches!(&t.content, Content::Picture { frames, .. } if frames.len() == 1);
        let on = |c: u32| picture.then_some(Msg::Run(c));
        let many = self.set.as_ref().is_some_and(|s| s.len() > 1);
        let step = |c: u32| many.then_some(Msg::Run(c));
        let items = vec![
            group(vec![
                tool(Icon::Previous, "Previous picture", step(cmd::PREVIOUS)),
                tool(Icon::Next, "Next picture", step(cmd::NEXT)),
            ]),
            group(vec![
                tool(Icon::ZoomOut, "Zoom out", on(cmd::ZOOM_OUT)),
                tool(Icon::ZoomIn, "Zoom in", on(cmd::ZOOM_IN)),
                if picture {
                    toggle(Icon::Fit, "Fit to the window", t.zoom.is_none(), Msg::Run(cmd::FIT))
                } else {
                    tool(Icon::Fit, "Fit to the window", None)
                },
                if picture {
                    toggle(Icon::Actual, "Actual size", actual(t.zoom), Msg::Run(cmd::ACTUAL))
                } else {
                    tool(Icon::Actual, "Actual size", None)
                },
            ]),
            group(vec![
                tool(Icon::TurnLeft, "Turn left", on(cmd::TURN_LEFT)),
                tool(Icon::TurnRight, "Turn right", on(cmd::TURN_RIGHT)),
                if still {
                    toggle(Icon::Crop, "Crop", t.crop.is_some(), Msg::Run(cmd::CROP))
                } else {
                    tool(Icon::Crop, "Crop", None)
                },
            ]),
            flexible(),
            if self.set.as_ref().is_some_and(|s| s.several() && s.len() > 1) {
                toggle(Icon::Grid, "Thumbnails", !self.strip_off, Msg::Run(cmd::THUMBNAILS))
            } else {
                tool(Icon::Grid, "Thumbnails", None)
            },
            tool(Icon::Fullscreen, "Whole screen", on(cmd::FULLSCREEN)),
            tool(Icon::Open, "Open…", Some(Msg::Run(cmd::OPEN))),
        ];
        toolbar(items, th)
    }

    fn set_fullscreen(&mut self, on: bool, window: &mut Window) {
        self.fullscreen = on;
        window.set_fullscreen(on);
    }

    /// Whether what lies over the picture shows now: while the pointer is
    /// over the picture and has moved not long ago, or rests where they
    /// are (a side).
    fn over_shown(&self) -> bool {
        let Some((x, y)) = self.reveal.pointer() else { return false };
        let r = self.area.get();
        if x < r.x || x > r.x + r.w || y < r.y || y > r.y + r.h {
            return false;
        }
        let on_them = x < r.x + SIDE || x > r.x + r.w - SIDE;
        self.reveal.shown(on_them)
    }

    /// Looks whether what lies over the picture has just come or gone, and
    /// starts its fade if so. True if it turned.
    fn over_turned(&mut self) -> bool {
        let (shown, reduced) = (self.over_shown(), self.theme().reduced_motion);
        self.reveal.turned(shown, reduced)
    }

    /// What lies over the picture while the pointer is about: an arrow at
    /// each side where there is a picture to step to. The whole screen has
    /// nothing more over the picture: its tools are the bar's, which the
    /// server brings back while the pointer is at the head of the screen.
    /// None while nothing of it shows.
    fn over(&self, t: &Theme) -> Option<Element<Msg>> {
        let many = self.set.as_ref().is_some_and(|s| s.len() > 1);
        if !many {
            return None;
        }
        let opacity = self.reveal.opacity(self.over_shown());
        if opacity <= 0.0 {
            return None;
        }
        // On a veil of the window's ground, so they read on any picture.
        let veil = Color { a: 214, ..t.ground() };
        let edge = Color { a: 40, ..t.text };
        let arrow = |mark: Mark, name: &str, c: u32| -> Element<Msg> {
            panel(transport(mark, ARROW, name, Some(Msg::Run(c)), t))
                .radius(ARROW / 2.0 + 4.0)
                .padding(4.0)
                .color(veil)
                .edge(edge, 1.0)
        };
        let sides = row(vec![
            arrow(Mark::StepBack, "Previous", cmd::PREVIOUS),
            space().width(Length::FILL),
            arrow(Mark::StepOn, "Next", cmd::NEXT),
        ])
        .align(Align::Center)
        .padding(Padding::hv(0.0, 14.0))
        .width(Length::FILL)
        .height(Length::FILL);
        Some(stack(vec![sides]).width(Length::FILL).height(Length::FILL).opacity(opacity))
    }

    /// The strip's thumbnails asked for: those about what shows of it, nearest first.
    fn ask_thumbs(&self) {
        let Some((thumbs, set)) = self.thumbs.as_ref().zip(self.set.as_ref()) else { return };
        let span = self.strip_span.map(|s| (self.strip_at, s.content, s.view));
        let mut stamps = self.thumb_stamps.borrow_mut();
        thumbs.ask(strip_order(set.len(), set.place(), span).into_iter().map(|i| {
            let p = &set.files()[i];
            (p.clone(), *stamps.entry(p.clone()).or_insert_with(|| time_of(p)))
        }));
    }

    /// A picture's thumbnail for the strip, if made and still kept.
    fn thumb(&self, p: &Path) -> Option<Arc<Image>> {
        let stamp = *self.thumb_stamps.borrow().get(p)?;
        self.thumbs.as_ref()?.get(p, stamp).flatten()
    }

    /// The strip along the window's foot, for pictures opened as several
    /// (a selection, a folder): each one's thumbnail, the one shown marked
    /// and kept in sight, one pressed shown. None for a picture opened
    /// alone, in the whole screen, or with View > Thumbnails off.
    fn strip(&self) -> Option<Element<Msg>> {
        let set = self.set.as_ref().filter(|s| s.several() && s.len() > 1)?;
        if self.strip_off || self.fullscreen {
            return None;
        }
        let at = set.place();
        self.ask_thumbs();
        let mut widths = self.thumb_widths.borrow_mut();
        let thumbs = set
            .files()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                // As wide as the picture's shape asks, within reason for a
                // panorama or a tall scan; a square until it is made.
                let (w, inner): (f32, Element<Msg>) = match self.thumb(p) {
                    Some(img) => {
                        let w = (THUMB * img.width as f32 / img.height.max(1) as f32).clamp(THUMB / 2.0, THUMB * 2.0);
                        widths.insert(p.clone(), w);
                        (w, picture(img).width(Length::Fixed(w)).height(Length::Fixed(THUMB)))
                    }
                    None => {
                        let w = widths.get(p).copied().unwrap_or(THUMB);
                        (w, space().width(Length::Fixed(w)).height(Length::Fixed(THUMB)))
                    }
                };
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let b = button(inner)
                    // The toolkit's own looks: the one shown stands on the accent
                    // (a frame of it around the picture), the rest on nothing.
                    .look(if i == at { ButtonLook::Chosen } else { ButtonLook::Plain })
                    .padding(3.0)
                    .on_press(Msg::Go(i))
                    .name(name)
                    .key(i as u64)
                    .width(Length::Fixed(w + 6.0))
                    .height(Length::Fixed(THUMB + 6.0));
                if i == at { b.keep_in_view() } else { b }
            })
            .collect();
        Some(scroll(row(thumbs).spacing(6.0).padding(Padding::all(6.0))).across().name("Thumbnails"))
    }

    fn status(&self, t: &Shown, th: &Theme) -> Element<Msg> {
        let mut items: Vec<Element<Msg>> = vec![label(t.name()).size(12.0).width(Length::FILL)];
        match &t.content {
            Content::Picture { width, height, frames } => {
                items.push(label(format!("{width} × {height}")).size(12.0).dim());
                if frames.len() > 1 {
                    items.push(label(format!("Frame {} of {}", t.frame + 1, frames.len())).size(12.0).dim());
                }
                items.push(label(vergence_types::describe(vergence_types::of_file(&t.path))).size(12.0).dim());
                if let Some(z) = self.zoom_now() {
                    items.push(
                        label(format!("{:.0}%{}", z * 100.0, if t.zoom.is_none() { " (fitted)" } else { "" }))
                            .size(12.0)
                            .dim(),
                    );
                }
                if let Some(set) = self.set.as_ref().filter(|s| s.len() > 1) {
                    items.push(label(format!("{} of {}", set.place() + 1, set.len())).size(12.0).dim());
                }
                match t.crop {
                    Some(None) => items.push(label("Drag over the part to keep  ·  Esc cancels").size(12.0).dim()),
                    Some(Some(_)) => {
                        let hint = "Drag its edges or the part itself  ·  Enter crops  ·  Esc cancels";
                        items.push(label(hint).size(12.0).dim());
                        items.push(
                            button(label("Crop").size(12.0))
                                .look(ButtonLook::Accent)
                                .padding(Padding::hv(2.0, 10.0))
                                .on_press(Msg::Crop)
                                .name("Crop"),
                        );
                    }
                    None => {}
                }
                if t.edited {
                    let what = t.save_way().word();
                    items.push(
                        button(label(what).size(12.0))
                            .padding(Padding::hv(2.0, 10.0))
                            .on_press(Msg::Run(cmd::SAVE))
                            .name(what),
                    );
                }
            }
            // The whole picture still to come: the one shown is its preview.
            Content::Preview { .. } => items.push(label("Opening…").size(12.0).dim()),
            _ => {}
        }
        let line = row(items).spacing(14.0).align(Align::Center).width(Length::FILL);
        let body = match &self.not_saved {
            Some(why) => column(vec![
                line,
                row(vec![
                    vergence_widgets::marks::chip(th, "Not saved", vergence_widgets::marks::Chip::Bad),
                    label(why.clone()).size(12.0).wrap().width(Length::FILL),
                ])
                .spacing(10.0)
                .align(Align::Center)
                .width(Length::FILL),
            ])
            .spacing(4.0)
            .width(Length::FILL),
            None => line,
        };
        panel(body).radius(0.0).padding(Padding { top: 3.0, bottom: 3.0, left: 12.0, right: 12.0 }).width(Length::FILL)
    }
}

impl Program for Viewer {
    type Message = Msg;

    fn title(&self) -> String {
        self.shown.as_ref().map(Shown::name).unwrap_or_else(|| "Close-Up".into())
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

    /// The window draws under its bar: in the whole screen the picture has
    /// that strip too (and an in-window toolbar is one band with the bar).
    fn under_bar(&self) -> bool {
        true
    }

    /// The title bar: the picture's name, and with it the tools, where the
    /// server can draw them (through the set, zoom, turn and crop before
    /// the name; the whole screen and Open after it). In the whole screen
    /// it is left out (the server shows it again whenever the pointer is
    /// where it belongs).
    fn bar_row(&self) -> Option<BarRow> {
        use vergence_widgets::toolbar::Icon;
        if !vergence_ui::bar_tools() {
            return Some(BarRow::title().hidden(self.fullscreen));
        }
        let t = self.shown.as_ref();
        let picture = t.is_some_and(|t| matches!(t.content, Content::Picture { .. }));
        let still = t.is_some_and(|t| matches!(&t.content, Content::Picture { frames, .. } if frames.len() == 1));
        let many = self.set.as_ref().is_some_and(|s| s.len() > 1);
        let several = self.set.as_ref().is_some_and(|s| s.several() && s.len() > 1);
        let tool = |c: u32, icon: Icon, name: &str, enabled: bool| {
            let mut b = BarRow::tool(c, icon, name);
            b.enabled = enabled;
            b
        };
        let toggle = |c: u32, icon: Icon, name: &str, on: bool, enabled: bool| {
            let mut b = BarRow::toggle(c, icon, name, on && enabled);
            b.enabled = enabled;
            b
        };
        // A gap before it: the first of a group.
        let apart = |b: vergence_ui::BarButton| vergence_ui::BarButton { gap: true, ..b };
        // The picture's tools stand centered in the bar, which shows no
        // title (the status line names the picture; the window keeps its
        // title for the dock and the switcher) and is a little taller than
        // the desktop's, as AlbumWall's is. The whole screen and Open at
        // its end.
        let bar = BarRow::centered(vec![
            tool(cmd::PREVIOUS, Icon::Previous, "Previous picture", many),
            tool(cmd::NEXT, Icon::Next, "Next picture", many),
            apart(tool(cmd::ZOOM_OUT, Icon::ZoomOut, "Zoom out", picture)),
            tool(cmd::ZOOM_IN, Icon::ZoomIn, "Zoom in", picture),
            toggle(cmd::FIT, Icon::Fit, "Fit to the window", t.is_some_and(|t| t.zoom.is_none()), picture),
            toggle(cmd::ACTUAL, Icon::Actual, "Actual size", t.is_some_and(|t| actual(t.zoom)), picture),
            apart(tool(cmd::TURN_LEFT, Icon::TurnLeft, "Turn left", picture)),
            tool(cmd::TURN_RIGHT, Icon::TurnRight, "Turn right", picture),
            toggle(cmd::CROP, Icon::Crop, "Crop", t.is_some_and(|t| t.crop.is_some()), still),
        ])
        .trail(toggle(cmd::THUMBNAILS, Icon::Grid, "Thumbnails", !self.strip_off, several && !self.fullscreen))
        // On while the picture has the whole screen: pressed there, it leaves.
        .trail(toggle(
            cmd::FULLSCREEN,
            Icon::Fullscreen,
            if self.fullscreen { "Leave the whole screen" } else { "Whole screen" },
            self.fullscreen,
            picture,
        ))
        .trail(tool(cmd::OPEN, Icon::Open, "Open…", true))
        .height(BAR_POINTS)
        .hidden(self.fullscreen);
        Some(bar)
    }

    /// The server took the window out of the whole screen (the bar's Leave
    /// whole screen) or into it: what is drawn follows.
    fn fullscreen(&mut self, on: bool, _window: &mut Window) {
        self.fullscreen = on;
    }

    /// One of the bar's tools pressed: each has its command's number.
    fn bar_button(&mut self, id: u32, window: &mut Window) {
        self.run(id, window);
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let Some(tab) = self.shown.as_ref() else {
            return panel(label("Nothing open: Ctrl+O opens a picture.").size(13.0).dim())
                .padding(Padding { top: t.top + 24.0, bottom: 24.0, left: 24.0, right: 24.0 })
                .width(Length::FILL)
                .height(Length::FILL);
        };
        let body: Element<Msg> = match &tab.content {
            Content::Loading => {
                panel(label("Opening…").size(13.0).dim()).padding(24.0).width(Length::FILL).height(Length::FILL)
            }
            Content::Preview { width, height, frames } | Content::Picture { width, height, frames } => {
                self.picture_view(tab, *width, *height, frames)
            }
            Content::Problem { why, elsewhere } => {
                let mut items: Vec<Element<Msg>> = vec![label(why.clone()).size(13.0).wrap().width(Length::FILL)];
                if *elsewhere {
                    items.push(
                        button(label("Open with its app").size(12.0))
                            .look(ButtonLook::Accent)
                            .padding(Padding::hv(4.0, 12.0))
                            .on_press(Msg::OpenWith)
                            .name("Open with its app"),
                    );
                }
                panel(column(items).spacing(12.0).width(Length::Fixed(420.0)))
                    .padding(24.0)
                    .width(Length::FILL)
                    .height(Length::FILL)
            }
        };
        let body = match self.over(t) {
            Some(over) => stack(vec![body, over]).width(Length::FILL).height(Length::FILL),
            None => body,
        };
        if self.fullscreen {
            // The picture alone: the screen is its place (under a bar that
            // cannot be left out, what is below the bar).
            let top = if vergence_ui::bar_hides() { 0.0 } else { t.top };
            return panel(body)
                .radius(0.0)
                .color(Color::rgb(0, 0, 0))
                .padding(Padding { top, ..Padding::default() })
                .width(Length::FILL)
                .height(Length::FILL);
        }
        // The tools are the bar's where the server draws them there: the
        // picture starts under the bar. Else a toolbar of the window's own.
        let head = if vergence_ui::bar_tools() { space().height(Length::Fixed(t.top)) } else { self.toolbar(tab, t) };
        let mut all = vec![head, panel(body).radius(0.0).width(Length::FILL).height(Length::FILL)];
        if let Some(strip) = self.strip() {
            all.extend([rule(), strip]);
        }
        all.extend([rule(), self.status(tab, t)]);
        column(all).width(Length::FILL).height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        // The pointer on the picture (`saw` has noted it): what lies over
        // the picture goes once it has rested, and nothing else wakes the
        // window then.
        if matches!(m, Msg::Touch(Touch::Press { .. } | Touch::Move { .. }))
            && let Some(left) = self.reveal.rest_left()
        {
            window.wake_after(REVEAL_TIMER, left + std::time::Duration::from_millis(30));
        }
        match m {
            Msg::Touch(Touch::Press { x, y }) => {
                let now = std::time::Instant::now();
                let double =
                    self.last_press.is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(400));
                self.last_press = Some(now);
                let r = self.area.get();
                self.pointer.set((r.x + x, r.y + y));
                if double {
                    // Between fitted and actual size, about the point pressed.
                    let fitted = self.shown.as_ref().is_some_and(|t| t.zoom.is_none());
                    if fitted {
                        self.zoom_to(1.0, Some((r.x + x, r.y + y)));
                    } else {
                        self.fit();
                    }
                    self.last_press = None;
                } else if let Some(at) = self.crop_point(x, y) {
                    // An edge or corner of the part there is, the part whole
                    // from inside it, or a new part from outside it.
                    let reach = self.crop_reach();
                    if let Some(t) = self.shown.as_mut() {
                        let grab = match t.crop {
                            Some(Some(part)) => grab_at(part, at, reach),
                            _ => Grab::New,
                        };
                        match grab {
                            Grab::New => {
                                t.crop = Some(Some((at.0, at.1, at.0, at.1)));
                                t.crop_drawn = true;
                            }
                            _ => t.crop = t.crop.map(|p| p.map(upright)),
                        }
                        self.grab = Some(grab);
                    }
                    self.last_press = None;
                } else if let Some(t) = self.shown.as_ref() {
                    self.drag = Some(((x, y), t.pan));
                }
            }
            Msg::Touch(Touch::Move { x, y, pressed }) => {
                let r = self.area.get();
                self.pointer.set((r.x + x, r.y + y));
                if pressed
                    && let Some(grab) = self.grab
                    && let Some(at) = self.crop_point(x, y)
                    && let Some(t) = self.shown.as_mut()
                    && let Content::Picture { width, height, .. } = &t.content
                    && let Some(Some(c)) = t.crop.as_mut()
                {
                    *c = dragged(grab, *c, at, (*width as f32, *height as f32));
                    // A part the person has had a hand in: the tool crops it.
                    t.crop_drawn = true;
                } else if pressed && let Some(((sx, sy), start)) = self.drag {
                    let (scale, small) = (self.scale, self.small_actual());
                    if let Some(t) = self.shown.as_mut()
                        && let Content::Picture { width, height, .. } = &t.content
                    {
                        let (_, _, _, dw, dh) = placed(r, scale, (*width, *height), t.zoom, (0.0, 0.0), small);
                        t.pan = clamp_pan(r, dw, dh, (start.0 + x - sx, start.1 + y - sy));
                    }
                }
            }
            Msg::Touch(Touch::Release { .. }) => {
                self.drag = None;
                self.grab = None;
            }
            Msg::Touch(Touch::Leave) => {
                self.drag = None;
                self.grab = None;
            }
            Msg::Run(c) => return self.run(c, window),
            Msg::Go(to) => return self.leave(Then::Go(to), window),
            Msg::OpenWith => self.open_with(),
            Msg::Crop => self.crop_apply(),
        }
        window.redraw();
    }

    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        match input {
            // The wheel zooms about the pointer.
            Input::Scroll { x, y, dy, .. } if *dy != 0.0 => {
                let r = self.area.get();
                if *x >= r.x
                    && *x <= r.x + r.w
                    && *y >= r.y
                    && *y <= r.y + r.h
                    && let Some(z) = self.zoom_now()
                {
                    let k = 1.0015f32.powf(-dy.clamp(-200.0, 200.0) * 10.0);
                    self.zoom_to(z * k, Some((*x, *y)));
                    return true;
                }
                false
            }
            // Two fingers pinch free zoom, as the wheel: by the spread since
            // the last step, about the fingers' middle. One begun off the
            // picture's place (the bar, the strip) zooms nothing.
            Input::Pinch { x, y, scale, phase, .. } => {
                let r = self.area.get();
                let inside = *x >= r.x && *x <= r.x + r.w && *y >= r.y && *y <= r.y + r.h;
                match phase {
                    GesturePhase::Begin if inside && self.zoom_now().is_some() => {
                        self.pinch = Some(*scale);
                        true
                    }
                    GesturePhase::Update => {
                        let Some(last) = self.pinch.filter(|l| *l > 0.0 && *scale > 0.0) else { return false };
                        self.pinch = Some(*scale);
                        if let Some(z) = self.zoom_now() {
                            self.zoom_to(z * scale / last, Some((*x, *y)));
                        }
                        true
                    }
                    _ => self.pinch.take().is_some(),
                }
            }
            Input::Key { sym, pressed: true, modifiers: m, text, .. } => {
                const LEFT: u32 = 0xff51;
                const RIGHT: u32 = 0xff53;
                const HOME: u32 = 0xff50;
                const END: u32 = 0xff57;
                const ESCAPE: u32 = 0xff1b;
                const RETURN: u32 = 0xff0d;
                const KP_ENTER: u32 = 0xff8d;
                const KP_ADD: u32 = 0xffab;
                const KP_SUB: u32 = 0xffad;
                // The commands' keys (Ctrl+O, Ctrl+W, Ctrl+S, the zoom keys, F11)
                // come as commands, from the table in `commands`. Ctrl+K keeps
                // the crop, as the Mac's Preview: no command of its own (Enter does it).
                if m.ctrl && !m.alt && !m.logo && matches!(*sym, 0x6b | 0x4b) {
                    self.crop_apply();
                    window.redraw();
                    return true;
                }
                if m.ctrl || m.alt || m.logo {
                    return false;
                }
                if self.shown.is_none() {
                    return false;
                }
                let c = text.as_deref().unwrap_or("");
                // Cropping: Enter keeps the part dragged out, Escape lets go.
                if self.shown.as_ref().is_some_and(|t| t.crop.is_some()) && matches!(*sym, RETURN | KP_ENTER | ESCAPE) {
                    if *sym != ESCAPE {
                        self.crop_apply();
                    } else {
                        self.crop_cancel();
                    }
                    window.redraw();
                    return true;
                }
                if *sym == ESCAPE && self.fullscreen {
                    self.run(cmd::FULLSCREEN, window);
                    return true;
                }
                match *sym {
                    RIGHT => self.run(cmd::NEXT, window),
                    LEFT => self.run(cmd::PREVIOUS, window),
                    HOME | END => {
                        if let Some(set) = self.set.as_ref() {
                            let to = if *sym == HOME { 0 } else { set.len() - 1 };
                            if to != set.place() {
                                self.leave(Then::Go(to), window);
                            }
                        }
                        window.redraw();
                    }
                    KP_ADD => self.run(cmd::ZOOM_IN, window),
                    KP_SUB => self.run(cmd::ZOOM_OUT, window),
                    _ => match c {
                        "+" | "=" => self.run(cmd::ZOOM_IN, window),
                        "-" => self.run(cmd::ZOOM_OUT, window),
                        "0" => self.run(cmd::FIT, window),
                        "1" => self.run(cmd::ACTUAL, window),
                        "r" => self.run(cmd::TURN_RIGHT, window),
                        "R" => self.run(cmd::TURN_LEFT, window),
                        "c" => self.run(cmd::CROP, window),
                        "f" | "F" => self.run(cmd::FULLSCREEN, window),
                        _ => return false,
                    },
                }
                true
            }
            _ => false,
        }
    }

    fn waker(&mut self, waker: Waker) {
        // The window listens for other starts' files.
        if self.waker.is_none() {
            let w = waker.clone();
            let _ = hand::listen(self.inbox.clone(), move || w.wake());
        }
        if self.thumbs.is_none() {
            let w = waker.clone();
            self.thumbs = Some(vergence_thumbs::Thumbnailer::new(move || w.wake()));
        }
        self.waker = Some(waker);
        // The picture asked for before the window could wake (the command line's).
        if let Some(path) = self.shown.as_ref().filter(|s| s.content.waiting()).map(|s| s.path.clone()) {
            self.ask_shown(&path);
        }
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        // The save question answered, or its dialog closed without an
        // answer (the dialog holds the other half of `answer`).
        if let Some((answer, _)) = &self.asking
            && (answer.get().is_some() || Rc::strong_count(answer) == 1)
        {
            let Some((answer, then)) = self.asking.take() else { return true };
            match answer.take().unwrap_or(Answer::Cancel) {
                Answer::Save => {
                    // Not saved: the window stays, saying why.
                    if self.save_said() {
                        self.act(then, window);
                    }
                }
                Answer::Discard => {
                    // Closing asks once more, and is let through; a step
                    // lets the edits go by not keeping the picture left.
                    if matches!(then, Then::Close)
                        && let Some(s) = self.shown.as_mut()
                    {
                        s.edited = false;
                    }
                    self.act(then, window);
                }
                Answer::Cancel => {}
            }
            return true;
        }
        // Woken by the drawing (its place changed): look again.
        let mut changed =
            self.reread() || self.shown.as_ref().is_some_and(|t| matches!(t.content, Content::Picture { .. }));
        // A thumbnail of the strip made.
        if let Some(made) = self.thumbs.as_ref().map(|t| t.made()).filter(|n| *n != self.thumbs_made) {
            self.thumbs_made = made;
            changed = true;
        }
        let arrived: Vec<Vec<PathBuf>> = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        for paths in arrived {
            // Handed over by a start (or the Open dialog): forward, if the
            // server agrees. A start with no files asks for the window.
            if self.take(&paths, window) || paths.is_empty() {
                window.activate();
            }
            changed = true;
        }
        let done: Vec<(u32, Loaded)> = std::mem::take(&mut *self.loaded.lock().unwrap_or_else(|e| e.into_inner()));
        for (id, loaded) in done {
            // A preview: the reading goes on (its whole picture to come).
            if let Loaded::Preview { width, height, frames } = loaded {
                let path = self.asked.iter().find(|(n, _)| *n == id).map(|(_, p)| p.clone());
                if let Some(s) = self
                    .shown
                    .as_mut()
                    .filter(|s| Some(&s.path) == path.as_ref() && matches!(s.content, Content::Loading))
                {
                    s.content = Content::Preview { width, height, frames };
                    changed = true;
                }
                continue;
            }
            let Some(i) = self.asked.iter().position(|(n, _)| *n == id) else { continue };
            let (_, path) = self.asked.swap_remove(i);
            if let Some(s) = self.shown.as_mut().filter(|s| s.path == path && s.content.waiting()) {
                match loaded {
                    Loaded::Picture { width, height, frames, stamp } => {
                        s.content = Content::Picture { width, height, frames };
                        s.stamp = stamp;
                    }
                    Loaded::Problem { why, elsewhere } => s.content = Content::Problem { why, elsewhere },
                    Loaded::Preview { .. } => {}
                }
                s.frame = 0;
                changed = true;
            } else if self.set.as_ref().is_some_and(|s| s.near().contains(&path)) {
                // Read ahead: kept for the step that may come.
                match loaded {
                    Loaded::Picture { width, height, frames, stamp } if weight(&frames) <= AHEAD_MAX => {
                        self.kept.retain(|k| k.path != path);
                        self.kept.push(Kept { path, stamp, width, height, frames });
                    }
                    _ => self.not_ahead.push(path),
                }
            }
        }
        self.read_ahead();
        if changed {
            self.arm_animation(window);
        }
        changed
    }

    /// The session ending: the pictures open and the one shown are kept, to
    /// come back with the next.
    fn session_ending(&mut self) {
        self.ending = true;
        self.set.as_ref().map(keep::Session::of).unwrap_or_default().save();
    }

    /// Closed by the person: nothing is kept for the next start.
    fn closed(&mut self) {
        if !self.ending {
            keep::Session::default().save();
        }
    }

    /// The pointer's moves bring what lies over the picture (keys do not:
    /// going through pictures by the keys leaves them clear).
    fn saw(&mut self, input: &Input) {
        if !matches!(input, Input::Key { .. }) {
            self.reveal.saw(input);
        }
    }

    fn saw_changed(&mut self) -> bool {
        self.over_turned()
    }

    /// Only while what lies over the picture fades.
    fn animating(&self) -> bool {
        self.reveal.animating()
    }

    fn timer(&mut self, id: u64, window: &mut Window) -> bool {
        if id == REVEAL_TIMER {
            return self.over_turned();
        }
        if id != ANIM_TIMER {
            return false;
        }
        self.animating = false;
        if let Some(t) = self.shown.as_mut()
            && let Content::Picture { frames, .. } = &t.content
            && frames.len() > 1
        {
            t.frame = (t.frame + 1) % frames.len();
        }
        self.arm_animation(window);
        true
    }

    /// Files dropped here are shown in place of what there was.
    fn drag_over(&mut self, _x: f32, _y: f32, kinds: &[String], _keys: vergence_ui::DragKeys) -> u8 {
        if kinds.iter().any(|k| k == "text/uri-list") { vergence_ui::DROP_COPY } else { vergence_ui::DROP_NONE }
    }

    fn dropped(&mut self, _x: f32, _y: f32, _action: u8, items: &[(String, Vec<u8>)], window: &mut Window) {
        let paths: Vec<PathBuf> = items
            .iter()
            .find(|(k, _)| k == "text/uri-list")
            .map(|(_, v)| {
                String::from_utf8_lossy(v).lines().filter_map(|l| vergence_types::path_of_link(l.trim())).collect()
            })
            .unwrap_or_default();
        self.take(&paths, window);
        window.redraw();
    }

    fn scroll_span(&mut self, name: &str, span: vergence_widgets::ScrollSpan) {
        if name == "Thumbnails" {
            self.strip_span = Some(span);
        }
    }

    fn scrolled(&mut self, name: &str, offset: f32) {
        if name == "Thumbnails" {
            self.strip_at = offset;
            // The strip is not built again for a scroll: what it came to is
            // asked for here, and drawn as each is made.
            self.ask_thumbs();
        }
    }

    fn scale(&mut self, scale: f32) -> bool {
        self.scale = scale;
        true
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        let picture = self.shown.as_ref().is_some_and(|t| matches!(t.content, Content::Picture { .. }));
        let fitted = self.shown.as_ref().is_some_and(|t| t.zoom.is_none());
        let mut list = vec![
            C::role(cmd::OPEN, Role::Open).featured(),
            C::role(cmd::CLOSE_TAB, Role::CloseWindow),
            C::own(cmd::OPEN_WITH, "File", "Open with its app", ""),
        ];
        if self.set.as_ref().is_some_and(|s| s.several() && s.len() > 1) {
            list.push(C::own(cmd::THUMBNAILS, "View", "Thumbnails", "").checked(!self.strip_off));
        }
        if picture {
            list.extend([
                C::role(cmd::ZOOM_IN, Role::ZoomIn).featured(),
                C::role(cmd::ZOOM_OUT, Role::ZoomOut).featured(),
                C::own(cmd::FIT, "View", "Fit to the window", "0").checked(fitted),
                // Ctrl+0 is the actual size, as in every app (1 too, beside
                // 0 for the fit); F11 the whole screen (F too).
                C::role(cmd::ACTUAL, Role::ZoomReset).checked(self.shown.as_ref().is_some_and(|t| actual(t.zoom))),
                C::own(cmd::FULLSCREEN, "View", "Whole screen", "F11").checked(self.fullscreen),
                C::own(cmd::TURN_RIGHT, "Picture", "Turn right", "R").featured(),
                C::own(cmd::TURN_LEFT, "Picture", "Turn left", "Shift+R"),
                C::own(cmd::CROP, "Picture", "Crop", "C")
                    .checked(self.shown.as_ref().is_some_and(|t| t.crop.is_some())),
                C::role(cmd::SAVE, Role::Save),
                C::own(cmd::NEXT, "Go", "Next picture", "Right"),
                C::own(cmd::PREVIOUS, "Go", "Previous picture", "Left"),
            ]);
        }
        list.extend([C::role(cmd::SETTINGS, Role::Settings), C::role(cmd::ABOUT, Role::About)]);
        Some((false, list))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        self.run(id, window);
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { min: (320.0, 240.0), ..Default::default() }
    }

    /// An edited picture asks before the window closes.
    fn close_asked(&mut self, window: &mut Window) -> bool {
        if !self.shown.as_ref().is_some_and(|s| s.edited) {
            return true;
        }
        self.leave(Then::Close, window);
        false
    }
}

struct CloseupRows;

impl Rows for CloseupRows {
    fn parts(&self, text: &str) -> Vec<Part> {
        let opacity = vergence_ui::opacity_setting(text, "[appearance]");
        let locked = vergence_ui::desktop_pick(text).map(|light| {
            format!("{} for every app: Settings > Appearance > Style", if light { "Light" } else { "Dark" })
        });
        let styles = vec![Choice::text("Dark", "dark"), Choice::text("Light", "light")];
        vec![
            Part {
                title: "Close-Up".into(),
                rows: vec![
                    Row::new(
                        "ground",
                        "Around a picture",
                        "What shows where the picture does not reach.",
                        Control::Choose {
                            choices: vec![
                                Choice::text("Dark", "dark"),
                                Choice::text("Light", "light"),
                                Choice::text("The window's color", "window"),
                            ],
                            desktop: None,
                            app_default: 0,
                        },
                    ),
                    Row::new(
                        "small-actual",
                        "Small pictures at actual size",
                        "Fitting never makes a picture larger than it is.",
                        Control::Switch { default: true },
                    ),
                    Row::new(
                        "animate",
                        "Play animations",
                        "GIF and WebP pictures that move.",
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
                        "opacity",
                        "Opacity",
                        "30 to 100: how much of the window's ground shows.",
                        Control::Percent {
                            min: 30,
                            desktop: format!("Desktop default ({:.0})", opacity * 100.0),
                            now: (opacity * 100.0).round() as u32,
                        },
                    ),
                    Row::new(
                        "",
                        "Window places",
                        "Where the desktop puts Close-Up's windows, for each set of screens.",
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
        println!("vergence-closeup {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let files: Vec<PathBuf> = args
        .iter()
        .filter(|a| !a.starts_with("--"))
        .map(|a| vergence_types::path_of_link(a).unwrap_or_else(|| PathBuf::from(a)))
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .collect();
    // One Close-Up, one window: a running one takes the files.
    if hand::hand_over(&files) {
        return;
    }
    let (mut set, said) = deal(&files);
    // Started with nothing to show: what was open when the last session ended.
    if files.is_empty() {
        set = keep::Session::load().set();
    }
    // Nothing here for Close-Up, and all of it gone to its own apps: no window.
    if set.is_none() && said.is_none() && !files.is_empty() {
        return;
    }
    let mut viewer = Viewer::new(Arc::default());
    // The picture is read once the window can be woken (waker()).
    if let Some(set) = set {
        viewer.open(set);
    } else if let Some((path, why, elsewhere)) = said {
        viewer.problem(path, why, elsewhere);
    }
    if let Err(e) = vergence_widgets::run(viewer, (960, 680)) {
        eprintln!("vergence-closeup: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strips_thumbnails_are_asked_for_about_what_shows() {
        assert_eq!(strip_order(5, 2, None), [2, 1, 3, 0, 4]);
        // Scrolled to its end by hand, the picture shown still the first.
        assert_eq!(strip_order(5, 0, Some((300.0, 500.0, 200.0)))[..2], [4, 3]);
        // All of it shows: about the picture shown.
        assert_eq!(strip_order(3, 0, Some((0.0, 200.0, 600.0))), [0, 1, 2]);
        // Thousands: as many as are kept, what shows among them.
        let many = strip_order(10_000, 0, Some((500_000.0, 1_000_000.0, 1_000.0)));
        assert_eq!(many.len(), vergence_thumbs::KEEP);
        assert!((4_900..5_100).all(|i| many.contains(&i)) && !many.contains(&0));
    }

    #[test]
    fn a_picture_is_fitted_never_enlarged_and_kept_in_reach() {
        let r = Rect::new(0.0, 0.0, 800.0, 600.0);
        // 4000 x 3000 at scale 2: fitted to 800 x 600 points, a zoom of 0.4.
        let (z, x, y, w, h) = placed(r, 2.0, (4000, 3000), None, (0.0, 0.0), true);
        assert!(
            (z - 0.4).abs() < 1e-4
                && x.abs() < 1e-3
                && y.abs() < 1e-3
                && (w - 800.0).abs() < 1e-3
                && (h - 600.0).abs() < 1e-3
        );
        // A small picture stays at actual size (one pixel a pixel), centered.
        let (z, x, _, w, _) = placed(r, 2.0, (200, 100), None, (0.0, 0.0), true);
        assert_eq!((z, w), (1.0, 100.0));
        assert_eq!(x, 350.0);
        let (z, ..) = placed(r, 2.0, (200, 100), None, (0.0, 0.0), false);
        assert_eq!(z, 8.0, "unless asked to fill the window");
        // Panning: none on an axis it fits; no further than its edges.
        assert_eq!(clamp_pan(r, 400.0, 300.0, (50.0, -50.0)), (0.0, 0.0));
        assert_eq!(clamp_pan(r, 1000.0, 900.0, (500.0, -10.0)), (100.0, -10.0));
    }
    #[test]
    fn a_press_takes_an_edge_a_corner_the_part_or_nothing() {
        let part = (100.0, 200.0, 500.0, 800.0);
        let edges = |left, right, top, bottom| Grab::Edges { left, right, top, bottom };
        // On an edge, within reach of it either side.
        assert_eq!(grab_at(part, (104.0, 500.0), 10.0), edges(true, false, false, false));
        assert_eq!(grab_at(part, (492.0, 500.0), 10.0), edges(false, true, false, false));
        assert_eq!(grab_at(part, (300.0, 208.0), 10.0), edges(false, false, true, false));
        assert_eq!(grab_at(part, (300.0, 805.0), 10.0), edges(false, false, false, true));
        // A corner is two edges.
        assert_eq!(grab_at(part, (95.0, 195.0), 10.0), edges(true, false, true, false));
        assert_eq!(grab_at(part, (505.0, 795.0), 10.0), edges(false, true, false, true));
        // Inside, away from the edges: the part whole. Outside: nothing of it.
        assert_eq!(grab_at(part, (300.0, 500.0), 10.0), Grab::Whole { at: (300.0, 500.0), part });
        assert_eq!(grab_at(part, (50.0, 500.0), 10.0), Grab::New);
        assert_eq!(grab_at(part, (104.0, 900.0), 10.0), Grab::New, "beside an edge's line, past its end");
        // Dragged out up and to the left, it is the same part.
        assert_eq!(grab_at((500.0, 800.0, 100.0, 200.0), (104.0, 500.0), 10.0), edges(true, false, false, false));
        // A sliver: the nearer edge, not both.
        assert_eq!(grab_at((100.0, 0.0, 108.0, 900.0), (107.0, 400.0), 10.0), edges(false, true, false, false));
    }

    #[test]
    fn a_drag_moves_what_was_taken_and_stays_in_the_picture() {
        let (part, size) = ((100.0, 200.0, 500.0, 800.0), (1000.0, 1000.0));
        let edges = |left, right, top, bottom| Grab::Edges { left, right, top, bottom };
        // An edge follows the pointer and stops short of the one facing it.
        assert_eq!(dragged(edges(true, false, false, false), part, (250.0, 0.0), size), (250.0, 200.0, 500.0, 800.0));
        assert_eq!(dragged(edges(true, false, false, false), part, (900.0, 0.0), size), (498.0, 200.0, 500.0, 800.0));
        // A corner moves two; neither leaves the picture.
        assert_eq!(
            dragged(edges(false, true, false, true), part, (2000.0, 900.0), size),
            (100.0, 200.0, 1000.0, 900.0)
        );
        // The part whole keeps its size and stays inside.
        let whole = Grab::Whole { at: (300.0, 500.0), part };
        assert_eq!(dragged(whole, part, (350.0, 450.0), size), (150.0, 150.0, 550.0, 750.0));
        assert_eq!(dragged(whole, part, (0.0, 2000.0), size), (0.0, 400.0, 400.0, 1000.0));
        // A new part runs from where it began to the pointer, any way.
        assert_eq!(dragged(Grab::New, (300.0, 300.0, 300.0, 300.0), (100.0, 50.0), size), (300.0, 300.0, 100.0, 50.0));
        assert_eq!(upright((300.0, 300.0, 100.0, 50.0)), (100.0, 50.0, 300.0, 300.0));
    }
}
