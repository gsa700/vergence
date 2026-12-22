//! `vergence-record` (libexec): the screen's pictures, handed over by the
//! server, encoded by the system's GStreamer into the file the server
//! opened (recording milestone 1, steps 1 and 3), with the session's sound
//! if asked.
//!
//! The server starts the helper with the file as descriptor 3 and the
//! shared pictures as descriptor 4, asks on our standard input and is told
//! on our standard output (vergence_record::proto). Each picture is handed
//! to GStreamer as it lies in the shared memory, without a copy: the
//! server may write that slot again once we say it is taken, which is
//! when GStreamer has let go of it and a newer picture has come (the
//! newest is kept, so the last picture can be given again at the end's
//! time and last until then).
//!
//! The encoder: tried in the order the formats ask (proto::Formats), each
//! made to encode two pictures of the recording's size before it is
//! chosen, since a graphics chip's encoder can be listed and still refuse
//! (a size it lacks, a driver that is not there).
//!
//! The sound: the computer's (the default output's monitor), the
//! microphone, or both mixed, through the session's sound server; AAC in
//! MP4, Opus in WebM. Where it cannot be had the recording goes on with the
//! pictures alone and the server is told what was missing. Its time and
//! the pictures' meet at the start: the pipeline starts just before Ready
//! is told, and the server counts its pictures' times from Ready.
//!
//! The helper is confined before GStreamer starts, as the playing helper
//! is (its confine.rs, shared): it cannot open the person's files, reach
//! the network or start a program. The file it writes was opened by the
//! server and handed over.
//!
//! `--which` prints what each choice of formats would use on this machine
//! (Settings' line, and the helper's test): one line each.
//!
//! Start reading: `main`, then `Recording::start`.

// The playing helper's confinement and GStreamer binding, shared: the same
// rules for both helpers, one binding to keep up.
#[path = "../../../../vergence-play/src/bin/vergence-play/confine.rs"]
mod confine;
mod gpu;
#[path = "../../../../vergence-play/src/bin/vergence-play/gst.rs"]
#[allow(dead_code)]
mod gst;
mod more;

use std::ffi::{c_int, c_void};
use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;
use std::sync::{Mutex, OnceLock};

use gst::{Gst, P, c};
use more::More;
use vergence_record::proto::{self, Ask, Formats, Sound, Told};

/// What Start offers of the GPU path: the Ready part and the postproc used.
type Offer = Option<(proto::Gpu, String)>;

/// The descriptors the server gives.
const FILE_FD: c_int = 3;
const FRAMES_FD: c_int = 4;
/// One picture's time at the caps' rate (60 a second).
const PICTURE_NS: u64 = 16_666_667;
/// How long the end may take to be written (the muxer's index at the end).
const END_WAIT_NS: u64 = 30_000_000_000;

/// One way to encode: GStreamer's element and what goes around it.
#[derive(Clone, Debug, PartialEq)]
struct Way {
    encoder: String,
    codec: &'static str,
    hardware: bool,
    /// The conversion before it and the encoder's settings.
    before: &'static str,
    settings: String,
    parse: &'static str,
    mux: &'static str,
    extension: &'static str,
}

/// The ways to try for these formats, in order. A graphics chip's
/// encoders are named for their device when there is more than one
/// (GStreamer's va plugin: "vah264lpenc" for the first it finds,
/// "varenderD129h264lpenc" for another).
fn ways(formats: Formats) -> Vec<Way> {
    let hw = |codec: &'static str, short: &str, parse: &'static str, mux: &'static str, ext: &'static str| {
        let mut names = Vec::new();
        for lp in ["lp", ""] {
            names.push(format!("va{short}{lp}enc"));
            for n in 128..136 {
                names.push(format!("varenderD{n}{short}{lp}enc"));
            }
        }
        // Constant quality, named: an encoder's own default is often a
        // constant bitrate it picks for the size (about 520 Mbit/s at 5120 x
        // 2880 and 60 a second), and in it qpi and qpp count for nothing. An
        // encoder with no rate-control, or none called cqp, refuses the
        // setting when the pipeline is parsed, and the same encoder is tried
        // without it (a laptop chip's low-power one has constant quality alone).
        names
            .into_iter()
            .flat_map(|encoder| ["rate-control=cqp ", ""].map(|mode| (encoder.clone(), mode)))
            .map(|(encoder, mode)| Way {
                encoder,
                codec,
                hardware: true,
                // Where the chip has no va converter the processor converts,
                // on every core (about 200 pictures a second at 2560 x 1600
                // on a laptop).
                before: "videoconvert n-threads=0 ! video/x-raw,format=NV12",
                settings: format!("{mode}qpi=24 qpp=26 key-int-max=240"),
                parse,
                mux,
                extension: ext,
            })
            .collect::<Vec<_>>()
    };
    let h264_soft = [
        Way {
            encoder: "openh264enc".into(),
            codec: "H.264",
            hardware: false,
            before: "videoconvert n-threads=0 ! video/x-raw,format=I420",
            settings: "usage-type=screen complexity=low rate-control=quality".into(),
            parse: "h264parse",
            mux: "mp4mux",
            extension: "mp4",
        },
        Way {
            encoder: "x264enc".into(),
            codec: "H.264",
            hardware: false,
            before: "videoconvert n-threads=0 ! video/x-raw,format=I420",
            settings: "speed-preset=veryfast tune=zerolatency".into(),
            parse: "h264parse",
            mux: "mp4mux",
            extension: "mp4",
        },
    ];
    let mut out = Vec::new();
    if formats == Formats::Best {
        out.extend(hw("HEVC", "h265", "h265parse", "mp4mux", "mp4"));
        // VP9's settings are its own: no H.264/HEVC frame kinds.
        out.extend(hw("VP9", "vp9", "", "webmmux", "webm").into_iter().map(|mut w| {
            w.settings = "key-int-max=240".into();
            w
        }));
    }
    out.extend(hw("H.264", "h264", "h264parse", "mp4mux", "mp4"));
    out.extend(h264_soft);
    out
}

