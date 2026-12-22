//! The rip log. The layout follows whipper where the meaning is the same, so
//! [`crate::whipper_log`] reads it back, and a log in the library looks like
//! the ones already there.
//!
//! The last line is the SHA-256 of the text above it: the hash of the bytes up
//! to, and not including, the newline before `SHA-256 hash:`. A value that
//! could be read as more than one line is flattened first. A line break in a
//! title must not be able to add a track that was never ripped.

use crate::disc_id::is_mbid;
use crate::hash::sha256;
use crate::toc::Toc;

/// One AccurateRip answer for a track, version 1 or version 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArEntry {
    pub in_database: bool,
    pub local_crc: u32,
    pub confidence: i32,
    pub remote_crc: Option<u32>,
}

/// One track in the log. `copy_crc` is absent when the track was read once:
/// no second copy was read, so the log does not claim one. `reads` absent
/// leaves that line out.
#[derive(Debug, Clone, PartialEq)]
pub struct LogTrack {
    pub number: i32,
    pub file_name: String,
    pub peak: f64,
    pub pre_emphasis: bool,
    pub speed: f64,
    pub test_crc: u32,
    pub copy_crc: Option<u32>,
    pub repairs: i32,
    pub skipped_sectors: i32,
    pub v1: ArEntry,
    pub v2: ArEntry,
    pub status: String,
    pub reads: Option<String>,
    pub read_once: bool,
}

/// The disc the log describes. `created` is not stored here: the caller passes
/// the UTC timestamp already formatted, so this crate does not own a clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogDisc {
    pub drive: String,
    pub engine: String,
    pub read_offset: i32,
    pub gap_detection: String,
    pub is_cdr: bool,
    pub album_artist: String,
    pub album: String,
    pub cddb_id: u32,
    pub musicbrainz_id: String,
    pub musicbrainz_lookup_url: String,
    pub release_id: Option<String>,
    pub toc: Toc,
    pub speed_limit: Option<i32>,
}

/// The log text, including its hash line. `created_utc` is `yyyy-MM-ddTHH:mm:ssZ`.
pub fn write(disc: &LogDisc, tracks: &[LogTrack], version: &str, created_utc: &str) -> String {
    let mut out = String::new();
    line(&mut out, &format!("Log created by: Deadwax {version}"));
    line(&mut out, &format!("Log creation date: {created_utc}"));
    line(&mut out, "");
    line(&mut out, "Ripping phase information:");
    line(&mut out, &format!("  Drive: {}", yaml(&disc.drive)));
    line(&mut out, &format!("  Extraction engine: {}", disc.engine));
    line(&mut out, "  Defeat audio cache: false");
    line(&mut out, &format!("  Read offset correction: {}", disc.read_offset));
    line(&mut out, "  Overread into lead-out: false");
    if let Some(speed) = disc.speed_limit {
        line(&mut out, &format!("  Drive speed limit: {speed}x"));
    }
    line(&mut out, &format!("  Gap detection: {}", disc.gap_detection));
    line(&mut out, &format!("  CD-R detected: {}", if disc.is_cdr { "true" } else { "false" }));
    line(&mut out, "");
    line(&mut out, "CD metadata:");
    line(&mut out, "  Release:");
    line(&mut out, &format!("    Artist: {}", yaml(&disc.album_artist)));
    line(&mut out, &format!("    Title: {}", yaml(&disc.album)));
    line(&mut out, &format!("  CDDB Disc ID: {:08x}", disc.cddb_id));
    line(&mut out, &format!("  MusicBrainz Disc ID: {}", disc.musicbrainz_id));
    line(&mut out, &format!("  MusicBrainz lookup URL: {}", disc.musicbrainz_lookup_url));
    if let Some(id) = disc.release_id.as_deref().filter(|id| is_mbid(id)) {
        line(&mut out, &format!("  MusicBrainz Release URL: https://musicbrainz.org/release/{id}"));
    }
    line(&mut out, "");
    line(&mut out, "TOC:");
    let toc_tracks = disc.toc.tracks();
    for (i, track) in toc_tracks.iter().enumerate() {
        let end = if i + 1 < toc_tracks.len() { toc_tracks[i + 1].start_lsn } else { disc.toc.leadout_lsn() };
        line(&mut out, &format!("  {}:", track.number));
        line(&mut out, &format!("    Start: {}", msf(track.start_lsn)));
        line(&mut out, &format!("    Length: {}", msf(end.wrapping_sub(track.start_lsn))));
        line(&mut out, &format!("    Start sector: {}", track.start_lsn));
        line(&mut out, &format!("    End sector: {}", end.wrapping_sub(1)));
        line(&mut out, "");
    }
    line(&mut out, "Tracks:");
    for track in tracks {
        line(&mut out, &format!("  {}:", track.number));
        // '/' on every platform, so the same rip logs the same text.
        let file_name = track.file_name.replace('\\', "/");
        line(&mut out, &format!("    Filename: {}", yaml(&file_name)));
        line(&mut out, &format!("    Peak level: {}", format_peak(track.peak)));
        line(&mut out, &format!("    Pre-emphasis:{}", if track.pre_emphasis { " true" } else { "" }));
        line(&mut out, &format!("    Extraction speed: {:.1} X", track.speed));
        line(&mut out, &format!("    Repairs: {}", track.repairs));
        line(&mut out, &format!("    Skipped sectors: {}", track.skipped_sectors));
        line(&mut out, &format!("    Test CRC: {}", hex8(track.test_crc)));
        if let Some(copy) = track.copy_crc {
            line(&mut out, &format!("    Copy CRC: {}", hex8(copy)));
        }
        write_ar(&mut out, "v1", &track.v1);
        write_ar(&mut out, "v2", &track.v2);
        if let Some(reads) = &track.reads {
            line(&mut out, &format!("    Reads: {reads}"));
        }
        line(&mut out, &format!("    Status: {}", track.status));
        line(&mut out, "");
    }

    let accurate = tracks.iter().filter(|t| t.v1.confidence > 0 || t.v2.confidence > 0).count();
    let in_database = tracks.iter().filter(|t| t.v1.in_database || t.v2.in_database).count();
    let healthy = tracks.iter().all(|t| t.status == "Copy OK");
    let summary = if accurate == tracks.len() {
        "All tracks accurately ripped".to_string()
    } else if in_database == 0 {
        "None of the tracks are present in the AccurateRip database".to_string()
    } else {
        format!("{accurate} of {} tracks accurately ripped", tracks.len())
    };
    line(&mut out, "Conclusive status report:");
    line(&mut out, &format!("  AccurateRip summary: {summary}"));
    line(&mut out, &format!("  Health status: {}", if healthy { "No errors occurred" } else { "There were errors" }));
    if tracks.iter().any(|t| t.reads.is_some()) {
        let once = tracks.iter().filter(|t| t.read_once).count();
        let n = tracks.len();
        line(
            &mut out,
            &format!("  Reads: {once} of {n} tracks read once, proven by AccurateRip; {} read twice or more", n - once),
        );
    }
    line(&mut out, "  EOF: End of status report");

    let digest = hex_upper(&sha256(out.as_bytes()));
    format!("{out}\nSHA-256 hash: {digest}\n")
}

