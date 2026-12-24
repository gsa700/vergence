//! One secure pass over a track.
//!
//! Sectors are read 24 at a time with the drive's C2 flags. A run that
//! returns whole, with no C2 bit set, is clean. A run that fails is not
//! damage by itself: a drive can end READ CD at a track start, so each sector
//! of that run is read once on its own, and only a sector that then fails or
//! carries C2 flags is damaged.
//!
//! A damaged sector is read again after a read 3,000 sectors away, so the
//! next bytes come from the disc and not from the drive's cache. It is
//! recovered when two reads with no C2 bit agree. It is skipped after five
//! reads, or sooner when three flagged reads in a row come back the same:
//! the drive is repeating one guess, and another read will not do better.
//! The audio kept is the read with the fewest C2 bits, or zeros when nothing
//! came back.
//!
//! The pass has the audio's own playing time plus a minute. After that, a
//! damaged sector gets one read, so a bad patch cannot hold the drive. While
//! a sector is being retried the drive is asked for 4x, then put back to the
//! speed it was given, even when the damage is the last sector and even when
//! the pass is stopped between commands: this drive keeps a speed until the
//! disc is changed. A command already sent is left to finish.
//!
//! Whether the drive gives C2 flags stays with the open drive. A C2 read the
//! drive refuses means it has none, and that answer is kept. Any other failed
//! C2 read leaves the question open, and the plain audio read in its place is
//! not treated as clean. After that has happened at several different places,
//! the drive is taken to have no C2. A later pass uses the answer.

use std::cell::Cell;
use std::time::Instant;

use crate::hash::{Crc32, crc32};
use crate::toc::{Toc, TocTrack};

use super::DriveError;

pub const SECTOR_BYTES: usize = 2352;
pub const C2_BYTES: usize = 294;
pub const RUN_SECTORS: i32 = 24;
pub const CACHE_DEFEAT_DISTANCE: i32 = 3_000;
pub const MAX_TRIES: i32 = 5;
pub const RETRY_SPEED: i32 = 4;
pub const DEFAULT_MAX_RETRIES: i32 = 20;

/// Places where a C2 read fails for some reason other than a refusal, and the
/// plain read works, before the open drive is taken to have no C2. One damaged
/// stretch is not enough. A drive that fails every C2 read stops being asked.
const C2_MISS_PLACES: u8 = 8;

/// What the open drive has said about C2, and how many places have failed a
/// C2 read without refusing it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct C2Memory {
    answer: Option<bool>,
    misses: u8,
    last_miss_at: Option<i32>,
}

impl C2Memory {
    fn answer(self) -> Option<bool> {
        self.answer
    }
}

/// Why one audio read did not come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioMiss {
    /// CHECK CONDITION, sense key 5. The drive cannot do this read.
    Refused,
    /// Anything else: the disc, the link, or a short transfer.
    Failed,
}

const SECTOR_WORDS: i64 = (SECTOR_BYTES / 2) as i64;

/// How one sector read, worst event wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SectorState {
    NotRead = 0,
    Clean,
    Recovered,
    Skipped,
}

/// What a sector did, numbered as paranoia's callback (`paranoia_cb_mode_t`).
/// A column this pass does not emit keeps its number, and its count stays zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParanoiaEvent {
    Read = 0,
    Scratch = 4,
    Repair = 5,
    Skip = 6,
    FixupDropped = 10,
    FixupDuped = 11,
    ReadError = 12,
}

/// A damaged sector being read again. `result` is set once the sector is decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryStatus {
    pub sector: i32,
    pub attempt: i32,
    pub tries: i32,
    pub damaged: i32,
    pub result: Option<SectorState>,
}

/// Counts of what the pass reported, and the state of every sector in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadReport {
    events: [i32; 16],
    pub first_sector: i32,
    pub sectors: Vec<SectorState>,
    pub elapsed: std::time::Duration,
    /// Whether the drive returned C2 flags. None when no read succeeded.
    pub c2: Option<bool>,
    /// The CRC of the track cut from this window, taken as it was read, so
    /// the next track need not wait for it. None for a part of a track.
    pub track_crc: Option<u32>,
}

impl ReadReport {
    fn new(first_sector: i32, sectors: i32) -> Self {
        let n = usize::try_from(sectors).unwrap_or(0);
        Self {
            events: [0; 16],
            first_sector,
            sectors: vec![SectorState::NotRead; n],
            elapsed: std::time::Duration::ZERO,
            c2: None,
            track_crc: None,
        }
    }

    pub fn skips(&self) -> i32 {
        self.event(ParanoiaEvent::Skip)
    }

    pub fn read_errors(&self) -> i32 {
        self.event(ParanoiaEvent::ReadError)
    }

    /// The state of the sector holding `byte_in_track` of a track cut from
    /// this window. `track_start_in_window` is the track's first byte inside
    /// the window. A byte past the last sector uses that sector's state.
    pub fn sector_state(&self, track_start_in_window: i32, byte_in_track: usize) -> SectorState {
        let Some(last) = self.sectors.len().checked_sub(1) else {
            return SectorState::NotRead;
        };
        let start = usize::try_from(track_start_in_window).unwrap_or(0);
        let index = start.saturating_add(byte_in_track) / SECTOR_BYTES;
        self.sectors[index.min(last)]
    }

    pub fn repairs(&self) -> i32 {
        self.event(ParanoiaEvent::Scratch)
            + self.event(ParanoiaEvent::Repair)
            + self.event(ParanoiaEvent::FixupDropped)
            + self.event(ParanoiaEvent::FixupDuped)
    }

    /// A pass that already finished, for a source that read the track elsewhere.
    /// `skipped` and `repaired` are the counts a log prints.
    pub fn finished(
        first_sector: i32,
        sectors: Vec<SectorState>,
        skipped: i32,
        repaired: i32,
        elapsed: std::time::Duration,
        c2: Option<bool>,
    ) -> Self {
        let mut events = [0; 16];
        events[ParanoiaEvent::Skip as usize] = skipped;
        events[ParanoiaEvent::Repair as usize] = repaired;
        Self { events, first_sector, sectors, elapsed, c2, track_crc: None }
    }

    fn event(&self, event: ParanoiaEvent) -> i32 {
        self.events[event as usize]
    }

    fn record(&mut self, event: ParanoiaEvent, word: i64, damaged: &mut Option<&mut dyn FnMut(i32, SectorState)>) {
        self.events[event as usize] += 1;
        let state = match event {
            ParanoiaEvent::Skip => SectorState::Skipped,
            ParanoiaEvent::ReadError
            | ParanoiaEvent::Scratch
            | ParanoiaEvent::Repair
            | ParanoiaEvent::FixupDropped
            | ParanoiaEvent::FixupDuped => SectorState::Recovered,
            ParanoiaEvent::Read => SectorState::Clean,
        };
        let Some(index) = usize::try_from(word / SECTOR_WORDS - i64::from(self.first_sector)).ok() else {
            return;
        };
        if index < self.sectors.len() && state > self.sectors[index] {
            self.sectors[index] = state;
            if state >= SectorState::Recovered
                && let Some(hook) = damaged.as_mut()
            {
                hook(self.first_sector + index as i32, state);
            }
        }
    }
}

