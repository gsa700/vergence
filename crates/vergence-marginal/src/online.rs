//! Marginal on the network: MusicBrainz and the Cover Art Archive, for the
//! art picker (and the lookup after it), and LRCLIB for lyrics. The Avalonia Marginal's
//! MusicBrainzClient and CoverArtArchive, which carry what Deadwax learned:
//!
//!   * Asked only when the person asks (opening the art picker), never in
//!     the background (APP-21).
//!   * MusicBrainz the way it asks: a real User-Agent ([`AGENT`]), at most
//!     one request a second, a 503 ("slow down") tried again after a longer
//!     pause. Only a 404 means "no such thing".
//!   * A release's image INDEX, never the /front or /back shortcuts: an
//!     editor can flag one image Front and Back, and the shortcut then serves
//!     the cover as the back. An image typed Front is never a back here.
//!   * The archive is flaky: a 5xx or a dropped connection is tried once
//!     more; only a 404 (or the 400 it answers for what it cannot serve)
//!     means "none"; a failure is said as one, never as "no art".
//!   * Only the archive's own hosts are asked, on every redirect too
//!     (coverartarchive.org sends the index and images on to archive.org and its
//!     storage hosts); a
//!     download is limited in size and time; what comes back that is not a
//!     JPEG or a PNG (an error page) is not a picture.
//!
//!   * LRCLIB (lrclib.net, free, community-run) is asked only for what the
//!     lookup needs: artist, title, album, length. "Not found" (404) is not
//!     "not answering": a 5xx or a dropped connection is LRCLIB failing,
//!     tried three times (2 s, then 6 s apart: two 503s 2 s apart once ended
//!     a whole album's search), never said as "no lyrics". A match is used
//!     without asking only when length agrees within 2 s and artist and
//!     title agree ([`fit`]); a live version is the usual misfit.
//!
//! HTTPS through Vergence's own client (vergence-http) and its confined TLS
//! helper (vergence-tls). Every answer is untrusted: the JSON reader is
//! vergence-http's, and the pictures are decoded in the decode helper by
//! whoever shows them.
//!
//! Start reading: [`Web`]; the parsing ([`parse_index`], [`editions`],
//! [`best_release`]) is pure and tested apart.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vergence_http::json::{self, Value};
use vergence_http::{Error, Options, Url};

/// What Marginal calls itself to MusicBrainz and the archive.
pub const AGENT: &str =
    concat!("Marginal-for-Vergence/", env!("CARGO_PKG_VERSION"), " ( https://github.com/gsa700/vergence )");
/// The largest picture downloaded.
pub const MAX_IMAGE: u64 = 32 << 20;
/// The largest JSON answer read.
pub const MAX_JSON: u64 = 8 << 20;
/// Other editions whose art is shown, at most.
pub const MAX_EDITIONS: usize = 8;
/// The pause between two MusicBrainz requests.
const PACE: Duration = Duration::from_millis(1100);
const MUSICBRAINZ: &str = "https://musicbrainz.org/ws/2/";
const ARCHIVE: &str = "https://coverartarchive.org/";
const LRCLIB: &str = "https://lrclib.net/api/";
/// The most seconds a lyric's length may differ and still be used unasked.
pub const AUTO_SECONDS: i64 = 2;
/// The longest a track may be and still be believed: a day.
const MAX_DURATION: f64 = 86_400.0;

/// One answer of LRCLIB's.
#[derive(Debug, Clone, PartialEq)]
pub struct LrcResult {
    pub id: i64,
    pub track: String,
    pub artist: String,
    pub album: String,
    /// Seconds; 0 when not given or not believable.
    pub duration: f64,
    pub instrumental: bool,
    pub plain: Option<String>,
    pub synced: Option<String>,
}

impl LrcResult {
    /// The lyrics to use: the synced ones when there are.
    pub fn text(&self) -> &str {
        self.synced.as_deref().or(self.plain.as_deref()).unwrap_or("")
    }
}

