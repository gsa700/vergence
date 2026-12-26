//! An MP3's ID3v2 tag, parsed so it can be put back together exactly, and
//! edited as the Avalonia Marginal's TagWriter edits it (by way of TagLib#).
//!
//! Every frame is kept as its bytes, flags and all; an edit replaces whole
//! frames, in the place of the ones they replace, and leaves the rest as
//! they were. Everything after the tag (the audio, an ID3v1 or APE tag at
//! the end) is copied as it was.
//!
//! Versions 2.3 and 2.4 are written, each kept as it is (spec §4); a new tag
//! is 2.4. Refused, since they cannot be put back exactly or edited safely:
//! version 2.2, a tag unsynchronised as a whole, an extended header (its CRC
//! would no longer hold), a footer, and a second tag after the first. They
//! are still read by Hymie for everything else.

use std::ops::Range;

use crate::Field;
use crate::change::{Change, Op};
use crate::fields::{self, DATE, LYRICS, ORIGINAL_DATE};
use crate::flac;

/// Why a file is refused.
pub type Error = String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// The tag's version (3 or 4): its flags and sizes are read by it.
    pub version: u8,
    pub id: [u8; 4],
    pub flags: u16,
    /// The frame's body as stored (after its 10-byte header).
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// 3 or 4.
    pub version: u8,
    pub revision: u8,
    pub flags: u8,
    pub frames: Vec<Frame>,
    /// What follows the frames inside the tag, kept as it was (zeros, or
    /// junk some tagger left).
    pub padding: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mp3 {
    pub tag: Option<Tag>,
    /// Everything after the tag: the audio, then any ID3v1 or APE tag.
    pub rest: Vec<u8>,
    /// The audio within `rest`.
    pub audio: Range<usize>,
}

/// Padding given to a new tag, and to one that has to grow: room for the
/// next few edits without moving the audio again.
const NEW_PADDING: usize = 1024;
/// A tag's size is 28 bits.
const TAG_MAX: usize = (1 << 28) - 1;

fn syncsafe(b: &[u8]) -> Option<usize> {
    if b.iter().any(|x| x & 0x80 != 0) {
        return None;
    }
    Some((b[0] as usize) << 21 | (b[1] as usize) << 14 | (b[2] as usize) << 7 | b[3] as usize)
}

fn to_syncsafe(n: usize) -> [u8; 4] {
    [(n >> 21 & 0x7F) as u8, (n >> 14 & 0x7F) as u8, (n >> 7 & 0x7F) as u8, (n & 0x7F) as u8]
}

impl Mp3 {
    pub fn parse(data: &[u8]) -> Result<Mp3, Error> {
        let (tag, size) = if data.starts_with(b"ID3") {
            let h = data.get(..10).ok_or("its ID3v2 tag ends early")?;
            let (version, revision, flags) = (h[3], h[4], h[5]);
            if version == 2 {
                return Err("its tag is ID3v2.2, which Marginal reads but does not write".into());
            }
            if version != 3 && version != 4 {
                return Err(format!("its tag is ID3v2.{version}, which is not known"));
            }
            if flags & 0x80 != 0 {
                return Err("its whole tag is unsynchronised, which Marginal does not write".into());
            }
            if flags & 0x40 != 0 {
                return Err("its tag has an extended header, which Marginal does not write".into());
            }
            if flags & 0x10 != 0 {
                return Err("its tag has a footer, which Marginal does not write".into());
            }
            let size = syncsafe(&h[6..10]).ok_or("its tag's size is damaged")?;
            let body = data.get(10..10 + size).ok_or("its tag runs past the end")?;
            let (frames, padding) = frames(body, version)?;
            (Some(Tag { version, revision, flags, frames, padding }), 10 + size)
        } else {
            (None, 0)
        };
        let rest = data[size..].to_vec();
        if rest.starts_with(b"ID3") {
            return Err("it has a second ID3v2 tag after the first".into());
        }
        let audio = audio_in(&rest);
        if audio.is_empty() {
            return Err("it has no audio".into());
        }
        Ok(Mp3 { tag, rest, audio })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        if let Some(t) = &self.tag {
            let mut body = Vec::new();
            for f in &t.frames {
                body.extend_from_slice(&f.id);
                let n = f.data.len();
                if t.version == 4 {
                    if n > TAG_MAX {
                        return Err("a frame is too large for ID3v2".into());
                    }
                    body.extend_from_slice(&to_syncsafe(n));
                } else {
                    body.extend_from_slice(&(n as u32).to_be_bytes());
                }
                body.extend_from_slice(&f.flags.to_be_bytes());
                body.extend_from_slice(&f.data);
            }
            body.extend_from_slice(&t.padding);
            if body.len() > TAG_MAX {
                return Err("the tag would be too large for ID3v2".into());
            }
            out.extend_from_slice(b"ID3");
            out.extend_from_slice(&[t.version, t.revision, t.flags]);
            out.extend_from_slice(&to_syncsafe(body.len()));
            out.extend_from_slice(&body);
        }
        out.extend_from_slice(&self.rest);
        Ok(out)
    }

