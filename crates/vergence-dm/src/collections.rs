//! The optional wallpaper collections: each a package of its own
//! (`vergence-wallpapers-<number>`), installed beside Vergence's own
//! pictures on the person's word (the Wallpaper page's offer, vdm's
//! `wallpapers.install` action after the elevation prompt).
//!
//! A collection is frozen once it ships: new pictures make the next one, so
//! no package grows without end and nobody downloads what they did not
//! choose. This list is the release's: a collection a release no longer
//! offers is left off it, and from then on it is not offered or installed;
//! whoever has it keeps it (shown as installed, removable) until they
//! remove it. The previews ship with Vergence, so a collection is seen
//! before it is downloaded.

use std::path::{Path, PathBuf};

/// One collection a release offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Collection {
    pub number: u32,
    pub name: &'static str,
    /// Its download, in megabytes, rounded up: said before it is installed.
    pub megabytes: u32,
    /// Its pictures' file names without the extension; each has a preview of
    /// the same name in the previews folder.
    pub pictures: &'static [&'static str],
}

/// The collections this release offers.
pub const OFFERED: &[Collection] = &[Collection {
    number: 1,
    name: "Focal Point",
    megabytes: 9,
    pictures: &[
        "focal-point",
        "focal-point-alpine",
        "focal-point-desert",
        "focal-point-winter",
        "storm-line",
        "birchwood-soft-light",
        "moonrise-from-orbit-soft-light",
        "totality",
        "desert-flash",
    ],
}];

/// The highest number an action may name: a collection number is a small
/// number, never text that reaches the package manager.
pub const MAX_NUMBER: u32 = 999;

/// The collection's package.
pub fn package(number: u32) -> String {
    format!("vergence-wallpapers-{number}")
}

/// The offered collection with this number.
pub fn offered(number: u32) -> Option<&'static Collection> {
    OFFERED.iter().find(|c| c.number == number)
}

/// Where packages put backgrounds: Void's, then FreeBSD's.
const BACKGROUNDS: [&str; 2] = ["/usr/share/backgrounds", "/usr/local/share/backgrounds"];

/// An installed collection's folder, if it is installed.
pub fn installed(number: u32) -> Option<PathBuf> {
    BACKGROUNDS.iter().map(|b| Path::new(b).join(package(number))).find(|d| d.is_dir())
}

/// Every installed collection's number, offered or not (one a later release
/// dropped stays the person's, to keep or remove), in order.
pub fn all_installed() -> Vec<u32> {
    let mut out = Vec::new();
    for b in BACKGROUNDS {
        let Ok(entries) = std::fs::read_dir(b) else { continue };
        for e in entries.flatten() {
            if let Some(n) = e.file_name().to_str().and_then(number_of)
                && e.path().is_dir()
                && !out.contains(&n)
            {
                out.push(n);
            }
        }
    }
    out.sort();
    out
}

/// A collection's number from its folder's (or package's) name.
pub fn number_of(name: &str) -> Option<u32> {
    let n = name.strip_prefix("vergence-wallpapers-")?;
    if n.is_empty() || n.len() > 3 || !n.bytes().all(|b| b.is_ascii_digit()) || n.starts_with('0') {
        return None;
    }
    n.parse().ok().filter(|n| (1..=MAX_NUMBER).contains(n))
}

/// The previews' folder beside the program, else in the usual prefixes.
pub fn previews_dir(number: u32) -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        dirs.push(bin.join("../share/vergence/wallpaper-previews"));
    }
    dirs.push("/usr/local/share/vergence/wallpaper-previews".into());
    dirs.push("/usr/share/vergence/wallpaper-previews".into());
    dirs.into_iter().map(|d| d.join(number.to_string())).find(|d| d.is_dir())
}

/// The file vdm writes when an install or removal ends, for the Wallpaper
/// page to read: `<number> <installed|removed|failed> <words>`.
#[cfg(target_os = "linux")]
pub const RESULT_FILE: &str = "/run/vdm/wallpapers-result";
#[cfg(not(target_os = "linux"))]
pub const RESULT_FILE: &str = "/var/run/vdm/wallpapers-result";

/// What the result file says, if it says it of this collection.
pub fn result_of(text: &str, number: u32) -> Option<(bool, String)> {
    let mut f = text.trim().splitn(3, ' ');
    let n: u32 = f.next()?.parse().ok()?;
    let what = f.next()?;
    let words = f.next().unwrap_or("").to_string();
    (n == number).then(|| (what != "failed", words))
}

/// The package manager's command for an install or a removal, by absolute
/// path: the package's name is made here from the number.
pub fn command(number: u32, install: bool) -> (&'static str, Vec<String>) {
    let p = package(number);
    #[cfg(target_os = "linux")]
    {
        if install {
            ("/usr/bin/xbps-install", vec!["-S".into(), "-y".into(), p])
        } else {
            ("/usr/bin/xbps-remove", vec!["-y".into(), p])
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        if install {
            ("/usr/sbin/pkg", vec!["install".into(), "-y".into(), p])
        } else {
            ("/usr/sbin/pkg", vec!["delete".into(), "-y".into(), p])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_names() {
        assert_eq!(package(1), "vergence-wallpapers-1");
        assert_eq!(number_of("vergence-wallpapers-1"), Some(1));
        assert_eq!(number_of("vergence-wallpapers-12"), Some(12));
        for bad in ["vergence-wallpapers-", "vergence-wallpapers-01", "vergence-wallpapers-1a", "vergence-wallpapers-0"]
        {
            assert_eq!(number_of(bad), None, "{bad}");
        }
        assert_eq!(number_of("vergence-wallpapers-1000"), None);
        assert_eq!(number_of("vergence"), None);
        assert!(offered(1).is_some() && offered(2).is_none());
        // Every offered collection's pictures are named once.
        for c in OFFERED {
            let mut p = c.pictures.to_vec();
            p.sort();
            p.dedup();
            assert_eq!(p.len(), c.pictures.len());
        }
    }

    #[test]
    fn results_are_read_for_their_collection() {
        assert_eq!(result_of("1 installed Wallpapers 1\n", 1), Some((true, "Wallpapers 1".into())));
        assert_eq!(result_of("1 failed exit status 19", 1), Some((false, "exit status 19".into())));
        assert_eq!(result_of("2 installed x", 1), None);
        assert_eq!(result_of("", 1), None);
    }

    #[test]
    fn the_command_names_only_the_package() {
        let (prog, args) = command(1, true);
        assert!(prog.starts_with('/'));
        assert_eq!(args.last().map(String::as_str), Some("vergence-wallpapers-1"));
        let (_, args) = command(3, false);
        assert_eq!(args.last().map(String::as_str), Some("vergence-wallpapers-3"));
    }
}
