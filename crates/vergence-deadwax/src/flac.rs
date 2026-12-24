//! A FLAC encoder for CD audio, the decoder that checks it, and a rewrite of
//! the Vorbis comments that leaves the frames as the encoder wrote them.
//!
//! 16-bit stereo at 44.1 kHz goes in. A subset stream comes out: blocks of
//! [`BLOCK_SIZE`], LPC to order 8, Rice partitions to order 8. The window is an
//! integer table, the autocorrelation is a 64-bit sum, and Levinson-Durbin
//! uses `+`, `-`, `*` and `/` in one order. Nothing here calls the platform
//! maths library, and a fused multiply-add would change the bytes.
//!
//! Every frame is decoded as soon as it is made and compared with the samples
//! it came from. A difference is an error and no stream is returned.

mod bits;
mod decode;
mod encode;
mod tags;

pub use decode::{StreamInfo, decode_pcm};
pub use encode::encode;
pub use tags::{MAX_PICTURE, embed_front, has_front_cover, read_tags, read_tags_from, write_tags};

/// Samples in one block, except a short last block.
pub const BLOCK_SIZE: usize = 4096;
