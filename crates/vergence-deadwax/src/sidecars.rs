//! The `.cue`, `.m3u` and `.toc` beside a rip.
//!
//! Each file runs from one track's index 01 to the next, so a later track's
//! pregap sits at the end of the previous file. That is the layout the TOC
//! lengths already assume. The gap before track 1 is a PREGAP line. One
//! catalog and one ISRC are written, and only when they have the shape a disc
//! code has, so a stray line break cannot add a cue line.

use std::collections::BTreeSet;

use crate::toc::Toc;

/// What the cue needs from the disc, already taken out of the TOC text.
/// CD-Text is not read here. When it is, an absent ISRC falls back to the
/// CD-Text ISRC, which is what the C# writes (`Isrc`, then `Text.Isrc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueTrack {
    pub number: i32,
    pub pregap_sectors: i32,
    pub pre_emphasis: bool,
    pub isrc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueDisc {
    pub catalog: Option<String>,
    pub tracks: Vec<CueTrack>,
}

/// One file the cue and the playlist both name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarTrack {
    pub number: i32,
    pub file_name: String,
    pub title: String,
    pub performer: Option<String>,
    pub sectors: i32,
}

/// An ISRC is 12 letters and digits. Anything else is dropped: the cue writes
/// it unquoted, and a line break in it would add a line.
pub fn isrc_code(text: &str) -> Option<String> {
    if text.len() == 12 && text.bytes().all(|c| c.is_ascii_alphanumeric()) { Some(text.to_string()) } else { None }
}

/// A catalog number is 12 or 13 digits. The cue also drops one that is all
/// zeros; [`catalog_number`] itself keeps it, so a caller can tell those apart.
pub fn catalog_number(text: &str) -> Option<String> {
    if matches!(text.len(), 12 | 13) && text.bytes().all(|c| c.is_ascii_digit()) {
        Some(text.to_string())
    } else {
        None
    }
}

/// Gaps-appended cue. `cddb_id` is printed in eight uppercase hex digits.
/// A sidecar track with no matching disc track is an error.
pub fn cue(
    disc: &CueDisc,
    cddb_id: u32,
    album_artist: &str,
    album: &str,
    tracks: &[SidecarTrack],
    version: &str,
) -> Result<String, String> {
    let mut out = String::new();
    push(&mut out, &format!("REM DISCID {cddb_id:08X}"));
    push(&mut out, &format!("REM COMMENT \"Deadwax {version}\""));
    push(&mut out, "REM TITLES \"MusicBrainz\"");
    if let Some(catalog) =
        disc.catalog.as_deref().and_then(catalog_number).filter(|code| code.chars().any(|c| c != '0'))
    {
        push(&mut out, &format!("CATALOG {catalog}"));
    }
    push(&mut out, &format!("PERFORMER {}", quote(album_artist)));
    push(&mut out, &format!("TITLE {}", quote(album)));

    for (i, track) in tracks.iter().enumerate() {
        let info = disc
            .tracks
            .iter()
            .find(|item| item.number == track.number)
            .ok_or_else(|| format!("The cue has no track {}.", track.number))?;
        let gap_in_previous = i > 0 && info.pregap_sectors > 0;
        if !gap_in_previous {
            push(&mut out, &format!("FILE {} WAVE", quote(&track.file_name)));
        }
        push(&mut out, &format!("  TRACK {:02} AUDIO", track.number));
        if info.pre_emphasis {
            push(&mut out, "    FLAGS PRE");
        }
        push(&mut out, &format!("    TITLE {}", quote(&track.title)));
        if let Some(performer) = track.performer.as_deref().filter(|performer| *performer != album_artist) {
            push(&mut out, &format!("    PERFORMER {}", quote(performer)));
        }
        // Subchannel ISRC only, until CD-Text can supply the fallback above.
        if let Some(isrc) = info.isrc.as_deref().and_then(isrc_code) {
            push(&mut out, &format!("    ISRC {isrc}"));
        }
        if i == 0 && info.pregap_sectors > 0 {
            push(&mut out, &format!("    PREGAP {}", msf(info.pregap_sectors)));
        } else if gap_in_previous {
            let at = tracks[i - 1].sectors.wrapping_sub(info.pregap_sectors);
            push(&mut out, &format!("    INDEX 00 {}", msf(at)));
            push(&mut out, &format!("FILE {} WAVE", quote(&track.file_name)));
        }
        push(&mut out, "    INDEX 01 00:00:00");
    }
    Ok(out)
}

