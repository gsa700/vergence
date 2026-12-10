//! A MusicBrainz lookup, from search to the changes it proposes (spec §3.3;
//! the Avalonia Marginal's Lookup.cs): find, pick a release, choose what to
//! take. The result is a list of changes for Pending; nothing here writes or
//! asks the network ([`crate::online::Web`] does that).
//!
//! MusicBrainz scores every release of an album 100 for a plain artist and
//! title search (Facelift: 28 releases, the first 25 all 100), so the order
//! is Marginal's own: the release the files are already tagged with, then a
//! matching track count, then CD and digital ahead of vinyl and cassette
//! (what files are usually ripped or bought from), then the score.

use std::collections::{HashMap, HashSet};

use vergence_http::json::Value;

use crate::album::{Album, Tone, TrackFile};
use crate::change::{Change, Kind};
use crate::fields::{self, Field};
use crate::online::is_mbid;

/// A release in the search's list.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub date: String,
    pub country: String,
    pub formats: String,
    pub tracks: usize,
    pub label: String,
    pub catalog: String,
    pub barcode: String,
    pub score: i64,
    /// The release the files are tagged with.
    pub tagged: bool,
}

impl Candidate {
    /// "CD · 1990 · Columbia · US", the list's second line.
    pub fn line(&self) -> String {
        join(&[&self.formats, &self.date, &self.label, &self.country])
    }

    /// "CK 46075 · 074644607524", or that there is none.
    pub fn codes(&self) -> String {
        let c = join(&[&self.catalog, &self.barcode]);
        if c.is_empty() { "no catalog number".into() } else { c }
    }
}

/// One track of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MbTrack {
    pub disc: usize,
    pub discs: usize,
    pub number: usize,
    /// Tracks on its disc.
    pub of: usize,
    pub title: String,
    pub artist: String,
    pub length_ms: Option<u64>,
}

/// A release read whole.
#[derive(Debug, Clone, PartialEq)]
pub struct MbRelease {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub date: String,
    pub first_release_date: String,
    pub group: String,
    pub label: String,
    pub catalog: String,
    pub barcode: String,
    pub country: String,
    pub formats: String,
    pub tracks: Vec<MbTrack>,
    pub art_front: bool,
    pub art_back: bool,
}

impl MbRelease {
    /// As a line of the list, for a release read by its ID.
    pub fn candidate(&self, tagged: bool) -> Candidate {
        Candidate {
            id: self.id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            date: self.date.clone(),
            country: self.country.clone(),
            formats: self.formats.clone(),
            tracks: self.tracks.len(),
            label: self.label.clone(),
            catalog: self.catalog.clone(),
            barcode: self.barcode.clone(),
            score: 100,
            tagged,
        }
    }
}

/// One of the album's files (its index) beside the track it was paired with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub file: Option<usize>,
    pub track: Option<usize>,
    pub fit: String,
    pub tone: Tone,
}

/// A line of the "what to take" list: its changes, and whether it starts ticked.
#[derive(Debug, Clone, PartialEq)]
pub struct TakeItem {
    pub label: String,
    pub now: String,
    pub theirs: String,
    pub changes: Vec<Change>,
    pub on: bool,
}

impl TakeItem {
    /// "+ add", "~ change", or "same".
    pub fn mark(&self) -> &'static str {
        if self.changes.is_empty() {
            "same"
        } else if self.changes.iter().all(|c| c.kind() == Kind::Add) {
            "+ add"
        } else {
            "~ change"
        }
    }
}

/// Below this fit nothing starts ticked: the 2-CD "×2: Facelift / Alice in
/// Chains" fits a Facelift rip at 50%, and its year is the compilation's.
pub const GOOD_FIT: u32 = 90;

fn join(parts: &[&str]) -> String {
    parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::text).unwrap_or_default()
}

fn int(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::number).filter(|n| n.is_finite()).map(|n| n as i64)
}