    pub fn tag_len(&self) -> usize {
        self.tag
            .as_ref()
            .map_or(0, |t| 10 + t.frames.iter().map(|f| 10 + f.data.len()).sum::<usize>() + t.padding.len())
    }

    /// Where the audio is in the file's bytes.
    pub fn audio_range(&self) -> Range<usize> {
        let at = self.tag_len();
        at + self.audio.start..at + self.audio.end
    }

    pub fn version(&self) -> u8 {
        self.tag.as_ref().map_or(4, |t| t.version)
    }

    pub fn frames(&self) -> &[Frame] {
        self.tag.as_ref().map_or(&[], |t| &t.frames)
    }

    pub fn has_id3v1(&self) -> bool {
        self.rest.len() >= 128 && &self.rest[self.rest.len() - 128..self.rest.len() - 125] == b"TAG"
    }

    /// Every frame as the Raw view shows it: the Avalonia Marginal's Id3Raw.
    pub fn raw(&self) -> Vec<(String, String)> {
        self.frames().iter().map(raw_line).collect()
    }

    /// The first value under `key` (any case): "TPE2", "TXXX:BARCODE".
    pub fn find(&self, key: &str) -> Option<String> {
        self.raw().into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }

    /// A field's value as stored (the Avalonia Marginal's Get for ID3v2):
    /// the 2.4 key, else the 2.3 one; a 2.3 date as its year and TDAT's day.
    pub fn get(&self, field: Field) -> Option<String> {
        let mut value = self.find(field.id3v2);
        if value.is_none()
            && let Some(old) = field.id3v23
        {
            value = self.find(old);
            if field == DATE
                && let (Some(year), Some(ddmm)) = (&value, self.find("TDAT"))
                && ddmm.len() == 4
                && ddmm.bytes().all(|b| b.is_ascii_digit())
            {
                value = Some(format!("{year}-{}-{}", &ddmm[2..], &ddmm[..2]));
            }
        }
        value.filter(|v| !v.trim().is_empty())
    }

    /// The pictures (APIC frames), decoded, in the file's order.
    pub fn pictures(&self) -> Vec<flac::Picture> {
        self.frames().iter().filter(|f| &f.id == b"APIC").filter_map(|f| apic(&body_of(f)?)).collect()
    }
}

/// The frames of a tag's body, and the bytes after them.
fn frames(body: &[u8], version: u8) -> Result<(Vec<Frame>, Vec<u8>), Error> {
    let mut at = 0;
    let mut out = Vec::new();
    while at + 10 <= body.len() && body[at] != 0 {
        let id: [u8; 4] = body[at..at + 4].try_into().unwrap();
        if !id.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
            return Err("its tag has a frame with a damaged name".into());
        }
        let size = if version == 4 {
            syncsafe(&body[at + 4..at + 8]).ok_or("a frame's size is damaged")?
        } else {
            u32::from_be_bytes(body[at + 4..at + 8].try_into().unwrap()) as usize
        };
        let flags = u16::from_be_bytes([body[at + 8], body[at + 9]]);
        let data = body.get(at + 10..at + 10 + size).ok_or("a frame runs past the end of the tag")?;
        out.push(Frame { version, id, flags, data: data.to_vec() });
        at += 10 + size;
    }
    Ok((out, body[at.min(body.len())..].to_vec()))
}

