//! A FLAC file's metadata, parsed so that it can be put back together
//! exactly (RFC 9639 §8): every block kept as its bytes, the Vorbis comments
//! as their entries in order, duplicates and junk included, and the audio
//! left where it is. `Flac::parse(b).to_bytes() == b` for any file this
//! accepts; one it cannot read exactly is refused, since it is never written.
//!
//! Not allowed in FLAC but found, and kept as they are: an ID3v2 tag in front
//! of "fLaC" and an ID3v1 tag at the end (the Avalonia Marginal's AudioRange
//! skips both, so the audio is the same bytes it hashes).

use std::ops::Range;

pub const STREAMINFO: u8 = 0;
pub const PADDING: u8 = 1;
pub const VORBIS_COMMENT: u8 = 4;
pub const PICTURE: u8 = 6;
/// 127 is invalid (RFC 9639 §8.1): it could be taken for a frame's sync code.
const INVALID: u8 = 127;
/// A block's length is 24 bits.
pub const BLOCK_MAX: usize = (1 << 24) - 1;

/// One metadata block: its type and its bytes (without the 4-byte header).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: u8,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flac {
    /// An ID3v2 tag before "fLaC", whole (usually empty).
    pub prefix: Vec<u8>,
    pub blocks: Vec<Block>,
    /// Everything after the last metadata block: the frames, then an ID3v1
    /// tag if one is there. Never changed by an edit.
    pub rest: Vec<u8>,
    /// The audio within `rest`: all of it but a trailing ID3v1 tag.
    pub audio_len: usize,
}

/// Why a file is refused.
pub type Error = String;

/// The size of an ID3v2 tag at the start of `data` (header, body, footer), or 0.
pub fn id3v2_size(data: &[u8]) -> usize {
    if data.len() < 10 || &data[..3] != b"ID3" {
        return 0;
    }
    let s = &data[6..10];
    if s.iter().any(|b| b & 0x80 != 0) {
        return 0;
    }
    let body = (s[0] as usize) << 21 | (s[1] as usize) << 14 | (s[2] as usize) << 7 | s[3] as usize;
    let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
    10 + body + footer
}

impl Flac {
    pub fn parse(data: &[u8]) -> Result<Flac, Error> {
        let start = id3v2_size(data);
        if data.len() < start + 4 || &data[start..start + 4] != b"fLaC" {
            return Err("not a FLAC file".into());
        }
        let mut at = start + 4;
        let mut blocks = Vec::new();
        loop {
            let Some(h) = data.get(at..at + 4) else { return Err("its metadata ends early".into()) };
            let last = h[0] & 0x80 != 0;
            let kind = h[0] & 0x7F;
            let len = (h[1] as usize) << 16 | (h[2] as usize) << 8 | h[3] as usize;
            at += 4;
            let Some(body) = data.get(at..at + len) else { return Err("a metadata block runs past the end".into()) };
            if kind == INVALID {
                return Err("a metadata block of the invalid type 127".into());
            }
            if blocks.is_empty() && (kind != STREAMINFO || len != 34) {
                return Err("its first block is not a STREAMINFO".into());
            }
            if !blocks.is_empty() && kind == STREAMINFO {
                return Err("it has a second STREAMINFO".into());
            }
            blocks.push(Block { kind, data: body.to_vec() });
            at += len;
            if last {
                break;
            }
        }
        if blocks.iter().filter(|b| b.kind == VORBIS_COMMENT).count() > 1 {
            return Err("it has more than one block of Vorbis comments".into());
        }
        for b in &blocks {
            if b.kind == VORBIS_COMMENT {
                Comments::parse(&b.data)?;
            }
            if b.kind == PICTURE {
                Picture::parse(&b.data)?;
            }
        }
        let rest = data[at..].to_vec();
        // Leftover ID3v1 and APE tags at the end are not audio (as in an MP3).
        let audio_len = crate::id3::audio_end(&rest);
        if audio_len == 0 {
            return Err("it has no audio".into());
        }
        Ok(Flac { prefix: data[..start].to_vec(), blocks, rest, audio_len })
    }

