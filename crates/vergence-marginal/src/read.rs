//! What one music file holds, read from its tag area alone: the Avalonia
//! Marginal's TrackReader. A library of hundreds of albums is read to judge
//! it (album.rs), and reading whole files for that would read the audio of
//! every one; here only the tags are read: a FLAC file's metadata blocks, an
//! MP3's ID3v2 tag, an M4A's movie box, and each file's last bytes (where
//! ID3v1 and APE leftovers sit).
//!
//! The tag bytes go through the same parsers the writer uses (flac, id3,
//! mp4), so what the window shows is what a write would start from: the
//! Fields view and the Raw view can never disagree about a file (spec §2,
//! rule 8). A file those parsers refuse (an ID3v2.2 tag, an unsynchronised
//! one) is still shown, from Hymie's reading of its tag, and marked read
//! only with the reason.
//!
//! Like every module but write and library, this touches no file: the bytes
//! come through a [`Source`].

use std::collections::HashMap;

use crate::fields::{self, Field};
use crate::format::Format;
use crate::{flac, id3, mp4};

/// Where a file's bytes come from: a file on disk (library.rs) or bytes in
/// memory (tests).
pub trait Source {
    fn size(&self) -> u64;
    /// `len` bytes from `at`; fewer only at the end.
    fn read_at(&mut self, at: u64, len: usize) -> Result<Vec<u8>, String>;
}

impl Source for &[u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&mut self, at: u64, len: usize) -> Result<Vec<u8>, String> {
        let from = (at as usize).min(self.len());
        Ok(self[from..(from + len).min(self.len())].to_vec())
    }
}

/// More tag than any real file keeps (art included): a file claiming more
/// is refused rather than read into memory.
const TAG_MAX: u64 = 64 << 20;

/// One frame or comment as stored, under the key the format gives it.
/// `junk` marks what a clean-up would offer to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raw {
    pub key: String,
    pub value: String,
    pub junk: bool,
}

/// A picture inside a file, measured, not decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Embedded {
    /// "front", "back", "other" or "picture".
    pub kind: &'static str,
    pub size: Option<(u32, u32)>,
    pub mime: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lyrics {
    #[default]
    None,
    Plain,
    Synced,
}

/// What one file holds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Track {
    pub format: Option<Format>,
    /// "Vorbis", "v2.4", "MP4", with " + v1", " + APE" for leftovers.
    pub tags: String,
    pub has_id3v1: bool,
    pub has_ape: bool,
    pub raw: Vec<Raw>,
    pub pictures: Vec<Embedded>,
    pub lyrics: Lyrics,
    values: HashMap<&'static str, String>,
    /// Why Write cannot change this file, though it was read.
    pub read_only: Option<String>,
}

impl Track {
    /// A field's value as stored, or None: the Avalonia Marginal's Get.
    pub fn get(&self, field: Field) -> Option<&str> {
        self.values.get(field.name).map(String::as_str)
    }

    /// A field set by hand, for tests elsewhere in the crate.
    #[cfg(test)]
    pub(crate) fn set_for_test(&mut self, field: Field, value: &str) {
        self.values.insert(field.name, value.into());
    }

    /// The file's cover: the picture typed front if it reads as an image,
    /// else the first that does (AlbumWall's rule: many files type their
    /// only cover "other").
    pub fn cover(&self) -> Option<&Embedded> {
        let measured = || self.pictures.iter().filter(|p| p.size.is_some());
        measured().find(|p| p.kind == "front").or_else(|| measured().next())
    }
}

