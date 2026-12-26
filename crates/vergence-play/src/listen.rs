//! A sound file played through Hymie (first written for the preview,
//! preview milestone 1, step 6): Hymie's helper (vergence-hymie, confined)
//! parses and decodes it; this worker asks it for the file's facts, tags and
//! cover, then the waveform a piece at a time (when one is wanted), and
//! plays it to the default output through vergence-sound when asked, the
//! samples converted to the output's rate and channels. The window reads the
//! shared [`State`] and adds [`Ask`]s; the worker wakes it as things come.
//!
//! A file to follow ([`Ask::Next`]) is opened while this one plays and
//! begins on the very sample after its last, into the same output: albums
//! cut into tracks play through without a gap.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use vergence_hymie::Peak;
use vergence_hymie::helper::{Info, Sound};
use vergence_scene::Image;

/// How the worker gets the window's attention.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What the window asks of the worker.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Play,
    Pause,
    /// Play from this frame (the waveform clicked).
    Seek(u64),
    /// How loud, 0 to 1 (the samples scaled), and silent or not.
    Volume(f32),
    Mute(bool),
    /// The file to play when this one ends, without a gap; None: stop at the end.
    Next(Option<PathBuf>),
    Stop,
}

#[derive(Default)]
pub struct State {
    pub info: Option<Info>,
    pub cover: Option<Arc<Image>>,
    /// The waveform so far, of `slices` slices.
    pub peaks: Vec<Peak>,
    /// A waveform is here or coming: one was asked for, the file is no
    /// longer than [`WAVE_MOST`], and drawing it has not failed.
    pub waved: bool,
    pub error: Option<String>,
    /// The frame playing (the cursor), and whether it plays.
    pub at: u64,
    pub playing: bool,
    /// The end was reached (until it is played or sought again).
    pub ended: bool,
    /// The file playing: the one started with, or one that followed it; and
    /// how many have followed.
    pub path: PathBuf,
    pub followed: u64,
    asks: Vec<Ask>,
}

/// The longest file, in seconds, whose waveform is drawn. It takes decoding the
/// file a second time, and the helper's processor time is limited: a longer
/// one (an audiobook) keeps all of it for the playing.
const WAVE_MOST: u64 = 4 * 3600;

/// How long the waveform may take between two pieces of sound: well inside
/// what the output buffers (vergence-sound's BUFFER, a fifth of a second).
const WAVE_TURN: Duration = Duration::from_millis(40);

/// Whether a waveform of `slices` is drawn for this file.
fn wave_wanted(slices: u32, info: &Info) -> bool {
    slices > 0 && info.frames <= WAVE_MOST * info.rate.max(1) as u64
}

/// Opens the output: at this rate and with this many channels, if it takes them.
pub type Output = Box<dyn Fn(u32, u32) -> std::io::Result<Box<dyn vergence_sound::Stream>> + Send>;

/// The worker for one file: dropped, it stops (and the helper with it).
pub struct Listen {
    pub state: Arc<Mutex<State>>,
    nudge: Arc<Condvar>,
}

impl Drop for Listen {
    fn drop(&mut self) {
        self.ask(Ask::Stop);
    }
}

impl Listen {
    /// Starts the worker for `path`, paused at its start. `slices`: how
    /// many slices of waveform to draw (0: none). `name`: what the sound
    /// server lists the playing as ("Media Player").
    pub fn start(path: PathBuf, slices: u32, waker: Option<Wake>, name: &'static str) -> Listen {
        Listen::start_on(path, slices, waker, Box::new(move |rate, ch| vergence_sound::named_stream(rate, ch, name)))
    }

    /// As [`Listen::start`], played to the output `output` opens.
    pub fn start_on(path: PathBuf, slices: u32, waker: Option<Wake>, output: Output) -> Listen {
        let state: Arc<Mutex<State>> = Arc::default();
        state.lock().unwrap_or_else(|e| e.into_inner()).path = path.clone();
        let nudge = Arc::new(Condvar::new());
        let (s, n) = (state.clone(), nudge.clone());
        std::thread::spawn(move || work(path, slices, s, n, waker, output));
        Listen { state, nudge }
    }

    pub fn ask(&self, a: Ask) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).asks.push(a);
        self.nudge.notify_all();
    }
}

