//! What a disc says outside its table of contents: the catalog number, each
//! track's ISRC, the gap before each track, and pre-emphasis marked only in
//! the subchannel.
//!
//! Every sector carries a Q frame of twelve bytes (IEC 60908, and MMC's READ
//! CD, which can return it formatted in sixteen): CONTROL in the high nibble
//! of the first byte and the mode in the low, nine bytes of data, and a CRC.
//! Mode 1 is the position: track, index, and the running and absolute times,
//! in BCD. The sectors of a gap are index 0 of the track they lead to. Mode 2
//! is the catalog number and mode 3 the ISRC, each at least once in a hundred
//! sectors in a row on a disc that has one.
//!
//! So one read around a track's start answers everything, and a frame whose
//! CRC is wrong is not used. That also gets the drive up to speed: some crawl
//! through their first seconds of reading, however long the disc has been in.
//!
//! A drive that will not return Q frames is asked with READ SUB-CHANNEL
//! instead, which finds the code itself. Read quickly it can answer "none" for
//! a track that has one, twice running, and it gives no gaps. A gap or a code
//! that could not be read is reported as unread, never as absent.

use std::collections::{BTreeMap, BTreeSet};

use super::DriveError;
use crate::toc::Toc;

/// Bytes in a READ SUB-CHANNEL answer, the header included.
pub(super) const ANSWER_BYTES: usize = 24;
/// Bytes of formatted Q for one sector.
pub(super) const Q_BYTES: usize = 16;

/// Sectors asked for at once.
const RUN: i32 = 24;
/// Sectors read before a track's start, and how many more when the gap turns
/// out to begin earlier. Most gaps are two seconds, 150 sectors.
const BACK: i32 = 300;
/// Sectors read from a track's start. Two hundred hold a code twice.
const INTO: i32 = 200;
/// Sectors at a track's start whose codes are not used: a drive's subchannel
/// can lag the sector asked for by a few, and give the track before's.
const LAG: i32 = 10;
/// Position frames that must be read before a missing code is an absent one.
const ENOUGH: usize = 150;
/// Position frames a gap's edge may be missing. A catalog number or an ISRC
/// can sit on it, and a bad frame beside that.
const EDGE: i32 = 3;
/// Times READ SUB-CHANNEL is asked for one code.
const ASKS: usize = 10;

/// One question for READ SUB-CHANNEL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    Catalog,
    Isrc(u8),
}

/// What was read. A track in none of the lists has no code, or no gap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscCodes {
    pub catalog: Option<String>,
    pub catalog_unread: bool,
    pub isrcs: BTreeMap<i32, String>,
    pub isrcs_unread: Vec<i32>,
    /// Sectors before each track's start that belong to it.
    pub gaps: BTreeMap<i32, i32>,
    pub gaps_unread: Vec<i32>,
    /// Tracks whose Q frames mark pre-emphasis.
    pub pre_emphasis: BTreeSet<i32>,
}

/// READ SUB-CHANNEL, the Q data block only.
pub(super) fn ask_cdb(ask: Ask) -> [u8; 10] {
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

/// READ CD for formatted Q alone, none of the audio.
pub(super) fn q_cdb(lsn: i32, count: i32) -> [u8; 12] {
    let mut cdb = [0u8; 12];
    cdb[0] = 0xBE;
    cdb[2..6].copy_from_slice(&lsn.to_be_bytes());
    cdb[6..9].copy_from_slice(&count.to_be_bytes()[1..]);
    cdb[10] = 0x02;
    cdb
}

/// A Q frame whose CRC was right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Frame {
    control: u8,
    mode: u8,
    data: [u8; 9],
}

/// Where a mode 1 frame says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    track: i32,
    index: i32,
    lsn: i32,
}

impl Frame {
    fn read(raw: &[u8]) -> Option<Frame> {
        let stored = u16::from_be_bytes([*raw.get(10)?, *raw.get(11)?]);
        if crc(&raw[..10]) != stored {
            return None;
        }
        let mut data = [0u8; 9];
        data.copy_from_slice(&raw[1..10]);
        Some(Frame { control: raw[0] >> 4, mode: raw[0] & 0x0f, data })
    }

    fn place(&self) -> Option<Place> {
        if self.mode != 1 {
            return None;
        }
        let two = |at: usize| bcd(self.data[at]).map(i32::from);
        let lsn = (two(6)? * 60 + two(7)?) * Toc::SECTORS_PER_SECOND + two(8)? - Toc::LEAD_IN;
        Some(Place { track: two(0)?, index: two(1)?, lsn })
    }

