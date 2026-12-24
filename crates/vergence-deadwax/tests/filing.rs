//! Filing: folder and track names, the cue, the playlist, the rip log, and a
//! tag rewrite. The fixtures are Deadwax's golden files. Nothing is written
//! under a home Music directory.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use vergence_deadwax::disc_id;
use vergence_deadwax::filing::{Filing, FolderStyle, TrackStyle};
use vergence_deadwax::flac::{decode_pcm, encode, read_tags, write_tags};
use vergence_deadwax::library::Tag;
use vergence_deadwax::names::{self, NAME_BYTES};
use vergence_deadwax::rip_log::{self, ArEntry, LogDisc, LogTrack};
use vergence_deadwax::sidecars::{self, CueDisc, CueTrack, SidecarTrack};
use vergence_deadwax::toc::{Toc, TocTrack};
use vergence_deadwax::whipper_log::{self, WhipperLog};

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn track_name(style: TrackStyle, artist: &str, number: i32, title: &str) -> String {
    names::track_on(style, artist, number, title, false)
}

#[test]
fn album_folders_follow_the_style() {
    let library = Path::new("/lib");
    let cases = [
        (FolderStyle::ArtistYearAlbum, "/lib/Thin Lizzy/1976 - Jailbreak"),
        (FolderStyle::ArtistAlbumYear, "/lib/Thin Lizzy/Jailbreak (1976)"),
        (FolderStyle::ArtistAlbum, "/lib/Thin Lizzy/Jailbreak"),
        (FolderStyle::ArtistDashAlbum, "/lib/Thin Lizzy - Jailbreak"),
    ];
    for (style, expected) in cases {
        assert_eq!(names::album_path_on(style, library, "Thin Lizzy", "1976", "Jailbreak", false), Path::new(expected));
    }
}

#[test]
fn track_files_follow_the_style() {
    assert_eq!(track_name(TrackStyle::ArtistNumberTitle, "AC/DC", 1, "Hells Bells"), "AC_DC - 01 - Hells Bells.flac");
    assert_eq!(track_name(TrackStyle::NumberDashTitle, "AC/DC", 1, "Hells Bells"), "01 - Hells Bells.flac");
    assert_eq!(track_name(TrackStyle::NumberTitle, "AC/DC", 1, "Hells Bells"), "01 Hells Bells.flac");
    assert_eq!(
        track_name(TrackStyle::ArtistNumberTitle, "Billy Joel", 3, "The Downeaster \"Alexa\""),
        "Billy Joel - 03 - The Downeaster 'Alexa'.flac"
    );
}

#[test]
fn the_default_filing_is_the_library_convention() {
    let filing = Filing::default();
    assert_eq!(filing.folder, FolderStyle::ArtistYearAlbum);
    assert_eq!(filing.track, TrackStyle::ArtistNumberTitle);
    assert!(!filing.embed_cover);
    assert!(filing.back_cover && filing.cue && filing.m3u && filing.replay_gain);
    assert!(!filing.lyrics);
    assert!(filing.plain_lyrics);
}

#[test]
fn windows_names_never_mean_a_place_or_a_device() {
    let cases = [
        ("AC\\DC", "AC_DC"),
        ("..\\a", ".._a"),
        ("Live: Volume 2", "Live_ Volume 2"),
        ("What?", "What_"),
        ("Who*", "Who_"),
        ("<Untitled>", "_Untitled_"),
        ("A|B", "A_B"),
        ("Trailing.", "Trailing"),
        ("Trailing ", "Trailing"),
        ("CON", "_CON"),
        ("nul.flac", "_nul.flac"),
        ("COM1", "_COM1"),
        ("COM10", "COM10"),
        ("Console", "Console"),
        ("AC/DC", "AC_DC"),
    ];
    for (name, expected) in cases {
        assert_eq!(names::safe(name, true), expected, "{name}");
    }
}