/// The file's facts, tags and cover into the state (the cover its own, or
/// the album's beside it), the window woken as each comes.
fn announce(sound: &mut Sound, path: &std::path::Path, state: &Mutex<State>, wake: &dyn Fn()) {
    {
        let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
        s.cover = sound.info.cover.take().map(|(w, h, rgba)| Arc::new(Image { width: w, height: h, rgba }));
        s.info = Some(sound.info.clone());
    }
    wake();
    // No picture in the file: the album's beside it (Deadwax never embeds;
    // AlbumWall looks the same way), decoded by the picture helper.
    if state.lock().unwrap_or_else(|e| e.into_inner()).cover.is_none()
        && let Some(side) = path.parent().and_then(sidecar)
        && let Ok(p) = vergence_decode::decode_file(
            &side,
            Some((vergence_hymie::helper::COVER_PX, vergence_hymie::helper::COVER_PX)),
        )
        && let Some(f) = p.frames.into_iter().next()
    {
        state.lock().unwrap_or_else(|e| e.into_inner()).cover =
            Some(Arc::new(Image { width: p.width, height: p.height, rgba: f.rgba }));
        wake();
    }
}

fn work(
    path: PathBuf,
    slices: u32,
    state: Arc<Mutex<State>>,
    nudge: Arc<Condvar>,
    waker: Option<Wake>,
    output: Output,
) {
    let wake = || {
        if let Some(w) = &waker {
            w();
        }
    };
    let mut sound = match Sound::open(&path) {
        Ok(s) => s,
        Err(e) => {
            state.lock().unwrap_or_else(|e| e.into_inner()).error = Some(e.to_string());
            return wake();
        }
    };
    announce(&mut sound, &path, &state, &wake);
    let mut info = sound.info.clone();
    let mut out: Option<(Box<dyn vergence_sound::Stream>, Resample)> = None;
    // No waveform wanted: as if it were whole.
    let mut whole = !wave_wanted(slices, &info);
    state.lock().unwrap_or_else(|e| e.into_inner()).waved = !whole;
    let mut since_wake = 0u64;
    let (mut volume, mut muted) = (1.0f32, false);
    // Output frames still to be faded in after a jump: the sound at the new
    // place does not begin where the old one left off, and begun at full
    // level it clicks.
    let mut fade: Option<(u32, u32)> = None;
    // What the output has taken since it last failed. One that fails is opened
    // again (the sound server was started again); one that fails before it has
    // taken a second of sound is no output, and tried without end it would run
    // through the file unheard.
    let mut taken = u64::MAX;
    // The file to follow: asked for, and opened ahead once this one plays.
    let mut next_path: Option<PathBuf> = None;
    let mut next: Option<(PathBuf, Sound)> = None;
    loop {
        let (asks, playing) = {
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            (std::mem::take(&mut s.asks), s.playing)
        };
        let mut playing = playing;
        // A slider dragged asks for many places at once: only the last is gone to.
        let last_seek = asks.iter().rposition(|a| matches!(a, Ask::Seek(_)));
        for (i, a) in asks.into_iter().enumerate() {
            if matches!(a, Ask::Seek(_)) && Some(i) != last_seek {
                continue;
            }
            match a {
                Ask::Stop => return,
                Ask::Pause => {
                    playing = false;
                    out = None;
                }
                Ask::Play => {
                    // At the end, Play starts again from the top.
                    let at = state.lock().unwrap_or_else(|e| e.into_inner()).at;
                    if at >= info.frames {
                        let _ = sound.seek(0);
                        state.lock().unwrap_or_else(|e| e.into_inner()).at = 0;
                    }
                    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                    s.ended = false;
                    // Tried again: what stopped it says so itself if it still does.
                    s.error = None;
                    drop(s);
                    taken = u64::MAX;
                    playing = true;
                }
                Ask::Seek(f) => {
                    let f = f.min(info.frames);
                    if sound.seek(f).is_ok() {
                        // What was written and not yet heard is the old
                        // place's: thrown away, so the new one is heard at once.
                        if let Some((st, r)) = out.as_mut() {
                            let _ = st.flush();
                            // Nothing of the old place carried into the new.
                            *r = Resample::new(info.rate, info.channels as usize, st.rate(), st.channels() as usize);
                            let ramp = (st.rate() / 100).max(1);
                            fade = Some((0, ramp));
                        }
                        let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                        s.at = f;
                        s.ended = false;
                        s.error = None;
                        drop(s);
                        // Told at once, paused or not: the window shows the new place.
                        wake();
                    }
                }
                Ask::Volume(v) => volume = v.clamp(0.0, 1.0),
                Ask::Mute(on) => muted = on,
                Ask::Next(p) => {
                    if next.as_ref().map(|(q, _)| q) != p.as_ref() {
                        next = None;
                    }
                    next_path = p;
                }
            }
        }
        if playing && out.is_none() {
            match output(info.rate, info.channels as u32) {
                Ok(st) => {
                    let r = Resample::new(info.rate, info.channels as usize, st.rate(), st.channels() as usize);
                    out = Some((st, r));
                }
                Err(e) => {
                    playing = false;
                    state.lock().unwrap_or_else(|e| e.into_inner()).error = Some(format!("No sound output: {e}"));
                    wake();
                }
            }
        }
        state.lock().unwrap_or_else(|e| e.into_inner()).playing = playing;
        if playing && let Some((st, r)) = out.as_mut() {
            // A tenth of a second at a time: the write waits while the output is full.
            let samples = match sound.read((info.rate / 10).max(256)) {
                Ok(s) => s,
                Err(e) => {
                    // Paused there: a damaged frame, or a helper that is gone,
                    // fails again at once, and tried again without end it
                    // would open one output after another.
                    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                    s.error = Some(e.to_string());
                    s.playing = false;
                    drop(s);
                    out = None;
                    wake();
                    continue;
                }
            };
            let frames = (samples.len() / info.channels.max(1) as usize) as u64;
            if frames == 0 {
                // The end. The file to follow begins here, into the same
                // output (opened now if there was no time to before).
                let following = next.take().or_else(|| {
                    let p = next_path.clone()?;
                    Sound::open(&p).ok().map(|s| (p, s))
                });
                next_path = None;
                if let Some((p, s)) = following {
                    sound = s;
                    info = sound.info.clone();
                    *r = Resample::new(info.rate, info.channels as usize, st.rate(), st.channels() as usize);
                    {
                        let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                        (s.at, s.peaks, s.cover, s.info) = (0, Vec::new(), None, None);
                        s.path = p.clone();
                        s.followed += 1;
                    }
                    whole = !wave_wanted(slices, &info);
                    state.lock().unwrap_or_else(|e| e.into_inner()).waved = !whole;
                    announce(&mut sound, &p, &state, &wake);
                    continue;
                }
                // Nothing follows: stopped there, Play starts again.
                out = None;
                let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                s.playing = false;
                s.ended = true;
                s.at = info.frames;
                drop(s);
                wake();
                continue;
            }
            let mut pcm = r.convert(&samples);
            // Ten milliseconds from silence to full after a jump.
            if let Some((done, ramp)) = fade {
                let ch = st.channels().max(1) as usize;
                let mut at = done;
                for frame in pcm.chunks_mut(ch) {
                    if at >= ramp {
                        break;
                    }
                    for v in frame {
                        *v = (*v as i32 * at as i32 / ramp as i32) as i16;
                    }
                    at += 1;
                }
                fade = (at < ramp).then_some((at, ramp));
            }
            if muted {
                pcm.fill(0);
            } else if volume < 1.0 {
                for v in &mut pcm {
                    *v = (*v as f32 * volume) as i16;
                }
            }
            if let Err(e) = st.write(&pcm) {
                out = None;
                // The piece it refused is played again.
                let at = state.lock().unwrap_or_else(|e| e.into_inner()).at;
                let _ = sound.seek(at);
                if taken < info.rate as u64 {
                    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                    s.error = Some(format!("No sound output: {e}"));
                    s.playing = false;
                    drop(s);
                    wake();
                }
                taken = 0;
                continue;
            }
            taken = taken.saturating_add(frames);
            state.lock().unwrap_or_else(|e| e.into_inner()).at += frames;
            // The file to follow is opened while this one plays, so it can
            // begin on the sample after the last (a file that will not open
            // is passed over: the playing stops at this one's end).
            if next.is_none()
                && let Some(p) = next_path.clone()
            {
                match Sound::open(&p) {
                    Ok(s) => next = Some((p, s)),
                    Err(_) => next_path = None,
                }
            }
            // The waveform goes on filling in while it plays, a small piece
            // between pieces of sound (otherwise it stays invisible until
            // Pause): as many as fit in WAVE_TURN.
            let turn = std::time::Instant::now();
            while !whole && turn.elapsed() < WAVE_TURN {
                whole = wave_piece(sound.peaks_step(slices, 65_536), slices, &state);
            }
            since_wake += frames;
            if since_wake >= info.rate as u64 / 10 {
                since_wake = 0;
                wake();
            }
            continue;
        }
        if !whole {
            whole = wave_piece(sound.peaks(slices), slices, &state);
            wake();
            continue;
        }
        // Nothing to do: wait to be asked.
        let s = state.lock().unwrap_or_else(|e| e.into_inner());
        if s.asks.is_empty() {
            let _ = nudge.wait_timeout(s, Duration::from_millis(500));
        }
    }
}