/// Reads the tags of a file of the given format.
pub fn read(format: Format, src: &mut dyn Source) -> Result<Track, String> {
    let size = src.size();
    let tail_len = size.min(160) as usize;
    let tail = src.read_at(size - tail_len as u64, tail_len)?;
    let has_id3v1 = tail.len() >= 128 && &tail[tail.len() - 128..tail.len() - 125] == b"TAG";
    let ape_end = tail.len() - if has_id3v1 { 128 } else { 0 };
    let has_ape = ape_end >= 32 && &tail[ape_end - 32..ape_end - 24] == b"APETAGEX";

    let mut t = Track { format: Some(format), has_id3v1, has_ape, ..Track::default() };
    let raw: Vec<(String, String)>;
    let pictures: Vec<flac::Picture>;
    match format {
        Format::Flac => {
            let f = flac::Flac::parse(&flac_head(src, size)?)?;
            raw = f.raw();
            pictures = f.pictures();
            t.tags = if f.prefix.is_empty() { "Vorbis".into() } else { "Vorbis + ID3v2".into() };
            fill(&mut t, |field| f.get(field));
        }
        Format::Mp3 => {
            let head = mp3_head(src, size)?;
            match id3::Mp3::parse(&head) {
                Ok(m) => {
                    raw = m.raw();
                    pictures = m.pictures();
                    t.tags = if m.tag.is_some() { format!("v2.{}", m.version()) } else { String::new() };
                    fill(&mut t, |field| m.get(field));
                }
                Err(why) => {
                    // Shown from Hymie's reading, never written.
                    let tags = vergence_hymie::tags(&head);
                    let mut values: Vec<_> = tags.values.into_iter().collect();
                    values.sort();
                    raw = values;
                    pictures = Vec::new();
                    t.tags = head.get(3).map_or(String::new(), |v| format!("v2.{v}"));
                    t.read_only = Some(why);
                    let found = raw.clone();
                    fill(&mut t, |field| {
                        found.iter().find(|(k, _)| k.eq_ignore_ascii_case(field.id3v2)).map(|(_, v)| v.clone())
                    });
                }
            }
        }
        Format::M4a => {
            let m = mp4::M4a::parse(&m4a_head(src, size)?)?;
            raw = m.raw();
            pictures = m.pictures();
            t.tags = "MP4".into();
            fill(&mut t, |field| m.get(field));
        }
    }
    for (extra, on) in [("v1", has_id3v1), ("APE", has_ape)] {
        if on {
            t.tags = if t.tags.is_empty() { extra.into() } else { format!("{} + {extra}", t.tags) };
        }
    }
    t.lyrics = lyrics_kind(t.get(fields::LYRICS));
    t.raw = raw
        .into_iter()
        .map(|(key, value)| {
            let junk = is_junk(&key, &value);
            Raw { key, value, junk }
        })
        .collect();
    t.pictures = pictures
        .iter()
        .map(|p| Embedded {
            kind: kind_name(if format == Format::M4a && p.kind == 0 { flac::FRONT } else { p.kind }),
            size: crate::change::image_size(&flac::repair(&p.data)).map(|(w, h, _)| (w, h)),
            mime: p.mime.clone(),
            bytes: p.data.len(),
        })
        .collect();
    Ok(t)
}

/// The front cover's bytes inside a file (its first picture when none is
/// marked front), from the tag area alone: for the art picker to offer what
/// the files already hold. Not decoded here.
pub fn front_cover(format: Format, src: &mut dyn Source) -> Result<Option<Vec<u8>>, String> {
    let size = src.size();
    let pictures = match format {
        Format::Flac => flac::Flac::parse(&flac_head(src, size)?)?.pictures(),
        Format::Mp3 => id3::Mp3::parse(&mp3_head(src, size)?)?.pictures(),
        Format::M4a => mp4::M4a::parse(&m4a_head(src, size)?)?.pictures(),
    };
    let front = |p: &&flac::Picture| p.kind == flac::FRONT || (format == Format::M4a && p.kind == 0);
    Ok(pictures.iter().find(front).or(pictures.first()).map(|p| flac::repair(&p.data).into_owned()))
}

fn fill(t: &mut Track, get: impl Fn(Field) -> Option<String>) {
    for f in fields::ALL {
        if let Some(v) = get(f).filter(|v| !v.trim().is_empty()) {
            t.values.insert(f.name, v);
        }
    }
}