/// Optional news from a pass. Every hook is called on the reading thread.
///
/// `stop` is polled between commands. Returning true ends the pass and the
/// drive is put back to its speed. The command already sent is left to
/// finish: stopping it is what upsets the link.
#[derive(Default)]
pub struct ReadHooks<'a> {
    pub progress: Option<&'a mut dyn FnMut(i32, i32)>,
    pub damaged: Option<&'a mut dyn FnMut(i32, SectorState)>,
    pub retrying: Option<&'a mut dyn FnMut(RetryStatus)>,
    pub stop: Option<&'a mut dyn FnMut() -> bool>,
}

fn stop_requested(hooks: &mut ReadHooks<'_>) -> Result<(), DriveError> {
    if let Some(stop) = hooks.stop.as_mut()
        && stop()
    {
        return Err(DriveError::new("The read was stopped."));
    }
    Ok(())
}

/// Which sectors hold one track once the drive's sample offset is applied.
///
/// A positive offset hands back audio early, so the track is read from a
/// later sample. That sample is not the start of a sector, so the pass reads
/// one sector more than the track and cuts the track out. Samples before the
/// disc, or past the end of the audio, are not read and stay zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadWindow {
    pub first_sector: i32,
    pub end_sector: i32,
    pub readable_start: i32,
    pub readable_end: i32,
    pub track_start_in_window: i32,
    pub track_bytes: i32,
}

impl ReadWindow {
    pub fn for_track(toc: &Toc, track: &TocTrack, offset_samples: i32) -> Result<Self, DriveError> {
        let Some(end_lsn) = toc.end_lsn(track.number) else {
            return Err(DriveError::new(format!("Track {} has no end.", track.number)));
        };
        let offset_bytes = i64::from(offset_samples) * 4;
        let first_byte = i64::from(track.start_lsn) * SECTOR_BYTES as i64 + offset_bytes;
        let end_byte = i64::from(end_lsn) * SECTOR_BYTES as i64 + offset_bytes;
        let first_sector = i32::try_from(first_byte.div_euclid(SECTOR_BYTES as i64))
            .map_err(|_| DriveError::new("The read window does not fit."))?;
        let end_sector = ceil_sector(end_byte)?;
        let readable_start = first_sector.max(0);
        let readable_end = end_sector.min(toc.audio_leadout_lsn()).max(readable_start);
        let track_bytes =
            i32::try_from(end_byte - first_byte).map_err(|_| DriveError::new("The track does not fit."))?;
        Ok(Self {
            first_sector,
            end_sector,
            readable_start,
            readable_end,
            track_start_in_window: first_byte.rem_euclid(SECTOR_BYTES as i64) as i32,
            track_bytes,
        })
    }

    /// The sectors that hold bytes `[from_byte, to_byte)` of the track.
    pub fn part(&self, from_byte: i32, to_byte: i32) -> Result<Self, DriveError> {
        if from_byte < 0 || to_byte > self.track_bytes || from_byte >= to_byte {
            return Err(DriveError::new("The part is outside the track."));
        }
        let sector = SECTOR_BYTES as i32;
        let first = self.first_sector + (self.track_start_in_window + from_byte).div_euclid(sector);
        let end = self.first_sector + (self.track_start_in_window + to_byte + sector - 1).div_euclid(sector);
        let readable_start = first.clamp(self.readable_start, self.readable_end);
        let readable_end = end.clamp(readable_start, self.readable_end);
        Ok(Self {
            first_sector: first,
            end_sector: end,
            readable_start,
            readable_end,
            track_start_in_window: self.track_start_in_window + from_byte - (first - self.first_sector) * sector,
            track_bytes: to_byte - from_byte,
        })
    }
}

/// What a secure pass asks of a drive.
pub(crate) trait AudioSource {
    /// `Err(AudioMiss::Refused)` is a drive that cannot do this read.
    /// `Err(AudioMiss::Failed)` is any other miss, and the next read asks again.
    fn read_audio(&mut self, lsn: i32, count: i32, c2: bool) -> Result<Vec<u8>, AudioMiss>;
    fn audio_end(&self) -> i32;
    fn set_speed(&mut self, multiple: Option<i32>) -> bool;
}

/// One run's bytes. `c2` says whether those bytes carry flag bytes, which is
/// fixed when the run is read. A later answer must not change how they are read.
struct Audio {
    bytes: Vec<u8>,
    c2: bool,
    /// Plain audio, read while the drive's answer was still open.
    suspect: bool,
}

/// One pass. `c2` is what this open drive has said. A refusal settles it.
/// Any other failed C2 read does not. The pass also remembers a slowdown for
/// a damaged stretch, until it puts the speed back.
pub(crate) struct PassReader<'a, S> {
    source: S,
    normal_speed: Option<i32>,
    slowed: bool,
    c2: &'a Cell<C2Memory>,
    /// The window's bytes that are the track, when its CRC is wanted.
    track: Option<(usize, usize)>,
}

impl<'a, S: AudioSource> PassReader<'a, S> {
    /// `normal_speed` is what a damaged stretch returns to. None lifts the
    /// limit. A clean read sends no speed command.
    pub(crate) fn new(source: S, normal_speed: Option<i32>, c2: &'a Cell<C2Memory>) -> Self {
        Self { source, normal_speed, slowed: false, c2, track: None }
    }

    /// `[first_sector, end_sector)` comes back as bytes. Only
    /// `[readable_start, readable_end)` is read; the rest stays zero.
    /// The speed is put back on the way out, including when the pass stops
    /// between commands.
    pub(crate) fn read_sectors(
        &mut self,
        first_sector: i32,
        end_sector: i32,
        readable_start: i32,
        readable_end: i32,
        max_retries: i32,
        hooks: &mut ReadHooks<'_>,
    ) -> Result<(Vec<u8>, ReadReport), DriveError> {
        let outcome =
            self.read_sectors_inner(first_sector, end_sector, readable_start, readable_end, max_retries, hooks);
        if outcome.is_err() {
            self.restore_speed();
        }
        outcome
    }