/// A piece of the waveform into the state; whether that was the last. One that
/// cannot be drawn is no trouble with the playing, which goes on without it
/// (a file that will not play says so itself).
fn wave_piece(piece: Result<(usize, Vec<Peak>), vergence_hymie::Error>, slices: u32, state: &Mutex<State>) -> bool {
    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
    match piece {
        // A piece can be empty before the end: too short for a whole slice of a long file.
        Ok((_, p)) => {
            s.peaks.extend(p);
            s.peaks.len() >= slices as usize
        }
        Err(_) => {
            s.peaks.clear();
            s.waved = false;
            true
        }
    }
}

/// Samples converted to the output: its channels (the first ones kept, a
/// mono source given to all, stereo mixed down for a mono output) and its
/// rate (linear between neighbors, the phase carried from one piece to the next).
struct Resample {
    from_rate: u32,
    from_ch: usize,
    to_rate: u32,
    to_ch: usize,
    /// Where the next output frame falls in the input, from the last frame of the piece before.
    phase: f64,
    last: Vec<f32>,
}

impl Resample {
    fn new(from_rate: u32, from_ch: usize, to_rate: u32, to_ch: usize) -> Resample {
        Resample {
            from_rate,
            from_ch: from_ch.max(1),
            to_rate,
            to_ch: to_ch.max(1),
            phase: 0.0,
            last: vec![0.0; from_ch.max(1)],
        }
    }

