//! A disc of a set, named from its folder and a saved search.
//!
//! A box such as "Original Album Classics" carries the collection's name on
//! every disc. The subtitle after "(Disc N of M)" is the album that disc was.
//! A saved MusicBrainz search decides whether that subtitle is an album or an
//! EP by the artist. The decision is made from the answer already in hand.

use crate::filing::FolderStyle;
use crate::json::{Json, JsonRead};
use crate::names::album_leaf;

/// What a disc of a set would be filed as. `target` is the album folder's own
/// name. The caller is asked, with that name, whether the folder is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub artist: String,
    pub title: String,
    pub year: String,
    pub release_group_id: String,
    pub target: String,
}

const NOT_AN_ALBUM: [&str; 8] = [
    "original album",
    "the original album",
    "companion disc",
    "the companion disc",
    "live bonus tracks",
    "bonus tracks",
    "bonus disc",
    "extras",
];

/// Titles a search may carry that are a kind of album, and still not the record.
const SKIPPED_SECONDARY: [&str; 4] = ["compilation", "interview", "remix", "dj-mix"];

/// The path's last component is a disc of a set.
///
/// The year in front belongs to the default folder style. The mark after the
/// disc count is `:`, `_`, or a space. `_` is what a Windows name has where
/// the title had `:`.
pub fn is_set_disc(path: &str) -> bool {
    disc_title(path).is_some()
}

/// The album title carried in a set-disc folder, or nothing when the folder
/// is a single album or names no title of its own.
pub fn subtitle(folder: &str) -> Option<String> {
    let raw = disc_title(folder)?;
    let title = strip_trailing_year(raw).trim();
    if title.is_empty() { None } else { Some(title.to_string()) }
}

/// Lower case, with accents and punctuation dropped, so one album cannot look
/// like two because of how its title was capitalized or accented.
pub fn norm(text: &str) -> String {
    let mut out = String::new();
    for ch in crate::nfkd::decompose(text).chars() {
        for lower in ch.to_lowercase() {
            if lower.is_ascii_alphanumeric() {
                out.push(lower);
            }
        }
    }
    out
}

/// The same album once case and punctuation are set aside.
///
/// When either title still has a letter or a digit, those are compared. When
/// neither does, the titles are compared trimmed, in compatibility
/// decomposition, ignoring case. A Korean syllable and the same title written
/// as separate letters then match, and two Japanese titles match only when
/// they are the same title.
pub fn same_title(a: &str, b: &str) -> bool {
    let (x, y) = (norm(a), norm(b));
    if x.is_empty() && y.is_empty() { plain(a) == plain(b) } else { x == y }
}

fn plain(text: &str) -> String {
    let mut out = String::new();
    for ch in crate::nfkd::compatible(text.trim()).chars() {
        out.extend(ch.to_uppercase());
    }
    out
}

/// The release group this search answered for `title`.
///
/// It is an album or EP with this title once case and punctuation are set
/// aside, scored 90 or more. A title with no letter or digit is compared as
/// written. A compilation, interview, remix, or DJ mix is passed over. A
/// plain studio album is preferred to a live one, then the earliest year,
/// then the id: the first hit is often a later live album of the same name.
/// A live album is kept when it is the only match.
pub fn pick(search: &Json, title: &str) -> Option<(String, String)> {
    let groups = search.get("release-groups")?.as_array()?;
    let mut hits = Vec::new();
    for group in groups {
        let secondary = secondary_types(group);
        if secondary.iter().any(|kind| SKIPPED_SECONDARY.contains(&kind.as_str())) {
            continue;
        }
        if !same_title(json_str(group, "title").unwrap_or(""), title) {
            continue;
        }
        if score_of(group) < 90 {
            continue;
        }
        let date = json_str(group, "first-release-date").unwrap_or("");
        if date.len() < 4 || !date.as_bytes()[..4].iter().all(u8::is_ascii_digit) {
            continue;
        }
        let Some(id) = json_str(group, "id") else { continue };
        hits.push(Hit { secondary: !secondary.is_empty(), year: date[..4].to_string(), id: id.to_string() });
    }
    hits.sort_by(|a, b| a.secondary.cmp(&b.secondary).then(a.year.cmp(&b.year)).then(a.id.cmp(&b.id)));
    hits.into_iter().next().map(|hit| (hit.id, hit.year))
}

/// The title of the release group with this id, as the search spelled it.
pub fn title_of(search: &Json, id: &str) -> Option<String> {
    let groups = search.get("release-groups")?.as_array()?;
    for group in groups {
        if json_str(group, "id") == Some(id) {
            return json_str(group, "title").map(str::to_string);
        }
    }
    None
}

