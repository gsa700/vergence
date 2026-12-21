//! A program's handle on a file playing in the helper: [`Video::open`]
//! starts the helper with the file, a thread reads what it tells into the
//! shared [`State`] and wakes the window, and the program asks
//! ([`Video::ask`]). Dropped, the helper goes.

use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::proto::{self, Ask, Told};

/// What is known of the file and of the playing, as the helper told it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// The file is open and its first picture decoded.
    pub ready: bool,
    /// How long it is, in nanoseconds, when that is known.
    pub duration: Option<u64>,
    /// Its pictures' size as shown; none: sound alone.
    pub video: Option<(u32, u32)>,
    pub seekable: bool,
    /// It has subtitles: its own, or a file's beside it.
    pub subtitles: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The cover's bytes as the file keeps them, for the picture helper;
    /// taken by the program once.
    pub cover: Option<Vec<u8>>,
    /// Where it is, in nanoseconds.
    pub at: u64,
    pub playing: bool,
    /// How many pictures it has shown.
    pub pictures: u64,
    /// The end was reached (until it is played or sought again).
    pub ended: bool,
    /// The helper fills the window's region.
    pub joined: bool,
    /// Decoders the system lacks for this file, in GStreamer's words.
    pub missing: Vec<String>,
    /// Why it cannot play.
    pub failed: Option<String>,
}

impl State {
    fn told(&mut self, t: Told) {
        match t {
            Told::Info { duration, video, seekable, subtitles } => {
                self.ready = true;
                (self.duration, self.video, self.seekable, self.subtitles) = (duration, video, seekable, subtitles);
            }
            Told::Tags { title, artist, album } => (self.title, self.artist, self.album) = (title, artist, album),
            Told::Cover(bytes) => self.cover = Some(bytes),
            Told::At { ns, playing, pictures } => {
                (self.at, self.playing, self.pictures) = (ns, playing, pictures);
                if playing {
                    self.ended = false;
                }
            }
            Told::Ended => {
                self.ended = true;
                self.playing = false;
            }
            Told::Joined(ok) => self.joined = ok,
            Told::Missing(what) => {
                if !self.missing.contains(&what) {
                    self.missing.push(what);
                }
            }
            Told::Failed(why) => {
                self.failed = Some(why);
                self.playing = false;
            }
        }
    }

    /// Why it cannot play, in words for the window: the decoders the system
    /// lacks named, when that is why.
    pub fn trouble(&self) -> Option<String> {
        let why = self.failed.as_ref()?;
        if self.missing.is_empty() {
            return Some(why.clone());
        }
        Some(format!("This system has no {} installed.", self.missing.join(" and no ")))
    }
}