/// Where the leftover tags are in what follows the tag: an APE tag between
/// the audio's end and an ID3v1 tag, and the ID3v1 tag (the last 128 bytes).
pub fn leftovers(rest: &[u8], audio_end: usize) -> (Option<Range<usize>>, Option<Range<usize>>) {
    let v1 = (rest.len() >= 128 && &rest[rest.len() - 128..rest.len() - 125] == b"TAG")
        .then(|| rest.len() - 128..rest.len());
    let ape_end = v1.as_ref().map_or(rest.len(), |r| r.start);
    let ape = (audio_end < ape_end).then_some(audio_end..ape_end);
    (ape, v1)
}

/// What follows the tag with the leftover tags named in `which` ("ID3v1",
/// "APE") taken out.
pub fn without_tags(rest: &[u8], audio_end: usize, which: &[&str]) -> Vec<u8> {
    let (ape, v1) = leftovers(rest, audio_end);
    let mut cut: Vec<Range<usize>> = Vec::new();
    if which.contains(&"APE") {
        cut.extend(ape);
    }
    if which.contains(&"ID3v1") {
        cut.extend(v1);
    }
    rest.iter().enumerate().filter(|(i, _)| !cut.iter().any(|r| r.contains(i))).map(|(_, b)| *b).collect()
}

/// Where the audio ends in `rest` (all of it but leftover tags at the end).
pub fn audio_end(rest: &[u8]) -> usize {
    audio_in(rest).end
}

/// The audio's place in what follows the tag: all of it but an ID3v1 tag
/// and an APE tag at the end.
fn audio_in(rest: &[u8]) -> Range<usize> {
    let mut end = rest.len();
    if end >= 128 && &rest[end - 128..end - 125] == b"TAG" {
        end -= 128;
    }
    // An APE tag's footer: "APETAGEX", version, size (items and footer), count, flags.
    if end >= 32 && &rest[end - 32..end - 24] == b"APETAGEX" {
        let size = u32::from_le_bytes(rest[end - 20..end - 16].try_into().unwrap()) as usize;
        let flags = u32::from_le_bytes(rest[end - 12..end - 8].try_into().unwrap());
        let header = if flags & 0x8000_0000 != 0 { 32 } else { 0 };
        if size + header <= end {
            end -= size + header;
        }
    }
    0..end
}

/// A frame's body as its fields: grouping, data length and unsynchronisation
/// undone. None when compressed or encrypted: such a frame is only kept.
fn body_of(f: &Frame) -> Option<Vec<u8>> {
    let format = f.flags as u8;
    let mut d: &[u8] = &f.data;
    if f.version == 3 {
        // 2.3: 0x80 compressed, 0x40 encrypted, 0x20 grouped (one byte more).
        if format & 0xC0 != 0 {
            return None;
        }
        if format & 0x20 != 0 {
            d = d.get(1..)?;
        }
        return Some(d.to_vec());
    }
    // 2.4: 0x40 grouped, 0x08 compressed, 0x04 encrypted, 0x02
    // unsynchronised, 0x01 a data length (four bytes) first.
    if format & 0x0C != 0 {
        return None;
    }
    if format & 0x40 != 0 {
        d = d.get(1..)?;
    }
    if format & 0x01 != 0 {
        d = d.get(4..)?;
    }
    if format & 0x02 == 0 {
        return Some(d.to_vec());
    }
    let mut out = Vec::with_capacity(d.len());
    let mut i = 0;
    while i < d.len() {
        out.push(d[i]);
        if d[i] == 0xFF && d.get(i + 1) == Some(&0) {
            i += 1;
        }
        i += 1;
    }
    Some(out)
}

