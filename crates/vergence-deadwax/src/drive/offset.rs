//! A drive's read offset, in samples.
//!
//! The offset on file is a JSON object. The key is the vendor, model and
//! revision with the spacing collapsed, because the kernel and an INQUIRY
//! pad the model differently and an offset belongs to the model and the
//! firmware.
//!
//! The offset is measured from a disc AccurateRip knows. The shortest
//! middle track is read once, with sectors to spare on each side, and every
//! offset in [`OFFSET_RANGE`] takes its checksum from that one read. The
//! cores check those offsets together. The measurement reports how many
//! are done, and it can be stopped. A middle track keeps every sample:
//! AccurateRip leaves samples out only on the first and last tracks. An
//! offset matches when a pressing agrees.
//! Several matches are other pressings of the same disc, shifted by a few
//! samples; [`OffsetSearch::intersect`] keeps the offsets two discs both
//! allow. The caller supplies the AccurateRip blocks.

use std::path::Path;

use super::DriveError;
use super::read::SECTOR_BYTES;
use crate::accuraterip::{self, Block};
use crate::toc::{Toc, TocTrack};

use crate::json::{Json, JsonRead};

/// Samples either side of zero. Every drive in the AccurateRip list is inside this.
pub const OFFSET_RANGE: i32 = 2000;

/// Vendor, model and revision as one key: the words, single-spaced.
pub fn offset_key(vendor: &str, model: &str, revision: &str) -> String {
    format!("{vendor} {model} {revision}").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The offset on file for this drive, in samples. None when the file is
/// missing, is not an object, or has no entry for this model and firmware.
pub fn read_offset(vendor: &str, model: &str, revision: &str, path: &Path) -> Option<i32> {
    let text = std::fs::read_to_string(path).ok()?;
    let value = crate::json::parse(&text).ok()?;
    let Json::Object(entries) = value else { return None };
    let want = offset_key(vendor, model, revision);
    entries.into_iter().find(|(name, _)| offset_key(name, "", "") == want).and_then(|(_, n)| n.as_i32())
}

/// Writes this drive's offset into the same file [`read_offset`] reads.
/// Other drives' entries are kept. A file that is not that list is left
/// as it is and reported. The directory is created when it is not there.
pub fn write_offset(vendor: &str, model: &str, revision: &str, samples: i32, path: &Path) -> Result<(), String> {
    let key = offset_key(vendor, model, revision);
    let mut entries: Vec<(String, i32)> = Vec::new();
    if path.is_file() {
        let text = std::fs::read_to_string(path).map_err(|err| format!("drives.json could not be read ({err})."))?;
        let value = crate::json::parse(&text).map_err(|err| format!("drives.json could not be read ({err})."))?;
        let crate::json::Json::Object(list) = value else {
            return Err("drives.json is not a list of drives.".into());
        };
        for (name, value) in list {
            let Some(n) = value.as_i32() else {
                return Err(format!("drives.json has an offset for {name} that is not a whole number."));
            };
            entries.push((name, n));
        }
    }
    if let Some(slot) = entries.iter_mut().find(|(name, _)| offset_key(name, "", "") == key) {
        slot.1 = samples;
    } else {
        entries.push((key, samples));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|err| format!("Could not create {} ({err}).", parent.display()))?;
    }
    let mut out = String::from("{\n");
    for (i, (name, n)) in entries.iter().enumerate() {
        if i > 0 {
            out.push_str(",\n");
        }
        out.push_str(&format!("  \"{}\": {n}", escape_json(name)));
    }
    out.push_str("\n}\n");
    std::fs::write(path, out).map_err(|err| format!("drives.json could not be written ({err})."))
}

fn escape_json(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// Where the measurement reads, and where the track sits in that read at
/// sample offset zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffsetRead {
    pub disc_id: String,
    pub track: i32,
    /// The track's place among the audio tracks. AccurateRip's entry for the
    /// track is this slot.
    pub track_index: usize,
    pub first_sector: i32,
    pub end_sector: i32,
    pub readable_start: i32,
    pub readable_end: i32,
    /// Byte where the track starts in the returned window, at offset zero.
    pub track_start: i64,
    pub track_bytes: i64,
}