fn objects<'a>(v: &'a Value, key: &str) -> Vec<&'a Value> {
    v.get(key).map(Value::items).unwrap_or_default().into_iter().filter(|x| matches!(x, Value::Object(_))).collect()
}

/// An artist credit as written: names and join phrases ("A feat. B").
fn credit(v: &Value) -> String {
    objects(v, "artist-credit").iter().map(|c| format!("{}{}", text(c, "name"), text(c, "joinphrase"))).collect()
}

fn label_of(r: &Value) -> (String, String) {
    match objects(r, "label-info").first() {
        Some(first) => (first.get("label").map(|l| text(l, "name")).unwrap_or_default(), text(first, "catalog-number")),
        None => (String::new(), String::new()),
    }
}

/// Letters and digits only, lower case.
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A tag's leading number: "3/12" is 3; none is 0.
fn number(s: Option<&str>) -> usize {
    s.map(|s| {
        s.trim().bytes().take_while(u8::is_ascii_digit).fold(0usize, |n, b| n.saturating_mul(10) + (b - b'0') as usize)
    })
    .unwrap_or(0)
}

/// A release ID from a pasted link ("https://musicbrainz.org/release/…") or
/// a bare ID; None for a link to anything else (an artist, a release group).
pub fn release_id_from(text: &str) -> Option<String> {
    let lower = text.trim().to_ascii_lowercase();
    if lower.contains("musicbrainz.org") && !lower.contains("/release/") {
        return None;
    }
    if lower.contains("reid:") {
        return None;
    }
    // The first 36 characters that make an ID (by get: never inside a character).
    lower.char_indices().filter_map(|(i, _)| lower.get(i..i + 36)).find(|s| is_mbid(s)).map(str::to_string)
}

/// The query from the tags: artist and album.
pub fn query(album: &Album) -> String {
    crate::online::search_query(album.artist(), &album.title())
}

/// One release of a search's answer.
pub fn candidate(r: &Value, tagged: Option<&str>) -> Candidate {
    let id = text(r, "id");
    let media = objects(r, "media");
    let mut formats: Vec<(String, usize)> = Vec::new();
    for f in media.iter().map(|m| text(m, "format")).filter(|f| !f.is_empty()) {
        match formats.iter_mut().find(|(n, _)| *n == f) {
            Some((_, c)) => *c += 1,
            None => formats.push((f, 1)),
        }
    }
    let formats =
        formats.into_iter().map(|(f, c)| if c > 1 { format!("{c}×{f}") } else { f }).collect::<Vec<_>>().join(" + ");
    let tracks = int(r, "track-count").map(|n| n.clamp(0, 100_000) as usize).unwrap_or_else(|| {
        media.iter().filter_map(|m| int(m, "track-count")).map(|n| n.clamp(0, 10_000) as usize).sum()
    });
    let (label, catalog) = label_of(r);
    Candidate {
        tagged: tagged.is_some_and(|t| t.eq_ignore_ascii_case(&id)),
        id,
        title: text(r, "title"),
        artist: credit(r),
        date: text(r, "date"),
        country: text(r, "country"),
        formats,
        tracks,
        label,
        catalog,
        barcode: text(r, "barcode"),
        score: int(r, "score").unwrap_or(0),
    }
}

fn format_rank(formats: &str) -> u8 {
    let f = formats.to_ascii_lowercase();
    if f.contains("cd") || f.contains("digital") {
        0
    } else if f.is_empty() {
        1
    } else {
        2
    }
}

/// A search's releases in Marginal's order.
pub fn candidates(search: &Value, album: &Album) -> Vec<Candidate> {
    let tagged = album.field(fields::MUSICBRAINZ_RELEASE);
    let n = album.tracks.len();
    let mut list: Vec<Candidate> =
        objects(search, "releases").into_iter().map(|r| candidate(r, tagged)).filter(|c| is_mbid(&c.id)).collect();
    list.sort_by_key(|c| {
        let date = if c.date.is_empty() { "9999".to_string() } else { c.date.clone() };
        (!c.tagged, c.tracks != n, format_rank(&c.formats), -c.score, date)
    });
    list
}