fn decode(s: &[u8], enc: u8) -> String {
    let utf16 = |s: &[u8], big: bool| {
        let units: Vec<u16> = s
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| if big { u16::from_be_bytes(*c) } else { u16::from_le_bytes(*c) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match enc {
        0 => s.iter().map(|&b| b as char).collect(),
        1 if s.starts_with(&[0xFE, 0xFF]) => utf16(&s[2..], true),
        1 if s.starts_with(&[0xFF, 0xFE]) => utf16(&s[2..], false),
        1 => utf16(s, false),
        2 => utf16(s, true),
        _ => String::from_utf8_lossy(s).into_owned(),
    }
}

fn wide(enc: u8) -> bool {
    matches!(enc, 1 | 2)
}

/// Where the string starting `s` ends (its terminator), and where the next begins.
fn split_string(s: &[u8], enc: u8) -> (usize, usize) {
    if wide(enc) {
        let mut i = 0;
        while i + 1 < s.len() {
            if s[i] == 0 && s[i + 1] == 0 {
                return (i, i + 2);
            }
            i += 2;
        }
        (s.len() & !1, s.len())
    } else {
        match s.iter().position(|&b| b == 0) {
            Some(i) => (i, i + 1),
            None => (s.len(), s.len()),
        }
    }
}

/// A text frame's values (2.4 separates several by terminators).
fn texts(body: &[u8]) -> Vec<String> {
    let Some((&enc, mut s)) = body.split_first() else { return Vec::new() };
    let mut out = Vec::new();
    while !s.is_empty() {
        let (end, next) = split_string(s, enc);
        out.push(decode(&s[..end], enc));
        s = &s[next..];
    }
    // A trailing terminator leaves no empty value behind.
    while out.last().is_some_and(String::is_empty) && out.len() > 1 {
        out.pop();
    }
    out
}

/// A frame of an encoding, a description, then the rest (TXXX, COMM after its language).
fn described(body: &[u8], skip: usize) -> Option<(String, Vec<u8>, u8)> {
    let (&enc, s) = body.split_first()?;
    let s = s.get(skip..)?;
    let (end, next) = split_string(s, enc);
    Some((decode(&s[..end], enc), s[next..].to_vec(), enc))
}

fn apic(body: &[u8]) -> Option<flac::Picture> {
    let (&enc, s) = body.split_first()?;
    let mime_end = s.iter().position(|&b| b == 0)?;
    let mime = String::from_utf8_lossy(&s[..mime_end]).into_owned();
    let s = s.get(mime_end + 1..)?;
    let (&kind, s) = s.split_first()?;
    let (end, next) = split_string(s, enc);
    Some(flac::Picture {
        kind: kind as u32,
        mime,
        description: s[..end].to_vec(),
        width: 0,
        height: 0,
        depth: 0,
        colors: 0,
        data: s[next..].to_vec(),
    })
}

fn raw_line(f: &Frame) -> (String, String) {
    let id = String::from_utf8_lossy(&f.id).into_owned();
    let Some(body) = body_of(f) else { return (id, format!("({} bytes, compressed or encrypted)", f.data.len())) };
    match &f.id {
        b"TXXX" => match described(&body, 0) {
            Some((desc, rest, enc)) => {
                let mut v = vec![enc];
                v.extend_from_slice(&rest);
                (format!("TXXX:{desc}"), texts(&v).join("; "))
            }
            None => (id, String::new()),
        },
        b"USLT" => match described(&body, 3) {
            Some((_, rest, enc)) => (id, decode(&rest[..split_string(&rest, enc).0], enc)),
            None => (id, String::new()),
        },
        b"COMM" => match described(&body, 3) {
            Some((desc, rest, enc)) => {
                let key = if desc.is_empty() { id } else { format!("COMM:{desc}") };
                (key, decode(&rest[..split_string(&rest, enc).0], enc))
            }
            None => (id, String::new()),
        },
        b"APIC" => match apic(&body) {
            Some(p) => (id, format!("{} · {} · {} bytes", kind_name(p.kind), p.mime, p.data.len())),
            None => (id, String::new()),
        },
        b"PRIV" => {
            let end = body.iter().position(|&b| b == 0).unwrap_or(body.len());
            (id, format!("{} ({} bytes)", String::from_utf8_lossy(&body[..end]), body.len().saturating_sub(end + 1)))
        }
        b"UFID" => {
            let end = body.iter().position(|&b| b == 0).unwrap_or(body.len());
            let ident = body.get(end + 1..).unwrap_or_default();
            (format!("UFID:{}", String::from_utf8_lossy(&body[..end])), ident.iter().map(|&b| b as char).collect())
        }
        [b'T', ..] => (id, texts(&body).join("; ")),
        _ => (id, format!("({} bytes)", body.len())),
    }
}

fn kind_name(kind: u32) -> &'static str {
    match kind {
        3 => "front",
        4 => "back",
        0 => "other",
        _ => "picture",
    }
}

// ---- editing ------------------------------------------------------------------------

/// The text encoding a new frame uses: UTF-8 in 2.4; in 2.3 Latin-1 where
/// every character fits it, else UTF-16 with a byte-order mark.
fn encode(text: &str, version: u8) -> (u8, Vec<u8>) {
    if version == 4 {
        return (3, text.as_bytes().to_vec());
    }
    if text.chars().all(|c| (c as u32) < 0x100) {
        return (0, text.chars().map(|c| c as u8).collect());
    }
    let mut out = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    (1, out)
}

fn terminator(enc: u8) -> &'static [u8] {
    if wide(enc) { &[0, 0] } else { &[0] }
}

