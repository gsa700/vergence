//! What Close-Up keeps between runs, in ~/.local/state/vergence (owner
//! only): `closeup-session`, the pictures open when the session ended (a
//! logout, a restart: the program is ended from outside) and the one
//! shown, so they come back as they were. A window the person closes
//! keeps nothing.

use std::path::{Path, PathBuf};

use crate::set::Set;

/// The most pictures of a set kept by name: a larger set comes back as the
/// folder of the picture shown.
const MAX_FILES: usize = 1000;

fn state_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("vergence").join("closeup-session"))
}

/// The picture shown, and the set if it was opened as several (none: the
/// picture stood for its folder).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub shown: Option<PathBuf>,
    pub several: Vec<PathBuf>,
}

impl Session {
    /// What to keep of a set.
    pub fn of(set: &Set) -> Session {
        let several = if set.several() && set.len() <= MAX_FILES { set.files().to_vec() } else { Vec::new() };
        Session { shown: Some(set.shown().to_path_buf()), several }
    }

    /// The set as it was, of the pictures still there.
    pub fn set(&self) -> Option<Set> {
        let shown = self.shown.as_deref()?;
        let there: Vec<PathBuf> = self.several.iter().filter(|p| p.is_file()).cloned().collect();
        if there.len() > 1 {
            return Some(Set::of_several(there, shown));
        }
        shown.is_file().then(|| Set::of_file(shown))
    }

    /// "`shown <path>`", then "`file <path>`" for each of several. A path
    /// with a line break in it cannot be kept: nothing is.
    pub fn text(&self) -> String {
        let Some(shown) = &self.shown else { return String::new() };
        let line = |p: &Path| p.to_string_lossy().into_owned();
        if std::iter::once(shown).chain(&self.several).any(|p| line(p).contains('\n')) {
            return String::new();
        }
        let mut s = format!("shown {}\n", line(shown));
        for p in &self.several {
            s.push_str(&format!("file {}\n", line(p)));
        }
        s
    }

    pub fn parse(text: &str) -> Session {
        let mut out = Session::default();
        let whole = |p: &str| Path::new(p).is_absolute().then(|| PathBuf::from(p));
        for line in text.lines() {
            if let Some(p) = line.strip_prefix("shown ") {
                out.shown = whole(p);
            } else if let Some(p) = line.strip_prefix("file ")
                && out.several.len() < MAX_FILES
            {
                out.several.extend(whole(p));
            }
        }
        if out.shown.is_none() {
            out.several.clear();
        }
        out
    }

    pub fn load() -> Session {
        Session::parse(&state_file().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default())
    }

    pub fn save(&self) {
        if let Some(p) = state_file() {
            let _ = vergence_config::write_private(&p, self.text().as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_comes_back_as_kept() {
        let s = Session {
            shown: Some("/home/d/Pictures/b one.jpg".into()),
            several: vec!["/home/d/Pictures/a.png".into(), "/home/d/Pictures/b one.jpg".into()],
        };
        assert_eq!(Session::parse(&s.text()), s);
        let folder = Session { shown: Some("/home/d/Pictures/a.png".into()), several: vec![] };
        assert_eq!(Session::parse(&folder.text()), folder);
        assert_eq!(Session::parse(&Session::default().text()), Session::default());
        // Nonsense is left out: paths that are not whole, files with no picture shown.
        assert_eq!(Session::parse("shown a.png\nfile /x/b.png\n"), Session::default());
        assert_eq!(Session { shown: Some("/x/a\nb.png".into()), several: vec![] }.text(), "");
    }

    #[test]
    fn the_set_comes_back_of_what_is_still_there() {
        let d = std::env::temp_dir().join(format!("vergence-closeup-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("more")).unwrap();
        for f in ["a.png", "b.png", "c.png", "more/z.png"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        // Several: those, at the one shown; one gone is left out.
        let (set, _) = Set::sort(&[d.join("c.png"), d.join("more/z.png"), d.join("a.png")]);
        let mut set = set.unwrap();
        set.step(1);
        let kept = Session::parse(&Session::of(&set).text());
        std::fs::remove_file(d.join("c.png")).unwrap();
        let back = kept.set().unwrap();
        assert!(back.several());
        assert_eq!((back.len(), back.shown().to_path_buf()), (2, d.join("more/z.png")));
        // One picture: its folder again.
        let kept = Session::parse(&Session::of(&Set::of_file(&d.join("b.png"))).text());
        assert!(kept.several.is_empty());
        let back = kept.set().unwrap();
        assert!(!back.several());
        assert_eq!((back.len(), back.shown().to_path_buf()), (2, d.join("b.png")));
        // The picture shown gone, and no several: nothing comes back.
        std::fs::remove_file(d.join("b.png")).unwrap();
        assert!(kept.set().is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