/// How a result fits a track.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricsFit {
    pub result: LrcResult,
    /// Its length less the track's, in whole seconds.
    pub seconds: i64,
    /// Artist and title agree (letters and digits, any case).
    pub names: bool,
    /// May be used without asking.
    pub automatic: bool,
}

impl LyricsFit {
    /// "length +3 s · other title or artist".
    pub fn words(&self) -> String {
        let length = if self.result.duration <= 0.0 {
            "length unknown".to_string()
        } else if self.seconds == 0 {
            "length ±0 s".to_string()
        } else if self.seconds > 0 {
            format!("length +{} s", self.seconds)
        } else {
            format!("length −{} s", -self.seconds)
        };
        if self.names { length } else { format!("{length} · other title or artist") }
    }
}

/// Which picture of a release an image is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Front,
    Back,
}

/// One image the archive holds for a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveImage {
    pub slot: Slot,
    /// The archive's small version (250 px), for the list.
    pub thumbnail: String,
    /// The image itself, downloaded when it is picked.
    pub image: String,
}

/// A release a search found, or the files are tagged with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub id: String,
    /// Its release group, when the answer said.
    pub group: Option<String>,
    /// "1990 US CD".
    pub edition: String,
}

/// The network, for one sitting: a TLS connector and MusicBrainz's pace.
pub struct Web {
    opts: Options,
    last: Mutex<Option<Instant>>,
}

impl Web {
    /// None when the TLS helper is not installed (HTTPS cannot be spoken).
    pub fn new() -> Option<Web> {
        Web::named(AGENT)
    }

    /// The same, for another of Vergence's apps: each says its own name to
    /// the services it asks.
    pub fn named(agent: &str) -> Option<Web> {
        let tls = vergence_tls::Tls::system()?;
        let opts = Options {
            agent: agent.into(),
            tls: Some(Arc::new(tls)),
            connect: Duration::from_secs(10),
            answer: Duration::from_secs(60),
            public_only: true,
            redirect_hosts: vec!["coverartarchive.org".into(), "archive.org".into(), "*.archive.org".into()],
            ..Options::default()
        };
        Some(Web { opts, last: Mutex::new(None) })
    }

    /// GET with the archive's rules: Some(body) for a 2xx, None for a 404 or
    /// 400, an error (in words) for anything else after one more try.
    fn get(&self, url: &str, max: u64, headers: &[(&str, &str)]) -> Result<Option<Vec<u8>>, String> {
        let url = Url::parse(url).map_err(|e| e.to_string())?;
        let opts = Options {
            max_body: max,
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..self.opts.clone()
        };
        let mut why = String::from("gave up");
        for attempt in 1..=2 {
            match vergence_http::get(&url, &opts) {
                Ok(r) => match r.status() {
                    200..=299 => return r.bytes().map(Some).map_err(|e| e.to_string()),
                    400 | 404 => return Ok(None),
                    s if s < 500 => return Err(format!("answered {s}")),
                    s => why = format!("answered {s}"),
                },
                Err(e @ (Error::Redirect(_) | Error::TooLarge | Error::Url(_) | Error::NoTls)) => {
                    return Err(e.to_string());
                }
                Err(e) => why = e.to_string(),
            }
            if attempt < 2 {
                std::thread::sleep(Duration::from_secs(3));
            }
        }
        Err(why)
    }

    /// A MusicBrainz answer, paced; None for a 404.
    fn musicbrainz(&self, path: &str) -> Result<Option<Value>, String> {
        let url = format!("{MUSICBRAINZ}{path}");
        for attempt in 1..=4u32 {
            {
                let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(t) = *last {
                    let wait = (t + PACE).saturating_duration_since(Instant::now());
                    std::thread::sleep(wait);
                }
                *last = Some(Instant::now());
            }
            match self.get(&url, MAX_JSON, &[("Accept", "application/json")]) {
                Ok(Some(body)) => {
                    return json::parse(&body)
                        .map(Some)
                        .map_err(|_| "MusicBrainz sent something that is not an answer".to_string());
                }
                Ok(None) => return Ok(None),
                // "Slow down": a longer pause each time.
                Err(e) if e.contains("503") && attempt < 4 => std::thread::sleep(PACE * (attempt * 2)),
                Err(e) => return Err(e),
            }
        }
        Err("MusicBrainz is busy".into())
    }

