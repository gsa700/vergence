//! Choosing a MusicBrainz release and the Vorbis comments for one track.
//!
//! The comments are built the way a whipper rip built them, from one release
//! lookup. The ISRC is the disc's own: a recording's listed ISRCs are often
//! another issue's. Nothing here opens a socket. The answer is one already saved.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, SystemTime};

use crate::disc_id::is_mbid;
use crate::json::{Json, JsonRead};
use crate::library::Tag;
use crate::toc::Toc;

/// How long a saved release answer may stand in for a fresh one. A release can
/// be edited, and a copy older than this kept a disc that had just been added
/// from being seen.
pub const CACHE_LIFETIME: Duration = Duration::from_secs(10 * 60);

/// Most MusicBrainz lengths agree with the disc to well under a second. One
/// track may be off by up to [`LENGTH_OUTLIER_SECONDS`]: a release that is the
/// right one can still disagree on a single track. Every other track must be
/// within [`LENGTH_TOLERANCE_SECONDS`].
pub const LENGTH_TOLERANCE_SECONDS: i32 = 3;
pub const LENGTH_OUTLIER_SECONDS: i32 = 30;

/// One release a disc id is attached to, as far as a choice needs to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseCandidate {
    pub id: String,
    pub title: String,
    pub date: Option<String>,
    pub country: Option<String>,
    pub media_count: i32,
    pub disc_position: Option<i32>,
    pub medium_title: Option<String>,
    pub barcode: Option<String>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub disambiguation: Option<String>,
}

impl ReleaseCandidate {
    /// Whether the disc's own catalog number is this release's barcode. A
    /// 12-digit UPC and the same number as a 13-digit EAN differ by a leading
    /// zero. A box disc often carries a number of its own, so no match is not
    /// evidence against a release.
    pub fn barcode_matches(&self, disc_catalog: Option<&str>) -> bool {
        let Some(ours) = self.barcode.as_deref().map(digits).filter(|s| !s.is_empty()) else {
            return false;
        };
        let Some(theirs) = disc_catalog.map(digits).filter(|s| !s.is_empty()) else {
            return false;
        };
        ours == theirs
    }
}

/// A saved release answer younger than [`CACHE_LIFETIME`]. A missing file is
/// not usable. A timestamp in the future is: the age is then below the limit.
pub fn cache_usable(path: &Path, now: SystemTime) -> bool {
    let Ok(modified) = std::fs::metadata(path).and_then(|meta| meta.modified()) else {
        return false;
    };
    match now.duration_since(modified) {
        Ok(age) => age < CACHE_LIFETIME,
        Err(_) => true,
    }
}

/// The releases in a disc-id lookup, with where this disc sits in each.
/// A lookup with no `releases` is an empty list.
pub fn from_disc_lookup(disc: &Json, disc_id: &str) -> Result<Vec<ReleaseCandidate>, String> {
    let Some(releases) = disc.get("releases") else {
        return Ok(Vec::new());
    };
    let releases = releases.as_array().ok_or("releases is not an array")?;
    let mut list = Vec::with_capacity(releases.len());
    for release in releases {
        let mut position = None;
        let mut medium_title = None;
        let media = release.get("media").and_then(JsonRead::as_array);
        let media_count = media.map(|items| items.len() as i32).unwrap_or(1);
        if let Some(media) = media {
            for medium in media {
                let attached = medium
                    .get("discs")
                    .and_then(JsonRead::as_array)
                    .is_some_and(|discs| discs.iter().any(|d| str_of(d, "id") == Some(disc_id)));
                if attached {
                    position = Some(integer(medium, "position")?);
                    medium_title = nonempty(medium, "title").map(str::to_string);
                }
            }
        }
        let (label, catalog) = label_and_catalog(release);
        list.push(ReleaseCandidate {
            id: required_str(release, "id")?,
            title: str_of(release, "title").unwrap_or("").to_string(),
            date: nonempty(release, "date").map(str::to_string),
            country: nonempty(release, "country").map(str::to_string),
            media_count,
            disc_position: position,
            medium_title,
            barcode: nonempty(release, "barcode").map(str::to_string),
            label,
            catalog_number: catalog,
            disambiguation: nonempty(release, "disambiguation").map(str::to_string),
        });
    }
    Ok(list)
}

/// One release named by hand, with the medium the disc was found on.
pub fn from_release(release: &Json, medium: &Json) -> Result<ReleaseCandidate, String> {
    let (label, catalog) = label_and_catalog(release);
    let media_count = array(release, "media")?.len() as i32;
    Ok(ReleaseCandidate {
        id: required_str(release, "id")?,
        title: str_of(release, "title").unwrap_or("").to_string(),
        date: nonempty(release, "date").map(str::to_string),
        country: nonempty(release, "country").map(str::to_string),
        media_count,
        disc_position: Some(integer(medium, "position")?),
        medium_title: nonempty(medium, "title").map(str::to_string),
        barcode: nonempty(release, "barcode").map(str::to_string),
        label,
        catalog_number: catalog,
        disambiguation: nonempty(release, "disambiguation").map(str::to_string),
    })
}

