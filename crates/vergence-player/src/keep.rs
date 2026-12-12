//! What the player keeps between runs, in ~/.local/state/vergence (owner
//! only):
//!
//! - `player-session`: its window's token (window memory puts the window
//!   back where it was) and, when the session ended with a file open (a
//!   logout, a restart: the program is ended from outside), that file and
//!   where it was, so it comes back paused there. A window the person
//!   closes keeps only the token.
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

/// The window's token, and the file open when the session ended with where
/// it was (nanoseconds).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub token: String,
    pub file: Option<(PathBuf, u64)>,
}

impl Session {
    /// "`window <token>`", then "`file <path>`" and "`at <ns>`" when a file is kept.
    pub fn text(&self) -> String {
        let mut s = format!("window {}\n", self.token.replace(['\n', ' '], ""));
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
                out.token = t.trim().to_string();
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
        let s = Session { token: "abc".into(), file: Some(("/home/d/My Film.mkv".into(), 61_000_000_000)) };
        assert_eq!(Session::parse(&s.text()), s);
        let closed = Session { token: "abc".into(), file: None };
        assert_eq!(Session::parse(&closed.text()), closed);
        // Nonsense is left out: a place with no file, a path that is not whole.
        assert_eq!(
            Session::parse("at 5\nfile relative.mkv\nat x\nwindow t\n"),
            Session { token: "t".into(), file: None }
        );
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
