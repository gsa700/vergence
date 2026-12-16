//! Screen recording (recording milestone 1): the server takes the screen's
//! pictures, as Remote's frames are pulled, and hands them to a helper,
//! `vergence-record` (libexec), which encodes them with the system's
//! GStreamer, with the session's sound if asked, into the file the server
//! opened. Nothing of GStreamer is loaded into the server; the helper is
//! confined as the playing helper is (it opens no file of the person's,
//! reaches no network, starts no program).
//!
//! The format follows what the machine can encode ([`proto::Formats`]):
//! HEVC in MP4 where the graphics chip encodes it, else VP9 in WebM, else
//! H.264 in MP4; or H.264 always. Without an encoder on the graphics chip,
//! H.264 in software.
//!
//! [`proto`] is what goes between the server and the helper.

pub mod proto;
