//! `vergence-play` (libexec): a video, or a sound file in a format Hymie
//! lacks, decoded apart by the system's GStreamer and shown in a region of
//! the asking program's window.
//!
//! The program opens the file and starts this helper with it as descriptor
//! 3; it asks on our standard input and is told on our standard output
//! (vergence_play::proto). The pictures never go to the program: given the
//! server's token for a region of its window (`Ask::Join`), the helper joins
//! the region on a connection of its own and attaches each picture there,
//! scaled by GStreamer to the region's pixels and set in black where the
//! shapes differ. Sound goes to the system's output, as GStreamer finds it;
//! with `VERGENCE_SOUND_OFF` set it goes nowhere, at the real rate (test
//! sessions make no sound), or with `card` to the session's sound server. Subtitles are drawn into the pictures by
//! GStreamer: the file's own, or a subtitle file the program found beside
//! it and handed over as descriptor 4 (`--subtitles`).
//!
//! The helper is confined before it reads a byte of the file (confine.rs):
//! it cannot open the person's files, reach the network or start a program.
//! `--probe FILE` says what a confined helper can still do, for its test.
//!
//! GStreamer is loaded when the helper starts (gst.rs); Vergence ships no
//! codecs, so what the system's plugins decode is what plays, and what they
//! lack is named to the program (`Told::Missing`).
//!
//! Start reading: `main`, then `Player::run`.

mod confine;
mod gst;