/// What to do with this disc. `album` and `artist` are the tags already read.
/// `exists` is asked with the album folder's own name once the search has
/// supplied the year.
///
/// The reason is the same sentence the disc screen shows. A folder title that
/// had to be written with `_` takes the search's spelling before the leaf is
/// chosen: the match has already ignored that punctuation.
pub fn plan(
    folder: &str,
    album: &str,
    artist: &str,
    search: &Json,
    style: FolderStyle,
    windows: bool,
    exists: impl FnOnce(&str) -> bool,
) -> Result<Plan, String> {
    let Some(mut title) = subtitle(folder) else {
        return Err("no album title in the folder name".to_string());
    };
    if not_an_album(&title) {
        return Err(format!("\"{title}\" is not an album title"));
    }
    if same_title(album, &title) {
        return Err("already tagged as its own album".to_string());
    }
    let Some((id, year)) = pick(search, &title) else {
        return Err(format!("\"{title}\" does not resolve as an album or EP by {artist}"));
    };
    if title.contains('_')
        && let Some(spelling) = title_of(search, &id)
        && !spelling.is_empty()
        && !spelling.contains('_')
    {
        title = spelling;
    }
    let leaf = album_leaf(style, artist, &year, &title, windows);
    if exists(&leaf) {
        return Err(format!("{leaf} already exists"));
    }
    Ok(Plan { artist: artist.to_string(), title, year, release_group_id: id, target: leaf })
}

struct Hit {
    secondary: bool,
    year: String,
    id: String,
}

fn not_an_album(title: &str) -> bool {
    let title = norm(title);
    NOT_AN_ALBUM.iter().any(|phrase| norm(phrase) == title)
}

fn disc_title(path: &str) -> Option<&str> {
    parse_disc(strip_year(file_name(path)))
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// `YYYY - ` at the start, the way the default folder style writes the year.
/// The three bytes after the digits are read as bytes, so a dash that takes
/// more than one byte stays in the name.
fn strip_year(name: &str) -> &str {
    let bytes = name.as_bytes();
    if bytes.len() >= 7
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b' '
        && bytes[5] == b'-'
        && bytes[6] == b' '
    {
        &name[7..]
    } else {
        name
    }
}

/// The earliest `(Disc <digits> of <digits>)` with something before it.
/// The text after that mark is the disc's own title, separator included.
fn parse_disc(body: &str) -> Option<&str> {
    const MARK: &str = " (Disc ";
    let mut from = 0;
    while let Some(rel) = body[from..].find(MARK) {
        let at = from + rel;
        if at > 0
            && let Some(title) = title_at(body, at)
        {
            return Some(title);
        }
        from = at + 1;
    }
    None
}

fn title_at(body: &str, at: usize) -> Option<&str> {
    let after = &body[at + " (Disc ".len()..];
    let n_len = ascii_run(after)?;
    let after_of = after[n_len..].strip_prefix(" of ")?;
    let m_len = ascii_run(after_of)?;
    let tail = after_of[m_len..].strip_prefix(')')?;
    Some(after_separator(tail))
}

fn ascii_run(text: &str) -> Option<usize> {
    let n = text.bytes().take_while(|byte| byte.is_ascii_digit()).count();
    if n == 0 { None } else { Some(n) }
}

fn after_separator(tail: &str) -> &str {
    let trimmed = tail.trim_start_matches(char::is_whitespace);
    let mut chars = trimmed.chars();
    if matches!(chars.next(), Some(':' | '_')) {
        return chars.as_str().trim_start_matches(char::is_whitespace);
    }
    if tail.starts_with(char::is_whitespace) { trimmed } else { tail }
}

/// `(1989)` or `(2013)` at the end of a subtitle. The album's own year is
/// that, and the collection's year stays in the collection's name. The year
/// is four ASCII digits. The cut is made only once those bytes, and the
/// brackets around them, are known to be ASCII.
fn strip_trailing_year(title: &str) -> &str {
    let end = title.trim_end_matches(char::is_whitespace);
    let bytes = end.as_bytes();
    if bytes.len() >= 6 && bytes[bytes.len() - 1] == b')' {
        let year_at = bytes.len() - 5;
        let open_at = year_at - 1;
        let year = &bytes[year_at..bytes.len() - 1];
        if bytes[open_at] == b'('
            && (year.starts_with(b"19") || year.starts_with(b"20"))
            && year.iter().all(u8::is_ascii_digit)
        {
            return end[..open_at].trim_end_matches(char::is_whitespace);
        }
    }
    title
}

fn secondary_types(group: &Json) -> Vec<String> {
    let Some(value) = group.get("secondary-types").and_then(JsonRead::as_array) else {
        return Vec::new();
    };
    value.iter().map(|item| item.as_str().unwrap_or("").to_lowercase()).collect()
}

fn score_of(group: &Json) -> i32 {
    let Some(value) = group.get("score") else { return 0 };
    if let Some(number) = value.as_i32() {
        return number;
    }
    value.as_str().and_then(|text| text.trim().parse().ok()).unwrap_or(0)
}

fn json_str<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    value.get(key).and_then(JsonRead::as_str)
}