    fn read_sectors_inner(
        &mut self,
        first_sector: i32,
        end_sector: i32,
        readable_start: i32,
        readable_end: i32,
        max_retries: i32,
        hooks: &mut ReadHooks<'_>,
    ) -> Result<(Vec<u8>, ReadReport), DriveError> {
        let count = end_sector
            .checked_sub(first_sector)
            .filter(|n| *n >= 0)
            .ok_or_else(|| DriveError::new("The read window is empty."))?;
        let bytes = usize::try_from(count)
            .ok()
            .and_then(|n| n.checked_mul(SECTOR_BYTES))
            .ok_or_else(|| DriveError::new("The read window does not fit."))?;
        let mut window = vec![0u8; bytes];
        let mut report = ReadReport::new(first_sector, count);
        let started = Instant::now();
        let play = f64::from((readable_end - readable_start).max(0)) / f64::from(Toc::SECTORS_PER_SECOND);
        let budget = std::time::Duration::from_secs_f64(play + 60.0);
        let tries = max_retries.clamp(1, MAX_TRIES);
        let mut damaged_so_far = 0;
        let mut crc =
            self.track.filter(|(from, to)| from <= to && *to <= bytes).map(|(from, to)| (Crc32::new(), from, to));

        let mut at = readable_start;
        while at < readable_end {
            stop_requested(hooks)?;
            let n = (readable_end - at).min(RUN_SECTORS);
            let run = self.read_run(at, n);
            for i in 0..n {
                let sector = at + i;
                let dest = sector_offset(sector, first_sector)?;
                if let Some(audio) = run.as_ref()
                    && trusted(audio, i)
                {
                    copy_audio(&audio.bytes, i, stride(audio.c2), &mut window[dest..])?;
                    report.record(ParanoiaEvent::Read, word(sector), &mut hooks.damaged);
                    continue;
                }
                // A failed run, or a plain run taken while C2 is still unknown,
                // is read sector by sector. The next read asks again.
                if run.as_ref().is_none_or(|audio| audio.suspect) {
                    stop_requested(hooks)?;
                    if let Some(single) = self.read_run(sector, 1)
                        && trusted(&single, 0)
                    {
                        copy_audio(&single.bytes, 0, stride(single.c2), &mut window[dest..])?;
                        report.record(ParanoiaEvent::Read, word(sector), &mut hooks.damaged);
                        continue;
                    }
                }
                report.record(ParanoiaEvent::ReadError, word(sector), &mut hooks.damaged);
                damaged_so_far += 1;
                let n2 = if started.elapsed() < budget { tries } else { 1 };
                stop_requested(hooks)?;
                if n2 > 1 && !self.slowed && self.normal_speed.is_none_or(|speed| speed > RETRY_SPEED) {
                    self.slowed = self.source.set_speed(Some(RETRY_SPEED));
                }
                let mut used = 0;
                let (audio, recovered) = self.secure(sector, n2, &mut used, damaged_so_far, hooks)?;
                window[dest..dest + SECTOR_BYTES].copy_from_slice(&audio);
                let event = if recovered { ParanoiaEvent::Repair } else { ParanoiaEvent::Skip };
                report.record(event, word(sector), &mut hooks.damaged);
                if let Some(hook) = hooks.retrying.as_mut() {
                    hook(RetryStatus {
                        sector,
                        attempt: used,
                        tries: n2,
                        damaged: damaged_so_far,
                        result: Some(if recovered { SectorState::Recovered } else { SectorState::Skipped }),
                    });
                }
            }
            if self.slowed && run.as_ref().is_some_and(|audio| (0..n).all(|i| trusted(audio, i))) {
                stop_requested(hooks)?;
                self.slowed = !self.source.set_speed(self.normal_speed);
            }
            // Every sector up to here is decided and will not change.
            if let Some((sum, next, to)) = crc.as_mut() {
                let decided = sector_offset(at + n, first_sector)?.min(*to);
                if decided > *next {
                    sum.add(&window[*next..decided]);
                    *next = decided;
                }
            }
            if let Some(progress) = hooks.progress.as_mut() {
                progress(at + n - readable_start, readable_end - readable_start);
            }
            at += n;
        }
        self.restore_speed();
        report.elapsed = started.elapsed();
        report.c2 = self.c2.get().answer();
        // Past the end of the audio nothing is read, and the zeros count.
        report.track_crc = crc.map(|(mut sum, next, to)| {
            sum.add(&window[next..to]);
            sum.value()
        });
        Ok((window, report))
    }

    pub(crate) fn restore_speed(&mut self) {
        if self.slowed {
            self.slowed = !self.source.set_speed(self.normal_speed);
        }
    }

    /// One run. A refusal is the only failure that means the drive has no C2.
    /// Any other failed C2 read leaves the answer open. The plain bytes that
    /// stand in are marked suspect, and they do not carry flag bytes.
    fn read_run(&mut self, lsn: i32, count: i32) -> Option<Audio> {
        match self.c2.get().answer() {
            Some(known) => self.taken(lsn, count, known, false),
            None => self.probe(lsn, count),
        }
    }

    fn taken(&mut self, lsn: i32, count: i32, c2: bool, suspect: bool) -> Option<Audio> {
        let bytes = self.source.read_audio(lsn, count, c2).ok()?;
        Some(Audio { bytes, c2, suspect })
    }

    fn probe(&mut self, lsn: i32, count: i32) -> Option<Audio> {
        match self.source.read_audio(lsn, count, true) {
            Ok(bytes) => {
                self.remember(Some(true));
                Some(Audio { bytes, c2: true, suspect: false })
            }
            Err(AudioMiss::Refused) => {
                let bytes = self.source.read_audio(lsn, count, false).ok()?;
                self.remember(Some(false));
                Some(Audio { bytes, c2: false, suspect: false })
            }
            Err(AudioMiss::Failed) => {
                let bytes = self.source.read_audio(lsn, count, false).ok()?;
                self.note_plain_miss(lsn);
                Some(Audio { bytes, c2: false, suspect: true })
            }
        }
    }

    fn remember(&mut self, answer: Option<bool>) {
        let mut memory = self.c2.get();
        memory.answer = answer;
        self.c2.set(memory);
    }

    /// One more place where C2 failed and the plain read worked. The same
    /// sector retried does not count again. At [`C2_MISS_PLACES`] the drive
    /// is taken to have no C2 for the rest of the time it is open.
    fn note_plain_miss(&mut self, lsn: i32) {
        let mut memory = self.c2.get();
        if memory.answer.is_some() || memory.last_miss_at == Some(lsn) {
            return;
        }
        memory.last_miss_at = Some(lsn);
        memory.misses = memory.misses.saturating_add(1);
        if memory.misses >= C2_MISS_PLACES {
            memory.answer = Some(false);
        }
        self.c2.set(memory);
    }

