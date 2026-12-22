//! Deadwax's engine for Vergence, the part that needs no drive and no window.
//!
//! Ported from the Avalonia Deadwax (github.com/gsa700/deadwax, `bc56e8b`). That
//! program stays the Mac, Windows and Pi ripper. This crate is the same
//! arithmetic under Vergence's license. The CD-Text and Q subchannel decoders
//! came into Deadwax from cdrdao and are GPL-2.0-or-later; they are not here.
//! They get their own crate when the reader is ported.
//!
//! What is here: a table of contents, the MusicBrainz and CDDB ids, AccurateRip's
//! id, checksums and database file, the CRC and MD5 of a track, the one-read
//! rule, and ReplayGain loudness. Then a release chosen from a saved MusicBrainz
//! answer: which disc it is, the Vorbis comments for a track, and the library's
//! year and artist spelling. A whipper log is read only as a yardstick. CD audio
//! encodes to FLAC, and each frame is checked by decoding it.
//! Nothing in this crate opens a device or a socket. An AccurateRip file is
//! refused over its bound before it is walked. A release answer is read by
//! vergence-http's JSON reader, after the same kind of bound.
//!
//! Not here yet: filing, the Linux reader, the window.

pub mod accuraterip;
pub mod audio;
pub mod disc_id;
pub mod flac;
pub mod json;
pub mod library;
pub mod loudness;
pub mod one_read;
pub mod release;
pub mod toc;
pub mod whipper_log;

mod hash;

#[cfg(test)]
mod fuzz;
