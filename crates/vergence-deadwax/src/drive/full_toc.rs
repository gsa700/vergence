//! The disc's table of contents, from the drive's answer to READ TOC format 2
//! (the full TOC, as MMC defines it).
//!
//! The answer is two bytes of length (counting what follows them), the first
//! and last session, then an 11-byte descriptor: session, ADR in the high
//! nibble and CONTROL in the low, track number, point, the running time, a
//! zero, and the position as minutes, seconds and frames. With ADR 1, point
//! 1 to 99 is a track, and point 0xA2 is the lead-out of that session. The
//! lead-out kept is the one from the highest session, which is where an
//! enhanced CD's data session ends. Every other point is skipped.

use std::collections::BTreeMap;

use crate::toc::{Toc, TocTrack};

use super::DriveError;

/// The CONTROL bit of an audio track mastered with pre-emphasis. On a data
/// track the same bit means something else.
pub const PRE_EMPHASIS: u8 = 0x01;

/// The TOC, and each track's CONTROL nibble: 0x01 pre-emphasis, 0x02 copy
/// permitted, 0x04 data, 0x08 four channels. A data track is recorded on the
/// TOC as well, as `is_audio` clear.
pub fn parse(answer: &[u8]) -> Result<(Toc, BTreeMap<i32, u8>), DriveError> {
    if answer.len() < 4 {
        return Err(DriveError::new("The drive's TOC is empty."));
    }
    // The length counts the bytes after itself, and the descriptors start at
    // byte 4. A stated length under 4 ends before them, and slicing from 4
    // would run backwards. A drive that stops early is read only as far as
    // the bytes it actually returned.
    let stated = usize::from(u16::from_be_bytes([answer[0], answer[1]])) + 2;
    if stated < 4 {
        return Err(DriveError::new("The drive's TOC is empty."));
    }
    let length = stated.min(answer.len());
    let (descriptors, _) = answer[4..length].as_chunks::<11>();

    let mut starts = BTreeMap::new();
    let mut control = BTreeMap::new();
    let mut leadout = None;
    let mut last_session = -1;
    for descriptor in descriptors {
        let session = i32::from(descriptor[0]);
        let adr = descriptor[1] >> 4;
        let ctl = descriptor[1] & 0x0f;
        let point = descriptor[3];
        if adr != 1 {
            continue;
        }
        let lsn = lsn(descriptor[8], descriptor[9], descriptor[10]);
        if (1..=99).contains(&point) {
            if lsn < 0 {
                return Err(DriveError::new(format!(
                    "The drive's TOC puts track {point} before the start of the disc."
                )));
            }
            let number = i32::from(point);
            starts.insert(number, lsn);
            control.insert(number, ctl);
        } else if point == 0xA2 && session >= last_session {
            last_session = session;
            leadout = Some(lsn);
        }
    }
    if starts.is_empty() {
        return Err(DriveError::new("The drive's TOC lists no tracks."));
    }
    let Some(leadout) = leadout else {
        return Err(DriveError::new("The drive's TOC gives no lead-out."));
    };

    let tracks = starts
        .iter()
        .map(|(&number, &start_lsn)| TocTrack { number, start_lsn, is_audio: control[&number] & 0x04 == 0 })
        .collect();
    match Toc::new(tracks, leadout) {
        Ok(toc) => Ok((toc, control)),
        Err(reason) => Err(DriveError::new(format!("The drive's TOC does not hold together: {reason}"))),
    }
}

/// Minutes, seconds and frames to a logical sector. The first 150 frames are
/// the lead-in, so track 1 of most discs is sector 0.
fn lsn(min: u8, sec: u8, frame: u8) -> i32 {
    (i32::from(min) * 60 + i32::from(sec)) * Toc::SECTORS_PER_SECOND + i32::from(frame) - Toc::LEAD_IN
}

#[cfg(test)]
mod tests {
    use super::parse;

    /// One MMC full-TOC answer. Each entry is session, CONTROL, point, LSN.
    /// The helper stores the position as the drive does, 150 frames later.
    fn answer(entries: &[(u8, u8, u8, i32)]) -> Vec<u8> {
        let max_session = entries.iter().map(|entry| entry.0).max().unwrap_or(1);
        let mut body = vec![1, max_session];
        for &(session, control, point, lsn) in entries {
            let frame = lsn + 150;
            body.extend_from_slice(&[
                session,
                0x10 | control,
                0,
                point,
                0,
                0,
                0,
                0,
                (frame / 75 / 60) as u8,
                ((frame / 75) % 60) as u8,
                (frame % 75) as u8,
            ]);
        }
        let mut out = Vec::with_capacity(2 + body.len());
        out.push((body.len() >> 8) as u8);
        out.push(body.len() as u8);
        out.extend(body);
        out
    }

