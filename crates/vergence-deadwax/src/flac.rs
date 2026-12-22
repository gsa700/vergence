//! A FLAC encoder for CD audio, and the decoder that checks it.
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

pub use decode::{StreamInfo, decode_pcm};
pub use encode::encode;

/// Samples in one block, except a short last block.
pub const BLOCK_SIZE: usize = 4096;
