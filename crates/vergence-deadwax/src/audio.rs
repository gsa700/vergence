//! The checksums a track's raw audio is compared by: 16-bit little-endian
//! stereo, exactly the track's TOC length.
//!
//! The CRC is whipper's Test CRC and Copy CRC (zlib). The MD5 is what a FLAC
//! file stores in STREAMINFO, so an equal MD5 means the same audio whatever
//! encoder wrote the file.

use crate::hash::{self, crc32 as crc32_bytes};

/// whipper's Test CRC and Copy CRC.
pub fn crc32(audio: &[u8]) -> u32 {
    crc32_bytes(audio)
}

/// Lower-case hex MD5 of the audio bytes. For 16-bit stereo that is the same
/// byte string FLAC hashes.
pub fn md5_hex(audio: &[u8]) -> String {
    hash::md5(audio).iter().map(|b| format!("{b:02x}")).collect()
}

/// STREAMINFO's audio MD5 from the start of a FLAC file, or `None` when the
/// header is short, is not FLAC, or the MD5 was left zero (the encoder did
/// not store one). STREAMINFO is always the first metadata block, and its MD5
/// is the last 16 of its 34 bytes.
pub fn flac_audio_md5(head: &[u8]) -> Option<String> {
    if head.len() < 4 + 4 + 34 {
        return None;
    }
    if &head[..4] != b"fLaC" || (head[4] & 0x7F) != 0 {
        return None;
    }
    let md5 = &head[8 + 18..8 + 34];
    if md5.iter().all(|&b| b == 0) { None } else { Some(md5.iter().map(|b| format!("{b:02x}")).collect()) }
}
