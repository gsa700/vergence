//! Hymie's AAC-LC decoder, ported from C# to Rust, and what its helper program needs to play an
//! AAC .m4a.
//!
//! The source is Spindle's src/Spindle.Codecs/Aac.cs at 005f289. It depends on vergence-hymie
//! (dual-licensed, so it may be combined into this GPL program) for the MP4 reader, the track,
//! and the helper's protocol and confinement; vergence-hymie holds no AAC code, only the
//! [`FrameDecoder`] trait this decoder plugs into. Used only by its own helper program,
//! libexec/vergence/vergence-hymie-aac (src/bin), which vergence-hymie's client starts for an
//! AAC file.
//!
//! Start reading: [`AacDecoder`] (aac.rs), then src/bin/vergence-hymie-aac.rs; tables.rs holds
//! the spec's tables.
//!
//! LICENSE: GPL-2.0-or-later, unlike the rest of Vergence (Apache-2.0 OR GPL-2.0-or-later). The
//! decoder is ported from FAAD2 (github.com/knik0/faad2, libfaad at 521d105, GPL-2.0-or-later;
//! licenses/faad2-COPYING.txt), its LC path only. Code from FAAD2 is copyright (c) Nero AG,
//! www.nero.com.
//!
//! Rule: this crate is used ONLY by its own helper program, never linked into vergence-hymie or
//! any app (see preview milestone 1).

mod aac;
mod tables;

pub use aac::AacDecoder;
use vergence_hymie::{Error, FrameDecoder, Track};

/// The AAC decoder for an MP4 track's AudioSpecificConfig: vergence-hymie's
/// [`vergence_hymie::MakeAac`].
pub fn make(asc: &[u8]) -> Result<Box<dyn FrameDecoder>, Error> {
    Ok(Box::new(AacDecoder::from_config(asc)?))
}

/// A track from a file's bytes as vergence-hymie opens it, AAC in an MP4
/// played too.
pub fn open(data: Vec<u8>) -> Result<Box<dyn Track>, Error> {
    vergence_hymie::open_with(data, &make)
}

#[cfg(test)]
mod fuzz;
#[cfg(test)]
mod tests;