/// A recording's sound: where it comes from (GStreamer's elements, one or
/// two, mixed when two) and what encodes it.
#[derive(Clone, Debug, PartialEq)]
struct Audio {
    sources: Vec<String>,
    encoder: &'static str,
}

/// The sources for what is asked: the computer's sound is the default
/// output's monitor, the microphone the default input, both through the
/// session's sound server (PipeWire's PulseAudio side, which the server
/// starts). With VERGENCE_RECORD_TEST_SOUND set, tones stand in for them
/// (the helper's tests, and the display suite: never a person's
/// microphone).
fn sound_sources(sound: Sound, test: bool) -> Vec<String> {
    let computer = if test {
        "audiotestsrc is-live=true wave=sine freq=440 volume=0.2"
    } else {
        "pulsesrc device=@DEFAULT_MONITOR@"
    };
    let microphone = if test { "audiotestsrc is-live=true wave=sine freq=880 volume=0.2" } else { "pulsesrc" };
    match sound {
        Sound::None => vec![],
        Sound::Computer => vec![computer.into()],
        Sound::Microphone => vec![microphone.into()],
        Sound::Both => vec![computer.into(), microphone.into()],
    }
}

/// The sound encoders for a file kind, in order: AAC in MP4 (what every
/// player takes), Opus in WebM; Opus in MP4 where no AAC encoder is
/// installed.
fn sound_encoders(extension: &str) -> &'static [&'static str] {
    if extension == "webm" { &["opusenc"] } else { &["fdkaacenc", "faac", "voaacenc", "avenc_aac", "opusenc"] }
}

/// The pipeline's description: pictures in from `src`, sound from `audio`
/// if any, the file out on descriptor `out` (or nowhere, for a trial).
fn description(way: &Way, width: u32, height: u32, out: Option<c_int>, audio: Option<&Audio>) -> String {
    let src = format!(
        "appsrc name=src is-live=true format=time do-timestamp=false \
         caps=video/x-raw,format=BGRx,width={width},height={height},framerate=60/1"
    );
    let parse = if way.parse.is_empty() { String::new() } else { format!(" ! {}", way.parse) };
    let sink = match out {
        Some(fd) => format!("fdsink name=sink fd={fd}"),
        None => "fakesink name=sink".into(),
    };
    let mut d = format!(
        "{src} ! queue ! {} ! {} {}{parse} ! {} name=mux ! {sink}",
        way.before, way.encoder, way.settings, way.mux
    );
    // Each source to the sound server's common shape, then (two) mixed.
    const SHAPE: &str = "queue ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2";
    match audio.map(|a| (&a.sources[..], a.encoder)) {
        Some(([one], enc)) => d.push_str(&format!(" {one} name=snd0 ! {SHAPE} ! audioconvert ! {enc} ! mux.")),
        Some(([a, b], enc)) => d.push_str(&format!(
            " audiomixer name=mix ! audioconvert ! {enc} ! mux. \
             {a} name=snd0 ! {SHAPE} ! mix. {b} name=snd1 ! {SHAPE} ! mix."
        )),
        _ => {}
    }
    d
}

/// The told messages, from any thread: one writer at a time.
static OUT: Mutex<()> = Mutex::new(());

fn tell(t: Told) {
    let _one = OUT.lock();
    // SAFETY: standard output is ours for the process's life; ManuallyDrop
    // keeps it open after this write.
    let mut output = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
    let _ = output.write_all(&t.encode());
}

/// What GStreamer's threads and ours share about the slots.
struct Slots {
    /// GStreamer has let go of the slot's last picture.
    released: [bool; proto::MAX_BUFFERS],
    /// The slot of the newest picture: kept until a newer comes.
    newest: Option<u8>,
    /// Said taken since it was last given.
    told: [bool; proto::MAX_BUFFERS],
}

