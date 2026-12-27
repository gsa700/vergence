//! One rip the window asked for. The audio comes from the caller. This file
//! does not open a drive or a socket: a saved disc and a scripted source are
//! enough to file an album, and the live drive stays in the part that opens it.
//!
//! Settings are the ones in force when the rip starts. An album folder that
//! already exists is left untouched. Without a sample offset, nothing is
//! filed and no track is called accurate.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use vergence_scene::Image;

use vergence_deadwax::accuraterip::Block;
use vergence_deadwax::disc_id;
use vergence_deadwax::drive::{DiscCodes, PRE_EMPHASIS, ReadWindow, RetryStatus, SectorState};
use vergence_deadwax::filing::{Filing, FolderStyle};
use vergence_deadwax::json::{Json, JsonRead};
use vergence_deadwax::library::{self, Tag};
use vergence_deadwax::names;
use vergence_deadwax::one_read;
use vergence_deadwax::release;
use vergence_deadwax::session::{self, Hooks, Pass, Pressings, RipRequest, SessionError, TrackSource};
use vergence_deadwax::sidecars::{self, CueDisc, CueTrack};
use vergence_deadwax::toc::Toc;
use vergence_deadwax::unbox;
use vergence_widgets::Waker;

use super::rip::STOPPING;
use super::settings::{eject_after, filing_from, library_dir, post_rip, two_passes};

/// What a lookup calls itself. The name, the version, and the public project
/// address. Nothing personal.
pub(crate) const AGENT: &str =
    concat!("Deadwax-for-Vergence/", env!("CARGO_PKG_VERSION"), " ( https://github.com/gsa700/vergence )");

/// A headless session, and a home the display suite made, never opens the drive.
pub(crate) fn drive_allowed(headless: bool, home: &str) -> bool {
    !headless && !home.contains("vergence-headless")
}

/// The process may open a drive. Tests and the picture build do not call this
/// on the way to a device: the code that opens one is not in those builds.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn may_touch_drive() -> bool {
    drive_allowed(std::env::var_os("VERGENCE_HEADLESS_DIR").is_some(), &std::env::var("HOME").unwrap_or_default())
}

pub(crate) fn disc_url(disc_id: &str) -> String {
    format!(
        "https://musicbrainz.org/ws/2/discid/{disc_id}?inc=artists+labels+recordings+artist-credits+release-groups&fmt=json"
    )
}

/// What the chosen release is fetched with. The same list the Avalonia
/// window asks for, so performers, works and the recording's relations
/// are in the answer. The disc lookup stays the shorter one.
pub(crate) const RELEASE_INCLUDES: &str = "recordings+artist-credits+labels+isrcs+release-groups+discids+\
recording-level-rels+work-rels+work-level-rels+artist-rels";

/// A release looked up by its own id, on the worker, after the person picks it.
pub(crate) fn release_url(id: &str) -> String {
    format!("https://musicbrainz.org/ws/2/release/{id}?inc={RELEASE_INCLUDES}&fmt=json")
}

/// The search for the album a set's disc was. By the band's own id when the
/// release has it: by name alone, another band of the same name with an album
/// of the same title is as good a match, and the earlier one wins. The query is
/// escaped whole, its quotes too; a name's own quotes are left out of it.
pub(crate) fn search_url(artist: &str, artist_id: Option<&str>, title: &str) -> String {
    let who = match artist_id.filter(|id| disc_id::is_mbid(id)) {
        Some(id) => format!("arid:{id}"),
        None => format!("artist:\"{}\"", artist.replace('"', "")),
    };
    let query =
        format!("{who} AND releasegroup:\"{}\" AND (primarytype:Album OR primarytype:EP)", title.replace('"', ""));
    format!("https://musicbrainz.org/ws/2/release-group/?query={}&limit=25&fmt=json", form_escape(&query))
}

/// Choices read from the desktop text when a rip starts.
#[derive(Debug, Clone)]
pub(crate) struct Choices {
    pub library: PathBuf,
    pub filing: Filing,
    pub post_rip: bool,
    pub eject_after: bool,
    pub one_read: Option<i32>,
}

impl Choices {
    /// Whether an album that ripped right gets its back cover. It is part of
    /// finishing the album, so both switches are asked.
    #[cfg_attr(any(test, feature = "show"), allow(dead_code))]
    pub(crate) fn wants_back(&self) -> bool {
        self.post_rip && self.filing.back_cover
    }
}

pub(crate) fn choices_from(text: &str) -> Choices {
    Choices {
        library: library_dir(text),
        filing: filing_from(text),
        post_rip: post_rip(text),
        eject_after: eject_after(text),
        one_read: if two_passes(text) { None } else { Some(one_read::DEFAULT_CONFIDENCE) },
    }
}

/// Full speed, then the caps the Disc page lists.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn speed_of(index: usize) -> Option<i32> {
    match index {
        1 => Some(16),
        2 => Some(8),
        3 => Some(4),
        4 => Some(2),
        5 => Some(1),
        _ => None,
    }
}

/// Why a rip did not start. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Held {
    Already { place: String },
    NoOffset,
}

/// The disc a rip files, already chosen. The release is a saved answer.
#[derive(Debug, Clone)]
pub(crate) struct Album {
    pub toc: Toc,
    pub release: Json,
    pub medium: Json,
    pub year: String,
    pub cue: CueDisc,
    /// Tracks the disc allows a digital copy of, for the table of contents.
    pub copy_permitted: BTreeSet<i32>,
    pub blocks: Vec<Block>,
    /// AccurateRip was asked and the disc is not there.
    pub absent: bool,
    pub offset: Option<i32>,
    pub drive: String,
    /// None when the drive was not asked.
    pub is_cdr: Option<bool>,
    pub speed_limit: Option<i32>,
    /// Every gap between tracks was read from the disc.
    pub gaps_read: bool,
    pub folder_artist: Option<String>,
    pub keep_disambiguation: bool,
}

impl Album {
    /// `control` is each track's CONTROL nibble from the table of contents.
    /// What the subchannel adds comes with [`add_codes`].
    pub(crate) fn cue_from_toc(toc: &Toc, control: &BTreeMap<i32, u8>) -> CueDisc {
        CueDisc {
            catalog: None,
            tracks: toc
                .tracks()
                .iter()
                .filter(|track| track.is_audio)
                .map(|track| CueTrack {
                    number: track.number,
                    pregap_sectors: 0,
                    pre_emphasis: control.get(&track.number).is_some_and(|bits| bits & PRE_EMPHASIS != 0),
                    isrc: None,
                })
                .collect(),
        }
    }
}

/// The tracks whose CONTROL nibble allows a digital copy.
#[cfg_attr(any(test, feature = "show"), allow(dead_code))]
pub(crate) fn copy_permitted(control: &BTreeMap<i32, u8>) -> BTreeSet<i32> {
    control.iter().filter(|(_, bits)| *bits & 0x02 != 0).map(|(number, _)| *number).collect()
}

/// The Disc page's word for the disc.
pub(crate) fn disc_words(cue: &CueDisc) -> String {
    let marked = cue.tracks.iter().filter(|track| track.pre_emphasis).count();
    match marked {
        0 => "Audio CD".into(),
        n if n == cue.tracks.len() => "Audio CD, pre-emphasis".into(),
        1 => "Audio CD, pre-emphasis on 1 track".into(),
        n => format!("Audio CD, pre-emphasis on {n} tracks"),
    }
}

/// Said once as a rip starts. The audio is filed as the disc has it, so the
/// person has to know that these tracks want their treble turned down.
fn emphasis_line(cue: &CueDisc) -> Option<String> {
    let marked: Vec<String> =
        cue.tracks.iter().filter(|track| track.pre_emphasis).map(|track| track.number.to_string()).collect();
    let which = match marked.len() {
        0 => return None,
        n if n == cue.tracks.len() => "every track".to_string(),
        1 => format!("track {}", marked[0]),
        _ => format!("tracks {}", marked.join(", ")),
    };
    Some(format!(
        "Pre-emphasis on {which}: mastered with raised treble, for the player to lower. Filed as on the disc, and marked in the cue sheet and the log."
    ))
}