/// A FLAC file's bytes through its metadata, then its last bytes standing
/// for the audio: what Flac::parse needs to read the blocks.
fn flac_head(src: &mut dyn Source, size: u64) -> Result<Vec<u8>, String> {
    let first = src.read_at(0, 10)?;
    let mut at = flac::id3v2_size(&first) as u64 + 4;
    if at > TAG_MAX {
        return Err("its tags are larger than any real file's".into());
    }
    loop {
        let h = src.read_at(at, 4)?;
        if h.len() < 4 {
            return Err("its metadata ends early".into());
        }
        at += 4 + ((h[1] as u64) << 16 | (h[2] as u64) << 8 | h[3] as u64);
        if at > TAG_MAX {
            return Err("its tags are larger than any real file's".into());
        }
        if h[0] & 0x80 != 0 || at >= size {
            break;
        }
    }
    let mut head = src.read_at(0, at as usize)?;
    // The audio itself is not read: its last bytes stand for it (with any
    // ID3v1 tag, plus one byte, so a short file still has "audio").
    let rest = size.saturating_sub(at).min(129) as usize;
    head.extend(src.read_at(size - rest as u64, rest)?);
    Ok(head)
}

/// An MP3's ID3v2 tag and the start of its audio.
fn mp3_head(src: &mut dyn Source, size: u64) -> Result<Vec<u8>, String> {
    let first = src.read_at(0, 10)?;
    let tag = flac::id3v2_size(&first) as u64;
    if tag > TAG_MAX {
        return Err("its tags are larger than any real file's".into());
    }
    src.read_at(0, (tag + 4096).min(size) as usize)
}

/// An M4A's top-level boxes as headers, its movie box whole, and an
/// eight-byte stand-in for the audio: what M4a::parse needs to read the tags.
fn m4a_head(src: &mut dyn Source, size: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut at = 0u64;
    let mut moov = false;
    while at + 8 <= size {
        let h = src.read_at(at, 16)?;
        let small = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        let kind: [u8; 4] = h[4..8].try_into().unwrap();
        let len = match small {
            0 => size - at,
            1 if h.len() == 16 => u64::from_be_bytes(h[8..16].try_into().unwrap()),
            1 => return Err("a box's size runs past the end".into()),
            n => n,
        };
        if len < 8 || at + len > size {
            return Err("a box runs past the end".into());
        }
        match &kind {
            b"ftyp" | b"moov" | b"moof" => {
                if len > TAG_MAX {
                    return Err("its tags are larger than any real file's".into());
                }
                moov |= &kind == b"moov";
                let mut b = src.read_at(at, len as usize)?;
                if small == 0 {
                    // "To the end" said as a size, for the copy.
                    b[..4].copy_from_slice(&(len as u32).to_be_bytes());
                }
                out.extend(b);
            }
            b"mdat" => {
                out.extend(16u32.to_be_bytes());
                out.extend(b"mdat");
                out.extend([0u8; 8]);
            }
            _ => {}
        }
        at += len;
    }
    if !moov {
        return Err("it has no movie box (moov)".into());
    }
    Ok(out)
}

fn kind_name(kind: u32) -> &'static str {
    match kind {
        3 => "front",
        4 => "back",
        0 => "other",
        _ => "picture",
    }
}

/// Store and player leftovers: not music metadata, what "Clean junk tags"
/// offers to remove. Kept short and certain; anything unknown stays. NOT
/// iTunSMPB (gapless data: removing it put gaps into gapless albums) nor
/// iTunNORM (Sound Check), both junk in the Avalonia Marginal's 0.1.0.
pub fn is_junk(key: &str, value: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.starts_with("priv") || k.contains("amazon") || (k.starts_with("comm") && value.contains("Amazon.com"))
}

/// MP4 atoms holding the buyer's identity in an iTunes Store purchase:
/// apID (the Apple ID's address) and ownr (the account's name).
pub fn is_purchase_info(key: &str) -> bool {
    key == "apID" || key == "ownr"
}