    /// The thirteen digits, or None when a nibble is not one.
    fn catalog(&self) -> Option<String> {
        if self.mode != 2 {
            return None;
        }
        digits(&self.data, 0, 13)
    }

    /// Five characters of six bits, two bits of nothing, then seven digits.
    fn isrc(&self) -> Option<String> {
        if self.mode != 3 {
            return None;
        }
        let word = u32::from_be_bytes([self.data[0], self.data[1], self.data[2], self.data[3]]);
        let mut out = String::with_capacity(12);
        for i in 0..5 {
            let six = ((word >> (26 - 6 * i)) & 0x3f) as u8;
            let c = char::from(six + b'0');
            if !(c.is_ascii_digit() || c.is_ascii_uppercase()) {
                return None;
            }
            out.push(c);
        }
        out.push_str(&digits(&self.data, 8, 7)?);
        Some(out)
    }
}

/// CRC-16 as the disc stores it: the CCITT polynomial from zero, inverted.
fn crc(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    !crc
}

fn bcd(byte: u8) -> Option<u8> {
    let (high, low) = (byte >> 4, byte & 0x0f);
    (high < 10 && low < 10).then_some(high * 10 + low)
}

/// `count` BCD digits, `from` nibbles into the data.
fn digits(data: &[u8], from: usize, count: usize) -> Option<String> {
    (from..from + count)
        .map(|n| {
            let byte = data[n / 2];
            let digit = if n % 2 == 0 { byte >> 4 } else { byte & 0x0f };
            (digit < 10).then(|| char::from(digit + b'0'))
        })
        .collect()
}

/// Zeros all through are a disc made with the field left blank.
fn blank(code: &str) -> bool {
    code.bytes().all(|c| c == b'0')
}

/// The reading that came most often, when it came twice.
fn settled(votes: &BTreeMap<String, usize>) -> Option<&String> {
    let (code, count) = votes.iter().max_by_key(|(_, count)| **count)?;
    let tied = votes.values().filter(|other| *other == count).count() > 1;
    (*count >= 2 && !tied).then_some(code)
}

fn vote(votes: &mut BTreeMap<String, usize>, code: Option<String>) {
    if let Some(code) = code {
        *votes.entry(code).or_default() += 1;
    }
}

/// The drive as this file needs it.
pub(super) trait Subchannel {
    /// `count` sectors of formatted Q from `lsn`, or None when it did not come.
    fn q(&mut self, lsn: i32, count: i32) -> Option<Vec<u8>>;
    fn ask(&mut self, ask: Ask) -> Option<[u8; ANSWER_BYTES]>;
    /// Whether to give up. Looked at before every command.
    fn stopped(&mut self) -> bool;
}

fn stopped() -> DriveError {
    DriveError::new("Stopped.")
}

/// The good frames of `[from, to)`, in order. A run that does not come is
/// asked for once more and then left out.
fn frames(drive: &mut impl Subchannel, from: i32, to: i32) -> Result<Vec<(i32, Frame)>, DriveError> {
    let mut out = Vec::new();
    let mut lsn = from;
    while lsn < to {
        if drive.stopped() {
            return Err(stopped());
        }
        let count = RUN.min(to - lsn);
        if let Some(bytes) = drive.q(lsn, count).or_else(|| drive.q(lsn, count)) {
            let (records, _) = bytes.as_chunks::<Q_BYTES>();
            out.extend((lsn..).zip(records).filter_map(|(at, raw)| Some((at, Frame::read(raw)?))));
        }
        lsn += count;
    }
    Ok(out)
}

/// The sectors of `number`'s gap, from the frames before its start. Ok(None)
/// is a gap that begins before the first of them.
fn gap(places: &[Place], number: i32, start: i32) -> Result<Option<i32>, ()> {
    let before: Vec<&Place> = places.iter().filter(|place| place.lsn < start).collect();
    // The frames must reach the track's start, whichever track they are in.
    if before.last().is_none_or(|last| start - last.lsn > EDGE) {
        return Err(());
    }
    let Some(first) = before.iter().position(|place| place.track == number) else {
        return Ok(Some(0));
    };
    if before[first..].iter().any(|place| place.track != number || place.index != 0) {
        return Err(());
    }
    let Some(last) = first.checked_sub(1).map(|i| before[i]) else { return Ok(None) };
    if last.track != number - 1 || before[first].lsn - last.lsn > EDGE {
        return Err(());
    }
    Ok(Some(start - before[first].lsn))
}

