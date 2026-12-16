//! An album: the music files of one folder, read together, and what is wrong
//! with it. The Avalonia Marginal's Album.cs and Tidy.cs.
//!
//! The checks are the ones the main window shows (spec §3.1), each with a
//! tone: Missing (red), Fixable (orange), Note (grey); an album's status is
//! the worst of them. Nothing here changes a file: a check only says what a
//! fix would be about. What a library ripped or bought over twenty years
//! carries shaped them (a survey of 1,101 albums): dates in two forms on one
//! album (iTunes Match's timestamps beside plain years), genres as ID3v1
//! numbers, and best-ofs whose tracks keep each song's own year, which is
//! right for a compilation and is not flagged.

use std::path::PathBuf;

use crate::fields::{self, Field};
use crate::read::{self, Track};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    Clean,
    Note,
    Fixable,
    Missing,
}

/// A finding; `track` is the file's name it is about, or None for the album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub tone: Tone,
    pub text: String,
    pub track: Option<String>,
}

fn check(tone: Tone, text: impl Into<String>, track: Option<&str>) -> Check {
    Check { tone, text: text.into(), track: track.map(str::to_string) }
}

/// One file of the album.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackFile {
    pub path: PathBuf,
    /// Length and bit rate, from Hymie (0 when it could not say).
    pub seconds: f64,
    pub kbps: u32,
    /// Its tags, or why they could not be read.
    pub read: Result<Track, String>,
    /// A synced .lrc beside it.
    pub lrc: bool,
}

impl TrackFile {
    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn get(&self, f: Field) -> Option<&str> {
        self.read.as_ref().ok()?.get(f)
    }

    pub fn tags(&self) -> Option<&Track> {
        self.read.as_ref().ok()
    }

    /// None, words or synced, a synced .lrc beside it counting (spec §3.2).
    pub fn lyrics(&self) -> read::Lyrics {
        match self.tags().map(|t| t.lyrics) {
            _ if self.lrc => read::Lyrics::Synced,
            Some(k) => k,
            None => read::Lyrics::None,
        }
    }
}

/// One field across the album's files: each distinct value with how many
/// files hold it, most first, and how many hold none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub field: Field,
    pub values: Vec<(String, usize)>,
    pub missing: usize,
}

impl Summary {
    pub fn differs(&self) -> bool {
        self.values.len() > 1 || (self.values.len() == 1 && self.missing > 0)
    }
    pub fn common(&self) -> Option<&str> {
        self.values.first().map(|(v, _)| v.as_str())
    }
}

/// A picture beside the tracks: cover.jpg, back.jpg.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderImage {
    pub name: String,
    pub size: Option<(u32, u32)>,
    pub bytes: u64,
}

impl FolderImage {
    pub fn square(&self) -> bool {
        self.size.is_some_and(|(w, h)| nearly_square(w, h))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    pub folder: PathBuf,
    /// In disc, track, then name order.
    pub tracks: Vec<TrackFile>,
    pub fields: Vec<Summary>,
    pub checks: Vec<Check>,
    pub cover: Option<FolderImage>,
    pub back: Option<FolderImage>,
    /// Every readable track says it is part of a compilation.
    pub compilation: bool,
    /// Not marked, but looks like one: offered, never acted on.
    pub looks_like_compilation: bool,
}

/// Fields that should be the same on every track of an album.
const ALBUM_WIDE: [Field; 5] = [fields::ALBUM, fields::ALBUM_ARTIST, fields::DATE, fields::GENRE, fields::LABEL];

/// Below this a cover looks soft on a large screen (AlbumWall's wall).
pub const SMALL_ART: u32 = 500;

/// Square within 1%: a 500×497 scan is square to anyone looking at it, and
/// flagging it filled the "fixable" list on the first real library.
pub fn nearly_square(w: u32, h: u32) -> bool {
    w.abs_diff(h) as u64 * 100 <= w.max(h) as u64
}

impl Album {
    /// The album of these files, judged.
    pub fn new(
        folder: PathBuf,
        mut tracks: Vec<TrackFile>,
        cover: Option<FolderImage>,
        back: Option<FolderImage>,
    ) -> Album {
        tracks.sort_by(|a, b| {
            let key =
                |t: &TrackFile| (leading(t.get(fields::DISC)), leading(t.get(fields::TRACK)), t.name().to_lowercase());
            key(a).cmp(&key(b))
        });
        let fields: Vec<Summary> = fields::ALL.iter().map(|&f| summarize(&tracks, f)).collect();
        let readable: Vec<&TrackFile> = tracks.iter().filter(|t| t.read.is_ok()).collect();
        let compilation = !readable.is_empty() && readable.iter().all(|t| t.get(fields::COMPILATION) == Some("1"));
        let common = |f: Field| fields.iter().find(|s| s.field == f).and_then(Summary::common);
        let looks =
            !compilation && looks_like_compilation(&readable, common(fields::ALBUM), common(fields::ALBUM_ARTIST));
        let mut album = Album {
            folder,
            tracks,
            fields,
            checks: Vec::new(),
            cover,
            back,
            compilation,
            looks_like_compilation: looks,
        };
        album.checks = album.find_checks();
        album
    }

