//! What an edit is, and making it: the Avalonia Marginal's Change (Pending.cs)
//! and TagWriter.Apply, for FLAC. Every edit, lookup and fetch becomes a
//! [`Change`] in Pending first; Write makes them all, file by file.
//!
//! Making the changes is [`apply`]: the file's bytes in, the new bytes out,
//! nothing on disk touched. Only the Vorbis comments, the PICTURE blocks and
//! the padding change; STREAMINFO, every other block and the audio are copied
//! as they were.

use std::path::PathBuf;

use crate::Field;
use crate::fields::{self, DISC, LYRICS, TRACK};
use crate::flac::{self, Block, Comments, Flac, Picture};
use crate::format::Format;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// A field set to `to`, or removed when `to` is None.
    SetField,
    /// One stored entry (the Raw view's line `key` = `from`) removed.
    RemoveFrame,
    /// `data` made the file's front cover, in place of the cover it had.
    EmbedFront,
    /// `data` saved as a file beside the tracks (cover.jpg, back.jpg), in
    /// place of the one there. Not a change to a music file: Write saves it
    /// apart, with its old copy in the backup.
    WriteFile,
    /// A leftover tag at an MP3's or FLAC's end removed whole: `key` "ID3v1" or "APE".
    RemoveTag,
}

/// How Pending shows a change: `+ add`, `~ change`, `− remove`, always in
/// words as well as color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Add,
    Change,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub op: Op,
    /// The key as stored in this file's format (`ALBUMARTIST`, `TPE2`, `aART`).
    pub key: String,
    pub from: Option<String>,
    pub to: Option<String>,
    pub field: Option<Field>,
    pub data: Option<Vec<u8>>,
}

impl Change {
    /// A field set (or removed, `to` None) in a FLAC file, from what it reads now.
    /// A field set (or removed, `to` None), from what it reads now. Its key
    /// is the field's in the file's format (by its extension).
    pub fn set_field(path: impl Into<PathBuf>, field: Field, from: Option<String>, to: Option<String>) -> Change {
        let path = path.into();
        let key = Format::of(&path).unwrap_or(Format::Flac).key(field).into();
        Change { path, op: Op::SetField, key, from, to, field: Some(field), data: None }
    }

    /// One Raw line removed.
    pub fn remove_frame(path: impl Into<PathBuf>, key: &str, value: &str) -> Change {
        let path = path.into();
        Change {
            path: path.clone(),
            op: Op::RemoveFrame,
            key: if Format::of(&path).unwrap_or(Format::Flac) == Format::Flac {
                key.to_ascii_uppercase()
            } else {
                key.into()
            },
            from: Some(value.into()),
            to: None,
            field: None,
            data: None,
        }
    }

    pub fn embed_front(path: impl Into<PathBuf>, image: Vec<u8>) -> Change {
        Change {
            path: path.into(),
            op: Op::EmbedFront,
            key: "PICTURE".into(),
            from: None,
            to: None,
            field: None,
            data: Some(image),
        }
    }

    /// A picture saved beside an album's tracks as `name` (cover.jpg,
    /// back.jpg): `from` says what is there now (None when nothing is), `to`
    /// what the new one is, both in words ("1200×1200 · 312 KB").
    pub fn write_file(path: impl Into<PathBuf>, data: Vec<u8>, from: Option<String>, to: String) -> Change {
        let path: PathBuf = path.into();
        let key = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Change { path, op: Op::WriteFile, key, from, to: Some(to), field: None, data: Some(data) }
    }

    /// An MP3's or FLAC's ID3v1 or APE tag removed ("ID3v1", "APE").
    pub fn remove_tag(path: impl Into<PathBuf>, which: &str) -> Change {
        Change {
            path: path.into(),
            op: Op::RemoveTag,
            key: which.into(),
            from: Some("present".into()),
            to: None,
            field: None,
            data: None,
        }
    }

