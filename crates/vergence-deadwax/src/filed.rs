//! The album just written, checked against the filing choices.
//!
//! Every track is tagged, every file is named in the chosen style, the
//! playlists that were asked for name files that are there, the cover is
//! embedded when that was asked for, and one album gain is on every track
//! when ReplayGain is on. The folder's own name is left alone: a disc kept
//! with its set is named for the set, on purpose. This only reads.

use std::path::Path;

use crate::filing::Filing;
use crate::flac::{self, read_tags};
use crate::library::Tag;
use crate::names;

const REQUIRED: [&str; 6] = ["TITLE", "ARTIST", "ALBUM", "ALBUMARTIST", "TRACKNUMBER", "DATE"];
const SHARED: [&str; 6] = ["ALBUM", "ALBUMARTIST", "DATE", "DISCNUMBER", "TRACKTOTAL", "MUSICBRAINZ_ALBUMID"];

struct DirFile {
    name: String,
    path: std::path::PathBuf,
}

/// The issues in `album_dir`, using this machine's file-name rules.
///
/// An empty list means the folder matches the choices. A folder that cannot
/// be listed is an error. A track that cannot be read is one issue, and the
/// rest of the folder is still checked. No FLAC files is a finished answer,
/// one issue long.
pub fn check(album_dir: &Path, filing: &Filing) -> Result<Vec<String>, String> {
    check_on(album_dir, filing, cfg!(windows))
}

/// [`check`] with the Windows file-name rules chosen by the caller.
pub fn check_on(album_dir: &Path, filing: &Filing, windows: bool) -> Result<Vec<String>, String> {
    let entries = read_entries(album_dir)?;
    let flacs: Vec<&DirFile> = entries.iter().filter(|entry| is_ext(&entry.name, ".flac", windows)).collect();
    if flacs.is_empty() {
        return Ok(vec!["no FLAC files in the folder".to_string()]);
    }

    let mut issues = Vec::new();
    // Keys stay in the order the first track introduced them, which is the
    // shared list when every track has them all.
    let mut seen: Vec<(String, Vec<String>)> = Vec::new();
    let mut numbers = Vec::new();
    let cover = filing.embed_cover && cover_exists(&entries, windows);

    for flac in &flacs {
        let name = &flac.name;
        let bytes = match std::fs::read(&flac.path) {
            Ok(bytes) => bytes,
            Err(err) => {
                issues.push(format!("{name}: tags unreadable ({err})"));
                continue;
            }
        };
        let tags = match read_tags(&bytes) {
            Ok(tags) => tags,
            Err(err) => {
                issues.push(format!("{name}: tags unreadable ({err})"));
                continue;
            }
        };

        let missing: Vec<&str> = REQUIRED.iter().copied().filter(|key| blank(tag_value(&tags, key))).collect();
        if !missing.is_empty() {
            issues.push(format!("{name}: no {}", missing.join(", ")));
        }
        for key in SHARED {
            if let Some(value) = tag_value(&tags, key)
                && !value.is_empty()
            {
                remember(&mut seen, key, value);
            }
        }
        if let Some(number) = tag_value(&tags, "TRACKNUMBER").and_then(track_number) {
            numbers.push(number);
            if let Some(title) = tag_value(&tags, "TITLE") {
                let artist = tag_value(&tags, "ALBUMARTIST").unwrap_or("");
                let expected = names::track_on(filing.track, artist, number, title, windows);
                if expected != *name {
                    issues.push(format!("{name}: expected the name {expected}"));
                }
            }
        }
        if filing.replay_gain {
            match tag_value(&tags, "REPLAYGAIN_ALBUM_GAIN") {
                Some(value) if !value.trim().is_empty() => remember(&mut seen, "REPLAYGAIN_ALBUM_GAIN", value),
                _ => issues.push(format!("{name}: no ReplayGain")),
            }
        }
        if cover && !flac::has_front_cover(&bytes) {
            issues.push(format!("{name}: no embedded cover"));
        }
    }

    for (key, values) in &seen {
        if values.len() > 1 {
            let mut ordered = values.clone();
            ordered.sort();
            let shown = ordered.iter().map(|value| show(value)).collect::<Vec<_>>().join(" | ");
            issues.push(format!("the tracks disagree on {key}: {shown}"));
        }
    }

    if !numbers.is_empty() {
        numbers.sort();
        let duplicate = numbers.windows(2).any(|pair| pair[0] == pair[1]);
        let sequential =
            numbers.iter().enumerate().all(|(index, number)| i32::try_from(index + 1).ok() == Some(*number));
        if duplicate || !sequential {
            let list = numbers.iter().map(|number| number.to_string()).collect::<Vec<_>>().join(",");
            issues.push(format!("track numbers are {list}, not 1 to {}", numbers.len()));
        }
    }
    if let Some((_, totals)) = seen.iter().find(|(key, _)| key == "TRACKTOTAL")
        && totals.len() == 1
        && let Ok(total) = totals[0].trim().parse::<i32>()
        && usize::try_from(total).ok() != Some(flacs.len())
    {
        issues.push(format!("TRACKTOTAL is {total} but there are {} tracks", flacs.len()));
    }

    if filing.cue {
        playlist(&entries, album_dir, ".cue", windows, &mut issues, cue_files);
    }
    if filing.m3u {
        playlist(&entries, album_dir, ".m3u", windows, &mut issues, m3u_files);
    }
    Ok(issues)
}