use std::ffi::{c_char, c_int};
use std::io::{Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gst::{Gst, P, c};
use vergence_play::proto::{Ask, Frames, Told};
use vergence_protocol::{
    Client,
    bus::{ClientMsg, ServerMsg},
    shm::ShmFile,
    window::{Buffer, Fd, SHM_XRGB8888, WinEvent, WinRequest},
};

/// The id the helper gives the region on its connection: its only window.
const WINDOW: u32 = 1;
/// How often the program is told where the playing is.
const TICK: Duration = Duration::from_millis(100);
/// A paused picture is decoded again for a new size once the region has
/// kept that size this long (a window being dragged larger asks many).
const SETTLE: Duration = Duration::from_millis(120);
/// The largest region filled, each way: beyond any screen.
const MAX_SIDE: u32 = 16384;

struct Sample(P);
// SAFETY: a GstSample is reference-counted and made to cross threads; this
// one is ours alone until it is unreferenced.
unsafe impl Send for Sample {}

/// What GStreamer's streaming thread shares with the helper's own.
struct Shared {
    gst: &'static Gst,
    /// The picture to show next: only the newest is kept.
    latest: Mutex<Option<Sample>>,
    /// Written when a picture comes, so the helper's poll wakes.
    wake: UnixStream,
}

/// An element was added somewhere inside playbin (GstBin's
/// deep-element-added). The one that draws subtitles is told to draw them
/// on a shaded ground: white words with a hairline round them cannot be
/// read over a white picture.
unsafe extern "C" fn on_element(_bin: P, _inside: P, element: P, data: P) {
    // SAFETY: `data` is the leaked Gst; the element is alive for the call;
    // its type's name is GLib's own static string.
    unsafe {
        let gst = &*(data as *const Gst);
        let name = (gst.core.g_type_name_from_instance)(element);
        if !name.is_null() && std::ffi::CStr::from_ptr(name).to_bytes() == b"GstTextOverlay" {
            let end = std::ptr::null::<c_char>();
            (gst.core.g_object_set)(element, c("shaded-background").as_ptr(), 1 as c_int, end);
            (gst.core.g_object_set)(element, c("shading-value").as_ptr(), 110 as c_int, end);
        }
    }
}

unsafe extern "C" fn on_preroll(sink: P, data: P) -> c_int {
    // SAFETY: `data` is the Shared given to the sink, which lives as long as the process.
    unsafe { took(sink, data, true) }
}

unsafe extern "C" fn on_sample(sink: P, data: P) -> c_int {
    // SAFETY: as on_preroll.
    unsafe { took(sink, data, false) }
}

/// A picture is ready at the sink (in time to be shown, or the one a paused
/// pipeline rests on): taken, to be shown by the helper's own thread.
unsafe fn took(sink: P, data: P, preroll: bool) -> c_int {
    // SAFETY: `data` is the leaked Shared; the sink is the one calling.
    let shared = unsafe { &*(data as *const Shared) };
    let app = &shared.gst.app;
    let sample =
        unsafe { if preroll { (app.gst_app_sink_pull_preroll)(sink) } else { (app.gst_app_sink_pull_sample)(sink) } };
    if !sample.is_null() {
        let old = shared.latest.lock().unwrap_or_else(|e| e.into_inner()).replace(Sample(sample));
        if let Some(old) = old {
            // SAFETY: the sample was ours, never shown.
            unsafe { (shared.gst.core.gst_mini_object_unref)(old.0) };
        }
        let _ = (&shared.wake).write(&[1]);
    }
    gst::FLOW_OK
}

/// The region joined: the connection, its size in pixels, and the picture
/// last attached (shared memory of the region's size, and where the video
/// sat in it).
struct Join {
    client: Client,
    px: (u32, u32),
    shm: Option<(ShmFile, u32, u32)>,
    drawn: (u32, u32),
}

struct Player {
    gst: &'static Gst,
    shared: &'static Shared,
    playbin: P,
    bus: P,
    /// The capsfilter before the sink: what size the pictures are scaled to.
    size: P,
    playing: bool,
    ended: bool,
    failed: bool,
    /// The pictures' own size as shown (square pixels), once one has come.
    native: Option<(u32, u32)>,
    /// The size asked of GStreamer; none: the pictures' own.
    want: Option<(u32, u32)>,
    pictures: u64,
    prerolled: bool,
    info: Option<Told>,
    tags: [String; 3],
    cover_told: bool,
    join: Option<Join>,
    /// When the region last changed size while paused.
    resized: Option<Instant>,
    at: Option<Told>,
}

/// `size` fitted whole into `room`, keeping its shape; never nothing.
fn fit(size: (u32, u32), room: (u32, u32)) -> (u32, u32) {
    let (w, h) = (size.0.max(1) as u64, size.1.max(1) as u64);
    let (rw, rh) = (room.0.max(1) as u64, room.1.max(1) as u64);
    // As wide as the room unless that makes it too tall.
    let (fw, fh) = if rw * h <= rh * w { (rw, (rw * h + w / 2) / w) } else { ((rh * w + h / 2) / h, rh) };
    (fw.clamp(1, rw) as u32, fh.clamp(1, rh) as u32)
}

/// A picture of `w` by `h` (rows `stride` bytes apart) set in the middle of
/// a `rw` by `rh` one, cut where it is larger.
fn set_in(dst: &mut [u8], (rw, rh): (u32, u32), src: &[u8], (w, h): (u32, u32), stride: usize) {
    let (rw, rh, w, h) = (rw as usize, rh as usize, w as usize, h as usize);
    let (cw, ch) = (w.min(rw), h.min(rh));
    let (dx, dy) = ((rw - cw) / 2, (rh - ch) / 2);
    let (sx, sy) = ((w - cw) / 2, (h - ch) / 2);
    for y in 0..ch {
        let s = (sy + y) * stride + sx * 4;
        let d = ((dy + y) * rw + dx) * 4;
        let (Some(from), Some(to)) = (src.get(s..s + cw * 4), dst.get_mut(d..d + cw * 4)) else { return };
        to.copy_from_slice(from);
    }
}

impl Player {
    fn new(gst: &'static Gst, shared: &'static Shared, subtitles: bool) -> Result<Player, String> {
        let core = &gst.core;
        // SAFETY: GStreamer's calls with C strings that live through each
        // call; every result is checked before use.
        unsafe {
            let playbin = (core.gst_element_factory_make)(c("playbin").as_ptr(), c("play").as_ptr());
            if playbin.is_null() {
                return Err("GStreamer has no playbin (its base plugins are not installed)".into());
            }
            // Converted to the server's four bytes a pixel and to square
            // pixels, at the pictures' own size until a region asks another.
            let mut err = std::ptr::null_mut();
            let bin = (core.gst_parse_bin_from_description)(
                c("videoconvert ! videoscale ! capsfilter name=size caps=video/x-raw,format=BGRx,pixel-aspect-ratio=1/1 \
                   ! appsink name=out max-buffers=2 enable-last-sample=false")
                .as_ptr(),
                1,
                &mut err,
            );
            if bin.is_null() {
                return Err(format!("GStreamer could not make the video's way out: {}", gst.take_error(err)));
            }
            let sink = (core.gst_bin_get_by_name)(bin, c("out").as_ptr());
            let size = (core.gst_bin_get_by_name)(bin, c("size").as_ptr());
            if sink.is_null() || size.is_null() {
                return Err("GStreamer could not make the video's way out".into());
            }
            let callbacks = gst::AppSinkCallbacks {
                eos: None,
                new_preroll: Some(on_preroll),
                new_sample: Some(on_sample),
                later: [std::ptr::null_mut(); 4],
            };
            (gst.app.gst_app_sink_set_callbacks)(sink, &callbacks, shared as *const Shared as P, None);
            (core.gst_object_unref)(sink);
            let end = std::ptr::null::<c_char>();
            (core.g_object_set)(playbin, c("uri").as_ptr(), c("fd://3").as_ptr(), c("video-sink").as_ptr(), bin, end);
            // Subtitles on a shaded ground (on_element), in the system's
            // plain sans, as the desktop's words are.
            (core.g_signal_connect_data)(
                playbin,
                c("deep-element-added").as_ptr(),
                on_element as *const () as P,
                gst as *const Gst as P,
                std::ptr::null_mut(),
                0,
            );
            (core.g_object_set)(playbin, c("subtitle-font-desc").as_ptr(), c("Sans").as_ptr(), end);
            if subtitles {
                (core.g_object_set)(playbin, c("suburi").as_ptr(), c("fd://4").as_ptr(), end);
            }
            if let Some(server) = vergence_sound::only_through_server() {
                let make = |kind: &str| (core.gst_element_factory_make)(c(kind).as_ptr(), c("sound").as_ptr());
                let mut out = if server { make("pulsesink") } else { std::ptr::null_mut() };
                if out.is_null() {
                    out = make("fakesink");
                    if !out.is_null() {
                        (core.g_object_set)(out, c("sync").as_ptr(), 1 as c_int, end);
                    }
                }
                if !out.is_null() {
                    (core.g_object_set)(playbin, c("audio-sink").as_ptr(), out, end);
                }
            }
            let bus = (core.gst_element_get_bus)(playbin);
            (core.gst_element_set_state)(playbin, gst::STATE_PAUSED);
            Ok(Player {
                gst,
                shared,
                playbin,
                bus,
                size,
                playing: false,
                ended: false,
                failed: false,
                native: None,
                want: None,
                pictures: 0,
                prerolled: false,
                info: None,
                tags: Default::default(),
                cover_told: false,
                join: None,
                resized: None,
                at: None,
            })
        }
    }

    fn position(&self) -> Option<u64> {
        let mut at = 0i64;
        // SAFETY: a live element and a place for the answer.
        let ok = unsafe { (self.gst.core.gst_element_query_position)(self.playbin, gst::FORMAT_TIME, &mut at) };
        (ok != 0 && at >= 0).then_some(at as u64)
    }

    fn duration(&self) -> Option<u64> {
        let mut d = 0i64;
        // SAFETY: as position.
        let ok = unsafe { (self.gst.core.gst_element_query_duration)(self.playbin, gst::FORMAT_TIME, &mut d) };
        (ok != 0 && d > 0).then_some(d as u64)
    }

    fn seek(&mut self, ns: u64, exact: bool) {
        let flags = gst::SEEK_FLUSH | if exact { gst::SEEK_ACCURATE } else { gst::SEEK_KEY_UNIT };
        // SAFETY: a live element; the time is within i64.
        unsafe {
            (self.gst.core.gst_element_seek_simple)(
                self.playbin,
                gst::FORMAT_TIME,
                flags,
                ns.min(i64::MAX as u64) as i64,
            )
        };
        self.ended = false;
    }

    fn state(&mut self, playing: bool) {
        let to = if playing { gst::STATE_PLAYING } else { gst::STATE_PAUSED };
        // SAFETY: a live element.
        unsafe { (self.gst.core.gst_element_set_state)(self.playbin, to) };
        self.playing = playing;
    }

    fn ask(&mut self, a: Ask, out: &mut Vec<Told>) -> bool {
        let core = &self.gst.core;
        let end = std::ptr::null::<c_char>();
        match a {
            Ask::Quit => return false,
            Ask::Play if self.failed => {}
            Ask::Play => {
                if self.ended {
                    self.seek(0, true);
                }
                self.state(true);
            }
            Ask::Pause => self.state(false),
            Ask::Seek { ns, exact } => self.seek(ns, exact),
            // SAFETY: a property of playbin's, a double.
            Ask::Volume(v) => unsafe {
                (core.g_object_set)(self.playbin, c("volume").as_ptr(), v.clamp(0.0, 1.0) as f64, end)
            },
            // SAFETY: a property of playbin's, a gboolean.
            Ask::Mute(on) => unsafe { (core.g_object_set)(self.playbin, c("mute").as_ptr(), on as c_int, end) },
            // SAFETY: playbin's flags read into a place of their size, and
            // set back with the one for text changed.
            Ask::Subtitles(on) => unsafe {
                let mut flags: std::ffi::c_uint = 0;
                (core.g_object_get)(self.playbin, c("flags").as_ptr(), &mut flags as *mut std::ffi::c_uint, end);
                let flags = if on { flags | gst::PLAY_FLAG_TEXT } else { flags & !gst::PLAY_FLAG_TEXT };
                (core.g_object_set)(self.playbin, c("flags").as_ptr(), flags, end);
                // A paused picture is decoded again, with or without them.
                self.resized = Some(Instant::now());
            },
            Ask::Join(token) => {
                let joined = Client::connect("vergence-play").and_then(|mut client| {
                    client
                        .request(|serial| ClientMsg::Window(WinRequest::EmbedJoin { serial, window: WINDOW, token }))
                        .map(|_| client)
                });
                match joined {
                    Ok(client) => {
                        self.join = Some(Join { client, px: (0, 0), shm: None, drawn: (0, 0) });
                        out.push(Told::Joined(true));
                    }
                    Err(e) => {
                        eprintln!("vergence-play: the region was not joined: {e}");
                        out.push(Told::Joined(false));
                    }
                }
            }
        }
        true
    }

    /// The size the pictures should come at for the region as it is, asked
    /// of GStreamer when it changed.
    fn refit(&mut self) {
        let (Some(native), Some(join)) = (self.native, self.join.as_ref()) else { return };
        if join.px.0 == 0 || join.px.1 == 0 {
            return;
        }
        let fitted = fit(native, join.px);
        if self.want == Some(fitted) {
            return;
        }
        self.want = Some(fitted);
        let caps = format!("video/x-raw,format=BGRx,pixel-aspect-ratio=1/1,width={},height={}", fitted.0, fitted.1);
        // SAFETY: caps made from our own string, given to the filter (which
        // takes its own reference) and released.
        unsafe {
            let caps = (self.gst.core.gst_caps_from_string)(c(&caps).as_ptr());
            if !caps.is_null() {
                (self.gst.core.g_object_set)(self.size, c("caps").as_ptr(), caps, std::ptr::null::<c_char>());
                (self.gst.core.gst_mini_object_unref)(caps);
            }
        }
        self.resized = Some(Instant::now());
    }

    /// The newest picture, if one has come: counted, and attached to the
    /// region when there is one.
    fn show(&mut self) {
        let Some(sample) = self.shared.latest.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        let core = &self.gst.core;
        // SAFETY: the sample is ours until unreferenced below; its caps and
        // buffer live as long as it does; the map is undone before that.
        unsafe {
            let (mut w, mut h) = (0 as c_int, 0 as c_int);
            let caps = (core.gst_sample_get_caps)(sample.0);
            let buffer = (core.gst_sample_get_buffer)(sample.0);
            if !caps.is_null() && !buffer.is_null() {
                let s = (core.gst_caps_get_structure)(caps, 0);
                (core.gst_structure_get_int)(s, c("width").as_ptr(), &mut w);
                (core.gst_structure_get_int)(s, c("height").as_ptr(), &mut h);
            }
            if w > 0 && h > 0 && w as u32 <= MAX_SIDE && h as u32 <= MAX_SIDE {
                let size = (w as u32, h as u32);
                self.pictures += 1;
                if self.want.is_none() {
                    self.native = Some(size);
                }
                if let Some(join) = self.join.as_mut().filter(|j| j.px.0 > 0 && j.px.1 > 0) {
                    let mut map = gst::MapInfo::empty();
                    if (core.gst_buffer_map)(buffer, &mut map, gst::MAP_READ) != 0 {
                        let bytes = map.bytes();
                        // Rows may be further apart than the picture is wide.
                        let stride = (map.size / h as usize).max(w as usize * 4);
                        attach(join, bytes, size, stride);
                        (core.gst_buffer_unmap)(buffer, &mut map);
                    }
                }
            }
            (core.gst_mini_object_unref)(sample.0);
        }
        self.refit();
    }

    /// What GStreamer has said since last asked.
    fn heard(&mut self, out: &mut Vec<Told>) {
        let core = &self.gst.core;
        let mut again = false;
        loop {
            // SAFETY: a live bus; the message, if any, is ours until
            // unreferenced at the end of this turn, and begins as every
            // GstMessage does (gst.rs). What is parsed out of it is freed
            // as GStreamer says.
            let m = unsafe { (core.gst_bus_pop)(self.bus) };
            if m.is_null() {
                break;
            }
            let kind = unsafe { (*(m as *const gst::Message)).type_ };
            match kind {
                gst::MESSAGE_ELEMENT => {
                    if let Some(pb) = &self.gst.pbutils
                        && unsafe { (pb.gst_is_missing_plugin_message)(m) } != 0
                        && let Some(what) =
                            self.gst.take_string(unsafe { (pb.gst_missing_plugin_message_get_description)(m) })
                    {
                        out.push(Told::Missing(what));
                    }
                }
                gst::MESSAGE_ERROR => {
                    let (mut err, mut debug) = (std::ptr::null_mut(), std::ptr::null_mut());
                    unsafe { (core.gst_message_parse_error)(m, &mut err, &mut debug) };
                    let (why, logged) = self.gst.take_error_words(err);
                    let d = self.gst.take_string(debug).unwrap_or_default();
                    eprintln!("vergence-play: {logged} ({d})");
                    // The first error is the cause; what follows it (a stream
                    // stopped: "Internal data stream error.") only echoes it.
                    if !self.failed {
                        out.push(Told::Failed(why));
                    }
                    self.failed = true;
                    self.playing = false;
                }
                gst::MESSAGE_TAG => {
                    let mut list: P = std::ptr::null_mut();
                    unsafe { (core.gst_message_parse_tag)(m, &mut list) };
                    if !list.is_null() {
                        self.tagged(list, out);
                        unsafe { (core.gst_mini_object_unref)(list) };
                    }
                }
                gst::MESSAGE_ASYNC_DONE | gst::MESSAGE_DURATION_CHANGED => again = true,
                gst::MESSAGE_EOS => {
                    self.state(false);
                    self.ended = true;
                    out.push(Told::Ended);
                }
                _ => {}
            }
            unsafe { (core.gst_mini_object_unref)(m) };
        }
        if again {
            // The first picture is at the sink by now: seen before the
            // program is told there is one.
            self.show();
            self.prerolled = true;
        }
        if self.prerolled && !self.failed {
            let duration = self.duration();
            let mut texts: c_int = 0;
            // SAFETY: playbin's count of text streams, into a place of its size.
            unsafe {
                (core.g_object_get)(
                    self.playbin,
                    c("n-text").as_ptr(),
                    &mut texts as *mut c_int,
                    std::ptr::null::<c_char>(),
                )
            };
            let info = Told::Info { duration, video: self.native, seekable: duration.is_some(), subtitles: texts > 0 };
            if self.info.as_ref() != Some(&info) {
                self.info = Some(info.clone());
                out.push(info);
            }
        }
    }

    /// The words and the cover a tag list holds, told when they are new.
    fn tagged(&mut self, list: P, out: &mut Vec<Told>) {
        let core = &self.gst.core;
        let mut changed = false;
        // A stream's own title ("Audio", "Track 1") is not the file's.
        // SAFETY: a live tag list.
        let whole = unsafe { (core.gst_tag_list_get_scope)(list) } == gst::TAG_SCOPE_GLOBAL;
        for (i, name) in ["title", "artist", "album"].into_iter().enumerate() {
            if i == 0 && !whole {
                continue;
            }
            let mut s = std::ptr::null_mut();
            // SAFETY: a live tag list; the string, if any, is ours to free.
            if unsafe { (core.gst_tag_list_get_string)(list, c(name).as_ptr(), &mut s) } != 0
                && let Some(s) = self.gst.take_string(s)
                && !s.is_empty()
                && self.tags[i] != s
            {
                self.tags[i] = s;
                changed = true;
            }
        }
        if changed {
            let [title, artist, album] = self.tags.clone();
            out.push(Told::Tags { title, artist, album });
        }
        if self.cover_told {
            return;
        }
        let mut sample: P = std::ptr::null_mut();
        // SAFETY: the sample, if any, is ours; its buffer is mapped to copy
        // the bytes out and unmapped before the sample goes.
        unsafe {
            if (core.gst_tag_list_get_sample_index)(list, c("image").as_ptr(), 0, &mut sample) == 0 || sample.is_null()
            {
                return;
            }
            let buffer = (core.gst_sample_get_buffer)(sample);
            let mut map = gst::MapInfo::empty();
            if !buffer.is_null() && (core.gst_buffer_map)(buffer, &mut map, gst::MAP_READ) != 0 {
                if map.size > 0 && map.size <= vergence_play::proto::MAX_BODY {
                    out.push(Told::Cover(map.bytes().to_vec()));
                    self.cover_told = true;
                }
                (core.gst_buffer_unmap)(buffer, &mut map);
            }
            (core.gst_mini_object_unref)(sample);
        }
    }

    /// What the server says of the region: its size, or that it is gone.
    fn served(&mut self) {
        let Some(join) = self.join.as_mut() else { return };
        loop {
            match join.client.try_event() {
                Ok(Some(ServerMsg::Window(WinEvent::Configure { serial, width, height, scale, .. }))) => {
                    let _ = join.client.send(&ClientMsg::Window(WinRequest::AckConfigure { window: WINDOW, serial }));
                    let px = |v: f64| ((v * scale).round().max(0.0) as u32).min(MAX_SIDE);
                    join.px = (px(width), px(height));
                }
                Ok(Some(ServerMsg::Window(WinEvent::Close { .. }))) | Err(_) => {
                    self.join = None;
                    return;
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
            }
        }
        self.refit();
    }

    fn run(&mut self) {
        let mut input = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(0) });
        let mut output = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
        let mut frames = Frames::default();
        let mut buf = vec![0u8; 64 * 1024];
        let mut ticked = Instant::now();
        loop {
            let mut out = Vec::new();
            self.show();
            self.heard(&mut out);
            // A paused picture at the region's new size, once the size has settled.
            if !self.playing && !self.failed && self.resized.is_some_and(|t| t.elapsed() >= SETTLE) {
                self.resized = None;
                if let Some(at) = self.position() {
                    self.seek(at, true);
                }
            } else if self.playing {
                self.resized = None;
            }
            if ticked.elapsed() >= TICK || !out.is_empty() {
                ticked = Instant::now();
                if let Some(ns) = self.position() {
                    let at = Told::At { ns, playing: self.playing, pictures: self.pictures };
                    if self.at.as_ref() != Some(&at) {
                        self.at = Some(at.clone());
                        out.push(at);
                    }
                }
            }
            for t in out {
                if output.write_all(&t.encode()).is_err() {
                    return;
                }
            }
            // Wait for the program, a picture, or the server; no longer
            // than a tick while something may change by itself.
            let server = self.join.as_mut().map(|j| (j.client.raw_fd(), j.client.has_buffered()));
            let mut fds = [
                PollFd { fd: 0, events: POLLIN, revents: 0 },
                PollFd { fd: self.shared.wake_read(), events: POLLIN, revents: 0 },
                PollFd { fd: server.map_or(-1, |s| s.0), events: POLLIN, revents: 0 },
            ];
            let wait = if server.is_some_and(|s| s.1) {
                0
            } else if self.playing || self.resized.is_some() || !self.prerolled {
                TICK.as_millis() as c_int / 2
            } else {
                1000
            };
            // SAFETY: three valid entries, read back after the call.
            unsafe { poll(fds.as_mut_ptr(), 3, wait) };
            if fds[1].revents != 0 {
                self.shared.drain();
            }
            if fds[0].revents != 0 {
                match input.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => frames.push(&buf[..n]),
                }
                loop {
                    match frames.take() {
                        Ok(Some((kind, body))) => {
                            let Some(a) = Ask::decode(kind, &body) else { continue };
                            let mut told = Vec::new();
                            let go_on = self.ask(a, &mut told);
                            for t in told {
                                if output.write_all(&t.encode()).is_err() {
                                    return;
                                }
                            }
                            if !go_on {
                                return;
                            }
                        }
                        Ok(None) => break,
                        Err(_) => return,
                    }
                }
            }
            if fds[2].revents != 0
                && let Some(j) = self.join.as_mut()
                && !matches!(j.client.read_ready(), Ok(true))
            {
                self.join = None;
            }
            self.served();
        }
    }
}