/// None, words only, or synced: synced when any line starts with a time
/// ("[01:23.45]"), as Spindle's Lrc.KindOf. Line by line, no pattern
/// engine: a 600 KB tag must not take seconds.
pub fn lyrics_kind(text: Option<&str>) -> Lyrics {
    let Some(text) = text.filter(|t| !t.trim().is_empty()) else { return Lyrics::None };
    if text.lines().any(timed) { Lyrics::Synced } else { Lyrics::Plain }
}

/// `[m:ss]`, `[mmm:ss.x]` or `[m:ss:xxx]` after spaces or tabs.
fn timed(line: &str) -> bool {
    let b = line.trim_start_matches([' ', '\t']).as_bytes();
    let Some(rest) = b.strip_prefix(b"[") else { return false };
    let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
    let m = digits(rest);
    if !(1..=3).contains(&m) || rest.get(m) != Some(&b':') {
        return false;
    }
    let rest = &rest[m + 1..];
    if digits(rest) < 2 || rest.get(2).is_some_and(u8::is_ascii_digit) {
        return false;
    }
    let rest = &rest[2..];
    match rest.first() {
        Some(b']') => true,
        Some(b'.' | b':') => {
            let f = digits(&rest[1..]);
            (1..=3).contains(&f) && rest.get(1 + f) == Some(&b']')
        }
        _ => false,
    }
}

/// For the format tests: reading the tag area alone gives what parsing the
/// whole file gives, every field and every raw line.
#[cfg(test)]
pub(crate) fn agrees_with_whole(format: Format, data: &[u8]) -> Track {
    let t = read(format, &mut &data[..]).unwrap();
    for f in fields::ALL {
        let whole = crate::format::get(format, data, f).unwrap().filter(|v| !v.trim().is_empty());
        assert_eq!(t.get(f), whole.as_deref(), "{}", f.name);
    }
    let whole_raw: Vec<(String, String)> = match format {
        Format::Flac => flac::Flac::parse(data).unwrap().raw(),
        Format::Mp3 => id3::Mp3::parse(data).unwrap().raw(),
        Format::M4a => mp4::M4a::parse(data).unwrap().raw(),
    };
    let raw: Vec<(String, String)> = t.raw.iter().map(|r| (r.key.clone(), r.value.clone())).collect();
    assert_eq!(raw, whole_raw);
    assert_eq!(t.pictures.len(), crate::format::pictures(format, data).unwrap().len());
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_mark_synced_lyrics() {
        assert_eq!(lyrics_kind(None), Lyrics::None);
        assert_eq!(lyrics_kind(Some("  ")), Lyrics::None);
        assert_eq!(lyrics_kind(Some("words\nmore")), Lyrics::Plain);
        assert_eq!(lyrics_kind(Some("[ar:Someone]\n[00:12.34]words")), Lyrics::Synced);
        assert_eq!(lyrics_kind(Some(" \t[1:02]x")), Lyrics::Synced);
        assert_eq!(lyrics_kind(Some("[100:02:123]x")), Lyrics::Synced);
        assert_eq!(lyrics_kind(Some("[1000:02]x")), Lyrics::Plain);
        assert_eq!(lyrics_kind(Some("[1:2]x")), Lyrics::Plain);
        assert_eq!(lyrics_kind(Some("[1:023]x")), Lyrics::Plain);
        assert_eq!(lyrics_kind(Some("[1:02.1234]x")), Lyrics::Plain);
    }

    #[test]
    fn junk_is_short_and_certain() {
        assert!(is_junk("PRIV", "AmazonID (4 bytes)"));
        assert!(is_junk("TXXX:Amazon Customer Id", "x"));
        assert!(is_junk("COMM", "Amazon.com Song ID: 1"));
        assert!(!is_junk("----:com.apple.iTunes:iTunSMPB", "x"));
        assert!(!is_junk("----:com.apple.iTunes:iTunNORM", "x"));
        assert!(!is_junk("COMM", "a note"));
        assert!(is_purchase_info("apID") && !is_purchase_info("aART"));
    }
}
