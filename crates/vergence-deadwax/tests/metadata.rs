//! Release choice and tags, against Deadwax's saved MusicBrainz answers.
//! The fixtures are that tree's golden files. No socket is opened.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use vergence_deadwax::disc_id;
use vergence_deadwax::json::{self, Json, JsonRead};
use vergence_deadwax::library::{self, Tag};
use vergence_deadwax::release::{self, ReleaseCandidate};
use vergence_deadwax::toc::{Toc, TocTrack};

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn release_json(name: &str) -> Json {
    json::parse(&fixture(name)).unwrap_or_else(|e| panic!("parse {name}: {e}"))
}

fn sorted(tags: &[Tag]) -> Vec<String> {
    let mut lines: Vec<String> = tags.iter().map(|tag| format!("{}={}", tag.key, tag.value)).collect();
    lines.sort();
    lines
}

/// Index 01 and the lead-out, the only parts of a cdrdao TOC these tests need.
/// The CD-Text reader stays out of this crate: it is the GPL decoder. A track's
/// index 01 is where the files before it end, plus that track's START pregap.
/// The lead-out is the sum of the FILE and SILENCE lengths.
fn toc_from_cdrdao(text: &str) -> (Toc, Vec<Option<String>>) {
    let tokens = tokenize(text);
    struct Built {
        is_audio: bool,
        isrc: Option<String>,
        pregap: i32,
        length: i32,
    }
    let mut built = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].as_str() {
            "TRACK" => {
                let kind = tokens.get(i + 1).map(String::as_str).unwrap_or("");
                built.push(Built { is_audio: kind == "AUDIO", isrc: None, pregap: 0, length: 0 });
                i += 2;
            }
            "ISRC" => {
                let code = tokens.get(i + 1).map(String::as_str).unwrap_or("");
                if let Some(track) = built.last_mut() {
                    track.isrc = real_isrc(code);
                }
                i += 2;
            }
            "FILE" | "AUDIOFILE" => {
                let length = msf(tokens.get(i + 3).map(String::as_str).expect("FILE length"));
                if let Some(track) = built.last_mut() {
                    track.length += length;
                }
                i += 4;
            }
            "SILENCE" | "ZERO" => {
                let length = msf(tokens.get(i + 1).map(String::as_str).expect("SILENCE length"));
                if let Some(track) = built.last_mut() {
                    track.length += length;
                }
                i += 2;
            }
            "START" => {
                let pregap = msf(tokens.get(i + 1).map(String::as_str).expect("START"));
                if let Some(track) = built.last_mut() {
                    track.pregap = pregap;
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    let mut tracks = Vec::with_capacity(built.len());
    let mut at = 0;
    let mut isrcs = Vec::with_capacity(built.len());
    for (n, track) in built.iter().enumerate() {
        tracks.push(TocTrack { number: (n as i32) + 1, start_lsn: at + track.pregap, is_audio: track.is_audio });
        at += track.length;
        isrcs.push(track.isrc.clone());
    }
    (Toc::new(tracks, at).expect("toc"), isrcs)
}

fn real_isrc(text: &str) -> Option<String> {
    if text.len() == 12 && text.bytes().all(|c| c.is_ascii_alphanumeric()) { Some(text.to_string()) } else { None }
}

/// `mm:ss:ff` at 75 frames a second, or a bare sample count divided by 588.
fn msf(text: &str) -> i32 {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() == 1 {
        return (text.parse::<i64>().expect("samples") / 588) as i32;
    }
    let minutes: i32 = parts[0].parse().expect("minutes");
    let seconds: i32 = parts[1].parse().expect("seconds");
    let frames: i32 = parts[2].parse().expect("frames");
    (minutes * 60 + seconds) * 75 + frames
}

fn tokenize(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | b'\n' | b'\r' => i += 1,
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'"' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                out.push(std::str::from_utf8(&bytes[start..i]).expect("utf-8").to_string());
                if i < bytes.len() {
                    i += 1;
                }
            }
            _ => {
                let start = i;
                while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'"') {
                    i += 1;
                }
                out.push(std::str::from_utf8(&bytes[start..i]).expect("utf-8").to_string());
            }
        }
    }
    out
}

fn back_in_black() -> (Json, Toc, Vec<Option<String>>) {
    let release = release_json("back-in-black.release.json");
    let (toc, isrcs) = toc_from_cdrdao(&fixture("back-in-black.toc"));
    (release, toc, isrcs)
}

#[test]
fn back_in_black_track_6_matches_the_saved_tags() {
    let (release, toc, isrcs) = back_in_black();
    let disc_id = "ZdiRPrjBeDw8lpYjDkECTqDmkr8-";
    assert_eq!(isrcs[5].as_deref(), Some("AUAP08000046"));
    // Track 7's index 01 is 7 frames into its file, so those frames stay on track 6.
    assert_eq!(toc.end_lsn(7).unwrap() - toc.track(7).unwrap().start_lsn, msf("03:30:22") - msf("00:00:07"));

    let medium = release::medium(&release, Some(disc_id), None).unwrap();
    let built = release::for_track(&release, medium, 6, Some(disc_id), isrcs[5].as_deref()).unwrap();
    let tags = library::apply(&built, "2003", Some("AC/DC"));

    let library: Vec<Tag> = fixture("back-in-black-06.tags")
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (key, value) = line.split_once('=').expect("key=value");
            Tag::new(key, value)
        })
        .collect();
    assert_eq!(sorted(&library), sorted(&tags));
}

