//! Marginal for Vergence: an editor for the tags, cover art and lyrics of a
//! music library a person owns. This crate is its engine: reading and
//! judging a library, and writing its tags safely.
//!
//! Ported from the Avalonia Marginal (github.com/gsa700/marginal,
//! Marginal.Core at 6af740e), whose spec (docs/spec.md) still holds. Its
//! rules, which are the reason the app exists:
//!
//! - Nothing is written until Write: edits are [`Change`]s, looked over first.
//! - The audio is never touched. Only tag blocks and pictures change; for
//!   FLAC the audio bytes and STREAMINFO (with its MD5) must be the same after.
//! - Safe writes: the new file is made beside the old one, read back from
//!   disk and checked ([`verify`]), the old tags backed up, and only then put
//!   in place by one rename. A power cut leaves the old file or the new one.
//! - Undo, from the backup, byte for byte.
//!
//! The parts, in the order to read them: [`read`] (a file's tags, from its
//! tag area alone), [`album`] (a folder's files together, and the checks),
//! [`library`] (the folders on disk), [`fields`] (what a person edits and
//! each format's key for it), [`flac`] (a FLAC file's metadata, parsed and put
//! back together exactly), [`id3`] and [`mp4`] (the same for MP3 and M4A),
//! [`format`] (which a file is), [`change`] (what an edit is, and making it),
//! [`verify`] (the checks a written copy must pass), [`backup`] (what Undo
//! needs, small), and [`write`] (the files on disk: Write and Undo).
//!
//! Formats: FLAC, MP3 (ID3v2.3 and 2.4) and M4A (iTunes tags), the three
//! the Avalonia Marginal writes, through the same [`change`], [`verify`] and
//! [`write`]. Every check is made twice where Hymie reads the field too.
//!
//! Rules for this crate: every module but [`write`] and [`library`] works on
//! bytes in memory and touches no file, so it can run in a confined helper
//! (whitepaper §6.10); only those two open files. A
//! file that does not parse exactly is refused, never written "as best we can".

pub mod album;
pub mod backup;
pub mod change;
pub mod cleanup;
pub mod fields;
pub mod flac;
pub mod format;
pub mod id3;
pub mod library;
pub mod lookup;
pub mod lrc;
pub mod lyrics;
pub mod mp4;
pub mod online;
pub mod pending;
pub mod read;
pub mod verify;
pub mod write;

pub use change::{Change, Op};
pub use fields::Field;

/// SHA-256 as upper-case hex, as the Avalonia Marginal writes it in a
/// backup's manifest (Convert.ToHexString).
pub fn hex_sha256(data: &[u8]) -> String {
    vergence_types::sha256::sha256(data).iter().map(|b| format!("{b:02X}")).collect()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_mp3;
#[cfg(test)]
mod tests_mp4;