    /// The file's bytes: the same as were parsed, or with the blocks as edited.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut out = Vec::with_capacity(self.prefix.len() + 4 + self.metadata_len() + self.rest.len());
        out.extend_from_slice(&self.prefix);
        out.extend_from_slice(b"fLaC");
        for (i, b) in self.blocks.iter().enumerate() {
            if b.data.len() > BLOCK_MAX {
                return Err(format!("a block would be {} bytes, more than FLAC allows", b.data.len()));
            }
            let last = if i + 1 == self.blocks.len() { 0x80 } else { 0 };
            let n = b.data.len();
            out.extend_from_slice(&[last | b.kind, (n >> 16) as u8, (n >> 8) as u8, n as u8]);
            out.extend_from_slice(&b.data);
        }
        out.extend_from_slice(&self.rest);
        Ok(out)
    }

    /// The bytes the blocks take, headers included.
    pub fn metadata_len(&self) -> usize {
        self.blocks.iter().map(|b| 4 + b.data.len()).sum()
    }

    /// Where the audio is in the file's bytes: after the metadata, before an
    /// ID3v1 tag.
    pub fn audio_range(&self) -> Range<usize> {
        let start = self.prefix.len() + 4 + self.metadata_len();
        start..start + self.audio_len
    }

    pub fn streaminfo(&self) -> &[u8] {
        &self.blocks[0].data
    }

    pub fn comments(&self) -> Option<Comments> {
        self.blocks.iter().find(|b| b.kind == VORBIS_COMMENT).and_then(|b| Comments::parse(&b.data).ok())
    }

    /// The pictures, in the order the file has them.
    pub fn pictures(&self) -> Vec<Picture> {
        self.blocks.iter().filter(|b| b.kind == PICTURE).filter_map(|b| Picture::parse(&b.data).ok()).collect()
    }

    pub fn has_id3v1(&self) -> bool {
        crate::id3::leftovers(&self.rest, self.audio_len).1.is_some()
    }

    /// Every comment as the Raw view shows it: its key upper case, its value.
    /// An entry with no "=" (not allowed, but found) is listed by its whole
    /// text with an empty value, so it is seen and kept.
    pub fn raw(&self) -> Vec<(String, String)> {
        self.comments().map(|c| c.entries.iter().map(|e| e.split()).collect()).unwrap_or_default()
    }

    /// The first value of `key` (any case), as the Avalonia Marginal's Find.
    pub fn find(&self, key: &str) -> Option<String> {
        self.raw().into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }

    /// A field's value as stored: the Avalonia Marginal's TrackFile.Get for
    /// FLAC. Totals live in their own comment and are shown "6/9"; lyrics
    /// fall back to UNSYNCEDLYRICS. Blank is none.
    pub fn get(&self, field: crate::Field) -> Option<String> {
        use crate::fields::{DISC, LYRICS, TRACK};
        let mut value = self.find(field.flac);
        if value.is_none() && field == LYRICS {
            value = self.find("UNSYNCEDLYRICS");
        }
        if let Some(v) = &value {
            let total = if field == TRACK {
                self.find("TRACKTOTAL").or_else(|| self.find("TOTALTRACKS"))
            } else if field == DISC {
                self.find("DISCTOTAL").or_else(|| self.find("TOTALDISCS"))
            } else {
                None
            };
            if let Some(t) = total.filter(|_| !v.contains('/')) {
                value = Some(format!("{v}/{t}"));
            }
        }
        value.filter(|v| !v.trim().is_empty())
    }
}

/// One Vorbis comment: its bytes as stored ("KEY=value", UTF-8 by the
/// spec but not always).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry(pub Vec<u8>);

impl Entry {
    pub fn new(key: &str, value: &str) -> Entry {
        Entry(format!("{key}={value}").into_bytes())
    }

    /// Its key (upper case) and value; one with no "=" is its whole text and "".
    pub fn split(&self) -> (String, String) {
        let text = String::from_utf8_lossy(&self.0);
        match text.find('=') {
            Some(eq) => (text[..eq].to_ascii_uppercase(), text[eq + 1..].to_string()),
            None => (text.into_owned(), String::new()),
        }
    }

    pub fn has_key(&self, key: &str) -> bool {
        match self.0.iter().position(|&b| b == b'=') {
            Some(eq) => self.0[..eq].eq_ignore_ascii_case(key.as_bytes()),
            None => false,
        }
    }
}

/// A VORBIS_COMMENT block (RFC 9639 §8.6): little-endian lengths, the vendor
/// string, the entries, and anything after them kept as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comments {
    pub vendor: Vec<u8>,
    pub entries: Vec<Entry>,
    pub trailing: Vec<u8>,
}

