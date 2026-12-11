//! What plays a file: Hymie for the sound formats it decodes (ours, and
//! gapless from one file to the next), vergence-play's helper for video and
//! every other sound. Both are asked the same way and tell the same
//! [`State`], so the window does not care which it has.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vergence_play::listen::{self, Listen};
use vergence_play::{Ask, State, Video};
use vergence_scene::Image;

pub enum Engine {
    Helper(Video),
    Hymie(Listen),
}

impl Engine {
    /// Opens `path`, paused at its start; `wake` is called (from another
    /// thread) whenever there is something new to see.
    pub fn open(path: &Path, wake: impl Fn() + Send + Sync + 'static) -> Result<Engine, String> {
        if vergence_play::hymie_plays(Some(vergence_types::of_file(path))) {
            Ok(Engine::Hymie(Listen::start(path.to_path_buf(), 0, Some(Arc::new(wake)))))
        } else {
            Video::open(path, wake).map(Engine::Helper)
        }
    }

    pub fn ask(&mut self, a: Ask) {
        match self {
            Engine::Helper(v) => v.ask(a),
            Engine::Hymie(l) => {
                let rate = l.state.lock().unwrap_or_else(|e| e.into_inner()).info.as_ref().map_or(0, |i| i.rate);
                match a {
                    Ask::Play => l.ask(listen::Ask::Play),
                    Ask::Pause => l.ask(listen::Ask::Pause),
                    Ask::Seek { ns, .. } if rate > 0 => {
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
            Engine::Helper(_) => (0, None),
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
            Engine::Helper(_) => None,
            Engine::Hymie(l) => l.state.lock().unwrap_or_else(|e| e.into_inner()).cover.clone(),
        }
    }

    /// What is known of the file and the playing now.
    pub fn now(&self) -> State {
        match self {
            Engine::Helper(v) => v.state().clone(),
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
