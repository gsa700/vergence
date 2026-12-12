//! The playing part: what a window shows a video with, and plays the sound
//! formats Hymie lacks.
//!
//! The file is decoded by the system's GStreamer in a helper process
//! (libexec/vergence/vergence-play), never in the program: the program opens
//! the file and hands the helper its descriptor, asks it to play, pause and
//! seek over a pipe ([`proto`]), and gives it the server's token for a region
//! of its window; the helper fills that region with the video's pictures on
//! a connection of its own, as vergence-web fills a web view. The program
//! never holds a picture, and nothing of GStreamer is loaded into it.
//!
//! Sound in the formats Hymie decodes (WAV, FLAC, MP3, ALAC and AAC in
//! MPEG-4) is played by Hymie instead ([`listen`]): ours, and gapless from
//! one file to the next.

pub mod listen;
pub mod proto;
mod video;

pub use proto::Ask;
pub use video::{State, Video};

/// Whether Hymie plays a file of this type; other sound, and every video,
/// goes to the helper.
pub fn hymie_plays(mime: Option<&str>) -> bool {
    matches!(mime, Some("audio/mpeg" | "audio/flac" | "audio/x-wav" | "audio/mp4"))
}
