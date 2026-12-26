// Screenshots (screenshots milestone 1, step 1): the server takes
// them, since it has every pixel. A request names what to take (a screen,
// an area of the desktop in points, a window alone) and is answered on the
// next frame drawn (drm.rs `run_captures`, which has the renderer): a screen
// as it is shown (its own pixels, unmagnified, the pointer left out unless
// asked); an area as each screen it touches shows its part, at the densest
// of their scales (a less dense screen's part enlarged to it); a window
// alone, its bar, border and corners, drawn at the densest scale of the
// screens it is on (a window drawn from its scene is drawn again at that
// density, sharp), on a clear ground, with a soft shadow around it unless
// asked not to (as the Mac does; Vergence's windows have no shadow of their
// own, so the picture gets one).
//
// Never while the screen is locked or at the login screen, and the
// password prompt (elevate.rs) is left out of what is taken.
//
// Files: ~/Pictures/Screenshots/<date>/Screenshot <date> at <h.m.s>.png
// (screenshots milestone 1), a second in the same
// second numbered " (2)", every screen at once named by screen; the folder
// 0700 and the file 0600, written beside it and moved into place, off the
// main thread. Super+Shift+3 takes the screen under the pointer; every
// screen is a setting (step 8).

use crate::wake::InsertMarked;
use std::path::PathBuf;

use smithay::utils::{Logical, Rectangle};

use crate::{Server, win::Win};

/// What to take.
#[derive(Clone)]
pub enum What {
    /// A screen, by its name; None for the screen under the pointer.
    Screen(Option<String>),
    /// Every screen, each its own file.
    Screens,
    /// An area of the desktop, in points.
    Area(Rectangle<i32, Logical>),
    /// A window alone.
    Window(Win),
}

/// Where it goes.
#[derive(Clone)]
pub enum Dest {
    /// `~/Pictures/Screenshots/<date>/`.
    Folder,
    /// A file named by the caller (vctl, tests).
    Path(PathBuf),
    /// The clipboard, as image/png (Ctrl with the keys, step 3).
    Clipboard,
    /// A program that asked through the portal (portal_shot.rs, step 7).
    Portal(crate::portal_shot::Asked),
}

#[derive(Clone)]
pub struct Request {
    pub what: What,
    pub dest: Dest,
    /// Draw the pointer into it.
    pub pointer: bool,
    /// A window's soft shadow around it.
    pub shadow: bool,
}

/// What was taken: its pixels (RGBA, rows from the top) and where it goes.
pub struct Taken {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub path: PathBuf,
}

impl Server {
    /// Asks for a capture on the next frame; the files it will be written
    /// to, or why not.
    pub fn capture_ask(&mut self, req: Request) -> Result<Vec<PathBuf>, String> {
        if self.session_locked() {
            return Err("the screen is locked".into());
        }
        if crate::greeter() {
            return Err("not at the login screen".into());
        }
        if self.backend.is_none() {
            return Err("no screens to take".into());
        }
        // The person's own capture is heard; a program's (the portal) is not.
        if !matches!(req.dest, Dest::Portal(_)) {
            shutter();
        }
        let screens: Vec<String> = match &req.what {
            What::Screens => self.space.outputs().map(|o| o.name()).collect(),
            _ => vec![String::new()],
        };
        let paths: Vec<PathBuf> = match &req.dest {
            // One picture to the clipboard (every screen: the first).
            Dest::Clipboard | Dest::Portal(_) => vec![PathBuf::new()],
            Dest::Path(p) => screens
                .iter()
                .map(|s| if s.is_empty() || screens.len() == 1 { p.clone() } else { with_suffix(p, s) })
                .collect(),
            Dest::Folder => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64);
                let (l, _) = vergence_shell::tiles::now_at(now).ok_or("no local time")?;
                let dir = folder(&l);
                let stem = format!(
                    "Screenshot {:04}-{:02}-{:02} at {:02}.{:02}.{:02}",
                    l.year,
                    l.month + 1,
                    l.mday,
                    l.hour,
                    l.min,
                    l.sec
                );
                // Names given lately count as taken: their files may still be
                // being written.
                screens
                    .iter()
                    .map(|s| {
                        let stem =
                            if s.is_empty() || screens.len() == 1 { stem.clone() } else { format!("{stem} ({s})") };
                        let p = free_name(&dir, &stem, &self.capture_given);
                        self.capture_given.push(p.clone());
                        p
                    })
                    .collect()
            }
        };
        let n = self.capture_given.len();
        if n > 64 {
            self.capture_given.drain(..n - 64);
        }
        self.capture_pending.push((req, paths.clone()));
        self.redraw_all();
        Ok(paths)
    }
}

/// Settings > Screenshots (step 8): desktop.toml `[screenshots]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Super+Shift+3 takes every screen (else the one under the pointer).
    pub every_screen: bool,
    /// Where they go: a path, "~/" for the home folder.
    pub folder: String,
    /// A folder for each day inside it.
    pub per_day: bool,
    /// The floating thumbnail after each capture.
    pub thumbnail: bool,
    /// A camera's shutter heard with each capture (not under Do Not Disturb).
    pub sound: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            every_screen: false,
            folder: "~/Pictures/Screenshots".into(),
            per_day: true,
            thumbnail: true,
            sound: true,
        }
    }
}

pub fn config_from(text: &str) -> Config {
    let mut c = Config::default();
    let Some(t) =
        text.parse::<toml::Table>().ok().and_then(|t| t.get("screenshots").and_then(|s| s.as_table()).cloned())
    else {
        return c;
    };
    let flag = |k: &str, d: bool| t.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
    c.every_screen = flag("every-screen", c.every_screen);
    c.per_day = flag("per-day", c.per_day);
    c.thumbnail = flag("thumbnail", c.thumbnail);
    c.sound = flag("sound", c.sound);
    if let Some(f) = t
        .get("folder")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|f| !f.is_empty() && (f.starts_with('/') || f.starts_with("~/")))
    {
        c.folder = f.to_string();
    }
    c
}

/// Read when a capture is asked for (desktop.toml is small).
pub fn config() -> Config {
    config_from(&vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref()))
}

/// The folder a capture goes to: the setting's (~/Pictures/Screenshots by
/// default), and the day's inside it unless that is turned off.
pub fn folder(l: &vergence_shell::tiles::Local) -> PathBuf {
    folder_in(&config(), l)
}

pub fn folder_in(c: &Config, l: &vergence_shell::tiles::Local) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    let base = match c.folder.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(&c.folder),
    };
    if c.per_day { base.join(format!("{:04}-{:02}-{:02}", l.year, l.month + 1, l.mday)) } else { base }
}

/// `<stem>.png` in `dir`, or `<stem> (2).png` and on if taken (on disk or
/// by a capture still waiting).
fn free_name(dir: &std::path::Path, stem: &str, waiting: &[PathBuf]) -> PathBuf {
    for n in 1.. {
        let name = if n == 1 { format!("{stem}.png") } else { format!("{stem} ({n}).png") };
        let p = dir.join(name);
        if !p.exists() && !waiting.contains(&p) {
            return p;
        }
    }
    unreachable!()
}

fn with_suffix(p: &std::path::Path, s: &str) -> PathBuf {
    let stem = p.file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    p.with_file_name(format!("{stem} ({s}).png"))
}

/// A capture as PNG bytes (for the clipboard).
pub fn png_bytes(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().and_then(|mut wr| wr.write_image_data(rgba)).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Writes a capture's PNG off the main thread: the folder made 0700 if new,
/// the file 0600, written beside it and moved into place.
pub fn save(t: Taken, told: impl FnOnce(Result<PathBuf, String>) + Send + 'static) {
    std::thread::spawn(move || {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let res = (|| -> Result<PathBuf, Box<dyn std::error::Error>> {
            let dir = t.path.parent().ok_or("no folder")?;
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
            // A new file of our own, never one already there: create_new is
            // O_EXCL, which also refuses a symlink in its place (the folder
            // may be any the person chose, /tmp too). Named for this
            // process and moment, so a stale one left by a crash is no bar.
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let tmp = t.path.with_extension(format!("png.{}.{}.part", std::process::id(), stamp.as_nanos()));
            let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), t.w, t.h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let written = enc.write_header().and_then(|mut w| w.write_image_data(&t.rgba));
            if let Err(e) = written.map_err(std::io::Error::other).and_then(|_| std::fs::rename(&tmp, &t.path)) {
                let _ = std::fs::remove_file(&tmp);
                return Err(e.into());
            }
            Ok(t.path.clone())
        })();
        told(res.map_err(|e| e.to_string()));
    });
}

/// Pastes `src` (sw x sh, RGBA) into `dst` (dw wide) at (x, y), enlarged by
/// `k` (1 for one to one; more for a less dense screen's part of an area),
/// smoothly. Pixels outside `dst` are skipped.
#[allow(clippy::too_many_arguments)]
pub fn paste(dst: &mut [u8], dw: usize, dh: usize, src: &[u8], sw: usize, sh: usize, x: i64, y: i64, k: f64) {
    let (tw, th) = ((sw as f64 * k).round() as i64, (sh as f64 * k).round() as i64);
    for ty in 0..th {
        let dy = y + ty;
        if dy < 0 || dy >= dh as i64 {
            continue;
        }
        for tx in 0..tw {
            let dx = x + tx;
            if dx < 0 || dx >= dw as i64 {
                continue;
            }
            let px = if (k - 1.0).abs() < 1e-9 {
                let o = (ty as usize * sw + tx as usize) * 4;
                [src[o], src[o + 1], src[o + 2], src[o + 3]]
            } else {
                // Bilinear, from the pixel centers.
                let fx = ((tx as f64 + 0.5) / k - 0.5).clamp(0.0, (sw - 1) as f64);
                let fy = ((ty as f64 + 0.5) / k - 0.5).clamp(0.0, (sh - 1) as f64);
                let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
                let (x1, y1) = ((x0 + 1).min(sw - 1), (y0 + 1).min(sh - 1));
                let (ax, ay) = (fx - x0 as f64, fy - y0 as f64);
                let at = |xx: usize, yy: usize, c: usize| src[(yy * sw + xx) * 4 + c] as f64;
                let mut out = [0u8; 4];
                for (c, v) in out.iter_mut().enumerate() {
                    let top = at(x0, y0, c) * (1.0 - ax) + at(x1, y0, c) * ax;
                    let bot = at(x0, y1, c) * (1.0 - ax) + at(x1, y1, c) * ax;
                    *v = (top * (1.0 - ay) + bot * ay).round() as u8;
                }
                out
            };
            let o = (dy as usize * dw + dx as usize) * 4;
            dst[o..o + 4].copy_from_slice(&px);
        }
    }
}

