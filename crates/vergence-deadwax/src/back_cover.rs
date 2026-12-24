//! Which back cover an album gets, from the Cover Art Archive's own answers.
//!
//! The pressing's own back comes first. Another edition of the same album is
//! next: the same country, then the nearest year. The image index is what is
//! read, never the archive's `/back` address: that serves whichever image is
//! flagged back, and an editor can flag one image as front and back both, so
//! an album would get its cover twice while the real back sat beside it.
//!
//! Nothing here opens a socket. The caller fetches, and hands over the answers.

use crate::disc_id;
use crate::json::{Json, JsonRead};

/// An edition of the album that says it has a back cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edition {
    pub id: String,
    pub country: Option<String>,
    pub date: Option<String>,
}

impl Edition {
    /// Where the image came from, for the log.
    pub fn source(&self) -> String {
        let country = self.country.as_deref().unwrap_or("??");
        let date = self.date.as_deref().unwrap_or("????");
        format!("another edition, {} ({country} {date})", self.id)
    }
}

/// The address of a release's image index.
pub fn index_url(release: &str) -> String {
    format!("https://coverartarchive.org/release/{release}/")
}

/// The address that lists a release group's editions, and which have a back.
pub fn editions_url(group: &str) -> String {
    format!("https://musicbrainz.org/ws/2/release?release-group={group}&limit=100&fmt=json")
}

/// The address of the back in an image index. An image typed Front is never
/// the back. One flagged back comes before one only typed Back.
pub fn pick(index: &Json) -> Option<String> {
    let images = index.get("images").and_then(JsonRead::as_array)?;
    let mut typed = None;
    let mut flagged = None;
    for image in images {
        let has = |kind: &str| {
            image
                .get("types")
                .and_then(JsonRead::as_array)
                .is_some_and(|types| types.iter().any(|one| one.as_str() == Some(kind)))
        };
        if has("Front") || is_set(image, "front") {
            continue;
        }
        if is_set(image, "back") {
            flagged = Some(image);
            break;
        }
        if has("Back") && typed.is_none() {
            typed = Some(image);
        }
    }
    let image = flagged.or(typed)?;
    let small = image.get("thumbnails").and_then(|thumbs| text(thumbs, "500").or_else(|| text(thumbs, "large")));
    // The index still writes some addresses as plain http.
    let url = small.or_else(|| text(image, "image"))?;
    Some(match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    })
}

/// The editions that have a back, nearest to `mine` first.
pub fn ranked(browse: &Json, mine: Option<&str>) -> Vec<Edition> {
    let Some(releases) = browse.get("releases").and_then(JsonRead::as_array) else { return Vec::new() };
    let read = |release: &Json| Edition {
        id: text(release, "id").unwrap_or("").to_string(),
        country: text(release, "country").map(str::to_string),
        date: text(release, "date").map(str::to_string),
    };
    let me = releases.iter().map(read).find(|edition| Some(edition.id.as_str()) == mine);
    let my_country = me.as_ref().and_then(|edition| edition.country.clone());
    let my_year = me.as_ref().and_then(|edition| year(edition.date.as_deref()));
    let mut found: Vec<Edition> = releases
        .iter()
        .filter(|release| release.get("cover-art-archive").is_some_and(|art| is_set(art, "back")))
        .map(read)
        .filter(|edition| disc_id::is_mbid(&edition.id) && Some(edition.id.as_str()) != mine)
        .collect();
    found.sort_by_key(|edition| {
        let abroad = my_country.is_none() || edition.country != my_country;
        let apart = match (year(edition.date.as_deref()), my_year) {
            (Some(year), Some(mine)) => (year - mine).abs(),
            _ => i32::MAX,
        };
        (abroad, apart, edition.date.clone().unwrap_or_else(|| "9999".into()))
    });
    found
}

/// A JPEG or a PNG by its first bytes. An error page saved as a picture looks
/// like any other file in a listing.
pub fn is_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF]) || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// The archive's own hosts, over https. The index is an outside answer, so an
/// address in it is not followed anywhere else.
pub fn is_archive_url(url: &str) -> bool {
    vergence_http::Url::parse(url).is_ok_and(|url| {
        let host = url.host.to_ascii_lowercase();
        url.https && (host == "coverartarchive.org" || host == "archive.org" || host.ends_with(".archive.org"))
    })
}

fn is_set(value: &Json, key: &str) -> bool {
    matches!(value.get(key), Some(Json::Bool(true)))
}

fn text<'a>(value: &'a Json, key: &str) -> Option<&'a str> {
    value.get(key).and_then(JsonRead::as_str).filter(|text| !text.is_empty())
}

fn year(date: Option<&str>) -> Option<i32> {
    date?.get(..4)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn an_image_that_is_also_the_front_is_not_the_back() {
        let index = parse(
            r#"{"images":[
                {"types":["Front","Back"],"front":true,"back":true,"image":"http://coverartarchive.org/a.jpg"},
                {"types":["Back"],"front":false,"back":false,"image":"http://coverartarchive.org/b.jpg",
                 "thumbnails":{"500":"http://coverartarchive.org/b-500.jpg"}}]}"#,
        )
        .unwrap();
        assert_eq!(pick(&index).as_deref(), Some("https://coverartarchive.org/b-500.jpg"));
    }

    #[test]
    fn the_flagged_back_comes_before_a_typed_one_and_none_is_none() {
        let index = parse(
            r#"{"images":[{"types":["Back"],"image":"https://archive.org/1.jpg"},
                {"types":["Tray"],"back":true,"image":"https://archive.org/2.jpg","thumbnails":{}}]}"#,
        )
        .unwrap();
        assert_eq!(pick(&index).as_deref(), Some("https://archive.org/2.jpg"));
        assert_eq!(pick(&parse(r#"{"images":[{"types":["Front"],"front":true}]}"#).unwrap()), None);
        assert_eq!(pick(&parse("[]").unwrap()), None);
    }

    #[test]
    fn the_nearest_edition_comes_first() {
        let id = |n: u8| format!("00000000-0000-4000-8000-00000000000{n}");
        let one = |n: u8, country: &str, date: &str, back: bool| {
            format!(
                r#"{{"id":"{}","country":"{country}","date":"{date}","cover-art-archive":{{"back":{back}}}}}"#,
                id(n)
            )
        };
        let text = format!(
            r#"{{"releases":[{},{},{},{},{},{{"id":"../x","cover-art-archive":{{"back":true}}}}]}}"#,
            one(1, "US", "1987-08-03", true),
            one(2, "GB", "1987", true),
            one(3, "US", "2017", true),
            one(4, "US", "1990", true),
            one(5, "US", "1988", false),
        );
        let browse = parse(&text).unwrap();
        let order: Vec<_> = ranked(&browse, Some(&id(1))).into_iter().map(|edition| edition.id).collect();
        assert_eq!(order, [id(4), id(3), id(2)]);
        assert_eq!(ranked(&browse, None).len(), 4);
        assert!(ranked(&browse, Some(&id(1)))[0].source().ends_with("(US 1990)"));
    }

    #[test]
    fn only_the_archive_and_only_a_picture() {
        assert!(is_archive_url("https://ia800.us.archive.org/x.jpg"));
        assert!(!is_archive_url("http://archive.org/x.jpg"));
        assert!(!is_archive_url("https://archive.org.example.com/x.jpg"));
        assert!(!is_archive_url("https://notarchive.org/x.jpg"));
        assert!(is_image(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(!is_image(b"<html>"));
    }
}
