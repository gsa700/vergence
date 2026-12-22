//! The library's rules on top of what MusicBrainz says.
//!
//! DATE is the album's original release year, even on a reissue, unless that
//! edition was given its own year. ALBUMARTIST, and ARTIST where the track is
//! credited to the same act, use the spelling already in the library. The same
//! act is credited differently from one pressing to the next.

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