/// A window's picture (RGBA, alpha multiplied in) with a soft shadow under
/// it: a margin of `r` pixels around, the shadow its shape blurred and
/// moved down a little, at most 40% dark. Returns the new size and pixels.
pub fn with_shadow(w: usize, h: usize, rgba: &[u8], r: usize) -> (usize, usize, Vec<u8>) {
    let (nw, nh) = (w + 2 * r, h + 2 * r);
    let drop = r / 4;
    // The window's alpha, placed in the margin and moved down.
    let mut a = vec![0f32; nw * nh];
    for y in 0..h {
        for x in 0..w {
            let yy = y + r + drop;
            if yy < nh {
                a[yy * nw + x + r] = rgba[(y * w + x) * 4 + 3] as f32 / 255.0;
            }
        }
    }
    // Three box blurs, each way, about a Gaussian of radius r/2.
    let rad = (r / 3).max(1);
    for _ in 0..3 {
        a = box_blur(&a, nw, nh, rad, true);
        a = box_blur(&a, nw, nh, rad, false);
    }
    let mut out = vec![0u8; nw * nh * 4];
    for (i, v) in a.iter().enumerate() {
        out[i * 4 + 3] = (v * 0.4 * 255.0).round().min(255.0) as u8;
    }
    // The window over its shadow (both alpha multiplied in: over is
    // src + dst * (1 - src alpha)).
    for y in 0..h {
        for x in 0..w {
            let s = &rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
            let o = ((y + r) * nw + x + r) * 4;
            let ia = 1.0 - s[3] as f32 / 255.0;
            for c in 0..4 {
                out[o + c] = (s[c] as f32 + out[o + c] as f32 * ia).round().min(255.0) as u8;
            }
        }
    }
    (nw, nh, out)
}