/// Reads around every audio track's start.
pub(super) fn read(toc: &Toc, drive: &mut impl Subchannel) -> Result<DiscCodes, DriveError> {
    let mut codes = DiscCodes::default();
    let mut catalog = BTreeMap::new();
    let mut positions = 0;
    // Tracks READ SUB-CHANNEL has to be asked about.
    let mut open = Vec::new();
    let mut before: Option<(i32, bool)> = None;
    let mut gives_q = true;
    for track in toc.tracks() {
        let previous = before.replace((track.start_lsn, track.is_audio));
        if !track.is_audio {
            continue;
        }
        let (number, start) = (track.number, track.start_lsn);
        let end = toc.end_lsn(number).unwrap_or(start).min(toc.audio_leadout_lsn());
        // The sectors before track 1 are its gap whatever they hold.
        let floor = match previous {
            None => {
                if start > 0 {
                    codes.gaps.insert(number, start);
                }
                start
            }
            Some((at, true)) => at,
            // The seam after a data track is not a gap in the audio.
            Some((_, false)) => start,
        };
        if !gives_q {
            open.push(number);
            if floor < start {
                codes.gaps_unread.push(number);
            }
            continue;
        }

        let mut from = floor.max(start - BACK);
        let mut to = end.min(start + INTO);
        let mut heard = frames(drive, from, to)?;
        if heard.is_empty() && positions == 0 {
            gives_q = false;
            open.push(number);
            if floor < start {
                codes.gaps_unread.push(number);
            }
            continue;
        }
        if floor < start {
            let found = loop {
                let places: Vec<Place> = heard.iter().filter_map(|(_, frame)| frame.place()).collect();
                match gap(&places, number, start) {
                    Ok(None) if from > floor => {
                        let earlier = floor.max(from - BACK);
                        let mut more = frames(drive, earlier, from)?;
                        more.append(&mut heard);
                        heard = more;
                        from = earlier;
                    }
                    Ok(Some(sectors)) => break Some(sectors),
                    _ => break None,
                }
            };
            match found {
                Some(0) => {}
                Some(sectors) => {
                    codes.gaps.insert(number, sectors);
                }
                None => codes.gaps_unread.push(number),
            }
        }

        let mut votes = BTreeMap::new();
        let mut seen = 0;
        let mut marked = 0;
        let mut inside: Vec<(i32, Frame)> = heard.iter().copied().filter(|(at, _)| *at >= start + LAG).collect();
        for (_, frame) in &heard {
            vote(&mut catalog, frame.catalog());
        }
        loop {
            for (_, frame) in &inside {
                vote(&mut votes, frame.isrc());
                if frame.place().is_some_and(|place| place.track == number) {
                    seen += 1;
                    marked += usize::from(frame.control & 0x05 == 0x01);
                }
            }
            // A code heard once, or too few frames to say there is none, is
            // worth one more stretch of a track that has it.
            let sure = settled(&votes).is_some() || (votes.is_empty() && seen >= ENOUGH);
            if sure || to >= end || to >= start + 2 * INTO {
                break;
            }
            let further = end.min(to + INTO);
            inside = frames(drive, to, further)?;
            to = further;
        }
        positions += seen;
        if marked * 2 > seen {
            codes.pre_emphasis.insert(number);
        }
        match settled(&votes) {
            Some(code) if blank(code) => {}
            Some(code) => {
                codes.isrcs.insert(number, code.clone());
            }
            None if votes.is_empty() && seen >= ENOUGH => {}
            None => open.push(number),
        }
    }

    match settled(&catalog) {
        Some(code) if blank(code) => {}
        Some(code) => codes.catalog = Some(code.clone()),
        None if catalog.is_empty() && positions >= ENOUGH => {}
        None => match asked(drive, Ask::Catalog)? {
            Some(code) => codes.catalog = code,
            None => codes.catalog_unread = true,
        },
    }
    for number in open {
        let answer = match u8::try_from(number) {
            Ok(track) => asked(drive, Ask::Isrc(track))?,
            Err(_) => None,
        };
        match answer {
            // A drive can answer from the track before.
            Some(Some(code)) if codes.isrcs.get(&(number - 1)) == Some(&code) => codes.isrcs_unread.push(number),
            Some(Some(code)) => {
                codes.isrcs.insert(number, code);
            }
            Some(None) => {}
            None => codes.isrcs_unread.push(number),
        }
    }
    Ok(codes)
}

