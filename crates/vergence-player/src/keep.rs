//! What the player keeps between runs, in ~/.local/state/vergence (owner
//! only):
//!
//! - `player-session`: its window's token (window memory puts the window
//!   back where it was) and size, one of each for videos and one for sounds,
//!   which want windows of different shapes; and, when the session ended with a file open (a
//!   logout, a restart: the program is ended from outside), that file and
//!   where it was, so it comes back paused there. A window the person
//!   closes keeps only the tokens and sizes.
//! - `player-places`: where long files were left, so one opened again is
//!   picked up there (a film, an audiobook); a file played to its end, or
//!   barely begun, has no place.

use std::path::{Path, PathBuf};

/// A file this long or longer has its place remembered: twenty minutes.
pub const LONG: u64 = 20 * 60 * 1_000_000_000;
/// A place this near either end is no place: the file starts over.
const EDGE: u64 = 30 * 1_000_000_000;
/// The most places kept: the oldest go first.
const MAX_PLACES: usize = 200;

fn state_file(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("vergence").join(name))
}

/// What the window is for: each has a size and a place of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Sound,
}

impl Kind {
    /// A file's, by its type; None for one that is neither.
    pub fn of(path: &Path) -> Option<Kind> {
        let t = vergence_types::of_file(path);
        if t.starts_with("audio/") { Some(Kind::Sound) } else { t.starts_with("video/").then_some(Kind::Video) }
    }

    /// The window's size until the person gives it another, in points.
    pub fn size(self) -> (u32, u32) {
        match self {
            Kind::Video => (960, 620),
            Kind::Sound => (720, 360),
        }
    }
}

/// The smallest window kept, the smallest the player allows.
pub const LEAST: (u32, u32) = (360, 240);

/// One kind's window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub token: String,
    /// Its size when it last was this kind's, without the room added for
    /// the queue.
    pub size: Option<(u32, u32)>,
    /// Window memory has another size under this token (the window turned to
    /// the other kind, or had room added): this one is asked for at the
    /// next start. Otherwise memory's is right, and knows each set of
    /// screens apart.
    pub ask: bool,
}

impl Place {
    fn size_text(&self, name: &str) -> String {
        let ask = if self.ask { " ask" } else { "" };
        self.size.map(|(w, h)| format!("{name} {w} {h}{ask}\n")).unwrap_or_default()
    }

    fn read_size(&mut self, text: &str) {
        let mut f = text.split_whitespace();
        let mut side =
            |least: u32| f.next().and_then(|v| v.parse::<u32>().ok()).filter(|v| (least..=16384).contains(v));
        if let (Some(w), Some(h)) = (side(LEAST.0), side(LEAST.1)) {
            self.size = Some((w, h));
            self.ask = f.next() == Some("ask");
        }
    }
}

/// Each kind's window, and the file open when the session ended with where
/// it was (nanoseconds).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub video: Place,
    pub sound: Place,
    pub file: Option<(PathBuf, u64)>,
}

impl Session {
    pub fn place(&self, kind: Kind) -> &Place {
        match kind {
            Kind::Video => &self.video,
            Kind::Sound => &self.sound,
        }
    }

    pub fn place_mut(&mut self, kind: Kind) -> &mut Place {
        match kind {
            Kind::Video => &mut self.video,
            Kind::Sound => &mut self.sound,
        }
    }

    /// "`window <token>`" and "`size <w> <h> [ask]`" for videos, "`sound`"
    /// and "`sound-size`" for sounds, then "`file <path>`" and "`at <ns>`"
    /// when a file is kept.
    pub fn text(&self) -> String {
        let token = |t: &str| t.replace(['\n', ' '], "");
        let mut s = format!("window {}\n", token(&self.video.token));
        s.push_str(&self.video.size_text("size"));
        if !self.sound.token.is_empty() {
            s.push_str(&format!("sound {}\n", token(&self.sound.token)));
        }
        s.push_str(&self.sound.size_text("sound-size"));
        if let Some((path, at)) = &self.file {
            let p = path.to_string_lossy();
            if !p.contains('\n') {
                s.push_str(&format!("file {p}\nat {at}\n"));
            }
        }
        s
    }

    pub fn parse(text: &str) -> Session {
        let mut out = Session::default();
        for line in text.lines() {
            if let Some(t) = line.strip_prefix("window ") {
                out.video.token = t.trim().to_string();
            } else if let Some(t) = line.strip_prefix("sound ") {
                out.sound.token = t.trim().to_string();
            } else if let Some(t) = line.strip_prefix("size ") {
                out.video.read_size(t);
            } else if let Some(t) = line.strip_prefix("sound-size ") {
                out.sound.read_size(t);
            } else if let Some(p) = line.strip_prefix("file ") {
                out.file = Path::new(p).is_absolute().then(|| (PathBuf::from(p), 0));
            } else if let (Some(a), Some(f)) = (line.strip_prefix("at "), out.file.as_mut()) {
                f.1 = a.trim().parse().unwrap_or(0);
            }
        }
        out
    }

    /// What was kept; a file no longer there left out.
    pub fn load() -> Session {
        let text = state_file("player-session").and_then(|p| std::fs::read_to_string(p).ok());
        let mut s = Session::parse(&text.unwrap_or_default());
        s.file = s.file.filter(|(p, _)| p.is_file());
        s
    }