fn text_frame(id: &str, value: &str, version: u8) -> Frame {
    let (enc, bytes) = encode(value, version);
    let mut data = vec![enc];
    data.extend_from_slice(&bytes);
    Frame { version, id: id.as_bytes().try_into().unwrap(), flags: 0, data }
}

fn txxx_frame(desc: &str, value: &str, version: u8) -> Frame {
    // One encoding for both: the description's needs count too.
    let (enc, _) = encode(&format!("{desc}{value}"), version);
    let (_, d) = encode_as(desc, enc);
    let (_, v) = encode_as(value, enc);
    let mut data = vec![enc];
    data.extend_from_slice(&d);
    data.extend_from_slice(terminator(enc));
    data.extend_from_slice(&v);
    Frame { version, id: *b"TXXX", flags: 0, data }
}

fn uslt_frame(text: &str, version: u8) -> Frame {
    let (enc, t) = encode(text, version);
    let mut data = vec![enc];
    data.extend_from_slice(b"XXX");
    data.extend_from_slice(terminator(enc));
    data.extend_from_slice(&t);
    Frame { version, id: *b"USLT", flags: 0, data }
}

fn encode_as(text: &str, enc: u8) -> (u8, Vec<u8>) {
    match enc {
        0 => (0, text.chars().map(|c| c as u8).collect()),
        1 => {
            let mut out = vec![0xFF, 0xFE];
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            (1, out)
        }
        _ => (3, text.as_bytes().to_vec()),
    }
}

/// `frames` without every frame `matches` picks; `new` put where the first
/// of them was, or at the end.
fn replace(frames: &mut Vec<Frame>, matches: impl Fn(&Frame) -> bool, new: Vec<Frame>) {
    let at = frames.iter().position(&matches);
    frames.retain(|f| !matches(f));
    let at = at.unwrap_or(frames.len()).min(frames.len());
    for (i, f) in new.into_iter().enumerate() {
        frames.insert(at + i, f);
    }
}

fn txxx_desc(f: &Frame) -> Option<String> {
    (&f.id == b"TXXX").then(|| body_of(f).and_then(|b| described(&b, 0)).map(|(d, _, _)| d)).flatten()
}