static SLOTS: Mutex<Slots> =
    Mutex::new(Slots { released: [true; proto::MAX_BUFFERS], newest: None, told: [true; proto::MAX_BUFFERS] });

/// The GPU ring, once imported (recording milestone 2, step 3): pictures
/// then come as its buffers, not through shared memory.
static RING: Mutex<Option<gpu::Ring>> = Mutex::new(None);
/// GStreamer's allocators and video calls, where installed.
static GPU_CALLS: OnceLock<Option<gpu::Calls>> = OnceLock::new();

/// Tell the server of every slot it may write again.
fn tell_free(s: &mut Slots) {
    for slot in 0..proto::MAX_BUFFERS as u8 {
        let i = slot as usize;
        if s.released[i] && !s.told[i] && s.newest != Some(slot) {
            s.told[i] = true;
            tell(Told::Taken { slot });
        }
    }
}

/// A picture's memory let go of by GStreamer (its buffer's last reference).
unsafe extern "C" fn released(data: *mut c_void) {
    let slot = data as usize;
    let mut s = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    if slot < proto::MAX_BUFFERS {
        s.released[slot] = true;
    }
    tell_free(&mut s);
}

/// A ring buffer's GStreamer buffer let go of (a weak reference's notify:
/// its data, then the object).
unsafe extern "C" fn released_ring(data: *mut c_void, _buffer: P) {
    // SAFETY: the same bookkeeping as a slot's.
    unsafe { released(data) };
}

/// The shared pictures, mapped.
struct Frames {
    base: *const u8,
    slot_len: usize,
}

impl Frames {
    fn map(width: u32, height: u32) -> Result<Frames, String> {
        let slot_len = proto::slot_len(width, height);
        let len = slot_len * proto::SLOTS as usize;
        // SAFETY: a read-only shared map of the descriptor the server gave,
        // as long as it says; checked.
        let base = unsafe { more::mmap(std::ptr::null_mut(), len, more::PROT_READ, more::MAP_SHARED, FRAMES_FD, 0) };
        if base == more::MAP_FAILED {
            return Err(format!("the pictures could not be mapped: {}", std::io::Error::last_os_error()));
        }
        Ok(Frames { base: base as *const u8, slot_len })
    }

    fn slot(&self, slot: u8) -> *const u8 {
        // SAFETY: slot < SLOTS, checked by the caller; within the map.
        unsafe { self.base.add(slot as usize * self.slot_len) }
    }
}

struct Recording {
    gst: &'static Gst,
    more: &'static More,
    pipeline: P,
    src: P,
    /// The shared pictures (descriptor 4), mapped at the first one sent
    /// through them: the server sizes the file only when they go that way.
    frames: Option<Frames>,
    size: (u32, u32),
    /// The newest picture's time.
    last: Option<u64>,
    /// The sound's sources (snd0, snd1), ended with the pictures.
    sound: Vec<P>,
}

/// Build a way's pipeline and set it going; None (and why) if it will not.
fn build(
    gst: &Gst,
    more: &More,
    way: &Way,
    width: u32,
    height: u32,
    out: Option<c_int>,
    audio: Option<&Audio>,
) -> Result<(P, P), String> {
    let desc = c(&description(way, width, height, out, audio));
    let mut err: *mut gst::GError = std::ptr::null_mut();
    // SAFETY: a C string and an error slot; the result is checked.
    let pipeline = unsafe { (more.gst_parse_launch)(desc.as_ptr(), &mut err) };
    if pipeline.is_null() {
        return Err(gst.take_error(err));
    }
    if !err.is_null() {
        // A pipeline that parsed with a complaint (an unknown property):
        // not used, so a mistyped setting never passes unseen.
        let why = gst.take_error(err);
        unsafe { (gst.core.gst_object_unref)(pipeline) };
        return Err(why);
    }
    let name = c("src");
    // SAFETY: a live bin and a C string.
    let src = unsafe { (gst.core.gst_bin_get_by_name)(pipeline, name.as_ptr()) };
    if src.is_null() {
        unsafe { (gst.core.gst_object_unref)(pipeline) };
        return Err("no picture source".into());
    }
    // SAFETY: a live pipeline.
    if unsafe { (gst.core.gst_element_set_state)(pipeline, gst::STATE_PLAYING) } == 0 {
        unsafe {
            (gst.core.gst_element_set_state)(pipeline, gst::STATE_NULL);
            (gst.core.gst_object_unref)(src);
            (gst.core.gst_object_unref)(pipeline);
        }
        return Err("the pipeline would not start".into());
    }
    Ok((pipeline, src))
}