    fn channel(&self, frame: &[f32], c: usize) -> f32 {
        match (self.from_ch, self.to_ch) {
            (1, _) => frame[0],
            (_, 1) => frame.iter().take(2).sum::<f32>() / frame.len().min(2) as f32,
            _ if c < self.from_ch => frame[c],
            _ => 0.0,
        }
    }

    fn convert(&mut self, input: &[f32]) -> Vec<i16> {
        let n = input.len() / self.from_ch;
        let to_i16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let mut out = Vec::new();
        if self.from_rate == self.to_rate {
            for f in 0..n {
                let frame = &input[f * self.from_ch..(f + 1) * self.from_ch];
                for c in 0..self.to_ch {
                    out.push(to_i16(self.channel(frame, c)));
                }
            }
            return out;
        }
        let step = self.from_rate as f64 / self.to_rate as f64;
        // Input frame -1 is the last of the piece before.
        let frame_at = |i: isize, last: &[f32]| -> Vec<f32> {
            if i < 0 {
                last.to_vec()
            } else {
                input[i as usize * self.from_ch..(i as usize + 1) * self.from_ch].to_vec()
            }
        };
        let mut p = self.phase;
        while p < n as f64 - 1.0 {
            let i = p.floor() as isize;
            let t = (p - i as f64) as f32;
            let (a, b) = (frame_at(i, &self.last), frame_at(i + 1, &self.last));
            for c in 0..self.to_ch {
                out.push(to_i16(self.channel(&a, c) * (1.0 - t) + self.channel(&b, c) * t));
            }
            p += step;
        }
        self.phase = p - n as f64;
        if n > 0 {
            self.last = input[(n - 1) * self.from_ch..n * self.from_ch].to_vec();
        }
        out
    }
}

/// An album's cover beside its files, as AlbumWall finds it (LibraryScanner's
/// ArtNames): the first of these names present, whatever its case.
fn sidecar(dir: &std::path::Path) -> Option<PathBuf> {
    const NAMES: [&str; 6] = ["cover.jpg", "cover.jpeg", "cover.png", "folder.jpg", "folder.jpeg", "front.jpg"];
    let present: Vec<PathBuf> =
        std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    NAMES.iter().find_map(|n| {
        present.iter().find(|p| p.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(n))).cloned()
    })
}

#[cfg(test)]
mod tests {
    use super::Resample;

    #[test]
    fn samples_meet_the_output_rate_and_channels() {
        // The same rate: only the channels change, mono given to both.
        let mut same = Resample::new(48_000, 1, 48_000, 2);
        assert_eq!(same.convert(&[0.5, -0.5]), vec![16384, 16384, -16384, -16384]);
        // 44.1 to 48 kHz: about 48/44.1 as many frames, across pieces.
        let mut up = Resample::new(44_100, 2, 48_000, 2);
        let piece: Vec<f32> = (0..4410 * 2).map(|i| ((i / 2) as f32 / 4410.0) * 0.5).collect();
        let total: usize = (0..10).map(|_| up.convert(&piece).len() / 2).sum();
        assert!((47_950..=48_050).contains(&total), "{total}");
        // Stereo to a mono output: the two mixed.
        let mut down = Resample::new(8000, 2, 8000, 1);
        assert_eq!(down.convert(&[1.0, 0.0]), vec![16384]);
    }
}