/// The release id in a pasted musicbrainz.org/release link, or a bare id.
/// Anything else, a release-group link included, is none. The id comes back
/// in lower case.
pub fn release_id_from(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = if has_http_scheme(text) { strip_release_url(text)? } else { text };
    // Thirty-six bytes can fall inside a character. Cutting there would panic;
    // a paste that is not an id is simply none.
    let uuid = rest.get(..36)?;
    if !is_mbid(uuid) {
        return None;
    }
    let tail = &rest[uuid.len()..];
    if tail.is_empty() || matches!(tail.as_bytes().first(), Some(b'/' | b'?' | b'#')) {
        Some(uuid.to_ascii_lowercase())
    } else {
        None
    }
}

/// The album folder's title: the release title, then "(Disc N of M)" when the
/// release has more than one disc, then ": " and the medium's title when it
/// has one.
///
/// A disambiguation comment tells releases apart on MusicBrainz. It is not
/// part of the name, so it is left out unless asked for.
pub fn disc_title(release: &Json, medium: &Json, with_disambiguation: bool) -> Result<String, String> {
    let mut title = match release.get("title") {
        Some(Json::String(text)) => text.clone(),
        Some(Json::Null) => String::new(),
        Some(_) => return Err("title is not a string".into()),
        None => return Err("missing title".into()),
    };
    if with_disambiguation && let Some(comment) = nonempty(release, "disambiguation") {
        title.push_str(" (");
        title.push_str(comment);
        title.push(')');
    }
    let count = array(release, "media")?.len();
    if count > 1 {
        let position = integer(medium, "position")?;
        title.push_str(&format!(" (Disc {position} of {count})"));
    }
    if let Some(medium_title) = nonempty(medium, "title") {
        title.push_str(": ");
        title.push_str(medium_title);
    }
    Ok(title)
}

/// The medium this disc id is attached to.
pub fn find_medium<'a>(release: &'a Json, disc_id: Option<&str>) -> Result<Option<&'a Json>, String> {
    let Some(disc_id) = disc_id else {
        return Ok(None);
    };
    for medium in array(release, "media")? {
        let attached = medium
            .get("discs")
            .and_then(JsonRead::as_array)
            .is_some_and(|discs| discs.iter().any(|d| str_of(d, "id") == Some(disc_id)));
        if attached {
            return Ok(Some(medium));
        }
    }
    Ok(None)
}

/// The medium the disc id is attached to, or the medium at `fallback_position`
/// when the id was never attached (a disc named by its place in a set).
pub fn medium<'a>(
    release: &'a Json,
    disc_id: Option<&str>,
    fallback_position: Option<i32>,
) -> Result<&'a Json, String> {
    if let Some(found) = find_medium(release, disc_id)? {
        return Ok(found);
    }
    if let Some(position) = fallback_position {
        for item in array(release, "media")? {
            if item.get("position").and_then(JsonRead::as_i32) == Some(position) {
                return Ok(item);
            }
        }
    }
    Err(format!("Disc {} is not on release {}.", disc_id.unwrap_or(""), str_of(release, "id").unwrap_or("")))
}

/// The medium of a release the disc id was never attached to, found from the
/// disc itself: the same number of audio tracks, and lengths that agree.
/// A remaster sold alone and inside a box often has its disc id on the box
/// only, so the edition in hand never comes up in a disc-id lookup.
pub fn medium_by_tracks<'a>(release: &'a Json, toc: &Toc) -> Result<&'a Json, String> {
    let disc = audio_lengths(toc);
    let media = array(release, "media")?;
    let same_count: Vec<&Json> =
        media.iter().filter(|medium| array_len(medium, "tracks") == Some(disc.len())).collect();
    if same_count.is_empty() {
        let counts =
            media.iter().map(|medium| array_len(medium, "tracks").unwrap_or(0).to_string()).collect::<Vec<_>>();
        return Err(format!(
            "This release has no disc with {} tracks (its discs have {}).",
            disc.len(),
            counts.join(", ")
        ));
    }
    let mut first_problem = None;
    for medium in same_count {
        let tracks = array(medium, "tracks")?;
        match length_problem(tracks, &disc) {
            None => return Ok(medium),
            Some(problem) => {
                if first_problem.is_none() {
                    first_problem = Some(problem);
                }
            }
        }
    }
    Err(first_problem.unwrap_or_else(|| "no medium matched".into()))
}

