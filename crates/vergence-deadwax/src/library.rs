//! The library's rules on top of what MusicBrainz says.
//!
//! DATE is the album's original release year, even on a reissue, unless that
//! edition was given its own year. ALBUMARTIST, and ARTIST where the track is
//! credited to the same act, use the spelling already in the library. The same
//! act is credited differently from one pressing to the next. That spelling
//! is read from one FLAC in each album folder. A disc already ripped is
//! recognized by the MusicBrainz disc id in its rip log.
//!
//! Nothing here opens a socket or a drive.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::json::{Json, JsonRead};

/// One Vorbis comment. The order of a track's tags is the order they were added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub key: String,
    pub value: String,
}

impl Tag {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self { key: key.into(), value: value.into() }
    }
}

/// The year a MusicBrainz date starts with: four digits, or nothing. The year
/// becomes part of a folder name, so a date that does not start with digits
/// contributes none.
pub fn year(date: Option<&str>) -> Option<String> {
    let date = date?;
    let bytes = date.as_bytes();
    if bytes.len() >= 4 && bytes[..4].iter().all(u8::is_ascii_digit) { Some(date[..4].to_string()) } else { None }
}

/// The year offered first. For an album, the release group's first release.
/// For a compilation, the edition in hand: MusicBrainz files some compilations
/// under an earlier release group, and the folder follows the edition.
pub fn default_year(release: &Json) -> Option<String> {
    let group = release.get("release-group").filter(|value| value.is_object());
    let compilation = group
        .and_then(|group| group.get("secondary-types"))
        .and_then(JsonRead::as_array)
        .is_some_and(|types| types.iter().any(|kind| kind.as_str() == Some("Compilation")));

    let mut first = None;
    if !compilation && let Some(group) = group {
        first = group.get("first-release-date").and_then(JsonRead::as_str);
    }
    if first.unwrap_or("").is_empty() {
        first = release.get("date").and_then(JsonRead::as_str);
    }
    year(first)
}

/// Applies the chosen year and the folder spelling of the album artist.
///
/// DATE keeps the full release date when that date already falls in the chosen
/// year, and becomes the bare year otherwise. A guest ARTIST, one that is not
/// the album credit, is left as written.
pub fn apply(tags: &[Tag], chosen_year: &str, folder_artist: Option<&str>) -> Vec<Tag> {
    let release_credit = tags.iter().find(|tag| tag.key == "ALBUMARTIST").map(|tag| tag.value.clone());
    let mut result = Vec::with_capacity(tags.len() + 1);
    for tag in tags {
        let value = if tag.key == "DATE" {
            if tag.value.starts_with(chosen_year) { tag.value.clone() } else { chosen_year.to_string() }
        } else if tag.key == "ALBUMARTIST" {
            folder_artist.map(str::to_string).unwrap_or_else(|| tag.value.clone())
        } else if tag.key == "ARTIST" && release_credit.as_deref() == Some(tag.value.as_str()) {
            folder_artist.map(str::to_string).unwrap_or_else(|| tag.value.clone())
        } else {
            tag.value.clone()
        };
        result.push(Tag { key: tag.key.clone(), value });
    }
    if !result.iter().any(|tag| tag.key == "DATE") {
        result.push(Tag::new("DATE", chosen_year));
    }
    result
}

/// How the library already spells each album artist, keyed by MusicBrainz id.
///
/// One FLAC in each album folder is enough, and only its metadata is read.
/// The spelling is that file's ALBUMARTIST tag, not the folder name. The
/// first id wins. A folder that cannot be read is skipped. The one-level
/// `Artist - Album` style has no artist directory, so the caller does not ask.
pub fn artist_spellings(library: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for artist in child_dirs(library) {
        for album in child_dirs(&artist) {
            let Some(flac) = first_flac(&album) else { continue };
            let Ok(mut file) = std::fs::File::open(&flac) else { continue };
            let Ok(tags) = crate::flac::read_tags_from(&mut file) else { continue };
            let Some(id) = tag_value(&tags, "MUSICBRAINZ_ALBUMARTISTID") else { continue };
            let Some(name) = tag_value(&tags, "ALBUMARTIST") else { continue };
            if id.is_empty() || name.is_empty() {
                continue;
            }
            found.entry(id.to_string()).or_insert_with(|| name.to_string());
        }
    }
    found
}