    /// The release a search finds for this album, when there is one.
    pub fn search_release(&self, artist: &str, title: &str, tracks: usize) -> Result<Option<Release>, String> {
        let query = search_query(artist, title);
        let answer =
            self.musicbrainz(&format!("release/?query={}&fmt=json&limit=25", vergence_http::encode(&query)))?;
        Ok(answer.and_then(|a| best_release(&a, artist, title, tracks)))
    }

    /// A release's group, asked of MusicBrainz (when the tags lack it).
    pub fn release_group(&self, release: &str) -> Result<Option<String>, String> {
        if !is_mbid(release) {
            return Ok(None);
        }
        let answer = self.musicbrainz(&format!("release/{release}?inc=release-groups&fmt=json"))?;
        Ok(answer.and_then(|a| a.get("release-group")?.get("id")?.text()).filter(|g| is_mbid(g)))
    }

    /// The other editions of a release group that the archive has art for,
    /// nearest the files' own first.
    pub fn editions(&self, group: &str, ours: Option<&str>) -> Result<Vec<(String, String)>, String> {
        if !is_mbid(group) {
            return Ok(Vec::new());
        }
        let answer = self.musicbrainz(&format!("release?release-group={group}&inc=media&limit=100&fmt=json"))?;
        Ok(answer.map(|a| editions(&a, ours)).unwrap_or_default())
    }

    /// MusicBrainz's releases for a search (Lucene syntax), 25 at most.
    pub fn search_releases(&self, query: &str) -> Result<Option<Value>, String> {
        self.musicbrainz(&format!("release/?query={}&fmt=json&limit=25", vergence_http::encode(query)))
    }

    /// One release whole: its tracks, credits, labels and group.
    pub fn release(&self, id: &str) -> Result<Option<Value>, String> {
        if !is_mbid(id) {
            return Ok(None);
        }
        self.musicbrainz(&format!("release/{id}?inc=recordings+artist-credits+labels+release-groups+media&fmt=json"))
    }

    /// A release's images, as the archive's index lists them; None when the
    /// archive has none for it.
    pub fn index(&self, release: &str) -> Result<Option<Vec<ArchiveImage>>, String> {
        if !is_mbid(release) {
            return Ok(None);
        }
        match self.get(&format!("{ARCHIVE}release/{release}/"), MAX_JSON, &[("Accept", "application/json")])? {
            Some(body) => {
                let v = json::parse(&body).map_err(|_| "an index that cannot be read".to_string())?;
                Ok(Some(parse_index(&v)))
            }
            None => Ok(None),
        }
    }

    /// LRCLIB: Some(body), None for a 404, or why it did not answer.
    fn lrclib(&self, path: &str) -> Result<Option<Value>, String> {
        let url = Url::parse(&format!("{LRCLIB}{path}")).map_err(|e| e.to_string())?;
        let opts = Options { max_body: MAX_JSON, redirect_hosts: Vec::new(), ..self.opts.clone() };
        let mut why = String::new();
        for wait in [Some(2), Some(6), None] {
            match vergence_http::get(&url, &opts) {
                Ok(r) => match r.status() {
                    200..=299 => {
                        let body = r.bytes().map_err(|e| format!("LRCLIB: {e}"))?;
                        return json::parse(&body)
                            .map(Some)
                            .map_err(|_| "LRCLIB sent something that is not an answer".to_string());
                    }
                    404 => return Ok(None),
                    s if s < 500 => return Err(format!("LRCLIB answered {s}")),
                    s => why = format!("LRCLIB answered {s}"),
                },
                Err(e @ (Error::Redirect(_) | Error::TooLarge | Error::Url(_) | Error::NoTls)) => {
                    return Err(format!("LRCLIB: {e}"));
                }
                Err(e) => why = format!("LRCLIB is not answering ({e})"),
            }
            if let Some(w) = wait {
                std::thread::sleep(Duration::from_secs(w));
            }
        }
        Err(why)
    }