fn read_entries(dir: &Path) -> Result<Vec<DirFile>, String> {
    let listed = std::fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let mut entries = Vec::new();
    for item in listed {
        let item = item.map_err(|err| format!("{}: {err}", dir.display()))?;
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        entries.push(DirFile { name: item.file_name().to_string_lossy().into_owned(), path });
    }
    // Ordinal order, so two files do not depend on the directory's own order.
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

fn playlist(
    entries: &[DirFile],
    album_dir: &Path,
    ext: &str,
    windows: bool,
    issues: &mut Vec<String>,
    listed: fn(&str) -> Vec<String>,
) {
    let Some(file) = entries.iter().find(|entry| is_ext(&entry.name, ext, windows)) else {
        issues.push(format!("no {ext} file"));
        return;
    };
    let raw = match std::fs::read_to_string(&file.path) {
        Ok(text) => text,
        Err(err) => {
            issues.push(format!("{}: unreadable ({err})", file.name));
            return;
        }
    };
    // A reader drops a leading byte order mark, so a playlist saved with one
    // still names the files.
    let text = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    for name in listed(text) {
        // An absolute name replaces the folder, which is what a rooted cue asks.
        if !album_dir.join(&name).is_file() {
            issues.push(format!("{} names {name}, which is not there", file.name));
        }
    }
}

fn cue_files(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in text.split('\n') {
        let line = line.trim();
        if !line.starts_with("FILE ") {
            continue;
        }
        let Some(end) = line.rfind(' ') else { continue };
        if end < 5 {
            continue;
        }
        names.push(line[5..end].trim().trim_matches('"').to_string());
    }
    names
}

fn m3u_files(text: &str) -> Vec<String> {
    text.split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

fn cover_exists(entries: &[DirFile], windows: bool) -> bool {
    entries.iter().any(
        |entry| {
            if windows { entry.name.eq_ignore_ascii_case("cover.jpg") } else { entry.name == "cover.jpg" }
        },
    )
}

fn is_ext(name: &str, ext: &str, windows: bool) -> bool {
    let Some(dot) = name.rfind('.') else { return false };
    let found = &name[dot..];
    if windows { found.eq_ignore_ascii_case(ext) } else { found == ext }
}

fn tag_value<'a>(tags: &'a [Tag], key: &str) -> Option<&'a str> {
    tags.iter().find(|tag| tag.key == key).map(|tag| tag.value.as_str())
}

fn blank(value: Option<&str>) -> bool {
    value.is_none_or(|text| text.trim().is_empty())
}

fn track_number(value: &str) -> Option<i32> {
    value.split('/').next().unwrap_or(value).trim().parse().ok()
}

fn remember(seen: &mut Vec<(String, Vec<String>)>, key: &str, value: &str) {
    if let Some((_, values)) = seen.iter_mut().find(|(existing, _)| existing == key) {
        if !values.iter().any(|kept| kept == value) {
            values.push(value.to_string());
        }
    } else {
        seen.push((key.to_string(), vec![value.to_string()]));
    }
}

/// One report line. A line break, an escape, or a bidi control is written out
/// as text, so a tag cannot forge a second line or drive the terminal.
fn show(text: &str) -> String {
    if !text.chars().any(is_unsafe) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if !is_unsafe(ch) {
            out.push(ch);
        } else {
            match ch {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                _ => out.push_str(&format!("\\u{{{:X}}}", u32::from(ch))),
            }
        }
    }
    out
}

fn is_unsafe(ch: char) -> bool {
    let code = u32::from(ch);
    code < 0x20
        || (0x7F..=0x9F).contains(&code)
        || ch == '\u{2028}'
        || ch == '\u{2029}'
        || ('\u{202A}'..='\u{202E}').contains(&ch)
        || ('\u{2066}'..='\u{2069}').contains(&ch)
}

#[cfg(test)]
mod tests {
    use super::{is_unsafe, show};

    #[test]
    fn a_safe_title_is_unchanged_and_a_break_is_escaped() {
        assert_eq!(show("Plain title, café"), "Plain title, café");
        assert_eq!(show(""), "");
        let forged = "evil]\n\nG5: PASS, the Deadwax rip matches whipper.\n\u{1b}[31mred\u{1b}[0m\u{2028}\u{202e}abc";
        let shown = show(forged);
        assert!(shown.contains("\\nG5: PASS"), "{shown}");
        assert!(shown.contains("\\u{1B}[31m"), "{shown}");
        assert!(shown.chars().all(|ch| !is_unsafe(ch)), "{shown}");
    }
}
