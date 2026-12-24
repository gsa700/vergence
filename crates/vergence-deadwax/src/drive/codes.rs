//! The catalog number and each track's ISRC, from the drive's answers to READ
//! SUB-CHANNEL (MMC, command 0x42).
//!
//! An answer is a four-byte header, then the data block: the format asked for,
//! and at byte 8 a bit that says the drive found a code. The code's characters
//! start at byte 9: 13 digits for the catalog number (format 2), 12 characters
//! for an ISRC (format 3), whose track number is at byte 6.
//!
//! A disc repeats these codes about once in a hundred sectors, and a drive can
//! answer from the wrong place: with the track before's code, or with one it
//! read badly. So an answer is believed only when it comes twice, and a track
//! that answers with the track before's code has none.

use std::collections::BTreeMap;

use super::DriveError;

/// Bytes in either answer, the header included.
pub(super) const ANSWER_BYTES: usize = 24;

/// Times one code is asked for before it is given up as unread.
const ASKS: usize = 5;

/// One question for the drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    Catalog,
    Isrc(u8),
}

/// What the disc says of itself outside the table of contents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscCodes {
    pub catalog: Option<String>,
    pub isrcs: BTreeMap<i32, String>,
    /// Tracks whose answers never agreed, or repeated the track before's.
    /// They may have a code. A track in neither place has none.
    pub unread: Vec<i32>,
    /// The catalog number's answers never agreed.
    pub catalog_unread: bool,
}

/// READ SUB-CHANNEL, the Q data block only.
pub(super) fn cdb(ask: Ask) -> [u8; 10] {
    let (format, track) = match ask {
        Ask::Catalog => (0x02, 0),
        Ask::Isrc(track) => (0x03, track),
    };
    let mut cdb = [0u8; 10];
    cdb[0] = 0x42;
    cdb[2] = 0x40;
    cdb[3] = format;
    cdb[6] = track;
    cdb[8] = ANSWER_BYTES as u8;
    cdb
}

/// The code in one answer. None in Ok is the drive saying there is none. An
/// error is an answer to something else, or one no disc could carry.
fn code(ask: Ask, answer: &[u8; ANSWER_BYTES]) -> Result<Option<String>, ()> {
    let (format, length) = match ask {
        Ask::Catalog => (0x02, 13),
        Ask::Isrc(_) => (0x03, 12),
    };
    if answer[4] != format {
        return Err(());
    }
    if answer[8] & 0x80 == 0 {
        return Ok(None);
    }
    if let Ask::Isrc(track) = ask
        && answer[6] != track
    {
        return Err(());
    }
    let text = &answer[9..9 + length];
    // An ISRC is a country and an owner, five letters or digits, then the
    // year and a serial number, seven digits.
    let owner = if length == 12 { 5 } else { 0 };
    let shaped = text[..owner].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && text[owner..].iter().all(u8::is_ascii_digit);
    if !shaped {
        return Err(());
    }
    // Zeros all through are a disc made with the field left blank.
    if text.iter().all(|c| *c == b'0') {
        return Ok(None);
    }
    Ok(Some(text.iter().map(|c| char::from(*c)).collect()))
}

/// The answer that came twice. None when no two agreed.
fn settled<E>(ask: Ask, drive: &mut impl FnMut(Ask) -> Result<[u8; ANSWER_BYTES], E>) -> Option<Option<String>> {
    let mut heard: Vec<Option<String>> = Vec::new();
    for _ in 0..ASKS {
        let Ok(answer) = drive(ask) else { continue };
        let Ok(said) = code(ask, &answer) else { continue };
        if heard.contains(&said) {
            return Some(said);
        }
        heard.push(said);
    }
    None
}

