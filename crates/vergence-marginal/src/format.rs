//! Which format a file is, and what Write and Undo need of any format: where
//! its audio is, and its pictures (for the backup to leave out).
//!
//! The format is the file's extension, as the Avalonia Marginal decides it,
//! and the bytes must agree: a ".flac" that is not FLAC is refused, never
//! written as something else.

use std::ops::Range;
use std::path::Path;

use crate::flac::Flac;
use crate::id3::Mp3;
use crate::mp4::M4a;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Flac,
    Mp3,
    M4a,
}

pub const EXTENSIONS: [&str; 3] = ["flac", "mp3", "m4a"];

impl Format {
    pub fn of(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "flac" => Some(Format::Flac),
            "mp3" => Some(Format::Mp3),
            "m4a" => Some(Format::M4a),
            _ => None,
        }
    }

    /// "FLAC", "MP3", "M4A": what the window calls it.
    pub fn name(self) -> &'static str {
        match self {
            Format::Flac => "FLAC",
            Format::Mp3 => "MP3",
            Format::M4a => "M4A",
        }
    }

    /// A field's key in this format.
    pub fn key(self, field: crate::Field) -> &'static str {
        match self {
            Format::Flac => field.flac,
            Format::Mp3 => field.id3v2,
            Format::M4a => field.mp4,
        }
    }
}

/// The format of the file at `path`, or why it is not one Marginal writes.
pub fn format_of(path: &Path) -> Result<Format, String> {
    Format::of(path).ok_or_else(|| "is not a FLAC, MP3 or M4A file".to_string())
}

/// Where the audio is in `data`.
pub fn audio_range(format: Format, data: &[u8]) -> Result<Range<usize>, String> {
    Ok(match format {
        Format::Flac => Flac::parse(data)?.audio_range(),
        Format::Mp3 => Mp3::parse(data)?.audio_range(),
        Format::M4a => M4a::parse(data)?.audio_range(),
    })
}

/// The pictures' bytes, in the file's order.
pub fn pictures(format: Format, data: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let pics = match format {
        Format::Flac => Flac::parse(data)?.pictures(),
        Format::Mp3 => Mp3::parse(data)?.pictures(),
        Format::M4a => M4a::parse(data)?.pictures(),
    };
    Ok(pics.into_iter().map(|p| p.data).collect())
}

/// A field's value as stored.
pub fn get(format: Format, data: &[u8], field: crate::Field) -> Result<Option<String>, String> {
    Ok(match format {
        Format::Flac => Flac::parse(data)?.get(field),
        Format::Mp3 => Mp3::parse(data)?.get(field),
        Format::M4a => M4a::parse(data)?.get(field),
    })
}
