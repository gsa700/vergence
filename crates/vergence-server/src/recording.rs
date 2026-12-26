//! Screen recording, the server's side (recording milestone 1, step 2).
//!
//! A recording is a view of one screen as Remote's are (drm.rs, marked
//! `record`): drawn at the screen's own pixels, the password prompt left
//! out, nothing of the lock. On Remote's clock (every 16 ms while any view
//! is open) what changed is pulled and handed to the helper,
//! libexec/vergence/vergence-record (crates/vergence-record), which encodes
//! it with the system's GStreamer into the file the server opened. Nothing
//! of GStreamer is loaded here.
//!
//! The helper's two shared pictures are kept whole: what changed since a
//! picture was last written is copied into it (each keeps its own list),
//! so a still screen sends nothing and a blinking caret a few rows.
//!
//! The file is opened here, `Screen Recording <date> at <h.m.s>.part` in
//! ~/Videos/Screen Recordings/<date>/ (the folder 0700, the file 0600), and
//! named with the helper's extension once it says the file is whole; it is
//! removed if the recording fails or is given up.
//!
//! It stops by itself when the screen locks, the session ends, its screen
//! goes or changes size, or less than [`ROOM`] would be left on the disk;
//! what was taken is kept. A tile on the dock says it runs, for how long,
//! and stops it.

use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use smithay::reexports::calloop::channel;
use vergence_protocol::shm::ShmFile;
use vergence_record::proto::{self, Ask, Formats, Sound, Told};

use crate::Server;
use crate::wake::InsertMarked;

/// A recording stops, its file kept, when less than this would be left.
pub const ROOM: u64 = 1 << 30;

/// More changed rectangles than this owed to a picture: the whole of it.
const OWED_MAX: usize = 64;

/// A rectangle in the recorded part's pixels: x, y, width, height.
type Part = (u32, u32, u32, u32);

/// The helper's pictures (XRGB8888: blue, green, red, unused in memory) as
/// the thumbnail takes them (red, green, blue, opaque).
pub fn xrgb_to_rgba(xrgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(xrgb.len());
    for p in xrgb.chunks_exact(4) {
        out.extend_from_slice(&[p[2], p[1], p[0], 255]);
    }
    out
}

/// The helper's `--fit` for W x H: whether it says "full". Given 30 s (a
/// cold plugin registry takes a couple); past that it is stopped (this
/// child alone, by its pid) and the answer is no.
fn ask_fit(program: &Path, w: u32, h: u32, words: &str) -> bool {
    use std::io::Read;
    let Ok(mut child) = Command::new(program)
        .args(["--fit", &w.to_string(), &h.to_string(), words])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let until = Instant::now() + std::time::Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                tracing::warn!("recording: the helper's --fit {w}x{h} took too long");
                return false;
            }
        }
    }
    let mut out = String::new();
    if let Some(mut o) = child.stdout.take() {
        let _ = o.read_to_string(&mut out);
    }
    out.lines().any(|l| l.starts_with("full "))
}

/// What is recorded.
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// A screen, by its connector's name.
    Screen(String),
    /// A part of the screen, in logical points (as windows are placed);
    /// taken from the screen its middle is on, clipped to it.
    Area { x: i32, y: i32, w: i32, h: i32 },
}

/// The helper said, or went.
pub enum Heard {
    Told(u64, Told),
    Gone(u64),
}

/// The recording now, while one runs.
pub struct Rec {
    serial: u64,
    view: u32,
    source: String,
    /// The view's size in pixels, and the part of it recorded.
    view_size: (u32, u32),
    part: Part,
    pid: u32,
    /// The recording's own thread: the pictures copied, and all that is
    /// said to the helper (in order: its frames, then Stop or Quit).
    jobs: std::sync::mpsc::Sender<Job>,
    /// The slots the helper has let go of.
    free: [bool; proto::SLOTS as usize],
    /// The part as it is now, XRGB8888 (as the helper takes it), kept by
    /// the recording's thread; read at the end for the thumbnail.
    now: Arc<Mutex<Vec<u8>>>,
    /// Pictures came that no slot was free for: the next free slot gets them.
    changed: bool,
    /// When the newest picture handed on was drawn, and its time in the file.
    last_at: Option<Instant>,
    last_ns: u64,
    /// Pictures handed on in the last whole second, and the server's own
    /// time for them (said by `vctl record`).
    rate: Rate,
    /// Pictures a second asked (the setting, at most the screen's refresh),
    /// the time between them, and the screen's own frame.
    per_second: u32,
    every: std::time::Duration,
    frame: std::time::Duration,
    /// When the next picture is due: taken at the first frame the screen
    /// draws from about then (half a frame early is on time).
    due: Option<Instant>,
    /// The helper reads the pictures from a ring of buffers in graphics
    /// memory (copied there on the GPU), not from the shared slots.
    ring: bool,
    /// The ring was sent and the helper has not yet said whether it took
    /// it: no picture goes either way meanwhile.
    importing: bool,
    /// The server's end of the helper's descriptor 5, the ring sent on it.
    ring_socket: Option<std::os::unix::net::UnixStream>,
    /// How the pictures reach the helper, for `vctl record`: "graphics
    /// memory", or "shared memory" and why not the other.
    way: String,
    /// What the helper uses, once ready: encoder, codec, hardware, extension.
    ready: Option<(String, String, bool, String)>,
    started: Instant,
    /// The file being written, and its stem (`Screen Recording ... at ...`).
    file: PathBuf,
    /// Stop was asked of the helper (or Quit): no more frames.
    stopping: bool,
    /// Why it stopped, when it stopped by itself.
    why: Option<String>,
    /// What the helper said this system lacks (the sound, before Ready):
    /// the recording goes on without it.
    missing: Vec<String>,
}

/// The recording's state in the server.
#[derive(Default)]
pub struct Recording {
    pub now: Option<Rec>,
    serial: u64,
    /// The helper's words reach the main loop here (made once).
    sender: Option<channel::Sender<Heard>>,
    /// The last recording's end, for `vctl record status`.
    pub last: String,
    /// Whether a screen of this many pixels is recorded whole, for each
    /// formats choice (true: compatible): the helper's `--fit`, asked once
    /// on a thread; None while it is asked. Until known, at most H.264's.
    fits: std::collections::HashMap<(u32, u32, bool), Option<bool>>,
}

/// The helper: beside the server (a checkout's target/), else
/// PREFIX/libexec/vergence, else /usr/local's.
fn helper_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("vergence-record"),
        dir.parent()?.join("libexec/vergence/vergence-record"),
        PathBuf::from("/usr/local/libexec/vergence/vergence-record"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// Settings > Screen Capture: desktop.toml [recording], read at
/// each start (step 7).
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub formats: Formats,
    /// Where recordings go, `~/` or absolute; a folder for each day inside.
    pub folder: String,
    /// Pictures a second: `rate = 15 | 30 | 60 | "screen"`.
    pub rate: RateSetting,
}

/// How many pictures a second a recording takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateSetting {
    /// This many, at most the screen's own refresh.
    Fixed(u32),
    /// Each frame the screen draws, up to [`RATE_MAX`].
    Screen,
}

/// Small files at 15, smooth enough for most at 30 (the default), 60 and
/// the screen's own for when smoothness is the point.
pub const RATE_DEFAULT: u32 = 30;

/// The most pictures a second a recording takes, whatever the screen.
pub const RATE_MAX: u32 = 240;