/// Asks for the catalog number, then each audio track's ISRC. `stop` is
/// looked at between tracks.
pub(super) fn read<E>(
    tracks: &[i32],
    mut drive: impl FnMut(Ask) -> Result<[u8; ANSWER_BYTES], E>,
    stop: &mut dyn FnMut() -> bool,
) -> Result<DiscCodes, DriveError> {
    let mut codes = DiscCodes::default();
    match settled(Ask::Catalog, &mut drive) {
        Some(catalog) => codes.catalog = catalog,
        None => codes.catalog_unread = true,
    }
    let mut before: Option<String> = None;
    for &number in tracks {
        if stop() {
            return Err(DriveError::new("Stopped."));
        }
        let track = u8::try_from(number)
            .ok()
            .filter(|n| (1..=99).contains(n))
            .ok_or_else(|| DriveError::new(format!("Track {number} is not a track a disc can have.")))?;
        match settled(Ask::Isrc(track), &mut drive) {
            Some(Some(isrc)) if before.as_ref() == Some(&isrc) => codes.unread.push(number),
            Some(Some(isrc)) => {
                before = Some(isrc.clone());
                codes.isrcs.insert(number, isrc);
            }
            Some(None) => {}
            None => codes.unread.push(number),
        }
    }
    Ok(codes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(ask: Ask, text: Option<&str>) -> [u8; ANSWER_BYTES] {
        let mut out = [0u8; ANSWER_BYTES];
        out[3] = 20;
        out[4] = if ask == Ask::Catalog { 2 } else { 3 };
        if let Ask::Isrc(track) = ask {
            out[5] = 0x10;
            out[6] = track;
        }
        if let Some(text) = text {
            out[8] = 0x80;
            out[9..9 + text.len()].copy_from_slice(text.as_bytes());
        }
        out
    }

    fn all(tracks: &[i32], drive: impl FnMut(Ask) -> Result<[u8; ANSWER_BYTES], ()>) -> DiscCodes {
        read(tracks, drive, &mut || false).unwrap()
    }

    #[test]
    fn the_command_asks_for_one_code_of_one_track() {
        assert_eq!(cdb(Ask::Catalog), [0x42, 0, 0x40, 2, 0, 0, 0, 0, 24, 0]);
        assert_eq!(cdb(Ask::Isrc(12)), [0x42, 0, 0x40, 3, 0, 0, 12, 0, 24, 0]);
    }

    #[test]
    fn a_disc_with_codes_gives_them_and_one_without_gives_none() {
        let codes = all(&[1, 2, 3], |ask| {
            Ok(answer(
                ask,
                match ask {
                    Ask::Catalog => Some("0123456789012"),
                    Ask::Isrc(1) => Some("ZZABC9900001"),
                    Ask::Isrc(2) => None,
                    Ask::Isrc(_) => Some("ZZABC9900003"),
                },
            ))
        });
        assert_eq!(codes.catalog.as_deref(), Some("0123456789012"));
        assert_eq!(codes.isrcs, BTreeMap::from([(1, "ZZABC9900001".to_string()), (3, "ZZABC9900003".to_string())]));
        assert!(codes.unread.is_empty() && !codes.catalog_unread);
        assert_eq!(all(&[1, 2], |ask| Ok(answer(ask, None))), DiscCodes::default());
    }

    #[test]
    fn one_wrong_answer_is_outvoted() {
        let mut asked = 0;
        let codes = all(&[1], |ask| {
            asked += 1;
            Ok(answer(ask, (ask != Ask::Catalog).then_some(if asked == 3 { "ZZABC9900009" } else { "ZZABC9900001" })))
        });
        assert_eq!(codes.isrcs[&1], "ZZABC9900001");
    }

    #[test]
    fn answers_that_never_agree_or_never_come_are_unread() {
        let mut serial = 0;
        let codes = all(&[1], |ask| {
            serial += 1;
            Ok(answer(ask, (ask != Ask::Catalog).then_some(format!("ZZABC99{serial:05}").as_str())))
        });
        assert!(codes.isrcs.is_empty());
        assert_eq!(codes.unread, [1]);
        let codes = all(&[1, 2], |_| Err(()));
        assert_eq!((codes.unread, codes.catalog_unread), (vec![1, 2], true));
    }

    #[test]
    fn the_track_befores_code_is_not_this_tracks() {
        let codes = all(&[1, 2, 3], |ask| {
            Ok(answer(
                ask,
                match ask {
                    Ask::Catalog => None,
                    Ask::Isrc(3) => Some("ZZABC9900003"),
                    Ask::Isrc(_) => Some("ZZABC9900001"),
                },
            ))
        });
        assert_eq!(codes.isrcs.keys().copied().collect::<Vec<_>>(), [1, 3]);
        assert_eq!(codes.unread, [2]);
    }

    #[test]
    fn an_answer_no_disc_could_carry_is_not_a_code() {
        let ask = Ask::Isrc(4);
        for text in ["zzABC9900001", "ZZABC99000A1", "ZZ-BC9900001", "ZZABC990000\n"] {
            assert_eq!(code(ask, &answer(ask, Some(text))), Err(()), "{text:?}");
        }
        // Another track's answer, and another question's.
        assert_eq!(code(ask, &answer(Ask::Isrc(5), Some("ZZABC9900001"))), Err(()));
        assert_eq!(code(ask, &answer(Ask::Catalog, Some("0123456789012"))), Err(()));
        // A field left blank.
        assert_eq!(code(ask, &answer(ask, Some("000000000000"))), Ok(None));
        assert_eq!(code(Ask::Catalog, &answer(Ask::Catalog, Some("0000000000000"))), Ok(None));
    }

    #[test]
    fn a_stop_ends_it_between_tracks() {
        assert!(read(&[1, 2], |ask| Ok::<_, ()>(answer(ask, None)), &mut || true).is_err());
    }
}