/// Puts the disc's own codes where the tags and the cue take them from.
#[cfg_attr(feature = "show", allow(dead_code))]
pub(crate) fn add_codes(cue: &mut CueDisc, codes: &DiscCodes) {
    cue.catalog.clone_from(&codes.catalog);
    for track in &mut cue.tracks {
        track.isrc = codes.isrcs.get(&track.number).cloned();
        track.pregap_sectors = codes.gaps.get(&track.number).copied().unwrap_or(0);
        // A disc can mark it in the table of contents, here, or in both.
        track.pre_emphasis |= codes.pre_emphasis.contains(&track.number);
    }
}

/// Why the album has no back cover, from what the rip said about it. The log
/// itself is behind the Rip page by the time the Intake page is read.
#[cfg_attr(feature = "show", allow(dead_code))]
pub(crate) fn back_note(log: &[String]) -> Option<String> {
    log.iter().rev().find_map(|line| {
        let why = line
            .strip_prefix("No back cover: ")
            .or_else(|| line.starts_with("The back cover could").then_some(line))?;
        let mut letters = why.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect())
    })
}

/// What the disc had, for the engine log. A code that could not be read is
/// said, so its absence from the files is not taken for the disc's.
#[cfg_attr(feature = "show", allow(dead_code))]
pub(crate) fn codes_line(codes: &DiscCodes, tracks: usize) -> String {
    let catalog = match &codes.catalog {
        Some(number) => format!("Catalog number {number}"),
        None if codes.catalog_unread => "The catalog number could not be read".to_string(),
        None => "No catalog number".to_string(),
    };
    let isrcs = match codes.isrcs.len() {
        0 if codes.isrcs_unread.is_empty() => "no ISRCs on this disc".to_string(),
        n => format!("ISRCs on {n} of {tracks} tracks"),
    };
    let gaps = match codes.gaps.len() {
        0 if codes.gaps_unread.is_empty() => "no gaps".to_string(),
        1 => "a gap before 1 track".to_string(),
        n => format!("gaps before {n} tracks"),
    };
    let missing = |what: &str, unread: &[i32]| {
        let list: Vec<String> = unread.iter().map(i32::to_string).collect();
        match unread.len() {
            0 => String::new(),
            1 => format!(" Track {}'s {what} could not be read for certain, so it is left out.", list[0]),
            _ => format!(
                " The {what}s of tracks {} could not be read for certain, so they are left out.",
                list.join(", ")
            ),
        }
    };
    format!("{catalog}; {isrcs}; {gaps}.{}{}", missing("ISRC", &codes.isrcs_unread), missing("gap", &codes.gaps_unread))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DoneTrack {
    pub number: i32,
    pub copy_ok: bool,
    pub passes: i32,
    pub accurate: bool,
    pub confidence: i32,
    pub crc: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Filed {
        directory: PathBuf,
        eject: bool,
        all_ok: bool,
    },
    Stopped {
        folder: Option<PathBuf>,
    },
    /// `folder` is the album this rip created, when it got that far.
    Failed {
        message: String,
        folder: Option<PathBuf>,
    },
    Held(Held),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    pub log: Vec<String>,
    pub stopping: bool,
    pub current: String,
    pub done: Vec<DoneTrack>,
    pub outcome: Option<Outcome>,
    /// How far the pass in hand is, once the drive has said. None until then.
    pub progress: Option<f32>,
    /// Empty until the drive has reported sectors and time.
    pub speed: String,
    pub elapsed: String,
    /// The drive is reading a damaged stretch again.
    pub retrying: bool,
    /// The damaged-sector line, while that sector is still being decided.
    pub retry_note: String,
    /// This pass is the second read of the track.
    pub confirming: bool,
    /// One read can finish the track, so the second pass confirms it.
    pub one_read: bool,
    /// A sector in this pass was damaged.
    pub damaged: bool,
    /// This pass is the short edge read, not a full track. Its speed does
    /// not replace the full read's in the track's row.
    pub partial: bool,
    /// First sector of the pass, and how many sectors of it are done.
    pub pass_origin: i32,
    pub pass_done: i32,
    pub pass_total: i32,
    /// Damaged sectors of this rip, and how they ended. Kept across passes,
    /// so a recovered cell stays recovered after the track is confirmed.
    pub marks: Vec<(i32, SectorState)>,
    /// The front cover, once a fetch has returned its bytes.
    pub cover: Option<Arc<SavedCover>>,
    /// Something went wrong that the engine log explains: a damaged sector, or
    /// two reads that differ. The page opens the log for it once.
    pub trouble: bool,
    /// When the first pass began. The time shown is the whole rip's.
    pub(crate) rip_started: Option<std::time::Instant>,
    /// When this pass first reported, and when the window was last woken for it.
    pub(crate) pass_started: Option<std::time::Instant>,
    pub(crate) last_paint: Option<std::time::Instant>,
}

/// A cover the archive returned, and the picture decoded from it when that worked.
#[derive(Clone, Debug)]
pub(crate) struct SavedCover {
    pub jpeg: Vec<u8>,
    pub image: Option<Arc<Image>>,
}

/// The log keeps this many lines. A badly scratched disc has two for each
/// damaged sector, and every wake copies the log to the window.
const LOG_LINES: usize = 400;

impl State {
    fn add_line(&mut self, line: String) {
        if self.log.len() >= LOG_LINES {
            self.log.remove(0);
        }
        self.log.push(line);
    }

    /// The track the drive is reading, from the last line that named one.
    pub(crate) fn track(&self) -> Option<u32> {
        let rest = self.current.strip_prefix("Track ")?;
        rest.split(|ch: char| !ch.is_ascii_digit()).next()?.parse().ok()
    }
}

/// The rip's news, shared with the window. `stop` is set when the person
/// confirms; a read already started is the source's to finish.
pub(crate) struct Handle {
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<State>>,
}

impl Handle {
    pub(crate) fn new() -> Handle {
        Handle { stop: Arc::new(AtomicBool::new(false)), state: Arc::new(Mutex::new(State::default())) }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn stop_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.stop)
    }

    /// Another owner of the same stop flag and the same news. The live
    /// window holds one; the worker holds the other. Tests do not build
    /// that window.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn share(&self) -> Handle {
        Handle { stop: Arc::clone(&self.stop), state: Arc::clone(&self.state) }
    }

    /// The person confirmed the stop. The line is said once.
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        if !state.stopping {
            state.stopping = true;
            state.add_line(STOPPING.into());
        }
    }

    pub(crate) fn snapshot(&self) -> State {
        self.state.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    fn push(&self, line: &str) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.add_line(line.to_string());
        if line.contains(" differs from pass ") {
            state.trouble = true;
        }
        if let Some(rest) = line.strip_prefix("Track ") {
            state.current = format!("Track {rest}");
        }
    }

    fn finish_track(&self, track: &session::RippedTrack) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.done.push(DoneTrack {
            number: track.number,
            copy_ok: track.copy_ok,
            passes: track.passes,
            accurate: track.verdict.is_accurate(),
            confidence: track.verdict.confidence(),
            crc: track.crc,
        });
    }

    pub(crate) fn set_outcome(&self, outcome: Outcome) {
        self.state.lock().unwrap_or_else(|err| err.into_inner()).outcome = Some(outcome);
    }

    /// A line from the worker, before the rip itself is talking. The window
    /// is woken by the caller.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn say(&self, line: &str) {
        self.push(line);
    }

    /// A new pass. Nothing is shown for it until the drive reports.
    /// `confirming` is the second read. `partial` is the short edge read.
    /// `origin` is the pass's first readable sector, `sectors` how many it has.
    pub(crate) fn begin_pass(&self, confirming: bool, partial: bool, origin: i32, sectors: i32) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.progress = None;
        state.speed.clear();
        state.rip_started.get_or_insert_with(std::time::Instant::now);
        state.retrying = false;
        state.retry_note.clear();
        state.confirming = confirming;
        state.partial = partial;
        state.damaged = false;
        state.pass_origin = origin;
        state.pass_done = 0;
        state.pass_total = sectors.max(0);
        state.pass_started = None;
        state.last_paint = None;
    }

    /// The cover to write beside the album, and to show. Replaces an earlier one.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn set_cover(&self, cover: Arc<SavedCover>) {
        self.state.lock().unwrap_or_else(|err| err.into_inner()).cover = Some(cover);
    }

    /// Whether a track may stop after one read. Set once, when the rip starts.
    pub(crate) fn set_one_read(&self, one_read: bool) {
        self.state.lock().unwrap_or_else(|err| err.into_inner()).one_read = one_read;
    }

    /// Sectors done and sectors in the pass. Wakes the window at most thirty
    /// times a second, and once more when the pass is complete. At ten, the
    /// bar's last step before the next track was seen to vary.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn note_progress(&self, done: i32, total: i32) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        let now = std::time::Instant::now();
        if state.pass_started.is_none() {
            state.pass_started = Some(now);
        }
        state.pass_done = done.max(0);
        state.pass_total = total.max(0);
        state.progress = (total > 0).then(|| (done as f32 / total as f32).clamp(0.0, 1.0));
        if let Some(started) = state.pass_started {
            let elapsed = started.elapsed();
            let secs = state.rip_started.unwrap_or(started).elapsed().as_secs();
            state.elapsed = format!("{}:{:02}", secs / 60, secs % 60);
            // The first sectors come from the drive's read-ahead, far faster
            // than it reads.
            let span = elapsed.as_secs_f32();
            if done > 0 && span > 0.5 {
                state.speed = format!("{:.1}×", done as f32 / span / 75.0);
            }
        }
        let due = state.last_paint.is_none_or(|then| then.elapsed() >= std::time::Duration::from_millis(33))
            || (total > 0 && done >= total);
        if due {
            state.last_paint = Some(now);
        }
        due
    }

    /// A damaged sector is being read again, or has just been decided.
    /// A decision clears the line and wakes only when that line was showing.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn note_retry(&self, status: RetryStatus) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        state.trouble = true;
        if let Some(line) = retry_line(state.track(), &status) {
            state.add_line(line);
        }
        if status.result.is_some() {
            let showing = state.retrying;
            state.retrying = false;
            state.retry_note.clear();
            if showing {
                state.last_paint = Some(std::time::Instant::now());
            }
            return showing;
        }
        let note = format!("re-reading damaged sector {} (try {} of {})", status.damaged, status.attempt, status.tries);
        let fresh = !state.retrying || state.retry_note != note;
        state.retrying = true;
        state.retry_note = note;
        let now = std::time::Instant::now();
        let due = fresh || state.last_paint.is_none_or(|then| then.elapsed() >= std::time::Duration::from_millis(100));
        if due {
            state.last_paint = Some(now);
        }
        due
    }

    /// A sector came back damaged. The worse ending replaces a milder one.
    /// The first of a pass wakes the window; a later sector of the same
    /// pass does too when it is newly marked.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn note_damaged(&self, sector: i32, ended: SectorState) -> bool {
        if sector < 0 || ended < SectorState::Recovered {
            return false;
        }
        self.note_flag(|state| {
            state.damaged = true;
            match state.marks.iter_mut().find(|(had, _)| *had == sector) {
                Some((_, had)) if *had >= ended => false,
                Some((_, had)) => {
                    *had = ended;
                    true
                }
                None => {
                    state.marks.push((sector, ended));
                    true
                }
            }
        })
    }

    fn note_flag(&self, mark: impl FnOnce(&mut State) -> bool) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        let fresh = mark(&mut state);
        let now = std::time::Instant::now();
        let due = fresh || state.last_paint.is_none_or(|then| then.elapsed() >= std::time::Duration::from_millis(100));
        if due {
            state.last_paint = Some(now);
        }
        due
    }
}

