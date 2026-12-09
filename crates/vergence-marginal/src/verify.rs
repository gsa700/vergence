//! The checks a written copy must pass before it may replace the original:
//! the Avalonia Marginal's TagWriter.Verify, for FLAC. Anything not asked for
//! that differs, and the copy is thrown away.
//!
//! The copy is read twice: by this crate's parser ([`crate::flac`]), and by
//! Hymie's own reader (`vergence_hymie::tags`, what AlbumWall and File Viewer
//! read), which shares no code with it. A field must read back as asked in
//! both, so a mistake in one parser cannot pass for the truth.

use std::collections::HashSet;

use crate::change::{Change, Op};
use crate::fields::{self, DISC, LYRICS, TRACK};
use crate::flac::{self, Flac};

/// `Ok` when `after` holds exactly what `changes` asked of `before`, and
/// nothing else is different; otherwise what is wrong, in words.
pub fn verify(before: &[u8], after: &[u8], changes: &[Change]) -> Result<(), String> {
    let was = Flac::parse(before).map_err(|e| format!("the original does not read: {e}"))?;
    let now = Flac::parse(after).map_err(|e| format!("the written copy does not read: {e}"))?;

    // The audio, and what describes it.
    if before[was.audio_range()] != after[now.audio_range()] {
        return Err("the audio changed".into());
    }
    if was.streaminfo() != now.streaminfo() {
        return Err("STREAMINFO changed (the audio's MD5 is in it)".into());
    }
    if was.prefix != now.prefix || was.rest != now.rest {
        return Err("the bytes around the metadata changed".into());
    }
    let others = |f: &Flac| -> Vec<flac::Block> {
        f.blocks
            .iter()
            .filter(|b| ![flac::VORBIS_COMMENT, flac::PICTURE, flac::PADDING].contains(&b.kind))
            .cloned()
            .collect()
    };
    if others(&was) != others(&now) {
        return Err("a metadata block that was not edited changed".into());
    }
    if let (Some(a), Some(b)) = (was.comments(), now.comments())
        && a.vendor != b.vendor
    {
        return Err("the vendor string changed".into());
    }

    // What was asked, as both readers read it.
    let hymie = vergence_hymie::tags(after);
    for c in changes.iter().filter(|c| c.op == Op::SetField) {
        let field = c.field.ok_or("a field change without its field")?;
        let asked = c.to.as_deref().filter(|v| !v.trim().is_empty());
        let got = now.get(field);
        let same = if field == LYRICS {
            got.as_deref().map(fields::tidy_lyrics) == asked.map(fields::tidy_lyrics)
        } else if field == TRACK || field == DISC {
            pair(got.as_deref()) == pair(asked)
        } else {
            got.as_deref() == asked
        };
        if !same {
            return Err(format!(
                "{} reads back as \"{}\", not \"{}\"",
                field.name,
                got.unwrap_or_default(),
                asked.unwrap_or_default()
            ));
        }
        // Hymie keeps the first value of each key, trimmed, upper-case keys.
        let key = if field == TRACK || field == DISC { field.flac } else { c.key.as_str() };
        let theirs = hymie.values.get(&key.to_ascii_uppercase()).map(|v| v.trim().to_string());
        let ours = now.find(key).map(|v| v.trim().to_string());
        if theirs.filter(|v| !v.is_empty()) != ours.filter(|v| !v.is_empty()) {
            return Err(format!("{} reads back differently in Hymie", field.name));
        }
    }
    for c in changes.iter().filter(|c| c.op == Op::RemoveFrame) {
        let value = c.from.as_deref().unwrap_or("");
        if now.raw().iter().any(|(k, v)| k.eq_ignore_ascii_case(&c.key) && v == value) {
            return Err(format!("{} is still there", c.key));
        }
    }

    // Every entry not touched as it was: the same lines, as many of each.
    let touched: HashSet<String> = changes.iter().flat_map(touched).collect();
    // RemoveFrame takes a line and every equal duplicate of it: those go from both sides.
    let gone: Vec<(String, String)> = changes
        .iter()
        .filter(|c| c.op == Op::RemoveFrame)
        .map(|c| (c.key.to_ascii_uppercase(), c.from.clone().unwrap_or_default()))
        .collect();
    let mut was_lines: Vec<(String, String)> = was.raw().into_iter().filter(|(k, _)| !touched.contains(k)).collect();
    let mut now_lines: Vec<(String, String)> = now.raw().into_iter().filter(|(k, _)| !touched.contains(k)).collect();
    was_lines.retain(|l| !gone.contains(l));
    now_lines.retain(|l| !gone.contains(l));
    was_lines.sort();
    now_lines.sort();
    if was_lines != now_lines {
        let lost = was_lines.iter().find(|l| !now_lines.contains(l));
        let gained = now_lines.iter().find(|l| !was_lines.contains(l));
        return Err(match (lost, gained) {
            (Some((k, v)), _) => format!("another entry changed: {k}={v}"),
            (None, Some((k, v))) => format!("an entry appeared: {k}={v}"),
            _ => "an entry was repeated or lost".into(),
        });
    }

    // The pictures.
    let (pics_was, pics_now) = (was.pictures(), now.pictures());
    if let Some(embed) = changes.iter().find(|c| c.op == Op::EmbedFront) {
        let image = embed.data.as_deref().unwrap_or_default();
        let front = flac::cover_index(&pics_now);
        if front.is_none_or(|i| pics_now[i].data != image) {
            return Err("the new front cover did not go in".into());
        }
        let old_front = flac::cover_index(&pics_was);
        let mut kept_was: Vec<Vec<u8>> =
            pics_was.iter().enumerate().filter(|(i, _)| Some(*i) != old_front).map(|(_, p)| p.data.clone()).collect();
        let mut kept_now: Vec<Vec<u8>> =
            pics_now.iter().enumerate().filter(|(i, _)| Some(*i) != front).map(|(_, p)| p.data.clone()).collect();
        kept_was.sort();
        kept_now.sort();
        if kept_was != kept_now {
            return Err("another embedded picture changed".into());
        }
    } else if pics_was != pics_now {
        return Err("the embedded pictures changed".into());
    }
    Ok(())
}

/// "6/9" and "6", "9" compared as their parts, blanks as none.
fn pair(v: Option<&str>) -> (Option<String>, Option<String>) {
    fields::split_pair(v)
}

/// Keys a change may alter besides its own: a pair's total, lyrics' old key.
fn touched(c: &Change) -> Vec<String> {
    let mut keys = vec![c.key.to_ascii_uppercase()];
    if c.op != Op::SetField {
        // A removed line is accounted for by itself, not by its whole key.
        keys.clear();
    }
    match c.field {
        Some(f) if f == TRACK => keys.extend(["TRACKNUMBER", "TRACKTOTAL", "TOTALTRACKS"].map(String::from)),
        Some(f) if f == DISC => keys.extend(["DISCNUMBER", "DISCTOTAL", "TOTALDISCS"].map(String::from)),
        Some(f) if f == LYRICS => keys.extend(["LYRICS", "UNSYNCEDLYRICS"].map(String::from)),
        _ => {}
    }
    keys
}
