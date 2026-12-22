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
//! rule, and ReplayGain loudness. A whipper log is read only as a yardstick.
//! Nothing in this crate opens a device or a socket. An AccurateRip file is
//! untrusted (the service is plain HTTP), so the parser refuses a body over a
//! bound before it walks the blocks.
//!
//! Not here yet: filing, the FLAC encoder, release choice, the Linux reader, the
//! window.

pub mod accuraterip;
pub mod audio;
pub mod disc_id;
pub mod loudness;
pub mod one_read;
pub mod toc;
pub mod whipper_log;

mod hash;