/// Wait for the pipeline's end (or its error); the error's words if one came.
fn wait_end(gst: &Gst, more: &More, pipeline: P, timeout_ns: u64) -> Result<(), String> {
    // SAFETY: a live pipeline; its bus is unreferenced below.
    let bus = unsafe { (gst.core.gst_element_get_bus)(pipeline) };
    // SAFETY: a live bus; the message is read and unreferenced.
    let msg = unsafe { (more.gst_bus_timed_pop_filtered)(bus, timeout_ns, gst::MESSAGE_EOS | gst::MESSAGE_ERROR) };
    let out = if msg.is_null() {
        Err("the end was not written in time".into())
    } else {
        // SAFETY: a GstMessage begins with the head written in gst.rs.
        let kind = unsafe { (*(msg as *const gst::Message)).type_ };
        let r = if kind == gst::MESSAGE_ERROR { Err(error_words(gst, msg)) } else { Ok(()) };
        unsafe { (gst.core.gst_mini_object_unref)(msg) };
        r
    };
    unsafe { (gst.core.gst_object_unref)(bus) };
    out
}

fn error_words(gst: &Gst, msg: P) -> String {
    let mut err: *mut gst::GError = std::ptr::null_mut();
    let mut debug: *mut std::ffi::c_char = std::ptr::null_mut();
    // SAFETY: an error message; both out values are ours to free.
    unsafe { (gst.core.gst_message_parse_error)(msg, &mut err, &mut debug) };
    let _ = gst.take_string(debug);
    gst.take_error(err)
}

/// Push a picture: the slot's memory, wrapped (no copy), at `ns`.
fn push(more: &More, src: P, data: *const u8, len: usize, ns: u64, slot: Option<u8>) -> bool {
    // SAFETY: the memory lives as long as the map (the process); GStreamer
    // only reads it (the buffer is not writable: flag READONLY). The notify
    // gets the slot, or none for a trial's own memory.
    let buffer = unsafe {
        (more.gst_buffer_new_wrapped_full)(
            more::MEMORY_FLAG_READONLY,
            data as *mut c_void,
            len,
            0,
            len,
            slot.map_or(usize::MAX, |s| s as usize) as *mut c_void,
            if slot.is_some() { Some(released) } else { None },
        )
    };
    if buffer.is_null() {
        return false;
    }
    // SAFETY: a GstBuffer begins with the head written in more.rs; a new
    // buffer is ours alone, so its time may be set.
    unsafe { (*(buffer as *mut more::BufferHead)).pts = ns };
    // SAFETY: push_buffer takes our reference.
    unsafe { (more.gst_app_src_push_buffer)(src, buffer) == gst::FLOW_OK }
}

/// Whether a way encodes two pictures of this size: listed is not enough.
fn works(gst: &Gst, more: &More, way: &Way, width: u32, height: u32) -> bool {
    // The factory's existence first (cheap), then a trial.
    if !exists(gst, &way.encoder) {
        return false;
    }
    let Ok((pipeline, src)) = build(gst, more, way, width, height, None, None) else { return false };
    let black = vec![0u8; proto::slot_len(width, height)];
    let ok = push(more, src, black.as_ptr(), black.len(), 0, None)
        && push(more, src, black.as_ptr(), black.len(), 16_666_667, None)
        // SAFETY: a live appsrc.
        && unsafe { (more.gst_app_src_end_of_stream)(src) } == gst::FLOW_OK
        && wait_end(gst, more, pipeline, 10_000_000_000).is_ok();
    // SAFETY: stopped before the memory goes (the pictures were ours).
    unsafe {
        (gst.core.gst_element_set_state)(pipeline, gst::STATE_NULL);
        (gst.core.gst_object_unref)(src);
        (gst.core.gst_object_unref)(pipeline);
    }
    ok
}

/// Whether GStreamer has an element by this name.
fn exists(gst: &Gst, name: &str) -> bool {
    let n = c(name);
    // SAFETY: a C string; the element made is unreferenced at once.
    let e = unsafe { (gst.core.gst_element_factory_make)(n.as_ptr(), std::ptr::null()) };
    if !e.is_null() {
        unsafe { (gst.core.gst_object_unref)(e) };
    }
    !e.is_null()
}

/// Why no way works for this size, truthfully: none installed; or some
/// installed that refuse this many pixels (they work at a small size); or
/// some installed that start at no size (a driver that is not there).
fn why_none(gst: &Gst, more: &More, formats: Formats, width: u32, height: u32) -> String {
    let mut installed: Vec<Way> = ways(formats).into_iter().filter(|w| exists(gst, &w.encoder)).collect();
    installed.dedup_by(|a, b| a.encoder == b.encoder);
    let small = installed.iter().any(|w| works(gst, more, w, 640, 480));
    why_words(&installed.iter().map(|w| w.encoder.as_str()).collect::<Vec<_>>(), small, width, height)
}