    /// LRCLIB's own best match for exactly this track, or None.
    pub fn lyrics_get(
        &self,
        artist: &str,
        title: &str,
        album: &str,
        seconds: f64,
    ) -> Result<Option<LrcResult>, String> {
        let e = vergence_http::encode;
        let path = format!(
            "get?artist_name={}&track_name={}&album_name={}&duration={}",
            e(artist),
            e(title),
            e(album),
            seconds.round().max(0.0) as u64
        );
        Ok(self.lrclib(&path)?.filter(|v| matches!(v, Value::Object(_))).map(|v| lrc_result(&v)))
    }

    /// Every result for an artist and title, any album and length.
    pub fn lyrics_search(&self, artist: &str, title: &str) -> Result<Vec<LrcResult>, String> {
        let e = vergence_http::encode;
        let path = format!("search?artist_name={}&track_name={}", e(artist), e(title));
        let answer = self.lrclib(&path)?;
        Ok(answer
            .map(|v| v.items().into_iter().filter(|i| matches!(i, Value::Object(_))).map(lrc_result).collect())
            .unwrap_or_default())
    }

    /// A track asked about: the exact match first, then a search when that
    /// is not one to use unasked. Best first, at most six.
    pub fn lyrics_for(&self, artist: &str, title: &str, album: &str, seconds: f64) -> Result<Vec<LyricsFit>, String> {
        let mut results = Vec::new();
        if let Some(r) = self.lyrics_get(artist, title, album, seconds)? {
            results.push(r);
        }
        if !results.iter().any(|r| fit(r, artist, title, seconds).automatic) {
            for r in self.lyrics_search(artist, title)? {
                if results.iter().all(|x| x.id != r.id) {
                    results.push(r);
                }
            }
        }
        let mut ranked = rank(results, artist, title, seconds);
        ranked.truncate(6);
        Ok(ranked)
    }

    /// A picture from the archive; None when it is gone or is not a JPEG or PNG.
    pub fn image(&self, url: &str) -> Result<Option<Vec<u8>>, String> {
        if !is_archive_url(url) {
            return Err("not an address of the archive".into());
        }
        Ok(self.get(url, MAX_IMAGE, &[])?.filter(|b| is_picture(b)))
    }
}

fn is_picture(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF]) || b.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// One of LRCLIB's answers. A duration that is not a believable track
/// length counts as none, so a fit is never taken on it.
pub fn lrc_result(v: &Value) -> LrcResult {
    let text = |k: &str| v.get(k).and_then(Value::text).unwrap_or_default();
    let lyric = |k: &str| Some(text(k)).filter(|t| !t.trim().is_empty());
    let duration =
        v.get("duration").and_then(Value::number).filter(|d| d.is_finite() && *d > 0.0 && *d <= MAX_DURATION);
    LrcResult {
        id: v.get("id").and_then(Value::number).filter(|n| n.is_finite()).map_or(0, |n| n as i64),
        track: text("trackName"),
        artist: text("artistName"),
        album: text("albumName"),
        duration: duration.unwrap_or(0.0),
        instrumental: v.get("instrumental").and_then(Value::bool).unwrap_or(false),
        plain: lyric("plainLyrics"),
        synced: lyric("syncedLyrics"),
    }
}

fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// How `r` fits a track of `seconds` called `title` by `artist`.
pub fn fit(r: &LrcResult, artist: &str, title: &str, seconds: f64) -> LyricsFit {
    let known = r.duration > 0.0;
    let diff = if known { (r.duration - seconds).round().clamp(-MAX_DURATION, MAX_DURATION) as i64 } else { 0 };
    let names = letters(&r.artist) == letters(artist) && letters(&r.track) == letters(title);
    let has = r.synced.is_some() || r.plain.is_some() || r.instrumental;
    LyricsFit {
        result: r.clone(),
        seconds: diff,
        names,
        automatic: known && diff.abs() <= AUTO_SECONDS && names && has,
    }
}

/// Results for a track, best first: fits to use unasked, then synced, then
/// the nearest length.
pub fn rank(results: Vec<LrcResult>, artist: &str, title: &str, seconds: f64) -> Vec<LyricsFit> {
    let mut fits: Vec<LyricsFit> = results.iter().map(|r| fit(r, artist, title, seconds)).collect();
    fits.sort_by_key(|f| (!f.automatic, f.result.synced.is_none(), f.seconds.abs()));
    fits
}

/// A MusicBrainz ID: 8-4-4-4-12 hexadecimal digits.
pub fn is_mbid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && parts.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// An HTTPS address on the archive's own hosts.
pub fn is_archive_url(url: &str) -> bool {
    let Ok(u) = Url::parse(url) else { return false };
    u.https
        && u.port == 443
        && vergence_http::host_allowed(
            &u.host,
            &["coverartarchive.org".into(), "archive.org".into(), "*.archive.org".into()],
        )
}

/// The archive's addresses come as http://; asked as https://.
fn https(url: &str) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    }
}

/// The front and back images in a release's index. Booklet pages and
/// others are left out for now.
pub fn parse_index(index: &Value) -> Vec<ArchiveImage> {
    let mut out = Vec::new();
    for image in index.get("images").map(Value::items).unwrap_or_default() {
        let types: Vec<String> =
            image.get("types").map(Value::items).unwrap_or_default().iter().filter_map(|t| t.text()).collect();
        let flag = |k: &str| image.get(k).and_then(Value::bool).unwrap_or(false);
        let front = types.iter().any(|t| t == "Front") || flag("front");
        let back = !front && (flag("back") || types.iter().any(|t| t == "Back"));
        if !front && !back {
            continue;
        }
        let Some(full) = image.get("image").and_then(Value::text).map(|u| https(&u)).filter(|u| is_archive_url(u))
        else {
            continue;
        };
        let thumbs = image.get("thumbnails");
        let thumb = thumbs
            .and_then(|t| t.get("250").or_else(|| t.get("small")))
            .and_then(Value::text)
            .map(|u| https(&u))
            .filter(|u| is_archive_url(u))
            .unwrap_or_else(|| full.clone());
        out.push(ArchiveImage { slot: if front { Slot::Front } else { Slot::Back }, thumbnail: thumb, image: full });
    }
    out
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::text).unwrap_or_default()
}

fn year(date: &str) -> Option<i32> {
    date.get(..4)?.parse().ok()
}

/// "1990 US CD" for a release.
pub fn edition_of(r: &Value) -> String {
    let date = text(r, "date");
    let mut formats: Vec<String> = Vec::new();
    for m in r.get("media").map(Value::items).unwrap_or_default() {
        let f = text(m, "format");
        if !f.is_empty() && !formats.contains(&f) {
            formats.push(f);
        }
    }
    let parts = [date.get(..4).unwrap_or("").to_string(), text(r, "country"), formats.join("+")];
    let words = parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" ");
    if words.is_empty() { "another edition".into() } else { words }
}