/// One offset AccurateRip agreed with, and how many rips agreed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetCandidate {
    pub offset: i32,
    pub confidence: i32,
    pub track: i32,
}

/// What one disc allowed. [`Self::best`] is set when exactly one offset
/// matched. Several means other pressings matched too, and confidence does
/// not pick between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffsetSearch {
    pub disc_id: String,
    pub track: i32,
    pub pressings: i32,
    pub candidates: Vec<OffsetCandidate>,
}

impl OffsetSearch {
    /// The offset to use: the only candidate.
    pub fn best(&self) -> Option<OffsetCandidate> {
        if self.candidates.len() == 1 { Some(self.candidates[0]) } else { None }
    }

    /// The offsets this disc and another both allow. The candidates stay
    /// this disc's, so the confidence is the one this disc reported.
    pub fn intersect(&self, other: &OffsetSearch) -> OffsetSearch {
        let theirs: std::collections::HashSet<i32> = other.candidates.iter().map(|c| c.offset).collect();
        let mut kept = self.clone();
        kept.candidates.retain(|c| theirs.contains(&c.offset));
        kept
    }
}

/// The shortest track that is neither first nor last, and the sectors to
/// read so every offset in [`OFFSET_RANGE`] can be tried from that one read.
pub fn offset_read(toc: &Toc) -> Result<OffsetRead, DriveError> {
    let audio: Vec<TocTrack> = toc.id_tracks().into_iter().filter(|track| track.is_audio).collect();
    if audio.len() < 3 {
        return Err(DriveError::new(
            "Use a disc with at least three audio tracks; the measurement needs one that is neither first nor last.",
        ));
    }
    let mut chosen = 1usize;
    let mut shortest = i64::MAX;
    for (i, track) in audio[1..audio.len() - 1].iter().enumerate() {
        let number = track.number;
        let end = toc.end_lsn(number).ok_or_else(|| DriveError::new(format!("Track {number} has no end.")))?;
        let len = i64::from(end) - i64::from(track.start_lsn);
        if len < shortest {
            shortest = len;
            chosen = i + 1;
        }
    }
    let track = &audio[chosen];
    let number = track.number;
    let end_lsn = toc.end_lsn(number).ok_or_else(|| DriveError::new(format!("Track {number} has no end.")))?;
    let sector = i32::try_from(SECTOR_BYTES).map_err(|_| DriveError::new("The offset window does not fit."))?;
    // Samples to bytes, then to sectors, plus two. The spare sectors keep a
    // slide of OFFSET_RANGE samples inside the read.
    let margin = OFFSET_RANGE * 4 / sector + 2;
    let first_sector =
        track.start_lsn.checked_sub(margin).ok_or_else(|| DriveError::new("The offset window does not fit."))?;
    let end_sector = end_lsn.checked_add(margin).ok_or_else(|| DriveError::new("The offset window does not fit."))?;
    let track_bytes = (i64::from(end_lsn) - i64::from(track.start_lsn)) * i64::from(sector);
    let track_start = (i64::from(track.start_lsn) - i64::from(first_sector)) * i64::from(sector);
    Ok(OffsetRead {
        disc_id: crate::disc_id::musicbrainz(toc),
        track: track.number,
        track_index: chosen,
        first_sector,
        end_sector,
        readable_start: first_sector.max(0),
        readable_end: end_sector.min(toc.audio_leadout_lsn()),
        track_start,
        track_bytes,
    })
}

/// News from an offset measurement. Every hook runs on the thread that
/// asked for the measurement, as offsets finish on the cores.
///
/// `progress` is how many offsets have been checked, and how many there
/// are. `stop` is asked as they finish. Returning true ends the
/// measurement. An offset a core has already started is finished, and no
/// offset is returned.
#[derive(Default)]
pub struct MeasureHooks<'a> {
    pub progress: Option<&'a mut dyn FnMut(i32, i32)>,
    pub stop: Option<&'a mut dyn FnMut() -> bool>,
}