/// The words for [`why_none`]: the encoders installed, whether any works
/// at a small size.
fn why_words(installed: &[&str], small: bool, width: u32, height: u32) -> String {
    match (installed, small) {
        ([], _) => "no video encoder is installed (GStreamer's openh264 or x264, in gst-plugins-bad1 and \
                     gst-plugins-ugly1, or a graphics chip's through VA-API)"
            .into(),
        (names, true) => {
            format!("{width} x {height} pixels is more than this computer's encoders take ({})", names.join(", "))
        }
        (names, false) => format!(
            "this computer's encoders ({}) would not start: is the graphics chip's VA-API driver installed?",
            names.join(", ")
        ),
    }
}

/// The first way that works for these formats and this size.
fn choose(gst: &Gst, more: &More, formats: Formats, width: u32, height: u32) -> Option<Way> {
    ways(formats).into_iter().find(|w| works(gst, more, w, width, height))
}

impl Recording {
    fn start(
        gst: &'static Gst,
        more: &'static More,
        width: u32,
        height: u32,
        formats: Formats,
        sound: Sound,
    ) -> Result<(Recording, Way, Offer), String> {
        if width == 0 || height == 0 || width > 16384 || height > 16384 || width % 2 == 1 || height % 2 == 1 {
            return Err(format!("{width} x {height} pixels cannot be recorded"));
        }
        let Some(mut way) = choose(gst, more, formats, width, height) else {
            return Err(why_none(gst, more, formats, width, height));
        };
        // On the graphics chip with a postproc: the conversion is the
        // chip's too, and GPU buffers can be offered (step 3).
        let offer = match GPU_CALLS.get() {
            Some(Some(calls)) if way.hardware => gpu::offer(gst, calls, &way.encoder),
            _ => None,
        };
        if let Some((_, pp)) = &offer {
            way.before = Box::leak(format!("{pp} ! video/x-raw(memory:VAMemory),format=NV12").into_boxed_str());
        }
        // With sound if it can be had; else the pictures alone, and the
        // server told what was missing (it says so, and records on).
        let sources = sound_sources(sound, std::env::var_os("VERGENCE_RECORD_TEST_SOUND").is_some());
        let mut built = None;
        if !sources.is_empty() {
            let encoder = sound_encoders(way.extension).iter().copied().find(|e| exists(gst, e));
            match encoder {
                None => tell(Told::Missing("a sound encoder (GStreamer's fdk-aac, faac or Opus)".into())),
                Some(encoder) => {
                    let audio = Audio { sources: sources.clone(), encoder };
                    match build(gst, more, &way, width, height, Some(FILE_FD), Some(&audio)) {
                        Ok(b) => built = Some(b),
                        Err(why) => tell(Told::Missing(format!("the sound ({why})"))),
                    }
                }
            }
        }
        let with_sound = built.is_some();
        let (pipeline, src) = match built {
            Some(b) => b,
            None => build(gst, more, &way, width, height, Some(FILE_FD), None)?,
        };
        let mut snd = Vec::new();
        if with_sound {
            for i in 0..sources.len() {
                let name = c(&format!("snd{i}"));
                // SAFETY: a live pipeline and a C string; kept until the end.
                let e = unsafe { (gst.core.gst_bin_get_by_name)(pipeline, name.as_ptr()) };
                if !e.is_null() {
                    snd.push(e);
                }
            }
        }
        Ok((
            Recording { gst, more, pipeline, src, frames: None, size: (width, height), last: None, sound: snd },
            way,
            offer,
        ))
    }