#[test]
fn windows_name_parts_keep_their_trailing_dots() {
    assert_eq!(names::part("99 Miles From L.A.", true), "99 Miles From L.A.");
    assert_eq!(names::part("R.E.M.", true), "R.E.M.");
    assert_eq!(names::part("Live: Volume 2", true), "Live_ Volume 2");
    assert_eq!(names::part("CON", true), "_CON");
    assert_eq!(
        names::track_on(TrackStyle::ArtistNumberTitle, "Art Garfunkel", 9, "99 Miles From L.A.", true),
        "Art Garfunkel - 09 - 99 Miles From L.A..flac"
    );
    assert_eq!(
        names::track_on(TrackStyle::ArtistNumberTitle, "R.E.M.", 1, "Radio Free Europe", true),
        "R.E.M. - 01 - Radio Free Europe.flac"
    );
}

#[test]
fn linux_names_keep_colons_and_a_trailing_dot() {
    assert_eq!(names::safe("Live: Volume 2", false), "Live: Volume 2");
    assert_eq!(names::safe("AC\\DC", false), "AC\\DC");
    assert_eq!(names::safe("...", false), "...");
    assert_eq!(names::safe("....", false), "....");
    assert_eq!(names::safe(".....", false), ".....");
    assert_eq!(names::safe("...", true), "_");
    assert_eq!(names::safe("..", false), "_");
    assert_eq!(names::safe(".", false), "_");
    assert_eq!(names::safe("", false), "_");
    assert_eq!(names::safe("AC/DC", false), "AC_DC");
    assert_eq!(names::artist_folder("R.E.M.", false), "R.E.M.");
    assert_eq!(names::artist_folder("R.E.M.", true), "R.E.M");
    assert_eq!(names::sidecar_on("R.E.M.", "Murmur", false), "R.E.M. - Murmur");
    assert_eq!(
        names::track_on(TrackStyle::ArtistNumberTitle, "Art Garfunkel", 9, "99 Miles From L.A.", false),
        "Art Garfunkel - 09 - 99 Miles From L.A..flac"
    );
}

#[test]
fn a_name_cannot_leave_the_library() {
    let library = "/home/x/Music";
    let cases = [
        ("..", "1979", "Album"),
        (".", "1979", "Album"),
        ("", "1979", "Album"),
        ("Artist", "../a", "Album"),
        ("Artist", "1979", ".."),
        ("Artist", "1979", "."),
    ];
    for (artist, year, album) in cases {
        for style in [
            FolderStyle::ArtistYearAlbum,
            FolderStyle::ArtistAlbumYear,
            FolderStyle::ArtistAlbum,
            FolderStyle::ArtistDashAlbum,
        ] {
            let path = names::album_path_on(style, Path::new(library), artist, year, album, false);
            let text = path.to_str().expect("utf-8");
            assert!(names::is_inside_on(library, text, false), "{style:?}: {text}");
            let depth = if style == FolderStyle::ArtistDashAlbum { 1 } else { 2 };
            let rest = text.strip_prefix(library).unwrap_or("").trim_start_matches('/');
            assert_eq!(rest.split('/').filter(|part| !part.is_empty()).count(), depth, "{text}");
        }
    }
    assert!(names::is_inside_on(library, "/home/x/Music/A/1979 - B", false));
    assert!(!names::is_inside_on(library, library, false));
    assert!(!names::is_inside_on(library, "/home/x/Music2/A", false));
    assert!(!names::is_inside_on(library, "/home/x/Music/../1979 - B", false));
    assert!(names::is_inside_on("C:/Music", "c:/music/A", true));
    assert!(!names::is_inside_on("C:/Music", "C:/Music2/A", true));
    assert!(names::is_inside_on("/", "/a", false));
    assert!(names::is_inside_on("/", "/", false));
}