/// A release read whole (with recordings, artist credits, labels, its group).
pub fn release(r: &Value) -> MbRelease {
    let media = objects(r, "media");
    let mut tracks = Vec::new();
    for medium in &media {
        let disc = int(medium, "position").filter(|&d| d > 0).map_or(1, |d| d as usize);
        let list = objects(medium, "tracks");
        for t in &list {
            let n = int(t, "position").filter(|&n| n > 0).map_or(tracks.len() + 1, |n| n as usize);
            let artist = if t.get("artist-credit").is_some() { credit(t) } else { credit(r) };
            tracks.push(MbTrack {
                disc,
                discs: media.len(),
                number: n,
                of: list.len(),
                title: text(t, "title"),
                artist,
                length_ms: int(t, "length").filter(|&l| l >= 0).map(|l| l as u64),
            });
        }
    }
    let group = r.get("release-group");
    let (label, catalog) = label_of(r);
    let art = r.get("cover-art-archive");
    let flag = |k: &str| art.and_then(|a| a.get(k)).and_then(Value::bool).unwrap_or(false);
    let mut formats: Vec<String> = Vec::new();
    for f in media.iter().map(|m| text(m, "format")).filter(|f| !f.is_empty()) {
        if !formats.contains(&f) {
            formats.push(f);
        }
    }
    MbRelease {
        id: text(r, "id"),
        title: text(r, "title"),
        artist: credit(r),
        date: text(r, "date"),
        first_release_date: group.map(|g| text(g, "first-release-date")).unwrap_or_default(),
        group: group.map(|g| text(g, "id")).filter(|g| is_mbid(g)).unwrap_or_default(),
        label,
        catalog,
        barcode: text(r, "barcode"),
        country: text(r, "country"),
        formats: formats.join(" + "),
        tracks,
        art_front: flag("front"),
        art_back: flag("back"),
    }
}

/// Each file with its track: by disc and track number from the tags, or in
/// order when the files carry no numbers. Lengths within 2 s fit, within 5 s
/// are a doubt, more a misfit (Deadwax allows 3 s against a disc's TOC).
pub fn pair(album: &Album, release: &MbRelease) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let mut used = HashSet::new();
    let numbered = album.tracks.iter().all(|t| number(t.get(fields::TRACK)) > 0);
    for (i, file) in album.tracks.iter().enumerate() {
        let track = if numbered {
            let disc = number(file.get(fields::DISC)).max(1);
            let n = number(file.get(fields::TRACK));
            release.tracks.iter().position(|t| t.disc == disc && t.number == n)
        } else {
            (i < release.tracks.len()).then_some(i)
        };
        match track {
            Some(t) if used.insert(t) => pairs.push(judge(i, file, t, &release.tracks[t])),
            _ => pairs.push(Pair { file: Some(i), track: None, fit: "no track".into(), tone: Tone::Missing }),
        }
    }
    for t in (0..release.tracks.len()).filter(|t| !used.contains(t)) {
        pairs.push(Pair { file: None, track: Some(t), fit: "no file".into(), tone: Tone::Note });
    }
    pairs
}