/// The log's two lines for a damaged sector: when its tries begin, and how
/// it ended. The tries between have none.
fn retry_line(track: Option<u32>, status: &RetryStatus) -> Option<String> {
    let place = match track {
        Some(track) => format!("Track {track}: damaged sector {}", status.damaged),
        None => format!("Damaged sector {}", status.damaged),
    };
    match status.result {
        None if status.attempt == 1 => {
            Some(format!("{place} (sector {}), reading it again, up to {} tries", status.sector, status.tries))
        }
        None => None,
        Some(ended) => {
            let how = if ended >= SectorState::Skipped {
                "could not be read cleanly; the drive's best guess kept"
            } else {
                "recovered"
            };
            let tries = if status.attempt == 1 { "try" } else { "tries" };
            Some(format!("{place} {how} after {} {tries}", status.attempt))
        }
    }
}

/// Files the album. `search` is a saved release-group search, used only when
/// Finish the new album applies. The cover, when the worker fetched one, is
/// already on `handle`.
pub(crate) fn execute(
    album: &Album,
    choices: &Choices,
    source: &mut dyn TrackSource,
    handle: &Handle,
    keep_as_own: bool,
    search: Option<&Json>,
    waker: Option<&Waker>,
) -> Outcome {
    let outcome = file_album(
        album,
        choices,
        source,
        handle,
        keep_as_own,
        &Original { search, again: &|| None, front: &|_| None },
        waker,
    );
    handle.set_outcome(outcome.clone());
    if let Some(waker) = waker {
        waker.wake();
    }
    outcome
}

/// The front of the album with this release-group id, when one can be had.
pub(crate) type GroupFront<'a> = dyn Fn(&str) -> Option<Arc<SavedCover>> + 'a;

/// What finishing a set disc as the album it was takes from the network.
pub(crate) struct Original<'a> {
    /// A release-group search for the disc's own title, made before the rip.
    pub search: Option<&'a Json>,
    /// The same search asked again after the rip, when there was no answer then.
    pub again: &'a dyn Fn() -> Option<Json>,
    pub front: &'a GroupFront<'a>,
}

/// [`execute`] without saying it has ended, for a caller with more to do to
/// the album first: the window turns to Intake as soon as an outcome is set.
pub(crate) fn file_album(
    album: &Album,
    choices: &Choices,
    source: &mut dyn TrackSource,
    handle: &Handle,
    keep_as_own: bool,
    original: &Original<'_>,
    waker: Option<&Waker>,
) -> Outcome {
    handle.set_one_read(choices.one_read.is_some());
    let Some(offset) = album.offset else {
        handle.push("This drive's offset is not known yet, so a track is not called accurate.");
        return Outcome::Held(Held::NoOffset);
    };
    let spelling = settled_artist(album, choices);
    let place = match place_album(album, choices, spelling.as_deref()) {
        Ok(place) => place,
        Err(message) => return Outcome::Failed { message, folder: None },
    };
    let disc = disc_id::musicbrainz(&album.toc);
    if let Some(found) = library::find_disc(&choices.library, &disc) {
        handle.push(&format!("{} is already in the library. Not writing it again.", found.display()));
        return Outcome::Held(Held::Already { place: found.display().to_string() });
    }
    if place.is_dir() {
        handle.push(&format!("{} already exists; not writing over it.", place.display()));
        return Outcome::Held(Held::Already { place: place.display().to_string() });
    }

    if let Some(line) = emphasis_line(&album.cue) {
        handle.push(&line);
    }
    let saved = handle.snapshot().cover;
    let pressings = if !album.blocks.is_empty() {
        Pressings::OnFile(&album.blocks)
    } else if album.absent {
        Pressings::Absent
    } else {
        Pressings::Off
    };
    let created = created_utc();
    let toc_text = match sidecars::toc(&album.toc, &album.cue, &album.copy_permitted) {
        Ok(text) => Some(text),
        Err(message) => return Outcome::Failed { message, folder: None },
    };
    let request = RipRequest {
        toc: &album.toc,
        release: &album.release,
        medium: &album.medium,
        library: &choices.library,
        year: &album.year,
        offset_samples: offset,
        filing: choices.filing,
        cue: &album.cue,
        pressings,
        cover: saved.as_ref().map(|cover| cover.jpeg.as_slice()),
        folder_artist: spelling.as_deref(),
        keep_disambiguation: album.keep_disambiguation,
        max_passes: 5,
        one_read: choices.one_read,
        drive: &album.drive,
        gap_detection: if album.gaps_read { "Deadwax (SG_IO)" } else { "not read" },
        is_cdr: album.is_cdr,
        speed_limit: album.speed_limit,
        version: env!("CARGO_PKG_VERSION"),
        created_utc: &created,
        toc_text: toc_text.as_deref(),
    };

    let mut talking = Talking { inner: source, handle, waker, full: Vec::new() };
    let mut say = |line: &str| {
        handle.push(line);
        if let Some(waker) = waker {
            waker.wake();
        }
    };
    let mut track_finished = |track: &session::RippedTrack| {
        handle.finish_track(track);
        if let Some(waker) = waker {
            waker.wake();
        }
    };
    let mut stop = || handle.stop.load(Ordering::Relaxed);
    let ripped = session::rip(
        &request,
        &mut talking,
        &mut Hooks {
            say: Some(&mut say),
            track_finished: Some(&mut track_finished),
            stop: Some(&mut stop),
            ..Hooks::default()
        },
    );

    match ripped {
        Ok(result) => {
            let all_ok = result.all_ok();
            let mut directory = result.album_directory;
            if choices.post_rip && all_ok && keep_as_own && unbox::is_set_disc(&directory.to_string_lossy()) {
                let late = if original.search.is_none() { (original.again)() } else { None };
                // Why a disc stayed with its set is kept past the window's own log.
                let left = |line: &str| {
                    handle.push(line);
                    eprintln!("vergence-deadwax: {}: {line}", directory.display());
                };
                match original.search.or(late.as_ref()) {
                    Some(search) => match finish_album(&directory, &choices.filing, search) {
                        Ok((renamed, group)) => {
                            handle.push(&format!("Finish the new album: {}", renamed.display()));
                            directory = renamed;
                            let front = (original.front)(&group);
                            let line = match front.map(|front| own_front(&directory, &choices.filing, front, handle)) {
                                Some(Ok(())) => "The album's own front cover is saved.".to_string(),
                                Some(Err(message)) => format!("The album's own front cover was not saved: {message}"),
                                None => "The album's own front cover could not be fetched, so cover.jpg is still \
                                         the set's."
                                    .to_string(),
                            };
                            handle.push(&line);
                        }
                        Err(message) => left(&format!("Finish the new album: {message}")),
                    },
                    None => left(
                        "Finish the new album: MusicBrainz did not answer, before the rip or after it. The disc stays \
                         filed with its set.",
                    ),
                }
            }
            Outcome::Filed { directory, eject: choices.eject_after && all_ok, all_ok }
        }
        Err(err) => {
            let folder = place.is_dir().then_some(place.clone());
            if err.is_stopped() {
                Outcome::Stopped { folder }
            } else if err.to_string().contains("already exists") {
                Outcome::Held(Held::Already { place: place.display().to_string() })
            } else {
                Outcome::Failed { message: err.to_string(), folder }
            }
        }
    }
}