    fn secure(
        &mut self,
        sector: i32,
        tries: i32,
        used: &mut i32,
        damaged_so_far: i32,
        hooks: &mut ReadHooks<'_>,
    ) -> Result<(Vec<u8>, bool), DriveError> {
        let mut last_clean: Option<Vec<u8>> = None;
        let mut best: Option<Vec<u8>> = None;
        let mut last_flagged: Option<Vec<u8>> = None;
        let mut same_guess = 0;
        let mut best_flags = i32::MAX;
        let tries = tries.max(1);
        for attempt in 0..tries {
            stop_requested(hooks)?;
            let attempt_n = attempt + 1;
            *used = attempt_n;
            if let Some(hook) = hooks.retrying.as_mut() {
                hook(RetryStatus { sector, attempt: attempt_n, tries, damaged: damaged_so_far, result: None });
            }
            self.defeat_cache(sector);
            let Some(read) = self.read_run(sector, 1) else { continue };
            let step = stride(read.c2);
            let audio = match audio_bytes(&read.bytes, 0, step) {
                Some(bytes) => bytes.to_vec(),
                None => continue,
            };
            // A plain read while the answer is open is not a clean sector.
            let flags = if read.suspect {
                1
            } else if read.c2 {
                c2_count(&read.bytes, 0, step)
            } else {
                0
            };
            if flags == 0 {
                if last_clean.as_ref().is_some_and(|prev| prev == &audio) {
                    return Ok((audio, true));
                }
                if !read.c2 {
                    return Ok((audio, true));
                }
                last_clean = Some(audio.clone());
            }
            if flags < best_flags {
                best = Some(audio.clone());
                best_flags = flags;
            }
            if flags > 0 {
                same_guess = if last_flagged.as_ref().is_some_and(|prev| prev == &audio) { same_guess + 1 } else { 1 };
                if same_guess == 3 {
                    break;
                }
                last_flagged = Some(audio);
            }
        }
        Ok((best.unwrap_or_else(|| vec![0u8; SECTOR_BYTES]), false))
    }

    fn defeat_cache(&mut self, sector: i32) {
        let ahead = sector + CACHE_DEFEAT_DISTANCE;
        let away = if ahead < self.source.audio_end() { ahead } else { (sector - CACHE_DEFEAT_DISTANCE).max(0) };
        let _ = self.source.read_audio(away, 1, false);
    }
}

fn stride(c2: bool) -> usize {
    SECTOR_BYTES + if c2 { C2_BYTES } else { 0 }
}

/// A sector from a run that is safe to keep. Suspect bytes are not, and
/// neither is a sector whose own flag bytes are set.
fn trusted(audio: &Audio, index: i32) -> bool {
    !audio.suspect && !flagged(audio, index)
}

fn flagged(audio: &Audio, index: i32) -> bool {
    audio.c2 && c2_bytes(&audio.bytes, index, stride(true)).is_some_and(|flags| flags.iter().any(|&byte| byte != 0))
}

/// One pass over one track. The returned bytes are the track, cut out of the
/// window the offset required.
#[allow(clippy::too_many_arguments)]
pub(crate) fn read_track<S: AudioSource>(
    source: S,
    toc: &Toc,
    number: i32,
    offset_samples: i32,
    max_retries: i32,
    normal_speed: Option<i32>,
    c2: &Cell<C2Memory>,
    hooks: &mut ReadHooks<'_>,
) -> Result<(Vec<u8>, ReadReport), DriveError> {
    let track = toc.track(number).ok_or_else(|| DriveError::new(format!("Track {number} is not on the disc.")))?;
    if !track.is_audio {
        return Err(DriveError::new(format!("Track {number} is data, not audio.")));
    }
    let window = ReadWindow::for_track(toc, track, offset_samples)?;
    let start = usize::try_from(window.track_start_in_window).unwrap_or(usize::MAX);
    let len = usize::try_from(window.track_bytes).unwrap_or(0);
    let end = start.checked_add(len).ok_or_else(|| DriveError::new("The track does not fit."))?;
    let mut pass = PassReader::new(source, normal_speed, c2);
    pass.track = Some((start, end));
    // The caller's audio end bounds the cache-defeating read. A track read
    // passes the audio lead-out, so that read stays in the audio.
    let (mut bytes, report) = pass.read_sectors(
        window.first_sector,
        window.end_sector,
        window.readable_start,
        window.readable_end,
        max_retries,
        hooks,
    )?;
    if end > bytes.len() {
        return Err(DriveError::new("The track runs past the window."));
    }
    // Cut in place: a copy of a long track is a wait before the next one.
    bytes.truncate(end);
    bytes.drain(..start);
    debug_assert_eq!(report.track_crc, Some(crc32(&bytes)));
    Ok((bytes, report))
}

/// The bytes `window` names, read on their own.
///
/// `window` is a [`ReadWindow::part`] of a track: the sectors that hold one
/// edge, not the whole track. The rest of the track stays unread.
pub(crate) fn read_window<S: AudioSource>(
    source: S,
    window: ReadWindow,
    max_retries: i32,
    normal_speed: Option<i32>,
    c2: &Cell<C2Memory>,
    hooks: &mut ReadHooks<'_>,
) -> Result<(Vec<u8>, ReadReport), DriveError> {
    let mut pass = PassReader::new(source, normal_speed, c2);
    let (bytes, report) = pass.read_sectors(
        window.first_sector,
        window.end_sector,
        window.readable_start,
        window.readable_end,
        max_retries,
        hooks,
    )?;
    let start = usize::try_from(window.track_start_in_window).unwrap_or(usize::MAX);
    let len = usize::try_from(window.track_bytes).unwrap_or(0);
    let end = start.checked_add(len).ok_or_else(|| DriveError::new("The part does not fit."))?;
    if end > bytes.len() {
        return Err(DriveError::new("The part runs past the window."));
    }
    Ok((bytes[start..end].to_vec(), report))
}

fn sector_offset(sector: i32, first: i32) -> Result<usize, DriveError> {
    let index = usize::try_from(sector - first).map_err(|_| DriveError::new("The sector is outside the window."))?;
    index.checked_mul(SECTOR_BYTES).ok_or_else(|| DriveError::new("The read window does not fit."))
}

fn copy_audio(run: &[u8], index: i32, stride: usize, dest: &mut [u8]) -> Result<(), DriveError> {
    let audio = audio_bytes(run, index, stride).ok_or_else(|| DriveError::new("The drive returned a short sector."))?;
    dest[..SECTOR_BYTES].copy_from_slice(audio);
    Ok(())
}

fn audio_bytes(run: &[u8], index: i32, stride: usize) -> Option<&[u8]> {
    let start = usize::try_from(index).ok()?.checked_mul(stride)?;
    run.get(start..start + SECTOR_BYTES)
}

fn c2_bytes(run: &[u8], index: i32, stride: usize) -> Option<&[u8]> {
    let start = usize::try_from(index).ok()?.checked_mul(stride)? + SECTOR_BYTES;
    run.get(start..start + C2_BYTES)
}

fn c2_count(run: &[u8], index: i32, stride: usize) -> i32 {
    c2_bytes(run, index, stride).map(|flags| flags.iter().map(|b| b.count_ones() as i32).sum()).unwrap_or(0)
}

fn word(sector: i32) -> i64 {
    i64::from(sector) * SECTOR_WORDS
}