/// `data` (an MP3) with `changes` made, as new bytes.
pub fn apply(data: &[u8], changes: &[Change]) -> Result<Vec<u8>, Error> {
    let before = Mp3::parse(data)?;
    let mut m = before.clone();
    let tag = m.tag.get_or_insert_with(|| Tag {
        version: 4,
        revision: 0,
        flags: 0,
        frames: Vec::new(),
        padding: vec![0; NEW_PADDING],
    });
    let v = tag.version;
    for c in changes {
        match c.op {
            Op::SetField => {
                let field = c.field.ok_or("a field change without its field")?;
                set_field(&mut tag.frames, field, c.to.as_deref().filter(|t| !t.is_empty()), v);
            }
            Op::RemoveFrame => {
                // The first frame the Raw view showed so (as TagLib# removes it).
                let from = c.from.clone().unwrap_or_default();
                if let Some(i) = tag.frames.iter().position(|f| {
                    raw_line(f) == (c.key.clone(), from.clone()) || {
                        let (k, val) = raw_line(f);
                        k.eq_ignore_ascii_case(&c.key) && val == from
                    }
                }) {
                    tag.frames.remove(i);
                }
            }
            Op::EmbedFront => embed_front(&mut tag.frames, c.data.as_deref().unwrap_or_default(), v)?,
            Op::WriteFile => return Err("a file beside the tracks is not a change to a music file".into()),
            Op::RemoveTag => {}
        }
    }
    // Leftover tags at the end, taken out whole; the audio before them stays.
    let gone: Vec<&str> = changes.iter().filter(|c| c.op == Op::RemoveTag).map(|c| c.key.as_str()).collect();
    if !gone.is_empty() {
        m.rest = without_tags(&before.rest, before.audio.end, &gone);
        m.audio = audio_in(&m.rest);
    }
    // The padding takes the difference where it can; else the tag grows,
    // with room for the next edits.
    let was = before.tag_len();
    let frames_len: usize = 10 + tag.frames.iter().map(|f| 10 + f.data.len()).sum::<usize>();
    tag.padding =
        if before.tag.is_some() && frames_len <= was { vec![0; was - frames_len] } else { vec![0; NEW_PADDING] };
    // Only leftovers taken away from a file with no ID3v2 tag: none is added.
    if before.tag.is_none() && changes.iter().all(|c| c.op == Op::RemoveTag) {
        m.tag = None;
    }
    m.to_bytes()
}

/// A 2.3 date's year: its first four characters, in whatever digits they were typed.
pub fn first_four(date: &str) -> &str {
    date.char_indices().nth(4).map_or(date, |(end, _)| &date[..end])
}

fn set_field(frames: &mut Vec<Frame>, field: Field, to: Option<&str>, v: u8) {
    let id = field.id3v2;
    if field == LYRICS {
        let new = to.map(|t| uslt_frame(t, v)).into_iter().collect();
        replace(frames, |f| &f.id == b"USLT", new);
        return;
    }
    if let Some(desc) = id.strip_prefix("TXXX:") {
        let new = to.map(|t| txxx_frame(desc, t, v)).into_iter().collect();
        replace(frames, |f| txxx_desc(f).is_some_and(|d| d.eq_ignore_ascii_case(desc)), new);
        return;
    }
    if field == DATE || field == ORIGINAL_DATE {
        let old: &[&[u8; 4]] = if field == DATE { &[b"TDRC", b"TYER", b"TDAT", b"TIME"] } else { &[b"TDOR", b"TORY"] };
        let new = match to {
            None => Vec::new(),
            Some(t) if v == 4 => vec![text_frame(id, t, v)],
            Some(t) => {
                // 2.3 keeps a year (TYER, TORY) and a day and month (TDAT, "DDMM").
                let year = first_four(t);
                let mut new = vec![text_frame(field.id3v23.unwrap_or(id), year, v)];
                if field == DATE
                    && let [_, m, d] = t.splitn(3, '-').collect::<Vec<_>>()[..]
                    && [m, d].iter().all(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()))
                {
                    new.push(text_frame("TDAT", &format!("{d}{m}"), v));
                }
                new
            }
        };
        replace(frames, |f| old.contains(&&f.id), new);
        return;
    }
    let new = to.map(|t| text_frame(id, t, v)).into_iter().collect();
    replace(frames, |f| f.id == id.as_bytes(), new);
}