/// The editions in a release browse that the archive has art for, but
/// `ours`: the same country first, then the nearest year, then the earliest.
pub fn editions(browse: &Value, ours: Option<&str>) -> Vec<(String, String)> {
    let all: Vec<&Value> = browse.get("releases").map(Value::items).unwrap_or_default();
    let me = all.iter().find(|r| Some(text(r, "id").as_str()) == ours);
    let my_country = me.map(|r| text(r, "country")).filter(|c| !c.is_empty());
    let my_year = me.and_then(|r| year(&text(r, "date")));
    let mut list: Vec<(&Value, String)> = all
        .iter()
        .filter(|r| {
            let id = text(r, "id");
            let art =
                r.get("cover-art-archive").and_then(|c| c.get("count")).and_then(Value::number).unwrap_or(0.0) > 0.0;
            art && is_mbid(&id) && Some(id.as_str()) != ours
        })
        .map(|r| (*r, text(r, "date")))
        .collect();
    list.sort_by_key(|(r, date)| {
        let country = (my_country.is_some() && my_country == Some(text(r, "country"))) as u8;
        let near = match (year(date), my_year) {
            (Some(y), Some(m)) => (y - m).abs(),
            _ => 999,
        };
        (1 - country, near, if date.is_empty() { "9999".to_string() } else { date.clone() })
    });
    list.into_iter().take(MAX_EDITIONS).map(|(r, _)| (text(r, "id"), edition_of(r))).collect()
}

/// MusicBrainz's search for an album: artist and title, quoted.
pub fn search_query(artist: &str, title: &str) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    if artist.is_empty() {
        format!("release:\"{}\"", esc(title))
    } else {
        format!("artist:\"{}\" AND release:\"{}\"", esc(artist), esc(title))
    }
}

