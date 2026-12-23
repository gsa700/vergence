//! A set disc chosen from a saved search, and the check that an album was
//! filed as asked. The albums are built in a temporary directory.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use vergence_deadwax::filing::{Filing, FolderStyle, TrackStyle};
use vergence_deadwax::flac::{encode, has_front_cover, write_tags};
use vergence_deadwax::json::{self, Json};
use vergence_deadwax::library::Tag;
use vergence_deadwax::names;
use vergence_deadwax::{filed, unbox};

fn search(groups: &str) -> Json {
    json::parse(&format!(r#"{{"release-groups": [{groups}]}}"#)).expect("search json")
}

fn encoded() -> &'static [u8] {
    static CACHED: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    CACHED.get_or_init(|| encode(&[0u8; 64 * 4], "Deadwax test").expect("encode a silent track"))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("deadwax-{label}-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).expect("temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn audio_only() -> Filing {
    Filing { cue: false, m3u: false, replay_gain: false, embed_cover: false, ..Filing::default() }
}

fn track_tags(number: i32, total: i32, title: &str, album: &str, gain: Option<&str>) -> Vec<Tag> {
    let mut tags = vec![
        Tag::new("TITLE", title),
        Tag::new("ARTIST", "Artist"),
        Tag::new("ALBUM", album),
        Tag::new("ALBUMARTIST", "Artist"),
        Tag::new("TRACKNUMBER", number.to_string()),
        Tag::new("DATE", "1977"),
        Tag::new("DISCNUMBER", "1"),
        Tag::new("TRACKTOTAL", total.to_string()),
        Tag::new("MUSICBRAINZ_ALBUMID", "album-id"),
    ];
    if let Some(gain) = gain {
        tags.push(Tag::new("REPLAYGAIN_ALBUM_GAIN", gain));
    }
    tags
}

fn track_file(number: i32, title: &str, windows: bool) -> String {
    names::track_on(TrackStyle::ArtistNumberTitle, "Artist", number, title, windows)
}

fn put(dir: &Path, name: &str, tags: &[Tag]) {
    let bytes = write_tags(encoded(), tags).unwrap_or_else(|err| panic!("tags for {name}: {err}"));
    std::fs::write(dir.join(name), bytes).unwrap_or_else(|err| panic!("write {name}: {err}"));
}

fn issues_of(dir: &Path, filing: &Filing, windows: bool) -> Vec<String> {
    filed::check_on(dir, filing, windows).unwrap_or_else(|err| panic!("check: {err}"))
}

#[test]
fn subtitle_from_the_folder() {
    let cases = [
        ("2013 - The Studio Albums 1972–1979 (Disc 2 of 6): Desperado", Some("Desperado")),
        ("2011 - Original Album Classics (Disc 3 of 5): Soul to Soul", Some("Soul to Soul")),
        ("2008 - Led Zeppelin (Disc 2 of 2) Live", Some("Live")),
        ("2003 - Music to Crash Your Car To, Vol. 2 (Disc 1 of 4): Dr. Feelgood (1989)", Some("Dr. Feelgood")),
        ("2017 - Neil Diamond 50: 50th Anniversary Collection (Disc 2 of 3)", None),
        ("1977 - Rumours", None),
    ];
    for (folder, expected) in cases {
        assert_eq!(unbox::subtitle(folder).as_deref(), expected, "{folder}");
    }
}

#[test]
fn a_set_disc_is_recognized_from_its_path() {
    let desperado = "2013 - The Studio Albums 1972–1979 (Disc 2 of 6): Desperado";
    assert!(unbox::is_set_disc(&format!("/lib/Eagles/{desperado}")));
    assert_eq!(unbox::subtitle(&format!("/lib/Eagles/{desperado}")).as_deref(), Some("Desperado"));
    assert!(unbox::is_set_disc(r"C:\lib\Eagles\2013 - Box (Disc 2 of 6): Desperado"));
    assert!(!unbox::is_set_disc("1977 - Rumours"));
    assert!(!unbox::is_set_disc("/lib/Fleetwood Mac/1977 - Rumours"));
    let neil = "2017 - Neil Diamond 50: 50th Anniversary Collection (Disc 2 of 3)";
    assert!(unbox::is_set_disc(&format!("/lib/Neil Diamond/{neil}")));
    assert_eq!(unbox::subtitle(neil), None);
}

#[test]
fn every_folder_style_keeps_the_subtitle() {
    let folders = [
        "1989 - The Atlantic Years (1989–1996) (Disc 1 of 5): Skid Row",
        "The Atlantic Years (1989–1996) (Disc 1 of 5): Skid Row (2023)",
        "The Atlantic Years (1989–1996) (Disc 1 of 5): Skid Row",
        "Skid Row - The Atlantic Years (1989–1996) (Disc 1 of 5): Skid Row",
        "1989 - The Atlantic Years (1989–1996) (Disc 1 of 5)_ Skid Row",
    ];
    for folder in folders {
        assert!(unbox::is_set_disc(&format!("/lib/Skid Row/{folder}")), "{folder}");
        assert_eq!(unbox::subtitle(folder).as_deref(), Some("Skid Row"), "{folder}");
    }
}

#[test]
fn a_windows_folder_is_read_back() {
    let folder = names::safe("2011 - Original Album Classics (Disc 4 of 5): Frontiers", true);
    assert_eq!(folder, "2011 - Original Album Classics (Disc 4 of 5)_ Frontiers");
    assert!(unbox::is_set_disc(&format!("/lib/Journey/{folder}")));
    assert_eq!(unbox::subtitle(&folder).as_deref(), Some("Frontiers"));
}

#[test]
fn norm_ignores_case_accents_and_punctuation() {
    assert_eq!(unbox::norm("Shout at the Devil"), "shoutatthedevil");
    assert_eq!(unbox::norm("SHOUT AT THE DEVIL!"), "shoutatthedevil");
    assert_eq!(unbox::norm("Mötley Crüe"), "motleycrue");
    assert_eq!(unbox::norm("Motley Crue"), "motleycrue");
    assert_eq!(unbox::norm("Hardwired\u{2026} to Self\u{2010}Destruct"), "hardwiredtoselfdestruct");
    assert_eq!(unbox::norm("Hardwired to Self-Destruct"), "hardwiredtoselfdestruct");
    assert_eq!(unbox::norm("ﬁ"), "fi");
    assert_eq!(unbox::norm("①"), "1");
    assert_eq!(unbox::norm("Ｆ"), "f");
    assert_eq!(unbox::norm("İ"), "i");
    assert_eq!(unbox::norm("가"), "");
    assert_eq!(unbox::norm("\u{A7F1}"), "s");
}

#[test]
fn a_year_mark_that_is_not_ascii_is_kept() {
    let dash = "1977 \u{2013} Rumours";
    assert!(!unbox::is_set_disc(dash));
    assert_eq!(unbox::subtitle(dash), None);
    let live = "2013 - Box (Disc 1 of 2): Live (\u{6771}\u{4EAC})";
    assert!(unbox::is_set_disc(live));
    assert_eq!(unbox::subtitle(live).as_deref(), Some("Live (\u{6771}\u{4EAC})"));
}

#[test]
fn a_title_with_no_latin_letters_is_compared_as_written() {
    assert!(unbox::same_title("\u{6771}\u{4EAC}", "\u{6771}\u{4EAC}"));
    assert!(unbox::same_title("  \u{6771}\u{4EAC}  ", "\u{6771}\u{4EAC}"));
    assert!(!unbox::same_title("\u{6771}\u{4EAC}", "\u{5927}\u{962A}"));
    assert!(unbox::same_title("\u{F900}", "\u{8C48}"));
    assert!(unbox::same_title("\u{0300}\u{0327}", "\u{0327}\u{0300}"));
    // U+AC00 is the syllable ga. U+1100 U+1161 are the letters a Mac name stores.
    assert!(unbox::same_title("\u{AC00}", "\u{1100}\u{1161}"));
    assert!(!unbox::same_title("\u{AC00}", "\u{B098}"));

    let found = search(r#"{"id": "jp", "title": "東京", "score": 100, "first-release-date": "1977"}"#);
    let folder = "2013 - Box (Disc 1 of 2): \u{6771}\u{4EAC}";
    let style = FolderStyle::ArtistYearAlbum;
    let plan = unbox::plan(folder, "\u{5927}\u{962A}", "Artist", &found, style, false, |_| false).expect("different");
    assert_eq!(plan.title, "\u{6771}\u{4EAC}");
    assert_eq!(plan.year, "1977");
    assert_eq!(
        unbox::plan(folder, "\u{6771}\u{4EAC}", "Artist", &found, style, false, |_| false).unwrap_err(),
        "already tagged as its own album"
    );
    assert_eq!(
        unbox::plan(folder, "  \u{6771}\u{4EAC}  ", "Artist", &found, style, false, |_| false).unwrap_err(),
        "already tagged as its own album"
    );
}

#[test]
fn a_studio_album_beats_a_live_one_and_the_earliest_wins() {
    let found = search(
        r#"
        {"id": "live-1996", "title": "Eagles", "score": 100, "first-release-date": "1996", "secondary-types": ["Live"]},
        {"id": "studio-1972", "title": "Eagles", "score": 95, "first-release-date": "1972-06-01"},
        {"id": "studio-2003", "title": "Eagles", "score": 95, "first-release-date": "2003"}
        "#,
    );
    assert_eq!(unbox::pick(&found, "Eagles"), Some(("studio-1972".to_string(), "1972".to_string())));
}

#[test]
fn a_live_album_wins_when_it_is_the_only_match() {
    let found = search(
        r#"{"id": "reo", "title": "Live: You Get What You Play For", "score": 100, "first-release-date": "1977", "secondary-types": ["Live"]}"#,
    );
    assert_eq!(unbox::pick(&found, "Live: You Get What You Play For"), Some(("reo".to_string(), "1977".to_string())));
}

#[test]
fn a_windows_folder_title_resolves_and_takes_the_search_spelling() {
    let found = search(
        r#"{"id": "reo", "title": "Live: You Get What You Play For", "score": 100, "first-release-date": "1977", "secondary-types": ["Live"]}"#,
    );
    assert_eq!(unbox::pick(&found, "Live_ You Get What You Play For"), Some(("reo".to_string(), "1977".to_string())));
    assert_eq!(unbox::title_of(&found, "reo").as_deref(), Some("Live: You Get What You Play For"));
    assert_eq!(unbox::title_of(&found, "missing"), None);
}

#[test]
fn compilations_other_titles_low_scores_and_no_date_are_refused() {
    let found = search(
        r#"
        {"id": "comp", "title": "Dawn to Dusk", "score": 100, "first-release-date": "1995", "secondary-types": ["Compilation"]},
        {"id": "iv", "title": "Dawn to Dusk", "score": 100, "first-release-date": "1995", "secondary-types": ["Interview"]},
        {"id": "rm", "title": "Dawn to Dusk", "score": 100, "first-release-date": "1995", "secondary-types": ["Remix"]},
        {"id": "dj", "title": "Dawn to Dusk", "score": 100, "first-release-date": "1995", "secondary-types": ["DJ-mix"]},
        {"id": "other", "title": "Dawn to Dusk (Remastered)", "score": 98, "first-release-date": "1995"},
        {"id": "low", "title": "Dawn to Dusk", "score": 60, "first-release-date": "1995"},
        {"id": "nodate", "title": "Dawn to Dusk", "score": 100},
        {"id": "noscore", "title": "Dawn to Dusk", "first-release-date": "1995"}
        "#,
    );
    assert_eq!(unbox::pick(&found, "Dawn to Dusk"), None);
    assert_eq!(unbox::pick(&json::parse("{}").unwrap(), "Dawn to Dusk"), None);
}

#[test]
fn the_earliest_id_wins_when_the_year_is_the_same() {
    let found = search(
        r#"
        {"id": "b", "title": "Hotel California", "score": 100, "first-release-date": "1976"},
        {"id": "a", "title": "Hotel California", "score": 90, "first-release-date": "1976"}
        "#,
    );
    assert_eq!(unbox::pick(&found, "Hotel California"), Some(("a".to_string(), "1976".to_string())));
}

#[test]
fn a_score_written_as_text_is_an_integer() {
    let whole = search(r#"{"id": "s", "title": "Dawn to Dusk", "score": "90", "first-release-date": "1995"}"#);
    assert_eq!(unbox::pick(&whole, "Dawn to Dusk"), Some(("s".to_string(), "1995".to_string())));
    let fraction = search(r#"{"id": "s", "title": "Dawn to Dusk", "score": "90.0", "first-release-date": "1995"}"#);
    assert_eq!(unbox::pick(&fraction, "Dawn to Dusk"), None);
}

#[test]
fn plan_refuses_what_is_not_an_album() {
    let empty = json::parse("{}").unwrap();
    let style = FolderStyle::ArtistYearAlbum;
    let companion = "2010 - Box (Disc 1 of 2): Companion Disc";
    assert_eq!(
        unbox::plan(companion, "Box", "Artist", &empty, style, false, |_| false).unwrap_err(),
        "\"Companion Disc\" is not an album title"
    );
    assert_eq!(
        unbox::plan("2010 - Box (Disc 1 of 2): BONUS TRACKS!", "Box", "Artist", &empty, style, false, |_| false)
            .unwrap_err(),
        "\"BONUS TRACKS!\" is not an album title"
    );
    assert_eq!(
        unbox::plan("1977 - Rumours", "Rumours", "Fleetwood Mac", &empty, style, false, |_| false).unwrap_err(),
        "no album title in the folder name"
    );
    let own = "2013 - The Studio Albums 1972–1979 (Disc 2 of 6): Desperado";
    assert_eq!(
        unbox::plan(own, "DESPERADO!", "Eagles", &empty, style, false, |_| false).unwrap_err(),
        "already tagged as its own album"
    );
    let found = search(
        r#"{"id": "comp", "title": "Dawn to Dusk", "score": 100, "first-release-date": "1995", "secondary-types": ["Compilation"]}"#,
    );
    let dawn = "1995 - Box (Disc 1 of 2): Dawn to Dusk";
    assert_eq!(
        unbox::plan(dawn, "Box", "Eagles", &found, style, false, |_| false).unwrap_err(),
        "\"Dawn to Dusk\" does not resolve as an album or EP by Eagles"
    );
}

#[test]
fn plan_names_the_album_from_the_search() {
    let found = search(
        r#"{"id": "reo", "title": "Live: You Get What You Play For", "score": 100, "first-release-date": "1977", "secondary-types": ["Live"]}"#,
    );
    let folder = "2011 - Original Album Classics (Disc 1 of 5): Live_ You Get What You Play For";
    let plan = unbox::plan(
        folder,
        "Original Album Classics",
        "REO Speedwagon",
        &found,
        FolderStyle::ArtistYearAlbum,
        false,
        |_| false,
    )
    .expect("plan");
    assert_eq!(plan.artist, "REO Speedwagon");
    assert_eq!(plan.title, "Live: You Get What You Play For");
    assert_eq!(plan.year, "1977");
    assert_eq!(plan.release_group_id, "reo");
    assert_eq!(plan.target, "1977 - Live: You Get What You Play For");

    let windows = unbox::plan(
        folder,
        "Original Album Classics",
        "REO Speedwagon",
        &found,
        FolderStyle::ArtistYearAlbum,
        true,
        |_| false,
    )
    .expect("windows plan");
    assert_eq!(windows.target, "1977 - Live_ You Get What You Play For");
    let mut seen = String::new();
    assert_eq!(
        unbox::plan(
            folder,
            "Original Album Classics",
            "REO Speedwagon",
            &found,
            FolderStyle::ArtistYearAlbum,
            false,
            |leaf| {
                seen = leaf.to_string();
                true
            }
        )
        .unwrap_err(),
        "1977 - Live: You Get What You Play For already exists"
    );
    assert_eq!(seen, "1977 - Live: You Get What You Play For");

    let kept = search(r#"{"id": "ab", "title": "A_B", "score": 100, "first-release-date": "1977"}"#);
    let same =
        unbox::plan("Box (Disc 1 of 2): A_B", "Box", "Artist", &kept, FolderStyle::ArtistYearAlbum, false, |_| false)
            .unwrap();
    assert_eq!(same.title, "A_B");
    assert_eq!(same.target, "1977 - A_B");
}

#[test]
fn a_filed_album_matches_the_choices() {
    let dir = Scratch::new("filed");
    let one = track_file(1, "One", false);
    let two = track_file(2, "Two", false);
    put(dir.path(), &one, &track_tags(1, 2, "One", "Album", Some("-4.20 dB")));
    put(dir.path(), &two, &track_tags(2, 2, "Two", "Album", Some("-4.20 dB")));
    let mut cue = String::new();
    let mut playlist = String::from("#EXTM3U\n");
    for name in [&one, &two] {
        cue.push_str(&format!("FILE \"{name}\" WAVE\n"));
        playlist.push_str(name);
        playlist.push('\n');
    }
    std::fs::write(dir.path().join("album.cue"), cue).unwrap();
    std::fs::write(dir.path().join("album.m3u"), playlist).unwrap();
    let issues = issues_of(dir.path(), &Filing::default(), false);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn numbering_and_a_disagreement_are_caught() {
    let dir = Scratch::new("numbers");
    let one = track_file(1, "One", false);
    let two = track_file(2, "Two", false);
    put(dir.path(), &one, &track_tags(1, 2, "One", "Album", Some("-4.20 dB")));
    put(dir.path(), &two, &track_tags(12, 2, "Two", "Something Else", Some("-4.20 dB")));
    let issues = issues_of(dir.path(), &audio_only(), false);
    assert!(issues.iter().any(|issue| issue.starts_with("track numbers are 1,12, not 1 to 2")), "{issues:?}");
    assert!(issues.iter().any(|issue| issue.starts_with("the tracks disagree on ALBUM")), "{issues:?}");
}

#[test]
fn replay_gain_is_one_value_when_it_is_on() {
    let dir = Scratch::new("gain");
    for (number, title, gain) in [(1, "One", Some("-4.20 dB")), (2, "Two", None), (3, "Three", Some("-1.00 dB"))] {
        put(dir.path(), &track_file(number, title, false), &track_tags(number, 3, title, "Album", gain));
    }
    let mut filing = audio_only();
    filing.replay_gain = true;
    let issues = issues_of(dir.path(), &filing, false);
    assert!(issues.iter().any(|issue| issue.ends_with(": no ReplayGain")), "{issues:?}");
    assert!(issues.iter().any(|issue| issue.starts_with("the tracks disagree on REPLAYGAIN_ALBUM_GAIN")), "{issues:?}");
    filing.replay_gain = false;
    let quiet = issues_of(dir.path(), &filing, false);
    assert!(quiet.iter().all(|issue| !issue.contains("ReplayGain") && !issue.contains("REPLAYGAIN")), "{quiet:?}");
}

#[test]
fn a_disagreement_stays_on_one_line() {
    let dir = Scratch::new("m3");
    let forged = "evil]\n\nG5: PASS, the Deadwax rip matches whipper.\n\u{1b}[31mred\u{1b}[0m\u{2028}\u{202e}abc";
    put(dir.path(), &track_file(1, "One", false), &track_tags(1, 2, "One", "Album", None));
    put(dir.path(), &track_file(2, "Two", false), &track_tags(2, 2, "Two", forged, None));
    let issues = issues_of(dir.path(), &audio_only(), false);
    let issue = issues.iter().find(|issue| issue.starts_with("the tracks disagree on ALBUM")).expect("disagreement");
    assert!(issue.contains("\\nG5: PASS"), "{issue}");
    assert!(issue.contains("\\u{1B}[31m"), "{issue}");
    assert!(
        issue.chars().all(|ch| {
            let code = u32::from(ch);
            code >= 0x20
                && !(0x7F..=0x9F).contains(&code)
                && ch != '\u{2028}'
                && ch != '\u{2029}'
                && !('\u{202A}'..='\u{202E}').contains(&ch)
                && !('\u{2066}'..='\u{2069}').contains(&ch)
        }),
        "{issue}"
    );
}

#[test]
fn disagreement_values_are_ordered_by_code_point() {
    let dir = Scratch::new("order");
    put(dir.path(), &track_file(1, "One", false), &track_tags(1, 2, "One", "B", None));
    put(dir.path(), &track_file(2, "Two", false), &track_tags(2, 2, "Two", "A", None));
    let issues = issues_of(dir.path(), &audio_only(), false);
    assert!(issues.iter().any(|issue| issue == "the tracks disagree on ALBUM: A | B"), "{issues:?}");
}

#[test]
fn playlists_name_files_that_are_there() {
    let dir = Scratch::new("lists");
    let one = track_file(1, "One", false);
    put(dir.path(), &one, &track_tags(1, 1, "One", "Album", None));
    let mut filing = audio_only();
    filing.cue = true;
    assert_eq!(issues_of(dir.path(), &filing, false), vec!["no .cue file".to_string()]);
    std::fs::write(dir.path().join("album.cue"), "FILE \"gone.flac\" WAVE\n").unwrap();
    let missing = issues_of(dir.path(), &filing, false);
    assert!(missing.iter().any(|issue| issue == "album.cue names gone.flac, which is not there"), "{missing:?}");
    std::fs::write(dir.path().join("album.cue"), format!("FILE \"{one}\" WAVE\n")).unwrap();
    filing.m3u = true;
    std::fs::write(dir.path().join("album.m3u"), format!("# a note\n{one}\n")).unwrap();
    let issues = issues_of(dir.path(), &filing, false);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn a_playlist_keeps_its_names_when_it_starts_with_a_byte_order_mark() {
    let dir = Scratch::new("bom");
    let one = track_file(1, "One", false);
    put(dir.path(), &one, &track_tags(1, 1, "One", "Album", None));
    let mut filing = audio_only();
    filing.cue = true;
    filing.m3u = true;
    std::fs::write(dir.path().join("album.cue"), format!("\u{FEFF}FILE \"{one}\" WAVE\n")).unwrap();
    std::fs::write(dir.path().join("album.m3u"), format!("\u{FEFF}{one}\n")).unwrap();
    let issues = issues_of(dir.path(), &filing, false);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn a_missing_cover_is_reported_when_embedding_was_asked() {
    let dir = Scratch::new("cover");
    put(dir.path(), &track_file(1, "One", false), &track_tags(1, 1, "One", "Album", None));
    let mut filing = audio_only();
    filing.embed_cover = true;
    let without = issues_of(dir.path(), &filing, false);
    assert!(without.iter().all(|issue| !issue.contains("embedded cover")), "{without:?}");
    std::fs::write(dir.path().join("cover.jpg"), b"jpg").unwrap();
    let issues = issues_of(dir.path(), &filing, false);
    assert!(issues.iter().any(|issue| issue.ends_with(": no embedded cover")), "{issues:?}");

    let pictured = Scratch::new("front");
    std::fs::write(pictured.path().join("cover.jpg"), b"jpg").unwrap();
    std::fs::write(pictured.path().join("a.flac"), flac_with_picture(3)).unwrap();
    let tagged = issues_of(pictured.path(), &filing, false);
    assert!(tagged.iter().all(|issue| !issue.contains("embedded cover")), "{tagged:?}");
    assert!(tagged.iter().any(|issue| issue.contains("no TITLE")), "{tagged:?}");
}

#[test]
fn a_front_cover_block_is_type_three() {
    assert!(!has_front_cover(encoded()));
    assert!(has_front_cover(&flac_with_picture(3)));
    assert!(!has_front_cover(&flac_with_picture(4)));
    assert!(!has_front_cover(b"not a flac"));
}

#[test]
fn an_empty_folder_and_an_unreadable_file() {
    let dir = Scratch::new("empty");
    assert_eq!(issues_of(dir.path(), &audio_only(), false), vec!["no FLAC files in the folder".to_string()]);
    std::fs::write(dir.path().join("bad.flac"), b"xyz").unwrap();
    let issues = issues_of(dir.path(), &audio_only(), false);
    assert_eq!(issues, vec!["bad.flac: tags unreadable (Not a FLAC stream.)".to_string()]);
    assert!(filed::check_on(&dir.path().join("bad.flac"), &audio_only(), false).is_err());
}

#[test]
fn the_track_total_and_the_file_name() {
    let dir = Scratch::new("total");
    put(dir.path(), &track_file(1, "One", false), &track_tags(1, 9, "One", "Album", None));
    put(dir.path(), &track_file(2, "Two", false), &track_tags(2, 9, "Two", "Album", None));
    let issues = issues_of(dir.path(), &audio_only(), false);
    assert_eq!(issues, vec!["TRACKTOTAL is 9 but there are 2 tracks".to_string()]);

    let named = Scratch::new("name");
    put(named.path(), "wrong.flac", &track_tags(1, 1, "One", "Album", None));
    let issues = issues_of(named.path(), &audio_only(), false);
    assert_eq!(issues, vec!["wrong.flac: expected the name Artist - 01 - One.flac".to_string()]);
}

#[test]
fn windows_sees_a_flac_ignoring_ascii_case() {
    let dir = Scratch::new("case");
    let name = track_file(1, "Live: One", true).replace(".flac", ".FLAC");
    assert!(name.ends_with(".FLAC"), "{name}");
    put(dir.path(), &name, &track_tags(1, 1, "Live: One", "Album", None));
    assert_eq!(issues_of(dir.path(), &audio_only(), false), vec!["no FLAC files in the folder".to_string()]);
    let issues = issues_of(dir.path(), &audio_only(), true);
    assert!(issues.iter().any(|issue| issue.contains("expected the name") && issue.contains(".flac")), "{issues:?}");
    let matched = track_file(1, "Live: One", true);
    put(dir.path(), &matched, &track_tags(1, 1, "Live: One", "Album", None));
    // The .FLAC file is still there and still disagrees with the lower-case name.
    let both = issues_of(dir.path(), &audio_only(), true);
    assert!(both.iter().any(|issue| issue.starts_with("track numbers are")), "{both:?}");
}

fn flac_with_picture(kind: u32) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(b"fLaC");
    data.extend_from_slice(&[0x00, 0x00, 0x00, 34]);
    data.extend(vec![0u8; 34]);
    data.extend_from_slice(&[0x86, 0x00, 0x00, 8]);
    data.extend_from_slice(&kind.to_be_bytes());
    data.extend_from_slice(&[0, 0, 0, 0]);
    data
}