/// The offsets in [`OFFSET_RANGE`] whose AccurateRip checksums match a
/// pressing. `audio` is the window [`offset_read`] describes, sector aligned,
/// unread sectors left zero. The offsets are checked together, one share of
/// the range on each core. Equal confidence keeps the lower offset: a tie
/// has no better offset, and a later disc only asks which offsets appear.
///
/// A stop ends the measurement with no offset returned.
pub fn measure_offset(
    read: &OffsetRead,
    audio: &[u8],
    blocks: &[Block],
    hooks: &mut MeasureHooks<'_>,
) -> Result<OffsetSearch, DriveError> {
    if blocks.is_empty() {
        return Err(DriveError::new(
            "AccurateRip does not know this disc, so it cannot tell which offset is right. Use a well-known commercial CD.",
        ));
    }
    // Both ends of the range have to sit inside the read. Every offset
    // between them then does too, so a short read is refused before any
    // core starts.
    piece_at(read, audio, -OFFSET_RANGE)?;
    piece_at(read, audio, OFFSET_RANGE)?;
    if hooks.stop.as_mut().is_some_and(|stop| stop()) {
        return Err(stopped());
    }
    let pressings = i32::try_from(blocks.len()).map_err(|_| DriveError::new("The pressings do not fit."))?;
    let total = OFFSET_RANGE * 2 + 1;
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let cores = cores.clamp(1, usize::try_from(total).unwrap_or(1));
    // Signed div_ceil is unstable. The count is positive, so the unsigned method is the ceiling.
    let width = i32::try_from(u32::try_from(total).unwrap_or(u32::MAX).div_ceil(u32::try_from(cores).unwrap_or(1)))
        .unwrap_or(total);
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let done = std::sync::atomic::AtomicI32::new(0);
    let cancelled = &cancelled;
    let done = &done;
    // The receiver stays inside the scope. A panicking hook drops it before
    // the cores are joined, so a send fails instead of waiting on a full channel.
    let (mut found, failure, stop_asked) = std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::sync_channel(cores);
        let mut from = -OFFSET_RANGE;
        let end_exclusive = OFFSET_RANGE + 1;
        while from < end_exclusive {
            let to = (from + width).min(end_exclusive);
            let tx = tx.clone();
            let range = from..to;
            scope.spawn(move || {
                let mut hits = Vec::new();
                for offset in range {
                    if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    match candidate_at(read, audio, blocks, offset) {
                        Ok(Some(candidate)) => hits.push(candidate),
                        Ok(None) => {}
                        Err(error) => {
                            cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                            let _ = tx.send(Event::Failed(error));
                            break;
                        }
                    }
                    let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    if tx.send(Event::Checked(n)).is_err() {
                        break;
                    }
                }
                let _ = tx.send(Event::Hits(hits));
            });
            from = to;
        }
        drop(tx);
        let mut found = Vec::new();
        let mut failure = None;
        let mut stop_asked = false;
        let mut seen = 0i32;
        while let Ok(event) = rx.recv() {
            match event {
                Event::Checked(n) => {
                    if n > seen {
                        seen = n;
                        if let Some(progress) = hooks.progress.as_mut() {
                            progress(seen, total);
                        }
                    }
                }
                Event::Hits(hits) => found.extend(hits),
                Event::Failed(error) => {
                    if failure.is_none() {
                        failure = Some(error);
                    }
                    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            if !stop_asked && hooks.stop.as_mut().is_some_and(|stop| stop()) {
                stop_asked = true;
                cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        (found, failure, stop_asked)
    });
    if let Some(error) = failure {
        return Err(error);
    }
    if stop_asked {
        return Err(stopped());
    }
    found.sort_by(|a, b| b.confidence.cmp(&a.confidence).then(a.offset.cmp(&b.offset)));
    Ok(OffsetSearch { disc_id: read.disc_id.clone(), track: read.track, pressings, candidates: found })
}

enum Event {
    Checked(i32),
    Hits(Vec<OffsetCandidate>),
    Failed(DriveError),
}

fn stopped() -> DriveError {
    DriveError::new("The offset measurement was stopped.")
}

fn candidate_at(
    read: &OffsetRead,
    audio: &[u8],
    blocks: &[Block],
    offset: i32,
) -> Result<Option<OffsetCandidate>, DriveError> {
    let piece = piece_at(read, audio, offset)?;
    let (v1, v2) = accuraterip::checksum(piece, false, false).map_err(DriveError::new)?;
    let verdict = accuraterip::verdict(blocks, read.track_index, read.track, v1, v2);
    if !verdict.is_accurate() {
        return Ok(None);
    }
    Ok(Some(OffsetCandidate { offset, confidence: verdict.confidence(), track: read.track }))
}

fn piece_at<'a>(read: &OffsetRead, audio: &'a [u8], offset: i32) -> Result<&'a [u8], DriveError> {
    let start = read
        .track_start
        .checked_add(i64::from(offset) * 4)
        .ok_or_else(|| DriveError::new("The offset window does not fit."))?;
    let end = start.checked_add(read.track_bytes).ok_or_else(|| DriveError::new("The offset window does not fit."))?;
    let audio_len = i64::try_from(audio.len()).map_err(|_| DriveError::new("The read does not fit."))?;
    if start < 0 || end > audio_len {
        return Err(DriveError::new("The read is shorter than the track."));
    }
    let start = usize::try_from(start).map_err(|_| DriveError::new("The offset window does not fit."))?;
    let end = usize::try_from(end).map_err(|_| DriveError::new("The offset window does not fit."))?;
    Ok(&audio[start..end])
}

