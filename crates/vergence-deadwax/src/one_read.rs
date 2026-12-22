//! When one read of a track is enough.
//!
//! A track whose first read matches AccurateRip is proven by other people's
//! rips, more strongly than by a second read from the same drive, which may
//! come from the drive's cache. Every other track is read again: no match,
//! too few matching rips, a disc AccurateRip does not have, or a read with
//! skipped sectors.
//!
//! The checksums leave out the first 5 sectors of the first track and the
//! last 5 of the last, so on those two tracks the part AccurateRip cannot
//! vouch for is read a second time and must come back the same.

use crate::accuraterip::Verdict;

/// Other people's rips that must agree before the second read is skipped.
pub const DEFAULT_CONFIDENCE: i32 = 2;

/// The samples AccurateRip skips, in bytes, rounded up to 5 sectors of 588
/// stereo frames for both ends. The checksum skips 2939 samples at the start
/// of the first track and 2940 at the end of the last; an edge covers all of
/// that, and one sample more at the start.
pub const EDGE_BYTES: usize = 5 * 588 * 4;

pub fn accepts(verdict: &Verdict, skipped_sectors: i32, min_confidence: i32) -> bool {
    skipped_sectors == 0 && verdict.confidence() >= min_confidence
}

/// For the log: the version that matched, and how many rips agree.
pub fn proof(verdict: &Verdict) -> String {
    if verdict.v2_confidence >= verdict.v1_confidence {
        format!("AccurateRip v2, confidence {}", verdict.v2_confidence)
    } else {
        format!("AccurateRip v1, confidence {}", verdict.v1_confidence)
    }
}
