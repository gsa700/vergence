//! What plays a file: Hymie for the sound formats it decodes (ours, and
//! gapless from one file to the next), vergence-play's helper for video and
//! every other sound. Both are asked the same way and tell the same
//! [`State`], so the window does not care which it has.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vergence_play::listen::{self, Listen};
use vergence_play::{Ask, State, Video};
use vergence_scene::Image;

pub enum Engine {
    /// The helper, and the file's cover once the picture helper has decoded
    /// it (the playing helper tells its bytes, as the file keeps them).
    Helper(Video, Cover),
    Hymie(Listen),
}

/// A cover decoded on a thread of its own, for the window to show.
type Cover = Arc<Mutex<Option<Arc<Image>>>>;

/// How many slices a sound's waveform is drawn in.
pub const SLICES: u32 = 1000;

/// The side a cover is decoded to at least, as Hymie's are.
const COVER_PX: u32 = 600;

/// A cover's bytes decoded by the picture helper (never here): written to
/// a file of the person's alone in the runtime directory, which the helper
/// is given, and removed again.
fn decode_cover(bytes: Vec<u8>, into: Cover, wake: Arc<dyn Fn() + Send + Sync>) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|d| d.is_absolute()) else { return };
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = dir.join(format!("vergence-player-cover-{}-{n}", std::process::id()));
    std::thread::spawn(move || {
        if vergence_config::write_private(&file, &bytes).is_ok()
            && let Ok(p) = vergence_decode::decode_file(&file, Some((COVER_PX, COVER_PX)))
            && let Some(f) = p.frames.into_iter().next()
        {
            *into.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(Arc::new(Image { width: p.width, height: p.height, rgba: f.rgba }));
            wake();
        }
        let _ = std::fs::remove_file(&file);
    });
}

impl Engine {
    /// Opens `path`, paused at its start; `wake` is called (from another
    /// thread) whenever there is something new to see.
    pub fn open(path: &Path, wake: impl Fn() + Send + Sync + 'static) -> Result<Engine, String> {
        if vergence_play::hymie_plays(Some(vergence_types::of_file(path))) {
            Ok(Engine::Hymie(Listen::start(path.to_path_buf(), SLICES, Some(Arc::new(wake)), "Media Player")))
        } else {
            Ok(Engine::Helper(Video::open(path, wake)?, Cover::default()))
        }
    }

    pub fn ask(&mut self, a: Ask) {
        match self {
            Engine::Helper(v, _) => v.ask(a),
            Engine::Hymie(l) => {
                let rate = l.state.lock().unwrap_or_else(|e| e.into_inner()).info.as_ref().map_or(0, |i| i.rate);
                match a {
                    Ask::Play => l.ask(listen::Ask::Play),
                    Ask::Pause => l.ask(listen::Ask::Pause),
                    // Only where the slider is let go: sound has no picture to
                    // show on the way, and each place gone to while dragging
                    // would be heard for a moment (a press, which asks twice,
                    // began twice).
                    Ask::Seek { ns, exact: true } if rate > 0 => {
                        l.ask(listen::Ask::Seek((ns as u128 * rate as u128 / 1_000_000_000) as u64))
                    }
                    Ask::Volume(v) => l.ask(listen::Ask::Volume(v)),
                    Ask::Mute(on) => l.ask(listen::Ask::Mute(on)),
                    // No pictures to join; the worker goes when it is dropped.
                    Ask::Seek { .. } | Ask::Join(_) | Ask::Subtitles(_) | Ask::Quit => {}
                }
            }
        }
    }

    /// The file to play when this one ends, without a gap, where the engine
    /// can (Hymie, into a file Hymie plays); otherwise the window opens the
    /// next when this one has ended.
    pub fn follow(&mut self, next: Option<&Path>) {
        if let Engine::Hymie(l) = self {
            let next = next.filter(|p| vergence_play::hymie_plays(Some(vergence_types::of_file(p))));
            l.ask(listen::Ask::Next(next.map(Path::to_path_buf)));
        }
    }

    /// How many files have followed the one opened, and the one playing now.
    pub fn followed(&self) -> (u64, Option<PathBuf>) {
        match self {
            Engine::Helper(..) => (0, None),
            Engine::Hymie(l) => {
                let s = l.state.lock().unwrap_or_else(|e| e.into_inner());
                (s.followed, Some(s.path.clone()))
            }
        }
    }

    /// The cover, where the engine has decoded one (Hymie's: the file's own
    /// or the album's beside it).
    pub fn cover(&self) -> Option<Arc<Image>> {
        match self {
            Engine::Helper(_, cover) => cover.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            Engine::Hymie(l) => l.state.lock().unwrap_or_else(|e| e.into_inner()).cover.clone(),
        }
    }

    /// Whether the sound has a waveform (here, or coming), and how much of it
    /// is here. Hymie's sounds do; GStreamer's helper draws none.
    pub fn waved(&self) -> Option<usize> {
        let Engine::Hymie(l) = self else { return None };
        let s = l.state.lock().unwrap_or_else(|e| e.into_inner());
        s.waved.then_some(s.peaks.len())
    }

    /// The waveform so far, and whether the sound is stereo.
    pub fn wave(&self) -> Option<(Vec<vergence_widgets::waveform::Slice>, bool)> {
        let Engine::Hymie(l) = self else { return None };
        let s = l.state.lock().unwrap_or_else(|e| e.into_inner());
        s.waved.then(|| (s.peaks.clone(), s.info.as_ref().is_some_and(|i| i.channels >= 2)))
    }

    /// A cover the helper told the bytes of is decoded (once), `wake` called
    /// when its picture is there.
    pub fn decode_cover(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        if let Engine::Helper(v, cover) = self
            && let Some(bytes) = v.state().cover.take()
        {
            decode_cover(bytes, cover.clone(), Arc::new(wake));
        }
    }

    /// Whether what failed can be asked to play and seek again: Hymie's worker
    /// can once the file is open, the playing helper is finished by an error.
    pub fn goes_on(&self, state: &State) -> bool {
        matches!(self, Engine::Hymie(_)) && state.ready && state.failed.is_some()
    }

    /// What is known of the file and the playing now.
    pub fn now(&self) -> State {
        match self {
            Engine::Helper(v, _) => v.state().clone(),
            Engine::Hymie(l) => {
                let s = l.state.lock().unwrap_or_else(|e| e.into_inner());
                let ns = |frames: u64, rate: u32| (frames as u128 * 1_000_000_000 / rate.max(1) as u128) as u64;
                let mut out = State { playing: s.playing, ended: s.ended, failed: s.error.clone(), ..State::default() };
                if let Some(i) = &s.info {
                    out.ready = true;
                    out.seekable = true;
                    out.duration = Some(ns(i.frames, i.rate));
                    out.at = ns(s.at, i.rate);
                    out.title = i.title.clone().unwrap_or_default();
                    out.artist = i.artist.clone().unwrap_or_default();
                    out.album = i.album.clone().unwrap_or_default();
                }
                out
            }
        }
    }
}