/// The album folder whose rip log records this MusicBrainz disc id.
///
/// A line matches only when it is exactly `MusicBrainz Disc ID: ` plus the
/// id, aside from surrounding spaces. A mention of the id in another line
/// is not a match.
pub fn find_disc(library: &Path, disc_id: &str) -> Option<PathBuf> {
    if disc_id.is_empty() || !library.is_dir() {
        return None;
    }
    let needle = format!("MusicBrainz Disc ID: {disc_id}");
    let mut logs = Vec::new();
    collect_logs(library, &mut logs);
    logs.sort();
    for log in logs {
        let Ok(file) = std::fs::File::open(&log) else { continue };
        for line in std::io::BufRead::lines(std::io::BufReader::new(file)).map_while(Result::ok) {
            if line.trim() == needle {
                return log.parent().map(Path::to_path_buf);
            }
        }
    }
    None
}

fn tag_value<'a>(tags: &'a [Tag], key: &str) -> Option<&'a str> {
    tags.iter().find(|tag| tag.key == key).map(|tag| tag.value.as_str())
}

fn child_dirs(path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(path) else { return out };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() || !kind.is_dir() {
            continue;
        }
        out.push(entry.path());
    }
    out.sort();
    out
}

fn first_flac(album: &Path) -> Option<PathBuf> {
    let mut names = Vec::new();
    let Ok(entries) = std::fs::read_dir(album) else { return None };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() || !kind.is_file() {
            continue;
        }
        if entry.file_name().to_string_lossy().ends_with(".flac") {
            names.push(entry.path());
        }
    }
    names.sort();
    names.into_iter().next()
}

fn collect_logs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut kids = Vec::new();
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            kids.push(entry.path());
        } else if kind.is_file() && entry.file_name().to_string_lossy().ends_with(".log") {
            out.push(entry.path());
        }
    }
    kids.sort();
    for kid in kids {
        collect_logs(&kid, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("deadwax-library-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn flac(id: &str, name: &str) -> Vec<u8> {
        let encoded = crate::flac::encode(&[0u8; 16], "test").unwrap();
        crate::flac::write_tags(
            &encoded,
            &[Tag::new("MUSICBRAINZ_ALBUMARTISTID", id), Tag::new("ALBUMARTIST", name), Tag::new("TITLE", "One")],
        )
        .unwrap()
    }

    #[test]
    fn the_first_album_artist_id_keeps_its_spelling() {
        let root = scratch("spell");
        let first = root.join("A").join("1980 - One");
        let second = root.join("B").join("1981 - Two");
        let third = root.join("C").join("1982 - Three");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::create_dir_all(&third).unwrap();
        std::fs::write(first.join("a.flac"), flac("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "AC/DC")).unwrap();
        std::fs::write(second.join("b.flac"), flac("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "AcDc")).unwrap();
        std::fs::write(third.join("c.flac"), flac("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "Other")).unwrap();
        let found = artist_spellings(&root);
        assert_eq!(found.get("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa").map(String::as_str), Some("AC/DC"));
        assert_eq!(found.get("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb").map(String::as_str), Some("Other"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_disc_is_known_by_the_log_line_and_not_by_a_mention() {
        let root = scratch("disc");
        let album = root.join("Act").join("1980 - Kept");
        std::fs::create_dir_all(&album).unwrap();
        let decoy = root.join("Act").join("1981 - Mention");
        std::fs::create_dir_all(&decoy).unwrap();
        std::fs::write(decoy.join("note.log"), "see MusicBrainz Disc ID: abc.extra later\n").unwrap();
        std::fs::write(album.join("kept.log"), "  MusicBrainz Disc ID: abc.extra\n").unwrap();
        assert_eq!(find_disc(&root, "abc.extra"), Some(album));
        assert_eq!(find_disc(&root, "abc"), None);
        assert_eq!(find_disc(&root, ""), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