/// One picture into the region: copied into shared memory of the region's
/// size (black where the picture does not reach) and attached.
fn attach(join: &mut Join, bytes: &[u8], size: (u32, u32), stride: usize) {
    let (rw, rh) = join.px;
    if join.shm.as_ref().is_none_or(|(_, w, h)| (*w, *h) != (rw, rh)) {
        match ShmFile::new(rw as usize * rh as usize * 4) {
            Ok(shm) => join.shm = Some((shm, rw, rh)),
            Err(e) => return eprintln!("vergence-play: shared memory: {e}"),
        }
        join.drawn = size;
    }
    let Some((shm, _, _)) = join.shm.as_mut() else { return };
    // A picture of another size leaves the last one's edges: cleared.
    if join.drawn != size {
        shm.bytes().fill(0);
        join.drawn = size;
    }
    set_in(shm.bytes(), (rw, rh), bytes, size, stride);
    let fd = {
        use std::os::fd::BorrowedFd;
        // SAFETY: the ShmFile's descriptor, open while the picture lives;
        // the server copies the memory when it reads the message.
        match unsafe { BorrowedFd::borrow_raw(shm.fd()) }.try_clone_to_owned() {
            Ok(fd) => Fd(std::sync::Arc::new(fd)),
            Err(_) => return,
        }
    };
    let buffer = Buffer::Shm { fd, width: rw, height: rh, stride: rw * 4, format: SHM_XRGB8888 };
    let _ = join.client.send(&ClientMsg::Window(WinRequest::Attach { window: WINDOW, buffer, damage: Vec::new() }));
}