/// The disc's table of contents, in the text form cdrdao's manual describes.
/// It is a record, not a way to play the album: `data.wav` stands for the
/// disc read whole, from track 1's start, and each track begins at its gap.
/// `copy_permitted` are the tracks whose control bits allow a digital copy.
/// Only audio tracks are listed.
pub fn toc(toc: &Toc, disc: &CueDisc, copy_permitted: &BTreeSet<i32>) -> Result<String, String> {
    let mut out = String::from("CD_DA\n\n");
    if let Some(catalog) =
        disc.catalog.as_deref().and_then(catalog_number).filter(|code| code.chars().any(|c| c != '0'))
    {
        // The field is 13 digits; a 12-digit code is one with its first 0 left off.
        push(&mut out, &format!("CATALOG \"{catalog:0>13}\""));
    }
    let origin = disc
        .tracks
        .first()
        .and_then(|track| toc.track(track.number))
        .ok_or("The disc has no audio track to list.")?
        .start_lsn;
    for (i, info) in disc.tracks.iter().enumerate() {
        let number = info.number;
        let start = toc.track(number).ok_or_else(|| format!("Track {number} is not on the disc."))?.start_lsn;
        let end = toc.end_lsn(number).ok_or_else(|| format!("Track {number} has no end."))?;
        // The next track's gap is the next track's, when it follows directly.
        let next_gap = disc
            .tracks
            .get(i + 1)
            .filter(|next| toc.track(next.number).is_some_and(|track| track.start_lsn == end))
            .map_or(0, |next| next.pregap_sectors);
        let gap = info.pregap_sectors;
        push(&mut out, &format!("\n// Track {number}"));
        push(&mut out, "TRACK AUDIO");
        push(&mut out, if copy_permitted.contains(&number) { "COPY" } else { "NO COPY" });
        push(&mut out, if info.pre_emphasis { "PRE_EMPHASIS" } else { "NO PRE_EMPHASIS" });
        push(&mut out, "TWO_CHANNEL_AUDIO");
        if let Some(isrc) = info.isrc.as_deref().and_then(isrc_code) {
            push(&mut out, &format!("ISRC \"{isrc}\""));
        }
        // What lies before track 1 is not in the file, so its length stands in.
        let in_file = if i == 0 { 0 } else { gap };
        if i == 0 && gap > 0 {
            push(&mut out, &format!("SILENCE {}", msf(gap)));
        }
        let from = start - in_file - origin;
        let from = if from == 0 { "0".to_string() } else { msf(from) };
        push(&mut out, &format!("FILE \"data.wav\" {from} {}", msf(end - next_gap - (start - in_file))));
        if gap > 0 {
            push(&mut out, &format!("START {}", msf(gap)));
        }
        out.push('\n');
    }
    Ok(out)
}

/// The playlist whipper writes: the file name after the comma, and the length
/// in whole seconds, rounded down.
pub fn m3u(tracks: &[SidecarTrack]) -> String {
    let mut out = String::from("#EXTM3U\n");
    for track in tracks {
        let seconds = i64::from(track.sectors) * 588 / 44_100;
        let name = &track.file_name;
        out.push_str(&format!("#EXTINF:{seconds},{name}\n{name}\n"));
    }
    out
}

fn push(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
}

/// `mm:ss:ff` at 75 frames a second. Division is toward zero, as the lengths
/// in a cue are.
fn msf(sectors: i32) -> String {
    let fps = Toc::SECTORS_PER_SECOND;
    format!("{:02}:{:02}:{:02}", sectors / (60 * fps), (sectors / fps) % 60, sectors % fps)
}

/// A cue string has no escapes. A double quote becomes a single quote, a CR
/// is dropped, and a LF becomes a space, so a title cannot open a new line.
fn quote(text: &str) -> String {
    let mut inner = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => inner.push('\''),
            '\r' => {}
            '\n' => inner.push(' '),
            c => inner.push(c),
        }
    }
    format!("\"{inner}\"")
}