    fn frame(&mut self, slot: u8, ns: u64) -> Result<(), String> {
        if slot as usize >= proto::MAX_BUFFERS {
            return Err(format!("no slot {slot}"));
        }
        if self.last.is_some_and(|l| ns <= l) {
            return Err("a picture's time went back".into());
        }
        {
            let mut s = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            s.released[slot as usize] = false;
            s.told[slot as usize] = false;
            s.newest = Some(slot);
            tell_free(&mut s);
        }
        self.last = Some(ns);
        if let Some(ring) = RING.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let Some(b) = ring.buffer(slot as usize, ns, Some(released_ring)) else {
                // No buffer was made for the slot (none so numbered in the
                // ring): it is free again, not held for a release never coming.
                // SAFETY: the bookkeeping released_ring would do.
                unsafe { released(slot as usize as *mut c_void) };
                return Err(format!("no ring buffer {slot}"));
            };
            // SAFETY: a live appsrc; push takes the buffer (its weak
            // reference tells the release, pushed or not).
            let pushed = unsafe { (self.more.gst_app_src_push_buffer)(self.src, b) } == gst::FLOW_OK;
            return if pushed { Ok(()) } else { Err("the encoder took no more pictures".into()) };
        }
        if self.frames.is_none() {
            self.frames = Some(Frames::map(self.size.0, self.size.1)?);
        }
        let Some(frames) = self.frames.as_ref() else { return Err("no pictures".into()) };
        // The shared pictures are SLOTS long, fewer than a ring may have.
        if slot >= proto::SLOTS {
            return Err(format!("no shared slot {slot}"));
        }
        if !push(self.more, self.src, frames.slot(slot), frames.slot_len, ns, Some(slot)) {
            return Err("the encoder took no more pictures".into());
        }
        Ok(())
    }

    /// The end: the newest picture again at `ns` (so it lasts until then),
    /// the stream ended, the file written whole.
    fn stop(self, ns: u64) -> Result<u64, String> {
        let newest = SLOTS.lock().unwrap_or_else(|e| e.into_inner()).newest;
        // Given again one picture's time before the end: the muxer lets
        // the last picture last a picture's time (the caps' 60 a second),
        // so the file ends at the end's time.
        if let (Some(slot), Some(last)) = (newest, self.last)
            && ns.saturating_sub(PICTURE_NS) > last
        {
            // The slot is still ours (the newest is never said taken).
            let at = ns - PICTURE_NS;
            if let Some(ring) = RING.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                if let Some(b) = ring.buffer(slot as usize, at, None) {
                    // SAFETY: a live appsrc; push takes the buffer.
                    unsafe { (self.more.gst_app_src_push_buffer)(self.src, b) };
                }
            } else if let Some(frames) = self.frames.as_ref() {
                push(self.more, self.src, frames.slot(slot), frames.slot_len, at, None);
            }
        }
        // SAFETY: a live appsrc, then its pipeline.
        if unsafe { (self.more.gst_app_src_end_of_stream)(self.src) } != gst::FLOW_OK {
            return Err("the stream could not be ended".into());
        }
        // The sound's sources end too (a live source runs until told).
        for &s in &self.sound {
            // SAFETY: a live element; send_event takes the event's reference.
            unsafe { (self.more.gst_element_send_event)(s, (self.more.gst_event_new_eos)()) };
        }
        let r = wait_end(self.gst, self.more, self.pipeline, END_WAIT_NS);
        unsafe {
            (self.gst.core.gst_element_set_state)(self.pipeline, gst::STATE_NULL);
        }
        r?;
        // The file's size, by its descriptor.
        // SAFETY: descriptor 3 is the file; ManuallyDrop leaves it open.
        let file = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(FILE_FD) });
        Ok(file.metadata().map(|m| m.len()).unwrap_or(0))
    }
}

/// `--which`: what each choice of formats would use here, at 1920 x 1080.
fn which(gst: &Gst, more: &More) {
    for (word, formats) in [("best", Formats::Best), ("compatible", Formats::Compatible)] {
        match choose(gst, more, formats, 1920, 1080) {
            Some(w) => println!(
                "{word} {} {} {} {}",
                w.encoder,
                w.codec,
                if w.hardware { "hardware" } else { "software" },
                w.extension
            ),
            None => println!("{word} none"),
        }
    }
}

/// `--fit W H best|compatible`: whether a recording of W x H pixels can go
/// at that size whole: "full <encoder>" when the way chosen for it runs on
/// the graphics chip, else "capped" (the server then records at most
/// H.264's size, its drm::record_px: a software encoder could not keep up
/// with a screen that large, nor do H.264's take it). The server asks once a
/// screen and remembers.
fn fit(gst: &Gst, more: &More, width: u32, height: u32, formats: Formats) {
    match fit_way(width, height, |w, h| choose(gst, more, formats, w, h)) {
        Some(way) => println!("full {}", way.encoder),
        None => println!("capped"),
    }
}

/// The way for a whole W x H, if it is on the graphics chip.
fn fit_way(width: u32, height: u32, choose: impl Fn(u32, u32) -> Option<Way>) -> Option<Way> {
    if width == 0 || height == 0 || width % 2 == 1 || height % 2 == 1 {
        return None;
    }
    choose(width, height).filter(|w| w.hardware)
}

/// The ring, on a thread: received from descriptor 5, imported, the
/// appsrc's caps turned to it, then Imported told. The server sends no
/// picture before it hears, so the frames that follow find the ring.
fn await_ring(gst: &'static Gst, more: &'static More, postproc: String, offered: Vec<(u32, u64)>, src: usize) {
    std::thread::spawn(move || {
        let Some(Some(calls)) = GPU_CALLS.get() else { return };
        let got = match gpu::receive() {
            Ok(None) => return,
            Ok(Some(r)) => r,
            Err(why) => return tell(Told::Imported(Err(why))),
        };
        let (ring, fds) = got;
        if let Err(why) = gpu::in_offer(&ring, &offered) {
            return tell(Told::Imported(Err(why)));
        }
        match gpu::Ring::import(gst, more, calls, &postproc, ring, fds) {
            Ok(r) => {
                let caps_text = c(&r.caps);
                let key = c("caps");
                // SAFETY: the live appsrc; the caps made here, unreferenced
                // once set (the element keeps its own).
                unsafe {
                    let caps = (gst.core.gst_caps_from_string)(caps_text.as_ptr());
                    (gst.core.g_object_set)(src as P, key.as_ptr(), caps, std::ptr::null::<std::ffi::c_char>());
                    (gst.core.gst_mini_object_unref)(caps);
                }
                *RING.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                tell(Told::Imported(Ok(())));
            }
            Err(why) => tell(Told::Imported(Err(why))),
        }
    });
}