struct Talking<'a> {
    inner: &'a mut dyn TrackSource,
    handle: &'a Handle,
    waker: Option<&'a Waker>,
    /// Tracks that have already had a full read. The next full read confirms.
    full: Vec<i32>,
}

impl TrackSource for Talking<'_> {
    fn read_track(&mut self, number: i32, window: &ReadWindow) -> Result<Pass, SessionError> {
        let confirming = self.full.contains(&number);
        self.full.push(number);
        let sectors = (window.readable_end - window.readable_start).max(0);
        self.handle.begin_pass(confirming, false, window.readable_start, sectors);
        self.handle.push(&format!("Track {number}: reading."));
        if let Some(waker) = self.waker {
            waker.wake();
        }
        self.inner.read_track(number, window)
    }

    fn read_part(&mut self, number: i32, window: &ReadWindow, from: usize, to: usize) -> Result<Pass, SessionError> {
        let sectors = (window.readable_end - window.readable_start).max(0);
        self.handle.begin_pass(true, true, window.readable_start, sectors);
        self.inner.read_part(number, window, from, to)
    }
}

/// The folder session would write. The same names, so an existing folder is
/// the one the rip would refuse. The window calls this; the rip itself uses
/// the spelling it just settled.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn album_dir(album: &Album, choices: &Choices) -> Result<PathBuf, String> {
    place_album(album, choices, album.folder_artist.as_deref())
}

fn place_album(album: &Album, choices: &Choices, folder_artist: Option<&str>) -> Result<PathBuf, String> {
    let disc = disc_id::musicbrainz(&album.toc);
    let number = album
        .toc
        .tracks()
        .iter()
        .find(|track| track.is_audio)
        .map(|track| track.number)
        .ok_or("The disc has no audio tracks.")?;
    let sample = release::for_track(&album.release, &album.medium, number, Some(&disc), None)?;
    let _ = tag(&sample, "ALBUM").ok_or("The release has no album title.")?;
    let credited = tag(&sample, "ALBUMARTIST").ok_or("The release has no album artist.")?;
    let artist = folder_artist.unwrap_or(credited);
    let title = release::disc_title(&album.release, &album.medium, album.keep_disambiguation)?;
    Ok(names::album_path(choices.filing.folder, &choices.library, artist, &album.year, &title))
}

/// The first album-artist credit's MusicBrainz id. An empty id is skipped.
/// A hand-described release has none.
pub(crate) fn album_artist_id(release: &Json) -> Option<String> {
    let id = release
        .get("artist-credit")
        .and_then(JsonRead::as_array)
        .and_then(|credits| credits.first())
        .and_then(|credit| credit.get("artist"))
        .and_then(|artist| artist.get("id"))
        .and_then(JsonRead::as_str)?;
    (!id.is_empty()).then(|| id.to_string())
}

/// The spelling the folder should use. One the window already chose is kept.
/// Otherwise the library is read, except for `Artist - Album` and a release
/// with no artist id.
fn settled_artist(album: &Album, choices: &Choices) -> Option<String> {
    if let Some(spelling) = &album.folder_artist {
        return Some(spelling.clone());
    }
    if choices.filing.folder == FolderStyle::ArtistDashAlbum {
        return None;
    }
    let id = album_artist_id(&album.release)?;
    library::artist_spellings(&choices.library).get(&id).cloned()
}

/// Deletes `folder` only when it is the folder this rip made and it sits
/// inside the library. `go` false deletes nothing.
pub(crate) fn removal(go: bool, folder: &Path, made: &Path, library: &Path) -> Result<bool, String> {
    if !go {
        return Ok(false);
    }
    if folder != made {
        return Err("That folder is not the one this rip made.".into());
    }
    let folder_text = folder.to_string_lossy();
    let library_text = library.to_string_lossy();
    if !names::is_inside(&library_text, &folder_text) {
        return Err("That folder is not inside the library.".into());
    }
    std::fs::remove_dir_all(folder).map_err(|err| format!("Could not remove {} ({err}).", folder.display()))?;
    Ok(true)
}

/// Retags the set disc as the album the search names, and renames its folder.
/// The front cover comes after, by the release-group id this returns. A folder
/// that is already there is left as it is.
fn finish_album(dir: &Path, filing: &Filing, search: &Json) -> Result<(PathBuf, String), String> {
    let (album, artist) = album_tags(dir)?;
    let parent = dir.parent().ok_or("The album folder has nowhere to be renamed.")?;
    let plan = unbox::plan(&dir.to_string_lossy(), &album, &artist, search, filing.folder, false, |leaf| {
        parent.join(leaf).exists()
    })?;
    retag(dir, &plan)?;
    let dest = parent.join(&plan.target);
    if dest.exists() {
        return Err(format!("{} already exists", dest.display()));
    }
    std::fs::rename(dir, &dest).map_err(|err| format!("Could not rename the album ({err})."))?;
    Ok((dest, plan.release_group_id))
}

/// Puts the album's front where the set's was, inside the files too when
/// they carry one.
fn own_front(dir: &Path, filing: &Filing, front: Arc<SavedCover>, handle: &Handle) -> Result<(), String> {
    let place = dir.join("cover.jpg");
    let part = dir.join("cover.jpg.part");
    std::fs::write(&part, &front.jpeg)
        .and_then(|()| std::fs::rename(&part, &place))
        .map_err(|err| format!("{}: {err}", place.display()))?;
    if filing.embed_cover {
        for file in flacs(dir)? {
            rewrite(&file, |bytes| vergence_deadwax::flac::embed_front(bytes, &front.jpeg))?;
        }
    }
    handle.set_cover(front);
    Ok(())
}

fn album_tags(dir: &Path) -> Result<(String, String), String> {
    let file = std::fs::read_dir(dir)
        .map_err(|err| format!("Could not read {} ({err}).", dir.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "flac"))
        .ok_or("The album has no track to retag.")?;
    let bytes = std::fs::read(&file).map_err(|err| format!("{}: {err}", file.display()))?;
    let tags = vergence_deadwax::flac::read_tags(&bytes)?;
    let album = tag(&tags, "ALBUM").ok_or("The track has no album title.")?.to_string();
    let artist = tag(&tags, "ALBUMARTIST").ok_or("The track has no album artist.")?.to_string();
    Ok((album, artist))
}