#[test]
fn line_breaks_in_a_title_stay_out_of_the_file_name() {
    let name = names::track_on(TrackStyle::NumberDashTitle, "A", 1, "Song\n../evil\r\u{2028}x", false);
    assert!(!name.contains('\n'), "{name}");
    assert!(!name.contains('/'), "{name}");
    let playlist = sidecars::m3u(&[SidecarTrack {
        number: 1,
        file_name: name,
        title: "t".into(),
        performer: None,
        sectors: 1000,
    }]);
    assert_eq!(playlist.trim_end_matches('\n').lines().count(), 3);
}

#[test]
fn a_long_title_stays_inside_the_byte_limit() {
    let title = "Symphonie No. 9 – ".repeat(15) + "Finale ♪";
    let artist = "É".repeat(150);
    for style in [TrackStyle::ArtistNumberTitle, TrackStyle::NumberDashTitle, TrackStyle::NumberTitle] {
        let name = names::track_on(style, &artist, 1, &title, false);
        assert!(name.len() <= NAME_BYTES, "{style:?}: {} bytes", name.len());
        assert!(name.ends_with(".flac"), "{name}");
        assert!(!name.contains('\u{FFFD}'), "{name}");
    }
    let log_name = format!("{}.log", names::sidecar_on(&artist, &title, false));
    assert!(log_name.len() <= NAME_BYTES + 4, "{} bytes", log_name.len());
    let leaf = names::album_leaf(FolderStyle::ArtistYearAlbum, &artist, "1824", &title, false);
    assert!(leaf.len() <= 255, "{} bytes", leaf.len());
    assert_eq!(
        names::track_on(TrackStyle::ArtistNumberTitle, "Wiener Philharmoniker", 1, "Symphonie No. 9", false),
        "Wiener Philharmoniker - 01 - Symphonie No. 9.flac"
    );
    assert_eq!(names::shorten("café 🎻 x", "café 🎻".len()), "café 🎻");
    assert_eq!(names::shorten("e\u{0301}x", "e\u{0301}".len()), "e\u{0301}");
    let tone = "\u{1F466}\u{1F3FB}";
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let flag = "\u{1F1FA}\u{1F1F8}";
    let jamo = "\u{1100}\u{1161}\u{11A8}";
    assert_eq!(names::shorten(&format!("A{tone}"), tone.len()), "A", "{tone}");
    assert_eq!(names::shorten(family, family.len() - 1), "_", "{family}");
    assert_eq!(names::shorten(flag, flag.len() - 1), "_", "{flag}");
    assert_eq!(names::shorten(jamo, jamo.len() - 1), "_", "{jamo}");

    let dir = std::env::temp_dir().join(format!("deadwax-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join(names::track_on(TrackStyle::ArtistNumberTitle, &artist, 1, &title, false));
    std::fs::write(&path, b"").unwrap();
    assert!(path.is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_playlist_matches_whippers() {
    let (disc, toc) = disc_from_toc(&fixture("52nd-street.toc"));
    assert!(disc.tracks.iter().all(|track| !track.pre_emphasis));
    let titles = [
        "Big Shot",
        "Honesty",
        "My Life",
        "Zanzibar",
        "Stiletto",
        "Rosalinda's Eyes",
        "Half A Mile Away",
        "Until The Night",
        "52nd Street",
    ];
    assert_eq!(toc.tracks().len(), titles.len());
    let tracks = sidecar_tracks(&toc, "Billy Joel", &titles);
    assert_eq!(sidecars::m3u(&tracks), fixture("52nd-street.m3u"));
}

#[test]
fn the_cue_puts_each_pregap_at_the_end_of_the_previous_file() {
    let (disc, toc) = disc_from_toc(&fixture("anthology-of-bread.toc"));
    let titles: Vec<String> = (1..=toc.tracks().len()).map(|n| format!("T{n}")).collect();
    let cue = sidecars::cue(
        &disc,
        disc_id::cddb(&toc),
        "Bread",
        "Anthology of Bread",
        &sidecar_tracks(&toc, "Bread", &titles),
        "test",
    )
    .unwrap();
    let lines: Vec<&str> = cue.split('\n').collect();
    let ours: Vec<&str> = lines.iter().copied().map(str::trim).filter(|line| line.starts_with("INDEX ")).collect();
    let golden = fixture("anthology-of-bread.cue");
    let whipper: Vec<&str> = golden.split('\n').map(str::trim).filter(|line| line.starts_with("INDEX ")).collect();
    assert_eq!(ours, whipper);
    assert!(lines.contains(&"REM DISCID 0E0DE114"));
    assert!(lines.contains(&"CATALOG 0075596041423"));
    assert!(lines.contains(&"    PREGAP 00:00:33"));
    let track2 = lines.iter().position(|line| *line == "  TRACK 02 AUDIO").unwrap();
    assert_eq!(lines[track2 + 2], "    INDEX 00 03:09:47");
    assert!(lines[track2 + 3].starts_with("FILE \"Bread - 02 - T2.flac\""));
}

#[test]
fn a_bad_catalog_or_isrc_adds_no_cue_line() {
    assert_eq!(sidecars::isrc_code("USWB22400099").as_deref(), Some("USWB22400099"));
    assert_eq!(sidecars::isrc_code("USWB2240009"), None);
    assert_eq!(sidecars::catalog_number("0603497823567").as_deref(), Some("0603497823567"));
    assert_eq!(sidecars::catalog_number("886919012927").as_deref(), Some("886919012927"));
    assert_eq!(sidecars::catalog_number("06034978235a7"), None);

    let disc = CueDisc {
        catalog: Some("0603497823567\nFILE \"/etc/passwd\" WAVE".into()),
        tracks: vec![CueTrack {
            number: 1,
            pregap_sectors: 0,
            pre_emphasis: false,
            isrc: Some("USWB22400099\n    INDEX 01 99:00:00".into()),
        }],
    };
    let tracks = [SidecarTrack {
        number: 1,
        file_name: "01.flac".into(),
        title: "T\nFILE \"evil\" WAVE".into(),
        performer: None,
        sectors: 100,
    }];
    let cue = sidecars::cue(&disc, 0, "A", "B", &tracks, "x").unwrap();
    assert!(!cue.contains("/etc/passwd"), "{cue}");
    assert!(!cue.contains("99:00:00"), "{cue}");
    assert!(!cue.contains("CATALOG"), "{cue}");
    assert!(!cue.contains("ISRC"), "{cue}");
    assert_eq!(cue.lines().filter(|line| line.starts_with("FILE ")).count(), 1);

    let zeros = CueDisc { catalog: Some("0000000000000".into()), tracks: disc.tracks.clone() };
    let quiet = sidecars::cue(&zeros, 0, "A", "B", &tracks, "x").unwrap();
    assert!(!quiet.contains("CATALOG"), "{quiet}");
}

#[test]
fn the_table_of_contents_reads_as_the_ones_from_real_discs() {
    for name in ["52nd-street.toc", "anthology-of-bread.toc", "back-in-black.toc"] {
        let golden = fixture(name);
        let (disc, toc) = disc_from_toc(&golden);
        let ours = sidecars::toc(&toc, &disc, &BTreeSet::new()).unwrap();
        let all = tokenize(&golden);
        let (mut want, mut i) = (Vec::new(), 0);
        while i < all.len() {
            if all[i] == "CD_TEXT" {
                skip_block(&all, &mut i);
            } else {
                want.push(all[i].clone());
                i += 1;
            }
        }
        assert_eq!(tokenize(&ours), want, "{name}");
    }

    let (mut disc, toc) = disc_from_toc(&fixture("52nd-street.toc"));
    disc.catalog = Some("886919012927".into());
    disc.tracks[1].pre_emphasis = true;
    disc.tracks[1].isrc = Some("USWB22400099\"\nFILE".into());
    let text = sidecars::toc(&toc, &disc, &BTreeSet::from([2])).unwrap();
    assert!(text.contains("CATALOG \"0886919012927\""), "{text}");
    assert_eq!(text.matches("\nCOPY\nPRE_EMPHASIS\nTWO_CHANNEL_AUDIO\nFILE").count(), 1, "{text}");
}

#[test]
fn whipper_logs_verify() {
    for name in ["52nd-street.log", "turnstiles.log", "anthology-of-bread.log"] {
        assert!(rip_log::verify(&fixture(name)), "{name}");
    }
}

#[test]
fn a_log_verifies_and_reads_back() {
    let whipper = WhipperLog::parse(&fixture("52nd-street.log")).unwrap();
    let toc = whipper.to_toc().unwrap();
    let disc = LogDisc {
        drive: "PIONEER BD-RW   BDR-209D (revision 1.10)".into(),
        engine: "libcdio-paranoia 10.2+2.0.2 (libcdio 2.3.0)".into(),
        read_offset: 667,
        gap_detection: "cdrdao 1.2.6".into(),
        is_cdr: Some(false),
        album_artist: "Billy Joel".into(),
        album: "52nd Street".into(),
        cddb_id: disc_id::cddb(&toc),
        musicbrainz_id: disc_id::musicbrainz(&toc),
        musicbrainz_lookup_url: disc_id::attach_url(&toc, None),
        release_id: Some("8e79627f-0c4e-4bb6-85f3-92fbbc5430bc".into()),
        toc: toc.clone(),
        speed_limit: None,
    };
    let tracks: Vec<LogTrack> = whipper
        .tracks()
        .iter()
        .map(|track| LogTrack {
            number: track.number,
            file_name: format!("Billy Joel/1978 - 52nd Street/Billy Joel - {:02} - x.flac", track.number),
            peak: 1.0,
            pre_emphasis: false,
            speed: 9.5,
            test_crc: track.test_crc.expect("test crc"),
            copy_crc: track.copy_crc,
            repairs: 0,
            skipped_sectors: 0,
            v1: ArEntry { in_database: false, local_crc: 0, confidence: 0, remote_crc: None },
            v2: {
                let v2 = track.v2.as_ref().expect("v2");
                ArEntry {
                    in_database: true,
                    local_crc: v2.local_crc.expect("local"),
                    confidence: v2.confidence.expect("confidence"),
                    remote_crc: v2.remote_crc,
                }
            },
            status: "Copy OK".into(),
            reads: None,
            read_once: false,
        })
        .collect();

    let text = rip_log::write(&disc, &tracks, "0.1", "2026-09-24T12:00:00Z");
    assert!(rip_log::verify(&text));
    assert!(!rip_log::verify(&text.replace("Copy OK", "Copy 0K")));
    assert!(text.contains("All tracks accurately ripped"));
    assert!(text.contains("https://musicbrainz.org/release/8e79627f-0c4e-4bb6-85f3-92fbbc5430bc"));

    let back = WhipperLog::parse(&text).unwrap();
    assert_eq!(back.cddb_id, whipper.cddb_id);
    assert_eq!(back.musicbrainz_id, whipper.musicbrainz_id);
    assert_eq!(back.musicbrainz_toc(), whipper.musicbrainz_toc());
    let back_toc = back.to_toc().unwrap();
    assert_eq!(back_toc.tracks(), toc.tracks());
    assert_eq!(back_toc.leadout_lsn(), toc.leadout_lsn());
    assert_eq!(back.tracks().len(), whipper.tracks().len());
    for (got, want) in back.tracks().iter().zip(whipper.tracks()) {
        assert_eq!(got.number, want.number);
        assert_eq!(got.copy_crc, want.copy_crc);
        assert_eq!(
            got.v2.as_ref().and_then(|entry| entry.local_crc),
            want.v2.as_ref().and_then(|entry| entry.local_crc)
        );
        assert_eq!(got.status, want.status);
    }
}

#[test]
fn a_line_break_in_a_name_adds_no_log_line() {
    let toc = Toc::new(vec![TocTrack { number: 1, start_lsn: 0, is_audio: true }], 10_000).unwrap();
    let mut disc = LogDisc {
        drive: "drive\n  Forged: yes".into(),
        engine: "engine".into(),
        read_offset: 6,
        gap_detection: "gaps".into(),
        is_cdr: None,
        album_artist: "Artist".into(),
        album: "Album\nTracks:\n  1:\n    Test CRC: DEADBEEF\n    Status: Copy OK\nTOC:\n  1:\n    Start sector: 0\n    End sector: 1\nX".into(),
        cddb_id: 0x1234,
        musicbrainz_id: "id".into(),
        musicbrainz_lookup_url: "url".into(),
        release_id: Some("not-an-mbid\nTracks:".into()),
        toc,
        speed_limit: None,
    };
    let text = rip_log::write(&disc, &[], "x", "1970-01-01T00:00:00Z");
    assert!(!text.contains("CD-R detected"), "{text}");
    disc.is_cdr = Some(false);
    let asked = rip_log::write(&disc, &[], "x", "1970-01-01T00:00:00Z");
    assert!(asked.contains("CD-R detected: false"), "{asked}");
    disc.is_cdr = None;
    assert!(!text.contains("\nTracks:\n  1:"), "{text}");
    assert!(!text.contains("\n  Forged:"), "{text}");
    assert!(!text.contains("not-an-mbid"), "{text}");
    assert!(!text.contains("Drive speed limit"), "{text}");
    assert!(whipper_log::WhipperLog::parse(&text).unwrap().tracks().is_empty());

    disc.speed_limit = Some(8);
    disc.album = "Album".into();
    disc.drive = "drive".into();
    disc.release_id = None;
    let track = LogTrack {
        number: 1,
        file_name: "a\n    Status: Copy OK\nb.flac".into(),
        peak: 1.0,
        pre_emphasis: true,
        speed: 4.0,
        test_crc: 1,
        copy_crc: None,
        repairs: 0,
        skipped_sectors: 0,
        v1: ArEntry { in_database: false, local_crc: 0, confidence: 0, remote_crc: None },
        v2: ArEntry { in_database: true, local_crc: 2, confidence: 0, remote_crc: None },
        status: "Copy OK".into(),
        reads: Some("1 (AccurateRip v2, confidence 61)".into()),
        read_once: true,
    };
    let text = rip_log::write(&disc, &[track], "x", "1970-01-01T00:00:00Z");
    assert_eq!(text.lines().filter(|line| line.trim_start().starts_with("Status:")).count(), 1);
    assert!(text.contains("    Pre-emphasis: true"));
    assert!(text.contains("  Drive speed limit: 8x"));
    assert!(text.contains("    Reads: 1 (AccurateRip v2, confidence 61)"));
    assert!(text.contains("1 of 1 tracks read once"));
    assert!(text.contains("Found, NO exact match"));
    assert!(!text.contains("    Copy CRC:"));
    assert_eq!(text.lines().filter(|line| line.trim_start().starts_with("Status:")).count(), 1);
}

#[test]
fn tags_are_written_exactly_and_the_audio_is_unchanged() {
    let mut audio = vec![0u8; 64 * 4];
    audio[0] = 1;
    audio[1] = 2;
    let flac = encode(&audio, "Deadwax test").unwrap();
    let tags = [
        Tag::new("ALBUMARTIST", "AC/DC"),
        Tag::new("TITLE", "Back in Black"),
        Tag::new("DATE", "2003-02-18"),
        Tag::new("PERFORMER", "Angus Young"),
        Tag::new("PERFORMER", "Brian Johnson"),
        Tag::new("TITLE_NOTE", "Crücial Crüe – ’"),
    ];
    let once = write_tags(&flac, &tags).unwrap();
    let twice = write_tags(&once, &tags).unwrap();
    assert_eq!(sorted(&read_tags(&twice).unwrap()), sorted(&tags));
    let (pcm, _) = decode_pcm(&twice).unwrap();
    assert_eq!(pcm, audio);
}

fn sorted(tags: &[Tag]) -> Vec<String> {
    let mut lines: Vec<String> = tags.iter().map(|tag| format!("{}={}", tag.key, tag.value)).collect();
    lines.sort();
    lines
}

fn sidecar_tracks(toc: &Toc, artist: &str, titles: &[impl AsRef<str>]) -> Vec<SidecarTrack> {
    toc.tracks()
        .iter()
        .map(|track| {
            let title = titles[(track.number - 1) as usize].as_ref();
            let end = toc.end_lsn(track.number).expect("end");
            SidecarTrack {
                number: track.number,
                file_name: names::track_on(TrackStyle::ArtistNumberTitle, artist, track.number, title, false),
                title: title.to_string(),
                performer: None,
                sectors: end - track.start_lsn,
            }
        })
        .collect()
}

struct Built {
    is_audio: bool,
    isrc: Option<String>,
    pregap: i32,
    length: i32,
    pre_emphasis: bool,
}

fn disc_from_toc(text: &str) -> (CueDisc, Toc) {
    let tokens = tokenize(text);
    let mut built: Vec<Built> = Vec::new();
    let mut catalog = None;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].as_str() {
            "CD_TEXT" => skip_block(&tokens, &mut i),
            "CATALOG" => {
                catalog = tokens.get(i + 1).map(String::as_str).and_then(sidecars::catalog_number);
                i += 2;
            }
            "TRACK" => {
                let kind = tokens.get(i + 1).map(String::as_str).unwrap_or("");
                built.push(Built { is_audio: kind == "AUDIO", isrc: None, pregap: 0, length: 0, pre_emphasis: false });
                i += 2;
            }
            "NO" => {
                if tokens.get(i + 1).map(String::as_str) == Some("PRE_EMPHASIS")
                    && let Some(track) = built.last_mut()
                {
                    track.pre_emphasis = false;
                }
                i += 2;
            }
            "PRE_EMPHASIS" => {
                if let Some(track) = built.last_mut() {
                    track.pre_emphasis = true;
                }
                i += 1;
            }
            "ISRC" => {
                let code = tokens.get(i + 1).map(String::as_str).unwrap_or("");
                if let Some(track) = built.last_mut() {
                    track.isrc = sidecars::isrc_code(code);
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
    let mut cue_tracks = Vec::with_capacity(built.len());
    let mut at = 0i32;
    for (n, track) in built.iter().enumerate() {
        tracks.push(TocTrack { number: (n as i32) + 1, start_lsn: at + track.pregap, is_audio: track.is_audio });
        cue_tracks.push(CueTrack {
            number: (n as i32) + 1,
            pregap_sectors: track.pregap,
            pre_emphasis: track.pre_emphasis,
            isrc: track.isrc.clone(),
        });
        at += track.length;
    }
    (CueDisc { catalog, tracks: cue_tracks }, Toc::new(tracks, at).expect("toc"))
}

/// `{` and `}` are their own tokens when a space separates them, and they are
/// glued on when it does not (`0}`). Count both.
fn skip_block(tokens: &[String], i: &mut usize) {
    *i += 1;
    if !tokens.get(*i).is_some_and(|token| token.contains('{')) {
        return;
    }
    let mut depth = 0i32;
    while *i < tokens.len() {
        depth += brace_delta(&tokens[*i]);
        *i += 1;
        if depth <= 0 {
            return;
        }
    }
}

fn brace_delta(token: &str) -> i32 {
    token.chars().filter(|c| *c == '{').count() as i32 - token.chars().filter(|c| *c == '}').count() as i32
}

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