fn run(gst: &'static Gst, more: &'static More) -> Result<(), String> {
    let mut input = std::io::stdin().lock();
    let mut recording: Option<Recording> = None;
    loop {
        let Some((kind, body)) = proto::read_frame(&mut input).map_err(|e| e.to_string())? else {
            // The server went: nothing more will be asked.
            return Ok(());
        };
        let Some(ask) = Ask::decode(kind, &body) else { return Err(format!("not understood: kind {kind}")) };
        match ask {
            Ask::Start { width, height, formats, sound, .. } => {
                if recording.is_some() {
                    return Err("started twice".into());
                }
                let (r, way, offer) = Recording::start(gst, more, width, height, formats, sound)?;
                // Offered only where the server gave the ring's socket.
                let offer = offer.filter(|_| gpu::ring_fd_open());
                tell(Told::Ready {
                    encoder: way.encoder.clone(),
                    codec: way.codec.into(),
                    hardware: way.hardware,
                    extension: way.extension.into(),
                    gpu: offer.as_ref().map(|(g, _)| g.clone()),
                });
                if let Some((gpu, pp)) = offer {
                    await_ring(gst, more, pp, gpu.formats, r.src as usize);
                }
                recording = Some(r);
            }
            Ask::Frame { slot, ns } => recording.as_mut().ok_or("a picture before the start")?.frame(slot, ns)?,
            Ask::Stop { ns } => {
                let r = recording.take().ok_or("stopped before the start")?;
                let bytes = r.stop(ns)?;
                tell(Told::Done { ns, bytes });
                return Ok(());
            }
            Ask::Quit => return Ok(()),
        }
    }
}