/// One disc, under the album's own title, year and release group. The set's
/// release id goes: no one release of the album is known, and the back cover
/// it leads to is the box's. The disc id stays, as it is the disc's.
fn retag(dir: &Path, plan: &unbox::Plan) -> Result<(), String> {
    for file in flacs(dir)? {
        rewrite(&file, |bytes| {
            let mut tags = vergence_deadwax::flac::read_tags(bytes)?;
            set_tag(&mut tags, "ALBUM", &plan.title);
            set_tag(&mut tags, "DATE", &plan.year);
            set_tag(&mut tags, "DISCNUMBER", "1");
            set_tag(&mut tags, "DISCTOTAL", "1");
            set_tag(&mut tags, "MUSICBRAINZ_RELEASEGROUPID", &plan.release_group_id);
            tags.retain(|tag| tag.key != "MUSICBRAINZ_ALBUMID");
            vergence_deadwax::flac::write_tags(bytes, &tags)
        })?;
    }
    Ok(())
}

fn flacs(dir: &Path) -> Result<Vec<PathBuf>, String> {
    Ok(std::fs::read_dir(dir)
        .map_err(|err| format!("Could not read {} ({err}).", dir.display()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "flac"))
        .collect())
}

/// Replaces a file with what `change` makes of it: whole, or not at all.
fn rewrite(file: &Path, change: impl Fn(&[u8]) -> Result<Vec<u8>, String>) -> Result<(), String> {
    let bytes = std::fs::read(file).map_err(|err| format!("{}: {err}", file.display()))?;
    let tmp = file.with_extension("flac.retag");
    std::fs::write(&tmp, change(&bytes)?).map_err(|err| format!("{}: {err}", tmp.display()))?;
    std::fs::rename(&tmp, file).map_err(|err| format!("Could not replace {} ({err}).", file.display()))
}

fn set_tag(tags: &mut Vec<Tag>, key: &str, value: &str) {
    if let Some(tag) = tags.iter_mut().find(|tag| tag.key == key) {
        tag.value = value.to_string();
    } else {
        tags.push(Tag::new(key, value));
    }
}

fn tag<'a>(tags: &'a [Tag], key: &str) -> Option<&'a str> {
    tags.iter().find(|tag| tag.key == key).map(|tag| tag.value.as_str())
}

fn created_utc() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let time = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", time / 3600, time / 60 % 60, time % 60)
}

/// Days since 1970-01-01 to a civil date. Howard Hinnant's algorithm.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year as i32, month as u32, day as u32)
}