/// Letters and digits only, lower case: titles compared as a reader would.
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The release a search found for an album, when it is surely that album:
/// its title and artist (letters and digits, case aside), as many tracks as
/// the folder has; of those, a CD or digital release first, then
/// MusicBrainz's score, then the earliest. None when nothing fits so well.
pub fn best_release(search: &Value, artist: &str, title: &str, tracks: usize) -> Option<Release> {
    let credit = |r: &Value| -> String {
        r.get("artist-credit")
            .map(Value::items)
            .unwrap_or_default()
            .iter()
            .map(|c| format!("{}{}", text(c, "name"), text(c, "joinphrase")))
            .collect()
    };
    let count = |r: &Value| -> usize {
        r.get("track-count").and_then(Value::number).map(|n| n as usize).unwrap_or_else(|| {
            r.get("media")
                .map(Value::items)
                .unwrap_or_default()
                .iter()
                .filter_map(|m| m.get("track-count").and_then(Value::number))
                .map(|n| n.clamp(0.0, 10_000.0) as usize)
                .sum()
        })
    };
    let rank = |r: &Value| -> u8 {
        let f: String =
            r.get("media").map(Value::items).unwrap_or_default().iter().map(|m| text(m, "format")).collect();
        if f.contains("CD") || f.contains("Digital") {
            0
        } else if f.is_empty() {
            1
        } else {
            2
        }
    };
    let mut fits: Vec<&Value> = search
        .get("releases")
        .map(Value::items)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| {
            is_mbid(&text(r, "id"))
                && plain(&text(r, "title")) == plain(title)
                && plain(&credit(r)) == plain(artist)
                && count(r) == tracks
        })
        .collect();
    fits.sort_by_key(|r| {
        let score = r.get("score").and_then(Value::number).unwrap_or(0.0) as i64;
        let date = text(r, "date");
        (rank(r), -score, if date.is_empty() { "9999".to_string() } else { date })
    });
    let r = fits.first()?;
    Some(Release {
        id: text(r, "id"),
        group: r.get("release-group").and_then(|g| g.get("id")).and_then(Value::text).filter(|g| is_mbid(g)),
        edition: edition_of(r),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(s: &str) -> Value {
        json::parse(s.as_bytes()).unwrap()
    }

    const A: &str = "11111111-2222-3333-4444-555555555555";
    const B: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    const C: &str = "99999999-8888-7777-6666-555555555555";

    #[test]
    fn mbids_and_archive_addresses() {
        assert!(is_mbid(A));
        assert!(!is_mbid("11111111-2222-3333-4444-55555555555"));
        assert!(!is_mbid("../../etc/passwd"));
        assert!(is_archive_url("https://coverartarchive.org/release/x/1.jpg"));
        assert!(is_archive_url("https://ia800504.us.archive.org/x.jpg"));
        assert!(!is_archive_url("http://coverartarchive.org/release/x/1.jpg"), "plain HTTP is not asked");
        assert!(!is_archive_url("https://coverartarchive.org.evil.example/x.jpg"));
        assert!(!is_archive_url("https://coverartarchive.org:8443/x.jpg"));
    }

    #[test]
    fn the_index_gives_front_and_back_and_a_front_is_never_a_back() {
        let index = j(r#"{"images": [
            {"types": ["Front", "Back"], "front": true, "back": true,
             "image": "http://coverartarchive.org/release/r/1.jpg",
             "thumbnails": {"250": "http://coverartarchive.org/release/r/1-250.jpg"}},
            {"types": ["Back"], "front": false, "back": true,
             "image": "http://coverartarchive.org/release/r/2.jpg", "thumbnails": {}},
            {"types": ["Booklet"], "image": "http://coverartarchive.org/release/r/3.jpg"},
            {"types": ["Front"], "image": "https://evil.example/4.jpg"}
        ]}"#);
        let images = parse_index(&index);
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].slot, Slot::Front);
        assert_eq!(images[0].image, "https://coverartarchive.org/release/r/1.jpg");
        assert_eq!(images[0].thumbnail, "https://coverartarchive.org/release/r/1-250.jpg");
        assert_eq!(images[1].slot, Slot::Back);
        assert_eq!(images[1].thumbnail, images[1].image, "no thumbnail: the image itself");
    }

    #[test]
    fn editions_same_country_then_nearest_year() {
        let browse = j(&format!(
            r#"{{"releases": [
            {{"id": "{A}", "date": "1990-05-01", "country": "US", "media": [{{"format": "CD"}}], "cover-art-archive": {{"count": 2}}}},
            {{"id": "{B}", "date": "2005", "country": "GB", "media": [{{"format": "CD"}}], "cover-art-archive": {{"count": 1}}}},
            {{"id": "{C}", "date": "1999", "country": "US", "media": [{{"format": "12\" Vinyl"}}], "cover-art-archive": {{"count": 3}}}},
            {{"id": "bad", "country": "US", "cover-art-archive": {{"count": 3}}}}
        ]}}"#
        ));
        let e = editions(&browse, Some(A));
        assert_eq!(e.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), vec![C, B], "ours left out; US first");
        assert_eq!(e[0].1, "1999 US 12\" Vinyl");
    }

    #[test]
    fn a_search_is_trusted_only_when_it_clearly_fits() {
        let search = j(&format!(
            r#"{{"releases": [
            {{"id": "{A}", "score": 100, "title": "Ride the Lightning", "date": "1984-07-27", "country": "US",
              "artist-credit": [{{"name": "Metallica"}}], "track-count": 8, "media": [{{"format": "12\" Vinyl"}}],
              "release-group": {{"id": "{C}"}}}},
            {{"id": "{B}", "score": 95, "title": "Ride The Lightning", "date": "1987", "country": "US",
              "artist-credit": [{{"name": "Metallica"}}], "track-count": 8, "media": [{{"format": "CD"}}],
              "release-group": {{"id": "{C}"}}}}
        ]}}"#
        ));
        let r = best_release(&search, "Metallica", "Ride the Lightning", 8).unwrap();
        assert_eq!(r.id, B, "a CD before vinyl");
        assert_eq!(r.group.as_deref(), Some(C));
        assert_eq!(r.edition, "1987 US CD");
        assert!(best_release(&search, "Metallica", "Ride the Lightning", 10).is_none(), "other track count");
        assert!(best_release(&search, "Anthrax", "Ride the Lightning", 8).is_none(), "other artist");
    }

    #[test]
    fn the_query_is_quoted() {
        assert_eq!(search_query("AC/DC", "Back \"In\" Black"), r#"artist:"AC/DC" AND release:"Back \"In\" Black""#);
    }

    #[test]
    fn the_agent_names_the_app_and_where_to_read_about_it() {
        assert!(AGENT.starts_with("Marginal-for-Vergence/"));
        assert!(AGENT.ends_with("( https://github.com/gsa700/vergence )"));
    }

    /// Asks the real services (run by hand: `cargo test -- --ignored live`,
    /// with VERGENCE_TLS_HELPER naming a built vergence-tls).
    #[test]
    #[ignore]
    fn live_ride_the_lightning() {
        let web = Web::new().expect("the TLS helper");
        let found = web.search_release("Metallica", "Ride the Lightning", 8).unwrap().expect("a clear match");
        eprintln!("found {} ({}), group {:?}", found.id, found.edition, found.group);
        let index = web.index(&found.id).unwrap();
        eprintln!("index: {index:?}");
        let group = found.group.clone().or_else(|| web.release_group(&found.id).unwrap()).expect("a group");
        let others = web.editions(&group, Some(&found.id)).unwrap();
        eprintln!("{} other editions with art: {:?}", others.len(), others.iter().take(3).collect::<Vec<_>>());
        let first = index
            .into_iter()
            .flatten()
            .chain(others.iter().filter_map(|(id, _)| web.index(id).ok().flatten()).flatten())
            .next()
            .expect("an image");
        let thumb = web.image(&first.thumbnail).unwrap().expect("a thumbnail");
        eprintln!("thumbnail {} bytes from {}", thumb.len(), first.thumbnail);
        assert!(is_picture(&thumb));
    }

    #[test]
    fn lrclib_answers_fit_by_length_and_names() {
        let v = json::parse(
            br#"[
            {"id":1,"trackName":"Fade to Black","artistName":"Metallica","albumName":"Ride the Lightning",
             "duration":417,"instrumental":false,"plainLyrics":"Life it seems","syncedLyrics":"[00:01.00] Life"},
            {"id":2,"trackName":"Fade To Black (Live)","artistName":"Metallica","duration":430,
             "plainLyrics":"x","syncedLyrics":null},
            {"id":3,"trackName":"fade to black","artistName":"METALLICA","duration":1e300,"plainLyrics":"y"},
            "not an object"
        ]"#,
        )
        .unwrap();
        let results: Vec<LrcResult> =
            v.items().into_iter().filter(|i| matches!(i, Value::Object(_))).map(lrc_result).collect();
        assert_eq!(results.len(), 3);
        assert_eq!(results[2].duration, 0.0, "an unbelievable length is none");
        assert_eq!(results[0].text(), "[00:01.00] Life");
        let ranked = rank(results, "Metallica", "Fade to Black", 416.3);
        assert_eq!(ranked[0].result.id, 1);
        assert!(ranked[0].automatic);
        assert_eq!(ranked[0].words(), "length +1 s");
        let live = ranked.iter().find(|f| f.result.id == 2).unwrap();
        assert!(!live.automatic && !live.names);
        assert_eq!(live.words(), "length +14 s · other title or artist");
        let unknown = ranked.iter().find(|f| f.result.id == 3).unwrap();
        assert!(!unknown.automatic, "never taken on an unknown length");
        assert!(unknown.names, "names agree in any case");
    }

    /// Asks the real LRCLIB: `cargo test -p vergence-marginal live_lrclib -- --ignored`.
    #[test]
    #[ignore]
    fn live_lrclib() {
        let web = Web::new().expect("the TLS helper");
        let fits = web.lyrics_for("Metallica", "Fade to Black", "Ride the Lightning", 417.0).unwrap();
        assert!(fits.first().is_some_and(|f| f.automatic && f.result.synced.is_some()), "{fits:?}");
    }
}