/// Whether the SHA-256 line matches the text above it. Whipper's logs and
/// this crate's are checked the same way.
pub fn verify(log: &str) -> bool {
    let Some(at) = log.rfind("\nSHA-256 hash:") else { return false };
    let claimed = log[at + "\nSHA-256 hash:".len()..].trim();
    hex_upper(&sha256(&log.as_bytes()[..at])).eq_ignore_ascii_case(claimed)
}

fn write_ar(out: &mut String, label: &str, entry: &ArEntry) {
    line(out, &format!("    AccurateRip {label}:"));
    if !entry.in_database {
        line(out, "      Result: Track not present in AccurateRip database");
        return;
    }
    if entry.confidence > 0 {
        line(out, "      Result: Found, exact match");
        line(out, &format!("      Confidence: {}", entry.confidence));
    } else {
        line(out, "      Result: Found, NO exact match");
    }
    line(out, &format!("      Local CRC: {}", hex8(entry.local_crc)));
    if let Some(remote) = entry.remote_crc {
        line(out, &format!("      Remote CRC: {}", hex8(remote)));
    }
}

fn line(out: &mut String, text: &str) {
    out.push_str(text);
    out.push('\n');
}

fn msf(sectors: i32) -> String {
    let fps = Toc::SECTORS_PER_SECOND;
    format!("{:02}:{:02}:{:02}", sectors / (60 * fps), (sectors / fps) % 60, sectors % fps)
}

fn hex8(value: u32) -> String {
    format!("{value:08X}")
}

fn hex_upper(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0xf)] as char);
    }
    out
}

/// `0.######`: at least one digit, and up to six after the point, trailing
/// zeros left off. `1.0` is `1`.
fn format_peak(peak: f64) -> String {
    let mut text = format!("{peak:.6}");
    if let Some(dot) = text.find('.') {
        let kept = text[dot + 1..].trim_end_matches('0').len();
        text.truncate(dot + 1 + kept);
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

/// Quote a value when YAML, and whipper, would otherwise misread it: a
/// colon-space, a leading mark, or a string of digits. Unsafe characters
/// become spaces first.
fn yaml(text: &str) -> String {
    let text = one_line(text);
    let first = text.chars().next();
    let needs = text.contains(": ")
        || text.contains(" #")
        || text.is_empty()
        || first.is_some_and(|c| "'\"&*!|>%@`{}[],?-#".contains(c))
        || (!text.is_empty() && text.chars().all(|c| c.is_ascii_digit()));
    if needs { format!("'{}'", text.replace('\'', "''")) } else { text }
}

/// C0 and C1 controls, the line and paragraph separators, and the bidi
/// controls, each turned into a space. The value stays on the line it was
/// given.
fn one_line(text: &str) -> String {
    text.chars().map(|c| if is_unsafe(c) { ' ' } else { c }).collect()
}

fn is_unsafe(c: char) -> bool {
    (c as u32) < 0x20
        || (0x7F..=0x9F).contains(&(c as u32))
        || c == '\u{2028}'
        || c == '\u{2029}'
        || ('\u{202A}'..='\u{202E}').contains(&c)
        || ('\u{2066}'..='\u{2069}').contains(&c)
}