    pub fn status(&self) -> Tone {
        self.checks.iter().map(|c| c.tone).max().unwrap_or(Tone::Clean)
    }

    pub fn field(&self, f: Field) -> Option<&str> {
        self.fields.iter().find(|s| s.field == f).and_then(Summary::common)
    }

    pub fn summary_of(&self, f: Field) -> Option<&Summary> {
        self.fields.iter().find(|s| s.field == f)
    }

    pub fn title(&self) -> String {
        self.field(fields::ALBUM)
            .map(str::to_string)
            .unwrap_or_else(|| self.folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    }

    pub fn artist(&self) -> &str {
        self.field(fields::ALBUM_ARTIST).or(self.field(fields::ARTIST)).unwrap_or("")
    }

    pub fn year(&self) -> &str {
        year(self.field(fields::DATE)).unwrap_or("")
    }

    pub fn seconds(&self) -> f64 {
        self.tracks.iter().map(|t| t.seconds).sum()
    }

    /// Where the album files in the library list: AlbumWall's order, so The
    /// Alan Parsons Project files under A in both.
    pub fn sort_key(&self) -> String {
        let mut a = self.artist();
        for article in ["The ", "A ", "An "] {
            // By get: a name starting "Mö" has no character boundary at 2.
            if let (Some(head), Some(rest)) = (a.get(..article.len()), a.get(article.len()..))
                && head.eq_ignore_ascii_case(article)
            {
                a = rest;
                break;
            }
        }
        let y = if self.year().len() == 4 { self.year() } else { "0000" };
        format!("{} {y} {}", a.to_lowercase(), self.title().to_lowercase())
    }

    /// "FLAC", or "MP3 + M4A" for a mixed folder.
    pub fn formats(&self) -> String {
        let mut seen: Vec<&str> = Vec::new();
        for t in &self.tracks {
            if let Some(f) = crate::format::Format::of(&t.path) {
                let n = f.name();
                if !seen.contains(&n) {
                    seen.push(n);
                }
            }
        }
        seen.join(" + ")
    }

    /// A short line for the library list: "clean", "3 fixable", "no art".
    pub fn summary(&self) -> String {
        let count = |tone| self.checks.iter().filter(|c| c.tone == tone).count();
        let first = |tone| self.checks.iter().find(|c| c.tone == tone).map(|c| c.text.clone()).unwrap_or_default();
        let (missing, fixable) = (count(Tone::Missing), count(Tone::Fixable));
        match () {
            _ if self.checks.is_empty() => "clean".into(),
            _ if missing == 1 && fixable == 0 => first(Tone::Missing),
            _ if missing > 0 => format!("{missing} missing"),
            _ if fixable == 1 => first(Tone::Fixable),
            _ if fixable > 0 => format!("{fixable} fixable"),
            _ => "notes".into(),
        }
    }

    fn find_checks(&self) -> Vec<Check> {
        let mut out = Vec::new();
        for t in self.tracks.iter().filter(|t| t.read.is_err()) {
            out.push(check(Tone::Missing, "unreadable", Some(&t.name())));
        }
        let readable: Vec<&TrackFile> = self.tracks.iter().filter(|t| t.read.is_ok()).collect();
        let named = |t: &TrackFile| Some(t.name());

        for t in readable.iter().filter(|t| t.get(fields::ALBUM_ARTIST).is_none()) {
            out.push(check(Tone::Missing, "no album artist", named(t).as_deref()));
        }

        // Dates in two forms with one year are one thing to tidy, not a
        // disagreement; on a compilation track years and genres may differ.
        let dates: Vec<Option<&str>> = readable.iter().map(|t| t.get(fields::DATE)).collect();
        let tidy_date = album_date(&dates).is_some();
        if tidy_date {
            out.push(check(Tone::Fixable, "dates written in different forms", None));
        }
        for f in ALBUM_WIDE.iter().copied().filter(|&f| f != fields::ALBUM_ARTIST) {
            let Some(s) = self.summary_of(f) else { continue };
            if s.values.len() <= 1
                || (self.compilation && (f == fields::DATE || f == fields::GENRE))
                || (f == fields::DATE && tidy_date)
            {
                continue;
            }
            for t in readable.iter().filter(|t| t.get(f).is_some_and(|v| Some(v) != s.common())) {
                out.push(check(Tone::Fixable, format!("{} differs", f.name.to_lowercase()), named(t).as_deref()));
            }
        }
        if self.looks_like_compilation {
            out.push(check(Tone::Note, "looks like a compilation", None));
        }
        for t in readable.iter().filter(|t| genre_name(t.get(fields::GENRE)).is_some()) {
            out.push(check(Tone::Fixable, "genre is a number", named(t).as_deref()));
        }

        // Two files with one disc and track number, and tracks missing by
        // the totals the files themselves give.
        let numbered: Vec<(&TrackFile, u32, u32)> = readable
            .iter()
            .map(|t| (*t, leading_or0(t.get(fields::DISC)).max(1), leading_or0(t.get(fields::TRACK))))
            .filter(|x| x.2 > 0)
            .collect();
        for x in &numbered {
            if numbered.iter().filter(|y| (y.1, y.2) == (x.1, x.2)).count() > 1 {
                out.push(check(Tone::Fixable, format!("track {} twice", x.2), named(x.0).as_deref()));
            }
        }
        let mut discs: Vec<u32> = numbered.iter().map(|x| x.1).collect();
        discs.sort_unstable();
        discs.dedup();
        for &d in &discs {
            let on: Vec<_> = numbered.iter().filter(|x| x.1 == d).collect();
            let mut totals: Vec<u32> = on.iter().map(|x| total(x.0.get(fields::TRACK))).collect();
            totals.dedup();
            if let [total] = totals[..]
                && total > 0
                && (on.len() as u32) < total
            {
                let n = on.len();
                out.push(check(
                    Tone::Note,
                    if discs.len() > 1 {
                        format!("disc {d}: {n} of {total} tracks")
                    } else {
                        format!("{n} of {total} tracks")
                    },
                    None,
                ));
            }
        }

        if readable.iter().any(|t| t.tags().is_some_and(|g| g.raw.iter().any(|r| read::is_purchase_info(&r.key)))) {
            out.push(check(Tone::Note, "purchase info (Apple ID) in the files", None));
        }
        for t in readable.iter().filter(|t| t.tags().is_some_and(|g| g.has_id3v1)) {
            out.push(check(Tone::Fixable, "ID3v1 leftover", named(t).as_deref()));
        }
        for t in readable.iter().filter(|t| t.tags().is_some_and(|g| g.has_ape)) {
            out.push(check(Tone::Fixable, "APE leftover", named(t).as_deref()));
        }

        let embedded: Vec<(u32, u32)> = readable.iter().filter_map(|t| t.tags()?.cover()?.size).collect();
        match &self.cover {
            None if embedded.is_empty() => {
                out.push(check(Tone::Missing, "no art", None));
                return out;
            }
            Some(cover) => {
                if let Some((w, h)) = cover.size {
                    if w < SMALL_ART {
                        out.push(check(Tone::Fixable, format!("art {w} px"), None));
                    }
                    if !nearly_square(w, h) {
                        out.push(check(Tone::Fixable, "art not square", None));
                    }
                }
                if embedded.iter().any(|&s| Some(s) != cover.size) {
                    out.push(check(Tone::Fixable, "embedded art differs from cover.jpg", None));
                }
            }
            None => {
                let w = embedded.iter().map(|s| s.0).max().unwrap_or(0);
                if w > 0 && w < SMALL_ART {
                    out.push(check(Tone::Fixable, format!("art {w} px"), None));
                }
            }
        }
        if readable.iter().any(|t| t.tags().is_some_and(|g| g.raw.iter().any(|r| r.junk))) {
            out.push(check(Tone::Note, "junk frames", None));
        }
        out
    }
}

fn summarize(tracks: &[TrackFile], f: Field) -> Summary {
    let mut values: Vec<(String, usize)> = Vec::new();
    let mut missing = 0;
    for t in tracks {
        match t.get(f) {
            Some(v) => match values.iter_mut().find(|(x, _)| x == v) {
                Some(slot) => slot.1 += 1,
                None => values.push((v.to_string(), 1)),
            },
            None => missing += 1,
        }
    }
    // Most first; a tie keeps the order met (the first track's value).
    values.sort_by_key(|v| std::cmp::Reverse(v.1));
    Summary { field: f, values, missing }
}

/// The number at the start ("6" of "6/9"); none sorts last.
fn leading(s: Option<&str>) -> u32 {
    match s {
        None => u32::MAX,
        Some(s) => leading_or0(Some(s)),
    }
}

fn leading_or0(s: Option<&str>) -> u32 {
    s.map_or(0, |s| {
        s.bytes()
            .take_while(u8::is_ascii_digit)
            .fold(0u32, |n, c| n.saturating_mul(10).saturating_add((c - b'0') as u32))
    })
}

/// The total after the slash ("9" of "6/9"), or 0.
fn total(s: Option<&str>) -> u32 {
    s.and_then(|s| s.split_once('/')).and_then(|(_, t)| t.trim().parse().ok()).unwrap_or(0)
}

/// The year at the start of a date, or None.
pub fn year(date: Option<&str>) -> Option<&str> {
    date.filter(|d| d.len() >= 4 && d.as_bytes()[..4].iter().all(u8::is_ascii_digit)).map(|d| &d[..4])
}

/// A date without the time iTunes adds: "2005-08-23T07:00:00Z" is "2005-08-23".
pub fn day(date: &str) -> &str {
    date.split('T').next().unwrap_or(date).trim()
}

/// What every track's date should read when the album's dates share one year
/// but are written differently: the day where all agree on it, else the
/// year. None when the years differ (a real difference) or nothing to tidy.
pub fn album_date(dates: &[Option<&str>]) -> Option<String> {
    let all: Vec<&str> = dates.iter().flatten().copied().filter(|d| !d.trim().is_empty()).collect();
    let first = *all.first()?;
    if all.iter().all(|d| *d == first) {
        return None;
    }
    let y = year(Some(first))?;
    if all.iter().any(|d| year(Some(d)) != Some(y)) {
        return None;
    }
    let d0 = day(first);
    Some(if all.iter().all(|d| day(d) == d0) { d0.to_string() } else { y.to_string() })
}

/// Whether an album looks like a compilation: years spread over eight or
/// more, several artists, Various Artists, or a best-of title with more
/// than one year. A guess, offered to be confirmed.
pub fn looks_like_compilation(tracks: &[&TrackFile], album: Option<&str>, album_artist: Option<&str>) -> bool {
    if tracks.len() < 3 {
        return false;
    }
    if album_artist.is_some_and(|a| a.to_lowercase().contains("various")) {
        return true;
    }
    let mut artists: Vec<Option<&str>> = tracks.iter().map(|t| t.get(fields::ARTIST)).collect();
    artists.sort_unstable();
    artists.dedup();
    if artists.len() >= 3 {
        return true;
    }
    let mut years: Vec<u32> = tracks.iter().filter_map(|t| year(t.get(fields::DATE))?.parse().ok()).collect();
    years.sort_unstable();
    if years.len() > 1 && years[years.len() - 1] - years[0] >= 8 {
        return true;
    }
    years.dedup();
    album.is_some_and(best_of_title) && years.len() > 1
}

const BEST_OF: [&str; 19] = [
    "greatest hits",
    "best of",
    "the best",
    "very best",
    "collection",
    "essential",
    "anthology",
    "gold",
    "definitive",
    "ultimate",
    "platinum",
    "hits",
    "singles",
    "retrospective",
    "20th century masters",
    "millennium collection",
    "classic masters",
    "compilation",
    "best-of",
];

/// A best-of word or phrase standing as words in the title.
fn best_of_title(title: &str) -> bool {
    let t = title.to_lowercase();
    BEST_OF.iter().any(|w| {
        t.match_indices(w).any(|(i, _)| {
            let before = t[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
            let after = t[i + w.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
            before && after
        })
    })
}

/// The genre's name for an old numeric one ("17", "(17)", "(17)Rock"), or
/// None when it is not numeric or the number is no known genre.
pub fn genre_name(genre: Option<&str>) -> Option<String> {
    let g = genre?.trim_start();
    let (open, rest) = match g.strip_prefix('(') {
        Some(r) => (true, r),
        None => (false, g),
    };
    let n = rest.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 || n > 3 {
        return None;
    }
    let mut after = &rest[n..];
    if open {
        after = after.strip_prefix(')').unwrap_or(after);
    } else if let Some(a) = after.strip_prefix(')') {
        after = a;
    }
    let after = after.trim();
    if !after.is_empty() && !after.bytes().all(|c| c.is_ascii_digit()) {
        return Some(after.to_string());
    }
    let i: usize = rest[..n].parse().ok()?;
    GENRES.get(i).map(|s| s.to_string())
}

/// The ID3v1 genres and Winamp's additions, by number.
const GENRES: [&str; 192] = [
    "Blues",
    "Classic Rock",
    "Country",
    "Dance",
    "Disco",
    "Funk",
    "Grunge",
    "Hip-Hop",
    "Jazz",
    "Metal",
    "New Age",
    "Oldies",
    "Other",
    "Pop",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Techno",
    "Industrial",
    "Alternative",
    "Ska",
    "Death Metal",
    "Pranks",
    "Soundtrack",
    "Euro-Techno",
    "Ambient",
    "Trip-Hop",
    "Vocal",
    "Jazz+Funk",
    "Fusion",
    "Trance",
    "Classical",
    "Instrumental",
    "Acid",
    "House",
    "Game",
    "Sound Clip",
    "Gospel",
    "Noise",
    "Alternative Rock",
    "Bass",
    "Soul",
    "Punk",
    "Space",
    "Meditative",
    "Instrumental Pop",
    "Instrumental Rock",
    "Ethnic",
    "Gothic",
    "Darkwave",
    "Techno-Industrial",
    "Electronic",
    "Pop-Folk",
    "Eurodance",
    "Dream",
    "Southern Rock",
    "Comedy",
    "Cult",
    "Gangsta",
    "Top 40",
    "Christian Rap",
    "Pop/Funk",
    "Jungle",
    "Native American",
    "Cabaret",
    "New Wave",
    "Psychedelic",
    "Rave",
    "Showtunes",
    "Trailer",
    "Lo-Fi",
    "Tribal",
    "Acid Punk",
    "Acid Jazz",
    "Polka",
    "Retro",
    "Musical",
    "Rock & Roll",
    "Hard Rock",
    "Folk",
    "Folk-Rock",
    "National Folk",
    "Swing",
    "Fast Fusion",
    "Bebop",
    "Latin",
    "Revival",
    "Celtic",
    "Bluegrass",
    "Avantgarde",
    "Gothic Rock",
    "Progressive Rock",
    "Psychedelic Rock",
    "Symphonic Rock",
    "Slow Rock",
    "Big Band",
    "Chorus",
    "Easy Listening",
    "Acoustic",
    "Humour",
    "Speech",
    "Chanson",
    "Opera",
    "Chamber Music",
    "Sonata",
    "Symphony",
    "Booty Bass",
    "Primus",
    "Porn Groove",
    "Satire",
    "Slow Jam",
    "Club",
    "Tango",
    "Samba",
    "Folklore",
    "Ballad",
    "Power Ballad",
    "Rhythmic Soul",
    "Freestyle",
    "Duet",
    "Punk Rock",
    "Drum Solo",
    "A Cappella",
    "Euro-House",
    "Dance Hall",
    "Goa",
    "Drum & Bass",
    "Club-House",
    "Hardcore",
    "Terror",
    "Indie",
    "BritPop",
    "Negerpunk",
    "Polsk Punk",
    "Beat",
    "Christian Gangsta Rap",
    "Heavy Metal",
    "Black Metal",
    "Crossover",
    "Contemporary Christian",
    "Christian Rock",
    "Merengue",
    "Salsa",
    "Thrash Metal",
    "Anime",
    "JPop",
    "Synthpop",
    "Abstract",
    "Art Rock",
    "Baroque",
    "Bhangra",
    "Big Beat",
    "Breakbeat",
    "Chillout",
    "Downtempo",
    "Dub",
    "EBM",
    "Eclectic",
    "Electro",
    "Electroclash",
    "Emo",
    "Experimental",
    "Garage",
    "Global",
    "IDM",
    "Illbient",
    "Industro-Goth",
    "Jam Band",
    "Krautrock",
    "Leftfield",
    "Lounge",
    "Math Rock",
    "New Romantic",
    "Nu-Breakz",
    "Post-Punk",
    "Post-Rock",
    "Psytrance",
    "Shoegaze",
    "Space Rock",
    "Trop Rock",
    "World Music",
    "Neoclassical",
    "Audiobook",
    "Audio Theatre",
    "Neue Deutsche Welle",
    "Podcast",
    "Indie Rock",
    "G-Funk",
    "Dubstep",
    "Garage Rock",
    "Psybient",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_two_forms_tidy_to_one() {
        assert_eq!(album_date(&[Some("2005"), Some("2005-08-23T07:00:00Z")]), Some("2005".into()));
        assert_eq!(album_date(&[Some("2005-08-23"), Some("2005-08-23T07:00:00Z")]), Some("2005-08-23".into()));
        assert_eq!(album_date(&[Some("2005"), Some("2006")]), None);
        assert_eq!(album_date(&[Some("2005"), Some("2005"), None]), None);
        assert_eq!(album_date(&[]), None);
    }

    #[test]
    fn numeric_genres_are_named() {
        assert_eq!(genre_name(Some("17")).as_deref(), Some("Rock"));
        assert_eq!(genre_name(Some("(13)")).as_deref(), Some("Pop"));
        assert_eq!(genre_name(Some("(17)Rock")).as_deref(), Some("Rock"));
        assert_eq!(genre_name(Some("191")).as_deref(), Some("Psybient"));
        assert_eq!(genre_name(Some("192")), None);
        assert_eq!(genre_name(Some("Rock")), None);
        assert_eq!(genre_name(Some("1234")), None);
        assert_eq!(genre_name(None), None);
    }

    #[test]
    fn square_within_one_percent() {
        assert!(nearly_square(500, 497));
        assert!(nearly_square(1000, 990));
        assert!(!nearly_square(500, 392));
    }

    #[test]
    fn best_of_words_stand_alone() {
        assert!(best_of_title("The Very Best of Someone"));
        assert!(best_of_title("Gold"));
        assert!(!best_of_title("Goldfinger"));
        assert!(!best_of_title("Facelift"));
    }

    #[test]
    fn sort_keys_drop_an_article_and_survive_any_name() {
        let named = |artist: &str| {
            let mut t = crate::read::Track::default();
            t.set_for_test(fields::ALBUM_ARTIST, artist);
            t.set_for_test(fields::ALBUM, "X");
            let f = TrackFile { path: "/m/a/01.flac".into(), seconds: 0.0, kbps: 0, read: Ok(t), lrc: false };
            Album::new("/m/a".into(), vec![f], None, None).sort_key()
        };
        assert!(named("The Alan Parsons Project").starts_with("alan parsons"));
        assert!(named("An Emotional Fish").starts_with("emotional fish"));
        assert!(named("Mötley Crüe").starts_with("mötley"));
        assert!(named("Aö").starts_with("aö"));
        assert!(named("Thé Band").starts_with("thé band"));
        assert!(named("A").starts_with("a "));
    }

    #[test]
    fn numbers_and_totals() {
        assert_eq!(leading(Some("6/9")), 6);
        assert_eq!(leading(None), u32::MAX);
        assert_eq!(total(Some("6/9")), 9);
        assert_eq!(total(Some("6")), 0);
        assert_eq!(leading_or0(Some("99999999999")), u32::MAX);
    }
}