#[test]
fn a_reissue_date_becomes_the_chosen_year() {
    let tags = library::apply(&[Tag::new("DATE", "1998"), Tag::new("ALBUMARTIST", "Billy Joel")], "1976", None);
    assert_eq!(tags.iter().find(|tag| tag.key == "DATE").unwrap().value, "1976");
}

#[test]
fn a_full_date_in_the_chosen_year_stays() {
    let tags = library::apply(&[Tag::new("DATE", "2003-02-18")], "2003", None);
    assert_eq!(tags.iter().find(|tag| tag.key == "DATE").unwrap().value, "2003-02-18");
}

#[test]
fn the_folder_spelling_replaces_the_album_credit_and_a_guest_stays() {
    let tags = library::apply(
        &[
            Tag::new("ALBUMARTIST", "Daryl Hall and John Oates"),
            Tag::new("ARTIST", "Daryl Hall and John Oates"),
            Tag::new("DATE", "1977"),
        ],
        "1977",
        Some("Daryl Hall & John Oates"),
    );
    assert_eq!(tags.iter().find(|tag| tag.key == "ALBUMARTIST").unwrap().value, "Daryl Hall & John Oates");
    assert_eq!(tags.iter().find(|tag| tag.key == "ARTIST").unwrap().value, "Daryl Hall & John Oates");

    let duet = library::apply(
        &[Tag::new("ALBUMARTIST", "Elton John"), Tag::new("ARTIST", "Elton John & Kiki Dee")],
        "1976",
        Some("Elton John"),
    );
    assert_eq!(duet.iter().find(|tag| tag.key == "ARTIST").unwrap().value, "Elton John & Kiki Dee");
}