/// Vorbis comments for one track of a release. `track_position` is the
/// medium's position, starting at 1. `isrc` is the disc's own code.
pub fn for_track(
    release: &Json,
    medium: &Json,
    track_position: i32,
    disc_id: Option<&str>,
    isrc: Option<&str>,
) -> Result<Vec<Tag>, String> {
    let track = array(medium, "tracks")?
        .iter()
        .find(|track| track.get("position").and_then(JsonRead::as_i32) == Some(track_position))
        .ok_or_else(|| format!("no track {track_position}"))?;
    let recording = track.get("recording").ok_or("track has no recording")?;

    let mut tags = Vec::new();
    push(&mut tags, "ALBUM", str_of(release, "title"));
    push(&mut tags, "ALBUMARTIST", credit(release).as_deref());
    push(&mut tags, "ARTIST", credit(track).as_deref());
    push(&mut tags, "TITLE", str_of(track, "title"));
    let track_number = track_position.to_string();
    push(&mut tags, "TRACKNUMBER", Some(&track_number));
    let track_total = integer(medium, "track-count")?.to_string();
    push(&mut tags, "TRACKTOTAL", Some(&track_total));
    let disc_number = integer(medium, "position")?.to_string();
    push(&mut tags, "DISCNUMBER", Some(&disc_number));
    let disc_total = array(release, "media")?.len().to_string();
    push(&mut tags, "DISCTOTAL", Some(&disc_total));
    // The full release date. The library's chosen year is applied afterwards.
    push(&mut tags, "DATE", str_of(release, "date"));
    push(&mut tags, "ISRC", isrc);

    push(&mut tags, "MUSICBRAINZ_DISCID", disc_id);
    push(&mut tags, "MUSICBRAINZ_ALBUMID", str_of(release, "id"));
    push(&mut tags, "MUSICBRAINZ_RELEASEGROUPID", release.get("release-group").and_then(|group| str_of(group, "id")));
    push(&mut tags, "MUSICBRAINZ_RELEASETRACKID", str_of(track, "id"));
    push(&mut tags, "MUSICBRAINZ_TRACKID", str_of(recording, "id"));
    for id in credit_ids(release) {
        push(&mut tags, "MUSICBRAINZ_ALBUMARTISTID", Some(id));
    }
    for id in credit_ids(track) {
        push(&mut tags, "MUSICBRAINZ_ARTISTID", Some(id));
    }

    // A recording can link to the same work twice. Each work is written once.
    let works = performance_works(recording);
    for work in &works {
        push(&mut tags, "MUSICBRAINZ_WORKID", str_of(work, "id"));
    }
    let mut composers = HashSet::new();
    for work in &works {
        for relation in relations(work, "artist") {
            if str_of(relation, "type") != Some("composer") {
                continue;
            }
            let Some(name) = artist_name(relation) else { continue };
            if composers.insert(name.to_string()) {
                push(&mut tags, "COMPOSER", Some(name));
            }
        }
    }

    // Everyone who played or sang, once each, sorted. A plain "performer"
    // credit counts too: that is how a band itself is credited.
    let mut performers = Vec::new();
    let mut seen = HashSet::new();
    for relation in relations(recording, "artist") {
        if !matches!(str_of(relation, "type"), Some("instrument" | "vocal" | "performer")) {
            continue;
        }
        let Some(name) = artist_name(relation) else { continue };
        if seen.insert(name.to_string()) {
            performers.push(name.to_string());
        }
    }
    performers.sort();
    for name in &performers {
        push(&mut tags, "PERFORMER", Some(name));
    }
    Ok(tags)
}

/// The last audio track ends where disc ids end the audio. On an enhanced CD
/// that is before the gap to the data session, not at the data track.
fn audio_lengths(toc: &Toc) -> Vec<(i32, f64)> {
    let ids = toc.id_tracks();
    let last = ids.last().copied();
    ids.iter()
        .filter(|track| track.is_audio)
        .map(|track| {
            let end = if Some(*track) == last {
                toc.audio_leadout_lsn()
            } else {
                toc.end_lsn(track.number).expect("the track is on this disc")
            };
            let seconds = f64::from(end - track.start_lsn) / f64::from(Toc::SECTORS_PER_SECOND);
            (track.number, seconds)
        })
        .collect()
}

fn length_problem(tracks: &[Json], disc: &[(i32, f64)]) -> Option<String> {
    let mut checked_any = false;
    let mut outlier = None;
    for (index, (number, seconds)) in disc.iter().enumerate() {
        let Some(ms) = track_milliseconds(&tracks[index]) else { continue };
        checked_any = true;
        let off = (f64::from(ms) / 1000.0 - seconds).abs();
        if off <= f64::from(LENGTH_TOLERANCE_SECONDS) {
            continue;
        }
        let problem = format!(
            "Track {number} is {} on the disc but {} on this release.",
            clock(*seconds),
            clock(f64::from(ms) / 1000.0)
        );
        if off > f64::from(LENGTH_OUTLIER_SECONDS) || outlier.is_some() {
            return Some(outlier.unwrap_or(problem));
        }
        outlier = Some(problem);
    }
    if checked_any { None } else { Some("This release has no track lengths to check the disc against.".into()) }
}