fn judge(i: usize, file: &TrackFile, t: usize, track: &MbTrack) -> Pair {
    let pair = |fit: String, tone| Pair { file: Some(i), track: Some(t), fit, tone };
    let Some(ms) = track.length_ms else { return pair("no length".into(), Tone::Note) };
    let diff = (file.seconds - ms as f64 / 1000.0).round() as i64;
    let title = file.get(fields::TITLE).unwrap_or("");
    let title_fit = if title == track.title {
        None
    } else if plain(title) == plain(&track.title) {
        Some("title case differs")
    } else {
        Some("title differs")
    };
    let tone = match diff.abs() {
        0..=2 => Tone::Clean,
        3..=5 => Tone::Fixable,
        _ => Tone::Missing,
    };
    let length = match diff {
        0 => "exact".to_string(),
        d if d > 0 => format!("+{d} s"),
        d => format!("−{} s", -d),
    };
    match (title_fit, tone) {
        (Some(f), Tone::Clean) => pair(f.into(), Tone::Fixable),
        (_, Tone::Clean) => pair(length, Tone::Clean),
        (_, tone) => pair(format!("length {length}"), tone),
    }
}

/// How well a release fits: the share of files paired within 5 s, counting
/// its tracks no file has against it.
pub fn fit_percent(pairs: &[Pair]) -> u32 {
    let files = pairs.iter().filter(|p| p.file.is_some()).count();
    if files == 0 {
        return 0;
    }
    let good = pairs
        .iter()
        .filter(|p| p.file.is_some() && p.track.is_some() && p.tone != Tone::Missing && !p.fit.starts_with("length"))
        .count();
    let extra = pairs.iter().filter(|p| p.file.is_none()).count();
    (100.0 * good as f64 / (files + extra) as f64).round() as u32
}

/// The list of what to take (spec §3.3). Label starts unticked (a reissue's
/// label is not the album's); `first_release` picks the year: the album's
/// first release, or this pressing.
pub fn take(album: &Album, release: &MbRelease, pairs: &[Pair], first_release: bool) -> Vec<TakeItem> {
    let paired: HashMap<usize, &MbTrack> =
        pairs.iter().filter_map(|p| Some((p.file?, &release.tracks[p.track?]))).collect();
    let date = if first_release && !release.first_release_date.is_empty() {
        &release.first_release_date
    } else {
        &release.date
    };
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    let per = |f: &dyn Fn(&MbTrack) -> String| -> Vec<Option<String>> {
        (0..album.tracks.len()).map(|i| paired.get(&i).map(|t| f(t))).collect()
    };
    let all = |v: Option<String>| vec![v; album.tracks.len()];
    let year_label = if first_release { "Year (first release)" } else { "Year (this pressing)" };
    vec![
        item(album, "Track titles", fields::TITLE, per(&|t| t.title.clone()), true, true),
        item(album, "Track artists", fields::ARTIST, per(&|t| t.artist.clone()), true, true),
        item(album, "Track numbers", fields::TRACK, per(&|t| format!("{}/{}", t.number, t.of)), true, true),
        item(album, "Disc", fields::DISC, per(&|t| format!("{}/{}", t.disc, t.discs)), true, false),
        item(album, "Album", fields::ALBUM, all(some(&release.title)), true, false),
        item(album, "Album artist", fields::ALBUM_ARTIST, all(some(&release.artist)), true, false),
        item(album, year_label, fields::DATE, all(some(date)), true, false),
        item(album, "Original date", fields::ORIGINAL_DATE, all(some(&release.first_release_date)), true, false),
        item(album, "Label", fields::LABEL, all(some(&release.label)), false, false),
        item(album, "Catalog no.", fields::CATALOG_NUMBER, all(some(&release.catalog)), true, false),
        item(album, "Barcode", fields::BARCODE, all(some(&release.barcode)), true, false),
        item(album, "MusicBrainz release", fields::MUSICBRAINZ_RELEASE, all(some(&release.id)), true, false),
        item(
            album,
            "MusicBrainz release group",
            fields::MUSICBRAINZ_RELEASE_GROUP,
            all(some(&release.group)),
            true,
            false,
        ),
    ]
}