impl RateSetting {
    /// The rate for a screen refreshing `refresh_mhz` (millihertz; 0 when
    /// unknown: 60 Hz): never more than it draws.
    pub fn on(self, refresh_mhz: i32) -> u32 {
        let screen = if refresh_mhz > 0 { ((refresh_mhz as f64) / 1000.0).round() as u32 } else { 60 };
        let screen = screen.clamp(1, RATE_MAX);
        match self {
            RateSetting::Fixed(n) => n.clamp(1, screen),
            RateSetting::Screen => screen,
        }
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            formats: Formats::Best,
            folder: "~/Videos/Screen Recordings".into(),
            rate: RateSetting::Fixed(RATE_DEFAULT),
        }
    }
}

pub fn config_from(text: &str) -> Config {
    let mut c = Config::default();
    let Some(t) = text.parse::<toml::Table>().ok().and_then(|t| t.get("recording").and_then(|s| s.as_table()).cloned())
    else {
        return c;
    };
    if t.get("formats").and_then(|v| v.as_str()) == Some("compatible") {
        c.formats = Formats::Compatible;
    }
    if let Some(f) = t
        .get("folder")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|f| !f.is_empty() && (f.starts_with('/') || f.starts_with("~/")))
    {
        c.folder = f.to_string();
    }
    match t.get("rate") {
        Some(toml::Value::String(s)) if s == "screen" => c.rate = RateSetting::Screen,
        Some(toml::Value::Integer(n)) if (1..=RATE_MAX as i64).contains(n) => c.rate = RateSetting::Fixed(*n as u32),
        _ => {}
    }
    c
}

pub fn config() -> Config {
    config_from(&vergence_config::effective_text_with(crate::wallpaper::desktop_path().as_deref()))
}

/// The setting's folder (~/Videos/Screen Recordings by default) and the
/// day's inside it, for the moment `l`.
pub fn folder(l: &vergence_shell::tiles::Local) -> PathBuf {
    folder_in(&config().folder, l)
}

fn folder_in(setting: &str, l: &vergence_shell::tiles::Local) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    let base = match setting.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(setting),
    };
    base.join(format!("{:04}-{:02}-{:02}", l.year, l.month + 1, l.mday))
}

/// `Screen Recording <date> at <h.m.s>` for the moment `l`.
pub fn stem(l: &vergence_shell::tiles::Local) -> String {
    format!(
        "Screen Recording {:04}-{:02}-{:02} at {:02}.{:02}.{:02}",
        l.year,
        l.month + 1,
        l.mday,
        l.hour,
        l.min,
        l.sec
    )
}

/// `<stem>.<ext>` in `dir`, or `<stem> (2).<ext>` and on if taken.
fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    (1..)
        .map(|n| if n == 1 { dir.join(format!("{stem}.{ext}")) } else { dir.join(format!("{stem} ({n}).{ext}")) })
        .find(|p| !p.exists())
        .expect("a free name")
}

/// Whether the helper's render node is the one the server draws on (the
/// same device, so a tiled layout both know may be used), by the paths'
/// real places.
pub fn same_node(ours: Option<&Path>, theirs: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    ours.is_some_and(|o| real(o) == real(theirs))
}

/// The [`proto::Buffers`] message for a ring: each buffer's planes, its
/// format and layout from the first (all were made alike).
fn ring_message(ring: &[smithay::backend::allocator::dmabuf::Dmabuf]) -> proto::Buffers {
    use smithay::backend::allocator::Buffer;
    let first = ring.first();
    let size = first.map(|d| d.size()).unwrap_or_default();
    proto::Buffers {
        width: size.w as u32,
        height: size.h as u32,
        fourcc: first.map_or(proto::DRM_XRGB8888, |d| d.format().code as u32),
        modifier: first.map_or(proto::MODIFIER_LINEAR, |d| u64::from(d.format().modifier)),
        buffers: ring
            .iter()
            .map(|d| d.offsets().zip(d.strides()).map(|(offset, stride)| proto::Plane { offset, stride }).collect())
            .collect(),
    }
}

