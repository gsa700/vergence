//! AccurateRip's disc id, the per-track checksums, and the database file.
//!
//! The checksums run on the PCM, which is why a port has to match them
//! exactly. v1 sums the low 32 bits of (sample word × 1-based position). v2
//! adds the high half of that product too, so it is not blind to the right
//! channel's top bits the way v1 is.
//!
//! The first 5 sectors of the disc's first track and the last 5 of its last
//! track are left out: drives with different read offsets cannot agree on
//! them. The bound is position 2940 (5 × 588). That drops 2939 samples at the
//! start and 2940 at the end. A disc that opens with silence cannot tell a
//! bound of 2939 from 2940, which is how the off-by-one hides.

use crate::disc_id;
use crate::toc::Toc;

/// Samples left out at each end of the disc. One sector is 588 stereo frames.
pub const SKIP_SAMPLES: i64 = 5 * 588;

/// The three numbers that name a disc's file in the AccurateRip database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccurateRipId {
    pub audio_tracks: u32,
    pub id1: u32,
    pub id2: u32,
    pub cddb: u32,
}

impl AccurateRipId {
    /// `id1` is the sum of the audio tracks' start sectors, plus the audio
    /// lead-out. `id2` is the sum of start × track number (a start of 0 counts
    /// as 1), plus the lead-out × (tracks + 1). Neither adds the 150-sector
    /// lead-in. The CDDB part is passed in so this does not recompute it.
    pub fn from_toc(toc: &Toc, cddb: u32) -> Self {
        let tracks = toc.id_tracks();
        let audio: Vec<_> = tracks.into_iter().filter(|t| t.is_audio).collect();
        let mut id1 = 0u32;
        let mut id2 = 0u32;
        for t in &audio {
            id1 = id1.wrapping_add(t.start_lsn as u32);
            let start = t.start_lsn.max(1) as u32;
            id2 = id2.wrapping_add(start.wrapping_mul(t.number as u32));
        }
        let leadout = toc.audio_leadout_lsn() as u32;
        id1 = id1.wrapping_add(leadout);
        id2 = id2.wrapping_add(leadout.wrapping_mul(audio.len() as u32 + 1));
        Self { audio_tracks: audio.len() as u32, id1, id2, cddb }
    }

    /// The id Deadwax asks for: CDDB of this TOC, then the AccurateRip id.
    pub fn of(toc: &Toc) -> Self {
        Self::from_toc(toc, disc_id::cddb(toc))
    }

    /// The blocks that are this disc's: another's say nothing about it.
    pub fn own(&self, mut blocks: Vec<Block>) -> Vec<Block> {
        blocks.retain(|b| {
            (b.track_count as u32, b.id1, b.id2, b.cddb) == (self.audio_tracks, self.id1, self.id2, self.cddb)
        });
        blocks
    }

    pub fn file_name(&self) -> String {
        format!("dBAR-{:03}-{:08x}-{:08x}-{:08x}.bin", self.audio_tracks, self.id1, self.id2, self.cddb)
    }

    /// The database shards on the last three hex digits of id1, last digit first.
    /// Over HTTPS: what comes back decides whether a rip is called accurate,
    /// and a drive's offset. Pass it through [`parse`], which bounds the size,
    /// and [`AccurateRipId::own`].
    pub fn url(&self) -> String {
        let hex = format!("{:08x}", self.id1);
        let bytes = hex.as_bytes();
        format!(
            "https://www.accuraterip.com/accuraterip/{}/{}/{}/{}",
            bytes[7] as char,
            bytes[6] as char,
            bytes[5] as char,
            self.file_name()
        )
    }
}

/// One submitted pressing's checksums for one track. v1 and v2 CRCs share the
/// same slots, one per submission, so a slot's CRC can be either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub confidence: u8,
    pub crc: u32,
    pub frame450_crc: u32,
}

/// One block of the database file: submissions that agree on a disc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub track_count: u8,
    pub id1: u32,
    pub id2: u32,
    pub cddb: u32,
    pub tracks: Vec<Entry>,
}

/// A disc's AccurateRip file is a few kilobytes. A megabyte is past any real
/// answer and stops a huge body from being walked.
pub const MAX_BYTES: usize = 1 << 20;

