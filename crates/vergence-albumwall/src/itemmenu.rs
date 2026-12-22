//! The right-click menu on albums and tracks (the Avalonia app's
//! MainWindow.ContextMenu.cs): one menu on a tile, the open album and its
//! tracks, the same on every library. What a library cannot do is greyed
//! with the reason in its words rather than left off: a line missing looks
//! like a fault, a greyed one says why (the desktop's menus have no tips,
//! so the reason is in the line).
//!
//! The menu writes nothing, and nor does anything it opens but Marginal,
//! the tag, art and lyrics editor: AlbumWall is for listening.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::library::Album;
use crate::subsonic;

/// What was right-clicked: an album (its place on the wall), or one of its tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Album(usize),
    Track(usize, usize),
}

impl Target {
    pub fn album(self) -> usize {
        match self {
            Target::Album(a) | Target::Track(a, _) => a,
        }
    }
}

/// The menu's lines, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Play,
    ShowInFiles,
    CopyPath,
    Marginal,
    Properties,
}

impl Action {
    pub const ALL: [Action; 5] =
        [Action::Play, Action::ShowInFiles, Action::CopyPath, Action::Marginal, Action::Properties];

    /// A line of its own above this one: Play apart from the file's lines,
    /// and Properties apart from them.
    pub fn after_gap(self) -> bool {
        matches!(self, Action::ShowInFiles | Action::Properties)
    }
}

/// One line: what it does, its words, whether it can be chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub action: Action,
    pub label: String,
    pub enabled: bool,
}

/// The program Marginal is.
pub const MARGINAL: &str = "vergence-marginal";

/// The folder to open in Marginal for an album: its one folder, or the
/// folder its disc folders share ("Album/CD1", "Album/CD2" -> "Album");
/// None for none, or folders that share only the root.
pub fn marginal_folder(folders: &BTreeSet<PathBuf>) -> Option<PathBuf> {
    let mut it = folders.iter();
    let mut common = it.next()?.clone();
    for f in it {
        while !f.starts_with(&common) {
            if !common.pop() {
                return None;
            }
        }
    }
    (common.parent().is_some()).then_some(common)
}

/// Whether a track is a server's (no file on this computer).
pub fn on_server(path: &Path) -> bool {
    subsonic::is_server(path)
}

/// Whether a program is installed: on PATH, runnable.
pub fn installed(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|d| {
            std::fs::metadata(d.join(program)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

/// What the menu shows for `target` in `album`, Marginal installed or not.
pub fn lines(album: &Album, target: Target, marginal: bool) -> Vec<Line> {
    let track = match target {
        Target::Track(_, t) => album.tracks.get(t),
        Target::Album(_) => None,
    };
    let server = album.tracks.first().is_some_and(|t| on_server(&t.path));
    let line = |action, label: &str, why: Option<&str>| Line {
        action,
        label: match why {
            Some(why) => format!("{label} ({why})"),
            None => label.to_string(),
        },
        enabled: why.is_none(),
    };
    let here = server.then_some("on a server");
    vec![
        line(Action::Play, "Play", None),
        line(Action::ShowInFiles, "Show in Files", here),
        line(Action::CopyPath, if track.is_some() { "Copy File Path" } else { "Copy Folder Path" }, here),
        line(
            Action::Marginal,
            "Edit in Marginal…",
            if server {
                here
            } else if !marginal {
                Some("not installed")
            } else if marginal_folder(&album.folders).is_none() {
                Some("no folder to open")
            } else {
                None
            },
        ),
        line(Action::Properties, "Properties…", None),
    ]
}

/// The path Show in Files and Copy Path take: the track's file, or the
/// album's folder (the one Marginal would open).
pub fn path_of(album: &Album, target: Target) -> Option<PathBuf> {
    match target {
        Target::Track(_, t) => album.tracks.get(t).map(|t| t.path.clone()),
        Target::Album(_) => marginal_folder(&album.folders),
    }
    .filter(|p| !on_server(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;

    fn album(paths: &[&str]) -> Album {
        let tracks: Vec<Track> = paths.iter().map(|p| Track { path: PathBuf::from(p), ..Track::default() }).collect();
        let folders = tracks.iter().filter_map(|t| t.path.parent().map(Path::to_path_buf)).collect();
        Album { title: "T".into(), tracks, folders, ..Album::default() }
    }

    #[test]
    fn one_folder_or_the_folder_the_discs_share() {
        let a = album(&["/m/A/One/01.flac", "/m/A/One/02.flac"]);
        assert_eq!(marginal_folder(&a.folders), Some(PathBuf::from("/m/A/One")));
        let a = album(&["/m/A/Set/CD1/01.flac", "/m/A/Set/CD2/01.flac"]);
        assert_eq!(marginal_folder(&a.folders), Some(PathBuf::from("/m/A/Set")));
        // Sharing only the root: nothing to open.
        let a = album(&["/a/01.flac", "/b/01.flac"]);
        assert_eq!(marginal_folder(&a.folders), None);
        assert_eq!(marginal_folder(&BTreeSet::new()), None);
    }

    #[test]
    fn a_files_album_has_every_line() {
        let a = album(&["/m/A/One/01.flac", "/m/A/One/02.flac"]);
        let l = lines(&a, Target::Track(0, 1), true);
        assert_eq!(l.iter().map(|l| l.action).collect::<Vec<_>>(), Action::ALL);
        assert!(l.iter().all(|l| l.enabled));
        assert_eq!(l[2].label, "Copy File Path");
        assert_eq!(l[4].label, "Properties…");
        assert_eq!(path_of(&a, Target::Track(0, 1)), Some(PathBuf::from("/m/A/One/02.flac")));
        assert_eq!(lines(&a, Target::Album(0), true)[2].label, "Copy Folder Path");
        assert_eq!(path_of(&a, Target::Album(0)), Some(PathBuf::from("/m/A/One")));
    }

    #[test]
    fn what_cannot_be_done_is_greyed_with_its_reason() {
        let a = album(&["/m/A/One/01.flac"]);
        let l = lines(&a, Target::Album(0), false);
        assert_eq!((l[3].label.as_str(), l[3].enabled), ("Edit in Marginal… (not installed)", false));
        let s = album(&["navidrome://u@host:4533/song/1", "navidrome://u@host:4533/song/2"]);
        let l = lines(&s, Target::Track(0, 0), true);
        assert!(l[0].enabled, "a server's song still plays");
        // Properties shows what the library knows of it all the same.
        for line in &l[1..4] {
            assert!(!line.enabled && line.label.ends_with("(on a server)"), "{line:?}");
        }
        assert_eq!(path_of(&s, Target::Track(0, 0)), None);
    }
}
