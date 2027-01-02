//! Pictures decoded apart, in a confined helper process, never in the program that shows them.
//!
//! Files milestone 1, step 4; whitepaper §6.10: decoding untrusted input happens in a process
//! that can do nothing else. Used by every program that shows a picture (Close-Up, FileView,
//! the settings app, the server's wallpaper, vergence-thumbs, the toolkit's file dialog), and its
//! confinement ([`confine`]) is shared by the sound helper (vergence-hymie) and the PDF helper
//! (vergence-pdf). Uses vergence-types to tell formats apart.
//!
//! A program asks with [`decode_file`]: the file is opened here and given to the helper
//! `vergence-decode` (libexec) as its standard input, so the helper needs no file system at all.
//! The helper ([`helper_main`]) reads it, then limits itself before decoding: on FreeBSD it
//! enters Capsicum capability mode (`cap_enter`: no file system, no network, no new
//! descriptors); on Linux it sets no-new-privileges and enters a seccomp filter that allows only
//! memory, the standard descriptors, locks and the end (x86_64; another processor is refused
//! until it has its list); on both it closes every other descriptor and lowers its limits: CPU
//! time, memory, file size, open files (three: no new one). A limit that cannot be set ends it
//! before it decodes. It writes the picture to standard output and ends. A crash, a hang (killed
//! after [`TIMEOUT`]) or an error in a bad file is an error here, never a crash of the program
//! that asked.
//!
//! Formats: PNG, JPEG (turned upright by its orientation tag), GIF and WebP (with their
//! animation frames) by the `image` crate (borrowed, in docs/borrowed-review.md); SVG by resvg,
//! with no outside resources but Vergence's own fonts for its text (read into memory before the
//! helper confines itself, and only for a drawing with text); BMP by our own decoder (bmp.rs). By
//! the file's bytes, not its name.
//!
//! The answer on the pipe: `VDEC1`, then width, height and the number of frames (u32,
//! little-endian), then each frame: its delay in milliseconds and width x height x 4 bytes of
//! straight RGBA.
//!
//! Two more things the helper does for a program that saves a picture, with the same limits:
//! [`jpeg_turned`] gives back a JPEG file turned by quarter turns through its orientation tag
//! alone (jpegturn.rs: the file's bytes are walked, so it is the helper's work), and
//! [`jpeg_from`] makes a JPEG of pixels the program holds (`image`'s encoder, kept out of the
//! programs themselves).
//!
//! Start reading: [`decode_file`] (the client), [`helper_main`] and [`confine`] (the helper),
//! then the seccomp module (Linux's allow list).
//!
//! Rule: a new format is decoded only inside the helper, after [`confine`]; never add a decoder
//! that runs in the caller.

pub mod art;
pub mod bmp;
#[cfg(test)]
mod fuzz;
pub mod jpegturn;
mod preview;
mod unreaped;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long the helper has for one picture.
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// The largest file the helper reads.
pub const MAX_FILE: usize = 512 << 20;
/// The most bytes of pixels one answer may carry (all frames).
pub const MAX_PIXEL_BYTES: usize = 1 << 30;
/// The most animation frames kept.
pub const MAX_FRAMES: usize = 500;
const MAGIC: &[u8; 5] = b"VDEC1";

/// One frame: how long it shows (0 for a still picture) and its pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub delay_ms: u32,
    pub rgba: Vec<u8>,
}

/// A decoded picture: width, height, and its frames (one for a still).
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<Frame>,
}

/// Why a picture could not be shown.
#[derive(Debug)]
pub enum Error {
    /// The file could not be opened or read here.
    Io(std::io::Error),
    /// The helper is not installed.
    NoHelper,
    /// The helper said why (not a picture, a format not supported, a bad file).
    Refused(String),
    /// The helper took too long and was stopped.
    TimedOut,
    /// The helper ended without an answer (crashed, or killed by its limits).
    Crashed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::NoHelper => write!(f, "the picture decoder (libexec/vergence/vergence-decode) is not installed"),
            Error::Refused(why) => write!(f, "{why}"),
            Error::TimedOut => write!(f, "decoding took too long"),
            Error::Crashed(how) => write!(f, "the decoder stopped: {how}"),
        }
    }
}

