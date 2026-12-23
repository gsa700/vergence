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
//! year and artist spelling. A rip is filed as folder and track names, a cue, a
//! playlist and a log, and that log is read back by the same yardstick that
//! reads whipper's. CD audio encodes to FLAC, and each frame is checked by
//! decoding it. Tags in a FLAC can be replaced without changing the frames.
//! A disc of a set is recognized from its folder, and a saved search names the
//! album it was. The album is checked against the filing choices.
//! Nothing in this crate opens a device or a socket. An AccurateRip file is
//! refused over its bound before it is walked. A release answer is read by
//! vergence-http's JSON reader, after the same kind of bound.
//!
//! Not here yet: the Linux reader, the window.

pub mod accuraterip;
pub mod audio;
pub mod disc_id;
pub mod filed;
pub mod filing;
pub mod flac;
pub mod json;
pub mod library;
pub mod loudness;
pub mod names;
pub mod one_read;
pub mod release;
pub mod rip_log;
pub mod sidecars;
pub mod toc;
pub mod unbox;
pub mod whipper_log;

mod hash;
mod nfkd;

#[cfg(test)]
mod fuzz;
