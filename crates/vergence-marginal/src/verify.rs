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
use crate::format::Format;
use crate::id3::{self, Mp3};
use crate::mp4::{self, M4a};

/// `Ok` when `after` holds exactly what `changes` asked of `before`, and
/// nothing else is different; otherwise what is wrong, in words.
pub fn verify(before: &[u8], after: &[u8], changes: &[Change]) -> Result<(), String> {
    match changes.first().and_then(|c| Format::of(&c.path)).unwrap_or(Format::Flac) {
        Format::Flac => verify_flac(before, after, changes),
        Format::Mp3 => verify_mp3(before, after, changes),
        Format::M4a => verify_m4a(before, after, changes),
    }
}

fn verify_flac(before: &[u8], after: &[u8], changes: &[Change]) -> Result<(), String> {
    let was = Flac::parse(before).map_err(|e| format!("the original does not read: {e}"))?;
    let now = Flac::parse(after).map_err(|e| format!("the written copy does not read: {e}"))?;

    // The audio, and what describes it.
    if before[was.audio_range()] != after[now.audio_range()] {
        return Err("the audio changed".into());
    }
    if was.streaminfo() != now.streaminfo() {
        return Err("STREAMINFO changed (the audio's MD5 is in it)".into());
    }
    let gone: Vec<&str> = changes.iter().filter(|c| c.op == Op::RemoveTag).map(|c| c.key.as_str()).collect();
    if was.prefix != now.prefix || id3::without_tags(&was.rest, was.audio_len, &gone) != now.rest {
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

/// The same checks for an MP3: everything after the tag the same bytes, the
/// tag's version and flags as they were, every frame not touched the same
/// bytes, each field reading back as asked (here and in Hymie).
fn verify_mp3(before: &[u8], after: &[u8], changes: &[Change]) -> Result<(), String> {
    let was = Mp3::parse(before).map_err(|e| format!("the original does not read: {e}"))?;
    let now = Mp3::parse(after).map_err(|e| format!("the written copy does not read: {e}"))?;
    if before[was.audio_range()] != after[now.audio_range()] {
        return Err("the audio changed".into());
    }
    // The bytes after the audio: as they were, but for leftover tags asked away.
    let gone: Vec<&str> = changes.iter().filter(|c| c.op == Op::RemoveTag).map(|c| c.key.as_str()).collect();
    if id3::without_tags(&was.rest, was.audio.end, &gone) != now.rest {
        return Err("the bytes after the tag changed (an ID3v1 or APE tag)".into());
    }
    if let (Some(a), Some(b)) = (&was.tag, &now.tag)
        && (a.version, a.revision, a.flags) != (b.version, b.revision, b.flags)
    {
        return Err("the tag's version or flags changed".into());
    }

    let hymie = vergence_hymie::tags(after);
    for c in changes.iter().filter(|c| c.op == Op::SetField) {
        let field = c.field.ok_or("a field change without its field")?;
        let asked = c.to.as_deref().filter(|v| !v.trim().is_empty());
        let got = now.get(field);
        let same = if field == LYRICS {
            got.as_deref().map(fields::tidy_lyrics) == asked.map(fields::tidy_lyrics)
        } else if field == TRACK || field == DISC {
            id3::same_pair(got.as_deref(), asked)
        } else if now.version() == 3 && (field == fields::DATE || field == fields::ORIGINAL_DATE) {
            // 2.3 keeps a date's year and day only: what it can hold must be what was asked.
            match (got.as_deref(), asked) {
                (Some(g), Some(a)) => a.starts_with(&g[..g.len().min(4)]) && (g.len() == 4 || g == a),
                (g, a) => g == a,
            }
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
        if let Some(theirs) = id3::hymie_value(&hymie, field) {
            let theirs = theirs.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            let ours = id3::first_value(&now, field).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            if theirs != ours {
                return Err(format!("{} reads back differently in Hymie", field.name));
            }
        }
    }
    for c in changes.iter().filter(|c| c.op == Op::RemoveFrame) {
        let gone_before = was.raw().iter().filter(|(k, v)| k == &c.key && Some(v) == c.from.as_ref()).count();
        let gone_after = now.raw().iter().filter(|(k, v)| k == &c.key && Some(v) == c.from.as_ref()).count();
        if gone_before > 0 && gone_after + 1 != gone_before {
            return Err(format!("{} was not removed", c.key));
        }
    }

    // Every frame not touched: the same bytes, as many of each.
    let touched: HashSet<String> = changes.iter().flat_map(id3::touched).map(|k| k.to_ascii_uppercase()).collect();
    let untouched = |m: &Mp3| -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<(String, Vec<u8>)> = m
            .frames()
            .iter()
            .filter(|f| !touched.contains(&id3::key_of(f).to_ascii_uppercase()))
            .filter(|f| !touched.contains(&String::from_utf8_lossy(&f.id).into_owned()))
            .map(|f| {
                let mut bytes = f.flags.to_be_bytes().to_vec();
                bytes.extend_from_slice(&f.data);
                (id3::key_of(f), bytes)
            })
            .collect();
        v.sort();
        v
    };
    let mut was_frames = untouched(&was);
    for c in changes.iter().filter(|c| c.op == Op::RemoveFrame) {
        // The one frame removed: the first the Raw view showed so.
        let from = c.from.clone().unwrap_or_default();
        if let Some(f) = was.frames().iter().find(|f| {
            let (k, v) = id3::raw(f);
            k.eq_ignore_ascii_case(&c.key) && v == from
        }) {
            let mut bytes = f.flags.to_be_bytes().to_vec();
            bytes.extend_from_slice(&f.data);
            if let Some(i) = was_frames.iter().position(|(_, b)| *b == bytes) {
                was_frames.remove(i);
            }
        }
    }
    let now_frames = untouched(&now);
    if was_frames != now_frames {
        let lost = was_frames.iter().find(|l| !now_frames.contains(l)).map(|(k, _)| k.clone());
        let gained = now_frames.iter().find(|l| !was_frames.contains(l)).map(|(k, _)| k.clone());
        return Err(match (lost, gained) {
            (Some(k), _) => format!("another frame changed: {k}"),
            (None, Some(k)) => format!("a frame appeared: {k}"),
            _ => "a frame was repeated or lost".into(),
        });
    }

    let (pics_was, pics_now) = (was.pictures(), now.pictures());
    if let Some(embed) = changes.iter().find(|c| c.op == Op::EmbedFront) {
        let image = embed.data.as_deref().unwrap_or_default();
        let front = flac::cover_index(&pics_now);
        if front.is_none_or(|i| pics_now[i].data != image || pics_now[i].kind != flac::FRONT) {
            return Err("the new front cover did not go in".into());
        }
        let old_front = flac::cover_index(&pics_was);
        let others = |pics: &[flac::Picture], skip: Option<usize>| {
            let mut v: Vec<Vec<u8>> =
                pics.iter().enumerate().filter(|(i, _)| Some(*i) != skip).map(|(_, p)| p.data.clone()).collect();
            v.sort();
            v
        };
        if others(&pics_was, old_front) != others(&pics_now, front) {
            return Err("another embedded picture changed".into());
        }
    } else if pics_was != pics_now {
        return Err("the embedded pictures changed".into());
    }
    Ok(())
}

/// The same checks for an M4A: the audio the same bytes, every chunk offset
/// moved by exactly as much as the audio moved, every box but the tags the
/// same bytes, every item not touched the same bytes, each field reading
/// back as asked (here and in Hymie).
fn verify_m4a(before: &[u8], after: &[u8], changes: &[Change]) -> Result<(), String> {
    let was = M4a::parse(before).map_err(|e| format!("the original does not read: {e}"))?;
    let now = M4a::parse(after).map_err(|e| format!("the written copy does not read: {e}"))?;
    if before[was.audio_range()] != after[now.audio_range()] {
        return Err("the audio changed".into());
    }
    // Every top-level box but moov, and the free space after it, as it was.
    let others = |m: &M4a| -> Vec<Vec<u8>> {
        m.top
            .iter()
            .enumerate()
            .filter(|(_, b)| b.start != m.moov.start)
            .filter(|(i, b)| {
                let after_moov = *i > 0 && m.top[i - 1].start == m.moov.start;
                !(after_moov && matches!(&b.kind, b"free" | b"skip"))
            })
            .map(|(_, b)| {
                // mdat by its header and audio, checked above: here by its type only.
                if &b.kind == b"mdat" { b"mdat".to_vec() } else { m.data[b.start..b.end].to_vec() }
            })
            .collect()
    };
    if others(&was) != others(&now) {
        return Err("a box outside the movie changed".into());
    }
    if mp4::skeleton(&was.data, was.moov)? != mp4::skeleton(&now.data, now.moov)? {
        return Err("a box in the movie that holds no tags changed".into());
    }
    let moved = now.mdat.body as i64 - was.mdat.body as i64;
    let (a, b) = (mp4::offsets(&was.data, was.moov)?, mp4::offsets(&now.data, now.moov)?);
    let moov_first = was.moov.start < was.mdat.start;
    let expect: Vec<u64> = a.iter().map(|&o| if moov_first { (o as i64 + moved) as u64 } else { o }).collect();
    if a.len() != b.len() || b != expect {
        return Err("the chunk offsets do not follow the audio".into());
    }
    if was.udta.is_some() && mp4::udta_rest(&was)? != mp4::udta_rest(&now)? {
        return Err("a box beside the tags changed".into());
    }

    let hymie = vergence_hymie::tags(after);
    for c in changes.iter().filter(|c| c.op == Op::SetField) {
        let field = c.field.ok_or("a field change without its field")?;
        let asked = c.to.as_deref().filter(|v| !v.trim().is_empty());
        let got = now.get(field);
        let same = if field == LYRICS {
            got.as_deref().map(fields::tidy_lyrics) == asked.map(fields::tidy_lyrics)
        } else if field == TRACK || field == DISC {
            id3::same_pair(got.as_deref(), asked)
        } else if field == fields::COMPILATION {
            got.as_deref().map(|g| g == "1") == asked.map(|a| a.trim() == "1")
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
        if let Some(theirs) = mp4::hymie_value(&hymie, field) {
            let theirs = theirs.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            let ours = got.map(|v| v.trim().to_string());
            let agree = if field == TRACK || field == DISC {
                id3::same_pair(theirs.as_deref(), ours.as_deref())
            } else {
                // Hymie keeps the first value; ours joins several with "; ".
                match (&theirs, &ours) {
                    (Some(t), Some(o)) => o == t || o.starts_with(&format!("{t}; ")),
                    (t, o) => t == o,
                }
            };
            if !agree {
                return Err(format!("{} reads back differently in Hymie", field.name));
            }
        }
    }
    for c in changes.iter().filter(|c| c.op == Op::RemoveFrame) {
        if now.find(&c.key).is_some() {
            return Err(format!("{} is still there", c.key));
        }
    }
    let touched: HashSet<String> = changes.iter().flat_map(mp4::touched).map(|k| k.to_lowercase()).collect();
    let untouched = |m: &M4a| -> Result<Vec<Vec<u8>>, String> {
        let mut v: Vec<Vec<u8>> = m
            .items()?
            .into_iter()
            .filter(|i| !touched.contains(&mp4::key_of(i).to_lowercase()))
            .map(|i| i.bytes)
            .collect();
        v.sort();
        Ok(v)
    };
    if untouched(&was)? != untouched(&now)? {
        return Err("another tag item changed".into());
    }
    let (pics_was, pics_now) = (was.pictures(), now.pictures());
    if let Some(embed) = changes.iter().find(|c| c.op == Op::EmbedFront) {
        let image = embed.data.as_deref().unwrap_or_default();
        if pics_now.first().is_none_or(|p| p.data != image) {
            return Err("the new front cover did not go in".into());
        }
        let old_front = flac::cover_index(&pics_was);
        let mut kept_was: Vec<_> =
            pics_was.iter().enumerate().filter(|(i, _)| Some(*i) != old_front).map(|(_, p)| p.data.clone()).collect();
        let mut kept_now: Vec<_> = pics_now.iter().skip(1).map(|p| p.data.clone()).collect();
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