/// The helper: beside this program (a checkout's target/), else
/// PREFIX/libexec/vergence, else /usr/local's.
fn helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("vergence-decode"),
        dir.parent()?.join("libexec/vergence/vergence-decode"),
        PathBuf::from("/usr/local/libexec/vergence/vergence-decode"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Decodes a picture file in the helper. `at_least`: shrink it (never
/// enlarge) so that it is still at least this wide and this tall (what a
/// preview filling that box needs), its first frame alone; None for every
/// pixel of every frame.
pub fn decode_file(path: &Path, at_least: Option<(u32, u32)>) -> Result<Picture, Error> {
    decode_file_sized(path, at_least.map_or(Size::All, |(w, h)| Size::AtLeast(w, h)))
}

/// Decodes a picture file in the helper, its first frame shrunk (never
/// enlarged) to fit within `w` x `h`: a small picture from a file anyone may
/// have made (a page's artwork). Whatever its shape, no more than w x h
/// pixels come back, where "at least" would keep a 256 x 500000 strip whole.
pub fn decode_file_within(path: &Path, w: u32, h: u32) -> Result<Picture, Error> {
    decode_file_sized(path, Size::Within(w, h))
}

/// How large a picture is decoded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    /// Every pixel.
    All,
    /// Its first frame alone, shrunk so that it is still at least this wide
    /// and tall (a preview filling the box).
    AtLeast(u32, u32),
    /// Its first frame alone, shrunk to fit within the box.
    Within(u32, u32),
}

impl Size {
    /// The size `w` x `h` is shrunk to (never enlarged).
    fn of(self, w: u32, h: u32) -> (u32, u32) {
        match self {
            Size::All => (w, h),
            Size::AtLeast(mw, mh) => shrunk(w, h, (mw, mh)),
            Size::Within(mw, mh) => {
                let s = (mw as f64 / w as f64).min(mh as f64 / h as f64).min(1.0);
                (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
            }
        }
    }
}

/// A JPEG's own smaller picture (its EXIF thumbnail or a camera's
/// preview), shown while the whole one is decoded.
pub struct Preview {
    /// The whole picture's size, upright: where the preview is drawn.
    pub width: u32,
    pub height: u32,
    /// The preview, upright, the whole picture's shape.
    pub picture: Picture,
}

/// The largest of a JPEG's own smaller pictures of its shape, decoded in the
/// helper (a few milliseconds where the whole may take half a second).
/// Refused where the file has none, or is no JPEG.
pub fn decode_preview(path: &Path) -> Result<Preview, Error> {
    let out = run_on_file(path, &["--preview".to_string()])?;
    let size = |at: usize| out.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
    match (size(0), size(4), out.get(8..).and_then(parse)) {
        (Some(width), Some(height), Some(picture)) => Ok(Preview { width, height, picture }),
        _ => Err(Error::Crashed("a garbled answer".into())),
    }
}

fn decode_file_sized(path: &Path, size: Size) -> Result<Picture, Error> {
    let args = match size {
        Size::All => vec![],
        Size::AtLeast(w, h) => vec![format!("--at-least={w}x{h}")],
        Size::Within(w, h) => vec![format!("--within={w}x{h}")],
    };
    let out = run_on_file(path, &args)?;
    parse(&out).ok_or_else(|| Error::Crashed("a garbled answer".into()))
}

/// The helper run with `args` over the file at `path`: its answer's bytes.
fn run_on_file(path: &Path, args: &[String]) -> Result<Vec<u8>, Error> {
    let file = vergence_types::open_regular(path).map_err(Error::Io)?;
    let helper = helper().ok_or(Error::NoHelper)?;
    let mut cmd = std::process::Command::new(helper);
    cmd.args(args);
    let mut child = cmd
        .stdin(file)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(Error::Io)?;
    // A watchman: kills the helper if it runs past the time.
    let watchman = Watchman::start(child.id());
    let mut out = Vec::new();
    let read = child.stdout.take().map(|so| so.take(MAX_PIXEL_BYTES as u64 + 64).read_to_end(&mut out));
    let mut why = String::new();
    if let Some(mut se) = child.stderr.take() {
        let _ = se.by_ref().take(4096).read_to_string(&mut why);
    }
    let (status, timed_out) = watchman.wait(&mut child)?;
    if timed_out {
        return Err(Error::TimedOut);
    }
    if let Some(Err(e)) = read {
        return Err(Error::Io(e));
    }
    match status.code() {
        Some(0) => Ok(out),
        Some(1) => Err(Error::Refused(why.trim().to_string())),
        Some(c) => Err(Error::Crashed(format!("exit {c}: {}", why.trim()))),
        None => Err(Error::Crashed("killed (a limit, or a fault in the file)".into())),
    }
}

/// What the helper is given to read.
enum Feed {
    File(std::fs::File),
    Bytes(Vec<u8>),
}

/// A helper's watchman: past TIMEOUT it kills the helper, but never once the helper's end has
/// been seen and it is about to be reaped (its pid could then be another process's).
struct Watchman {
    pid: u32,
    reaping: std::sync::Arc<std::sync::Mutex<bool>>,
    done: std::sync::mpsc::Sender<()>,
    thread: std::thread::JoinHandle<bool>,
}

impl Watchman {
    fn start(pid: u32) -> Watchman {
        let reaping = std::sync::Arc::new(std::sync::Mutex::new(false));
        let (done, done_rx) = std::sync::mpsc::channel::<()>();
        let r = reaping.clone();
        let thread = std::thread::spawn(move || {
            if done_rx.recv_timeout(TIMEOUT).is_err() {
                let reaping = r.lock().unwrap_or_else(|e| e.into_inner());
                if !*reaping {
                    unreaped::kill_unreaped(pid);
                    return true;
                }
            }
            false
        });
        Watchman { pid, reaping, done, thread }
    }

    /// The helper waited for and reaped: its status, and whether the watchman killed it.
    fn wait(self, child: &mut std::process::Child) -> Result<(std::process::ExitStatus, bool), Error> {
        unreaped::ended_unreaped(self.pid);
        *self.reaping.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let status = child.wait().map_err(Error::Io);
        let _ = self.done.send(());
        let killed = self.thread.join().unwrap_or(false);
        Ok((status?, killed))
    }
}

/// The helper run with `args` over `feed`, its answer's bytes as they are
/// (at most `most`), under the same watchman as a decode.
fn ask(args: &[String], feed: Feed, most: usize) -> Result<Vec<u8>, Error> {
    let helper = helper().ok_or(Error::NoHelper)?;
    let mut cmd = std::process::Command::new(helper);
    cmd.args(args).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let bytes = match feed {
        Feed::File(f) => {
            cmd.stdin(f);
            None
        }
        Feed::Bytes(b) => {
            cmd.stdin(std::process::Stdio::piped());
            Some(b)
        }
    };
    let mut child = cmd.spawn().map_err(Error::Io)?;
    let watchman = Watchman::start(child.id());
    // Written from a thread of its own: the helper may answer before it has
    // read everything only by ending, and a full pipe must not hold us.
    let writer = bytes.and_then(|b| {
        child.stdin.take().map(|mut si| {
            std::thread::spawn(move || {
                let _ = si.write_all(&b);
            })
        })
    });
    let mut out = Vec::new();
    let read = child.stdout.take().map(|so| so.take(most as u64 + 1).read_to_end(&mut out));
    let mut why = String::new();
    if let Some(mut se) = child.stderr.take() {
        let _ = se.by_ref().take(4096).read_to_string(&mut why);
    }
    let (status, timed_out) = watchman.wait(&mut child)?;
    if let Some(w) = writer {
        let _ = w.join();
    }
    if timed_out {
        return Err(Error::TimedOut);
    }
    if let Some(Err(e)) = read {
        return Err(Error::Io(e));
    }
    match status.code() {
        Some(0) if out.len() <= most => Ok(out),
        Some(0) => Err(Error::Crashed("an answer too large".into())),
        Some(1) => Err(Error::Refused(why.trim().to_string())),
        Some(c) => Err(Error::Crashed(format!("exit {c}: {}", why.trim()))),
        None => Err(Error::Crashed("killed (a limit, or a fault in the file)".into())),
    }
}

/// Decodes a picture already read (a cover inside a music file, one just
/// made) in the helper, shrunk as [`decode_file`] does.
pub fn decode_data(data: &[u8], at_least: Option<(u32, u32)>) -> Result<Picture, Error> {
    if data.len() > MAX_FILE {
        return Err(Error::Refused(format!("the picture is larger than {} MB", MAX_FILE >> 20)));
    }
    let args = at_least.map(|(w, h)| vec![format!("--at-least={w}x{h}")]).unwrap_or_default();
    let out = ask(&args, Feed::Bytes(data.to_vec()), MAX_PIXEL_BYTES + 64)?;
    parse(&out).ok_or_else(|| Error::Crashed("a garbled answer".into()))
}

/// Where the picture for [`make_art`] comes from.
pub enum ArtFrom<'a> {
    /// A file (cover.jpg, or one chosen).
    File(&'a Path),
    /// Bytes already read: a picture inside a music file, or downloaded.
    Bytes(&'a [u8]),
}

/// Makes a picture into a cover.jpg or back.jpg in the helper (see the art
/// module): cropped or padded to a square, shrunk, encoded as JPEG, or its
/// bytes kept less their metadata.
pub fn make_art(from: ArtFrom, job: &art::Job) -> Result<art::Made, Error> {
    let feed = match from {
        ArtFrom::File(path) => Feed::File(vergence_types::open_regular(path).map_err(Error::Io)?),
        ArtFrom::Bytes(b) if b.len() > MAX_FILE => {
            return Err(Error::Refused(format!("the picture is larger than {} MB", MAX_FILE >> 20)));
        }
        ArtFrom::Bytes(b) => Feed::Bytes(b.to_vec()),
    };
    let out = ask(&[job.arg()], feed, art::MAX_JPEG + 64)?;
    art::parse(&out).ok_or_else(|| Error::Crashed("a garbled answer".into()))
}

/// A JPEG file's bytes turned `quarter_turns` to the right (1 to 3) by its
/// orientation tag alone: nothing decoded, nothing lost (jpegturn.rs).
/// Refused where the file is no JPEG or has EXIF data without the tag; the
/// caller then saves a copy made of its pixels.
pub fn jpeg_turned(path: &Path, quarter_turns: u8) -> Result<Vec<u8>, Error> {
    let file = vergence_types::open_regular(path).map_err(Error::Io)?;
    ask(&[format!("--turn={}", quarter_turns % 4)], Feed::File(file), MAX_FILE + 64)
}

/// Straight RGBA pixels as a JPEG of `quality` (1 to 100). A JPEG holds no
/// transparency: what shows through is laid over white.
pub fn jpeg_from(width: u32, height: u32, rgba: &[u8], quality: u8) -> Result<Vec<u8>, Error> {
    let p = Picture { width, height, frames: vec![Frame { delay_ms: 0, rgba: rgba.to_vec() }] };
    ask(&[format!("--jpeg={}", quality.clamp(1, 100))], Feed::Bytes(encode(&p)), MAX_FILE)
}

/// Pixels as a JPEG (the helper's side of [`jpeg_from`]).
fn jpeg_bytes(p: &Picture, quality: u8) -> Result<Vec<u8>, String> {
    let rgba = &p.frames.first().ok_or("no picture")?.rgba;
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for px in rgba.chunks_exact(4) {
        let a = px[3] as u32;
        for c in &px[..3] {
            rgb.push(((*c as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        }
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode(&rgb, p.width, p.height, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// An answer read back.
fn parse(b: &[u8]) -> Option<Picture> {
    if b.get(..5)? != MAGIC {
        return None;
    }
    let u = |at: usize| -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) };
    let (width, height, n) = (u(5)?, u(9)?, u(13)? as usize);
    let size = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if n == 0 || n > MAX_FRAMES || size.checked_mul(n)? > MAX_PIXEL_BYTES {
        return None;
    }
    let mut at = 17;
    let mut frames = Vec::with_capacity(n);
    for _ in 0..n {
        let delay_ms = u(at)?;
        let rgba = b.get(at + 4..at + 4 + size)?.to_vec();
        frames.push(Frame { delay_ms, rgba });
        at += 4 + size;
    }
    (at == b.len()).then_some(Picture { width, height, frames })
}

/// A picture as the answer's bytes.
fn encode(p: &Picture) -> Vec<u8> {
    let mut out = Vec::with_capacity(17 + p.frames.iter().map(|f| f.rgba.len() + 4).sum::<usize>());
    out.extend(MAGIC);
    for v in [p.width, p.height, p.frames.len() as u32] {
        out.extend(v.to_le_bytes());
    }
    for f in &p.frames {
        out.extend(f.delay_ms.to_le_bytes());
        out.extend(&f.rgba);
    }
    out
}

/// The size that keeps `w` x `h`'s shape and is at least `min` on both
/// sides, never larger than it is, and never more than [`AT_LEAST_PIXELS`]:
/// a thin strip (1 x 268M pixels from a 260 KB PNG) would otherwise come
/// back whole, a gigabyte read into the asking program.
fn shrunk(w: u32, h: u32, min: (u32, u32)) -> (u32, u32) {
    let s = (min.0 as f64 / w as f64).max(min.1 as f64 / h as f64).min(1.0);
    let cap = (AT_LEAST_PIXELS as f64 / (w as f64 * h as f64)).sqrt();
    let s = s.min(cap);
    let (nw, nh) = (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1));
    // A side shrunk below one pixel stays one: the other side then takes
    // the cap alone (a strip is squeezed along its length).
    let most = |other: u32| (AT_LEAST_PIXELS / other as u64).max(1) as u32;
    if nw as u64 * nh as u64 <= AT_LEAST_PIXELS {
        (nw, nh)
    } else if nw <= nh {
        (nw, nh.min(most(nw)))
    } else {
        (nw.min(most(nh)), nh)
    }
}

/// The most pixels an `AtLeast` answer has (64 MiB of RGBA): more than
/// any screen shows a picture at.
pub const AT_LEAST_PIXELS: u64 = 16 * 1024 * 1024;

fn resized(w: u32, h: u32, rgba: Vec<u8>, to: (u32, u32)) -> Vec<u8> {
    if to == (w, h) {
        return rgba;
    }
    match image::RgbaImage::from_raw(w, h, rgba) {
        Some(img) => image::imageops::resize(&img, to.0, to.1, image::imageops::FilterType::Triangle).into_raw(),
        None => vec![0; to.0 as usize * to.1 as usize * 4],
    }
}

/// A JPEG's samples as stored, for the PDF reader (PDF milestone 1, step
/// 5): width, height, channels (1 gray, 3 RGB, 4 CMYK) and the bytes, rows
/// from the top. No EXIF turning: a picture inside a PDF is placed by the
/// page, not by its tags. Memory is bounded.
///
/// CMYK comes as stored, never inverted for an Adobe marker: inside a PDF
/// the image's /Decode array says that, as pdf.js reads it (step 9: the
/// `image` crate's RGB assumed Adobe's inverted CMYK and turned plain CMYK
/// photos black or negative). YCCK (Adobe transform 2) is turned into CMYK
/// here: its Y, Cb, Cr to RGB, then C, M, Y = 255 - R, G, B, K kept. So
/// zune-jpeg is called directly, the decoder `image` itself uses (see
/// docs/borrowed-review.md).
pub fn jpeg_samples(data: &[u8]) -> Result<(u32, u32, u8, Vec<u8>), String> {
    use zune_core::colorspace::ColorSpace as Cs;
    let options = || {
        zune_core::options::DecoderOptions::default()
            .set_strict_mode(false)
            .set_max_width(32_768)
            .set_max_height(32_768)
    };
    let mut probe = zune_jpeg::JpegDecoder::new_with_options(zune_core::bytestream::ZCursor::new(data), options());
    probe.decode_headers().map_err(|e| format!("{e:?}"))?;
    let (w, h) = probe.dimensions().ok_or("no size")?;
    let input = probe.input_colorspace().ok_or("no color space")?;
    // Four components out as they are (zune-jpeg copies them when asked for
    // the space they are in); one as gray; anything else as RGB.
    let (out, channels) = match input {
        Cs::CMYK | Cs::YCCK => (input, 4u8),
        Cs::Luma => (Cs::Luma, 1),
        _ => (Cs::RGB, 3),
    };
    if w.saturating_mul(h).saturating_mul(channels as usize) > 256 << 20 {
        return Err("too large".into());
    }
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(
        zune_core::bytestream::ZCursor::new(data),
        options().jpeg_set_out_colorspace(out),
    );
    let mut samples = decoder.decode().map_err(|e| format!("{e:?}"))?;
    if samples.len() != w * h * channels as usize {
        return Err("short picture".into());
    }
    if input == Cs::YCCK {
        for px in samples.as_chunks_mut::<4>().0 {
            let (y, cb, cr) = (px[0] as f32, px[1] as f32 - 128.0, px[2] as f32 - 128.0);
            let rgb = [y + 1.402 * cr, y - 0.344_136 * cb - 0.714_136 * cr, y + 1.772 * cb];
            for (c, v) in px[..3].iter_mut().zip(rgb) {
                *c = 255 - v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok((w as u32, h as u32, channels, samples))
}

/// Decodes a picture's bytes, here (the helper's work; tests call it too).
pub fn decode_bytes(data: &[u8], at_least: Option<(u32, u32)>) -> Result<Picture, String> {
    decode_bytes_with(data, at_least, &[])
}

/// Whether an SVG draws text, so its fonts are worth reading.
pub fn svg_has_text(data: &[u8]) -> bool {
    data.windows(5).any(|w| w == b"<text")
}

/// Vergence's own fonts, read whole (the helper reads them before it confines
/// itself, and opens nothing after): the first of the installed folder beside
/// the helper ($prefix/libexec/vergence -> $prefix/share/vergence/fonts), a
/// checkout's data/fonts, and the usual prefixes. At most 4 MB a file and
/// 16 MB in all.
pub fn own_fonts() -> Vec<Vec<u8>> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        dirs.push(bin.join("../../share/vergence/fonts"));
        dirs.push(bin.join("../../data/fonts"));
    }
    dirs.push("/usr/local/share/vergence/fonts".into());
    dirs.push("/usr/share/vergence/fonts".into());
    let Some(dir) = dirs.into_iter().find(|d| d.is_dir()) else { return Vec::new() };
    let mut files: Vec<std::path::PathBuf> =
        std::fs::read_dir(&dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf")));
    files.sort();
    let (mut out, mut total) = (Vec::new(), 0usize);
    for f in files {
        // A plain file only, read no further than 4 MB (a review's
        // finding: a FIFO or a huge file in the folder would block or bloat
        // the helper before its limits are set).
        let Ok(bytes) = vergence_types::read_regular(&f, 4 << 20) else { continue };
        if bytes.len() > 4 << 20 || total + bytes.len() > 16 << 20 {
            continue;
        }
        total += bytes.len();
        out.push(bytes);
    }
    out
}

/// As [`decode_bytes`], an SVG's text drawn in `fonts` (font files' bytes):
/// sans-serif is Inter, serif Liberation Serif, monospace JetBrains Mono, as
/// the desktop's own (defaults milestone 1: every <text> vanished, the font
/// database being empty).
pub fn decode_bytes_with(data: &[u8], at_least: Option<(u32, u32)>, fonts: &[Vec<u8>]) -> Result<Picture, String> {
    decode_bytes_sized(data, at_least.map_or(Size::All, |(w, h)| Size::AtLeast(w, h)), fonts)
}

/// What `--preview` answers: the whole picture's size, upright (two
/// little-endian u32), then its largest own smaller picture of its shape,
/// decoded as any picture is (the same limits) and turned as the whole is.
fn preview_bytes(data: &[u8]) -> Result<Vec<u8>, String> {
    use image::ImageDecoder;
    if vergence_types::of_bytes(data) != Some("image/jpeg") {
        return Err("not a JPEG".into());
    }
    let decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(data)).map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err("a JPEG of no size".into());
    }
    let shape = w as f64 / h as f64;
    // A thumbnail of another shape (a 4:3 one with bars, for a 3:2 picture)
    // is not the picture: drawn in its place it would show the bars.
    // Sizes read from each one's header first: only the largest of the
    // picture's shape, and no larger than it, is decoded (a made-up
    // thumbnail may claim any size).
    let fits = |pw: u32, ph: u32| {
        pw > 0 && ph > 0 && pw <= w && ph <= h && ((pw as f64 / ph as f64) / shape - 1.0).abs() <= 0.03
    };
    let mut found: Vec<(&[u8], u32, u32)> = preview::embedded(data)
        .into_iter()
        .filter_map(|j| {
            let (pw, ph) = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(j)).ok()?.dimensions();
            fits(pw, ph).then_some((j, pw, ph))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.1 as u64 * f.2 as u64));
    let best = found
        .into_iter()
        .find_map(|(j, ..)| decode_bytes_sized(j, Size::All, &[]).ok().filter(|p| fits(p.width, p.height)))
        .ok_or("no preview in the file")?;
    let orientation = image::metadata::Orientation::from_exif(jpegturn::orientation(data).unwrap_or(1))
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let rgba = best.frames.into_iter().next().map(|f| f.rgba).ok_or("no preview in the file")?;
    let img = image::RgbaImage::from_raw(best.width, best.height, rgba).ok_or("a damaged preview")?;
    let mut img = image::DynamicImage::ImageRgba8(img);
    img.apply_orientation(orientation);
    let img = img.to_rgba8();
    let (pw, ph) = img.dimensions();
    // Turned a quarter (orientations 5-8), the whole is too.
    let upright = if (pw >= ph) == (w >= h) { (w, h) } else { (h, w) };
    let mut out = Vec::new();
    out.extend(upright.0.to_le_bytes());
    out.extend(upright.1.to_le_bytes());
    out.extend(encode(&Picture { width: pw, height: ph, frames: vec![Frame { delay_ms: 0, rgba: img.into_raw() }] }));
    Ok(out)
}

/// As [`decode_bytes_with`], sized as `size` says.
pub fn decode_bytes_sized(data: &[u8], size: Size, fonts: &[Vec<u8>]) -> Result<Picture, String> {
    use image::{AnimationDecoder, ImageDecoder};
    // Shrunk, it is for a thumbnail, an icon or a preview, which show one.
    let first_only = !matches!(size, Size::All);
    let mime = vergence_types::of_bytes(data).unwrap_or(vergence_types::BINARY);
    let still = |w: u32, h: u32, rgba: Vec<u8>| -> Picture {
        let to = size.of(w, h);
        Picture { width: to.0, height: to.1, frames: vec![Frame { delay_ms: 0, rgba: resized(w, h, rgba, to) }] }
    };
    // Frames as they are decoded, stopping at the limits: collected first,
    // every frame of a long animation was decoded even for one thumbnail.
    let animated = |frames: image::Frames| -> Result<Picture, String> {
        let mut out: Option<Picture> = None;
        let mut bytes = 0usize;
        for f in frames.take(if first_only { 1 } else { MAX_FRAMES }) {
            let f = f.map_err(|e| e.to_string())?;
            let (num, den) = f.delay().numer_denom_ms();
            let delay_ms = if den == 0 { 100 } else { (num / den).max(20) };
            let buf = f.into_buffer();
            let (w, h) = buf.dimensions();
            let to = size.of(w, h);
            bytes += to.0 as usize * to.1 as usize * 4;
            if bytes > MAX_PIXEL_BYTES {
                break;
            }
            let rgba = resized(w, h, buf.into_raw(), to);
            match &mut out {
                Some(p) if (p.width, p.height) == to => p.frames.push(Frame { delay_ms, rgba }),
                Some(_) => break,
                None => out = Some(Picture { width: to.0, height: to.1, frames: vec![Frame { delay_ms, rgba }] }),
            }
        }
        out.ok_or_else(|| "no frames".to_string())
    };
    match mime {
        "image/png" | "image/jpeg" => {
            let reader =
                image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().map_err(|e| e.to_string())?;
            let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
            let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
            let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
            img.apply_orientation(orientation);
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            Ok(still(w, h, rgba.into_raw()))
        }
        "image/gif" => {
            let d = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(data)).map_err(|e| e.to_string())?;
            let mut p = animated(d.into_frames())?;
            if p.frames.len() == 1 {
                p.frames[0].delay_ms = 0;
            }
            Ok(p)
        }
        "image/webp" => {
            let d = image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(data)).map_err(|e| e.to_string())?;
            if d.has_animation() {
                return animated(d.into_frames());
            }
            let img = image::DynamicImage::from_decoder(d).map_err(|e| e.to_string())?.to_rgba8();
            let (w, h) = img.dimensions();
            Ok(still(w, h, img.into_raw()))
        }
        "image/bmp" => {
            let (w, h, rgba) = bmp::decode(data)?;
            Ok(still(w, h, rgba))
        }
        "image/svg+xml" => {
            // No outside files: what the drawing holds itself, and the fonts
            // given (Vergence's own, read before the helper was confined).
            let mut opt = resvg::usvg::Options::default();
            if !fonts.is_empty() {
                let db = opt.fontdb_mut();
                for f in fonts {
                    db.load_font_data(f.clone());
                }
                db.set_sans_serif_family("Inter Variable");
                db.set_serif_family("Liberation Serif");
                db.set_monospace_family("JetBrains Mono");
                opt.font_family = "Inter Variable".into();
            }
            let tree = resvg::usvg::Tree::from_data(data, &opt).map_err(|e| e.to_string())?;
            let (sw, sh) = (tree.size().width(), tree.size().height());
            // A drawing has no pixels of its own: drawn at its size, or as large as asked.
            let s = match size {
                Size::All => 1.0,
                Size::AtLeast(mw, mh) => (mw as f64 / sw as f64).max(mh as f64 / sh as f64),
                Size::Within(mw, mh) => (mw as f64 / sw as f64).min(mh as f64 / sh as f64),
            }
            .min(64.0);
            let (mut w, mut h) = (sw as f64 * s, sh as f64 * s);
            // Its size is only what the file says, so the same caps as a
            // photo's hold: no more than AT_LEAST_PIXELS (a drawing that says
            // 1e9 x 1e9 came back 16384 x 16384, a gigabyte, even for a
            // thumbnail), and inside the box when asked to fit one.
            let fit = (AT_LEAST_PIXELS as f64 / (w * h)).sqrt().min(1.0);
            (w, h) = (w * fit, h * fit);
            let side = |v: f64, most: u32| (v.ceil() as u32).clamp(1, most.clamp(1, 16384));
            let (w, h) = match size {
                Size::Within(mw, mh) => (side(w, mw), side(h, mh)),
                _ => (side(w, 16384), side(h, 16384)),
            };
            let mut canvas = resvg::tiny_skia::Pixmap::new(w, h).ok_or("SVG: no canvas")?;
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(w as f32 / sw, h as f32 / sh),
                &mut canvas.as_mut(),
            );
            // tiny-skia is premultiplied; answers are straight.
            let mut px = canvas.take();
            for p in px.chunks_exact_mut(4) {
                let a = p[3] as u32;
                if a > 0 && a < 255 {
                    for c in &mut p[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
            Ok(Picture { width: w, height: h, frames: vec![Frame { delay_ms: 0, rgba: px }] })
        }
        other => Err(format!("{} ({other}) is not a picture this can show", vergence_types::describe(other))),
    }
}

/// The helper's limits, set before it decodes (see the crate's comment).
/// Any limit that cannot be set ends the helper (exit 3): it never decodes
/// with less confinement than it means to have (a security pass's
/// finding).
fn limit_self() {
    confine(10);
}

/// Confines this process as the picture helper is confined (see the
/// crate's comment): every descriptor but the standard three closed, no
/// file written, no new descriptor, `cpu_seconds` of processor time, 4 GB
/// of address space, then capability mode on FreeBSD or no-new-privileges
/// and the seccomp filter on Linux. Anything that cannot be set ends the
/// process (exit 3). The PDF helper (vergence-pdf) uses it too, with more
/// time: it lives as long as its document's window.
pub fn confine(cpu_seconds: u64) {
    confine_allowing(cpu_seconds, &[]);
}

/// System calls a helper may allow beyond the list, by name, numbered for
/// this processor (Linux; empty elsewhere, where capability mode already
/// allows them).
pub mod calls {
    #[cfg(target_os = "linux")]
    pub use crate::seccomp::{GETPID, POLL};
    #[cfg(not(target_os = "linux"))]
    pub const POLL: &[u32] = &[];
    #[cfg(not(target_os = "linux"))]
    pub const GETPID: &[u32] = &[];
}

/// As [`confine`], with these system calls allowed as well on Linux, named
/// through [`calls`] (numbers differ by processor): the TLS helper waits on
/// its two descriptors with poll. Capability mode on FreeBSD already allows
/// such calls; the list only ever adds to the filter, never takes away.
pub fn confine_allowing(cpu_seconds: u64, extra_linux: &[u32]) {
    #[cfg(not(target_os = "linux"))]
    let _ = extra_linux;
    #[repr(C)]
    struct Rlimit {
        cur: u64,
        max: u64,
    }
    unsafe extern "C" {
        fn setrlimit(resource: i32, rlim: *const Rlimit) -> i32;
        fn close(fd: i32) -> i32;
    }
    fn refuse(what: &str) -> ! {
        eprintln!("vergence-decode: {what} could not be set; not decoding");
        std::process::exit(3);
    }
    // CPU seconds, file size (none written), open files (only the three
    // standard ones: no new descriptor at all), address space.
    #[cfg(target_os = "linux")]
    let limits: [(i32, u64); 4] = [(0, cpu_seconds), (1, 0), (7, 3), (9, 4 << 30)]; // CPU, FSIZE, NOFILE, AS
    #[cfg(target_os = "freebsd")]
    let limits: [(i32, u64); 4] = [(0, cpu_seconds), (1, 0), (8, 3), (10, 4 << 30)]; // CPU, FSIZE, NOFILE, VMEM (AS)
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let limits: [(i32, u64); 0] = [];
    let _ = cpu_seconds;
    // Nothing but the three standard descriptors stays open, however high
    // an inherited one is (a loop to 1024 missed those above).
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn syscall(n: i64, ...) -> i64;
        }
        // SAFETY: close_range(2) (436 on x86_64) from 3 to the highest, no flags.
        if unsafe { syscall(436, 3u32, u32::MAX, 0u32) } != 0 {
            for fd in 3..65536 {
                // SAFETY: close(2) on descriptors this process may hold; none is used after.
                unsafe { close(fd) };
            }
        }
    }
    #[cfg(target_os = "freebsd")]
    {
        unsafe extern "C" {
            fn closefrom(low: i32);
        }
        // SAFETY: closefrom(2) takes the lowest descriptor to close.
        unsafe { closefrom(3) };
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        let _ = close;
        refuse("a sandbox (none on this system)");
    }
    for (resource, value) in limits {
        let r = Rlimit { cur: value, max: value };
        // SAFETY: setrlimit(2) with a valid struct of two rlim_t.
        if unsafe { setrlimit(resource, &r) } != 0 {
            refuse("a resource limit");
        }
    }
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn prctl(option: i32, a: u64, b: u64, c: u64, d: u64) -> i32;
        }
        // SAFETY: PR_SET_NO_NEW_PRIVS (38) takes plain numbers.
        if unsafe { prctl(38, 1, 0, 0, 0) } != 0 {
            refuse("no-new-privileges");
        }
        if let Err(what) = seccomp::enter(extra_linux) {
            refuse(what);
        }
    }
    #[cfg(target_os = "freebsd")]
    {
        unsafe extern "C" {
            fn cap_enter() -> i32;
        }
        // SAFETY: cap_enter(2) takes nothing; from here no file system or network.
        if unsafe { cap_enter() } != 0 {
            refuse("capability mode");
        }
    }
}

/// Linux's counterpart of Capsicum for the helper (a security pass's
/// finding): a seccomp filter that allows only what decoding
/// a picture already in memory and writing the answer needs (memory,
/// reading and writing the standard descriptors, locks, the end). No open,
/// no socket, no unlink or rename, no signal to another process: any other
/// system call kills the helper, which its caller reports as a crash.
#[cfg(target_os = "linux")]
mod seccomp {
    #[repr(C)]
    struct SockFilter {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }
    #[repr(C)]
    struct SockFprog {
        len: u16,
        filter: *const SockFilter,
    }

    const LD_W_ABS: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
    const JEQ_K: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
    const RET_K: u16 = 0x06; // BPF_RET | BPF_K
    const RET_ALLOW: u32 = 0x7fff_0000;
    const RET_KILL_PROCESS: u32 = 0x8000_0000;
    // struct seccomp_data: nr at 0, arch at 4.
    const OFF_NR: u32 = 0;
    const OFF_ARCH: u32 = 4;

    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0xC000_003E; // AUDIT_ARCH_X86_64
    /// read, write, close, fstat, lseek, mmap, mprotect, munmap, brk,
    /// rt_sigprocmask, rt_sigreturn, readv, writev, sched_yield, mremap,
    /// madvise, exit, futex, sched_getaffinity, clock_gettime, exit_group,
    /// newfstatat, getrandom, statx.
    #[cfg(target_arch = "x86_64")]
    pub const ALLOWED: &[u32] =
        &[0, 1, 3, 5, 8, 9, 10, 11, 12, 14, 15, 19, 20, 24, 25, 28, 60, 202, 204, 228, 231, 262, 318, 332];

    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xC000_00B7; // AUDIT_ARCH_AARCH64
    /// The same calls by the kernel's generic numbers (arm64), in the same
    /// order: read 63, write 64, close 57, fstat 80, lseek 62, mmap 222,
    /// mprotect 226, munmap 215, brk 214, rt_sigprocmask 135, rt_sigreturn
    /// 139, readv 65, writev 66, sched_yield 124, mremap 216, madvise 233,
    /// exit 93, futex 98, sched_getaffinity 123, clock_gettime 113,
    /// exit_group 94, newfstatat 79, getrandom 278, statx 291.
    #[cfg(target_arch = "aarch64")]
    pub const ALLOWED: &[u32] =
        &[63, 64, 57, 80, 62, 222, 226, 215, 214, 135, 139, 65, 66, 124, 216, 233, 93, 98, 123, 113, 94, 79, 278, 291];

    /// Calls a helper may ask for beyond the list, by name, as this
    /// processor numbers them: waiting on descriptors (poll and ppoll; arm64
    /// has only ppoll), and its own process id.
    #[cfg(target_arch = "x86_64")]
    pub const POLL: &[u32] = &[7, 271];
    #[cfg(target_arch = "x86_64")]
    pub const GETPID: &[u32] = &[39];
    #[cfg(target_arch = "aarch64")]
    pub const POLL: &[u32] = &[73];
    #[cfg(target_arch = "aarch64")]
    pub const GETPID: &[u32] = &[172];
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    pub const POLL: &[u32] = &[];
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    pub const GETPID: &[u32] = &[];

    /// The filter program: the wrong architecture or a call not listed is
    /// killed.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn program(extra: &[u32]) -> Vec<SockFilter> {
        let f = |code, jt, jf, k| SockFilter { code, jt, jf, k };
        let mut p = vec![
            f(LD_W_ABS, 0, 0, OFF_ARCH),
            f(JEQ_K, 1, 0, ARCH),
            f(RET_K, 0, 0, RET_KILL_PROCESS),
            f(LD_W_ABS, 0, 0, OFF_NR),
        ];
        for &nr in ALLOWED.iter().chain(extra) {
            p.push(f(JEQ_K, 0, 1, nr));
            p.push(f(RET_K, 0, 0, RET_ALLOW));
        }
        p.push(f(RET_K, 0, 0, RET_KILL_PROCESS));
        p
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    pub fn enter(extra: &[u32]) -> Result<(), &'static str> {
        unsafe extern "C" {
            fn prctl(option: i32, a: u64, b: u64, c: u64, d: u64) -> i32;
        }
        let prog = program(extra);
        let fprog = SockFprog { len: prog.len() as u16, filter: prog.as_ptr() };
        // SAFETY: PR_SET_SECCOMP (22), SECCOMP_MODE_FILTER (2) with a valid
        // sock_fprog whose filter outlives the call (the kernel copies it).
        if unsafe { prctl(22, 2, &fprog as *const SockFprog as u64, 0, 0) } != 0 {
            return Err("the seccomp filter");
        }
        Ok(())
    }

    /// No list of system calls for this processor yet: refused rather than
    /// decoding unconfined.
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    pub fn enter(_extra: &[u32]) -> Result<(), &'static str> {
        Err("the seccomp filter (no system call list for this processor)")
    }
}