fn embed_front(frames: &mut Vec<Frame>, image: &[u8], v: u8) -> Result<(), Error> {
    let mime = if flac::is_jpeg(image) {
        "image/jpeg"
    } else if flac::is_png(image) {
        "image/png"
    } else {
        return Err("the new cover is not a JPEG or a PNG".into());
    };
    // Latin-1 needs no text: the description is empty.
    let mut data = vec![0u8];
    data.extend_from_slice(mime.as_bytes());
    data.push(0);
    data.push(flac::FRONT as u8);
    data.push(0);
    data.extend_from_slice(image);
    let frame = Frame { version: v, id: *b"APIC", flags: 0, data };
    let apics: Vec<usize> = frames.iter().enumerate().filter(|(_, f)| &f.id == b"APIC").map(|(i, _)| i).collect();
    let pictures: Vec<flac::Picture> = apics
        .iter()
        .map(|&i| {
            body_of(&frames[i]).and_then(|b| apic(&b)).unwrap_or(flac::Picture {
                kind: 0,
                mime: String::new(),
                description: Vec::new(),
                width: 0,
                height: 0,
                depth: 0,
                colors: 0,
                data: Vec::new(),
            })
        })
        .collect();
    match flac::cover_index(&pictures) {
        Some(i) => frames[apics[i]] = frame,
        None => frames.push(frame),
    }
    Ok(())
}

/// The frame keys a change may alter besides its own.
pub fn touched(c: &Change) -> Vec<String> {
    let Some(field) = c.field.filter(|_| c.op == Op::SetField) else {
        return if c.op == Op::EmbedFront { vec!["APIC".into()] } else { Vec::new() };
    };
    let mut keys = vec![field.id3v2.to_string()];
    if field == DATE {
        keys.extend(["TDRC", "TYER", "TDAT", "TIME"].map(String::from));
    }
    if field == ORIGINAL_DATE {
        keys.extend(["TDOR", "TORY"].map(String::from));
    }
    keys
}

/// A frame as the Raw view shows it: its key and value.
pub fn raw(f: &Frame) -> (String, String) {
    raw_line(f)
}

/// A frame's key as the Raw view gives it, for comparing untouched frames.
pub fn key_of(f: &Frame) -> String {
    raw_line(f).0
}

/// The value Hymie reads for `field`, where it reads one: its own ID3
/// reader, which shares no code with this one.
pub fn hymie_value(t: &vergence_hymie::Tags, field: Field) -> Option<Option<String>> {
    use crate::fields::*;
    let v = |k: &str| t.values.get(k).cloned();
    Some(match field {
        f if f == TITLE => t.title.clone(),
        f if f == ARTIST => t.artist.clone(),
        f if f == ALBUM => t.album.clone(),
        f if f == ALBUM_ARTIST => v("ALBUMARTIST"),
        f if f == TRACK => v("TRACKNUMBER"),
        f if f == DISC => v("DISCNUMBER"),
        f if f == LYRICS => v("LYRICS"),
        f if f.id3v2.starts_with("TXXX:") => v(&f.id3v2[5..].to_ascii_uppercase()),
        _ => return None,
    })
}

/// Our first value of `field`, as Hymie would read it (the first of several).
pub fn first_value(m: &Mp3, field: Field) -> Option<String> {
    let key = match field.id3v23 {
        Some(old) if m.version() == 3 && m.find(field.id3v2).is_none() => old,
        _ => field.id3v2,
    };
    let f = m.frames().iter().find(|f| key_of(f).eq_ignore_ascii_case(key))?;
    let body = body_of(f)?;
    match &f.id {
        b"TXXX" => {
            let (_, rest, enc) = described(&body, 0)?;
            let mut v = vec![enc];
            v.extend_from_slice(&rest);
            texts(&v).into_iter().next()
        }
        b"USLT" => {
            let (_, rest, enc) = described(&body, 3)?;
            Some(decode(&rest[..split_string(&rest, enc).0], enc))
        }
        _ => texts(&body).into_iter().next(),
    }
}

/// "6/9" compared by its parts, as `fields::split_pair` reads them.
pub fn same_pair(a: Option<&str>, b: Option<&str>) -> bool {
    fields::split_pair(a) == fields::split_pair(b)
}