    #[test]
    fn an_audio_cd_reads_as_its_tracks_and_lead_out() {
        let (toc, control) = parse(&answer(&[
            (1, 0, 0xA0, 0),
            (1, 0, 0xA1, 0),
            (1, 0, 0xA2, 193952),
            (1, 0, 1, 0),
            (1, 2, 2, 21300),
            (1, 1, 3, 38000),
        ]))
        .unwrap();
        assert_eq!(toc.tracks().iter().map(|t| t.number).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(toc.tracks().iter().map(|t| t.start_lsn).collect::<Vec<_>>(), [0, 21300, 38000]);
        assert!(toc.tracks().iter().all(|t| t.is_audio));
        assert_eq!(toc.leadout_lsn(), 193952);
        assert_eq!(control.get(&2), Some(&2));
        assert_eq!(control.get(&3), Some(&1));
    }

    #[test]
    fn an_enhanced_cd_ends_at_the_last_sessions_lead_out_with_its_data_track() {
        let (toc, _) = parse(&answer(&[
            (1, 0, 0xA2, 150000),
            (1, 0, 1, 0),
            (1, 0, 2, 80000),
            (2, 4, 0xA2, 300000),
            (2, 4, 3, 161400),
        ]))
        .unwrap();
        assert_eq!(toc.leadout_lsn(), 300000);
        assert!(!toc.tracks()[2].is_audio);
        assert_eq!(toc.id_tracks().iter().filter(|t| t.is_audio).count(), 2);
    }

    #[test]
    fn entries_that_are_not_track_starts_are_skipped() {
        let mut raw = answer(&[(1, 0, 0xA2, 50000), (1, 0, 1, 0)]);
        // The track descriptor's ADR/CONTROL byte. ADR 5 is not a position.
        raw[4 + 11 + 1] = 0x50;
        assert!(parse(&raw).is_err());
    }

    #[test]
    fn an_answer_with_no_tracks_is_a_drive_error() {
        for raw in [Vec::new(), vec![0, 2, 1, 1], vec![0x00, 0x10, 1, 1]] {
            assert!(parse(&raw).is_err(), "{raw:?}");
        }
    }

    #[test]
    fn a_stated_length_under_four_is_a_drive_error() {
        // The header's own length, before it is clamped to the bytes on hand.
        // 0 and 1 in the first two bytes name a header that ends before the
        // descriptors, which is where a slice from byte 4 would run backwards.
        for raw in [vec![0, 0, 1, 1], vec![0, 1, 1, 1], vec![0, 0], vec![0, 1, 0, 0, 0, 0]] {
            let err = parse(&raw).unwrap_err();
            assert!(err.to_string().contains("empty"), "{raw:?}: {err}");
        }
    }

    #[test]
    fn a_toc_that_does_not_hold_together_is_a_drive_error() {
        // The lead-out is before track 2.
        assert!(parse(&answer(&[(1, 0, 0xA2, 100), (1, 0, 1, 0), (1, 0, 2, 5000)])).is_err());
    }

    #[test]
    fn a_disc_longer_than_a_cd_is_a_drive_error() {
        let longest = crate::toc::Toc::LONGEST;
        assert!(parse(&answer(&[(1, 0, 0xA2, longest), (1, 0, 1, 0)])).is_ok());
        let err = parse(&answer(&[(1, 0, 0xA2, longest + 1), (1, 0, 1, 0)])).unwrap_err();
        assert!(err.to_string().contains("longer than a CD"));
    }

    #[test]
    fn a_track_before_the_lead_in_is_a_drive_error() {
        let err = parse(&answer(&[(1, 0, 0xA2, 1000), (1, 0, 1, -150)])).unwrap_err();
        assert!(err.to_string().contains("before the start"));
    }

    #[test]
    fn bytes_past_the_stated_length_are_ignored() {
        let mut raw = answer(&[(1, 0, 0xA2, 1000), (1, 0, 1, 0)]);
        raw.extend_from_slice(&[1, 0x10, 0, 2, 0, 0, 0, 0, 0, 2, 0]);
        let (toc, _) = parse(&raw).unwrap();
        assert_eq!(toc.tracks().len(), 1);
    }
}