/// For the tests: limit itself as for a picture, then try to open a file.
/// Exit 4 if refused (FreeBSD's capability mode says ECAPMODE); on Linux the
/// seccomp filter kills it at the open instead. Exit 0 would mean it is not
/// confined.
fn check_confined() -> std::process::ExitCode {
    limit_self();
    match std::fs::File::open("/") {
        Ok(_) => {
            eprintln!("vergence-decode: NOT confined: a file could be opened");
            std::process::ExitCode::SUCCESS
        }
        Err(_) => std::process::ExitCode::from(4),
    }
}

/// The helper's whole work: the file from standard input, limits, the
/// picture to standard output. Exit 0 with an answer; 1 with why on
/// standard error; 2 for bad arguments.
pub fn helper_main() -> std::process::ExitCode {
    let mut size = Size::All;
    // What else the helper does with what it reads: a JPEG turned by its
    // tag, or pixels made a JPEG.
    let (mut turn, mut jpeg, mut quick) = (None, None, false);
    let mut art_job = None;
    for a in std::env::args().skip(1) {
        if a == "--check-confined" {
            return check_confined();
        }
        if let Some(j) = a.strip_prefix("--art=") {
            match art::Job::parse(j) {
                Some(j) => {
                    art_job = Some(j);
                    continue;
                }
                None => return std::process::ExitCode::from(2),
            }
        }
        if a == "--preview" {
            quick = true;
            continue;
        }
        if let Some(n) = a.strip_prefix("--turn=") {
            match n.parse::<u8>() {
                Ok(n) if n < 4 => turn = Some(n),
                _ => return std::process::ExitCode::from(2),
            }
            continue;
        }
        if let Some(q) = a.strip_prefix("--jpeg=") {
            match q.parse::<u8>() {
                Ok(q) if (1..=100).contains(&q) => jpeg = Some(q),
                _ => return std::process::ExitCode::from(2),
            }
            continue;
        }
        let (within, box_) = match (a.strip_prefix("--at-least="), a.strip_prefix("--within=")) {
            (Some(b), _) => (false, b),
            (_, Some(b)) => (true, b),
            _ => {
                eprintln!(
                    "usage: vergence-decode [--at-least=WxH | --within=WxH] < picture | --preview < jpeg | --turn=N < jpeg | --jpeg=QUALITY < pixels | --art=SHAPE,SIDE,QUALITY,STRIP < picture | --check-confined"
                );
                return std::process::ExitCode::from(2);
            }
        };
        let Some((w, h)) = box_.split_once('x') else { return std::process::ExitCode::from(2) };
        match (w.parse::<u32>(), h.parse::<u32>()) {
            (Ok(w), Ok(h)) if w > 0 && h > 0 => {
                let (w, h) = (w.min(16384), h.min(16384));
                size = if within { Size::Within(w, h) } else { Size::AtLeast(w, h) };
            }
            _ => return std::process::ExitCode::from(2),
        }
    }
    let mut data = Vec::new();
    if let Err(e) = std::io::stdin().lock().take(MAX_FILE as u64 + 1).read_to_end(&mut data) {
        eprintln!("{e}");
        return std::process::ExitCode::from(1);
    }
    if data.len() > MAX_FILE {
        eprintln!("the file is larger than {} MB", MAX_FILE >> 20);
        return std::process::ExitCode::from(1);
    }
    // A drawing's text needs fonts, which can only be read before the helper
    // confines itself (no file system after); only when it has text.
    let fonts = if vergence_types::of_bytes(&data) == Some("image/svg+xml") && svg_has_text(&data) {
        own_fonts()
    } else {
        Vec::new()
    };
    limit_self();
    if let Some(job) = art_job {
        return match art::make(&data, &job) {
            Ok(m) => {
                let mut out = std::io::stdout().lock();
                if out.write_all(&art::answer(&m)).and_then(|_| out.flush()).is_err() {
                    return std::process::ExitCode::from(1);
                }
                std::process::ExitCode::SUCCESS
            }
            Err(why) => {
                eprintln!("{why}");
                std::process::ExitCode::from(1)
            }
        };
    }
    if turn.is_some() || jpeg.is_some() || quick {
        let made = match (turn, jpeg) {
            _ if quick => preview_bytes(&data),
            (Some(n), _) if vergence_types::of_bytes(&data) != Some("image/jpeg") => {
                let _ = n;
                Err("not a JPEG".to_string())
            }
            (Some(n), _) => jpegturn::turned(&data, n),
            (_, Some(q)) => parse(&data)
                .ok_or_else(|| "not pixels as the helper sends them".to_string())
                .and_then(|p| jpeg_bytes(&p, q)),
            _ => unreachable!(),
        };
        return match made {
            Ok(bytes) => {
                let mut out = std::io::stdout().lock();
                if out.write_all(&bytes).and_then(|_| out.flush()).is_err() {
                    return std::process::ExitCode::from(1);
                }
                std::process::ExitCode::SUCCESS
            }
            Err(why) => {
                eprintln!("{why}");
                std::process::ExitCode::from(1)
            }
        };
    }
    match decode_bytes_sized(&data, size, &fonts) {
        Ok(p) => {
            let mut out = std::io::stdout().lock();
            if out.write_all(&encode(&p)).and_then(|_| out.flush()).is_err() {
                return std::process::ExitCode::from(1);
            }
            std::process::ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            std::process::ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 7, 255]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn a_strip_fits_within_the_box() {
        assert_eq!(Size::Within(256, 256).of(256, 500_000), (1, 256));
        assert_eq!(Size::Within(256, 256).of(1024, 512), (256, 128));
        assert_eq!(Size::Within(256, 256).of(100, 50), (100, 50), "never enlarged");
        // "At least" no longer keeps a strip whole (128M pixels): it is
        // shrunk, shape kept, to AT_LEAST_PIXELS at most.
        let (w, h) = Size::AtLeast(256, 256).of(256, 500_000);
        assert!(w as u64 * h as u64 <= AT_LEAST_PIXELS && h > w * 1000, "{w}x{h}");
    }

    #[test]
    fn a_png_decodes_and_shrinks_to_at_least_the_box() {
        let p = decode_bytes(&png(40, 20), None).unwrap();
        assert_eq!((p.width, p.height, p.frames.len()), (40, 20, 1));
        assert_eq!(&p.frames[0].rgba[..4], &[0, 0, 7, 255]);
        let p = decode_bytes(&png(400, 200), Some((100, 100))).unwrap();
        assert_eq!((p.width, p.height), (200, 100), "at least 100 on both sides, shape kept");
        let p = decode_bytes(&png(40, 20), Some((100, 100))).unwrap();
        assert_eq!((p.width, p.height), (40, 20), "never enlarged");
    }

    #[test]
    fn an_svg_is_drawn_at_its_size_or_as_asked() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#ff0000"/></svg>"##;
        let p = decode_bytes(svg, None).unwrap();
        assert_eq!((p.width, p.height), (20, 10));
        assert_eq!(&p.frames[0].rgba[..4], &[255, 0, 0, 255]);
        let p = decode_bytes(svg, Some((200, 50))).unwrap();
        assert_eq!((p.width, p.height), (200, 100));
    }

    /// Every icon the project ships is taken for an SVG and draws something
    /// at the dock's size (AlbumWall's, with a long comment before its
    /// <svg>, was taken for plain XML and the dock showed a letter).
    #[test]
    fn every_shipped_icon_draws() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/icons");
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        for dir in [root.clone(), root.join("places"), root.join("kinds")] {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                if e.path().extension().is_some_and(|x| x == "svg") {
                    files.push(e.path());
                }
            }
        }
        assert!(files.len() > 10, "{} icons found", files.len());
        for f in files {
            // In this process (decode_file would run whichever helper is
            // installed, maybe an older build).
            let data = std::fs::read(&f).unwrap();
            let p = decode_bytes(&data, Some((64, 64))).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            let ink = p.frames[0].rgba.as_chunks::<4>().0.iter().filter(|px| px[3] > 0).count();
            assert!(ink > 64 * 64 / 10, "{}: {ink} pixels drawn", f.display());
        }
    }

    /// A small file can say many large frames: what is shrunk shows one, and
    /// only one is decoded and sent.
    #[test]
    fn what_is_shrunk_is_one_frame() {
        let mut gif = Vec::new();
        {
            let mut e = image::codecs::gif::GifEncoder::new(&mut gif);
            for n in 0..5u8 {
                let img = image::RgbaImage::from_pixel(64, 900, image::Rgba([n * 40, 0, 0, 255]));
                e.encode_frame(image::Frame::new(img)).unwrap();
            }
        }
        assert_eq!(decode_bytes(&gif, None).unwrap().frames.len(), 5);
        assert_eq!(decode_bytes(&gif, Some((64, 64))).unwrap().frames.len(), 1);
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert!(decode_bytes(b"just some text", None).unwrap_err().contains("not a picture"));
        // An SVG's text: nothing without fonts, ink with Vergence's own.
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><text x="4" y="30" font-family="sans-serif" font-size="28" fill="#ffffff">Hello</text></svg>"##;
        assert!(svg_has_text(svg));
        let ink = |p: &Picture| p.frames[0].rgba.chunks_exact(4).filter(|px| px[3] > 0).count();
        assert_eq!(ink(&decode_bytes(svg, None).unwrap()), 0, "no fonts, no text");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/fonts");
        let fonts: Vec<Vec<u8>> = ["InterVariable.ttf", "LiberationSerif-Regular.ttf", "JetBrainsMono-Variable.ttf"]
            .iter()
            .map(|f| std::fs::read(dir.join(f)).unwrap())
            .collect();
        assert!(ink(&decode_bytes_with(svg, None, &fonts).unwrap()) > 100, "the text is drawn");
        assert!(decode_bytes(b"\x89PNG\r\n\x1a\nbroken", None).is_err());
        assert!(decode_bytes(b"GIF89a\x01", None).is_err());
    }

    #[test]
    fn an_answer_round_trips_and_garbage_is_refused() {
        let p = Picture {
            width: 2,
            height: 1,
            frames: vec![
                Frame { delay_ms: 0, rgba: vec![1, 2, 3, 4, 5, 6, 7, 8] },
                Frame { delay_ms: 40, rgba: vec![9; 8] },
            ],
        };
        assert_eq!(parse(&encode(&p)), Some(p.clone()));
        let mut cut = encode(&p);
        cut.pop();
        assert_eq!(parse(&cut), None);
        assert_eq!(parse(b"VDEC1\xff\xff\xff\xff\xff\xff\xff\xff\x01\0\0\0"), None, "a size beyond the limit");
        assert_eq!(shrunk(7776, 5184, (560, 315)), (560, 373));
        // A thin strip is not kept whole: at most AT_LEAST_PIXELS.
        let (w, h) = shrunk(1, 268_000_000, (600, 600));
        assert!(w as u64 * h as u64 <= AT_LEAST_PIXELS, "{w}x{h}");
        let (w, h) = shrunk(268_000_000, 1, (600, 600));
        assert!(w as u64 * h as u64 <= AT_LEAST_PIXELS, "{w}x{h}");
        assert_eq!(shrunk(4000, 3000, (600, 600)), (800, 600), "an ordinary photo as before");
    }

    /// The helper itself, run as the program that asks does, when it is built
    /// (it is a bin of this crate: cargo builds it with the tests).
    #[test]
    fn the_helper_decodes_a_file_apart() {
        let Some(helper) = std::env::current_exe()
            .ok()
            .and_then(|e| Some(e.parent()?.parent()?.join("vergence-decode")))
            .filter(|p| p.is_file())
        else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("vergence-decode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("p.png");
        std::fs::write(&file, png(30, 10)).unwrap();
        let out = std::process::Command::new(&helper)
            .arg("--at-least=6x2")
            .stdin(std::fs::File::open(&file).unwrap())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let p = parse(&out.stdout).unwrap();
        assert_eq!((p.width, p.height), (6, 2));
        std::fs::write(&file, b"not a picture").unwrap();
        let out = std::process::Command::new(&helper).stdin(std::fs::File::open(&file).unwrap()).output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn helper() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|e| Some(e.parent()?.parent()?.join("vergence-decode")))
            .filter(|p| p.is_file())
    }

    /// A 2 x 2 BMP, 32 bits, bottom-up.
    fn bmp() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"BM");
        b.extend_from_slice(&(54u32 + 16).to_le_bytes());
        b.extend_from_slice(&[0; 4]);
        b.extend_from_slice(&54u32.to_le_bytes());
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&2i32.to_le_bytes());
        b.extend_from_slice(&2i32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        b.extend_from_slice(&[0; 24]);
        for _ in 0..4 {
            b.extend_from_slice(&[0, 0, 255, 0]);
        }
        b
    }

    fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(16, 8, |x, y| image::Rgba([x as u8 * 9, y as u8 * 20, 7, 255]));
        let mut out = Vec::new();
        let pic = if format == image::ImageFormat::Jpeg {
            image::DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(img).to_rgb8())
        } else {
            image::DynamicImage::ImageRgba8(img)
        };
        pic.write_to(&mut std::io::Cursor::new(&mut out), format).unwrap();
        out
    }

    fn animated_gif() -> Vec<u8> {
        use image::codecs::gif::GifEncoder;
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut out);
            for i in 0..3u8 {
                let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([i * 80, 0, 0, 255]));
                enc.encode_frame(image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(100, 1)))
                    .unwrap();
            }
        }
        out
    }

    /// Every format, through the real helper with its limits on (seccomp on
    /// Linux, Capsicum on FreeBSD): a system call the filter lacks would kill
    /// it here.
    #[test]
    fn the_confined_helper_decodes_every_format() {
        let Some(helper) = helper() else { return };
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#ff0000"/></svg>"##.to_vec();
        let cases: Vec<(&str, Vec<u8>, (u32, u32), usize)> = vec![
            ("png", encoded(image::ImageFormat::Png), (16, 8), 1),
            ("jpeg", encoded(image::ImageFormat::Jpeg), (16, 8), 1),
            ("webp", encoded(image::ImageFormat::WebP), (16, 8), 1),
            ("gif", animated_gif(), (4, 4), 3),
            ("bmp", bmp(), (2, 2), 1),
            ("svg", svg, (20, 10), 1),
        ];
        let dir = std::env::temp_dir().join(format!("vergence-decode-all-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes, size, frames) in cases {
            let file = dir.join(name);
            std::fs::write(&file, &bytes).unwrap();
            let out = std::process::Command::new(&helper).stdin(std::fs::File::open(&file).unwrap()).output().unwrap();
            assert!(out.status.success(), "{name}: {:?} {}", out.status, String::from_utf8_lossy(&out.stderr));
            let p = parse(&out.stdout).unwrap();
            assert_eq!(((p.width, p.height), p.frames.len()), (size, frames), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Once limited, the helper cannot open a file: refused (exit 4) or
    /// killed by the filter, never allowed (exit 0).
    #[test]
    fn the_confined_helper_cannot_open_a_file() {
        let Some(helper) = helper() else { return };
        let out = std::process::Command::new(&helper).arg("--check-confined").output().unwrap();
        assert!(!out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(out.status.signal(), Some(31), "killed by seccomp (SIGSYS): {:?}", out.status);
        }
        #[cfg(target_os = "freebsd")]
        assert_eq!(out.status.code(), Some(4), "{}", String::from_utf8_lossy(&out.stderr));
    }
    /// Pixels made a JPEG, turned by its tag alone, and decoded: the picture
    /// comes back turned, its left side at the top after one turn to the
    /// right, and the file but 36 bytes longer (the tag's segment).
    #[test]
    fn a_jpeg_made_of_pixels_turns_by_its_tag() {
        let (w, h) = (16u32, 8u32);
        let mut rgba = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                rgba.extend(if x < w / 2 { [220, 30, 30, 255] } else { [30, 30, 220, 255] });
            }
        }
        let p = Picture { width: w, height: h, frames: vec![Frame { delay_ms: 0, rgba }] };
        let jpeg = jpeg_bytes(&p, 95).unwrap();
        assert_eq!(vergence_types::of_bytes(&jpeg), Some("image/jpeg"));
        let upright = decode_bytes(&jpeg, None).unwrap();
        assert_eq!((upright.width, upright.height), (16, 8));
        let turned = jpegturn::turned(&jpeg, 1).unwrap();
        assert_eq!(turned.len(), jpeg.len() + 36);
        let t = decode_bytes(&turned, None).unwrap();
        assert_eq!((t.width, t.height), (8, 16));
        let at = |pic: &Picture, x: u32, y: u32| {
            let i = ((y * pic.width + x) * 4) as usize;
            (pic.frames[0].rgba[i], pic.frames[0].rgba[i + 2])
        };
        let (top, foot) = (at(&t, 4, 2), at(&t, 4, 13));
        assert!(top.0 > 150 && top.1 < 100, "the left side (red) is at the top: {top:?}");
        assert!(foot.1 > 150 && foot.0 < 100, "the right side (blue) is at the foot: {foot:?}");
        // Three more turns: upright again, the same size of file.
        let back = jpegturn::turned(&turned, 3).unwrap();
        assert_eq!(back.len(), turned.len());
        let b = decode_bytes(&back, None).unwrap();
        assert_eq!((b.width, b.height), (16, 8));
        // What shows through is laid over white.
        let clear = Picture { width: 8, height: 8, frames: vec![Frame { delay_ms: 0, rgba: vec![0; 8 * 8 * 4] }] };
        let white = decode_bytes(&jpeg_bytes(&clear, 90).unwrap(), None).unwrap();
        assert!(white.frames[0].rgba[..3].iter().all(|c| *c > 240));
    }
}