fn box_blur(a: &[f32], w: usize, h: usize, r: usize, across: bool) -> Vec<f32> {
    let mut out = vec![0f32; a.len()];
    let (n, lines) = if across { (w, h) } else { (h, w) };
    let at = |line: usize, i: usize| if across { line * w + i } else { i * w + line };
    let span = (2 * r + 1) as f32;
    for line in 0..lines {
        let mut sum = 0f32;
        for i in 0..=r.min(n - 1) {
            sum += a[at(line, i)];
        }
        for i in 0..n {
            out[at(line, i)] = sum / span;
            if i + r + 1 < n {
                sum += a[at(line, i + r + 1)];
            }
            if i >= r {
                sum -= a[at(line, i - r)];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_count_up_when_taken() {
        let dir = std::env::temp_dir().join(format!("vergence-capture-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = free_name(&dir, "Screenshot 2026-11-20 at 23.01.19", &[]);
        assert_eq!(first.file_name().unwrap(), "Screenshot 2026-11-20 at 23.01.19.png");
        let second = free_name(&dir, "Screenshot 2026-11-20 at 23.01.19", std::slice::from_ref(&first));
        assert_eq!(second.file_name().unwrap(), "Screenshot 2026-11-20 at 23.01.19 (2).png");
        std::fs::write(&second, b"x").unwrap();
        let third = free_name(&dir, "Screenshot 2026-11-20 at 23.01.19", std::slice::from_ref(&first));
        assert_eq!(third.file_name().unwrap(), "Screenshot 2026-11-20 at 23.01.19 (3).png");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn links_come_back_as_their_paths() {
        let p =
            std::path::Path::new("/home/d/Pictures/Screenshots/2026-11-20/Screenshot 2026-11-20 at 23.07.44 (2).png");
        let link = file_link(p);
        assert!(!link.contains(' '));
        assert_eq!(vergence_types::path_of_link(&link).as_deref(), Some(p));
    }

    #[test]
    fn a_thumbnail_fits_and_has_its_frame_and_shadow() {
        let rgba: Vec<u8> = std::iter::repeat_n([200u8, 200, 200, 255], 1920 * 1080).flatten().collect();
        let (w, h, px) = thumb_pixels(1920, 1080, &rgba, 2.0);
        // 400x225 picture (200 pt wide at 2x), a 6 px frame, a 20 px shadow each side.
        assert_eq!((w, h), (400 + 12 + 40, 225 + 12 + 40));
        assert_eq!(px.len(), w * h * 4);
        // The frame is white, the picture its own gray.
        assert_eq!(&px[((20 + 2) * w + 20 + 100) * 4..((20 + 2) * w + 20 + 100) * 4 + 3], &[255, 255, 255]);
        assert_eq!(px[((20 + 100) * w + 20 + 100) * 4], 200);
    }

    #[test]
    fn the_bars_choices_are_read_back() {
        let c = parse_choices("mode = area\ntimer = 10\nto = clipboard\npointer = true\n");
        assert_eq!(c, Choices { mode: Mode::Area, timer: 10, clip: true, pointer: true, ..Choices::default() });
        assert_eq!(parse_choices("place = 120, 640\n").place, Some((120, 640)));
        assert_eq!(parse_choices("place = -5,x\n").place, None);
        assert_eq!(parse_choices("timer = 7\nmode = nonsense\n"), Choices::default());
        assert!(Choices::default().shadow, "a window with its shadow, as the Mac's");
        assert!(!parse_choices("shadow = false\n").shadow);
        // A recording's mode and sound, read back as written.
        use vergence_record::proto::Sound;
        let r = parse_choices("mode = record-part\nsound = both\n");
        assert_eq!((r.mode, r.sound), (Mode::RecordPart, Sound::Both));
        assert_eq!(parse_choices("mode = record-screen\nsound = loud\n").sound, Sound::None);
        assert_eq!(opener(std::path::Path::new("/v/Screen Recording.mp4")), "vergence-player");
        assert_eq!(opener(std::path::Path::new("/v/a.WEBM")), "vergence-player");
        assert_eq!(opener(std::path::Path::new("/p/Screenshot.png")), "vergence-closeup");
        assert!(r.mode.records() && !Mode::Area.records());
    }

    #[test]
    fn the_folder_is_the_day() {
        let l = vergence_shell::tiles::Local { year: 2026, month: 10, mday: 20, wday: 5, hour: 23, min: 1, sec: 19 };
        assert!(folder_in(&Config::default(), &l).ends_with("Pictures/Screenshots/2026-11-20"));
        let c = config_from(
            "[screenshots]\nfolder = \"~/Desktop\"\nper-day = false\nevery-screen = true\nthumbnail = false\n",
        );
        assert_eq!(
            c,
            Config { every_screen: true, folder: "~/Desktop".into(), per_day: false, thumbnail: false, sound: true }
        );
        assert!(folder_in(&c, &l).ends_with("Desktop"));
        // A folder that is neither absolute nor in the home folder is ignored.
        assert_eq!(config_from("[screenshots]\nfolder = \"../x\"\n").folder, "~/Pictures/Screenshots");
        assert!(config_from("").sound, "the shutter heard unless turned off");
        assert!(!config_from("[screenshots]\nsound = false\n").sound);
        let s = shutter_samples(48_000);
        assert_eq!(s.len(), 48_000 * 160 / 1000 * 2);
        assert!(s.iter().any(|v| v.unsigned_abs() > 8000), "loud enough to hear");
        assert_eq!(s[s.len() - 2..], [0, 0], "silent at the end");
    }

    #[test]
    fn pasting_one_to_one_and_enlarged() {
        let src: Vec<u8> = (0..4u8).flat_map(|i| [i * 60, 0, 0, 255]).collect(); // 2x2
        let mut dst = vec![0u8; 4 * 4 * 4];
        paste(&mut dst, 4, 4, &src, 2, 2, 1, 1, 1.0);
        assert_eq!(&dst[(4 + 1) * 4..(4 + 1) * 4 + 4], &[0, 0, 0, 255]);
        assert_eq!(&dst[(2 * 4 + 2) * 4..(2 * 4 + 2) * 4 + 4], &[180, 0, 0, 255]);
        let mut big = vec![0u8; 4 * 4 * 4];
        paste(&mut big, 4, 4, &src, 2, 2, 0, 0, 2.0);
        // Corners keep their colors; every pixel is covered.
        assert_eq!(big[0], 0);
        assert_eq!(big[(3 * 4 + 3) * 4], 180);
        assert!(big.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn a_shadow_goes_around_and_below() {
        let (w, h) = (20, 10);
        let rgba = vec![255u8; w * h * 4];
        let (nw, nh, out) = with_shadow(w, h, &rgba, 12);
        assert_eq!((nw, nh), (44, 34));
        // The window itself unchanged in the middle.
        assert_eq!(&out[((12 + 5) * nw + 12 + 10) * 4..((12 + 5) * nw + 12 + 10) * 4 + 4], &[255, 255, 255, 255]);
        // Darker below than above, nothing at the far corners.
        let alpha = |x: usize, y: usize| out[(y * nw + x) * 4 + 3];
        assert!(alpha(22, nh - 6) > alpha(22, 5), "{} {}", alpha(22, nh - 6), alpha(22, 5));
        assert_eq!(alpha(0, 0), 0);
    }
}

// Step 2: the keys and the picker. Super+Shift+3 takes the screen under the
// pointer; Super+Shift+4 opens the picker over every screen: a crosshair,
// a drag takes the area dragged out (its size in points beside it while
// dragging), Space turns it into choosing a window (the window under the
// pointer lit; a click takes it, Alt+click without its shadow) and back,
// Escape lets go. Ctrl with either: to the clipboard (step 3; a file until
// then). Super+Shift+5's bar is step 5.

/// The picker while it is open.
pub struct Pick {
    pub clip: bool,
    /// Choosing a window (Space) rather than dragging out an area.
    pub window: bool,
    /// Picking a color for a program (a click takes the pixel; portal_shot.rs).
    pub color: bool,
    /// Choosing a part of the screen to record (Super+Shift+5's Record a
    /// part): what it picks starts a recording, not a screenshot.
    pub record: bool,
    /// Where the drag started, and where the pointer is.
    pub start: Option<smithay::utils::Point<f64, Logical>>,
    pub now: smithay::utils::Point<f64, Logical>,
    /// Its overlay's picture, by what it shows.
    picture: Option<(u64, smithay::backend::renderer::element::memory::MemoryRenderBuffer, (i32, i32))>,
}

impl Server {
    /// Super+Shift+3, 4 or 5 (vergence-seat KeyOut::Capture).
    pub fn capture_key(&mut self, key: vergence_seat::keyboard::CaptureKey, clip: bool) {
        use vergence_seat::keyboard::CaptureKey;
        match key {
            CaptureKey::Screen => {
                let what = if self.capture_every_screen() { What::Screens } else { What::Screen(None) };
                self.capture_now(what, clip);
            }
            CaptureKey::Area => {
                if self.session_locked() || crate::greeter() {
                    return;
                }
                self.capture_pick_open(clip, false, false);
            }
            CaptureKey::Bar => self.bar_open(clip),
        }
    }

    /// The picker opens: an area (or a window), or a color for a program.
    pub fn capture_pick_open(&mut self, clip: bool, window: bool, color: bool) {
        // A program's pick still waiting is cancelled, never carried into
        // this one: the person's own capture must not go to the program.
        self.portal_pick_cancelled();
        let now = self.pointer_location();
        self.capture_pick = Some(Pick { clip, window, color, record: false, start: None, now, picture: None });
        self.redraw_all();
    }

    /// Where a picked capture goes: to the program that asked, if one did.
    fn pick_dest(&mut self, clip: bool) -> Dest {
        match self.portal_shots.picking.take() {
            Some(a) => Dest::Portal(a),
            None if clip => Dest::Clipboard,
            None => Dest::Folder,
        }
    }

    /// Settings > Screenshots: Super+Shift+3 takes every screen (step 8;
    /// desktop.toml `[screenshots] every-screen`).
    fn capture_every_screen(&self) -> bool {
        config().every_screen
    }

    fn capture_now(&mut self, what: What, clip: bool) {
        let req =
            Request { what, dest: if clip { Dest::Clipboard } else { Dest::Folder }, pointer: false, shadow: true };
        if let Err(e) = self.capture_ask(req) {
            tracing::info!("screenshot: {e}");
        }
    }

    /// The picker or the bar is open: every key and press is theirs.
    pub fn capture_picking(&self) -> bool {
        self.capture_pick.is_some() || self.bar_is_open()
    }

    /// A key while the picker is open: Space switches area and window,
    /// Escape lets go.
    pub fn capture_pick_key(&mut self, sym: u32) {
        use xkbcommon::xkb::keysyms as k;
        if self.capture_bar.is_some() {
            return self.bar_key(sym);
        }
        let Some(p) = self.capture_pick.as_mut() else { return };
        match sym {
            k::KEY_Escape => {
                self.capture_pick = None;
                self.portal_pick_cancelled();
            }
            k::KEY_space if p.start.is_none() && !p.color => p.window = !p.window,
            _ => return,
        }
        self.redraw_all();
    }

    pub fn capture_pick_hover(&mut self, pos: smithay::utils::Point<f64, Logical>) {
        self.bar_hover(pos);
        if let Some(p) = self.capture_pick.as_mut() {
            p.now = pos;
        }
    }

    /// The window a click would take: the front one under the pointer
    /// (not the desktop's icons).
    pub fn capture_pick_window(&self) -> Option<Win> {
        let p = self.capture_pick.as_ref()?;
        // Front first; its bar counts as the window.
        self.space
            .elements()
            .rev()
            .find(|w| {
                !self.is_desktop(w)
                    && !self.is_minimized(w)
                    && self.space.element_geometry(w).is_some_and(|g| {
                        let bar = if w.native().is_some_and(|n| n.inset() > 0) { 0 } else { self.bar_h(w) };
                        Rectangle::new((g.loc.x, g.loc.y - bar).into(), (g.size.w, g.size.h + bar).into())
                            .to_f64()
                            .contains(p.now)
                    })
            })
            .cloned()
    }

    pub fn capture_pick_press(&mut self, pos: smithay::utils::Point<f64, Logical>) {
        // The bar's own presses are the bar's; elsewhere, its mode's picker
        // takes them (armed as the bar opens: the Mac's way), else a press
        // off the bar closes it.
        if self.bar_is_open() && (self.on_bar(pos) || self.capture_pick.is_none()) {
            return self.bar_press(pos);
        }
        let Some(p) = self.capture_pick.as_mut() else { return };
        p.now = pos;
        // A color for a program: the pixel under the click.
        if p.color {
            self.capture_pick = None;
            self.redraw_all();
            let at = Rectangle::new((pos.x.floor() as i32, pos.y.floor() as i32).into(), (1, 1).into());
            let dest = self.pick_dest(false);
            if let Err(e) = self.capture_ask(Request { what: What::Area(at), dest, pointer: false, shadow: false }) {
                tracing::info!("screenshot: {e}");
            }
            return;
        }
        if !p.window {
            p.start = Some(pos);
            return;
        }
        let clip = p.clip;
        let record = p.record;
        let alt = self.seat.get_keyboard().is_some_and(|k| k.modifier_state().alt);
        let w = self.capture_pick_window();
        // Recording a window: the part of the screen where it is now, its
        // title bar too (it is not followed as it moves).
        if record {
            let c = self.capture_bar.as_ref().map_or_else(saved_choices, |b| b.choices);
            self.capture_pick = None;
            self.bar_done();
            self.redraw_all();
            if let Some(w) = w
                && let Some(g) = self.space.element_geometry(&w)
            {
                let bar = if w.native().is_some_and(|n| n.inset() > 0) { 0 } else { self.bar_h(&w) };
                let r: Rectangle<i32, Logical> =
                    Rectangle::new((g.loc.x, g.loc.y - bar).into(), (g.size.w, g.size.h + bar).into());
                self.bar_record(c, crate::recording::What::Area { x: r.loc.x, y: r.loc.y, w: r.size.w, h: r.size.h });
            }
            return;
        }
        // The bar's choice (else the one kept), Alt the other way.
        let shadow = self.capture_bar.as_ref().map_or_else(|| saved_choices().shadow, |b| b.choices.shadow) != alt;
        self.capture_pick = None;
        self.bar_done();
        self.redraw_all();
        if let Some(w) = w {
            let dest = self.pick_dest(clip);
            let req = Request { what: What::Window(w), dest, pointer: false, shadow };
            if let Err(e) = self.capture_ask(req) {
                tracing::info!("screenshot: {e}");
            }
        }
    }

    pub fn capture_pick_release(&mut self, pos: smithay::utils::Point<f64, Logical>) {
        // The bar let go after a drag: its place kept.
        if let Some(b) = self.capture_bar.as_mut()
            && b.grab.take().is_some()
        {
            write_choices(&kept(b));
            return;
        }
        let Some(p) = self.capture_pick.as_ref() else { return };
        let Some(start) = p.start else { return };
        let clip = p.clip;
        let record = p.record;
        let c = self.capture_bar.as_ref().map_or_else(saved_choices, |b| b.choices);
        self.capture_pick = None;
        self.bar_done();
        self.redraw_all();
        let r = drag_rect(start, pos);
        if record {
            if r.size.w >= 3 && r.size.h >= 3 {
                self.bar_record(c, crate::recording::What::Area { x: r.loc.x, y: r.loc.y, w: r.size.w, h: r.size.h });
            }
            return;
        }
        // A click without a drag takes nothing (as the Mac); a program that
        // asked hears it was cancelled.
        if r.size.w >= 3 && r.size.h >= 3 {
            let dest = self.pick_dest(clip);
            if let Err(e) = self.capture_ask(Request { what: What::Area(r), dest, pointer: false, shadow: true }) {
                tracing::info!("screenshot: {e}");
            }
        } else {
            self.portal_pick_cancelled();
        }
    }

    /// The picker's overlay on screen `out`: the area being dragged out with
    /// its size, or the window a click would take, lit.
    pub fn capture_pick_element(
        &mut self,
        renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
        out: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Option<crate::decor::SceneElement> {
        use smithay::backend::renderer::element::{
            Kind,
            memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
        };
        let p = self.capture_pick.as_ref()?;
        // On the bar: nothing under it lit (its buttons are what is pointed at).
        if p.window && self.on_bar(p.now) {
            return None;
        }
        let (r, label) = if p.window {
            let w = self.capture_pick_window()?;
            // Its bar too (drawn above its geometry by the server).
            let g = self.space.element_geometry(&w)?;
            let bar = if w.native().is_some_and(|n| n.inset() > 0) { 0 } else { self.bar_h(&w) };
            (Rectangle::new((g.loc.x, g.loc.y - bar).into(), (g.size.w, g.size.h + bar).into()), None)
        } else {
            let start = p.start?;
            let r = drag_rect(start, p.now);
            (r, Some(format!("{} \u{00d7} {}", r.size.w, r.size.h)))
        };
        let clipped = r.intersection(out)?;
        let a = self.accent();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (
                clipped.loc.x,
                clipped.loc.y,
                clipped.size.w,
                clipped.size.h,
                r.size.w,
                r.size.h,
                scale.to_bits(),
                p.window,
                (a.r, a.g, a.b),
            )
                .hash(&mut h);
            h.finish()
        };
        let (w, h) = (clipped.size.w as f32, clipped.size.h as f32);
        if self.capture_pick.as_ref().and_then(|p| p.picture.as_ref()).is_none_or(|(k, ..)| *k != key) {
            let mut scene = vergence_scene::Scene::new(w, h);
            let rect = vergence_scene::Rect::new(0.0, 0.0, w, h);
            if p.window {
                scene.fill(rect, vergence_scene::Color::rgba(a.r, a.g, a.b, 70));
            } else {
                scene.fill(rect, vergence_scene::Color::rgba(255, 255, 255, 40));
                scene.stroke(rect, 0.0, 1.0, vergence_scene::Color::rgba(255, 255, 255, 200));
            }
            let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
            // The size, inside the area's lower right corner.
            if let (Some(label), Some(face)) = (label, fonts.face("sans-serif", 500, false)) {
                let size = 12.0;
                let (_, tw) = fonts.layout(face, size, &label);
                let m = fonts.metrics(face, size);
                let (cw, ch) = (tw + 12.0, m.ascent + m.descent + 6.0);
                if cw + 4.0 < w && ch + 4.0 < h {
                    let card = vergence_scene::Rect::new((w - cw - 4.0).round(), (h - ch - 4.0).round(), cw, ch);
                    scene.fill_rounded(card, 4.0, vergence_scene::Color::rgba(0, 0, 0, 160));
                    vergence_render::text(
                        &mut scene,
                        fonts,
                        face,
                        size,
                        vergence_scene::Color::rgb(255, 255, 255),
                        vergence_scene::Point::new(card.x + 6.0, (card.y + 3.0 + m.ascent).round()),
                        &label,
                    );
                }
            }
            let pic = vergence_render::Cpu::new()
                .render(&scene, fonts, scale as f32, vergence_scene::Color::rgba(0, 0, 0, 0))
                .ok()?;
            let buffer = MemoryRenderBuffer::from_slice(
                &pic.data,
                smithay::backend::allocator::Fourcc::Abgr8888,
                (pic.width as i32, pic.height as i32),
                1,
                smithay::utils::Transform::Normal,
                None,
            );
            self.capture_pick.as_mut()?.picture = Some((key, buffer, (pic.width as i32, pic.height as i32)));
        }
        let (_, buffer, px) = self.capture_pick.as_ref()?.picture.as_ref()?;
        let whole = Rectangle::<f64, Logical>::from_size((px.0 as f64, px.1 as f64).into());
        let loc = (clipped.loc - out.loc).to_f64().to_physical(scale).to_i32_round::<i32>();
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            loc.to_f64(),
            buffer,
            None,
            Some(whole),
            Some(clipped.size),
            Kind::Unspecified,
        )
        .ok()
        .map(crate::decor::SceneElement::Memory)
    }
}

impl Server {
    /// While a window is being picked, the pointer as a camera (the arrow
    /// hidden; dispatch.rs), drawn on screen `out` if the pointer is on it.
    pub fn capture_camera_element(
        &mut self,
        renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
        out: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Option<crate::decor::SceneElement> {
        use smithay::backend::renderer::element::{
            Kind,
            memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
        };
        let p = self.capture_pick.as_ref().filter(|p| p.window && !p.color)?;
        if !out.to_f64().contains(p.now) || self.on_bar(p.now) {
            return None;
        }
        let (w, h) = (CAMERA.0 as f32, CAMERA.1 as f32);
        let key = scale.to_bits();
        if self.camera.as_ref().is_none_or(|(k, ..)| *k != key) {
            let mut scene = vergence_scene::Scene::new(w, h);
            draw_camera(&mut scene);
            let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
            let pic = vergence_render::Cpu::new()
                .render(&scene, fonts, scale as f32, vergence_scene::Color::rgba(0, 0, 0, 0))
                .ok()?;
            let buffer = MemoryRenderBuffer::from_slice(
                &pic.data,
                smithay::backend::allocator::Fourcc::Abgr8888,
                (pic.width as i32, pic.height as i32),
                1,
                smithay::utils::Transform::Normal,
                None,
            );
            self.camera = Some((key, buffer, (pic.width as i32, pic.height as i32)));
        }
        let (_, buffer, px) = self.camera.as_ref()?;
        let whole = Rectangle::<f64, Logical>::from_size((px.0 as f64, px.1 as f64).into());
        // Its middle on the pointer.
        let half: smithay::utils::Point<f64, Logical> = (w as f64 / 2.0, h as f64 / 2.0).into();
        let at = (p.now - out.loc.to_f64() - half).to_physical(scale);
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            at,
            buffer,
            None,
            Some(whole),
            Some((CAMERA.0, CAMERA.1).into()),
            Kind::Cursor,
        )
        .ok()
        .map(crate::decor::SceneElement::Memory)
    }
}

/// The camera pointer's size in points.
const CAMERA: (i32, i32) = (30, 24);

/// A small camera, as macOS shows while a window is picked: a light body
/// with a dark edge, a lens, its viewfinder on top.
fn draw_camera(scene: &mut vergence_scene::Scene) {
    use vergence_scene::{Color, Rect};
    let light = Color::rgba(250, 250, 250, 240);
    let edge = Color::rgba(20, 20, 24, 200);
    scene.fill_rounded(Rect::new(10.0, 2.0, 10.0, 6.0), 2.0, light);
    scene.stroke(Rect::new(10.0, 2.0, 10.0, 6.0), 2.0, 1.25, edge);
    scene.fill_rounded(Rect::new(2.0, 6.0, 26.0, 16.0), 4.0, light);
    scene.stroke(Rect::new(2.0, 6.0, 26.0, 16.0), 4.0, 1.25, edge);
    scene.fill_rounded(Rect::new(9.0, 8.0, 12.0, 12.0), 6.0, Color::rgba(40, 42, 48, 255));
    scene.fill_rounded(Rect::new(12.0, 11.0, 6.0, 6.0), 3.0, Color::rgba(120, 130, 150, 255));
    scene.fill_rounded(Rect::new(22.5, 8.5, 3.0, 2.0), 1.0, Color::rgba(40, 42, 48, 255));
}

/// The camera's shutter, as the Mac's: heard with each capture the person
/// takes, unless turned off (Settings > Screenshots) or Do Not Disturb is
/// on, and never in a headless session (the tests'). Made here, no sound
/// file: two short clicks of falling noise, on a thread of its own.
pub fn shutter() {
    if crate::headless() {
        return;
    }
    let text = vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref());
    if !config_from(&text).sound || crate::notify::parse(&text).do_not_disturb {
        return;
    }
    let _ = std::thread::Builder::new().name("shutter".into()).spawn(|| {
        let Ok(mut s) = vergence_sound::named_stream(48_000, 2, "Screenshot") else { return };
        let _ = s.write(&shutter_samples(48_000));
    });
}

/// The shutter's samples, stereo at `rate`: a sharp click, a pause, a
/// softer second (the mirror going back), each a burst of noise falling
/// away fast. A fixed seed: the same sound every time.
fn shutter_samples(rate: u32) -> Vec<i16> {
    let ms = |m: u32| (rate * m / 1000) as usize;
    let mut out = vec![0i16; ms(160) * 2];
    let mut seed: u32 = 0x1234_5678;
    for (start, len, level) in [(0, ms(28), 0.55f32), (ms(70), ms(40), 0.32f32)] {
        for i in 0..len {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = (seed as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let fall = (-(i as f32) / (len as f32 / 5.0)).exp();
            let v = (noise * fall * level * i16::MAX as f32) as i16;
            let at = (start + i) * 2;
            out[at] = v;
            out[at + 1] = v;
        }
    }
    out
}

/// The rectangle between two corners, in whole points.
fn drag_rect(
    a: smithay::utils::Point<f64, Logical>,
    b: smithay::utils::Point<f64, Logical>,
) -> Rectangle<i32, Logical> {
    let (x0, y0) = (a.x.min(b.x).round() as i32, a.y.min(b.y).round() as i32);
    let (x1, y1) = (a.x.max(b.x).round() as i32, a.y.max(b.y).round() as i32);
    Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into())
}

// Step 4: the floating thumbnail (as the Mac's, on the main screen; see
// screenshots milestone 1). After each capture a small picture of it floats in the
// bottom-right corner of the main screen's work area (the dock's screen),
// whatever was captured, in front of everything: about 5 s, kept while the
// pointer is over it; a click opens the file in Close-Up; a drag takes the
// file to any app that takes files (the server's own drag, drag.rs); a
// flick to the right sends it away. A capture to the clipboard shows it
// too, with nothing to open or drag. It is not a notification: Do Not
// Disturb and the cards' settings don't touch it. The next capture's
// thumbnail takes its place.

/// What opens a capture's file from its thumbnail: a recording (MP4,
/// WebM) the Media Player, a picture Close-Up.
pub fn opener(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("mp4" | "webm") => "vergence-player",
        _ => "vergence-closeup",
    }
}

/// A path as a file:// link, every byte but the unreserved ones and '/'
/// escaped (a screenshot's name has spaces).
pub fn file_link(p: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// The longest side of the thumbnail's picture, in points.
const SHOT_W: f64 = 200.0;
const SHOT_H: f64 = 130.0;
/// Its white frame and shadow, and its margin from the corner, in points.
const SHOT_FRAME: f64 = 3.0;
const SHOT_SHADOW: f64 = 10.0;
const SHOT_MARGIN: i32 = 12;
/// How long it floats.
const SHOT_TIME: std::time::Duration = std::time::Duration::from_secs(5);

/// The thumbnail while it floats.
pub struct Shot {
    /// The file (None: it went to the clipboard).
    pub path: Option<PathBuf>,
    buffer: smithay::backend::renderer::element::memory::MemoryRenderBuffer,
    px: (i32, i32),
    /// Where it is, in points (shadow included).
    pub rect: Rectangle<i32, Logical>,
    until: std::time::Instant,
    hovered: bool,
    /// Where a press on it started.
    press: Option<smithay::utils::Point<f64, Logical>>,
}

/// A capture made small for its thumbnail, at `scale` (the main screen's):
/// averaged down to fit SHOT_W x SHOT_H points, a white frame, a shadow.
pub fn thumb_pixels(w: usize, h: usize, rgba: &[u8], scale: f64) -> (usize, usize, Vec<u8>) {
    let k = ((SHOT_W * scale) / w as f64).min((SHOT_H * scale) / h as f64).min(1.0);
    let (tw, th) = (((w as f64 * k).round() as usize).max(1), ((h as f64 * k).round() as usize).max(1));
    let small = shrink(w, h, rgba, tw, th);
    let f = (SHOT_FRAME * scale).round() as usize;
    let (fw, fh) = (tw + 2 * f, th + 2 * f);
    let mut framed = vec![255u8; fw * fh * 4];
    for y in 0..th {
        for x in 0..tw {
            let s = &small[(y * tw + x) * 4..(y * tw + x) * 4 + 4];
            let o = ((y + f) * fw + x + f) * 4;
            // Over white (a window's clear corners show white, as framed).
            let ia = 255 - s[3] as u32;
            for c in 0..3 {
                framed[o + c] = (s[c] as u32 + 255 * ia / 255).min(255) as u8;
            }
            framed[o + 3] = 255;
        }
    }
    with_shadow(fw, fh, &framed, (SHOT_SHADOW * scale).round() as usize)
}

/// Area-averaged shrinking (premultiplied pixels average right).
fn shrink(w: usize, h: usize, rgba: &[u8], tw: usize, th: usize) -> Vec<u8> {
    if (tw, th) == (w, h) {
        return rgba.to_vec();
    }
    let mut out = vec![0u8; tw * th * 4];
    for ty in 0..th {
        let (y0, y1) = (ty * h / th, ((ty + 1) * h / th).max(ty * h / th + 1).min(h));
        for tx in 0..tw {
            let (x0, x1) = (tx * w / tw, ((tx + 1) * w / tw).max(tx * w / tw + 1).min(w));
            let mut sum = [0u64; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let o = (y * w + x) * 4;
                    for c in 0..4 {
                        sum[c] += rgba[o + c] as u64;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            let o = (ty * tw + tx) * 4;
            for c in 0..4 {
                out[o + c] = (sum[c] / n) as u8;
            }
        }
    }
    out
}

impl Server {
    /// The main screen and its scale, for the thumbnail.
    pub fn shot_screen(&self) -> Option<(Rectangle<i32, Logical>, f64)> {
        let geo =
            self.shelf_screen().or_else(|| self.space.outputs().next().and_then(|o| self.space.output_geometry(o)))?;
        let scale = self
            .space
            .outputs()
            .find(|o| self.space.output_geometry(o) == Some(geo))
            .map_or(1.0, |o| o.current_scale().fractional_scale());
        Some((geo, scale))
    }

    /// A capture was saved (or put on the clipboard): its thumbnail floats.
    pub fn shot_show(&mut self, path: Option<PathBuf>, w: usize, h: usize, rgba: Vec<u8>, scale: f64) {
        use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
        // Settings > Screenshots can turn it off.
        if !config().thumbnail {
            return;
        }
        // Locked while it was being made (a recording the lock stopped).
        if self.session_locked() {
            return;
        }
        let Some((geo, _)) = self.shot_screen() else { return };
        let area = self.work_area(geo);
        let (pw, ph) = ((w as f64 / scale).round() as i32, (h as f64 / scale).round() as i32);
        // The shadow's margin sits over the margin from the corner.
        let shadow = (SHOT_SHADOW).round() as i32;
        let x = area.loc.x + area.size.w - pw - SHOT_MARGIN + shadow;
        let y = area.loc.y + area.size.h - ph - SHOT_MARGIN + shadow;
        let buffer = MemoryRenderBuffer::from_slice(
            &rgba,
            smithay::backend::allocator::Fourcc::Abgr8888,
            (w as i32, h as i32),
            1,
            smithay::utils::Transform::Normal,
            None,
        );
        self.capture_shot = Some(Shot {
            path,
            buffer,
            px: (w as i32, h as i32),
            rect: Rectangle::new((x, y).into(), (pw, ph).into()),
            until: std::time::Instant::now() + SHOT_TIME,
            hovered: false,
            press: None,
        });
        self.shot_timer();
        self.redraw_all();
    }

    /// Looks again when it is due to go; kept while hovered or held.
    fn shot_timer(&mut self) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let _ = self.loop_handle.insert_marked(
            Timer::from_duration(SHOT_TIME + std::time::Duration::from_millis(50)),
            |_, _, st| {
                let now = std::time::Instant::now();
                match st.capture_shot.as_mut() {
                    Some(s) if s.hovered || s.press.is_some() => {
                        s.until = now + std::time::Duration::from_secs(2);
                        return TimeoutAction::ToDuration(std::time::Duration::from_secs(2));
                    }
                    Some(s) if s.until > now => return TimeoutAction::ToDuration(s.until - now),
                    Some(_) => {
                        st.capture_shot = None;
                        st.redraw_all();
                    }
                    None => {}
                }
                TimeoutAction::Drop
            },
        );
    }

    pub fn shot_at(&self, pos: smithay::utils::Point<f64, Logical>) -> bool {
        self.capture_shot.as_ref().is_some_and(|s| s.rect.to_f64().contains(pos))
    }

    /// The pointer moved: hovered or not; held and moved, a drag starts (or
    /// a flick to the right sends it away).
    pub fn shot_hover(&mut self, pos: smithay::utils::Point<f64, Logical>) {
        let Some(s) = self.capture_shot.as_mut() else { return };
        s.hovered = s.rect.to_f64().contains(pos);
        let Some(from) = s.press else { return };
        let (dx, dy) = (pos.x - from.x, pos.y - from.y);
        if dx > 30.0 && dy.abs() < dx / 2.0 {
            // Flicked away.
            self.capture_shot = None;
            self.redraw_all();
        } else if dx.hypot(dy) > 8.0 && dx <= 0.0 {
            let path = s.path.clone();
            s.press = None;
            if let Some(p) = path {
                self.capture_shot = None;
                let uri = format!("{}\r\n", file_link(&p));
                let label = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let plain = p.to_string_lossy().into_owned().into_bytes();
                self.server_drag_start(
                    label,
                    vec![("text/uri-list".into(), uri.into_bytes()), ("text/plain".into(), plain)],
                );
                self.redraw_all();
            }
        }
    }

    pub fn shot_press(&mut self, pos: smithay::utils::Point<f64, Logical>) {
        if let Some(s) = self.capture_shot.as_mut() {
            s.press = Some(pos);
        }
    }

    /// Let go without a drag: a click opens it, a picture in Close-Up, a
    /// recording in the Media Player.
    pub fn shot_release(&mut self, pos: smithay::utils::Point<f64, Logical>) {
        let Some(s) = self.capture_shot.as_mut() else { return };
        let Some(from) = s.press.take() else { return };
        if (pos.x - from.x).hypot(pos.y - from.y) > 8.0 {
            return;
        }
        let Some(path) = s.path.clone() else { return };
        self.capture_shot = None;
        self.redraw_all();
        let app = opener(&path);
        if let Err(e) = crate::spawn(std::process::Command::new(app).arg(&path)) {
            tracing::warn!("screenshot: {app} did not start: {e}");
        }
    }

    /// The thumbnail on screen `out` (the main screen's).
    pub fn shot_element(
        &mut self,
        renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
        out: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Option<crate::decor::SceneElement> {
        use smithay::backend::renderer::element::{Kind, memory::MemoryRenderBufferRenderElement};
        let s = self.capture_shot.as_ref()?;
        if !s.rect.overlaps(out) {
            return None;
        }
        let whole = Rectangle::<f64, Logical>::from_size((s.px.0 as f64, s.px.1 as f64).into());
        let loc = (s.rect.loc - out.loc).to_f64().to_physical(scale).to_i32_round::<i32>();
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            loc.to_f64(),
            &s.buffer,
            None,
            Some(whole),
            Some(s.rect.size),
            Kind::Unspecified,
        )
        .ok()
        .map(crate::decor::SceneElement::Memory)
    }
}

// Step 5: Super+Shift+5's bar. A small bar at the bottom of the screen
// under the pointer: the screen, every screen, a window, an area (the
// chosen one lit); the timer (off, 5 s, 10 s), where it goes (a file or
// the clipboard), the pointer in it or not, each a button that steps
// through its choices; Capture. Enter captures, Escape or a click outside
// closes. A window or an area hands over to Super+Shift+4's picker; a
// screen with a timer counts down in the bar's place. Its choices are
// kept in ~/.local/state/vergence/screenshots (owner only).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Screen,
    Screens,
    Window,
    Area,
    /// Recording (recording milestone 1): the bar's screen, or a part of
    /// it chosen as Area's (Space: a window's place).
    RecordScreen,
    RecordPart,
}

impl Mode {
    pub fn records(self) -> bool {
        matches!(self, Mode::RecordScreen | Mode::RecordPart)
    }
}

/// The modes in the bar's order (the arrows step through them).
const MODES: [Mode; 6] = [Mode::Screen, Mode::Screens, Mode::Window, Mode::Area, Mode::RecordScreen, Mode::RecordPart];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Btn {
    Mode(Mode),
    Timer,
    Dest,
    Pointer,
    Shadow,
    /// The sound recorded with the pictures (in place of Dest).
    Sound,
    Capture,
    Close,
    /// While recording, the bar's one choice.
    Stop,
}

/// The bar's choices, kept between uses.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Choices {
    pub mode: Mode,
    /// Seconds: 0, 5 or 10.
    pub timer: u8,
    pub clip: bool,
    pub pointer: bool,
    /// A window taken with its soft shadow around it (Alt+click: the other
    /// way, for that one).
    pub shadow: bool,
    /// What sound a recording takes (none by default).
    pub sound: vergence_record::proto::Sound,
    /// Where the bar was dragged to, from its screen's corner (points);
    /// None: centered above the dock. The bar moves by dragging, like a
    /// window (screenshots milestone 1).
    pub place: Option<(i32, i32)>,
}

impl Default for Choices {
    fn default() -> Self {
        Choices {
            mode: Mode::Screen,
            timer: 0,
            clip: false,
            pointer: false,
            shadow: true,
            sound: vergence_record::proto::Sound::None,
            place: None,
        }
    }
}

/// The bar's choices as last kept (Super+Shift+4 follows their shadow).
fn saved_choices() -> Choices {
    choices_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse_choices(&t)).unwrap_or_default()
}

fn choices_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("vergence/screenshots"))
}

pub fn parse_choices(text: &str) -> Choices {
    let mut c = Choices::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match (k.trim(), v.trim()) {
            ("mode", "screen") => c.mode = Mode::Screen,
            ("mode", "screens") => c.mode = Mode::Screens,
            ("mode", "window") => c.mode = Mode::Window,
            ("mode", "area") => c.mode = Mode::Area,
            ("mode", "record-screen") => c.mode = Mode::RecordScreen,
            ("mode", "record-part") => c.mode = Mode::RecordPart,
            ("sound", t) => {
                use vergence_record::proto::Sound;
                c.sound = match t {
                    "computer" => Sound::Computer,
                    "microphone" => Sound::Microphone,
                    "both" => Sound::Both,
                    _ => Sound::None,
                }
            }
            ("timer", t) => {
                c.timer = match t.parse::<u8>() {
                    Ok(5) => 5,
                    Ok(10) => 10,
                    _ => 0,
                }
            }
            ("to", t) => c.clip = t == "clipboard",
            ("pointer", t) => c.pointer = t == "true",
            ("shadow", t) => c.shadow = t != "false",
            ("place", t) => {
                c.place = t.split_once(',').and_then(|(x, y)| {
                    Some((
                        x.trim().parse::<i32>().ok()?.clamp(0, 100_000),
                        y.trim().parse::<i32>().ok()?.clamp(0, 100_000),
                    ))
                });
            }
            _ => {}
        }
    }
    c
}

fn write_choices(c: &Choices) {
    use std::os::unix::fs::OpenOptionsExt;
    let Some(p) = choices_path() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mode = match c.mode {
        Mode::Screen => "screen",
        Mode::Screens => "screens",
        Mode::Window => "window",
        Mode::Area => "area",
        Mode::RecordScreen => "record-screen",
        Mode::RecordPart => "record-part",
    };
    let sound = match c.sound {
        vergence_record::proto::Sound::None => "none",
        vergence_record::proto::Sound::Computer => "computer",
        vergence_record::proto::Sound::Microphone => "microphone",
        vergence_record::proto::Sound::Both => "both",
    };
    let mut text = format!(
        "mode = {mode}\ntimer = {}\nto = {}\npointer = {}\nshadow = {}\nsound = {sound}\n",
        c.timer,
        if c.clip { "clipboard" } else { "file" },
        c.pointer,
        c.shadow
    );
    if let Some((x, y)) = c.place {
        text.push_str(&format!("place = {x},{y}\n"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&p) {
        use std::io::Write;
        let _ = f.write_all(text.as_bytes());
    }
}

/// The bar while open (or counting down).
pub struct Bar {
    pub choices: Choices,
    /// Its screen, and its buttons laid out there (points).
    screen: Rectangle<i32, Logical>,
    pub rect: Rectangle<i32, Logical>,
    buttons: Vec<(Btn, Rectangle<i32, Logical>)>,
    hover: Option<Btn>,
    /// Counting down: when it captures.
    pub countdown: Option<std::time::Instant>,
    /// Being dragged: where the pointer took hold of it, from its corner.
    grab: Option<(f64, f64)>,
    picture: Option<(u64, smithay::backend::renderer::element::memory::MemoryRenderBuffer, (i32, i32))>,
    /// Opened by an app for its own window (bus v55): Window takes that one
    /// whole, with no picking; the person's own mode, kept as theirs.
    pub window: Option<Win>,
    kept_mode: Option<Mode>,
    /// Opened while recording: it offers Stop alone.
    pub stop_only: bool,
}

/// The bar's choices as kept: an app's opening does not change the mode
/// the person last chose.
fn kept(b: &Bar) -> Choices {
    Choices { mode: b.kept_mode.unwrap_or(b.choices.mode), ..b.choices }
}

const BAR_H: i32 = 44;
/// The grip at its left end, to drag it by (see
/// screenshots milestone 1).
const GRIP_W: i32 = 18;
/// The line of keys under the bar.
const HINT_H: i32 = 26;
const HINT: &str =
    "Super+Shift+3 the screen  \u{00b7}  Super+Shift+4 an area (Space: a window)  \u{00b7}  add Ctrl for the clipboard";
const BAR_PAD: i32 = 6;

/// The line of keys under the bar, for what it is doing.
fn bar_hint(b: &Bar) -> &'static str {
    if b.stop_only {
        "Enter: Stop  \u{00b7}  Escape: go on"
    } else if b.choices.mode == Mode::RecordPart {
        "Drag out the part to record (Space: a window's place)  \u{00b7}  the dock's tile stops it"
    } else if b.choices.mode.records() {
        "Record starts it  \u{00b7}  the dock's tile or Super+Shift+5 stops it"
    } else {
        HINT
    }
}

fn label(b: Btn, c: &Choices, secs_left: Option<u64>) -> String {
    match b {
        Btn::Mode(Mode::Screen) => "Screen".into(),
        Btn::Mode(Mode::Screens) => "All screens".into(),
        Btn::Mode(Mode::Window) => "Window".into(),
        Btn::Mode(Mode::Area) => "Area".into(),
        Btn::Mode(Mode::RecordScreen) => "Record screen".into(),
        Btn::Mode(Mode::RecordPart) => "Record part".into(),
        Btn::Sound => {
            use vergence_record::proto::Sound;
            match c.sound {
                Sound::None => "No sound".into(),
                Sound::Computer => "Computer sound".into(),
                Sound::Microphone => "Microphone".into(),
                Sound::Both => "Computer + mic".into(),
            }
        }
        Btn::Stop => "Stop recording".into(),
        Btn::Timer => match c.timer {
            0 => "No timer".into(),
            t => format!("{t} s timer"),
        },
        Btn::Dest => {
            if c.clip {
                "To clipboard".into()
            } else {
                "To file".into()
            }
        }
        Btn::Pointer => {
            if c.pointer {
                "With pointer".into()
            } else {
                "No pointer".into()
            }
        }
        Btn::Shadow => {
            if c.shadow {
                "Shadow".into()
            } else {
                "No shadow".into()
            }
        }
        Btn::Capture => match secs_left {
            Some(s) => format!("{s}\u{2026}"),
            None if c.mode.records() => "Record".into(),
            None => "Capture".into(),
        },
        Btn::Close => "\u{2715}".into(),
    }
}

impl Server {
    /// Super+Shift+5: the bar opens on the screen under the pointer.
    pub fn bar_open(&mut self, clip: bool) {
        if self.session_locked() || crate::greeter() {
            return;
        }
        // The bar's captures are the person's: a program's pick still
        // waiting is cancelled (pick_dest would send it there).
        self.portal_pick_cancelled();
        let mut choices =
            choices_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse_choices(&t)).unwrap_or_default();
        if clip {
            choices.clip = true;
        }
        let Some(screen) = self.output_at_pointer() else { return };
        // Whether a recording of this screen can go whole, asked now so the
        // answer is there by the time Record is pressed.
        let name = self.space.outputs().find(|o| self.space.output_geometry(o) == Some(screen)).map(|o| o.name());
        if let Some(name) = name {
            self.record_whole(&name, crate::recording::config().formats);
        }
        self.capture_bar = Some(Bar {
            choices,
            screen,
            rect: Rectangle::default(),
            buttons: Vec::new(),
            hover: None,
            countdown: None,
            grab: None,
            picture: None,
            window: None,
            kept_mode: None,
            stop_only: self.recording_now(),
        });
        self.bar_layout();
        self.bar_arm();
        self.redraw_all();
    }

    /// An app's Take Screenshot (bus v55): the bar, Window chosen and its
    /// picker armed at once (the window under the pointer lit, the pointer
    /// a camera: a click takes it); Capture or Enter take the app's own
    /// window `w`; the other modes a click away.
    pub fn bar_open_for(&mut self, w: Win) {
        if self.recording_now() {
            return self.bar_open(false);
        }
        self.bar_open(false);
        if let Some(b) = self.capture_bar.as_mut() {
            b.kept_mode = Some(b.choices.mode);
            b.choices.mode = Mode::Window;
            b.window = Some(w);
            b.picture = None;
        }
        self.bar_layout();
        self.bar_arm();
        self.redraw_all();
    }

    /// The bar's mode ready to use, as the Mac's: Window's picker (a click
    /// on a window takes it) or Area's (a drag), armed beside the bar; the
    /// screen modes wait for Capture.
    fn bar_arm(&mut self) {
        let Some(b) = self.capture_bar.as_ref() else { return };
        let c = b.choices;
        if b.stop_only {
            self.capture_pick = None;
            return;
        }
        self.capture_pick = match c.mode {
            Mode::Window | Mode::Area | Mode::RecordPart => Some(Pick {
                clip: c.clip,
                window: c.mode == Mode::Window,
                color: false,
                record: c.mode == Mode::RecordPart,
                start: None,
                now: self.pointer_location(),
                picture: None,
            }),
            Mode::Screen | Mode::Screens | Mode::RecordScreen => None,
        };
    }

    /// The bar's pick taken: the bar goes, its choices kept.
    fn bar_done(&mut self) {
        if let Some(b) = self.capture_bar.take() {
            write_choices(&kept(&b));
        }
    }

    /// Whether `pos` is on the bar (its presses and pointer are its own).
    pub fn on_bar(&self, pos: smithay::utils::Point<f64, Logical>) -> bool {
        self.capture_bar.as_ref().is_some_and(|b| b.countdown.is_none() && b.rect.to_f64().contains(pos))
    }

    fn bar_layout(&mut self) {
        // Measured as drawn (bar_element): 13 points, sans-serif 500.
        let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
        let face = fonts.face("sans-serif", 500, false);
        let measured: std::collections::HashMap<String, f32> = {
            let all = [
                "Screen",
                "All screens",
                "Window",
                "Area",
                "No timer",
                "5 s timer",
                "10 s timer",
                "To file",
                "To clipboard",
                "No pointer",
                "With pointer",
                "Shadow",
                "No shadow",
                "Capture",
                "10\u{2026}",
                "\u{2715}",
                "Record screen",
                "Record part",
                "No sound",
                "Computer sound",
                "Microphone",
                "Computer + mic",
                "Record",
                "Stop recording",
            ];
            all.iter()
                .map(|t| (t.to_string(), face.map_or(t.chars().count() as f32 * 7.5, |f| fonts.layout(f, 13.0, t).1)))
                .collect()
        };
        let width = |s: &str| measured.get(s).copied().unwrap_or(s.chars().count() as f32 * 7.5);
        let Some(bar) = self.capture_bar.as_ref() else { return };
        let c = bar.choices;
        // The modes, then the options (a recording's in place of a
        // screenshot's: sound for where it goes, no shadow), then Capture;
        // while recording, Stop alone.
        let order: Vec<Btn> = if bar.stop_only {
            vec![Btn::Close, Btn::Stop]
        } else {
            let mut o = vec![Btn::Close];
            o.extend(MODES.iter().map(|&m| Btn::Mode(m)));
            if c.mode.records() {
                o.extend([Btn::Timer, Btn::Sound, Btn::Pointer]);
            } else {
                o.extend([Btn::Timer, Btn::Dest, Btn::Pointer, Btn::Shadow]);
            }
            o.push(Btn::Capture);
            o
        };
        // The widest each button's labels get, so it doesn't jump as they change.
        let widest = |b: Btn| -> i32 {
            let all: Vec<Choices> = match b {
                Btn::Timer => [0u8, 5, 10].iter().map(|&t| Choices { timer: t, ..c }).collect(),
                Btn::Dest => [false, true].iter().map(|&k| Choices { clip: k, ..c }).collect(),
                Btn::Pointer => [false, true].iter().map(|&k| Choices { pointer: k, ..c }).collect(),
                Btn::Shadow => [false, true].iter().map(|&k| Choices { shadow: k, ..c }).collect(),
                Btn::Sound => {
                    use vergence_record::proto::Sound;
                    [Sound::None, Sound::Computer, Sound::Microphone, Sound::Both]
                        .iter()
                        .map(|&s| Choices { sound: s, ..c })
                        .collect()
                }
                // Capture reads Record in a recording's modes.
                Btn::Capture => vec![Choices { mode: Mode::Screen, ..c }, Choices { mode: Mode::RecordScreen, ..c }],
                _ => vec![c],
            };
            all.iter().map(|x| width(&label(b, x, None)).ceil() as i32).max().unwrap_or(20) + 24
        };
        let ws: Vec<i32> = order.iter().map(|&b| widest(b)).collect();
        // A gap before the screenshots' modes, a recording's, the options and Capture.
        let gap_before = |i: usize, b: Btn| -> bool {
            i > 0
                && (b == Btn::Mode(Mode::Screen)
                    || b == Btn::Mode(Mode::RecordScreen)
                    || b == Btn::Timer
                    || b == Btn::Capture
                    || b == Btn::Stop)
        };
        let gaps = order.iter().enumerate().filter(|&(i, &b)| gap_before(i, b)).count() as i32;
        // The buttons, the pads between and around them, the gaps.
        let total: i32 = GRIP_W + ws.iter().sum::<i32>() + BAR_PAD * (order.len() as i32 + 1) + gaps * 12;
        let screen = bar.screen;
        let place = bar.choices.place;
        let area = self.work_area(screen);
        let x = area.loc.x + (area.size.w - total) / 2;
        // Above the dock when it is on this screen (even one that hides or
        // lets windows over it), with room for the hint line under the bar.
        let mut bottom = area.loc.y + area.size.h;
        if self.shelf_screen() == Some(screen)
            && let Some(dock) = self.shelf_dock(self.shelf.apps.len())
            && dock.loc.y > screen.loc.y + screen.size.h / 2
        {
            bottom = bottom.min(dock.loc.y);
        }
        let mut y = bottom - BAR_H - HINT_H - 20;
        let mut x = x;
        // Where it was dragged to, kept on the screen.
        if let Some((px, py)) = place {
            x = (screen.loc.x + px).clamp(screen.loc.x, screen.loc.x + (screen.size.w - total).max(0));
            y = (screen.loc.y + py).clamp(screen.loc.y, screen.loc.y + (screen.size.h - BAR_H - HINT_H).max(0));
        }
        let mut bx = x + GRIP_W + BAR_PAD;
        let mut buttons = Vec::new();
        for (i, (&b, &w)) in order.iter().zip(&ws).enumerate() {
            if gap_before(i, b) {
                bx += 12;
            }
            buttons.push((b, Rectangle::new((bx, y + BAR_PAD).into(), (w, BAR_H - 2 * BAR_PAD).into())));
            bx += w + BAR_PAD;
        }
        let bar = self.capture_bar.as_mut().unwrap();
        bar.rect = Rectangle::new((x, y).into(), (total, BAR_H).into());
        bar.buttons = buttons;
        bar.picture = None;
    }

    /// Over the grip, or dragging: the pointer's hand (open, or closed).
    pub fn bar_cursor(&self, pos: smithay::utils::Point<f64, Logical>) -> Option<smithay::input::pointer::CursorIcon> {
        use smithay::input::pointer::CursorIcon;
        let b = self.capture_bar.as_ref().filter(|b| b.countdown.is_none())?;
        if b.grab.is_some() {
            return Some(CursorIcon::Grabbing);
        }
        let grip = Rectangle::<i32, Logical>::new(b.rect.loc, (GRIP_W + BAR_PAD, b.rect.size.h).into());
        grip.to_f64().contains(pos).then_some(CursorIcon::Grab)
    }

    pub fn bar_is_open(&self) -> bool {
        self.capture_bar.as_ref().is_some_and(|b| b.countdown.is_none())
    }

    /// The screen locks: the thumbnail, the picker and the bar go, and a
    /// program waiting for a pick hears it was cancelled.
    pub fn capture_let_go(&mut self) {
        self.capture_shot = None;
        self.capture_pick = None;
        self.bar_close();
    }

    fn bar_close(&mut self) {
        if let Some(b) = self.capture_bar.take() {
            write_choices(&kept(&b));
            // Its armed picker goes with it.
            self.capture_pick = None;
        }
        self.portal_pick_cancelled();
        self.redraw_all();
    }

    pub fn bar_hover(&mut self, pos: smithay::utils::Point<f64, Logical>) {
        let Some(b) = self.capture_bar.as_mut() else { return };
        // Dragged: it and its buttons go with the pointer, on its screen.
        if let Some((gx, gy)) = b.grab {
            let s = b.screen;
            let nx = ((pos.x - gx).round() as i32).clamp(s.loc.x, s.loc.x + (s.size.w - b.rect.size.w).max(0));
            let ny = ((pos.y - gy).round() as i32).clamp(s.loc.y, s.loc.y + (s.size.h - b.rect.size.h - HINT_H).max(0));
            let (dx, dy) = (nx - b.rect.loc.x, ny - b.rect.loc.y);
            if (dx, dy) != (0, 0) {
                b.rect.loc += (dx, dy).into();
                for (_, r) in b.buttons.iter_mut() {
                    r.loc += (dx, dy).into();
                }
                b.choices.place = Some((nx - s.loc.x, ny - s.loc.y));
                self.redraw_all();
            }
            return;
        }
        let h = b.buttons.iter().find(|(_, r)| r.to_f64().contains(pos)).map(|(k, _)| *k);
        if h != b.hover {
            b.hover = h;
            b.picture = None;
        }
    }

    pub fn bar_press(&mut self, pos: smithay::utils::Point<f64, Logical>) {
        let Some(b) = self.capture_bar.as_mut() else { return };
        if b.countdown.is_some() {
            return;
        }
        if !b.rect.to_f64().contains(pos) {
            return self.bar_close();
        }
        let Some(btn) = b.buttons.iter().find(|(_, r)| r.to_f64().contains(pos)).map(|(k, _)| *k) else {
            // Its own ground: taken hold of, to drag it.
            b.grab = Some((pos.x - b.rect.loc.x as f64, pos.y - b.rect.loc.y as f64));
            return;
        };
        let c = &mut b.choices;
        match btn {
            Btn::Mode(m) => c.mode = m,
            Btn::Timer => {
                c.timer = match c.timer {
                    0 => 5,
                    5 => 10,
                    _ => 0,
                }
            }
            Btn::Dest => c.clip = !c.clip,
            Btn::Pointer => c.pointer = !c.pointer,
            Btn::Shadow => c.shadow = !c.shadow,
            Btn::Sound => {
                use vergence_record::proto::Sound;
                c.sound = match c.sound {
                    Sound::None => Sound::Computer,
                    Sound::Computer => Sound::Microphone,
                    Sound::Microphone => Sound::Both,
                    Sound::Both => Sound::None,
                }
            }
            Btn::Capture => return self.bar_capture(),
            Btn::Close => return self.bar_close(),
            Btn::Stop => {
                self.bar_close();
                self.record_stop(None);
                return;
            }
        }
        b.picture = None;
        self.bar_layout();
        self.bar_arm();
        self.redraw_all();
    }

    /// A key while the bar is open: Enter captures, Escape closes, the
    /// arrows step through the modes.
    pub fn bar_key(&mut self, sym: u32) {
        use xkbcommon::xkb::keysyms as k;
        let Some(b) = self.capture_bar.as_mut() else { return };
        if b.countdown.is_some() {
            // Escape stops a countdown too.
            if sym == k::KEY_Escape {
                self.capture_bar = None;
                self.redraw_all();
            }
            return;
        }
        if b.stop_only {
            match sym {
                k::KEY_Escape => self.bar_close(),
                k::KEY_Return | k::KEY_KP_Enter => {
                    self.bar_close();
                    self.record_stop(None);
                }
                _ => {}
            }
            return;
        }
        let n = MODES.len();
        let i = MODES.iter().position(|m| *m == b.choices.mode).unwrap_or(0);
        match sym {
            k::KEY_Escape => return self.bar_close(),
            k::KEY_Return | k::KEY_KP_Enter => return self.bar_capture(),
            k::KEY_Left => b.choices.mode = MODES[(i + n - 1) % n],
            k::KEY_Right => b.choices.mode = MODES[(i + 1) % n],
            _ => return,
        }
        b.picture = None;
        // A recording's options differ: laid out again.
        self.bar_layout();
        self.bar_arm();
        self.redraw_all();
    }

    /// Capture with the bar's choices (after its timer).
    fn bar_capture(&mut self) {
        let Some(b) = self.capture_bar.as_ref() else { return };
        let c = b.choices;
        let screen = b.screen;
        write_choices(&kept(b));
        // An app's own window, chosen by the app: taken at once, whole.
        if c.mode == Mode::Window
            && let Some(w) = b.window.clone().filter(|w| self.space.elements().any(|e| e == w))
        {
            self.capture_bar = None;
            self.redraw_all();
            let dest = if c.clip { Dest::Clipboard } else { Dest::Folder };
            if let Err(e) =
                self.capture_ask(Request { what: What::Window(w), dest, pointer: c.pointer, shadow: c.shadow })
            {
                tracing::info!("screenshot: {e}");
            }
            return;
        }
        match c.mode {
            // Capture (or Enter) in Window mode: the window the pointer is
            // on, as a click there would; Area waits for its drag.
            Mode::Window => {
                let w = self.capture_pick_window();
                self.capture_pick = None;
                self.bar_done();
                self.redraw_all();
                if let Some(w) = w {
                    let dest = if c.clip { Dest::Clipboard } else { Dest::Folder };
                    if let Err(e) =
                        self.capture_ask(Request { what: What::Window(w), dest, pointer: c.pointer, shadow: c.shadow })
                    {
                        tracing::info!("screenshot: {e}");
                    }
                }
            }
            Mode::Area | Mode::RecordPart => self.bar_arm(),
            Mode::Screen | Mode::Screens | Mode::RecordScreen if c.timer > 0 => {
                use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
                let at = std::time::Instant::now() + std::time::Duration::from_secs(c.timer as u64);
                if let Some(b) = self.capture_bar.as_mut() {
                    b.countdown = Some(at);
                    b.picture = None;
                }
                self.redraw_all();
                let _ = self.loop_handle.insert_marked(
                    Timer::from_duration(std::time::Duration::from_millis(250)),
                    move |_, _, st| {
                        let Some(b) = st.capture_bar.as_mut() else { return TimeoutAction::Drop };
                        if b.countdown != Some(at) {
                            return TimeoutAction::Drop;
                        }
                        if std::time::Instant::now() >= at {
                            st.capture_bar = None;
                            st.bar_shoot(c, screen);
                            return TimeoutAction::Drop;
                        }
                        b.picture = None;
                        st.redraw_all();
                        TimeoutAction::ToDuration(std::time::Duration::from_millis(250))
                    },
                );
            }
            _ => {
                self.capture_bar = None;
                self.bar_shoot(c, screen);
            }
        }
    }

    /// The bar's choice taken (after its timer): `screen` is the bar's.
    fn bar_shoot(&mut self, c: Choices, screen: Rectangle<i32, Logical>) {
        if c.mode == Mode::RecordScreen {
            // The bar's screen, by its connector.
            let name = self.space.outputs().find(|o| self.space.output_geometry(o) == Some(screen)).map(|o| o.name());
            match name {
                Some(n) => self.bar_record(c, crate::recording::What::Screen(n)),
                None => tracing::info!("recording: the bar's screen went away"),
            }
            self.redraw_all();
            return;
        }
        let what = if c.mode == Mode::Screens { What::Screens } else { What::Screen(None) };
        let req = Request {
            what,
            dest: if c.clip { Dest::Clipboard } else { Dest::Folder },
            pointer: c.pointer,
            shadow: true,
        };
        if let Err(e) = self.capture_ask(req) {
            tracing::info!("screenshot: {e}");
        }
        self.redraw_all();
    }

    /// A recording started with the bar's choices; why not, in a notification.
    fn bar_record(&mut self, c: Choices, what: crate::recording::What) {
        // Settings > Screen Capture's format.
        let formats = crate::recording::config().formats;
        if let Err(e) = self.record_start(what, formats, c.sound, c.pointer) {
            tracing::info!("recording: {e}");
            self.record_notice("Recording did not start", format!("The screen could not be recorded: {e}."));
        }
        self.redraw_all();
    }

    /// The bar on screen `out` (left out of what it takes: it closes first,
    /// and a countdown's bar is not drawn into captures).
    pub fn bar_element(
        &mut self,
        renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
        out: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Option<crate::decor::SceneElement> {
        use smithay::backend::renderer::element::{
            Kind,
            memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
        };
        if self.capturing {
            return None;
        }
        let light = self.light_style();
        let accent = self.accent();
        let b = self.capture_bar.as_ref()?;
        if !b.rect.overlaps(out) {
            return None;
        }
        let left = b.countdown.map(|at| at.saturating_duration_since(std::time::Instant::now()).as_secs() + 1);
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            // Not its place: a drag moves the same picture.
            let c = Choices { place: None, ..b.choices };
            (format!("{c:?}{:?}{left:?}", b.hover), scale.to_bits(), light, (accent.r, accent.g, accent.b))
                .hash(&mut h);
            h.finish()
        };
        if b.picture.as_ref().is_none_or(|(k, ..)| *k != key) {
            let (rw, rh) = (b.rect.size.w as f32, b.rect.size.h as f32);
            let mut scene = vergence_scene::Scene::new(rw, rh + HINT_H as f32);
            let s = vergence_look::shelf_look(light);
            scene.fill_rounded(
                vergence_scene::Rect::new(0.0, 0.0, rw, rh),
                10.0,
                vergence_scene::Color::rgba(s.menu.0, s.menu.1, s.menu.2, 240),
            );
            scene.stroke(
                vergence_scene::Rect::new(0.0, 0.0, rw, rh),
                10.0,
                1.0,
                vergence_scene::Color::rgba(128, 128, 128, 90),
            );
            let ink = vergence_scene::Color::rgb(s.menu_ink.0, s.menu_ink.1, s.menu_ink.2);
            // The grip: two columns of three dots.
            let dot = vergence_scene::Color::rgba(s.menu_ink.0, s.menu_ink.1, s.menu_ink.2, 110);
            for (i, j) in (0..2).flat_map(|i| (0..3).map(move |j| (i, j))) {
                let (cx, cy) = (BAR_PAD as f32 + 5.0 + i as f32 * 5.0, rh / 2.0 - 5.0 + j as f32 * 5.0);
                scene.fill_rounded(vergence_scene::Rect::new(cx - 1.25, cy - 1.25, 2.5, 2.5), 1.25, dot);
            }
            let fonts = self.shelf.fonts.get_or_insert_with(vergence_text::Fonts::system);
            let face = fonts.face("sans-serif", 500, false);
            for (btn, r) in &b.buttons {
                let rr = vergence_scene::Rect::new(
                    (r.loc.x - b.rect.loc.x) as f32,
                    (r.loc.y - b.rect.loc.y) as f32,
                    r.size.w as f32,
                    r.size.h as f32,
                );
                let chosen = matches!(btn, Btn::Mode(m) if *m == b.choices.mode);
                let main = matches!(btn, Btn::Capture | Btn::Stop);
                let (bg, fg) = if main || chosen {
                    (
                        Some(vergence_scene::Color::rgba(accent.r, accent.g, accent.b, if main { 255 } else { 90 })),
                        if main { vergence_scene::Color::rgb(255, 255, 255) } else { ink },
                    )
                } else if b.hover == Some(*btn) {
                    (Some(vergence_scene::Color::rgba(128, 128, 128, 50)), ink)
                } else {
                    (None, ink)
                };
                if let Some(bg) = bg {
                    scene.fill_rounded(rr, 6.0, bg);
                }
                if let Some(face) = face {
                    let t = label(*btn, &b.choices, if *btn == Btn::Capture { left } else { None });
                    let size = 13.0;
                    let (_, tw) = fonts.layout(face, size, &t);
                    let m = fonts.metrics(face, size);
                    let at = vergence_scene::Point::new(
                        (rr.x + (rr.w - tw) / 2.0).round(),
                        (rr.y + (rr.h - m.ascent - m.descent) / 2.0 + m.ascent).round(),
                    );
                    vergence_render::text(&mut scene, fonts, face, size, fg, at, &t);
                }
            }
            // The keys, so the bar teaches them, on a pill under it.
            if let Some(face) = face {
                let size = 12.0;
                let hint = bar_hint(b);
                let (_, tw) = fonts.layout(face, size, hint);
                let m = fonts.metrics(face, size);
                let (pw, ph) = ((tw + 20.0).min(rw), m.ascent + m.descent + 8.0);
                let pill = vergence_scene::Rect::new(((rw - pw) / 2.0).round(), rh + 6.0, pw, ph);
                scene.fill_rounded(pill, ph / 2.0, vergence_scene::Color::rgba(s.menu.0, s.menu.1, s.menu.2, 220));
                vergence_render::text(
                    &mut scene,
                    fonts,
                    face,
                    size,
                    vergence_scene::Color::rgba(s.menu_ink.0, s.menu_ink.1, s.menu_ink.2, 200),
                    vergence_scene::Point::new(pill.x + 10.0, (pill.y + 4.0 + m.ascent).round()),
                    hint,
                );
            }
            let pic = vergence_render::Cpu::new()
                .render(&scene, fonts, scale as f32, vergence_scene::Color::rgba(0, 0, 0, 0))
                .ok()?;
            let buffer = MemoryRenderBuffer::from_slice(
                &pic.data,
                smithay::backend::allocator::Fourcc::Abgr8888,
                (pic.width as i32, pic.height as i32),
                1,
                smithay::utils::Transform::Normal,
                None,
            );
            self.capture_bar.as_mut()?.picture = Some((key, buffer, (pic.width as i32, pic.height as i32)));
        }
        let b = self.capture_bar.as_ref()?;
        let (_, buffer, px) = b.picture.as_ref()?;
        let whole = Rectangle::<f64, Logical>::from_size((px.0 as f64, px.1 as f64).into());
        let loc = (b.rect.loc - out.loc).to_f64().to_physical(scale).to_i32_round::<i32>();
        let size = smithay::utils::Size::<i32, Logical>::from((b.rect.size.w, b.rect.size.h + HINT_H));
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            loc.to_f64(),
            buffer,
            None,
            Some(whole),
            Some(size),
            Kind::Unspecified,
        )
        .ok()
        .map(crate::decor::SceneElement::Memory)
    }
}