    pub fn save(&self) {
        if let Some(p) = state_file("player-session") {
            let _ = vergence_config::write_private(&p, self.text().as_bytes());
        }
    }
}

/// The place worth keeping for a file `length` long left at `at`, if any.
pub fn worth_keeping(length: Option<u64>, at: u64) -> Option<u64> {
    let length = length.filter(|l| *l >= LONG)?;
    (at >= EDGE && at + EDGE <= length).then_some(at)
}

/// Where long files were left: the newest last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places(Vec<(PathBuf, u64)>);

impl Places {
    /// A line a file: "`<ns> <path>`".
    pub fn text(&self) -> String {
        self.0.iter().map(|(p, at)| format!("{at} {}\n", p.to_string_lossy())).collect()
    }

    pub fn parse(text: &str) -> Places {
        let mut out = Places::default();
        for line in text.lines() {
            if let Some((at, path)) = line.split_once(' ')
                && let Ok(at) = at.parse::<u64>()
                && Path::new(path).is_absolute()
            {
                out.set(Path::new(path), Some(at));
            }
        }
        out
    }

    pub fn load() -> Places {
        Places::parse(&state_file("player-places").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default())
    }

    pub fn save(&self) {
        if let Some(p) = state_file("player-places") {
            let _ = vergence_config::write_private(&p, self.text().as_bytes());
        }
    }

    pub fn get(&self, path: &Path) -> Option<u64> {
        self.0.iter().find(|(p, _)| p == path).map(|(_, at)| *at)
    }

    /// The file's place, or none: true if that changed what is kept.
    pub fn set(&mut self, path: &Path, at: Option<u64>) -> bool {
        if self.get(path) == at {
            return false;
        }
        self.0.retain(|(p, _)| p != path);
        if let (Some(at), false) = (at, path.to_string_lossy().contains('\n')) {
            self.0.push((path.to_path_buf(), at));
            if self.0.len() > MAX_PLACES {
                self.0.remove(0);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_comes_back_as_kept() {
        let abc = Place { token: "abc".into(), ..Default::default() };
        let film = Some(("/home/d/My Film.mkv".into(), 61_000_000_000));
        let s = Session { video: abc.clone(), file: film, ..Default::default() };
        assert_eq!(Session::parse(&s.text()), s);
        let closed = Session { video: abc.clone(), ..Default::default() };
        assert_eq!(Session::parse(&closed.text()), closed);
        // As kept before sounds had a window of their own.
        assert_eq!(Session::parse("window abc\n"), closed);
        let both = Session {
            video: Place { size: Some((960, 620)), ..abc },
            sound: Place { token: "def".into(), size: Some((700, 300)), ask: true },
            file: None,
        };
        assert_eq!(Session::parse(&both.text()), both);
        // A size no window has is no size.
        assert_eq!(Session::parse("sound-size 3 300\nsize 900\nsize x 5 ask\n"), Session::default());
        // Nonsense is left out: a place with no file, a path that is not whole.
        assert_eq!(
            Session::parse("at 5\nfile relative.mkv\nat x\nwindow t\n"),
            Session { video: Place { token: "t".into(), ..Default::default() }, ..Default::default() }
        );
    }

    #[test]
    fn a_file_is_a_sound_a_video_or_neither() {
        assert_eq!(Kind::of(Path::new("/x/a.flac")), Some(Kind::Sound));
        assert_eq!(Kind::of(Path::new("/x/a.mkv")), Some(Kind::Video));
        assert_eq!(Kind::of(Path::new("/x/a.txt")), None);
    }

    #[test]
    fn only_long_files_left_in_their_middle_have_a_place() {
        let hour = 3 * LONG;
        assert_eq!(worth_keeping(Some(hour), hour / 2), Some(hour / 2));
        assert_eq!(worth_keeping(Some(hour), EDGE - 1), None, "barely begun");
        assert_eq!(worth_keeping(Some(hour), hour - 1), None, "at its end");
        assert_eq!(worth_keeping(Some(LONG - 1), LONG / 2), None, "a short file");
        assert_eq!(worth_keeping(None, LONG), None);
    }

    #[test]
    fn places_are_kept_newest_last_and_the_oldest_go() {
        let mut p = Places::default();
        assert!(p.set(Path::new("/a.mkv"), Some(5)));
        assert!(p.set(Path::new("/b with space.mkv"), Some(7)));
        assert!(!p.set(Path::new("/a.mkv"), Some(5)), "nothing changed");
        assert!(p.set(Path::new("/a.mkv"), Some(9)));
        assert_eq!(Places::parse(&p.text()), p);
        assert_eq!(p.get(Path::new("/a.mkv")), Some(9));
        assert!(p.set(Path::new("/b with space.mkv"), None));
        assert_eq!(p.get(Path::new("/b with space.mkv")), None);
        for i in 0..MAX_PLACES + 5 {
            p.set(Path::new(&format!("/{i}.mkv")), Some(1));
        }
        assert_eq!(p.0.len(), MAX_PLACES);
        assert_eq!(p.get(Path::new("/a.mkv")), None, "the oldest went");
        assert_eq!(Places::parse("x /a\n5 relative\n"), Places::default());
    }
}