fn form_escape(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The year the release offers, or the one the person typed.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn year_of(release: &Json, fallback: &str) -> String {
    library::default_year(release).unwrap_or_else(|| fallback.to_string())
}

/// A release typed on the Disc page. No MusicBrainz id is written: the
/// recording is empty, and the release has no id.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn described_release(artist: &str, year: &str, album: &str, tracks: &[(i32, &str)]) -> Result<Json, String> {
    let mut list = String::new();
    for (i, (number, title)) in tracks.iter().enumerate() {
        if i > 0 {
            list.push(',');
        }
        list.push_str(&format!(
            r#"{{"position":{number},"title":{},"artist-credit":[{{"name":{},"joinphrase":""}}],"recording":{{}}}}"#,
            json_string(title),
            json_string(artist)
        ));
    }
    let count = tracks.len();
    let date = if year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()) {
        format!(r#","date":"{}-01-01""#, year)
    } else {
        String::new()
    };
    let body = format!(
        r#"{{"title":{}{date},"artist-credit":[{{"name":{},"joinphrase":""}}],"media":[{{"position":1,"track-count":{count},"tracks":[{list}]}}]}}"#,
        json_string(album),
        json_string(artist)
    );
    vergence_deadwax::json::parse(&body).map_err(|err| format!("The description could not be read ({err})."))
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use vergence_deadwax::accuraterip::{self, Block, Entry};
    use vergence_deadwax::drive::{ReadReport, ReadWindow, SECTOR_BYTES, SectorState};
    use vergence_deadwax::flac;
    use vergence_deadwax::json;
    use vergence_deadwax::session::{Pass, SessionError, TrackSource};
    use vergence_deadwax::toc::{Toc, TocTrack};

    use super::*;

    const RELEASE: &str = r#"{
      "id": "11111111-1111-4111-8111-111111111111",
      "title": "North Wind",
      "date": "1986-01-01",
      "artist-credit": [{"name": "Harbor", "joinphrase": "", "artist": {"id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"}}],
      "media": [{
        "position": 1,
        "track-count": 2,
        "tracks": [
          {"position": 1, "title": "Opening", "artist-credit": [{"name": "Harbor", "joinphrase": ""}], "recording": {}},
          {"position": 2, "title": "Channel", "artist-credit": [{"name": "Harbor", "joinphrase": ""}], "recording": {}}
        ]
      }]
    }"#;

    fn toc() -> Toc {
        Toc::new(
            vec![
                TocTrack { number: 1, start_lsn: 0, is_audio: true },
                TocTrack { number: 2, start_lsn: 6, is_audio: true },
            ],
            12,
        )
        .unwrap()
    }

    fn tone(seed: u8) -> Vec<u8> {
        let mut audio = vec![0u8; 6 * SECTOR_BYTES];
        let (frames, _) = audio.as_chunks_mut::<4>();
        for (i, frame) in frames.iter_mut().enumerate() {
            let sample = (i as u16).wrapping_mul(17).wrapping_add(u16::from(seed)) as i16;
            frame[..2].copy_from_slice(&sample.to_le_bytes());
            frame[2..].copy_from_slice(&sample.wrapping_neg().to_le_bytes());
        }
        audio
    }

    fn report(audio: &[u8]) -> ReadReport {
        let sectors = vec![SectorState::Clean; audio.len().div_ceil(SECTOR_BYTES).max(1)];
        ReadReport::finished(0, sectors, 0, 0, Duration::from_secs(1), Some(true))
    }

    struct Script {
        audio: Vec<u8>,
        reads: HashMap<i32, usize>,
    }

    impl TrackSource for Script {
        fn read_track(&mut self, number: i32, _window: &ReadWindow) -> Result<Pass, SessionError> {
            *self.reads.entry(number).or_insert(0) += 1;
            Ok(Pass { audio: self.audio.clone(), report: report(&self.audio) })
        }

        fn read_part(
            &mut self,
            _number: i32,
            _window: &ReadWindow,
            from: usize,
            to: usize,
        ) -> Result<Pass, SessionError> {
            let audio = self.audio[from..to].to_vec();
            Ok(Pass { audio: audio.clone(), report: report(&audio) })
        }
    }

    struct Boom;

    impl TrackSource for Boom {
        fn read_track(&mut self, _number: i32, _window: &ReadWindow) -> Result<Pass, SessionError> {
            Err(SessionError::new("No space left on the device"))
        }

        fn read_part(
            &mut self,
            _number: i32,
            _window: &ReadWindow,
            _from: usize,
            _to: usize,
        ) -> Result<Pass, SessionError> {
            Err(SessionError::new("No space left on the device"))
        }
    }

    /// Puts a folder where the first track's file goes, so writing it fails
    /// while the second track is being read.
    struct InTheWay {
        inner: Script,
        at: PathBuf,
    }

    impl TrackSource for InTheWay {
        fn read_track(&mut self, number: i32, window: &ReadWindow) -> Result<Pass, SessionError> {
            if number == 1 {
                std::fs::create_dir_all(self.at.join("full")).unwrap();
            }
            self.inner.read_track(number, window)
        }

        fn read_part(
            &mut self,
            number: i32,
            window: &ReadWindow,
            from: usize,
            to: usize,
        ) -> Result<Pass, SessionError> {
            self.inner.read_part(number, window, from, to)
        }
    }

    struct SaysStopped;

    impl TrackSource for SaysStopped {
        fn read_track(&mut self, _number: i32, _window: &ReadWindow) -> Result<Pass, SessionError> {
            Err(SessionError::new("the reader stopped at a bad sector"))
        }

        fn read_part(
            &mut self,
            _number: i32,
            _window: &ReadWindow,
            _from: usize,
            _to: usize,
        ) -> Result<Pass, SessionError> {
            Err(SessionError::new("the reader stopped at a bad sector"))
        }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("deadwax-run-{label}-{n}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn album(offset: Option<i32>) -> Album {
        let audio = tone(1);
        let (_, crc1) = accuraterip::checksum(&audio, true, false).unwrap();
        let (_, crc2) = accuraterip::checksum(&audio, false, true).unwrap();
        let release = json::parse(RELEASE).unwrap();
        let medium = release.get("media").and_then(JsonRead::as_array).unwrap()[0].clone();
        Album {
            toc: toc(),
            release,
            medium,
            year: "1986".into(),
            cue: Album::cue_from_toc(&toc(), &BTreeMap::new()),
            copy_permitted: BTreeSet::new(),
            blocks: vec![Block {
                track_count: 2,
                id1: 1,
                id2: 2,
                cddb: 3,
                tracks: vec![
                    Entry { confidence: 8, crc: crc1, frame450_crc: 0 },
                    Entry { confidence: 8, crc: crc2, frame450_crc: 0 },
                ],
            }],
            absent: false,
            offset,
            drive: "test drive".into(),
            is_cdr: None,
            speed_limit: None,
            gaps_read: false,
            folder_artist: None,
            keep_disambiguation: false,
        }
    }

    fn text(library: &Path, extra: &str) -> String {
        format!("[deadwax]\nlibrary = \"{}\"\n{extra}", library.display())
    }

    #[test]
    fn the_lookup_names_itself_and_nothing_personal() {
        assert!(AGENT.starts_with("Deadwax-for-Vergence/"));
        assert!(AGENT.contains("( https://github.com/gsa700/vergence )"));
        assert!(!AGENT.to_lowercase().contains("marginal"));
        assert!(!AGENT.contains('@'));
        let disc = disc_url("abc");
        assert!(disc.contains("/discid/abc?"));
        assert!(disc.starts_with("https://musicbrainz.org/"));
        let release = release_url("abc");
        assert!(release.contains("/release/abc?"));
        assert!(release.contains("recording-level-rels+work-rels+work-level-rels+artist-rels"));
        assert!(release.contains("isrcs"));
        assert!(
            search_url("A B", None, "C/D").contains("query=artist%3A%22A%20B%22%20AND%20releasegroup%3A%22C%2FD%22")
        );
        let band = "11111111-2222-4333-8444-555555555555";
        let by_id = search_url("Harbor", Some(band), "North \"Wind\"");
        assert!(by_id.contains(&format!("query=arid%3A{band}%20AND%20releasegroup%3A%22North%20Wind%22")), "{by_id}");
        assert!(search_url("Harbor", Some("x OR y"), "North Wind").contains("query=artist%3A%22Harbor%22"));
        assert!(!drive_allowed(true, "/home/someone"));
        assert!(!drive_allowed(false, "/tmp/vergence-headless/home"));
        assert!(drive_allowed(false, "/home/someone"));
        assert_eq!(speed_of(0), None);
        assert_eq!(speed_of(3), Some(4));
        assert_eq!(speed_of(9), None);
        let release = json::parse(RELEASE).unwrap();
        assert_eq!(year_of(&release, "1970"), "1986");
        assert_eq!(year_of(&json::parse("{}").unwrap(), "1970"), "1970");
        let described = described_release("A \"B\"", "1986", "C\\D", &[(1, "E")]).unwrap();
        let sample = release::for_track(
            &described,
            described.get("media").and_then(JsonRead::as_array).unwrap().first().unwrap(),
            1,
            None,
            None,
        )
        .unwrap();
        assert!(sample.iter().all(|tag| !tag.key.starts_with("MUSICBRAINZ")));
        assert_eq!(tag(&sample, "ALBUM"), Some("C\\D"));
        assert_eq!(tag(&sample, "ARTIST"), Some("A \"B\""));
    }

    #[test]
    fn settings_at_the_start_decide_the_files_and_an_existing_folder_is_kept() {
        let scratch = Scratch::new("files");
        let album = album(Some(48));
        let choices = choices_from(&text(&scratch.0, "cue = false\nm3u = false\nreplay-gain = false\neject = false\n"));
        assert!(!choices.filing.cue && !choices.filing.m3u && !choices.filing.replay_gain);
        assert_eq!(choices.one_read, Some(one_read::DEFAULT_CONFIDENCE));
        let handle = Handle::new();
        let mut source = Script { audio: tone(1), reads: HashMap::new() };
        let outcome = execute(&album, &choices, &mut source, &handle, false, None, None);
        let Outcome::Filed { directory, eject, all_ok } = outcome else { panic!("{:?}", handle.snapshot()) };
        assert!(all_ok);
        assert!(!eject);
        assert!(directory.ends_with("Harbor/1986 - North Wind"));
        assert!(directory.join("Harbor - North Wind.log").is_file());
        let contents = std::fs::read_to_string(directory.join("Harbor - North Wind.toc")).unwrap();
        assert!(contents.starts_with("CD_DA\n") && contents.matches("TRACK AUDIO").count() == 2, "{contents}");
        assert!(!directory.join("Harbor - North Wind.cue").exists());
        assert!(!directory.join("Harbor - North Wind.m3u").exists());
        let log = std::fs::read_to_string(directory.join("Harbor - North Wind.log")).unwrap();
        assert!(log.contains("Read offset correction: 48"), "{log}");
        assert!(!log.contains("offset correction: 667"), "{log}");
        assert!(handle.snapshot().log.iter().any(|line| line.contains("accurate")));
        assert!(handle.snapshot().log.iter().all(|line| !line.contains("ReplayGain")));
        let flac_bytes = std::fs::read(directory.join("Harbor - 01 - Opening.flac")).unwrap();
        let tags = flac::read_tags(&flac_bytes).unwrap();
        assert!(tags.iter().all(|tag| !tag.key.starts_with("REPLAYGAIN")));
        assert_eq!(source.reads[&1], 1);

        let again = execute(&album, &choices, &mut source, &Handle::new(), false, None, None);
        assert_eq!(again, Outcome::Held(Held::Already { place: directory.display().to_string() }));
        assert!(directory.join("Harbor - 01 - Opening.flac").is_file());
    }

    #[test]
    fn the_reason_for_no_back_cover_is_kept_for_intake() {
        let log = |line: &str| vec!["No front cover reachable; ripping without it.".to_string(), line.to_string()];
        assert_eq!(back_note(&log("No back cover: the archive has none.")).as_deref(), Some("The archive has none."));
        assert_eq!(
            back_note(&log("The back cover could not be saved (full).")).as_deref(),
            Some("The back cover could not be saved (full).")
        );
        assert_eq!(back_note(&log("Ripped.")), None);
    }

    #[test]
    fn a_damaged_sector_has_a_line_when_it_begins_and_one_when_it_ends() {
        let handle = Handle::new();
        handle.push("Track 3: reading.");
        let status = |attempt, result| RetryStatus { sector: 9_000, attempt, tries: 20, damaged: 1, result };
        handle.note_retry(status(1, None));
        handle.note_retry(status(2, None));
        handle.note_retry(status(2, Some(SectorState::Recovered)));
        let state = handle.snapshot();
        assert!(state.trouble);
        assert_eq!(
            state.log,
            [
                "Track 3: reading.",
                "Track 3: damaged sector 1 (sector 9000), reading it again, up to 20 tries",
                "Track 3: damaged sector 1 recovered after 2 tries",
            ]
        );
        for _ in 0..500 {
            handle.push("more");
        }
        assert_eq!(handle.snapshot().log.len(), LOG_LINES);
    }

    #[test]
    fn a_spelling_already_in_the_library_is_used_before_the_folder_is_made() {
        let scratch = Scratch::new("spell");
        let kept = scratch.0.join("Harbour").join("1980 - Kept");
        std::fs::create_dir_all(&kept).unwrap();
        let encoded = flac::encode(&[0u8; 16], "test").unwrap();
        let tagged = flac::write_tags(
            &encoded,
            &[
                vergence_deadwax::library::Tag::new(
                    "MUSICBRAINZ_ALBUMARTISTID",
                    "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
                ),
                vergence_deadwax::library::Tag::new("ALBUMARTIST", "Harbour"),
            ],
        )
        .unwrap();
        std::fs::write(kept.join("a.flac"), &tagged).unwrap();
        let album = album(Some(48));
        assert!(album.folder_artist.is_none());
        let choices = choices_from(&text(&scratch.0, "cue = false\nm3u = false\nreplay-gain = false\neject = false\n"));
        let outcome = execute(
            &album,
            &choices,
            &mut Script { audio: tone(1), reads: HashMap::new() },
            &Handle::new(),
            false,
            None,
            None,
        );
        let Outcome::Filed { directory, .. } = outcome else { panic!("spelling") };
        assert!(directory.ends_with("Harbour/1986 - North Wind"), "{}", directory.display());
        assert!(!scratch.0.join("Harbor").exists());
        let filed = flac::read_tags(&std::fs::read(directory.join("Harbour - 01 - Opening.flac")).unwrap()).unwrap();
        assert_eq!(tag(&filed, "ALBUMARTIST"), Some("Harbour"));

        let dash_root = Scratch::new("dash");
        let earlier = dash_root.0.join("Harbour").join("1980 - Kept");
        std::fs::create_dir_all(&earlier).unwrap();
        std::fs::write(earlier.join("a.flac"), &tagged).unwrap();
        let dash = choices_from(&text(
            &dash_root.0,
            "folder-style = \"artist-dash-album\"\ncue = false\nm3u = false\nreplay-gain = false\neject = false\n",
        ));
        assert_eq!(dash.filing.folder, vergence_deadwax::filing::FolderStyle::ArtistDashAlbum);
        let outcome = execute(
            &album,
            &dash,
            &mut Script { audio: tone(1), reads: HashMap::new() },
            &Handle::new(),
            false,
            None,
            None,
        );
        let Outcome::Filed { directory, .. } = outcome else { panic!("dash") };
        assert!(directory.ends_with("Harbor - North Wind"), "{}", directory.display());
        assert!(!directory.to_string_lossy().contains("Harbour"));
    }

    #[test]
    fn twice_reads_every_track_twice_and_the_switches_that_are_on_write_their_files() {
        let scratch = Scratch::new("twice");
        let album = album(Some(48));
        let choices = choices_from(&text(&scratch.0, "reading = \"twice\"\n"));
        assert!(choices.one_read.is_none());
        assert!(choices.filing.cue && choices.filing.m3u && choices.filing.replay_gain);
        assert!(choices.eject_after && choices.post_rip);
        let handle = Handle::new();
        let mut source = Script { audio: tone(1), reads: HashMap::new() };
        let outcome = execute(&album, &choices, &mut source, &handle, false, None, None);
        let Outcome::Filed { directory, eject, all_ok } = outcome else { panic!("{:?}", handle.snapshot()) };
        assert!(all_ok && eject);
        assert_eq!(source.reads[&1], 2);
        assert_eq!(source.reads[&2], 2);
        assert!(directory.join("Harbor - North Wind.cue").is_file());
        assert!(directory.join("Harbor - North Wind.m3u").is_file());
        assert!(handle.snapshot().log.iter().any(|line| line.contains("ReplayGain")));
    }

    #[test]
    fn without_an_offset_nothing_is_filed_and_nothing_is_called_accurate() {
        let scratch = Scratch::new("offset");
        let album = album(None);
        let choices = choices_from(&text(&scratch.0, ""));
        let handle = Handle::new();
        let mut source = Script { audio: tone(1), reads: HashMap::new() };
        let outcome = execute(&album, &choices, &mut source, &handle, false, None, None);
        assert_eq!(outcome, Outcome::Held(Held::NoOffset));
        assert!(source.reads.is_empty());
        assert!(!scratch.0.join("Harbor").exists());
        let log = handle.snapshot().log.join("\n");
        assert!(log.contains("not called accurate"), "{log}");
        assert!(!log.to_lowercase().contains("accurate ("));
    }

    #[test]
    fn a_stop_leaves_the_folder_and_only_a_yes_removes_that_folder() {
        let scratch = Scratch::new("stop");
        let album = album(Some(48));
        let choices = choices_from(&text(&scratch.0, ""));
        let handle = Handle::new();
        handle.stop();
        assert!(handle.stop_flag().load(Ordering::Relaxed));
        assert!(handle.snapshot().log.iter().any(|line| line == STOPPING));
        let mut source = Script { audio: tone(1), reads: HashMap::new() };
        let outcome = execute(&album, &choices, &mut source, &handle, false, None, None);
        let Outcome::Stopped { folder: Some(folder) } = outcome else { panic!("{:?}", handle.snapshot()) };
        assert!(folder.is_dir());
        assert!(!removal(false, &folder, &folder, &choices.library).unwrap());
        assert!(folder.is_dir());
        let other = scratch.0.join("other");
        std::fs::create_dir(&other).unwrap();
        assert!(removal(true, &other, &folder, &choices.library).is_err());
        assert!(other.is_dir());
        assert!(removal(true, &folder, &folder, &choices.library).unwrap());
        assert!(!folder.exists());
        assert!(other.is_dir());
    }

    #[test]
    fn pre_emphasis_on_the_disc_is_in_the_cue_the_log_and_the_words() {
        let scratch = Scratch::new("emphasis");
        let mut album = album(Some(48));
        assert_eq!(disc_words(&album.cue), "Audio CD");
        assert_eq!(emphasis_line(&album.cue), None);
        // Track 1 permits copying and nothing else. Track 2 has both bits.
        album.cue = Album::cue_from_toc(&toc(), &BTreeMap::from([(1, 0x02), (2, 0x03)]));
        assert_eq!(disc_words(&album.cue), "Audio CD, pre-emphasis on 1 track");
        let choices = choices_from(&text(&scratch.0, ""));
        let handle = Handle::new();
        let mut source = Script { audio: tone(1), reads: HashMap::new() };
        let outcome = execute(&album, &choices, &mut source, &handle, false, None, None);
        let Outcome::Filed { directory, .. } = outcome else { panic!("{:?}", handle.snapshot()) };
        let cue = std::fs::read_to_string(directory.join("Harbor - North Wind.cue")).unwrap();
        assert_eq!(cue.matches("FLAGS PRE").count(), 1, "{cue}");
        assert!(cue.find("TRACK 02").unwrap() < cue.find("FLAGS PRE").unwrap(), "{cue}");
        let log = std::fs::read_to_string(directory.join("Harbor - North Wind.log")).unwrap();
        assert_eq!(log.matches("Pre-emphasis: true").count(), 1, "{log}");
        assert!(handle.snapshot().log.iter().any(|line| line.starts_with("Pre-emphasis on track 2:")));

        album.cue = Album::cue_from_toc(&toc(), &BTreeMap::from([(1, 0x01), (2, 0x01)]));
        assert_eq!(disc_words(&album.cue), "Audio CD, pre-emphasis");
        assert!(emphasis_line(&album.cue).unwrap().starts_with("Pre-emphasis on every track:"));
    }

    #[test]
    fn the_discs_codes_are_in_the_cue_and_the_tags_and_a_missing_one_is_said() {
        let scratch = Scratch::new("codes");
        let mut album = album(Some(48));
        let mut codes = DiscCodes {
            catalog: Some("0123456789012".into()),
            isrcs: BTreeMap::from([(2, "ZZABC9900002".to_string())]),
            isrcs_unread: vec![1],
            gaps: BTreeMap::from([(2, 1)]),
            ..DiscCodes::default()
        };
        add_codes(&mut album.cue, &codes);
        let choices = choices_from(&text(&scratch.0, ""));
        let mut source = Script { audio: tone(1), reads: HashMap::new() };
        let outcome = execute(&album, &choices, &mut source, &Handle::new(), false, None, None);
        let Outcome::Filed { directory, .. } = outcome else { panic!("{outcome:?}") };
        let cue = std::fs::read_to_string(directory.join("Harbor - North Wind.cue")).unwrap();
        assert!(cue.contains("CATALOG 0123456789012\n"), "{cue}");
        assert_eq!(cue.matches("ISRC").count(), 1, "{cue}");
        assert!(cue.find("TRACK 02").unwrap() < cue.find("ISRC ZZABC9900002").unwrap(), "{cue}");
        assert_eq!(cue.matches("INDEX 00").count(), 1, "{cue}");
        let tagged = std::fs::read_dir(&directory)
            .unwrap()
            .filter_map(|entry| std::fs::read(entry.unwrap().path()).ok())
            .filter(|bytes| bytes.starts_with(b"fLaC") && bytes.windows(17).any(|w| w == b"ISRC=ZZABC9900002"))
            .count();
        assert_eq!(tagged, 1);

        assert_eq!(
            codes_line(&codes, 2),
            "Catalog number 0123456789012; ISRCs on 1 of 2 tracks; a gap before 1 track. Track 1's ISRC could not be read for certain, so it is left out."
        );
        codes.gaps_unread = vec![1, 2];
        codes.isrcs_unread.clear();
        assert!(
            codes_line(&codes, 2)
                .ends_with("The gaps of tracks 1, 2 could not be read for certain, so they are left out.")
        );
        assert_eq!(codes_line(&DiscCodes::default(), 2), "No catalog number; no ISRCs on this disc; no gaps.");

        codes.pre_emphasis = [2].into();
        add_codes(&mut album.cue, &codes);
        assert_eq!(disc_words(&album.cue), "Audio CD, pre-emphasis on 1 track");
    }

    #[test]
    fn a_track_that_cannot_be_written_fails_the_rip_though_the_next_was_read() {
        let scratch = Scratch::new("behind");
        let album = album(Some(48));
        let choices = choices_from(&text(&scratch.0, ""));
        let at = album_dir(&album, &choices).unwrap().join("Harbor - 01 - Opening.flac");
        let mut source = InTheWay { inner: Script { audio: tone(1), reads: HashMap::new() }, at };
        let outcome = execute(&album, &choices, &mut source, &Handle::new(), false, None, None);
        let Outcome::Failed { message, folder: Some(folder) } = outcome else { panic!("{outcome:?}") };
        assert!(message.contains("Opening"), "{message}");
        assert_eq!(source.inner.reads.get(&2), Some(&1), "the second track was read meanwhile");
        assert!(!folder.join("North Wind.log").exists() && !folder.join("Harbor - North Wind.log").exists());
    }

    #[test]
    fn a_failed_read_keeps_its_folder_and_the_word_stopped_is_not_a_stop() {
        let scratch = Scratch::new("fail");
        let album = album(Some(48));
        let choices = choices_from(&text(&scratch.0, ""));
        let outcome = execute(&album, &choices, &mut Boom, &Handle::new(), false, None, None);
        let Outcome::Failed { message, folder: Some(folder) } = outcome else { panic!("failed") };
        assert!(message.contains("No space"));
        assert!(folder.is_dir());
        assert!(removal(true, &folder, &folder, &choices.library).unwrap());
        assert!(!folder.exists());

        let scratch = Scratch::new("word");
        let choices = choices_from(&text(&scratch.0, ""));
        let outcome = execute(&album, &choices, &mut SaysStopped, &Handle::new(), false, None, None);
        let Outcome::Failed { message, folder: Some(folder) } = outcome else { panic!("word") };
        assert!(message.to_lowercase().contains("stopped"));
        assert!(folder.is_dir());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_disc_id_in_a_rip_log_is_already_in_the_library() {
        let scratch = Scratch::new("seen");
        let album = album(Some(48));
        let id = disc_id::musicbrainz(&album.toc);
        let existing = scratch.0.join("Kept").join("1980 - Other");
        let decoy = scratch.0.join("Kept").join("1981 - Mention");
        std::fs::create_dir_all(&existing).unwrap();
        std::fs::create_dir_all(&decoy).unwrap();
        std::fs::write(decoy.join("note.log"), format!("see MusicBrainz Disc ID: {id} later\n")).unwrap();
        std::fs::write(existing.join("kept.log"), format!("MusicBrainz Disc ID: {id}\n")).unwrap();
        let choices = choices_from(&text(&scratch.0, ""));
        let outcome = execute(
            &album,
            &choices,
            &mut Script { audio: tone(1), reads: HashMap::new() },
            &Handle::new(),
            false,
            None,
            None,
        );
        assert_eq!(outcome, Outcome::Held(Held::Already { place: existing.display().to_string() }));
        assert!(!scratch.0.join("Harbor").exists());
    }

    #[test]
    fn finish_the_new_album_retags_a_set_and_renames_its_folder() {
        let scratch = Scratch::new("set");
        let mut album = album(Some(48));
        let release = json::parse(
            r#"{
              "id": "22222222-2222-4222-8222-222222222222",
              "title": "Collection",
              "date": "1986-01-01",
              "artist-credit": [{"name": "Harbor", "joinphrase": ""}],
              "media": [
                {"position": 1, "title": "Other", "track-count": 1, "tracks": []},
                {"position": 2, "title": "North Wind", "track-count": 2, "tracks": [
                  {"position": 1, "title": "Opening", "artist-credit": [{"name": "Harbor", "joinphrase": ""}], "recording": {}},
                  {"position": 2, "title": "Channel", "artist-credit": [{"name": "Harbor", "joinphrase": ""}], "recording": {}}
                ]}
              ]
            }"#,
        )
        .unwrap();
        album.medium = release.get("media").and_then(JsonRead::as_array).unwrap()[1].clone();
        album.release = release;
        let choices = choices_from(&text(&scratch.0, ""));
        let search = json::parse(
            r#"{"release-groups": [{
              "id": "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
              "title": "North Wind",
              "first-release-date": "1976-03-01",
              "score": 100
            }]}"#,
        )
        .unwrap();
        let handle = Handle::new();
        let outcome = execute(
            &album,
            &choices,
            &mut Script { audio: tone(1), reads: HashMap::new() },
            &handle,
            true,
            Some(&search),
            None,
        );
        let Outcome::Filed { directory, all_ok, .. } = outcome else { panic!("{:?}", handle.snapshot()) };
        assert!(all_ok);
        assert!(directory.ends_with("1976 - North Wind"), "{}", directory.display());
        let flac_bytes = std::fs::read_dir(&directory)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|ext| ext == "flac"))
            .unwrap();
        let tags = flac::read_tags(&std::fs::read(&flac_bytes).unwrap()).unwrap();
        assert_eq!(tag(&tags, "ALBUM"), Some("North Wind"));
        assert_eq!(tag(&tags, "DATE"), Some("1976"));
        assert_eq!(tag(&tags, "DISCNUMBER"), Some("1"));
        assert_eq!(tag(&tags, "DISCTOTAL"), Some("1"));
        assert_eq!(tag(&tags, "MUSICBRAINZ_RELEASEGROUPID"), Some("dddddddd-dddd-4ddd-8ddd-dddddddddddd"));
        assert_eq!(tag(&tags, "MUSICBRAINZ_ALBUMID"), None);
        assert!(tag(&tags, "MUSICBRAINZ_DISCID").is_some());
        assert!(handle.snapshot().log.iter().any(|line| line.contains("still the set's")));

        let scratch_own = Scratch::new("own-front");
        let handle = Handle::new();
        handle.set_cover(Arc::new(SavedCover { jpeg: b"\xFF\xD8\xFFbox".to_vec(), image: None }));
        let outcome = file_album(
            &album,
            &choices_from(&text(&scratch_own.0, "")),
            &mut Script { audio: tone(1), reads: HashMap::new() },
            &handle,
            true,
            &Original {
                search: Some(&search),
                again: &|| panic!("asked again with an answer in hand"),
                front: &|group| {
                    assert_eq!(group, "dddddddd-dddd-4ddd-8ddd-dddddddddddd");
                    Some(Arc::new(SavedCover { jpeg: b"\xFF\xD8\xFFown".to_vec(), image: None }))
                },
            },
            None,
        );
        let Outcome::Filed { directory, .. } = outcome else { panic!("own front") };
        assert_eq!(std::fs::read(directory.join("cover.jpg")).unwrap(), b"\xFF\xD8\xFFown");
        for file in flacs(&directory).unwrap() {
            let bytes = std::fs::read(file).unwrap();
            let holds = |image: &[u8]| bytes.windows(image.len()).any(|part| part == image);
            assert!(holds(b"\xFF\xD8\xFFown") && !holds(b"\xFF\xD8\xFFbox"));
        }

        // No answer before the rip: asked again after it, and filed all the same.
        let scratch_late = Scratch::new("late");
        let outcome = file_album(
            &album,
            &choices_from(&text(&scratch_late.0, "")),
            &mut Script { audio: tone(1), reads: HashMap::new() },
            &Handle::new(),
            true,
            &Original { search: None, again: &|| Some(search.clone()), front: &|_| None },
            None,
        );
        let Outcome::Filed { directory, .. } = outcome else { panic!("late") };
        assert!(directory.ends_with("1976 - North Wind"), "{}", directory.display());

        let scratch_left = Scratch::new("left");
        let left = choices_from(&text(&scratch_left.0, "post-rip = false\n"));
        let outcome = execute(
            &album,
            &left,
            &mut Script { audio: tone(1), reads: HashMap::new() },
            &Handle::new(),
            true,
            Some(&search),
            None,
        );
        let Outcome::Filed { directory, .. } = outcome else { panic!("left") };
        assert!(directory.to_string_lossy().contains("(Disc 2 of 2)"), "{}", directory.display());
    }
}