impl Shared {
    fn wake_read(&self) -> c_int {
        WAKE_READ.get().map_or(-1, |s| s.as_raw_fd())
    }

    fn drain(&self) {
        if let Some(mut s) = WAKE_READ.get() {
            let mut b = [0u8; 256];
            while matches!(s.read(&mut b), Ok(n) if n == b.len()) {}
        }
    }
}

/// The reading end of the wake pair (the writing end is in [`Shared`]).
static WAKE_READ: std::sync::OnceLock<UnixStream> = std::sync::OnceLock::new();

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}
const POLLIN: i16 = 1;

#[cfg(target_os = "linux")]
type Nfds = std::ffi::c_ulong;
#[cfg(not(target_os = "linux"))]
type Nfds = std::ffi::c_uint;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, n: Nfds, timeout: c_int) -> c_int;
}

fn tell(t: Told) {
    let mut output = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
    let _ = output.write_all(&t.encode());
}

/// `--probe FILE`: confined as for playing, then what can still be done,
/// a line each (the helper's test reads them): FILE opened, an internet
/// socket made, a program started.
fn probe(file: &str, files: confine::Files) {
    println!("landlock {}", if matches!(files, confine::Files::Landlock(_)) { "yes" } else { "no" });
    println!("file {}", if std::fs::File::open(file).is_ok() { "opened" } else { "refused" });
    println!("socket {}", if std::net::UdpSocket::bind("127.0.0.1:0").is_ok() { "made" } else { "refused" });
    println!(
        "program {}",
        if std::process::Command::new("/bin/sh").args(["-c", "exit 0"]).status().is_ok() {
            "started"
        } else {
            "refused"
        }
    );
}