const HEADER: usize = 13;
const ENTRY: usize = 9;

/// The `.bin` is a run of blocks. Each is a 13-byte header (track count, id1,
/// id2, cddb) and then 9 bytes per track (confidence, CRC, frame-450 CRC),
/// little-endian. A short file, or one over [`MAX_BYTES`], is refused.
pub fn parse(data: &[u8]) -> Result<Vec<Block>, &'static str> {
    if data.len() > MAX_BYTES {
        return Err("AccurateRip file is over the size bound");
    }
    let mut blocks = Vec::new();
    let mut at = 0;
    while at < data.len() {
        if data.len() - at < HEADER {
            return Err("AccurateRip file ends inside a block header");
        }
        let count = data[at] as usize;
        let id1 = u32::from_le_bytes(data[at + 1..at + 5].try_into().unwrap());
        let id2 = u32::from_le_bytes(data[at + 5..at + 9].try_into().unwrap());
        let cddb = u32::from_le_bytes(data[at + 9..at + 13].try_into().unwrap());
        at += HEADER;
        if data.len() - at < count * ENTRY {
            return Err("AccurateRip file ends inside a block");
        }
        let mut tracks = Vec::with_capacity(count);
        for _ in 0..count {
            tracks.push(Entry {
                confidence: data[at],
                crc: u32::from_le_bytes(data[at + 1..at + 5].try_into().unwrap()),
                frame450_crc: u32::from_le_bytes(data[at + 5..at + 9].try_into().unwrap()),
            });
            at += ENTRY;
        }
        blocks.push(Block { track_count: count as u8, id1, id2, cddb, tracks });
    }
    Ok(blocks)
}

/// How one track's checksums compare with the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verdict {
    pub track: i32,
    pub v1: u32,
    pub v2: u32,
    pub v1_confidence: i32,
    pub v2_confidence: i32,
}

impl Verdict {
    /// Rips that agree with this one, counting whichever version matched more.
    pub fn confidence(&self) -> i32 {
        self.v1_confidence.max(self.v2_confidence)
    }

    pub fn is_accurate(&self) -> bool {
        self.confidence() > 0
    }
}

/// Every pressing block is checked. A CRC can sit in any of them, and v1 and
/// v2 submissions share the slots. The confidence is the best single entry
/// that equals the CRC, which is how whipper reported it.
pub fn verdict(blocks: &[Block], track_index: usize, track_number: i32, v1: u32, v2: u32) -> Verdict {
    let mut c1 = 0i32;
    let mut c2 = 0i32;
    for b in blocks {
        let Some(e) = b.tracks.get(track_index) else { continue };
        if e.crc == v1 {
            c1 = c1.max(e.confidence as i32);
        }
        if e.crc == v2 {
            c2 = c2.max(e.confidence as i32);
        }
    }
    Verdict { track: track_number, v1, v2, v1_confidence: c1, v2_confidence: c2 }
}

/// v1 and v2 for one track of 16-bit little-endian stereo.
///
/// Each stereo frame is one little-endian 32-bit word (left in the low half),
/// multiplied by its 1-based position in the track. The first track skips the
/// opening [`SKIP_SAMPLES`]; the last track skips that many at the end.
pub fn checksum(audio: &[u8], first_track: bool, last_track: bool) -> Result<(u32, u32), &'static str> {
    if !audio.len().is_multiple_of(4) {
        return Err("audio must be whole 16-bit stereo frames");
    }
    let count = (audio.len() / 4) as i64;
    let from = if first_track { SKIP_SAMPLES } else { 0 };
    let to = if last_track { count - SKIP_SAMPLES } else { count };
    let mut v1 = 0u32;
    let mut v2 = 0u32;
    for i in 0..count {
        let position = i + 1;
        if position < from || position > to {
            continue;
        }
        let mut word = [0u8; 4];
        let at = (i as usize) * 4;
        word.copy_from_slice(&audio[at..at + 4]);
        let sample = u32::from_le_bytes(word);
        let product = (sample as u64).wrapping_mul(position as u64);
        v1 = v1.wrapping_add(product as u32);
        v2 = v2.wrapping_add((product as u32).wrapping_add((product >> 32) as u32));
    }
    Ok((v1, v2))
}