fn main() -> std::process::ExitCode {
    // The ring's socket set aside before anything opens a descriptor that
    // could be taken for it.
    gpu::claim_ring_fd();
    // GStreamer started, and the graphics chip's encoders found, before the
    // person's files are shut off: still one thread (confine::files checks),
    // so every thread GStreamer starts later inherits it.
    let gst = match Gst::load() {
        Ok(g) => &*Box::leak(Box::new(g)),
        Err(why) => {
            tell(Told::Missing(why));
            return std::process::ExitCode::from(2);
        }
    };
    gst.load_plugins(&["va"]);
    let files = match confine::files() {
        Ok(f) => f,
        Err(why) => {
            tell(Told::Failed(why));
            return std::process::ExitCode::from(3);
        }
    };
    if files == confine::Files::None && cfg!(target_os = "linux") {
        eprintln!("vergence-record: this kernel has no Landlock: the helper can still open files");
    }
    let more = match More::find() {
        Ok(m) => &*Box::leak(Box::new(m)),
        Err(why) => {
            tell(Told::Missing(why));
            return std::process::ExitCode::from(2);
        }
    };
    // The allocators and video libraries, for GPU buffers (none: shared
    // memory only).
    let _ = GPU_CALLS.set(gpu::Calls::find().ok());
    // GStreamer has started: from here no network and no other program.
    if let Err(why) = confine::calls() {
        tell(Told::Failed(why));
        return std::process::ExitCode::from(3);
    }
    if std::env::args().any(|a| a == "--which") {
        which(gst, more);
        return std::process::ExitCode::SUCCESS;
    }
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, w, h, formats] = &args[..]
        && flag == "--fit"
    {
        let formats = if formats == "compatible" { Formats::Compatible } else { Formats::Best };
        match (w.parse(), h.parse()) {
            (Ok(w), Ok(h)) => fit(gst, more, w, h, formats),
            _ => println!("capped"),
        }
        return std::process::ExitCode::SUCCESS;
    }
    match run(gst, more) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            tell(Told::Failed(why));
            std::process::ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_tries_hevc_then_vp9_then_h264_compatible_only_h264() {
        let best = ways(Formats::Best);
        assert_eq!(best[0].encoder, "vah265lpenc");
        let first = |codec: &str| best.iter().position(|w| w.codec == codec).unwrap();
        assert!(first("HEVC") < first("VP9") && first("VP9") < first("H.264"));
        assert_eq!(best.last().unwrap().encoder, "x264enc");
        let compatible = ways(Formats::Compatible);
        assert!(compatible.iter().all(|w| w.codec == "H.264" && w.extension == "mp4"));
        assert_eq!(compatible[0].encoder, "vah264lpenc");
        assert!(compatible.iter().any(|w| w.encoder == "varenderD129h264lpenc"), "another device's encoder");
        assert!(best.iter().filter(|w| w.codec == "VP9").all(|w| w.extension == "webm" && w.parse.is_empty()));
    }

    #[test]
    fn each_chip_encoder_is_asked_for_constant_quality_then_tried_without() {
        let best = ways(Formats::Best);
        for (i, w) in best.iter().enumerate().filter(|(_, w)| w.hardware && w.codec != "VP9") {
            let other = if w.settings.starts_with("rate-control=cqp ") { &best[i + 1] } else { &best[i - 1] };
            assert_eq!(other.encoder, w.encoder, "the two tries of one encoder side by side");
            assert_ne!(other.settings.starts_with("rate-control=cqp "), w.settings.starts_with("rate-control=cqp "));
            assert!(w.settings.contains("qpi=24 qpp=26"));
        }
        assert!(best[0].settings.starts_with("rate-control=cqp "), "constant quality first");
    }

    #[test]
    fn the_pipeline_reads_the_servers_pictures_and_writes_the_given_file() {
        let w = &ways(Formats::Compatible)[0];
        let d = description(w, 2560, 1600, Some(3), None);
        assert!(d.starts_with("appsrc name=src"));
        assert!(d.contains("format=BGRx,width=2560,height=1600"), "XRGB8888 in memory is BGRx");
        assert!(d.contains("vah264lpenc rate-control=cqp qpi=24"));
        assert!(d.ends_with("mp4mux name=mux ! fdsink name=sink fd=3"));
        assert!(description(w, 64, 64, None, None).ends_with("fakesink name=sink"));
    }

    #[test]
    fn sound_comes_from_one_source_or_two_mixed_into_the_same_file() {
        let w = &ways(Formats::Compatible)[0];
        let one = Audio { sources: sound_sources(Sound::Computer, false), encoder: "fdkaacenc" };
        let d = description(w, 640, 400, Some(3), Some(&one));
        assert!(d.contains(" pulsesrc device=@DEFAULT_MONITOR@ name=snd0 ! queue ! audioconvert"));
        assert!(d.ends_with("! fdkaacenc ! mux."));
        assert!(!d.contains("audiomixer"));
        let two = Audio { sources: sound_sources(Sound::Both, false), encoder: "opusenc" };
        let d = description(w, 640, 400, Some(3), Some(&two));
        assert!(d.contains("audiomixer name=mix ! audioconvert ! opusenc ! mux."));
        assert!(d.contains("name=snd0 ! queue") && d.contains("pulsesrc name=snd1 ! queue"));
        assert_eq!(d.matches("! mix.").count(), 2);
        assert!(sound_sources(Sound::None, false).is_empty());
        assert!(
            sound_sources(Sound::Microphone, true)[0].starts_with("audiotestsrc"),
            "tones, never a microphone, in tests"
        );
        assert_eq!(sound_encoders("webm"), ["opusenc"]);
        assert_eq!(sound_encoders("mp4")[0], "fdkaacenc");
    }

    #[test]
    fn no_encoder_is_said_as_what_it_is() {
        assert!(why_words(&[], false, 5120, 2880).starts_with("no video encoder is installed"));
        // One sentence, its source line broken with a backslash: no run of spaces in it.
        assert!(!why_words(&[], false, 5120, 2880).contains("  "));
        assert_eq!(
            why_words(&["vah264lpenc", "openh264enc"], true, 5120, 2880),
            "5120 x 2880 pixels is more than this computer's encoders take (vah264lpenc, openh264enc)"
        );
        assert!(why_words(&["vah264enc"], false, 1920, 1080).contains("would not start"));
    }

    #[test]
    fn a_whole_size_only_on_the_graphics_chip() {
        let hw = ways(Formats::Best)[0].clone();
        let soft = ways(Formats::Compatible).into_iter().find(|w| !w.hardware).unwrap();
        assert_eq!(fit_way(5120, 2880, |_, _| Some(hw.clone())), Some(hw.clone()));
        assert_eq!(fit_way(5120, 2880, |_, _| Some(soft.clone())), None, "software at 5K: capped");
        assert_eq!(fit_way(5120, 2880, |_, _| None), None);
        assert_eq!(fit_way(5121, 2880, |_, _| Some(hw.clone())), None, "odd sides are never whole");
    }

    #[test]
    fn a_slot_is_free_once_let_go_and_no_longer_the_newest() {
        // Slots 2 and 3 still held by the encoder.
        // The slots past four (a ring of up to eight) are told already.
        let mut s = Slots {
            released: [false, true, false, false, true, true, true, true],
            newest: Some(0),
            told: [false, false, false, false, true, true, true, true],
        };
        tell_free(&mut s);
        assert_eq!(s.told[..4], [false, true, false, false], "slot 1 was let go and is not the newest");
        s.newest = Some(1);
        s.told[1] = false;
        s.released[1] = false;
        s.released[3] = true;
        tell_free(&mut s);
        assert_eq!(s.told[..4], [false, false, false, true], "slot 3 let go; 0 not yet; 1 the newest");
    }
}