/// The helper: beside this program (a checkout's target/), else
/// PREFIX/libexec/vergence, else /usr/local's.
fn helper_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("vergence-play"),
        dir.parent()?.join("libexec/vergence/vergence-play"),
        PathBuf::from("/usr/local/libexec/vergence/vergence-play"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// A file playing in a helper of its own.
pub struct Video {
    pid: u32,
    to: ChildStdin,
    state: Arc<Mutex<State>>,
}

impl Drop for Video {
    fn drop(&mut self) {
        // Asked to go, so the sound output is closed properly; the helper
        // also goes when its input closes. It is not waited for here (the
        // window's thread never waits on it): the reading thread does.
        let _ = proto::write(&mut self.to, &Ask::Quit.encode());
    }
}

unsafe extern "C" {
    fn dup2(from: i32, to: i32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    fn close(fd: i32) -> i32;
}
const F_DUPFD: i32 = 0;

/// A subtitle file beside `path`, under its name: film.mkv's film.srt.
fn subtitles_beside(path: &Path) -> Option<std::fs::File> {
    ["srt", "vtt", "ass", "ssa"].iter().find_map(|ext| {
        let beside = path.with_extension(ext);
        (beside != path && beside.is_file()).then(|| std::fs::File::open(beside).ok()).flatten()
    })
}

/// The environment the playing helper is given: where things are (paths,
/// the user, the language), the Vergence bus it joins the window by, and
/// what GStreamer, the sound server and the graphics drivers are told
/// through it. Not the session's D-Bus, ssh or gpg agents, display
/// servers or anything else.
fn helper_keeps(key: &std::ffi::OsStr) -> bool {
    let Some(k) = key.to_str() else { return false };
    matches!(k, "PATH" | "HOME" | "USER" | "LOGNAME" | "LANG" | "LANGUAGE" | "TZ" | "LD_LIBRARY_PATH" | "LD_PRELOAD")
        || ["LC_", "XDG_", "VERGENCE_", "GST_", "PIPEWIRE_", "PULSE_", "LIBVA_", "MESA_", "VDPAU_", "FONTCONFIG_"]
            .iter()
            .any(|p| k.starts_with(p))
}

impl Video {
    /// Opens `path` and starts a helper playing it, paused at its start;
    /// `wake` is called (from another thread) whenever the state changed.
    pub fn open(path: &Path, wake: impl Fn() + Send + 'static) -> Result<Video, String> {
        let program =
            helper_path().ok_or("the playing helper (libexec/vergence/vergence-play) is not installed".to_string())?;
        Video::open_with(&program, path, wake)
    }

    /// As [`Video::open`], with the helper at `program`.
    pub fn open_with(program: &Path, path: &Path, wake: impl Fn() + Send + 'static) -> Result<Video, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let subtitles = subtitles_beside(path);
        let (fd, sub) = (file.as_raw_fd(), subtitles.as_ref().map(|f| f.as_raw_fd()));
        let mut command = Command::new(program);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        // Only what playing needs of the environment: a decoder gone wrong
        // finds no session bus, agent or other socket named there.
        command.env_clear().envs(std::env::vars_os().filter(|(k, _)| helper_keeps(k)));
        if sub.is_some() {
            command.arg("--subtitles");
        }
        // SAFETY: between fork and exec only fcntl, dup2 and close are
        // called, all async-signal-safe: the file becomes the helper's
        // descriptor 3 and the subtitles its 4, kept across the exec. Each
        // is first copied out of the way (10 or above), so neither lands on
        // the other.
        unsafe {
            command.pre_exec(move || {
                let high = |fd: i32| {
                    let h = fcntl(fd, F_DUPFD, 10);
                    if h < 0 { Err(std::io::Error::last_os_error()) } else { Ok(h) }
                };
                let (a, b) = (high(fd)?, sub.map(high).transpose()?);
                for (from, to) in [(Some(a), 3), (b, 4)] {
                    if let Some(from) = from {
                        if dup2(from, to) < 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        close(from);
                    }
                }
                Ok(())
            });
        }
        let mut child = command.spawn().map_err(|e| format!("the playing helper could not start: {e}"))?;
        drop(file);
        drop(subtitles);
        let (Some(to), Some(mut from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("the playing helper could not start".into());
        };
        let pid = child.id();
        let state: Arc<Mutex<State>> = Arc::default();
        let shared = state.clone();
        std::thread::spawn(move || {
            while let Ok(Some((kind, body))) = proto::read_frame(&mut from) {
                if let Some(t) = Told::decode(kind, &body) {
                    shared.lock().unwrap_or_else(|e| e.into_inner()).told(t);
                    wake();
                }
            }
            // The helper is gone (asked to, or by itself): nothing plays.
            let _ = child.wait();
            shared.lock().unwrap_or_else(|e| e.into_inner()).playing = false;
            wake();
        });
        Ok(Video { pid, to, state })
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn ask(&mut self, a: Ask) {
        if matches!(a, Ask::Play | Ask::Seek { .. }) {
            self.state().ended = false;
        }
        let _ = proto::write(&mut self.to, &a.encode());
    }

    /// The helper's process id (tests stop only what they started).
    pub fn pid(&self) -> u32 {
        self.pid
    }
}

#[cfg(test)]
mod helper_env_tests {
    use super::helper_keeps;
    use std::ffi::OsStr;

    #[test]
    fn the_helper_gets_what_playing_needs_and_no_agents() {
        for k in ["XDG_RUNTIME_DIR", "VERGENCE_BUS", "GST_DEBUG", "PIPEWIRE_RUNTIME_DIR", "LANG", "HOME"] {
            assert!(helper_keeps(OsStr::new(k)), "{k}");
        }
        for k in ["DBUS_SESSION_BUS_ADDRESS", "SSH_AUTH_SOCK", "GPG_AGENT_INFO", "DISPLAY", "WAYLAND_DISPLAY"] {
            assert!(!helper_keeps(OsStr::new(k)), "{k}");
        }
    }
}