/// The part of a view (`size` pixels) recorded for `what`: the screen's
/// whole, or the area (logical, on a screen at `geo` and `scale`) in its
/// pixels, clipped. Even sides: encoders take only those.
pub fn part_of(what: &What, size: (u32, u32), geo: (i32, i32, i32, i32), scale: f64) -> Result<Part, String> {
    let even = |v: u32| v & !1;
    let (x, y, w, h) = match *what {
        What::Screen(_) => (0, 0, size.0, size.1),
        What::Area { x, y, w, h } => {
            let px = |v: i32| (v as f64 * scale).round() as i64;
            let (x0, y0) = (px(x - geo.0).max(0), px(y - geo.1).max(0));
            let x1 = px(x + w - geo.0).min(size.0 as i64);
            let y1 = px(y + h - geo.1).min(size.1 as i64);
            if x1 <= x0 || y1 <= y0 {
                return Err("the area is not on the screen".into());
            }
            (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
        }
    };
    let (w, h) = (even(w), even(h));
    if w < 16 || h < 16 {
        return Err("too small to record (16 x 16 pixels at least)".into());
    }
    Ok((x, y, w, h))
}

/// Pixels of a pulled rectangle (RGBA, `rw` wide, at `rx, ry` in the view)
/// copied into the part's picture `now` (XRGB8888, `part`); the piece that
/// fell inside the part, in its pixels.
pub fn take_into(now: &mut [u8], part: Part, rx: u32, ry: u32, rw: u32, rh: u32, rgba: &[u8]) -> Option<Part> {
    let (px, py, pw, ph) = part;
    let x0 = rx.max(px);
    let y0 = ry.max(py);
    let x1 = (rx + rw).min(px + pw);
    let y1 = (ry + rh).min(py + ph);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    for y in y0..y1 {
        let src = ((y - ry) * rw + (x0 - rx)) as usize * 4;
        let dst = ((y - py) * pw + (x0 - px)) as usize * 4;
        for i in 0..(x1 - x0) as usize {
            let s = &rgba[src + i * 4..src + i * 4 + 4];
            // XRGB8888 in memory, little-endian: blue, green, red, unused.
            now[dst + i * 4..dst + i * 4 + 4].copy_from_slice(&[s[2], s[1], s[0], 255]);
        }
    }
    Some((x0 - px, y0 - py, x1 - x0, y1 - y0))
}

/// Pictures a second, counted.
#[derive(Default)]
struct Rate {
    since: Option<Instant>,
    frames: u32,
    busy: std::time::Duration,
    lost: u32,
    /// The last whole second's: pictures, the main thread's time for each
    /// in milliseconds, and pictures lost (see [`Rate::add`]).
    shown: Option<(u32, f64, u32)>,
}

impl Rate {
    /// `frames` handed on, taking `busy` of the main thread; `lost`
    /// pictures that the screen changed for but the file will not have: one
    /// written over before a slot was free for it (the encoder behind), or
    /// due while the screen drew nothing (the desktop behind).
    fn add(&mut self, frames: u32, busy: std::time::Duration, lost: u32) {
        let since = *self.since.get_or_insert_with(Instant::now);
        self.frames += frames;
        self.busy += busy;
        self.lost += lost;
        if since.elapsed().as_secs_f64() >= 1.0 {
            let secs = since.elapsed().as_secs_f64();
            let fps = (self.frames as f64 / secs).round() as u32;
            let ms = if self.frames == 0 { 0.0 } else { self.busy.as_secs_f64() * 1000.0 / self.frames as f64 };
            let lost = (self.lost as f64 / secs).round() as u32;
            self.shown = Some((fps, ms, lost));
            *self = Rate { shown: self.shown, ..Rate::default() };
        }
    }
}

/// Behind: of `asked` a second, about how many the file has of their own
/// (the rest repeat the picture before), when that is clearly fewer.
pub fn kept_of(asked: u32, lost: u32) -> Option<u32> {
    // A picture or two now and then is not worth saying.
    (lost * 10 > asked).then(|| asked.saturating_sub(lost))
}

/// The pacing: whether a frame drawn at `now` takes the picture due at
/// `due` (half a frame early counts as on time: frames drift against the
/// rate); and if so, when the next is due and how many due between were
/// missed (no frame drawn for them).
pub fn pace(
    due: Instant,
    now: Instant,
    every: std::time::Duration,
    frame: std::time::Duration,
) -> Option<(Instant, u32)> {
    if now + frame / 2 < due {
        return None;
    }
    let late = now.saturating_duration_since(due);
    let missed = (late.as_nanos() / every.as_nanos().max(1)) as u32;
    // On the rate's own grid, from the one this frame took.
    Some((due + every * (missed + 1), missed))
}

/// What the recording's thread is given.
pub enum Job {
    /// Pieces read back, copied into the picture; then, with a slot, the
    /// picture written into it and handed to the helper at `ns`.
    Pictures { reads: Vec<crate::drm::RecordRead>, send: Option<(u8, u64)> },
    /// Said to the helper after everything before it (Stop, Quit).
    Say(Ask),
    /// The part copied into ring buffer `slot` on the GPU: once the copy is
    /// done (its fence passed), the buffer handed to the helper at `ns`.
    Ring { sync: smithay::backend::renderer::sync::SyncPoint, slot: u8, ns: u64 },
}

/// The recording's own thread: it keeps the part's picture (`now`) and
/// what each slot still lacks, writes the slots and speaks to the helper,
/// so none of it waits on the server's main thread. It ends, and the
/// helper's input with it, when the recording lets go of its sender.
fn spawn_worker(
    mut to: ChildStdin,
    mut shm: ShmFile,
    part: Part,
    now: Arc<Mutex<Vec<u8>>>,
) -> Result<std::sync::mpsc::Sender<Job>, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("record-pictures".into())
        .spawn(move || {
            let whole = vec![(0, 0, part.2, part.3)];
            let mut owed: Vec<Vec<Part>> = vec![whole.clone(); proto::SLOTS as usize];
            let len = proto::slot_len(part.2, part.3);
            while let Ok(job) = rx.recv() {
                match job {
                    Job::Pictures { reads, send } => {
                        let mut now = now.lock().unwrap_or_else(|e| e.into_inner());
                        for read in &reads {
                            let (x, y, w, h) = read.rect;
                            if let Some(p) = copy_into(&mut now, part, x, y, w, h, read.bytes()) {
                                for o in owed.iter_mut() {
                                    if o.len() >= OWED_MAX {
                                        *o = whole.clone();
                                    } else {
                                        o.push(p);
                                    }
                                }
                            }
                        }
                        drop(reads);
                        if let Some((slot, ns)) = send {
                            let at = proto::slot_offset(part.2, part.3, slot);
                            let o = std::mem::take(&mut owed[slot as usize]);
                            copy_owed(&mut shm.bytes()[at..at + len], &now, part.2, &o);
                            drop(now);
                            if proto::write(&mut to, &Ask::Frame { slot, ns }.encode()).is_err() {
                                return;
                            }
                        }
                    }
                    Job::Say(ask) => {
                        let _ = proto::write(&mut to, &ask.encode());
                    }
                    Job::Ring { sync, slot, ns } => {
                        // The GPU's copy finishes while the server goes on.
                        let _ = sync.wait();
                        if proto::write(&mut to, &Ask::Frame { slot, ns }.encode()).is_err() {
                            return;
                        }
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

/// Pixels read back (XRGB8888 already, `rw` wide, at `rx, ry` in the view)
/// copied into the part's picture `now`, row by row; the piece that fell
/// inside the part, in its pixels.
pub fn copy_into(now: &mut [u8], part: Part, rx: u32, ry: u32, rw: u32, rh: u32, xrgb: &[u8]) -> Option<Part> {
    let (px, py, pw, ph) = part;
    let x0 = rx.max(px);
    let y0 = ry.max(py);
    let x1 = (rx + rw).min(px + pw);
    let y1 = (ry + rh).min(py + ph);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let n = (x1 - x0) as usize * 4;
    for y in y0..y1 {
        let src = ((y - ry) * rw + (x0 - rx)) as usize * 4;
        let dst = ((y - py) * pw + (x0 - px)) as usize * 4;
        now[dst..dst + n].copy_from_slice(&xrgb[src..src + n]);
    }
    Some((x0 - px, y0 - py, x1 - x0, y1 - y0))
}

/// Rectangles of `now` (the part's picture, `pw` wide) copied into `slot`.
pub fn copy_owed(slot: &mut [u8], now: &[u8], pw: u32, owed: &[Part]) {
    for &(x, y, w, h) in owed {
        for row in y..y + h {
            let at = (row * pw + x) as usize * 4;
            let n = w as usize * 4;
            slot[at..at + n].copy_from_slice(&now[at..at + n]);
        }
    }
}

/// Bytes free to an ordinary user on the disk holding `dir`.
fn room_at(dir: &Path) -> Option<u64> {
    #[cfg(target_os = "linux")]
    #[repr(C)]
    struct StatVfs {
        bsize: u64,
        frsize: u64,
        blocks: u64,
        bfree: u64,
        bavail: u64,
        files: u64,
        ffree: u64,
        favail: u64,
        fsid: u64,
        flag: u64,
        namemax: u64,
        spare: [i32; 6],
    }
    #[cfg(target_os = "freebsd")]
    #[repr(C)]
    struct StatVfs {
        bavail: u64,
        bfree: u64,
        blocks: u64,
        favail: u64,
        ffree: u64,
        files: u64,
        bsize: u64,
        flag: u64,
        frsize: u64,
        fsid: u64,
        namemax: u64,
    }
    unsafe extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buf: *mut StatVfs) -> i32;
    }
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<StatVfs>::zeroed();
    // SAFETY: a NUL-ended path and a buffer of the platform's struct statvfs.
    if unsafe { statvfs(c.as_ptr(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statvfs filled it.
    let st = unsafe { st.assume_init() };
    Some(st.bavail.saturating_mul(st.frsize.max(1)))
}

unsafe extern "C" {
    fn dup2(from: i32, to: i32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    fn close(fd: i32) -> i32;
}
const F_DUPFD: i32 = 0;

impl Server {
    /// Starts recording `what`; a line saying so, or why not.
    pub fn record_start(
        &mut self,
        what: What,
        formats: Formats,
        sound: Sound,
        pointer: bool,
    ) -> Result<String, String> {
        if self.recording.now.is_some() {
            return Err("already recording".into());
        }
        if self.session_locked() || crate::greeter() {
            return Err("the screen is locked".into());
        }
        if self.resume.exiting {
            return Err("the session is ending".into());
        }
        if self.backend.is_none() {
            return Err("only with --drm".into());
        }
        // The screen: named, or the one the area's middle is on.
        let source = match &what {
            What::Screen(name) => name.clone(),
            What::Area { x, y, w, h } => {
                let mid = smithay::utils::Point::<f64, smithay::utils::Logical>::from((
                    *x as f64 + *w as f64 / 2.0,
                    *y as f64 + *h as f64 / 2.0,
                ));
                self.space
                    .outputs()
                    .find(|o| self.space.output_geometry(o).is_some_and(|g| g.to_f64().contains(mid)))
                    .map(|o| o.name())
                    .ok_or("the area is on no screen")?
            }
        };
        let output =
            self.space.outputs().find(|o| o.name() == source).cloned().ok_or(format!("no screen named {source}"))?;
        let geo = self.space.output_geometry(&output).ok_or("the screen has no place")?;
        // The view's pixels: the screen's own, or fewer on a screen larger
        // than H.264 takes (a 5K one) unless its encoder takes it whole (the
        // helper said so: HEVC on the graphics chip); the area is taken at
        // the same scale.
        let whole = self.record_whole(&source, formats);
        let (size, scale) = crate::drm::record_px_whole(geo.size, output.current_scale().fractional_scale(), whole);
        let part = part_of(&what, size, (geo.loc.x, geo.loc.y, geo.size.w, geo.size.h), scale)?;
        let program =
            helper_path().ok_or("the recording helper (libexec/vergence/vergence-record) is not installed")?;

        // The file, opened here: the helper opens nothing of the person's.
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let (l, _) = vergence_shell::tiles::now_at(secs).ok_or("no local time")?;
        let dir = folder(&l);
        let file = {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| e.to_string())?;
            let path = free_name(&dir, &stem(&l), "part");
            // O_EXCL: never a file (or a link) already there.
            let f = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .map_err(|e| e.to_string())?;
            (path, f)
        };
        let (path, out) = file;
        let mut shm = match ShmFile::new(proto::slot_len(part.2, part.3) * proto::SLOTS as usize) {
            Ok(s) => s,
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                return Err(format!("no memory for the pictures: {e}"));
            }
        };
        shm.bytes().fill(0);

        // Descriptor 5: the GPU buffers' socket (the ring is sent on it after
        // Ready, if the helper can take one).
        let (ring_socket, ring_end) =
            std::os::unix::net::UnixStream::pair().map_err(|e| format!("the recording helper: {e}"))?;
        let (fd3, fd4, fd5) = (out.as_raw_fd(), shm.fd(), ring_end.as_raw_fd());
        let mut command = Command::new(&program);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        // SAFETY: between fork and exec only fcntl, dup2 and close, all
        // async-signal-safe: the file becomes the helper's descriptor 3 and
        // the pictures its 4, the ring's socket its 5, kept across the exec
        // (dup2 clears close-on-exec). Each is first copied out of the way
        // (10 or above), so none lands on another.
        unsafe {
            use std::os::unix::process::CommandExt;
            command.pre_exec(move || {
                let high = |fd: i32| {
                    let h = fcntl(fd, F_DUPFD, 10);
                    if h < 0 { Err(std::io::Error::last_os_error()) } else { Ok(h) }
                };
                let (a, b, c) = (high(fd3)?, high(fd4)?, high(fd5)?);
                for (from, to) in [(a, 3), (b, 4), (c, 5)] {
                    if dup2(from, to) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    close(from);
                }
                Ok(())
            });
        }
        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                return Err(format!("the recording helper could not start: {e}"));
            }
        };
        drop(out);
        drop(ring_end);
        let (Some(mut to), Some(mut from)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = std::fs::remove_file(&path);
            return Err("the recording helper could not start".into());
        };
        let pid = child.id();
        self.recording.serial += 1;
        let serial = self.recording.serial;
        let sender = self.recording_sender();
        std::thread::Builder::new()
            .name("record-helper".into())
            .spawn(move || {
                while let Ok(Some((kind, body))) = proto::read_frame(&mut from) {
                    if let Some(t) = Told::decode(kind, &body) {
                        let _ = sender.send(Heard::Told(serial, t));
                    }
                }
                let _ = child.wait();
                let _ = sender.send(Heard::Gone(serial));
            })
            .map_err(|e| e.to_string())?;
        // The rate: the setting's, never more than the screen draws.
        let refresh_mhz = output.current_mode().map_or(0, |m| m.refresh);
        let per_second = config().rate.on(refresh_mhz);
        let refresh_mhz = if refresh_mhz > 0 { refresh_mhz } else { 60_000 };
        let start = Ask::Start { width: part.2, height: part.3, formats, sound, rate: per_second };
        if let Err(e) = proto::write(&mut to, &start.encode()) {
            let _ = std::fs::remove_file(&path);
            return Err(format!("the recording helper: {e}"));
        }

        let (view, view_size) = match crate::drm::record_view_start(self, &source, pointer, whole) {
            Ok(v) => v,
            Err(e) => {
                let _ = proto::write(&mut to, &Ask::Quit.encode());
                let _ = std::fs::remove_file(&path);
                return Err(e);
            }
        };
        let now = Arc::new(Mutex::new(vec![0; proto::slot_len(part.2, part.3)]));
        let jobs = match spawn_worker(to, shm, part, now.clone()) {
            Ok(j) => j,
            Err(e) => {
                crate::drm::remote_stop(self, view);
                let _ = std::fs::remove_file(&path);
                return Err(e);
            }
        };
        tracing::info!(
            "recording {serial}: {source}, {}x{} at {},{} of {}x{}, helper {pid}, into {}",
            part.2,
            part.3,
            part.0,
            part.1,
            view_size.0,
            view_size.1,
            path.display()
        );
        self.recording.now = Some(Rec {
            serial,
            view,
            source: source.clone(),
            view_size,
            part,
            pid,
            jobs,
            free: [true; proto::SLOTS as usize],
            now,
            changed: false,
            last_at: None,
            last_ns: 0,
            rate: Rate::default(),
            per_second,
            every: std::time::Duration::from_nanos(1_000_000_000 / u64::from(per_second)),
            frame: std::time::Duration::from_nanos(1_000_000_000_000 / refresh_mhz.max(1000) as u64),
            due: None,
            ring: false,
            importing: false,
            ring_socket: Some(ring_socket),
            way: "shared memory".into(),
            ready: None,
            started: Instant::now(),
            file: path,
            stopping: false,
            why: None,
            missing: Vec::new(),
        });
        self.record_tile();
        Ok(format!("recording {serial}: {source} {}x{}", part.2, part.3))
    }

    /// The channel the helper's reading threads send on, made once.
    fn recording_sender(&mut self) -> channel::Sender<Heard> {
        if let Some(s) = &self.recording.sender {
            return s.clone();
        }
        let (tx, rx) = channel::channel::<Heard>();
        let _ = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(h) = event {
                state.recording_heard(h);
            }
        });
        self.recording.sender = Some(tx.clone());
        tx
    }

    /// Stops the recording, keeping what was taken; `why` when it stopped by
    /// itself. False if none runs.
    pub fn record_stop(&mut self, why: Option<&str>) -> bool {
        let Some(rec) = self.recording.now.as_mut() else { return false };
        if rec.stopping {
            return true;
        }
        rec.stopping = true;
        rec.why = why.map(str::to_string);
        // The pictures read back since the last pass go in before the end
        // (at 15 a second that is up to a fifteenth of a second of it).
        // (Stopping is set, so a pass that fails cannot come back here.)
        if rec.ready.is_some() {
            self.record_pass(0);
        }
        // Through the ring nothing was read back: the last picture, for the
        // thumbnail, read once now.
        if let Some(rec) = self.recording.now.as_ref()
            && rec.ring
        {
            let (view, part, now) = (rec.view, rec.part, rec.now.clone());
            if let Some((size, xrgb)) = crate::drm::record_picture(self, view) {
                let mut now = now.lock().unwrap_or_else(|e| e.into_inner());
                copy_into(&mut now, part, 0, 0, size.0, size.1, &xrgb);
            }
        }
        let Some(rec) = self.recording.now.as_mut() else { return true };
        let view = rec.view;
        let ask =
            if rec.ready.is_some() { Ask::Stop { ns: rec.started.elapsed().as_nanos() as u64 } } else { Ask::Quit };
        let _ = rec.jobs.send(Job::Say(ask));
        tracing::info!("recording {}: stopping{}", rec.serial, why.map(|w| format!(" ({w})")).unwrap_or_default());
        crate::drm::remote_stop(self, view);
        self.record_tile();
        true
    }

    /// On Remote's clock (every 16 ms): what stops a recording by itself
    /// (the lock, its screen gone or resized), and before the helper is
    /// ready, nothing kept. The pictures themselves are taken on the
    /// screen's own frames ([`Server::recording_drawn`]).
    pub fn recording_service(&mut self) {
        let Some(rec) = self.recording.now.as_ref() else { return };
        if rec.stopping || rec.ready.is_none() {
            // Nothing is taken before the helper is ready: the first picture
            // after is read whole.
            if rec.ready.is_none() && !rec.stopping {
                let view = rec.view;
                crate::drm::record_take(self, view, false);
            }
            return;
        }
        if self.session_locked() || crate::greeter() {
            self.record_stop(Some("the screen locked"));
            return;
        }
        let view = rec.view;
        let resized = crate::drm::screen_resized(self, view);
        match crate::drm::view_size(self, view) {
            None => self.record_stop(Some("its screen went away")),
            Some(s) if resized || (s != (0, 0) && s != rec.view_size) => {
                self.record_stop(Some("its screen changed size"))
            }
            _ => false,
        };
    }

    /// Screen `connector` drew a frame, and with it the recording's view
    /// (a screen with nothing new draws the view alone every 16 ms): when a
    /// picture is due, it is taken.
    pub fn recording_drawn(&mut self, connector: &str) {
        let Some(rec) = self.recording.now.as_ref() else { return };
        if rec.stopping || rec.ready.is_none() || rec.importing || rec.source != connector {
            return;
        }
        // Its screen has other pixels: recording_service ends it,
        // and none of them go into a file of the size it had.
        if crate::drm::screen_resized(self, rec.view) || crate::drm::view_size(self, rec.view) != Some(rec.view_size) {
            return;
        }
        let Some(rec) = self.recording.now.as_mut() else { return };
        let now = Instant::now();
        let due = *rec.due.get_or_insert(now);
        let Some((next, missed)) = pace(due, now, rec.every, rec.frame) else { return };
        rec.due = Some(next);
        self.record_pass(missed);
    }

    /// The pictures read back at the last pass handed to the helper (when
    /// it has a slot free), and what changed since read back while the next
    /// frames draw. `missed`: pictures due since the last pass with no
    /// frame drawn for them.
    fn record_pass(&mut self, missed: u32) {
        let Some(rec) = self.recording.now.as_ref() else { return };
        let view = rec.view;
        if rec.ring {
            self.record_pass_ring(missed);
            return;
        }
        let began = Instant::now();
        let reads = crate::drm::record_take(self, view, true);
        let Some(rec) = self.recording.now.as_mut() else { return };
        let mut lost = 0;
        if let Some(at) = reads.iter().map(|r| r.at).max() {
            // A picture still waiting for a slot is written over.
            lost += u32::from(rec.changed);
            // Due while the screen changed but drew nothing.
            lost += missed;
            rec.changed = true;
            rec.last_at = Some(at);
        }
        let slot = if rec.changed { rec.free.iter().position(|f| *f) } else { None };
        let send = slot.map(|slot| {
            // The picture's time in the file: when it was drawn, after the
            // last one's.
            let at = rec.last_at.unwrap_or_else(Instant::now);
            let ns = (at.saturating_duration_since(rec.started).as_nanos() as u64).max(rec.last_ns + 1);
            rec.last_ns = ns;
            rec.free[slot] = false;
            rec.changed = false;
            (slot as u8, ns)
        });
        let sent = send.is_some();
        if (!reads.is_empty() || send.is_some()) && rec.jobs.send(Job::Pictures { reads, send }).is_err() {
            self.record_stop(Some("the helper stopped listening"));
            return;
        }
        // What changed since, read back while the next frames draw.
        crate::drm::record_issue(self, view);
        if let Some(rec) = self.recording.now.as_mut() {
            rec.rate.add(u32::from(sent), began.elapsed(), lost);
        }
    }

    /// [`Server::record_pass`] through the ring: the part copied on the GPU
    /// into a free buffer when the view drew anything since; nothing read
    /// back, nothing copied by the processor.
    fn record_pass_ring(&mut self, missed: u32) {
        let Some(rec) = self.recording.now.as_ref() else { return };
        let (view, part) = (rec.view, rec.part);
        let began = Instant::now();
        let dirty = crate::drm::record_dirty(self, view);
        let Some(rec) = self.recording.now.as_mut() else { return };
        let mut lost = 0;
        if dirty {
            lost += u32::from(rec.changed) + missed;
            rec.changed = true;
            rec.last_at = Some(began);
        }
        let slot = if rec.changed { rec.free.iter().position(|f| *f) } else { None };
        let mut sent = false;
        if let Some(slot) = slot {
            let at = rec.last_at.unwrap_or(began);
            let ns = (at.saturating_duration_since(rec.started).as_nanos() as u64).max(rec.last_ns + 1);
            match crate::drm::record_blit(self, view, slot, part) {
                Ok(sync) => {
                    let Some(rec) = self.recording.now.as_mut() else { return };
                    rec.last_ns = ns;
                    rec.free[slot] = false;
                    rec.changed = false;
                    if rec.jobs.send(Job::Ring { sync, slot: slot as u8, ns }).is_err() {
                        self.record_stop(Some("the helper stopped listening"));
                        return;
                    }
                    sent = true;
                }
                Err(e) => {
                    tracing::warn!("recording: a picture could not be copied: {e}");
                    self.record_stop(Some("a picture could not be copied"));
                    return;
                }
            }
        }
        if let Some(rec) = self.recording.now.as_mut() {
            rec.rate.add(u32::from(sent), began.elapsed(), lost);
        }
    }

    /// What the helper said, or that it went.
    fn recording_heard(&mut self, h: Heard) {
        let serial = match &h {
            Heard::Told(s, _) | Heard::Gone(s) => *s,
        };
        let Some(rec) = self.recording.now.as_mut() else { return };
        if rec.serial != serial {
            return;
        }
        match h {
            Heard::Told(_, Told::Ready { encoder, codec, hardware, extension, gpu }) => {
                tracing::info!(
                    "recording {serial}: {codec} by {encoder}{}, .{extension}",
                    if hardware { " on the graphics chip" } else { " in software" }
                );
                // Times count from here: the first picture is at the start.
                rec.started = Instant::now();
                rec.ready = Some((encoder, codec, hardware, extension));
                match gpu {
                    Some(gpu) => self.record_offer_ring(&gpu),
                    None => self.record_shared("the encoder takes no buffers from the graphics chip"),
                }
                let Some(rec) = self.recording.now.as_mut() else { return };
                if !rec.missing.is_empty() {
                    let what = rec.missing.join(" and no ");
                    self.record_notice("Recording without sound", format!("This system has no {what}."));
                }
                self.record_tile();
            }
            Heard::Told(_, Told::Taken { slot }) => {
                if let Some(f) = rec.free.get_mut(slot as usize) {
                    *f = true;
                }
            }
            Heard::Told(_, Told::Done { ns, bytes }) => {
                let ext = rec.ready.as_ref().map_or("mp4".to_string(), |r| r.3.clone());
                let dir = rec.file.parent().map(Path::to_path_buf).unwrap_or_default();
                let stem = rec.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let to = free_name(&dir, &stem, &ext);
                let why = rec.why.clone();
                // Its last picture, made small for the thumbnail that floats
                // as a screenshot's does (step 5): a click opens it in the
                // Media Player.
                let last = {
                    let now = rec.now.lock().unwrap_or_else(|e| e.into_inner());
                    (rec.part.2 as usize, rec.part.3 as usize, xrgb_to_rgba(&now))
                };
                let renamed = std::fs::rename(&rec.file, &to);
                let saved = renamed.is_ok();
                let line = match renamed {
                    Ok(()) => format!(
                        "saved {} ({:.1} s, {} bytes){}",
                        to.display(),
                        ns as f64 / 1e9,
                        bytes,
                        why.map(|w| format!(", stopped: {w}")).unwrap_or_default()
                    ),
                    Err(e) => format!("not saved: {e} ({})", rec.file.display()),
                };
                tracing::info!("recording {serial}: {line}");
                // Stopped by itself: said, so it is not taken for still running.
                if let Some(why) = rec.why.clone() {
                    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.record_notice("Recording stopped", format!("Stopped because {why}. Saved as {name}."));
                }
                self.recording.last = line;
                self.record_end();
                if saved {
                    self.record_thumbnail(to, last);
                }
            }
            // Before Ready: it records without that part (the sound); with
            // no Ready after, the helper goes and the recording fails (Gone).
            Heard::Told(_, Told::Missing(what)) => {
                tracing::warn!("recording {serial}: going on without {what}");
                rec.missing.push(what);
                if rec.ready.is_some() {
                    let what = rec.missing.join(" and no ");
                    self.record_notice("Recording without sound", format!("This system has no {what}."));
                    self.record_tile();
                }
            }
            // The helper's answer to the ring: from now on the pictures go
            // as its buffers, or through shared memory as before.
            Heard::Told(_, Told::Imported(answer)) => {
                rec.importing = false;
                match answer {
                    Ok(()) => {
                        tracing::info!("recording {serial}: the pictures go in graphics memory");
                        rec.ring = true;
                        rec.way = "graphics memory".into();
                        rec.free = [true; proto::SLOTS as usize];
                    }
                    Err(why) => self.record_shared(&format!("the encoder could not take the buffers: {why}")),
                }
            }
            Heard::Told(_, Told::Failed(why)) => {
                let line = format!("failed: {why}");
                tracing::warn!("recording {serial}: {line}");
                self.record_fail(line);
            }
            Heard::Gone(_) => {
                // Gone without saying the file is whole: it is not kept.
                let line = if rec.stopping && rec.ready.is_none() {
                    "given up before it began".to_string()
                } else if rec.ready.is_none() && !rec.missing.is_empty() {
                    format!("failed: this system has no {}", rec.missing.join(" and no "))
                } else {
                    "failed: the recording helper ended".to_string()
                };
                tracing::warn!("recording {serial}: {line}");
                self.record_fail(line);
            }
        }
    }

    /// A saved recording's thumbnail: made small on a thread (as a
    /// screenshot's), then floated by capture.rs's own.
    fn record_thumbnail(&mut self, path: PathBuf, (w, h, rgba): (usize, usize, Vec<u8>)) {
        if w == 0 || h == 0 {
            return;
        }
        let s = self.shot_screen().map_or(1.0, |(_, s)| s);
        let (tx, rx) = channel::channel::<(usize, usize, Vec<u8>)>();
        let _ = self.loop_handle.insert_marked(rx, move |ev, _, st| {
            if let channel::Event::Msg((tw, th, px)) = ev {
                st.shot_show(Some(path.clone()), tw, th, px, s);
            }
        });
        std::thread::spawn(move || {
            let _ = tx.send(crate::capture::thumb_pixels(w, h, &rgba, s));
        });
    }

    /// Whether a recording of the screen `source` goes at its own pixels
    /// (its encoder takes them on the graphics chip: HEVC at 5K), asked of
    /// the helper the first time and remembered; false until it has said.
    pub fn record_whole(&mut self, source: &str, formats: Formats) -> bool {
        let Some(output) = self.space.outputs().find(|o| o.name() == source).cloned() else { return false };
        let Some(geo) = self.space.output_geometry(&output) else { return false };
        let scale = output.current_scale().fractional_scale();
        let px = ((geo.size.w as f64 * scale).round() as u32, (geo.size.h as f64 * scale).round() as u32);
        // A screen within H.264's size is whole anyway.
        if crate::drm::record_px(geo.size, scale).0 == px {
            return true;
        }
        let key = (px.0, px.1, formats == Formats::Compatible);
        if let Some(known) = self.recording.fits.get(&key) {
            return known.unwrap_or(false);
        }
        let Some(program) = helper_path() else { return false };
        self.recording.fits.insert(key, None);
        let (tx, rx) = channel::channel::<bool>();
        let _ = self.loop_handle.insert_marked(rx, move |ev, _, st| {
            if let channel::Event::Msg(whole) = ev {
                tracing::info!("recording: {}x{} {} whole", key.0, key.1, if whole { "is" } else { "is not" });
                st.recording.fits.insert(key, Some(whole));
            }
        });
        let words = if key.2 { "compatible" } else { "best" };
        std::thread::spawn(move || {
            let _ = tx.send(ask_fit(&program, key.0, key.1, words));
        });
        false
    }

    /// The recording failed: its file removed, its helper told to go.
    /// The helper's encoder takes buffers from the graphics chip: a ring of
    /// them made in the first layout of its offer this chip can make (linear
    /// only for an encoder on another chip) and sent on descriptor 5; its
    /// answer ([`Told::Imported`]) settles the way. None of the offer can be
    /// made: descriptor 5 closed without buffers, and shared memory, said.
    fn record_offer_ring(&mut self, gpu: &proto::Gpu) {
        let Some(rec) = self.recording.now.as_ref() else { return };
        let (view, part) = (rec.view, rec.part);
        let ours = std::env::var_os(vergence_protocol::RENDER_NODE_ENV).map(PathBuf::from);
        let same = same_node(ours.as_deref(), Path::new(&gpu.node));
        let ring =
            match crate::drm::record_ring(self, view, proto::SLOTS as usize, (part.2, part.3), same, &gpu.formats) {
                Ok(r) => r,
                Err(e) => return self.record_shared(&format!("no buffers for it could be made: {e}")),
            };
        let buffers = ring_message(&ring);
        let fds: Vec<std::os::fd::RawFd> = ring
            .iter()
            .flat_map(|d| d.handles().map(|h| std::os::fd::AsRawFd::as_raw_fd(&h)).collect::<Vec<_>>())
            .collect();
        let Some(rec) = self.recording.now.as_mut() else { return };
        let sent = match rec.ring_socket.as_ref() {
            Some(s) => vergence_protocol::sock::send_all(s, &buffers.encode(), &fds).map_err(|e| e.to_string()),
            None => Err("the helper has no socket for it".into()),
        };
        match sent {
            Ok(()) => {
                tracing::info!(
                    "recording {}: {} buffers of {}x{} offered to the encoder on {} ({})",
                    rec.serial,
                    ring.len(),
                    part.2,
                    part.3,
                    gpu.node,
                    if same { "the same graphics chip" } else { "another graphics chip: linear" }
                );
                rec.importing = true;
            }
            Err(e) => self.record_shared(&format!("the buffers could not be sent: {e}")),
        }
    }

    /// The pictures go through shared memory, as before the ring: said once
    /// in the log and by `vctl record`, and the ring's buffers let go.
    fn record_shared(&mut self, why: &str) {
        let Some(rec) = self.recording.now.as_mut() else { return };
        tracing::info!("recording {}: the pictures go through shared memory ({why})", rec.serial);
        rec.ring = false;
        rec.importing = false;
        rec.ring_socket = None;
        rec.way = format!("shared memory ({why})");
        let view = rec.view;
        crate::drm::record_ring_clear(self, view);
    }

    fn record_fail(&mut self, line: String) {
        if let Some(rec) = self.recording.now.as_mut() {
            let _ = rec.jobs.send(Job::Say(Ask::Quit));
            let _ = std::fs::remove_file(&rec.file);
            // Given up on purpose (Stop before it began) is no failure.
            if !(rec.stopping && rec.ready.is_none() && rec.why.is_none()) {
                let why = line.strip_prefix("failed: ").unwrap_or(&line);
                self.record_notice("Recording failed", format!("The screen could not be recorded: {why}."));
            }
        }
        self.recording.last = line;
        self.record_end();
    }

    /// The recording is over: its view, its tile and its helper let go.
    fn record_end(&mut self) {
        if let Some(rec) = self.recording.now.take()
            && !rec.stopping
        {
            crate::drm::remote_stop(self, rec.view);
        }
        self.record_tile();
    }

    /// Once a second (the dock's tick): the tile's time, and stopping by
    /// itself for the session's end or the disk's room.
    pub fn recording_tick(&mut self) {
        let Some(rec) = self.recording.now.as_ref() else { return };
        if rec.stopping {
            return;
        }
        if self.resume.exiting {
            self.record_stop(Some("the session ended"));
            return;
        }
        if self.session_locked() || crate::greeter() {
            self.record_stop(Some("the screen locked"));
            return;
        }
        if let Some(dir) = rec.file.parent()
            && room_at(dir).is_some_and(|r| r < ROOM)
        {
            self.record_stop(Some("the disk is nearly full"));
            return;
        }
        self.record_tile();
    }

    /// A notification of the desktop's own about the recording.
    pub fn record_notice(&mut self, summary: &str, body: String) {
        let req = crate::notify::Request {
            app: String::new(),
            replaces: 0,
            summary: summary.into(),
            body,
            urgency: 1,
            timeout_ms: -1,
            actions: Vec::new(),
        };
        self.notify(crate::notify::Origin::Server, req);
    }

    /// Whether a recording runs (Super+Shift+5 then offers Stop).
    pub fn recording_now(&self) -> bool {
        self.recording.now.as_ref().is_some_and(|r| !r.stopping)
    }

    /// `vctl record status`: what runs, or how the last one ended.
    pub fn record_status(&self) -> String {
        let now = match &self.recording.now {
            Some(r) => {
                format!(
                    "recording {}: {} {}x{} at {} a second{}, {:.1} s{}",
                    r.serial,
                    r.source,
                    r.part.2,
                    r.part.3,
                    r.per_second,
                    r.ready
                        .as_ref()
                        .map(|(e, c, _, x)| format!(
                            " {c} by {e} (.{x}), the pictures through {}",
                            if r.importing { "graphics memory (offered)" } else { r.way.as_str() }
                        ))
                        .unwrap_or(" (starting)".into()),
                    r.started.elapsed().as_secs_f64(),
                    if r.stopping { ", stopping" } else { "" }
                ) + &r
                    .rate
                    .shown
                    .map(|(fps, ms, lost)| {
                        format!(
                            ", {fps} pictures a second ({ms:.1} ms each on the server's thread), {lost} lost a second"
                        )
                    })
                    .unwrap_or_default()
                    + &if r.missing.is_empty() { String::new() } else { format!(", without: {}", r.missing.join(", ")) }
            }
            None if self.recording.last.is_empty() => "not recording".into(),
            None => format!("not recording; last: {}", self.recording.last),
        };
        // The thumbnail floating now, if a file's (a recording's or a
        // screenshot's): the suite sees the card come.
        match self.capture_shot.as_ref().and_then(|s| s.path.as_ref()) {
            Some(p) => format!("{now}\nthumbnail: {}", p.display()),
            None => now,
        }
    }

    /// The dock's tile while recording: a red dot, the time so far, Stop.
    fn record_tile(&mut self) {
        use vergence_protocol::tile::{Card, Control, ControlKind, Tile, TileState};
        let Some(rec) = self.recording.now.as_ref() else {
            self.tile_remove(crate::tiles::Owner::Desktop, "recording");
            return;
        };
        let secs = if rec.ready.is_some() { rec.started.elapsed().as_secs() } else { 0 };
        let time = if secs >= 3600 {
            format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
        } else {
            format!("{}:{:02}", secs / 60, secs % 60)
        };
        let how = match &rec.ready {
            Some((_, codec, true, _)) => format!("{codec}, on the graphics chip"),
            Some((_, codec, false, _)) => format!("{codec}, in software"),
            None => "starting".into(),
        };
        let title = if rec.stopping { "Saving the recording" } else { "Recording the screen" };
        // Behind: said, and the recording goes on (never a slower desktop).
        let asked = rec.per_second;
        let rate = match rec.rate.shown.and_then(|(_, _, lost)| kept_of(asked, lost)) {
            Some(kept) => format!("{asked} asked, about {kept} kept"),
            None => format!("{asked} a second"),
        };
        let tile = Tile {
            id: "recording".into(),
            // The time alone: with a dot before it, it did not fit a tile's
            // place ("0:…"); the tile's red and its label say it records.
            value: time.clone(),
            label: if rec.stopping { "saving".into() } else { "recording".into() },
            state: TileState::Problem,
            group: "System".into(),
            icon: String::new(),
            badge: None,
            card: Card {
                title: title.into(),
                big: time,
                rows: vec![
                    ("Screen".into(), rec.source.clone()),
                    ("Size".into(), format!("{} x {}", rec.part.2, rec.part.3)),
                    ("Format".into(), how),
                    ("Frame rate".into(), rate),
                ]
                .into_iter()
                .chain(
                    (!rec.missing.is_empty()).then(|| ("Without".into(), format!("no {}", rec.missing.join(", no ")))),
                )
                .collect(),
                chart: Vec::new(),
                controls: if rec.stopping {
                    Vec::new()
                } else {
                    vec![Control { id: "stop".into(), label: "Stop".into(), kind: ControlKind::Button }]
                },
                note: "Saved to Videos \u{203A} Screen Recordings.".into(),
                picture: None,
            },
            page: String::new(),
        };
        self.tile_set(crate::tiles::Owner::Desktop, tile);
    }

    /// The helper's process id while recording (tests stop only what they started).
    pub fn record_helper_pid(&self) -> Option<u32> {
        self.recording.now.as_ref().map(|r| r.pid)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_read_back_piece_lands_in_the_part_as_it_is() {
        // A part 4 x 2 at (2, 1) of the view; a piece 3 x 3 at (1, 0).
        let part = (2, 1, 4, 2);
        let mut now = vec![0u8; 4 * 2 * 4];
        let px: Vec<u8> = (0..3 * 3).flat_map(|i| [i as u8, 10, 20, 30]).collect();
        let got = copy_into(&mut now, part, 1, 0, 3, 3, &px);
        // Rows 1-2 and columns 2-3 of the view fall inside: the piece's
        // (1..3, 1..3), at the part's (0, 0).
        assert_eq!(got, Some((0, 0, 2, 2)));
        assert_eq!(&now[0..8], &[4, 10, 20, 30, 5, 10, 20, 30]);
        assert_eq!(&now[16..24], &[7, 10, 20, 30, 8, 10, 20, 30]);
        // Outside the part: nothing.
        assert_eq!(copy_into(&mut now, part, 10, 10, 2, 2, &[0; 16]), None);
    }
    use super::*;

    #[test]
    fn a_part_is_the_screen_or_the_area_in_its_pixels_with_even_sides() {
        let screen = What::Screen("MEM-1".into());
        assert_eq!(part_of(&screen, (2560, 1600), (0, 0, 1280, 800), 2.0), Ok((0, 0, 2560, 1600)));
        assert_eq!(part_of(&screen, (1366, 769), (0, 0, 1366, 769), 1.0), Ok((0, 0, 1366, 768)), "odd: one less");
        // An area on a screen at 2x placed at 1280,0: its own pixels, clipped.
        let area = What::Area { x: 1380, y: 100, w: 401, h: 300 };
        assert_eq!(part_of(&area, (2560, 1600), (1280, 0, 1280, 800), 2.0), Ok((200, 200, 802, 600)));
        let past = What::Area { x: 2400, y: 700, w: 400, h: 400 };
        assert_eq!(part_of(&past, (2560, 1600), (1280, 0, 1280, 800), 2.0), Ok((2240, 1400, 320, 200)));
        let off = What::Area { x: 0, y: 0, w: 100, h: 100 };
        assert!(part_of(&off, (2560, 1600), (1280, 0, 1280, 800), 2.0).is_err());
        let tiny = What::Area { x: 1280, y: 0, w: 5, h: 5 };
        assert!(part_of(&tiny, (2560, 1600), (1280, 0, 1280, 800), 2.0).is_err());
    }

    #[test]
    fn pulled_pixels_land_in_the_part_as_xrgb_and_owed_copies_follow() {
        // A part of 4x2 at 10,10 of the view.
        let part = (10, 10, 4, 2);
        let mut now = vec![0u8; 4 * 2 * 4];
        // A 3x3 pull at 9,9: only its 2x2 corner falls in the part.
        let rgba: Vec<u8> = (0..9).flat_map(|i| [i as u8, 100, 200, 255]).collect();
        let got = take_into(&mut now, part, 9, 9, 3, 3, &rgba);
        assert_eq!(got, Some((0, 0, 2, 2)));
        // The pull's pixel at (1,1) (index 4) is the part's (0,0): blue, green, red, 255.
        assert_eq!(&now[0..4], &[200, 100, 4, 255]);
        assert_eq!(&now[4..8], &[200, 100, 5, 255]);
        assert_eq!(&now[16..20], &[200, 100, 7, 255]);
        assert_eq!(&now[8..12], &[0, 0, 0, 0], "outside the pull: as it was");
        assert_eq!(take_into(&mut now, part, 0, 0, 5, 5, &[0; 100]), None, "nothing in the part");
        let mut slot = vec![9u8; now.len()];
        copy_owed(&mut slot, &now, 4, &[got.unwrap()]);
        assert_eq!(&slot[0..8], &now[0..8]);
        assert_eq!(&slot[8..16], &[9; 8], "not owed: left");
    }

    #[test]
    fn names_count_up_and_the_folder_is_the_day() {
        let l = vergence_shell::tiles::Local { year: 2026, month: 11, mday: 13, wday: 0, hour: 9, min: 5, sec: 7 };
        assert_eq!(stem(&l), "Screen Recording 2026-12-13 at 09.05.07");
        assert!(folder_in(&Config::default().folder, &l).ends_with("Videos/Screen Recordings/2026-12-13"));
        let dir = std::env::temp_dir().join(format!("vergence-record-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_name(&dir, "a", "mp4"), dir.join("a.mp4"));
        std::fs::write(dir.join("a.mp4"), b"").unwrap();
        assert_eq!(free_name(&dir, "a", "mp4"), dir.join("a (2).mp4"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_settings_choose_the_formats_and_the_folder() {
        assert_eq!(config_from(""), Config::default());
        assert_eq!(config_from("[recording]\nformats = \"compatible\"\n").formats, Formats::Compatible);
        assert_eq!(config_from("[recording]\nformats = \"loud\"\n").formats, Formats::Best);
        assert_eq!(config_from("[recording]\nfolder = \"~/Desktop\"\n").folder, "~/Desktop");
        assert_eq!(
            config_from("[recording]\nfolder = \"Desktop\"\n").folder,
            "~/Videos/Screen Recordings",
            "not ~/ or /: the default"
        );
        let l = vergence_shell::tiles::Local { year: 2026, month: 11, mday: 13, wday: 0, hour: 0, min: 0, sec: 0 };
        assert_eq!(folder_in("/srv/rec", &l), PathBuf::from("/srv/rec/2026-12-13"));
        assert!(folder_in("~/Desktop", &l).ends_with("Desktop/2026-12-13"));
    }

    #[test]
    fn the_rate_is_the_settings_never_more_than_the_screen_draws() {
        assert_eq!(config_from("").rate, RateSetting::Fixed(30));
        assert_eq!(config_from("[recording]\nrate = 60\n").rate, RateSetting::Fixed(60));
        assert_eq!(config_from("[recording]\nrate = \"screen\"\n").rate, RateSetting::Screen);
        assert_eq!(config_from("[recording]\nrate = 0\n").rate, RateSetting::Fixed(30), "refused");
        assert_eq!(config_from("[recording]\nrate = \"fast\"\n").rate, RateSetting::Fixed(30), "refused");
        assert_eq!(RateSetting::Fixed(30).on(120_000), 30);
        assert_eq!(RateSetting::Fixed(60).on(30_000), 30, "at most the screen's");
        assert_eq!(RateSetting::Screen.on(119_880), 120);
        assert_eq!(RateSetting::Screen.on(360_000), RATE_MAX);
        assert_eq!(RateSetting::Screen.on(0), 60, "unknown: 60 Hz");
    }

    #[test]
    fn thirty_on_a_hundred_and_twenty_takes_every_fourth_frame() {
        use std::time::Duration;
        let every = Duration::from_nanos(1_000_000_000 / 30);
        let frame = Duration::from_nanos(1_000_000_000 / 120);
        let t0 = Instant::now();
        let mut due = t0;
        let mut taken = Vec::new();
        // Frames a little uneven, as a screen's are.
        for n in 0..120u32 {
            let jitter = Duration::from_micros(u64::from(n % 3) * 300);
            let now = t0 + frame * n + jitter;
            if let Some((next, missed)) = pace(due, now, every, frame) {
                assert_eq!(missed, 0);
                due = next;
                taken.push(n);
            }
        }
        assert_eq!(taken.len(), 30);
        assert!(taken.windows(2).all(|w| w[1] - w[0] == 4), "{taken:?}");
    }

    #[test]
    fn a_frame_long_after_its_picture_was_due_counts_the_ones_missed() {
        use std::time::Duration;
        let every = Duration::from_millis(100);
        let frame = Duration::from_millis(10);
        let t0 = Instant::now();
        assert_eq!(pace(t0, t0 - Duration::from_millis(20), every, frame), None, "too early");
        assert_eq!(pace(t0, t0 - Duration::from_millis(4), every, frame), Some((t0 + every, 0)), "half a frame early");
        let (next, missed) = pace(t0, t0 + Duration::from_millis(350), every, frame).unwrap();
        assert_eq!(missed, 3);
        assert_eq!(next, t0 + Duration::from_millis(400), "on the rate's grid");
    }

    #[test]
    fn the_encoders_device_is_ours_only_by_the_same_node() {
        let dir = std::env::temp_dir().join(format!("vergence-record-node-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, link) = (dir.join("renderD128"), dir.join("renderD129"), dir.join("by-path"));
        std::fs::write(&a, b"").unwrap();
        std::fs::write(&b, b"").unwrap();
        std::os::unix::fs::symlink(&a, &link).unwrap();
        assert!(same_node(Some(&a), &a));
        assert!(same_node(Some(&link), &a), "a link to it is the same device");
        assert!(!same_node(Some(&a), &b), "another chip: buffers linear");
        assert!(!same_node(None, &a), "the server's own unknown: linear");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn behind_is_said_only_when_clearly_behind() {
        assert_eq!(kept_of(30, 0), None);
        assert_eq!(kept_of(30, 2), None, "now and then");
        assert_eq!(kept_of(30, 8), Some(22));
        assert_eq!(kept_of(60, 70), Some(0));
    }

    #[test]
    fn the_last_picture_is_turned_round_for_the_thumbnail() {
        assert_eq!(xrgb_to_rgba(&[1, 2, 3, 0, 10, 20, 30, 99]), [3, 2, 1, 255, 30, 20, 10, 255]);
        assert!(xrgb_to_rgba(&[]).is_empty());
    }

    #[test]
    fn room_is_read() {
        assert!(room_at(&std::env::temp_dir()).is_some_and(|r| r > 0));
    }
}