/// One line: the change for each file whose value differs. Theirs only where
/// MusicBrainz has a value: a lookup never removes anything.
fn item(album: &Album, label: &str, field: Field, theirs: Vec<Option<String>>, on: bool, per_track: bool) -> TakeItem {
    let mut changes = Vec::new();
    for (t, v) in album.tracks.iter().zip(&theirs) {
        let Some(v) = v.as_ref().map(|v| v.trim()).filter(|v| !v.is_empty()) else { continue };
        if t.tags().is_none_or(|g| g.read_only.is_some()) {
            continue;
        }
        let now = t.get(field);
        if now != Some(v) {
            changes.push(Change::set_field(&t.path, field, now.map(str::to_string), Some(v.to_string())));
        }
    }
    let summary = |values: Vec<Option<&str>>| {
        let mut distinct: Vec<&str> = Vec::new();
        for v in values.into_iter().map(|v| v.unwrap_or("(none)")) {
            if !distinct.contains(&v) {
                distinct.push(v);
            }
        }
        if distinct.len() == 1 { distinct[0].to_string() } else { format!("{} values", distinct.len()) }
    };
    let now =
        if per_track { "per track".to_string() } else { summary(album.tracks.iter().map(|t| t.get(field)).collect()) };
    let theirs_text = if per_track {
        if changes.is_empty() { "same".into() } else { format!("{} of {} differ", changes.len(), album.tracks.len()) }
    } else {
        summary(album.tracks.iter().zip(&theirs).map(|(t, v)| v.as_deref().or(t.get(field))).collect())
    };
    let on = on && !changes.is_empty();
    TakeItem { label: label.into(), now, theirs: theirs_text, changes, on }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::Track;
    use vergence_http::json;

    fn album(tracks: &[(&str, &str, f64)]) -> Album {
        let files = tracks
            .iter()
            .enumerate()
            .map(|(i, (n, title, secs))| {
                let mut t = Track::default();
                t.set_for_test(fields::TITLE, title);
                t.set_for_test(fields::ARTIST, "Alice in Chains");
                t.set_for_test(fields::ALBUM_ARTIST, "Alice in Chains");
                t.set_for_test(fields::ALBUM, "Facelift");
                if !n.is_empty() {
                    t.set_for_test(fields::TRACK, n);
                }
                TrackFile { path: format!("/m/a/{i:02}.flac").into(), seconds: *secs, kbps: 0, read: Ok(t), lrc: false }
            })
            .collect();
        Album::new("/m/a".into(), files, None, None)
    }

    const RELEASE: &str = r#"{"id":"0f1a0f1a-0000-4000-8000-000000000001","title":"Facelift",
        "artist-credit":[{"name":"Alice in Chains","joinphrase":""}],"date":"1990-08-21","country":"US","barcode":"074644607524",
        "label-info":[{"catalog-number":"CK 46075","label":{"name":"Columbia"}}],
        "release-group":{"id":"0f1a0f1a-0000-4000-8000-0000000000aa","first-release-date":"1990-08-21"},
        "cover-art-archive":{"front":true,"back":false},
        "media":[{"position":1,"format":"CD","tracks":[
          {"position":1,"title":"We Die Young","length":152000},
          {"position":2,"title":"Man in the Box","length":286000},
          {"position":3,"title":"Sea of Sorrow","length":349000,
           "artist-credit":[{"name":"Alice in Chains","joinphrase":" feat. "},{"name":"Someone","joinphrase":""}]}]}]}"#;

    #[test]
    fn a_release_reads_whole() {
        let r = release(&json::parse(RELEASE.as_bytes()).unwrap());
        assert_eq!(r.tracks.len(), 3);
        assert_eq!(r.tracks[2].artist, "Alice in Chains feat. Someone");
        assert_eq!(r.tracks[0].artist, "Alice in Chains", "the release's credit when the track has none");
        assert_eq!((r.label.as_str(), r.catalog.as_str()), ("Columbia", "CK 46075"));
        assert!(r.art_front && !r.art_back);
        assert_eq!(r.group, "0f1a0f1a-0000-4000-8000-0000000000aa");
        assert_eq!(r.candidate(false).line(), "CD · 1990-08-21 · Columbia · US");
    }

    #[test]
    fn files_pair_by_number_and_length() {
        let r = release(&json::parse(RELEASE.as_bytes()).unwrap());
        let a = album(&[("1", "We Die Young", 152.4), ("2", "man in the box", 287.0), ("3/3", "Sea Of Sorrow", 360.0)]);
        let p = pair(&a, &r);
        assert_eq!(p.len(), 3);
        assert_eq!((p[0].fit.as_str(), p[0].tone), ("exact", Tone::Clean));
        assert_eq!((p[1].fit.as_str(), p[1].tone), ("title case differs", Tone::Fixable));
        assert_eq!((p[2].fit.as_str(), p[2].tone), ("length +11 s", Tone::Missing));
        assert_eq!(fit_percent(&p), 67);
        // Two files, three tracks: one with no file.
        let a = album(&[("", "x", 152.0), ("", "y", 286.0)]);
        let p = pair(&a, &r);
        assert_eq!(p.len(), 3);
        assert_eq!(p[2].fit, "no file");
        assert_eq!(fit_percent(&p), 67, "in order when the files carry no numbers");
    }

    #[test]
    fn what_to_take_changes_only_what_differs_and_never_removes() {
        let r = release(&json::parse(RELEASE.as_bytes()).unwrap());
        let a = album(&[("1", "We Die Young", 152.0), ("2", "man in the box", 286.0), ("3", "Sea of Sorrow", 349.0)]);
        let p = pair(&a, &r);
        let items = take(&a, &r, &p, true);
        let get = |l: &str| items.iter().find(|i| i.label.starts_with(l)).unwrap();
        assert_eq!(get("Track titles").changes.len(), 1);
        assert_eq!(get("Track titles").theirs, "1 of 3 differ");
        assert_eq!(get("Album").mark(), "same");
        assert!(!get("Album").on, "nothing to change: not ticked");
        assert_eq!(get("Track numbers").changes[0].to.as_deref(), Some("1/3"));
        assert_eq!(get("Label").mark(), "+ add");
        assert!(!get("Label").on, "a label starts unticked");
        assert!(get("Catalog no.").on);
        assert_eq!(get("Year (first").theirs, "1990-08-21");
        assert!(get("Track artists").changes.iter().all(|c| c.to.is_some()));
    }

    #[test]
    fn ids_from_links_and_the_search_order() {
        let id = "0f1a0f1a-0000-4000-8000-000000000001";
        assert_eq!(release_id_from(&format!("https://musicbrainz.org/release/{id}")).as_deref(), Some(id));
        assert_eq!(release_id_from(&id.to_uppercase()).as_deref(), Some(id));
        assert_eq!(release_id_from(&format!("https://musicbrainz.org/release-group/{id}")), None);
        assert_eq!(release_id_from("artist:\"Ratt\""), None);
        assert_eq!(release_id_from("Été"), None);
        let a = album(&[("1", "a", 1.0), ("2", "b", 1.0), ("3", "c", 1.0)]);
        let search = json::parse(
            br#"{"releases":[
            {"id":"00000000-0000-4000-8000-000000000001","title":"Facelift","score":100,"track-count":12,"media":[{"format":"CD"}]},
            {"id":"00000000-0000-4000-8000-000000000002","title":"Facelift","score":100,"track-count":3,"media":[{"format":"Cassette"}]},
            {"id":"00000000-0000-4000-8000-000000000003","title":"Facelift","score":90,"track-count":3,"media":[{"format":"CD"},{"format":"CD"}]},
            {"id":"not an id","title":"x"}]}"#,
        )
        .unwrap();
        let c = candidates(&search, &a);
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].id.chars().last(), Some('3'), "three tracks, on CD");
        assert_eq!(c[0].formats, "2×CD");
        assert_eq!(c[1].id.chars().last(), Some('2'));
        assert_eq!(c[2].codes(), "no catalog number");
    }
}