/// The code in one READ SUB-CHANNEL answer: a four-byte header, the format, a
/// bit at byte 8 that says a code was found, and its characters from byte 9.
/// Ok(None) is the drive saying there is none. An error is an answer to
/// something else, or one no disc could carry.
fn code(ask: Ask, answer: &[u8; ANSWER_BYTES]) -> Result<Option<String>, ()> {
    let (format, length, owner) = match ask {
        Ask::Catalog => (0x02, 13, 0),
        Ask::Isrc(_) => (0x03, 12, 5),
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
    let shaped = text[..owner].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && text[owner..].iter().all(u8::is_ascii_digit);
    if !shaped {
        return Err(());
    }
    let text: String = text.iter().map(|c| char::from(*c)).collect();
    Ok((!blank(&text)).then_some(text))
}

/// A code that came twice, or none when every answer was none. None when the
/// answers settle nothing.
fn asked(drive: &mut impl Subchannel, ask: Ask) -> Result<Option<Option<String>>, DriveError> {
    let mut votes = BTreeMap::new();
    let mut nones = 0;
    for _ in 0..ASKS {
        if drive.stopped() {
            return Err(stopped());
        }
        match drive.ask(ask).map(|answer| code(ask, &answer)) {
            Some(Ok(Some(said))) => vote(&mut votes, Some(said)),
            Some(Ok(None)) => nones += 1,
            // A drive that refuses the command refuses it every time.
            None => return Ok(None),
            Some(Err(())) => {}
        }
        if let Some(said) = settled(&votes) {
            return Ok(Some(Some(said.clone())));
        }
    }
    Ok((nones == ASKS).then_some(None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toc::TocTrack;

    /// A pressed disc: where each track starts, its gap and its code.
    struct Disc {
        toc: Toc,
        gaps: BTreeMap<i32, i32>,
        isrcs: BTreeMap<i32, &'static str>,
        catalog: Option<&'static str>,
        control: u8,
        /// Sectors whose frame comes back damaged.
        bad: BTreeSet<i32>,
        gives_q: bool,
        /// READ SUB-CHANNEL's answers, by turn.
        said: Vec<Option<&'static str>>,
        turn: usize,
        reads: Vec<(i32, i32)>,
        stop_after: usize,
    }

    fn disc(starts: &[i32], leadout: i32) -> Disc {
        let tracks =
            (1..).zip(starts).map(|(number, &start_lsn)| TocTrack { number, start_lsn, is_audio: true }).collect();
        Disc {
            toc: Toc::new(tracks, leadout).unwrap(),
            gaps: BTreeMap::new(),
            isrcs: BTreeMap::new(),
            catalog: None,
            control: 0,
            bad: BTreeSet::new(),
            gives_q: true,
            said: vec![None],
            turn: 0,
            reads: Vec::new(),
            stop_after: usize::MAX,
        }
    }

    fn sealed(first: u8, data: [u8; 9]) -> [u8; Q_BYTES] {
        let mut raw = [0u8; Q_BYTES];
        raw[0] = first;
        raw[1..10].copy_from_slice(&data);
        let sum = crc(&raw[..10]);
        raw[10..12].copy_from_slice(&sum.to_be_bytes());
        raw
    }

    fn two(n: i32) -> u8 {
        (n / 10 * 16 + n % 10) as u8
    }

    fn nibbles(data: &mut [u8; 9], from: usize, text: &str) {
        for (n, c) in (from..).zip(text.bytes()) {
            data[n / 2] |= (c - b'0') << if n % 2 == 0 { 4 } else { 0 };
        }
    }

    fn isrc_data(code: &str) -> [u8; 9] {
        let word = code.bytes().take(5).fold(0u32, |word, c| word << 6 | u32::from(c - b'0')) << 2;
        let mut data = [0u8; 9];
        data[..4].copy_from_slice(&word.to_be_bytes());
        nibbles(&mut data, 8, &code[5..]);
        data
    }

    impl Disc {
        fn frame(&self, lsn: i32) -> [u8; Q_BYTES] {
            let gap = |number: i32| self.gaps.get(&number).copied().unwrap_or(0);
            let track = self.toc.tracks().iter().rev().find(|t| lsn >= t.start_lsn - gap(t.number)).unwrap();
            let first = self.control << 4;
            let mut data = [0u8; 9];
            if lsn % 97 == 5
                && let Some(code) = self.catalog
            {
                nibbles(&mut data, 0, code);
                return sealed(first | 2, data);
            }
            if lsn % 97 == 50
                && let Some(code) = self.isrcs.get(&track.number)
            {
                return sealed(first | 3, isrc_data(code));
            }
            let at = lsn + Toc::LEAD_IN;
            data[0] = two(track.number);
            data[1] = u8::from(lsn >= track.start_lsn);
            data[6..].copy_from_slice(&[two(at / 4500), two(at / 75 % 60), two(at % 75)]);
            sealed(first | 1, data)
        }

        fn read(&mut self) -> DiscCodes {
            let toc = self.toc.clone();
            read(&toc, self).unwrap()
        }
    }

    impl Subchannel for Disc {
        fn q(&mut self, lsn: i32, count: i32) -> Option<Vec<u8>> {
            self.reads.push((lsn, count));
            if !self.gives_q {
                return None;
            }
            let mut out = Vec::new();
            for at in lsn..lsn + count {
                let mut raw = self.frame(at);
                if self.bad.contains(&at) {
                    raw[3] ^= 0x40;
                }
                out.extend(raw);
            }
            Some(out)
        }

        fn ask(&mut self, ask: Ask) -> Option<[u8; ANSWER_BYTES]> {
            let text = self.said[self.turn % self.said.len()];
            self.turn += 1;
            Some(answer(ask, if ask == Ask::Catalog { None } else { text }))
        }

        fn stopped(&mut self) -> bool {
            self.reads.len() >= self.stop_after
        }
    }

    fn answer(ask: Ask, text: Option<&str>) -> [u8; ANSWER_BYTES] {
        let mut out = [0u8; ANSWER_BYTES];
        out[4] = if ask == Ask::Catalog { 2 } else { 3 };
        if let Ask::Isrc(track) = ask {
            out[6] = track;
        }
        if let Some(text) = text {
            out[8] = 0x80;
            out[9..9 + text.len()].copy_from_slice(text.as_bytes());
        }
        out
    }

    #[test]
    fn the_commands_are_the_standards() {
        assert_eq!(q_cdb(0x0102_0304, 24), [0xBE, 0, 1, 2, 3, 4, 0, 0, 24, 0, 2, 0]);
        assert_eq!(ask_cdb(Ask::Catalog), [0x42, 0, 0x40, 2, 0, 0, 0, 0, 24, 0]);
        assert_eq!(ask_cdb(Ask::Isrc(12)), [0x42, 0, 0x40, 3, 0, 0, 12, 0, 24, 0]);
    }

    #[test]
    fn frames_a_drive_returned_are_read() {
        // The end of a gap and the start of track 2, as a drive gave them.
        let gap = [0x01, 0x02, 0, 0, 0, 0x01, 0, 0x02, 0x28, 0, 0x1d, 0xa3];
        let start = [0x01, 0x02, 0x01, 0, 0, 0, 0, 0x02, 0x28, 0x02, 0xd0, 0x63];
        let place = |raw: &[u8]| Frame::read(raw).unwrap().place().unwrap();
        assert_eq!(place(&gap), Place { track: 2, index: 0, lsn: 10950 });
        assert_eq!(place(&start), Place { track: 2, index: 1, lsn: 10952 });
        let mut damaged = gap;
        damaged[8] ^= 1;
        assert_eq!(Frame::read(&damaged), None);
        assert_eq!(Frame::read(&gap[..9]), None);
    }

    #[test]
    fn a_disc_with_everything_gives_everything() {
        let mut d = disc(&[0, 10_000, 20_000], 30_000);
        d.gaps = BTreeMap::from([(2, 187), (3, 22)]);
        d.isrcs = BTreeMap::from([(1, "ZZABC9900001"), (2, "ZZ0B79900002"), (3, "ZZABC9900003")]);
        d.catalog = Some("0123456789012");
        let codes = d.read();
        assert_eq!(codes.catalog.as_deref(), Some("0123456789012"));
        assert_eq!(codes.gaps, d.gaps);
        let isrcs: Vec<(i32, &str)> = codes.isrcs.iter().map(|(n, code)| (*n, code.as_str())).collect();
        assert_eq!(isrcs, [(1, "ZZABC9900001"), (2, "ZZ0B79900002"), (3, "ZZABC9900003")]);
        assert!(codes.isrcs_unread.is_empty() && codes.gaps_unread.is_empty() && !codes.catalog_unread);
        assert!(codes.pre_emphasis.is_empty());
        assert_eq!(d.turn, 0, "nothing was left to ask the drive");
    }

    #[test]
    fn a_disc_with_nothing_gives_nothing_and_nothing_is_unread() {
        let mut d = disc(&[0, 10_000], 20_000);
        assert_eq!(d.read(), DiscCodes::default());
        assert_eq!(d.turn, 0);
    }

    #[test]
    fn only_the_tracks_that_have_a_code_get_one() {
        let mut d = disc(&[0, 10_000, 20_000], 30_000);
        d.isrcs = BTreeMap::from([(1, "ZZABC9900001"), (2, "000000000000")]);
        let codes = d.read();
        assert_eq!(codes.isrcs.keys().copied().collect::<Vec<_>>(), [1]);
        assert!(codes.isrcs_unread.is_empty());
    }

    #[test]
    fn a_gap_longer_than_the_first_read_is_followed_back() {
        let mut d = disc(&[0, 10_000], 20_000);
        d.gaps = BTreeMap::from([(2, 1_234)]);
        assert_eq!(d.read().gaps, d.gaps);
    }

    #[test]
    fn sectors_before_track_one_are_its_gap() {
        let mut d = disc(&[33, 10_000], 20_000);
        assert_eq!(d.read().gaps, BTreeMap::from([(1, 33)]));
    }

    #[test]
    fn a_gap_whose_edge_cannot_be_read_is_unread_not_guessed() {
        let mut d = disc(&[0, 10_000, 20_000], 30_000);
        d.gaps = BTreeMap::from([(2, 150), (3, 150)]);
        d.bad = (9_845..9_855).chain([19_850]).collect();
        let codes = d.read();
        assert_eq!(codes.gaps_unread, [2]);
        // One frame lost at the edge moves it by that frame at most.
        assert_eq!(codes.gaps, BTreeMap::from([(3, 149)]));
    }

    #[test]
    fn pre_emphasis_marked_only_here_is_found() {
        let mut d = disc(&[0, 10_000], 20_000);
        d.control = 0x1;
        assert_eq!(d.read().pre_emphasis, BTreeSet::from([1, 2]));
        // The same bit on a data track is something else.
        d.control = 0x5;
        assert!(d.read().pre_emphasis.is_empty());
    }

    #[test]
    fn a_drive_that_gives_no_q_is_asked_for_the_codes() {
        let mut d = disc(&[0, 10_000], 20_000);
        d.gives_q = false;
        // One "none" does not outweigh a code, and one code is not enough.
        d.said = vec![None, Some("ZZABC9900001"), None, Some("ZZABC9900001")];
        d.turn = 2;
        let codes = d.read();
        assert_eq!(codes.isrcs.get(&1).map(String::as_str), Some("ZZABC9900001"));
        // Track 2 answers with track 1's code.
        assert_eq!(codes.isrcs_unread, [2]);
        assert_eq!(codes.gaps_unread, [2]);
        assert!(d.reads.iter().all(|(lsn, _)| *lsn < INTO), "the drive was not asked for Q at track 2");

        let mut d = disc(&[0, 10_000], 20_000);
        d.gives_q = false;
        let codes = d.read();
        assert!(codes.isrcs.is_empty() && codes.isrcs_unread.is_empty());
    }

    #[test]
    fn an_answer_no_disc_could_carry_is_not_a_code() {
        let ask = Ask::Isrc(4);
        for text in ["zzABC9900001", "ZZABC99000A1", "ZZ-BC9900001", "ZZABC990000\n"] {
            assert_eq!(code(ask, &answer(ask, Some(text))), Err(()), "{text:?}");
        }
        assert_eq!(code(ask, &answer(Ask::Isrc(5), Some("ZZABC9900001"))), Err(()));
        assert_eq!(code(ask, &answer(Ask::Catalog, Some("0123456789012"))), Err(()));
        assert_eq!(code(ask, &answer(ask, Some("000000000000"))), Ok(None));
    }

    #[test]
    fn a_stop_ends_it_between_reads() {
        let mut d = disc(&[0, 10_000], 20_000);
        d.stop_after = 3;
        let toc = d.toc.clone();
        assert!(read(&toc, &mut d).is_err());
        assert_eq!(d.reads.len(), 3);
    }
}