    pub fn kind(&self) -> Kind {
        match (self.op, &self.from, &self.to) {
            (Op::RemoveFrame | Op::RemoveTag, _, _) => Kind::Remove,
            (Op::EmbedFront, _, _) => Kind::Change,
            (_, None, Some(_)) => Kind::Add,
            (_, Some(_), None) => Kind::Remove,
            _ => Kind::Change,
        }
    }
}

/// `data` (a FLAC file) with `changes` made, as new bytes. Changes for other
/// files are a mistake and refused.
pub fn apply(data: &[u8], changes: &[Change]) -> Result<Vec<u8>, String> {
    if let Some(c) = changes.iter().find(|c| changes[0].path != c.path) {
        return Err(format!("changes for more than one file were given together ({})", c.path.display()));
    }
    match changes.first().and_then(|c| Format::of(&c.path)).unwrap_or(Format::Flac) {
        Format::Flac => apply_flac(data, changes),
        Format::Mp3 => crate::id3::apply(data, changes),
        Format::M4a => crate::mp4::apply(data, changes),
    }
}

fn apply_flac(data: &[u8], changes: &[Change]) -> Result<Vec<u8>, String> {
    let before = Flac::parse(data)?;
    let mut f = before.clone();
    let mut comments = match f.comments() {
        Some(c) => c,
        None => Comments { vendor: b"Marginal for Vergence".to_vec(), entries: Vec::new(), trailing: Vec::new() },
    };
    for c in changes {
        match c.op {
            Op::SetField => {
                let field = c.field.ok_or("a field change without its field")?;
                set_field(&mut comments, field, c.to.as_deref());
            }
            Op::RemoveFrame => comments.remove(&c.key, c.from.as_deref().unwrap_or("")),
            Op::EmbedFront => {
                embed_front(&mut f, c.data.as_deref().unwrap_or_default())?;
            }
            Op::WriteFile => return Err("a file beside the tracks is not a change to a music file".into()),
            Op::RemoveTag => {}
        }
    }
    let gone: Vec<&str> = changes.iter().filter(|c| c.op == Op::RemoveTag).map(|c| c.key.as_str()).collect();
    if !gone.is_empty() {
        f.rest = crate::id3::without_tags(&before.rest, before.audio_len, &gone);
        f.audio_len = crate::id3::audio_end(&f.rest);
    }
    // Leftovers alone change nothing in the metadata.
    if changes.iter().all(|c| c.op == Op::RemoveTag) {
        return f.to_bytes();
    }
    put_comments(&mut f, comments);
    fit_padding(&before, &mut f);
    f.to_bytes()
}

/// A field as the Avalonia Marginal's SetField writes it in FLAC.
fn set_field(comments: &mut Comments, field: Field, to: Option<&str>) {
    let one = |v: Option<String>| v.into_iter().collect::<Vec<_>>();
    if field == TRACK || field == DISC {
        let (n, total) = fields::split_pair(to);
        let (number, totals, old) = if field == DISC {
            ("DISCNUMBER", "DISCTOTAL", "TOTALDISCS")
        } else {
            ("TRACKNUMBER", "TRACKTOTAL", "TOTALTRACKS")
        };
        let n = one(n);
        let total = one(total);
        comments.set(number, &n.iter().map(String::as_str).collect::<Vec<_>>());
        comments.set(totals, &total.iter().map(String::as_str).collect::<Vec<_>>());
        comments.set(old, &[]);
        return;
    }
    let value = to.filter(|v| !v.is_empty());
    comments.set(field.flac, value.as_slice());
    // Lyrics are read from UNSYNCEDLYRICS when LYRICS is missing: removing
    // them takes both, or the old ones would still read back.
    if field == LYRICS && value.is_none() {
        comments.set("UNSYNCEDLYRICS", &[]);
    }
}

/// The comments block put back, in its place, or after STREAMINFO and any
/// SEEKTABLE when the file had none.
fn put_comments(f: &mut Flac, comments: Comments) {
    let data = comments.to_bytes();
    if let Some(b) = f.blocks.iter_mut().find(|b| b.kind == flac::VORBIS_COMMENT) {
        b.data = data;
        return;
    }
    if comments.entries.is_empty() {
        return;
    }
    let at = f.blocks.iter().position(|b| b.kind != flac::STREAMINFO && b.kind != 3).unwrap_or(f.blocks.len());
    f.blocks.insert(at, Block { kind: flac::VORBIS_COMMENT, data });
}