#[cfg(test)]
mod tests {
    use super::{
        MeasureHooks, OFFSET_RANGE, OffsetCandidate, OffsetSearch, measure_offset, offset_key, offset_read,
        read_offset, write_offset,
    };
    use crate::accuraterip::{Block, Entry};
    use crate::toc::{Toc, TocTrack};

    #[test]
    fn spacing_in_the_model_does_not_change_the_key() {
        assert_eq!(offset_key("PIONEER ", "BD-RW   BDR-209D", "1.10"), offset_key("PIONEER", "BD-RW BDR-209D", "1.10"));
    }

    #[test]
    fn an_offset_is_read_back_for_the_same_firmware() {
        let path = std::env::temp_dir().join(format!("deadwax-offsets-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, "{\"PIONEER BD-RW   BDR-209D 1.10\": 667, \"ASUS DRW-24D5MT 1.00\": 6}\n").unwrap();
        assert_eq!(read_offset("PIONEER", "BD-RW BDR-209D", "1.10", &path), Some(667));
        assert_eq!(read_offset("ASUS", "DRW-24D5MT", "1.00", &path), Some(6));
        assert_eq!(read_offset("PIONEER", "BD-RW BDR-209D", "1.00", &path), None);
        assert_eq!(
            read_offset("PIONEER", "BD-RW BDR-209D", "1.10", std::path::Path::new("/no/such/drives.json")),
            None
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_offset_is_written_without_dropping_another_drive() {
        let path = std::env::temp_dir().join(format!("deadwax-offsets-write-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        write_offset("PIONEER", "BD-RW BDR-209D", "1.10", 48, &path).unwrap();
        write_offset("ASUS", "DRW-24D5MT", "1.00", 6, &path).unwrap();
        assert_eq!(read_offset("PIONEER", "BD-RW BDR-209D", "1.10", &path), Some(48));
        assert_eq!(read_offset("ASUS", "DRW-24D5MT", "1.00", &path), Some(6));
        write_offset("PIONEER", "BD-RW   BDR-209D", "1.10", 12, &path).unwrap();
        assert_eq!(read_offset("PIONEER", "BD-RW BDR-209D", "1.10", &path), Some(12));
        assert_eq!(read_offset("ASUS", "DRW-24D5MT", "1.00", &path), Some(6));
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("PIONEER").count(), 1, "{text}");
        let _ = std::fs::remove_file(&path);
    }

    fn disc(tracks: &[(i32, bool)], leadout: i32) -> Toc {
        let tracks = tracks
            .iter()
            .enumerate()
            .map(|(i, (start, audio))| TocTrack { number: i as i32 + 1, start_lsn: *start, is_audio: *audio })
            .collect();
        Toc::new(tracks, leadout).unwrap()
    }

    fn pressing(tracks: usize, index: usize, crc: u32, confidence: u8) -> Block {
        let mut entries = vec![Entry { confidence: 0, crc: 0, frame450_crc: 0 }; tracks];
        entries[index] = Entry { confidence, crc, frame450_crc: 0 };
        Block { track_count: tracks as u8, id1: 1, id2: 2, cddb: 3, tracks: entries }
    }

    #[test]
    fn two_audio_tracks_are_not_enough_to_measure() {
        let toc = disc(&[(0, true), (100, true)], 200);
        let err = offset_read(&toc).unwrap_err();
        assert!(err.to_string().contains("at least three audio tracks"));
        let with_data = disc(&[(0, true), (100, true), (180, false)], 400);
        assert!(offset_read(&with_data).is_err());
    }

    #[test]
    fn the_shortest_middle_track_is_read_with_room_to_slide() {
        // Lengths 100, 40, 80, 30, 90. The inner tracks are 40, 80 and 30,
        // so the read is track 4. Five sectors of margin cover the range.
        let toc = disc(&[(0, true), (100, true), (140, true), (220, true), (250, true)], 340);
        let read = offset_read(&toc).unwrap();
        assert_eq!(read.track, 4);
        assert_eq!(read.track_index, 3);
        assert_eq!(read.disc_id, crate::disc_id::musicbrainz(&toc));
        assert_eq!(read.first_sector, 220 - 5);
        assert_eq!(read.end_sector, 250 + 5);
        assert_eq!(read.readable_start, 215);
        assert_eq!(read.readable_end, 255);
        assert_eq!(read.track_start, 5 * 2352);
        assert_eq!(read.track_bytes, 30 * 2352);
        assert_eq!(OFFSET_RANGE, 2000);
    }

    #[test]
    fn the_earlier_middle_track_is_kept_when_lengths_match() {
        let toc = disc(&[(0, true), (50, true), (100, true), (150, true)], 200);
        let read = offset_read(&toc).unwrap();
        assert_eq!(read.track, 2);
        assert_eq!(read.track_index, 1);
    }

    #[test]
    fn a_data_track_between_the_audio_is_left_out_of_the_choice() {
        // Audio tracks are 1, 2, 4 and 5. The inner ones are track 2 (30
        // sectors) and track 4 (200). The short one is track 2, at audio index 1.
        let toc = disc(&[(0, true), (100, true), (130, false), (200, true), (400, true)], 500);
        let read = offset_read(&toc).unwrap();
        assert_eq!(read.track, 2);
        assert_eq!(read.track_index, 1);
        assert_eq!(read.track_bytes, 30 * 2352);
    }

    #[test]
    fn the_margin_stops_at_the_audio_and_before_the_disc() {
        let toc = disc(&[(0, true), (3, true), (103, true)], 106);
        let read = offset_read(&toc).unwrap();
        assert_eq!(read.track, 2);
        assert_eq!(read.first_sector, 3 - 5);
        assert_eq!(read.readable_start, 0);
        assert_eq!(read.end_sector, 103 + 5);
        assert_eq!(read.readable_end, 106);
        assert_eq!(read.track_start, 5 * 2352);
    }

    fn framed(read: &super::OffsetRead, word: u32) -> Vec<u8> {
        let sectors = (read.end_sector - read.first_sector) as usize;
        let mut audio = vec![0u8; sectors * 2352];
        for frame in audio.as_chunks_mut::<4>().0 {
            frame.copy_from_slice(&word.to_le_bytes());
        }
        audio
    }

    fn varied(read: &super::OffsetRead) -> Vec<u8> {
        let sectors = (read.end_sector - read.first_sector) as usize;
        let mut audio = vec![0u8; sectors * 2352];
        for (i, frame) in audio.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            frame.copy_from_slice(&(i as u32).wrapping_mul(0x9E37_79B9).to_le_bytes());
        }
        audio
    }

    fn checksum_at(read: &super::OffsetRead, audio: &[u8], offset: i32) -> (u32, u32) {
        let start = (read.track_start + i64::from(offset) * 4) as usize;
        let end = start + read.track_bytes as usize;
        crate::accuraterip::checksum(&audio[start..end], false, false).unwrap()
    }

    #[test]
    fn every_offset_in_the_range_is_taken_from_the_one_read() {
        let toc = disc(&[(0, true), (100, true), (140, true), (220, true)], 300);
        let read = offset_read(&toc).unwrap();
        let audio = vec![0u8; (read.end_sector - read.first_sector) as usize * 2352];
        let blocks = [pressing(3, read.track_index, 1, 5)];
        let search = measure_offset(&read, &audio, &blocks, &mut MeasureHooks::default()).unwrap();
        assert!(search.candidates.is_empty());
        assert_eq!(search.pressings, 1);
        assert_eq!(search.track, read.track);
        assert_eq!(search.disc_id, read.disc_id);
        assert!(search.best().is_none());
    }

    #[test]
    fn the_same_confidence_keeps_the_offsets_in_order() {
        // One repeated frame: every slide has the same samples, so every
        // offset matches, and the lower offset comes first.
        let toc = disc(&[(0, true), (20, true), (40, true)], 80);
        let read = offset_read(&toc).unwrap();
        let audio = framed(&read, 0x0102_0304);
        let (_, v2) = checksum_at(&read, &audio, 0);
        let search =
            measure_offset(&read, &audio, &[pressing(3, read.track_index, v2, 7)], &mut MeasureHooks::default())
                .unwrap();
        let span = (OFFSET_RANGE * 2 + 1) as usize;
        assert_eq!(search.candidates.len(), span);
        assert_eq!(search.candidates[0].offset, -OFFSET_RANGE);
        assert_eq!(search.candidates[span - 1].offset, OFFSET_RANGE);
        assert!(search.candidates.windows(2).all(|pair| pair[0].offset < pair[1].offset));
        assert!(search.candidates.iter().all(|c| c.confidence == 7 && c.track == read.track));
        assert!(search.best().is_none());
    }

    #[test]
    fn the_offset_a_pressing_agrees_with_is_the_one_kept() {
        let toc = disc(&[(0, true), (100, true), (150, true), (250, true)], 400);
        let read = offset_read(&toc).unwrap();
        let audio = varied(&read);
        let (v1, v2) = checksum_at(&read, &audio, 12);
        let (_, other) = checksum_at(&read, &audio, -40);
        let crcs = [(v1, 9i32), (v2, 40), (other, 3)];
        let blocks = [
            pressing(3, read.track_index, v1, 9),
            pressing(3, read.track_index, v2, 40),
            pressing(3, read.track_index, other, 3),
        ];
        let mut expect = Vec::new();
        for offset in -OFFSET_RANGE..=OFFSET_RANGE {
            let (a, b) = checksum_at(&read, &audio, offset);
            let confidence = crcs.iter().filter(|(crc, _)| a == *crc || b == *crc).map(|(_, c)| *c).max().unwrap_or(0);
            if confidence > 0 {
                expect.push(OffsetCandidate { offset, confidence, track: read.track });
            }
        }
        expect.sort_by(|a, b| b.confidence.cmp(&a.confidence).then(a.offset.cmp(&b.offset)));
        let search = measure_offset(&read, &audio, &blocks, &mut MeasureHooks::default()).unwrap();
        assert_eq!(search.pressings, 3);
        assert_eq!(search.candidates, expect);
        assert!(expect.iter().any(|c| c.offset == 12 && c.confidence == 40));
        assert!(expect.iter().any(|c| c.offset == -40 && c.confidence >= 3));
    }

    #[test]
    fn another_disc_keeps_the_offsets_both_allow() {
        let search = OffsetSearch {
            disc_id: "this".into(),
            track: 4,
            pressings: 3,
            candidates: vec![
                OffsetCandidate { offset: 12, confidence: 40, track: 4 },
                OffsetCandidate { offset: -40, confidence: 3, track: 4 },
            ],
        };
        assert!(search.best().is_none());
        let other = OffsetSearch {
            disc_id: "other".into(),
            track: 2,
            pressings: 1,
            candidates: vec![OffsetCandidate { offset: 12, confidence: 99, track: 2 }],
        };
        let both = search.intersect(&other);
        assert_eq!(both.best(), Some(OffsetCandidate { offset: 12, confidence: 40, track: 4 }));
        assert_eq!(both.disc_id, "this");
        assert_eq!(both.pressings, 3);
        assert!(search.intersect(&OffsetSearch { candidates: Vec::new(), ..other }).best().is_none());
    }

    #[test]
    fn an_empty_database_cannot_measure_an_offset() {
        let toc = disc(&[(0, true), (10, true), (20, true)], 30);
        let read = offset_read(&toc).unwrap();
        let err = measure_offset(&read, &[], &[], &mut MeasureHooks::default()).unwrap_err();
        assert!(err.to_string().contains("does not know this disc"));
    }

    #[test]
    fn a_short_read_is_refused() {
        let toc = disc(&[(0, true), (10, true), (20, true)], 40);
        let read = offset_read(&toc).unwrap();
        let blocks = [pressing(3, 1, 1, 1)];
        let err = measure_offset(&read, &[0u8; 64], &blocks, &mut MeasureHooks::default()).unwrap_err();
        assert!(err.to_string().contains("shorter than the track"));
    }

    /// One sector in the middle. The whole range still has to be checked,
    /// and the read is small enough that the check is quick.
    fn short_window() -> (super::OffsetRead, Vec<u8>) {
        let toc = disc(&[(0, true), (1, true), (2, true)], 3);
        let read = offset_read(&toc).unwrap();
        let sectors = (read.end_sector - read.first_sector) as usize;
        (read, vec![0u8; sectors * 2352])
    }

    #[test]
    fn progress_counts_up_to_every_offset() {
        let (read, audio) = short_window();
        let total = OFFSET_RANGE * 2 + 1;
        let mut seen = Vec::new();
        let mut progress = |done: i32, of: i32| seen.push((done, of));
        let mut hooks = MeasureHooks { progress: Some(&mut progress), ..MeasureHooks::default() };
        let search = measure_offset(&read, &audio, &[pressing(3, read.track_index, 1, 5)], &mut hooks).unwrap();
        assert!(search.candidates.is_empty());
        assert!(!seen.is_empty());
        assert!(seen.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(seen.iter().all(|(done, of)| *of == total && *done > 0 && *done <= total));
        assert_eq!(seen.last().map(|pair| pair.0), Some(total));
    }

    #[test]
    fn a_stop_before_the_measurement_keeps_no_offset() {
        let (read, audio) = short_window();
        let mut progress = |_: i32, _: i32| panic!("an offset was checked");
        let mut stop = || true;
        let mut hooks = MeasureHooks { progress: Some(&mut progress), stop: Some(&mut stop) };
        let err = measure_offset(&read, &audio, &[pressing(3, read.track_index, 1, 1)], &mut hooks).unwrap_err();
        assert!(err.to_string().contains("stopped"), "{err}");
    }

    #[test]
    fn a_stop_while_offsets_are_checked_keeps_no_offset() {
        let (read, audio) = short_window();
        let calls = std::cell::Cell::new(0i32);
        let mut progress = |done: i32, total: i32| {
            assert!(done > 0 && done <= total);
            calls.set(calls.get() + 1);
        };
        let mut stop = || calls.get() > 0;
        let mut hooks = MeasureHooks { progress: Some(&mut progress), stop: Some(&mut stop) };
        let err = measure_offset(&read, &audio, &[pressing(3, read.track_index, 1, 1)], &mut hooks).unwrap_err();
        assert!(err.to_string().contains("stopped"), "{err}");
        assert!(calls.get() > 0);
    }

    #[test]
    fn a_panicking_hook_fails_instead_of_hanging() {
        let (read, audio) = short_window();
        let mut progress = |_: i32, _: i32| panic!("the progress hook failed");
        let mut hooks = MeasureHooks { progress: Some(&mut progress), ..MeasureHooks::default() };
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = measure_offset(&read, &audio, &[pressing(3, read.track_index, 1, 1)], &mut hooks);
        }));
        assert!(panicked.is_err());
    }
}
