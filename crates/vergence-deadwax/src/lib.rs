//! Deadwax's engine for Vergence.
//!
//! Ported from the Avalonia Deadwax (github.com/gsa700/deadwax, `bc56e8b`). That
//! program stays the Mac, Windows and Pi ripper. This crate is the same
//! arithmetic under Vergence's license. The CD-Text and Q subchannel decoders
//! came into Deadwax from cdrdao and are GPL-2.0-or-later; they are not here.
//! They get their own crate when a read needs them.
//!
//! What is here: a table of contents, the MusicBrainz and CDDB ids, AccurateRip's
//! id, checksums and database file, the CRC and MD5 of a track, the one-read
//! rule, and ReplayGain loudness. Then a release chosen from a saved MusicBrainz
//! answer: which disc it is, the Vorbis comments for a track, and the library's
//! year and artist spelling. A rip is filed as folder and track names, a cue, a
//! playlist and a log, and that log is read back by the same yardstick that
//! reads whipper's. CD audio encodes to FLAC, and each frame is checked by
//! decoding it. Tags in a FLAC can be replaced without changing the frames.
//! A front cover can be put in each file, and the back cover is chosen from the
//! Cover Art Archive's answers, this pressing's before another edition's.
//! A disc of a set is recognized from its folder, and a saved search names the
//! album it was. The album is checked against the filing choices.
//! On Linux the drive is asked for that table of contents through SG_IO, and
//! its name is read from sysfs, which sends no command. A track is read by
//! the same path: READ CD, the drive's C2 flags, and a second read where
//! those flags mark a sector. Whether the drive gives those flags is found
//! on the first read that succeeds and kept until the drive is closed. The drive's sample offset places the track
//! inside the sectors that hold it. The drive is slowed only while a sector
//! is being read again, then put back to the speed it was given. A read can
//! be stopped between commands. Several reads of one track are voted into one: a
//! sector most of them share, then each sample, then the best single read.
//! The drive's sample offset is measured from one read of a middle track.
//! Each offset in the range takes its AccurateRip checksum from that read,
//! and the cores check those offsets together. The measurement reports how
//! many are done, and it can be stopped. The caller supplies the AccurateRip
//! blocks.
//! An AccurateRip file is refused over its bound before
//! it is walked. A release answer is read by vergence-http's JSON reader,
//! after the same kind of bound. Nothing here opens a socket.
//! A rip files that audio: one read when AccurateRip agrees and the edges
//! it skips come back the same, otherwise until two reads agree or the
//! reads are voted. The album folder is refused when it already exists.
//!
//! Not here yet: subchannel and CD-Text. The window is the program (`src/app`).
//! This library draws nothing.

pub mod accuraterip;
pub mod audio;
pub mod back_cover;
pub mod disc_id;
pub mod drive;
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
pub mod session;
pub mod sidecars;
pub mod toc;
pub mod unbox;
pub mod whipper_log;

mod hash;
mod nfkd;

#[cfg(test)]
mod fuzz;