/// `image` as the front cover: in the place of the file's cover (the first
/// typed front that is an image, else the first image), every other picture
/// left as it was; or, with no cover, before the first picture or the padding.
fn embed_front(f: &mut Flac, image: &[u8]) -> Result<(), String> {
    let mime = if flac::is_jpeg(image) {
        "image/jpeg"
    } else if flac::is_png(image) {
        "image/png"
    } else {
        return Err("the new cover is not a JPEG or a PNG".into());
    };
    let (width, height, depth) = image_size(image).unwrap_or((0, 0, 0));
    let picture = Picture {
        kind: flac::FRONT,
        mime: mime.into(),
        description: Vec::new(),
        width,
        height,
        depth,
        colors: 0,
        data: image.to_vec(),
    };
    let block = Block { kind: flac::PICTURE, data: picture.to_bytes() };
    if block.data.len() > flac::BLOCK_MAX {
        return Err("the new cover is too large for a FLAC picture block (16 MB)".into());
    }
    let picture_blocks: Vec<usize> =
        f.blocks.iter().enumerate().filter(|(_, b)| b.kind == flac::PICTURE).map(|(i, _)| i).collect();
    if let Some(i) = flac::cover_index(&f.pictures()) {
        f.blocks[picture_blocks[i]] = block;
    } else {
        let at = picture_blocks
            .first()
            .copied()
            .or_else(|| f.blocks.iter().position(|b| b.kind == flac::PADDING))
            .unwrap_or(f.blocks.len());
        f.blocks.insert(at, block);
    }
    Ok(())
}

/// The padding grown or shrunk by what the edit took or gave back, so the
/// metadata keeps its length where it can (as metaflac does). Where the
/// padding cannot take it all, the padding stays as it was and the file grows.
fn fit_padding(before: &Flac, after: &mut Flac) {
    let (was, now) = (before.metadata_len(), after.metadata_len());
    let Some(pad) = after.blocks.iter_mut().find(|b| b.kind == flac::PADDING) else { return };
    let fitted = pad.data.len() as isize + was as isize - now as isize;
    if fitted >= 0 && (fitted as usize) <= flac::BLOCK_MAX {
        pad.data = vec![0; fitted as usize];
    }
}

/// A JPEG's or PNG's width, height and bits per pixel, for its PICTURE block.
pub fn image_size(b: &[u8]) -> Option<(u32, u32, u32)> {
    if flac::is_png(b) {
        let ihdr = b.get(8..33)?;
        if &ihdr[4..8] != b"IHDR" {
            return None;
        }
        let w = u32::from_be_bytes(ihdr[8..12].try_into().ok()?);
        let h = u32::from_be_bytes(ihdr[12..16].try_into().ok()?);
        let bits = ihdr[16] as u32;
        let channels = match ihdr[17] {
            0 => 1,
            2 => 3,
            3 => 1,
            4 => 2,
            6 => 4,
            _ => return None,
        };
        return Some((w, h, bits * channels));
    }
    if flac::is_jpeg(b) {
        let mut at = 2;
        while at + 4 <= b.len() {
            if b[at] != 0xFF {
                return None;
            }
            let marker = b[at + 1];
            if marker == 0xFF {
                at += 1;
                continue;
            }
            let len = u16::from_be_bytes([b[at + 2], b[at + 3]]) as usize;
            // Start of frame: every SOFn but DHT (C4), JPG (C8) and DAC (CC).
            if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
                let s = b.get(at + 4..at + 10)?;
                let h = u16::from_be_bytes([s[1], s[2]]) as u32;
                let w = u16::from_be_bytes([s[3], s[4]]) as u32;
                return Some((w, h, s[0] as u32 * s[5] as u32));
            }
            at += 2 + len;
        }
    }
    None
}
