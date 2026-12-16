//! What Close-Up has open: a set of pictures and a place in it.
//!
//! A picture opened alone stands for its folder: the set is the folder's
//! pictures, the place the one opened, so Left and Right go through the
//! folder. Pictures opened together (a selection, a folder) are the set
//! themselves, in the order given.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::pictures;

pub struct Set {
    files: Vec<PathBuf>,
    at: usize,
    /// Opened as several: these are what was asked for, not a folder
    /// stood in for by one of its pictures.
    several: bool,
    /// A folder stood in for: its path and its time when it was listed,
    /// so pictures that come and go in it are found (`refresh`).
    folder: Option<(PathBuf, Option<SystemTime>)>,
}

fn time_of(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn is_picture(p: &Path) -> bool {
    vergence_types::of_file(p).starts_with("image/")
}

impl Set {
    /// One picture: its folder's pictures, at its place among them.
    pub fn of_file(file: &Path) -> Set {
        let files = pictures::siblings(file);
        let at = files.iter().position(|p| p == file).unwrap_or(0);
        let folder = file.parent().map(|d| (d.to_path_buf(), time_of(d)));
        Set { files, at, several: false, folder }
    }

    /// What was asked for, sorted out: the pictures as a set (a folder
    /// given stands for the pictures in it), and the files that are no
    /// pictures, for other apps.
    pub fn sort(given: &[PathBuf]) -> (Option<Set>, Vec<PathBuf>) {
        let (mut files, mut others, mut folders) = (Vec::new(), Vec::new(), false);
        for p in given {
            if p.is_dir() {
                folders = true;
                files.extend(pictures::in_folder(p, false));
            } else if is_picture(p) {
                files.push(p.clone());
            } else {
                others.push(p.clone());
            }
        }
        let mut seen = std::collections::HashSet::new();
        files.retain(|p| seen.insert(p.clone()));
        // One folder given is a set of several that is still that folder:
        // pictures that come and go in it are found, as for a folder stood
        // in for by one of its pictures.
        let folder = match given {
            [dir] if dir.is_dir() => Some((dir.clone(), time_of(dir))),
            _ => None,
        };
        let set = match files.as_slice() {
            [] => None,
            [one] if !folders => Some(Set::of_file(one)),
            _ => Some(Set { files, at: 0, several: true, folder }),
        };
        (set, others)
    }

    /// These pictures as a set of several, at `shown` if it is among them.
    pub fn of_several(files: Vec<PathBuf>, shown: &Path) -> Set {
        let at = files.iter().position(|p| p == shown).unwrap_or(0);
        Set { files, at, several: true, folder: None }
    }

    /// The set's pictures, in order.
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    /// The picture at the place.
    pub fn shown(&self) -> &Path {
        &self.files[self.at]
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn place(&self) -> usize {
        self.at
    }

    pub fn several(&self) -> bool {
        self.several
    }

    /// The place moved by `by`, around the ends. False where there is
    /// nowhere to go.
    pub fn step(&mut self, by: isize) -> bool {
        let to = (self.at as isize + by).rem_euclid(self.files.len() as isize) as usize;
        self.go(to)
    }

    /// The place moved to `to`. False if it is there already.
    pub fn go(&mut self, to: usize) -> bool {
        let to = to.min(self.files.len() - 1);
        let moved = to != self.at;
        self.at = to;
        moved
    }

    /// The pictures either side of the place: the next, then the one before.
    pub fn near(&self) -> Vec<PathBuf> {
        let n = self.files.len();
        let mut out = Vec::new();
        for to in [(self.at + 1) % n, (self.at + n - 1) % n] {
            if to != self.at && !out.contains(&self.files[to]) {
                out.push(self.files[to].clone());
            }
        }
        out
    }

    /// An edited picture was saved as `copy` beside `original`: the copy
    /// joins the set right after its original (wherever the set came from: a
    /// selection does not list its folder again) and is the place, as it is
    /// what the window shows.
    pub fn saved_as(&mut self, original: &Path, copy: &Path) {
        let at = match self.files.iter().position(|p| p == copy) {
            Some(i) => i,
            None => {
                let i = self.files.iter().position(|p| p == original).unwrap_or(self.at) + 1;
                self.files.insert(i.min(self.files.len()), copy.to_path_buf());
                i.min(self.files.len() - 1)
            }
        };
        self.at = at;
    }

    /// A folder stood in for, listed again if it changed since: the place
    /// stays on the picture it was on, or where that one was.
    pub fn refresh(&mut self) {
        let Some((dir, then)) = &self.folder else { return };
        let now = time_of(dir);
        if now == *then {
            return;
        }
        let was = self.files[self.at].clone();
        let hidden = was.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'));
        let files = pictures::in_folder(dir, hidden);
        self.folder = Some((dir.clone(), now));
        if files.is_empty() {
            return;
        }
        self.at = files.iter().position(|p| *p == was).unwrap_or(self.at.min(files.len() - 1));
        self.files = files;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test, with these files in it (each a
    /// name's worth of bytes: what a file is goes by its name here).
    fn folder(name: &str, files: &[&str]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vergence-closeup-set-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for f in files {
            std::fs::write(d.join(f), f.as_bytes()).unwrap();
        }
        d
    }

    #[test]
    fn one_picture_stands_for_its_folder() {
        let d = folder("one", &["b.png", "a.png", "notes.txt", "c10.jpg", "c9.jpg"]);
        let (set, others) = Set::sort(&[d.join("c9.jpg")]);
        let mut set = set.unwrap();
        assert!(others.is_empty() && !set.several());
        // The folder's pictures in the order of their names, the place on the one opened.
        assert_eq!((set.len(), set.place()), (4, 2));
        assert_eq!(set.near(), vec![d.join("c10.jpg"), d.join("b.png")]);
        // Around the ends.
        assert!(set.step(1) && set.step(1));
        assert_eq!(set.shown(), d.join("a.png"));
        assert!(set.step(-1));
        assert_eq!(set.shown(), d.join("c10.jpg"));
        assert!(!set.go(3) && set.go(0));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn several_are_the_set_themselves_and_the_rest_is_for_other_apps() {
        let d = folder("several", &["b.png", "a.png", "notes.txt", "c.jpg"]);
        let given = [d.join("c.jpg"), d.join("notes.txt"), d.join("a.png"), d.join("c.jpg")];
        let (set, others) = Set::sort(&given);
        let set = set.unwrap();
        // As given (each once), not the folder; the text is not Close-Up's.
        assert!(set.several());
        assert_eq!((set.len(), set.place()), (2, 0));
        assert_eq!(set.shown(), d.join("c.jpg"));
        assert_eq!(set.near(), vec![d.join("a.png")]);
        assert_eq!(others, vec![d.join("notes.txt")]);
        // Nothing but text: no set.
        let (set, others) = Set::sort(&[d.join("notes.txt")]);
        assert!(set.is_none() && others.len() == 1);
        // A folder given: its pictures, as several.
        let (set, others) = Set::sort(std::slice::from_ref(&d));
        let set = set.unwrap();
        assert!(set.several() && others.is_empty());
        assert_eq!((set.len(), set.shown().to_path_buf()), (3, d.join("a.png")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_folder_that_changes_is_listed_again_and_the_place_kept() {
        let d = folder("changes", &["a.png", "c.png"]);
        let mut set = Set::of_file(&d.join("c.png"));
        assert_eq!((set.len(), set.place()), (2, 1));
        std::fs::write(d.join("b.png"), b"b").unwrap();
        // The folder's time as it was listed is made old, so the change
        // shows whatever the clock's grain.
        set.folder = Some((d.clone(), Some(SystemTime::UNIX_EPOCH)));
        set.refresh();
        assert_eq!((set.len(), set.place()), (3, 2));
        assert_eq!(set.shown(), d.join("c.png"));
        // The picture shown gone from the folder: the place stays in reach.
        std::fs::remove_file(d.join("c.png")).unwrap();
        set.folder = Some((d.clone(), Some(SystemTime::UNIX_EPOCH)));
        set.refresh();
        assert_eq!((set.len(), set.shown().to_path_buf()), (2, d.join("b.png")));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_saved_copy_joins_the_set_after_its_original() {
        let d = folder("copy", &["a.jpg", "b.jpg", "c.jpg"]);
        // A selection: the copy goes in after its original and is the place.
        let (set, _) = Set::sort(&[d.join("c.jpg"), d.join("a.jpg")]);
        let mut set = set.unwrap();
        assert!(set.go(1));
        std::fs::write(d.join("a (edited).jpg"), b"x").unwrap();
        set.saved_as(&d.join("a.jpg"), &d.join("a (edited).jpg"));
        assert_eq!(set.files(), [d.join("c.jpg"), d.join("a.jpg"), d.join("a (edited).jpg")]);
        assert_eq!((set.place(), set.shown()), (2, d.join("a (edited).jpg").as_path()));
        // Saved to it again: not added twice.
        set.saved_as(&d.join("a.jpg"), &d.join("a (edited).jpg"));
        assert_eq!((set.len(), set.place()), (3, 2));
        // One folder given: several, and still that folder when it changes.
        let (set, _) = Set::sort(&[d.clone()]);
        let mut set = set.unwrap();
        assert!(set.several());
        assert_eq!(set.len(), 4);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(d.join("d.jpg"), b"x").unwrap();
        set.refresh();
        assert_eq!(set.len(), 5, "a picture that came into the folder is found");
        let _ = std::fs::remove_dir_all(&d);
    }
}