fn main() -> std::process::ExitCode {
    let refuse = |why: String| {
        tell(Told::Failed(why));
        std::process::ExitCode::from(3)
    };
    // GStreamer started, and the graphics chip's decoders found, before the
    // person's files are shut off: still one thread (confine::files checks),
    // so every thread GStreamer starts later inherits it.
    let gst = match Gst::load() {
        Ok(g) => &*Box::leak(Box::new(g)),
        Err(why) => {
            tell(Told::Failed(why));
            return std::process::ExitCode::from(2);
        }
    };
    gst.load_plugins(&["va"]);
    let files = match confine::files() {
        Ok(f) => f,
        Err(why) => return refuse(why),
    };
    if files == confine::Files::None && cfg!(target_os = "linux") {
        eprintln!("vergence-play: this kernel has no Landlock: the helper can still open files");
    }
    // GStreamer has started (and scanned its plugins, if it had to): from
    // here no network and no other program, on every thread.
    if let Err(why) = confine::calls() {
        return refuse(why);
    }
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, file] = &args[..]
        && flag == "--probe"
    {
        probe(file, files);
        return std::process::ExitCode::SUCCESS;
    }
    let Ok((wake, woken)) = UnixStream::pair() else { return std::process::ExitCode::from(2) };
    let _ = wake.set_nonblocking(true);
    let _ = woken.set_nonblocking(true);
    let _ = WAKE_READ.set(woken);
    let shared = &*Box::leak(Box::new(Shared { gst, latest: Mutex::new(None), wake }));
    let mut player = match Player::new(gst, shared, args.iter().any(|a| a == "--subtitles")) {
        Ok(p) => p,
        Err(why) => {
            tell(Told::Failed(why));
            return std::process::ExitCode::from(2);
        }
    };
    player.run();
    // SAFETY: the pipeline stopped before the process goes, so the sound
    // output is closed properly.
    unsafe { (gst.core.gst_element_set_state)(player.playbin, gst::STATE_NULL) };
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{fit, set_in};

    #[test]
    fn a_picture_is_fitted_whole_keeping_its_shape() {
        assert_eq!(fit((1920, 1080), (960, 960)), (960, 540));
        assert_eq!(fit((1080, 1920), (960, 960)), (540, 960));
        assert_eq!(fit((640, 480), (1280, 960)), (1280, 960));
        assert_eq!(fit((1, 1000), (500, 10)), (1, 10));
        assert_eq!(fit((0, 0), (0, 0)), (1, 1));
    }

    #[test]
    fn a_picture_sits_in_the_middle_and_is_cut_where_larger() {
        // Two pixels in a four-wide, one-high room: the middle two.
        let mut room = vec![0u8; 16];
        set_in(&mut room, (4, 1), &[1, 1, 1, 1, 2, 2, 2, 2], (2, 1), 8);
        assert_eq!(room, [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 0, 0, 0, 0]);
        // Four pixels into a two-wide room: its middle two; rows further
        // apart than the picture is wide are stepped over.
        let mut room = vec![0u8; 8];
        let src: Vec<u8> = (0..4u8).flat_map(|p| [p; 4]).chain([9; 4]).collect();
        set_in(&mut room, (2, 1), &src, (4, 1), 20);
        assert_eq!(room, [1, 1, 1, 1, 2, 2, 2, 2]);
    }
}
