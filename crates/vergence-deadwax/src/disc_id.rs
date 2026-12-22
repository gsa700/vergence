//! MusicBrainz and freedb disc ids, from a TOC.
//!
//! Both were checked against whipper's logs. The bytes below are that
//! arithmetic, not a new formula.
//! MusicBrainz: <https://musicbrainz.org/doc/Disc_ID_Calculation>

use crate::hash::{base64, sha1};
use crate::toc::Toc;

/// MusicBrainz disc id. SHA-1 over the first and last track numbers and 100
/// offset slots (slot 0 the lead-out, then each track, the rest zero), written
/// as upper-case hex, then base64 with `+/` and `=` swapped for `._-` so the
/// id fits in a URL.
pub fn musicbrainz(toc: &Toc) -> String {
    let tracks = toc.id_tracks();
    let mut text = String::with_capacity(2 + 2 + 100 * 8);
    text.push_str(&format!("{:02X}", tracks[0].number));
    text.push_str(&format!("{:02X}", tracks[tracks.len() - 1].number));
    text.push_str(&format!("{:08X}", toc.audio_leadout_lsn() + Toc::LEAD_IN));
    for slot in 1..100 {
        let offset = tracks.iter().find(|t| t.number == slot).map(|t| t.start_lsn + Toc::LEAD_IN).unwrap_or(0);
        text.push_str(&format!("{offset:08X}"));
    }
    let hash = sha1(text.as_bytes());
    base64(&hash).replace('+', ".").replace('/', "_").replace('=', "-")
}

/// The TOC as MusicBrainz's lookup spells it:
/// `first+last+leadout+offset1+offset2...`, every position including the lead-in.
pub fn musicbrainz_toc(toc: &Toc) -> String {
    let tracks = toc.id_tracks();
    let mut parts = Vec::with_capacity(3 + tracks.len());
    parts.push(tracks[0].number);
    parts.push(tracks[tracks.len() - 1].number);
    parts.push(toc.audio_leadout_lsn() + Toc::LEAD_IN);
    for t in &tracks {
        parts.push(t.start_lsn + Toc::LEAD_IN);
    }
    parts.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("+")
}

/// freedb/CDDB disc id. Every track counts, data tracks included, and the
/// length runs to the disc's real lead-out. This is the id of the whole disc,
/// not of its audio.
///
/// `n` is the sum of the decimal digits of each track's start, in whole
/// seconds. `total` is the length of the disc in whole seconds.
/// `id = (n mod 255) << 24 | total << 8 | track count`.
pub fn cddb(toc: &Toc) -> u32 {
    let mut n = 0i32;
    for t in toc.tracks() {
        n += digit_sum((t.start_lsn + Toc::LEAD_IN) / Toc::SECTORS_PER_SECOND);
    }
    let total = (toc.leadout_lsn() + Toc::LEAD_IN) / Toc::SECTORS_PER_SECOND
        - (toc.tracks()[0].start_lsn + Toc::LEAD_IN) / Toc::SECTORS_PER_SECOND;
    ((n % 255) as u32) << 24 | (total as u32) << 8 | (toc.tracks().len() as u32)
}

fn digit_sum(mut v: i32) -> i32 {
    let mut sum = 0;
    while v > 0 {
        sum += v % 10;
        v /= 10;
    }
    sum
}