/// The first sector after `byte`, as a ceiling. Signed `div_ceil` is unstable.
/// A positive count uses the unsigned method. A negative one divides toward
/// zero, which is the ceiling when the sector size is positive.
fn ceil_sector(byte: i64) -> Result<i32, DriveError> {
    let unfit = || DriveError::new("The read window does not fit.");
    let sectors = if byte >= 0 {
        i64::try_from((byte as u64).div_ceil(SECTOR_BYTES as u64)).map_err(|_| unfit())?
    } else {
        byte / SECTOR_BYTES as i64
    };
    i32::try_from(sectors).map_err(|_| unfit())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeDrive {
        sectors: i32,
        disc: Vec<u8>,
        c2_supported: bool,
        /// C2 reads fail, and the failure is not a refusal.
        c2_errors: bool,
        /// Sectors where a C2 read fails the way a damaged sector can, while a plain read still returns audio.
        c2_fail: std::collections::HashSet<i32>,
        bad_reads: std::collections::HashMap<i32, i32>,
        silent_reads: std::collections::HashMap<i32, i32>,
        dead: std::collections::HashSet<i32>,
        fails: std::collections::HashSet<i32>,
        cache: Option<(i32, Vec<u8>)>,
        single_reads: std::collections::HashMap<i32, i32>,
        same_guess: bool,
        guess: u8,
        speeds: Vec<Option<i32>>,
        /// Speeds still visible after `read_track` moves the drive.
        speed_log: Option<std::rc::Rc<std::cell::RefCell<Vec<Option<i32>>>>>,
        track_starts: Vec<i32>,
        /// Reads that asked for C2 flags, including one the drive refused.
        c2_asks: i32,
    }

    impl FakeDrive {
        fn new(sectors: i32) -> Self {
            let mut disc = vec![0u8; sectors as usize * SECTOR_BYTES];
            for (i, byte) in disc.iter_mut().enumerate() {
                *byte = (i * 7 + i / SECTOR_BYTES) as u8;
            }
            Self {
                sectors,
                disc,
                c2_supported: true,
                c2_errors: false,
                c2_fail: std::collections::HashSet::new(),
                bad_reads: std::collections::HashMap::new(),
                silent_reads: std::collections::HashMap::new(),
                dead: std::collections::HashSet::new(),
                fails: std::collections::HashSet::new(),
                cache: None,
                single_reads: std::collections::HashMap::new(),
                same_guess: false,
                guess: 0,
                speeds: Vec::new(),
                speed_log: None,
                track_starts: Vec::new(),
                c2_asks: 0,
            }
        }
    }

    impl AudioSource for FakeDrive {
        fn audio_end(&self) -> i32 {
            self.sectors
        }

        fn set_speed(&mut self, multiple: Option<i32>) -> bool {
            self.speeds.push(multiple);
            if let Some(log) = &self.speed_log {
                log.borrow_mut().push(multiple);
            }
            true
        }

        fn read_audio(&mut self, lsn: i32, count: i32, c2: bool) -> Result<Vec<u8>, AudioMiss> {
            if c2 {
                self.c2_asks += 1;
            }
            if count <= 0 || lsn < 0 || i64::from(lsn) + i64::from(count) > i64::from(self.sectors) {
                return Err(AudioMiss::Failed);
            }
            if count == 1 {
                *self.single_reads.entry(lsn).or_insert(0) += 1;
            }
            if c2 && !self.c2_supported {
                return Err(AudioMiss::Refused);
            }
            if c2 && (self.c2_errors || (lsn..lsn + count).any(|sector| self.c2_fail.contains(&sector))) {
                return Err(AudioMiss::Failed);
            }
            if self.track_starts.iter().any(|&boundary| boundary > lsn && boundary < lsn + count) {
                return Err(AudioMiss::Failed);
            }
            let per = SECTOR_BYTES + if c2 { C2_BYTES } else { 0 };
            if let Some((cached, data)) = &self.cache
                && *cached == lsn
                && data.len() == count as usize * per
            {
                return Ok(data.clone());
            }
            let mut out = vec![0u8; count as usize * per];
            for i in 0..count {
                let sector = lsn + i;
                let mut bad = self.dead.contains(&sector);
                if let Some(left) = self.bad_reads.get(&sector).copied()
                    && left > 0
                {
                    bad = true;
                    self.bad_reads.insert(sector, left - 1);
                }
                if bad && self.fails.contains(&sector) {
                    return Err(AudioMiss::Failed);
                }
                let at = i as usize * per;
                out[at..at + SECTOR_BYTES]
                    .copy_from_slice(&self.disc[sector as usize * SECTOR_BYTES..][..SECTOR_BYTES]);
                if !bad
                    && let Some(quiet) = self.silent_reads.get(&sector).copied()
                    && quiet > 0
                {
                    self.silent_reads.insert(sector, quiet - 1);
                    out[at + 200] ^= 0x55;
                }
                if bad {
                    if self.dead.contains(&sector) && !self.same_guess {
                        self.guess = self.guess.wrapping_add(1);
                        out[at + 300] = self.guess;
                    }
                    out[at + 100] ^= 0xFF;
                    if c2 {
                        out[at + SECTOR_BYTES + 12] = 0x80;
                    }
                }
            }
            self.cache = Some((lsn, out.clone()));
            Ok(out)
        }
    }

    impl AudioSource for &mut FakeDrive {
        fn audio_end(&self) -> i32 {
            <FakeDrive as AudioSource>::audio_end(*self)
        }

        fn set_speed(&mut self, multiple: Option<i32>) -> bool {
            <FakeDrive as AudioSource>::set_speed(*self, multiple)
        }

        fn read_audio(&mut self, lsn: i32, count: i32, c2: bool) -> Result<Vec<u8>, AudioMiss> {
            <FakeDrive as AudioSource>::read_audio(*self, lsn, count, c2)
        }
    }

    fn read(drive: FakeDrive, sectors: i32, max_retries: i32) -> (FakeDrive, Vec<u8>, ReadReport) {
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        let (window, report) =
            pass.read_sectors(0, sectors, 0, sectors, max_retries, &mut ReadHooks::default()).unwrap();
        (pass.source, window, report)
    }

    #[test]
    fn a_clean_disc_reads_as_it_is_every_sector_clean() {
        let drive = FakeDrive::new(100);
        let disc = drive.disc.clone();
        let (_, window, report) = read(drive, 100, 20);
        assert_eq!(window, disc);
        assert!(report.sectors.iter().all(|state| *state == SectorState::Clean));
        assert_eq!(report.read_errors(), 0);
    }

    #[test]
    fn a_sector_the_drive_flags_with_c2_is_read_again_until_two_clean_reads_agree() {
        let mut drive = FakeDrive::new(100);
        drive.bad_reads.insert(37, 3);
        let disc = drive.disc.clone();
        let (_, window, report) = read(drive, 100, 20);
        assert_eq!(window, disc);
        assert_eq!(report.sectors[37], SectorState::Recovered);
        assert_eq!(report.sectors[36], SectorState::Clean);
        assert_eq!(report.skips(), 0);
    }

    #[test]
    fn a_run_that_fails_outright_is_read_sector_by_sector() {
        let mut drive = FakeDrive::new(100);
        drive.bad_reads.insert(50, 2);
        drive.fails.insert(50);
        let disc = drive.disc.clone();
        let (_, window, report) = read(drive, 100, 20);
        assert_eq!(window, disc);
        assert_eq!(report.sectors[50], SectorState::Recovered);
    }

    #[test]
    fn a_sector_that_never_reads_clean_is_skipped_and_reported() {
        let mut drive = FakeDrive::new(100);
        drive.dead.insert(10);
        let disc = drive.disc.clone();
        let mut damaged = Vec::new();
        let mut hooks =
            ReadHooks { damaged: Some(&mut |sector, state| damaged.push((sector, state))), ..ReadHooks::default() };
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        let (window, report) = pass.read_sectors(0, 100, 0, 100, 5, &mut hooks).unwrap();
        assert_eq!(report.sectors[10], SectorState::Skipped);
        assert_eq!(report.skips(), 1);
        assert!(damaged.contains(&(10, SectorState::Skipped)));
        assert_eq!(&window[..10 * SECTOR_BYTES], &disc[..10 * SECTOR_BYTES]);
        assert_eq!(&window[11 * SECTOR_BYTES..], &disc[11 * SECTOR_BYTES..]);
    }

    #[test]
    fn every_re_read_comes_from_the_disc_not_the_cache() {
        let mut drive = FakeDrive::new(20_000);
        drive.bad_reads.insert(5, 1);
        drive.silent_reads.insert(5, 1);
        let disc = drive.disc[..24 * SECTOR_BYTES].to_vec();
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        let (window, report) = pass.read_sectors(0, 24, 0, 24, 20, &mut ReadHooks::default()).unwrap();
        assert_eq!(window, disc);
        assert_eq!(report.sectors[5], SectorState::Recovered);
    }

    #[test]
    fn a_drive_without_c2_still_reads_a_failed_run_sector_by_sector() {
        let mut drive = FakeDrive::new(100);
        drive.c2_supported = false;
        drive.bad_reads.insert(60, 1);
        drive.fails.insert(60);
        let disc = drive.disc.clone();
        let (_, window, report) = read(drive, 100, 20);
        assert_eq!(window, disc);
        assert_eq!(report.sectors[60], SectorState::Clean);
    }

    #[test]
    fn sectors_outside_the_readable_range_stay_zero() {
        let drive = FakeDrive::new(100);
        let disc = drive.disc.clone();
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        let (window, report) = pass.read_sectors(-2, 50, 0, 50, 20, &mut ReadHooks::default()).unwrap();
        assert_eq!(&window[..2 * SECTOR_BYTES], &vec![0u8; 2 * SECTOR_BYTES]);
        assert_eq!(&window[2 * SECTOR_BYTES..], &disc[..50 * SECTOR_BYTES]);
        assert_eq!(report.sectors[0], SectorState::NotRead);
    }

    #[test]
    fn a_damaged_sector_gets_at_most_five_tries_whatever_the_caller_asks() {
        let mut drive = FakeDrive::new(100);
        drive.dead.insert(10);
        let mut statuses = Vec::new();
        let mut hooks = ReadHooks { retrying: Some(&mut |status| statuses.push(status)), ..ReadHooks::default() };
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        pass.read_sectors(0, 100, 0, 100, 20, &mut hooks).unwrap();
        assert_eq!(pass.source.single_reads[&10], MAX_TRIES);
        assert_eq!(statuses.iter().filter(|status| status.result.is_none()).count(), MAX_TRIES as usize);
        let last = statuses.last().unwrap();
        assert_eq!((last.sector, last.result, last.damaged), (10, Some(SectorState::Skipped), 1));
    }

    #[test]
    fn the_same_guess_three_times_ends_the_tries_early() {
        let mut drive = FakeDrive::new(100);
        drive.same_guess = true;
        drive.dead.insert(10);
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        pass.read_sectors(0, 100, 0, 100, 5, &mut ReadHooks::default()).unwrap();
        assert_eq!(pass.source.single_reads[&10], 3);
    }

    #[test]
    fn a_recovered_sector_is_reported_as_recovered() {
        let mut drive = FakeDrive::new(100);
        drive.bad_reads.insert(37, 2);
        let mut statuses = Vec::new();
        let mut hooks = ReadHooks { retrying: Some(&mut |status| statuses.push(status)), ..ReadHooks::default() };
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        pass.read_sectors(0, 100, 0, 100, 5, &mut hooks).unwrap();
        let last = statuses.last().unwrap();
        assert_eq!(last.result, Some(SectorState::Recovered));
        assert_eq!(last.sector, 37);
        assert_eq!(last.attempt, 3);
    }

    #[test]
    fn a_run_cut_short_at_a_track_start_is_not_damage() {
        let mut drive = FakeDrive::new(200);
        drive.track_starts.extend([50, 130]);
        let disc = drive.disc.clone();
        let mut statuses = Vec::new();
        let mut hooks = ReadHooks { retrying: Some(&mut |status| statuses.push(status)), ..ReadHooks::default() };
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        let (window, report) = pass.read_sectors(0, 200, 0, 200, 5, &mut hooks).unwrap();
        assert_eq!(window, disc);
        assert!(report.sectors.iter().all(|state| *state == SectorState::Clean));
        assert_eq!(report.read_errors(), 0);
        assert!(statuses.is_empty());
    }

    #[test]
    fn a_sector_given_up_on_gets_its_full_tries_on_later_passes() {
        let mut drive = FakeDrive::new(100);
        drive.dead.insert(10);
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        pass.read_sectors(0, 100, 0, 100, 5, &mut ReadHooks::default()).unwrap();
        assert_eq!(pass.source.single_reads[&10], MAX_TRIES);
        pass.read_sectors(0, 100, 0, 100, 5, &mut ReadHooks::default()).unwrap();
        assert_eq!(pass.source.single_reads[&10], 2 * MAX_TRIES);
    }

    #[test]
    fn damaged_sectors_are_read_again_slowly_then_back_to_normal_speed() {
        let mut drive = FakeDrive::new(100);
        drive.bad_reads.insert(37, 2);
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, Some(8), &c2);
        pass.read_sectors(0, 100, 0, 100, 5, &mut ReadHooks::default()).unwrap();
        assert_eq!(pass.source.speeds, [Some(RETRY_SPEED), Some(8)]);

        let mut capped = FakeDrive::new(100);
        capped.bad_reads.insert(37, 2);
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(capped, Some(2), &c2);
        pass.read_sectors(0, 100, 0, 100, 5, &mut ReadHooks::default()).unwrap();
        assert!(pass.source.speeds.is_empty());
    }

    #[test]
    fn damage_at_the_very_end_still_leaves_the_drive_at_its_speed() {
        let mut drive = FakeDrive::new(100);
        drive.bad_reads.insert(99, 2);
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        pass.read_sectors(0, 100, 0, 100, 5, &mut ReadHooks::default()).unwrap();
        assert_eq!(pass.source.speeds, [Some(RETRY_SPEED), None]);
    }

    fn fifty_second_street() -> Toc {
        crate::whipper_log::WhipperLog::parse(include_str!("../../fixtures/52nd-street.log")).unwrap().to_toc().unwrap()
    }

    #[test]
    fn positive_offset_reads_one_sector_more_and_cuts_the_track_out() {
        let toc = fifty_second_street();
        let track = toc.track(2).unwrap();
        let window = ReadWindow::for_track(&toc, track, 667).unwrap();
        assert_eq!(window.first_sector, 18328 + 1);
        assert_eq!(window.end_sector, 35888 + 2);
        assert_eq!(window.track_start_in_window, 79 * 4);
        assert_eq!(window.track_bytes, (35888 - 18328) * 2352);
        assert_eq!((window.readable_start, window.readable_end), (window.first_sector, window.end_sector));
    }

    #[test]
    fn past_the_end_of_the_disc_is_not_read() {
        let toc = fifty_second_street();
        let last = toc.track(9).unwrap();
        let window = ReadWindow::for_track(&toc, last, 667).unwrap();
        assert_eq!(window.end_sector, 182921 + 2);
        assert_eq!(window.readable_end, 182921);
    }

    #[test]
    fn negative_offset_starts_before_the_disc_on_track_1() {
        let toc = fifty_second_street();
        let window = ReadWindow::for_track(&toc, toc.track(1).unwrap(), -30).unwrap();
        assert_eq!(window.first_sector, -1);
        assert_eq!(window.readable_start, 0);
        assert_eq!(window.track_start_in_window, (588 - 30) * 4);
    }

    #[test]
    fn an_edge_read_is_that_slice_of_the_track() {
        let toc = Toc::new(
            vec![
                TocTrack { number: 1, start_lsn: 0, is_audio: true },
                TocTrack { number: 2, start_lsn: 10, is_audio: true },
            ],
            20,
        )
        .unwrap();
        let track = toc.track(1).unwrap();
        let whole_window = ReadWindow::for_track(&toc, track, 667).unwrap();
        let (whole, _) = read_window(
            FakeDrive::new(30),
            whole_window,
            DEFAULT_MAX_RETRIES,
            None,
            &std::cell::Cell::new(C2Memory::default()),
            &mut ReadHooks::default(),
        )
        .unwrap();
        let edge = i32::try_from(crate::one_read::EDGE_BYTES).unwrap();
        let (again, _) = read_window(
            FakeDrive::new(30),
            whole_window.part(0, edge).unwrap(),
            DEFAULT_MAX_RETRIES,
            None,
            &std::cell::Cell::new(C2Memory::default()),
            &mut ReadHooks::default(),
        )
        .unwrap();
        assert_eq!(again, whole[..edge as usize]);
        let end = i32::try_from(whole.len()).unwrap();
        let (last, _) = read_window(
            FakeDrive::new(30),
            whole_window.part(end - edge, end).unwrap(),
            DEFAULT_MAX_RETRIES,
            None,
            &std::cell::Cell::new(C2Memory::default()),
            &mut ReadHooks::default(),
        )
        .unwrap();
        assert_eq!(last, whole[whole.len() - edge as usize..]);
    }

    #[test]
    fn a_part_outside_the_track_is_refused() {
        let toc = fifty_second_street();
        let window = ReadWindow::for_track(&toc, toc.track(2).unwrap(), 0).unwrap();
        assert!(window.part(-1, 4).is_err());
        assert!(window.part(0, 0).is_err());
        assert!(window.part(0, window.track_bytes + 1).is_err());
    }

    #[test]
    fn zero_offset_is_exactly_the_track() {
        let toc = fifty_second_street();
        let track = toc.track(3).unwrap();
        let window = ReadWindow::for_track(&toc, track, 0).unwrap();
        assert_eq!(window.first_sector, track.start_lsn);
        assert_eq!(window.end_sector, toc.end_lsn(track.number).unwrap());
        assert_eq!(window.track_start_in_window, 0);
    }

    #[test]
    fn a_track_byte_maps_onto_the_window_sector() {
        let mut report = ReadReport::new(0, 4);
        report.sectors[2] = SectorState::Recovered;
        report.sectors[3] = SectorState::Skipped;
        let start = 100;
        assert_eq!(report.sector_state(start, 2 * SECTOR_BYTES - start as usize), SectorState::Recovered);
        assert_eq!(report.sector_state(start, 3 * SECTOR_BYTES - start as usize), SectorState::Skipped);
        assert_eq!(report.sector_state(start, 100 * SECTOR_BYTES), SectorState::Skipped);
        assert_eq!(ReadReport::new(0, 0).sector_state(0, 0), SectorState::NotRead);
    }

    #[test]
    fn the_track_is_the_window_cut_at_the_offset() {
        let toc = crate::toc::Toc::new(
            vec![
                crate::toc::TocTrack { number: 1, start_lsn: 0, is_audio: true },
                crate::toc::TocTrack { number: 2, start_lsn: 10, is_audio: true },
            ],
            20,
        )
        .unwrap();
        let drive = FakeDrive::new(20);
        let disc = drive.disc.clone();
        let (audio, report) = read_track(
            drive,
            &toc,
            1,
            667,
            5,
            None,
            &std::cell::Cell::new(C2Memory::default()),
            &mut ReadHooks::default(),
        )
        .unwrap();
        let start = 667 * 4;
        assert_eq!(audio, disc[start..start + 10 * SECTOR_BYTES]);
        assert_eq!(report.skips(), 0);
        assert_eq!(report.c2, Some(true));
    }

    #[test]
    fn a_data_track_is_refused() {
        let toc =
            crate::toc::Toc::new(vec![crate::toc::TocTrack { number: 1, start_lsn: 0, is_audio: false }], 10).unwrap();
        let err = read_track(
            FakeDrive::new(10),
            &toc,
            1,
            0,
            5,
            None,
            &std::cell::Cell::new(C2Memory::default()),
            &mut ReadHooks::default(),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "Track 1 is data, not audio.");
    }

    fn one_track(sectors: i32) -> Toc {
        crate::toc::Toc::new(vec![crate::toc::TocTrack { number: 1, start_lsn: 0, is_audio: true }], sectors).unwrap()
    }

    /// The speed `read_track` was given, after the drive has been moved in.
    fn speeds_through_read_track(cap: Option<i32>, sectors: i32, bad_at: i32) -> Vec<Option<i32>> {
        let mut drive = FakeDrive::new(sectors);
        drive.bad_reads.insert(bad_at, 2);
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        drive.speed_log = Some(std::rc::Rc::clone(&log));
        read_track(
            drive,
            &one_track(sectors),
            1,
            0,
            5,
            cap,
            &std::cell::Cell::new(C2Memory::default()),
            &mut ReadHooks::default(),
        )
        .unwrap();
        log.borrow().clone()
    }

    #[test]
    fn the_callers_speed_is_what_a_damaged_read_returns_to() {
        // `read_track` is the function Drive::read_track calls. Eight comes
        // back after the slow stretch. Two is left alone. With no cap, the
        // limit is lifted when the damage is the last sector.
        assert_eq!(speeds_through_read_track(Some(8), 30, 0), vec![Some(RETRY_SPEED), Some(8)]);
        assert!(speeds_through_read_track(Some(2), 30, 0).is_empty());
        assert_eq!(speeds_through_read_track(None, 30, 29), vec![Some(RETRY_SPEED), None]);
    }

    #[test]
    fn a_stop_before_the_first_command_reads_nothing() {
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(FakeDrive::new(30), Some(8), &c2);
        let mut stop = || true;
        let mut hooks = ReadHooks { stop: Some(&mut stop), ..ReadHooks::default() };
        let err = pass.read_sectors(0, 30, 0, 30, 5, &mut hooks).unwrap_err();
        assert!(err.to_string().contains("stopped"), "{err}");
        assert!(pass.source.speeds.is_empty());
        assert!(pass.source.cache.is_none());

        let mut logged = FakeDrive::new(30);
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        logged.speed_log = Some(std::rc::Rc::clone(&log));
        let mut stop = || true;
        let mut hooks = ReadHooks { stop: Some(&mut stop), ..ReadHooks::default() };
        let err = read_track(
            logged,
            &one_track(30),
            1,
            0,
            5,
            Some(8),
            &std::cell::Cell::new(C2Memory::default()),
            &mut hooks,
        )
        .unwrap_err();
        assert!(err.to_string().contains("stopped"), "{err}");
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn stopping_after_a_damaged_sector_puts_the_cap_back() {
        let mut drive = FakeDrive::new(30);
        drive.bad_reads.insert(0, 2);
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, Some(8), &c2);
        let flagged = std::cell::Cell::new(false);
        let mut retrying = |status: RetryStatus| {
            if status.result.is_some() {
                flagged.set(true);
            }
        };
        let mut stop = || flagged.get();
        let mut hooks = ReadHooks { retrying: Some(&mut retrying), stop: Some(&mut stop), ..ReadHooks::default() };
        let err = pass.read_sectors(0, 30, 0, 30, 5, &mut hooks).unwrap_err();
        assert!(err.to_string().contains("stopped"), "{err}");
        assert_eq!(pass.source.speeds, [Some(RETRY_SPEED), Some(8)]);
    }

    #[test]
    fn a_drive_without_c2_is_asked_once_for_the_open_drive() {
        let mut drive = FakeDrive::new(48);
        drive.c2_supported = false;
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut first = PassReader::new(drive, None, &c2);
        first.read_sectors(0, 24, 0, 24, 1, &mut ReadHooks::default()).unwrap();
        assert_eq!(c2.get().answer(), Some(false));
        assert_eq!(first.source.c2_asks, 1);
        let mut second = PassReader::new(first.source, None, &c2);
        second.read_sectors(24, 48, 24, 48, 1, &mut ReadHooks::default()).unwrap();
        assert_eq!(second.source.c2_asks, 1);

        let reopened = std::cell::Cell::new(C2Memory::default());
        let mut third = PassReader::new(second.source, None, &reopened);
        third.read_sectors(0, 24, 0, 24, 1, &mut ReadHooks::default()).unwrap();
        assert_eq!(reopened.get().answer(), Some(false));
        assert_eq!(third.source.c2_asks, 2);
    }

    #[test]
    fn the_next_track_uses_the_c2_answer_already_found() {
        let mut drive = FakeDrive::new(40);
        drive.c2_supported = false;
        let toc = Toc::new(
            vec![
                TocTrack { number: 1, start_lsn: 0, is_audio: true },
                TocTrack { number: 2, start_lsn: 20, is_audio: true },
            ],
            40,
        )
        .unwrap();
        let c2 = std::cell::Cell::new(C2Memory::default());
        let (_, report) = read_track(&mut drive, &toc, 1, 0, 1, None, &c2, &mut ReadHooks::default()).unwrap();
        assert_eq!(report.c2, Some(false));
        assert_eq!(drive.c2_asks, 1);
        let (_, report) = read_track(&mut drive, &toc, 2, 0, 1, None, &c2, &mut ReadHooks::default()).unwrap();
        assert_eq!(report.c2, Some(false));
        assert_eq!(drive.c2_asks, 1);
        let window = ReadWindow::for_track(&toc, toc.track(1).unwrap(), 0).unwrap().part(0, 16).unwrap();
        let (_, report) = read_window(&mut drive, window, 1, None, &c2, &mut ReadHooks::default()).unwrap();
        assert_eq!(report.c2, Some(false));
        assert_eq!(drive.c2_asks, 1);
    }

    #[test]
    fn a_stop_after_the_first_run_keeps_the_c2_answer() {
        let mut drive = FakeDrive::new(48);
        drive.c2_supported = false;
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut pass = PassReader::new(drive, None, &c2);
        let runs = std::cell::Cell::new(0);
        let mut progress = |_: i32, _: i32| {
            runs.set(runs.get() + 1);
        };
        let mut stop = || runs.get() > 0;
        let mut hooks = ReadHooks { progress: Some(&mut progress), stop: Some(&mut stop), ..ReadHooks::default() };
        let err = pass.read_sectors(0, 48, 0, 48, 1, &mut hooks).unwrap_err();
        assert!(err.to_string().contains("stopped"), "{err}");
        assert_eq!(c2.get().answer(), Some(false));
        assert_eq!(pass.source.c2_asks, 1);
    }

    /// The first sectors fail a C2 read the way a damaged disc can, and the
    /// plain read of the same place works. That must not hide the drive's C2.
    #[test]
    fn damaged_first_sectors_do_not_hide_c2() {
        let mut drive = FakeDrive::new(30);
        for sector in 0..3 {
            drive.c2_fail.insert(sector);
        }
        let (_, _, report) = read(drive, 30, 5);
        assert_eq!(report.c2, Some(true));
        assert_eq!(report.sectors[0], SectorState::Skipped);
        assert_eq!(report.sectors[1], SectorState::Skipped);
        assert_eq!(report.sectors[2], SectorState::Skipped);
        assert_eq!(report.sectors[10], SectorState::Clean);
        assert!(report.read_errors() >= 3);
    }

    /// C2 reads fail with something other than a refusal, and the plain reads
    /// work. After several places the drive is taken to have no C2, and a
    /// later pass does not ask again.
    #[test]
    fn a_drive_whose_c2_reads_fail_settles_on_no_c2() {
        let mut drive = FakeDrive::new(48);
        drive.c2_errors = true;
        let c2 = std::cell::Cell::new(C2Memory::default());
        let mut first = PassReader::new(drive, None, &c2);
        let (_, report) = first.read_sectors(0, 48, 0, 48, 5, &mut ReadHooks::default()).unwrap();
        assert_eq!(c2.get().answer(), Some(false));
        assert_eq!(report.c2, Some(false));
        let asks = first.source.c2_asks;
        assert!(asks > 1 && asks < 48, "{asks}");
        assert_eq!(report.sectors[40], SectorState::Clean);
        let mut second = PassReader::new(first.source, None, &c2);
        second.read_sectors(0, 48, 0, 48, 5, &mut ReadHooks::default()).unwrap();
        assert_eq!(second.source.c2_asks, asks);
    }
}