#[test]
fn a_year_is_four_digits_or_nothing() {
    let bad = json::parse(r#"{"release-group":{"first-release-date":"../x-01-01"}}"#).unwrap();
    assert_eq!(library::default_year(&bad), None);
    let good = json::parse(r#"{"release-group":{"first-release-date":"1977-05-01"}}"#).unwrap();
    assert_eq!(library::default_year(&good).as_deref(), Some("1977"));
    let compilation = json::parse(
        r#"{"date":"1990","release-group":{"first-release-date":"1977","secondary-types":["Compilation"]}}"#,
    )
    .unwrap();
    assert_eq!(library::default_year(&compilation).as_deref(), Some("1990"));
    let album = json::parse(
        r#"{"date":"2003-02-18","release-group":{"first-release-date":"1980-07-25","secondary-types":[]}}"#,
    )
    .unwrap();
    assert_eq!(library::default_year(&album).as_deref(), Some("1980"));
}

#[test]
fn the_folder_title_leaves_the_disambiguation_out_unless_asked() {
    let release = release_json("original-album-classics-2.release.json");
    let medium = release::medium(&release, None, Some(4)).unwrap();
    assert_eq!(
        release::disc_title(&release, medium, false).unwrap(),
        "Original Album Classics (Disc 4 of 5): Storm Front"
    );
    assert_eq!(
        release::disc_title(&release, medium, true).unwrap(),
        "Original Album Classics (Volume 2) (Disc 4 of 5): Storm Front"
    );
}

#[test]
fn the_disc_is_found_on_the_release_by_its_tracks() {
    let (release, toc, _) = back_in_black();
    let medium = release::medium_by_tracks(&release, &toc).unwrap();
    assert_eq!(medium.get("position").and_then(JsonRead::as_i32), Some(1));
}

#[test]
fn one_track_far_from_its_length_rules_the_release_out() {
    let (release, toc, _) = back_in_black();
    let shorter = Toc::new(toc.tracks().to_vec(), toc.leadout_lsn() - 60 * Toc::SECTORS_PER_SECOND).unwrap();
    let err = release::medium_by_tracks(&release, &shorter).unwrap_err();
    assert!(err.starts_with(&format!("Track {} is ", toc.last_track())), "{err}");
}

#[test]
fn two_tracks_off_rule_the_release_out() {
    let (release, toc, _) = back_in_black();
    let moved: Vec<TocTrack> = toc
        .tracks()
        .iter()
        .map(|track| {
            if track.number == 2 {
                TocTrack { start_lsn: track.start_lsn + 10 * Toc::SECTORS_PER_SECOND, ..*track }
            } else {
                *track
            }
        })
        .collect();
    let err = release::medium_by_tracks(&release, &Toc::new(moved, toc.leadout_lsn()).unwrap()).unwrap_err();
    assert!(err.starts_with("Track 1 is "), "{err}");
}

#[test]
fn another_track_count_rules_the_release_out() {
    let (release, toc, _) = back_in_black();
    let tracks = toc.tracks();
    let fewer = Toc::new(tracks[..tracks.len() - 1].to_vec(), tracks[tracks.len() - 1].start_lsn).unwrap();
    let err = release::medium_by_tracks(&release, &fewer).unwrap_err();
    assert!(err.starts_with(&format!("This release has no disc with {} tracks", tracks.len() - 1)), "{err}");
}

#[test]
fn a_release_link_or_a_bare_id_is_understood() {
    let id = "f728434c-35d2-493a-9d19-e235b000eae9";
    let cases = [
        ("https://musicbrainz.org/release/f728434c-35d2-493a-9d19-e235b000eae9", Some(id)),
        ("  https://musicbrainz.org/release/F728434C-35D2-493A-9D19-E235B000EAE9/discids  ", Some(id)),
        ("f728434c-35d2-493a-9d19-e235b000eae9", Some(id)),
        ("https://musicbrainz.org/release-group/f728434c-35d2-493a-9d19-e235b000eae9", None),
        ("Coda", None),
    ];
    for (text, expected) in cases {
        assert_eq!(release::release_id_from(text).as_deref(), expected, "{text}");
    }
    // 'é' is two bytes, so byte 36 is inside a character. That paste is not an id.
    let accents = format!("a{}", "é".repeat(30));
    assert_eq!(release::release_id_from(&accents), None);
    assert_eq!(release::release_id_from(&format!("https://musicbrainz.org/release/{accents}")), None);
}

#[test]
fn a_barcode_matches_with_a_leading_zero_stripped() {
    let disc = json::parse(
        r#"{"releases":[{
            "id":"83ff6988-2f79-40b9-82d5-437f2a5da5f3",
            "title":"Back in Black",
            "date":"2003-02-18",
            "country":"US",
            "barcode":"00696998020726",
            "disambiguation":"",
            "media":[
                {"position":1,"title":"","discs":[{"id":"other"}]},
                {"position":2,"title":"Second","discs":[{"id":"DISC"}]}
            ],
            "label-info":[{"catalog-number":"EPC 1","label":{"name":"Epic"}}]
        }]}"#,
    )
    .unwrap();
    let found = release::from_disc_lookup(&disc, "DISC").unwrap();
    assert_eq!(found.len(), 1);
    let candidate = &found[0];
    assert_eq!(candidate.disc_position, Some(2));
    assert_eq!(candidate.medium_title.as_deref(), Some("Second"));
    assert_eq!(candidate.media_count, 2);
    assert_eq!(candidate.label.as_deref(), Some("Epic"));
    assert_eq!(candidate.catalog_number.as_deref(), Some("EPC 1"));
    assert_eq!(candidate.disambiguation, None);
    assert!(candidate.barcode_matches(Some("696998020726")));
    assert!(!candidate.barcode_matches(Some("0000")));
    assert!(!candidate.barcode_matches(None));

    let bare = ReleaseCandidate {
        id: "x".into(),
        title: String::new(),
        date: None,
        country: None,
        media_count: 1,
        disc_position: None,
        medium_title: None,
        barcode: Some("12-34".into()),
        label: None,
        catalog_number: None,
        disambiguation: None,
    };
    assert!(bare.barcode_matches(Some("001234")));
}

#[test]
fn the_attach_link_names_the_release_only_when_the_id_is_real() {
    let toc = Toc::new(
        vec![
            TocTrack { number: 1, start_lsn: 0, is_audio: true },
            TocTrack { number: 2, start_lsn: 19143, is_audio: true },
            TocTrack { number: 3, start_lsn: 35011, is_audio: true },
            TocTrack { number: 4, start_lsn: 50643, is_audio: true },
            TocTrack { number: 5, start_lsn: 67947, is_audio: true },
            TocTrack { number: 6, start_lsn: 83549, is_audio: true },
            TocTrack { number: 7, start_lsn: 102884, is_audio: true },
        ],
        122521,
    )
    .unwrap();
    let plain = disc_id::attach_url(&toc, None);
    assert!(plain.starts_with(
        "https://musicbrainz.org/cdtoc/attach?toc=1+7+122671+150+19293+35161+50793+68097+83699+103034&tracks=7&id="
    ));
    assert!(!plain.contains("filter-release"));
    let named = disc_id::attach_url(&toc, Some("c2cb10cc-39ef-4b21-856b-f7ba67cbb84e"));
    assert!(named.ends_with("&filter-release.query=c2cb10cc-39ef-4b21-856b-f7ba67cbb84e"));
    assert!(!disc_id::attach_url(&toc, Some("not an id&x=1")).contains("filter-release"));
}

#[test]
fn a_saved_release_expires() {
    let path = std::env::temp_dir().join(format!("deadwax-release-{}-metadata.json", std::process::id()));
    let _gone = Remove(&path);
    std::fs::write(&path, "{}").unwrap();
    let now = SystemTime::now();
    assert!(release::cache_usable(&path, now));
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(now - Duration::from_secs(40 * 60)).unwrap();
    assert!(!release::cache_usable(&path, now));
    assert!(!release::cache_usable(Path::new("/no/such/deadwax-release.json"), now));
}

struct Remove<'a>(&'a Path);
impl Drop for Remove<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}