fn track_milliseconds(track: &Json) -> Option<i32> {
    if let Some(length) = track.get("length").and_then(JsonRead::as_i32) {
        return Some(length);
    }
    track.get("recording").and_then(|recording| recording.get("length")).and_then(JsonRead::as_i32)
}

fn clock(seconds: f64) -> String {
    let whole = seconds as i32;
    format!("{}:{:02}", whole / 60, whole.rem_euclid(60))
}

fn performance_works(recording: &Json) -> Vec<&Json> {
    let mut seen = HashSet::new();
    let mut works = Vec::new();
    for relation in relations(recording, "work") {
        if str_of(relation, "type") != Some("performance") {
            continue;
        }
        let Some(work) = relation.get("work") else { continue };
        if seen.insert(str_of(work, "id").map(str::to_string)) {
            works.push(work);
        }
    }
    works
}

fn relations<'a>(owner: &'a Json, target_type: &str) -> Vec<&'a Json> {
    owner
        .get("relations")
        .and_then(JsonRead::as_array)
        .map(|relations| {
            relations.iter().filter(|relation| str_of(relation, "target-type") == Some(target_type)).collect()
        })
        .unwrap_or_default()
}

fn credit(owner: &Json) -> Option<String> {
    let credits = owner.get("artist-credit").and_then(JsonRead::as_array)?;
    let mut text = String::new();
    for credit in credits {
        if let Some(name) = str_of(credit, "name") {
            text.push_str(name);
        }
        if let Some(join) = str_of(credit, "joinphrase") {
            text.push_str(join);
        }
    }
    if text.is_empty() { None } else { Some(text) }
}

fn credit_ids(owner: &Json) -> Vec<&str> {
    let Some(credits) = owner.get("artist-credit").and_then(JsonRead::as_array) else {
        return Vec::new();
    };
    credits.iter().filter_map(|credit| credit.get("artist").and_then(|artist| str_of(artist, "id"))).collect()
}

fn artist_name(relation: &Json) -> Option<&str> {
    relation.get("artist").and_then(|artist| str_of(artist, "name"))
}

fn label_and_catalog(release: &Json) -> (Option<String>, Option<String>) {
    let Some(first) = release.get("label-info").and_then(JsonRead::as_array).and_then(|info| info.first()) else {
        return (None, None);
    };
    let label = first
        .get("label")
        .filter(|label| label.is_object())
        .and_then(|label| nonempty(label, "name"))
        .map(str::to_string);
    let catalog = nonempty(first, "catalog-number").map(str::to_string);
    (label, catalog)
}

fn push(tags: &mut Vec<Tag>, key: &str, value: Option<&str>) {
    if let Some(value) = value.filter(|text| !text.is_empty()) {
        tags.push(Tag::new(key, value));
    }
}

fn digits(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_digit()).collect::<String>().trim_start_matches('0').to_string()
}

fn str_of<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    value.get(key).and_then(JsonRead::as_str)
}

fn nonempty<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    str_of(value, key).filter(|text| !text.is_empty())
}

fn required_str(value: &Json, key: &str) -> Result<String, String> {
    str_of(value, key).filter(|text| !text.is_empty()).map(str::to_string).ok_or_else(|| format!("missing {key}"))
}

fn integer(value: &Json, key: &str) -> Result<i32, String> {
    value.get(key).and_then(JsonRead::as_i32).ok_or_else(|| format!("{key} is not an integer"))
}

fn array<'a>(value: &'a Json, key: &str) -> Result<&'a [Json], String> {
    value.get(key).and_then(JsonRead::as_array).ok_or_else(|| format!("missing {key}"))
}

fn array_len(value: &Json, key: &str) -> Option<usize> {
    value.get(key).and_then(JsonRead::as_array).map(|items| items.len())
}

fn has_http_scheme(text: &str) -> bool {
    let bytes = text.as_bytes();
    (bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://"))
        || (bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://"))
}

fn strip_release_url(text: &str) -> Option<&str> {
    let after_scheme = strip_ci(text, "https://").or_else(|| strip_ci(text, "http://"))?;
    let after_beta = strip_ci(after_scheme, "beta.").unwrap_or(after_scheme);
    strip_ci(after_beta, "musicbrainz.org/release/")
}

fn strip_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let bytes = text.as_bytes();
    let prefix = prefix.as_bytes();
    if bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}