impl Comments {
    pub fn parse(b: &[u8]) -> Result<Comments, Error> {
        let damaged = || "its Vorbis comments are damaged".to_string();
        let mut at = 0usize;
        let take = |at: &mut usize| -> Result<Vec<u8>, Error> {
            let n = u32::from_le_bytes(b.get(*at..*at + 4).ok_or_else(damaged)?.try_into().unwrap()) as usize;
            *at += 4;
            let s = b.get(*at..*at + n).ok_or_else(damaged)?.to_vec();
            *at += n;
            Ok(s)
        };
        let vendor = take(&mut at)?;
        let count = u32::from_le_bytes(b.get(at..at + 4).ok_or_else(damaged)?.try_into().unwrap()) as usize;
        at += 4;
        // Each entry takes at least its four length bytes: a count past that is damage.
        if count > (b.len() - at) / 4 {
            return Err(damaged());
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            entries.push(Entry(take(&mut at)?));
        }
        Ok(Comments { vendor, entries, trailing: b[at..].to_vec() })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.vendor.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.vendor);
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for e in &self.entries {
            out.extend_from_slice(&(e.0.len() as u32).to_le_bytes());
            out.extend_from_slice(&e.0);
        }
        out.extend_from_slice(&self.trailing);
        out
    }

    /// `key` set to `values`: the first entry of that key takes the first
    /// value where it stands, the rest of the values follow it, and every
    /// other entry of that key goes. With no values, every entry of the key
    /// goes. A key not there yet is added at the end.
    pub fn set(&mut self, key: &str, values: &[&str]) {
        let first = self.entries.iter().position(|e| e.has_key(key));
        self.entries.retain(|e| !e.has_key(key));
        let at = first.unwrap_or(self.entries.len());
        for (i, v) in values.iter().enumerate() {
            self.entries.insert(at + i, Entry::new(key, v));
        }
    }

    /// The entries of `key` whose value is `value` removed (the Raw view's
    /// Remove on one line; equal duplicates go together).
    pub fn remove(&mut self, key: &str, value: &str) {
        self.entries.retain(|e| !(e.has_key(key) && e.split().1 == value));
    }
}

/// A PICTURE block (RFC 9639 §8.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub kind: u32,
    pub mime: String,
    pub description: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub colors: u32,
    pub data: Vec<u8>,
}

/// The front cover, by the picture type (RFC 9639 table 13).
pub const FRONT: u32 = 3;

impl Picture {
    pub fn parse(b: &[u8]) -> Result<Picture, Error> {
        let damaged = || "a picture block is damaged".to_string();
        let mut at = 0usize;
        let be = |at: &mut usize| -> Result<u32, Error> {
            let v = u32::from_be_bytes(b.get(*at..*at + 4).ok_or_else(damaged)?.try_into().unwrap());
            *at += 4;
            Ok(v)
        };
        let kind = be(&mut at)?;
        let n = be(&mut at)? as usize;
        let mime = String::from_utf8_lossy(b.get(at..at + n).ok_or_else(damaged)?).into_owned();
        at += n;
        let n = be(&mut at)? as usize;
        let description = b.get(at..at + n).ok_or_else(damaged)?.to_vec();
        at += n;
        let (width, height, depth, colors) = (be(&mut at)?, be(&mut at)?, be(&mut at)?, be(&mut at)?);
        let n = be(&mut at)? as usize;
        let data = b.get(at..at + n).ok_or_else(damaged)?.to_vec();
        Ok(Picture { kind, mime, description, width, height, depth, colors, data })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.mime.len() + self.description.len() + self.data.len());
        let mut put = |v: u32| out.extend_from_slice(&v.to_be_bytes());
        put(self.kind);
        put(self.mime.len() as u32);
        out.extend_from_slice(self.mime.as_bytes());
        out.extend_from_slice(&(self.description.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.description);
        for v in [self.width, self.height, self.depth, self.colors, self.data.len() as u32] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        out.extend_from_slice(&self.data);
        out
    }

    /// Whether its bytes are an image (JPEG, PNG or GIF), once repaired:
    /// what a cover is taken to be.
    pub fn is_image(&self) -> bool {
        let d = repair(&self.data);
        is_jpeg(&d) || is_png(&d) || d.starts_with(b"GIF8")
    }
}

pub fn is_jpeg(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF])
}

pub fn is_png(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// The front of an image put back where a malformed ID3 picture frame (no
/// MIME type, no description) made readers eat it: Hymie's own repair,
/// which AlbumWall shows covers through, so Marginal and AlbumWall agree on
/// what a cover is. Only shapes that can be restored with certainty.
pub fn repair(d: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    vergence_hymie::facts::repair(d)
}

/// The index among `pictures` of the file's cover: the first typed front
/// that is an image, else the first that is an image (the Avalonia
/// Marginal's EmbeddedCover, AlbumWall's rule: many files type their only
/// cover "Other").
pub fn cover_index(pictures: &[Picture]) -> Option<usize> {
    pictures
        .iter()
        .position(|p| p.kind == FRONT && p.is_image())
        .or_else(|| pictures.iter().position(Picture::is_image))
}
