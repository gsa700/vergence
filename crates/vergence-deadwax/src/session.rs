//! One rip, written into a library folder from audio the caller already has.
//!
//! Preparing the disc, choosing the release, and fetching AccurateRip or a
//! cover open a drive or a socket. Those stay with the caller. What is here
//! is the writing step: a track is kept after one read when AccurateRip
//! agrees and the edges it skips come back the same, and otherwise until two
//! reads agree or the reads are voted. The folder is refused when it already
//! exists. FLAC, the cue, the playlist and the log are written there.
//! A FLAC is written beside its final name and checked by reading that file
//! back. It takes the final name only after the check. ReplayGain tags are
//! written the same way, so a failed write leaves the ripped file as it was.
//! The cover goes into each file as it is written, when the filing asks for
//! that. The back cover is the caller's to fetch. The `.toc` text is written only when
//! the caller has it, because the subchannel reader is not in this crate.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::accuraterip::{self, Block, Verdict};
use crate::audio;
use crate::disc_id;
use crate::drive::{self, ReadReport, ReadWindow, SectorState};
use crate::filing::Filing;
use crate::flac;
use crate::json::{Json, JsonRead};
use crate::library::{self, Tag};
use crate::loudness::{self, LoudnessMeter};
use crate::names;
use crate::one_read;
use crate::release;
use crate::rip_log::{self, ArEntry, LogDisc, LogTrack};
use crate::sidecars::{self, CueDisc, SidecarTrack};
use crate::toc::{Toc, TocTrack};

/// The rip log's extraction engine. `version` is this build's version, in
/// the same place the C# puts its assembly version: `Deadwax {version} secure read ...`.
pub fn engine(version: &str) -> String {
    format!("Deadwax {version} secure read (Linux SG_IO, C2)")
}

type PassFinished<'a> = &'a mut dyn FnMut(i32, &str, &ReadReport);

/// Whether this rip checks AccurateRip. The caller already fetched, or decided not to.
#[derive(Debug, Clone, Copy)]
pub enum Pressings<'a> {
    /// Do not check. Nothing is said about the database.
    Off,
    /// The disc is not in the database.
    Absent,
    /// The pressings on file.
    OnFile(&'a [Block]),
}

/// One finished read of a track, or of an edge of it.
#[derive(Debug, Clone)]
pub struct Pass {
    pub audio: Vec<u8>,
    pub report: ReadReport,
}

/// Where a track's audio comes from. A rip does not open a drive: the caller
/// does, and can stop a read with the reader's own hook. [`crate::drive::ReadWindow::part`]
/// is how an edge is chosen. The window handed here is that choice.
pub trait TrackSource {
    fn read_track(&mut self, number: i32, window: &ReadWindow) -> Result<Pass, SessionError>;
    fn read_part(&mut self, number: i32, window: &ReadWindow, from: usize, to: usize) -> Result<Pass, SessionError>;
}

/// News from the rip, on the thread that is writing it.
#[derive(Default)]
pub struct Hooks<'a> {
    pub say: Option<&'a mut dyn FnMut(&str)>,
    pub pass_finished: Option<PassFinished<'a>>,
    pub track_finished: Option<&'a mut dyn FnMut(&RippedTrack)>,
    /// Asked before each track and before each pass. A read already started
    /// is the source's to stop.
    pub stop: Option<&'a mut dyn FnMut() -> bool>,
}

/// What to file, and the disc it belongs to. The release is a saved answer.
pub struct RipRequest<'a> {
    pub toc: &'a Toc,
    pub release: &'a Json,
    pub medium: &'a Json,
    pub library: &'a Path,
    pub year: &'a str,
    pub offset_samples: i32,
    pub filing: Filing,
    pub cue: &'a CueDisc,
    pub pressings: Pressings<'a>,
    pub cover: Option<&'a [u8]>,
    /// The spelling already used in the library, when it differs from the release.
    pub folder_artist: Option<&'a str>,
    pub keep_disambiguation: bool,
    /// Reads of one track, in all, while looking for two that agree.
    pub max_passes: i32,
    /// A first read that matches with at least this many rips is kept.
    /// None reads every track at least twice.
    pub one_read: Option<i32>,
    pub drive: &'a str,
    pub gap_detection: &'a str,
    /// None when the drive was not asked. The log line is written only then.
    pub is_cdr: Option<bool>,
    pub speed_limit: Option<i32>,
    pub version: &'a str,
    pub created_utc: &'a str,
    /// The `.toc` beside the album, when the caller has read the subchannel.
    pub toc_text: Option<&'a str>,
}

/// One track that was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RippedTrack {
    pub number: i32,
    pub file: PathBuf,
    pub copy_ok: bool,
    pub passes: i32,
    pub crc: u32,
    pub verdict: Verdict,
}

/// The album folder and the tracks written into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RipResult {
    pub album_directory: PathBuf,
    pub tracks: Vec<RippedTrack>,
}

impl RipResult {
    pub fn all_ok(&self) -> bool {
        self.tracks.iter().all(|track| track.copy_ok)
    }
}

/// A stop the person confirmed, or a rip that failed. The kind is the
/// difference: the words are not. A folder created before either is left
/// as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Stopped,
    Failed,
}

/// Why a rip stopped. A folder created before the failure is left as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionError {
    message: String,
    kind: ErrorKind,
}

impl SessionError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), kind: ErrorKind::Failed }
    }

    /// The person confirmed a stop. The sentence stays the one the tests look for.
    pub fn stopped() -> Self {
        Self { message: "The rip was stopped.".into(), kind: ErrorKind::Stopped }
    }

    pub fn is_stopped(&self) -> bool {
        self.kind == ErrorKind::Stopped
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SessionError {}

impl From<String> for SessionError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

/// Files the album. An existing folder is left untouched.
pub fn rip(
    request: &RipRequest<'_>,
    source: &mut dyn TrackSource,
    hooks: &mut Hooks<'_>,
) -> Result<RipResult, SessionError> {
    if request.max_passes < 1 {
        return Err(SessionError::new("A rip needs at least one pass."));
    }
    let audio_tracks = audio_tracks(request.toc);
    if audio_tracks.is_empty() {
        return Err(SessionError::new("The disc has no audio tracks."));
    }
    let disc_id = disc_id::musicbrainz(request.toc);
    let sample = release::for_track(request.release, request.medium, audio_tracks[0].number, Some(&disc_id), None)?;
    let album = required_tag(&sample, "ALBUM")?;
    let credited = required_tag(&sample, "ALBUMARTIST")?;
    let album_artist = request.folder_artist.unwrap_or(credited).to_string();
    let disc_title = release::disc_title(request.release, request.medium, request.keep_disambiguation)?;
    let album_dir = names::album_path(request.filing.folder, request.library, &album_artist, request.year, &disc_title);
    let album_text = path_text(&album_dir)?.to_string();
    let library_text = path_text(request.library)?;
    if !names::is_inside(library_text, &album_text) {
        return Err(SessionError::new(format!(
            "{album_text} is not inside the library {library_text}; the release's names would file it elsewhere. Not ripping."
        )));
    }
    if album_dir.is_dir() {
        return Err(SessionError::new(format!("{album_text} already exists; not writing over it.")));
    }

    say(hooks, &format!("{album_artist} - {disc_title} ({}) -> {album_text}", request.year));
    match request.pressings {
        Pressings::Off => {}
        Pressings::Absent => say(hooks, "AccurateRip: not in the database."),
        Pressings::OnFile(blocks) => say(hooks, &format!("AccurateRip: {} pressing(s) on file.", blocks.len())),
    }
    std::fs::create_dir_all(&album_dir)
        .map_err(|err| SessionError::new(format!("Could not create {album_text} ({err}).")))?;
    write_cover(request, &album_dir, hooks)?;
    let front = front_to_embed(request, hooks);

    let blocks = match request.pressings {
        Pressings::OnFile(blocks) => Some(blocks),
        Pressings::Off | Pressings::Absent => None,
    };
    let mut ripped = Vec::new();
    let mut log_tracks = Vec::new();
    let mut sidecar_tracks = Vec::new();
    let mut loudness = Vec::new();

    // The drive goes on to the next track while this one is written and
    // checked. Any error leaves the scope only after that file is done.
    std::thread::scope(|scope| -> Result<(), SessionError> {
        let mut behind: Option<Behind<'_>> = None;
        for (index, track) in audio_tracks.iter().enumerate() {
            ensure_running(hooks)?;
            let number = track.number;
            let sectors = track_sectors(request.toc, number)?;
            let cue_track = request
                .cue
                .tracks
                .iter()
                .find(|item| item.number == number)
                .ok_or_else(|| SessionError::new(format!("The cue has no track {number}.")))?;
            let is_first = number == audio_tracks[0].number;
            let is_last = number == audio_tracks[audio_tracks.len() - 1].number;
            let settled = settle_track(
                SettleIn {
                    toc: request.toc,
                    track,
                    index,
                    number,
                    is_first,
                    is_last,
                    offset: request.offset_samples,
                    max_passes: request.max_passes,
                    one_read: request.one_read,
                    blocks,
                },
                source,
                hooks,
            )?;

            let isrc = cue_track.isrc.as_deref();
            let tags = library::apply(
                &release::for_track(request.release, request.medium, number, Some(&disc_id), isrc)?,
                request.year,
                request.folder_artist,
            );
            let title = required_tag(&tags, "TITLE")?.to_string();
            let artist = tag_value(&tags, "ARTIST").map(str::to_string);
            let file_name = names::track(request.filing.track, &album_artist, number, &title);
            let path = album_dir.join(&file_name);
            // One track behind at most, so no more than two are held in memory.
            if let Some(earlier) = behind.take() {
                finish_behind(earlier, &mut log_tracks, &mut loudness)?;
            }

            let seconds = f64::from(sectors) / f64::from(Toc::SECTORS_PER_SECOND);
            let speed = seconds / settled.elapsed.as_secs_f64().max(0.001);
            log_tracks.push(LogTrack {
                number,
                file_name: library_relative(request.library, &path),
                peak: 0.0, // finish_behind puts it here
                pre_emphasis: cue_track.pre_emphasis,
                speed,
                test_crc: settled.test_crc,
                copy_crc: settled.copy_crc,
                repairs: settled.repairs,
                skipped_sectors: settled.skips,
                v1: ar_entry(blocks, index, settled.v1, settled.verdict.v1_confidence),
                v2: ar_entry(blocks, index, settled.v2, settled.verdict.v2_confidence),
                status: settled.status.clone(),
                reads: Some(settled.reads.clone()),
                read_once: settled.read_once,
            });
            sidecar_tracks.push(SidecarTrack {
                number,
                file_name: file_name.clone(),
                title,
                performer: artist,
                sectors,
            });
            let (version, measure, to) = (request.version, request.filing.replay_gain, path.clone());
            let audio = settled.audio;
            behind = Some(scope.spawn(move || {
                write_flac(&to, &audio, &tags, front, version)?;
                let meter = measure.then(|| {
                    let mut meter = LoudnessMeter::new();
                    meter.add(&audio);
                    (to, meter)
                });
                Ok(Written { index, peak: peak(&audio), meter })
            }));
            let result = RippedTrack {
                number,
                file: path,
                copy_ok: settled.agreed,
                passes: settled.passes,
                crc: settled.copy_crc.unwrap_or(settled.test_crc),
                verdict: settled.verdict,
            };
            if let Some(finished) = hooks.track_finished.as_mut() {
                finished(&result);
            }
            let how = if settled.read_once { "one read".to_string() } else { format!("{} pass(es)", settled.passes) };
            let accurate = if settled.verdict.is_accurate() {
                format!("accurate ({} rips)", settled.verdict.confidence())
            } else if blocks.is_none() {
                "not in AccurateRip".to_string()
            } else {
                "no AccurateRip match".to_string()
            };
            say(hooks, &format!("Track {number}: {}, {how}, {accurate}", settled.status));
            ripped.push(result);
        }
        if let Some(last) = behind.take() {
            finish_behind(last, &mut log_tracks, &mut loudness)?;
        }
        Ok(())
    })?;

    if front.is_some() {
        say(hooks, &format!("Front cover embedded in {} files.", ripped.len()));
    }
    if request.filing.replay_gain && !loudness.is_empty() {
        write_replay_gain(&loudness, hooks)?;
    }
    write_sidecars(
        request,
        &album_dir,
        &AlbumNames { artist: &album_artist, album, disc_title: &disc_title },
        &sidecar_tracks,
        &log_tracks,
    )?;
    Ok(RipResult { album_directory: album_dir, tracks: ripped })
}

/// A track's file, written and checked while the next track is read.
struct Written {
    index: usize,
    peak: f64,
    meter: Option<(PathBuf, LoudnessMeter)>,
}

type Behind<'scope> = std::thread::ScopedJoinHandle<'scope, Result<Written, SessionError>>;

fn finish_behind(
    behind: Behind<'_>,
    log_tracks: &mut [LogTrack],
    loudness: &mut Vec<(PathBuf, LoudnessMeter)>,
) -> Result<(), SessionError> {
    let written = behind.join().map_err(|_| SessionError::new("Writing a track stopped unexpectedly."))??;
    if let Some(entry) = log_tracks.get_mut(written.index) {
        entry.peak = written.peak;
    }
    loudness.extend(written.meter);
    Ok(())
}

struct SettleIn<'a> {
    toc: &'a Toc,
    track: &'a TocTrack,
    index: usize,
    number: i32,
    is_first: bool,
    is_last: bool,
    offset: i32,
    max_passes: i32,
    one_read: Option<i32>,
    blocks: Option<&'a [Block]>,
}

struct Settled {
    audio: Vec<u8>,
    agreed: bool,
    read_once: bool,
    passes: i32,
    test_crc: u32,
    copy_crc: Option<u32>,
    repairs: i32,
    skips: i32,
    elapsed: Duration,
    verdict: Verdict,
    v1: u32,
    v2: u32,
    status: String,
    reads: String,
}

fn settle_track(
    input: SettleIn<'_>,
    source: &mut dyn TrackSource,
    hooks: &mut Hooks<'_>,
) -> Result<Settled, SessionError> {
    let SettleIn { toc, track, index, number, is_first, is_last, offset, max_passes, one_read, blocks } = input;
    let window = ReadWindow::for_track(toc, track, offset).map_err(drive_err)?;
    let expected = i64::from(window.track_bytes);
    ensure_running(hooks)?;
    let first = source.read_track(number, &window)?;
    check_length(number, &first.audio, expected)?;
    pass_finished(hooks, number, "test", &first.report);

    let mut audio = first.audio;
    let report = first.report;
    let mut test_crc = report.track_crc.unwrap_or_else(|| audio::crc32(&audio));
    let mut previous = test_crc;
    let mut copy_crc = None;
    let mut passes = 1;
    let mut agreed = false;
    let mut repairs = report.repairs();
    let mut skips = report.skips();
    let mut elapsed = report.elapsed;
    let looked = blocks.unwrap_or(&[]);
    let (mut v1, mut v2) = accuraterip::checksum(&audio, is_first, is_last).map_err(SessionError::new)?;
    let mut verdict = accuraterip::verdict(looked, index, number, v1, v2);
    let mut read_once = one_read.is_some_and(|min| blocks.is_some() && one_read::accepts(&verdict, skips, min));
    let mut edges_read_twice = None;

    if read_once && (is_first || is_last) {
        let edge = one_read::EDGE_BYTES.min(audio.len());
        let mut ranges = Vec::new();
        if is_first {
            ranges.push((0, edge, "first"));
        }
        if is_last {
            ranges.push((audio.len() - edge, audio.len(), "last"));
        }
        let mut proved = Vec::new();
        for (from, to, name) in ranges {
            ensure_running(hooks)?;
            let from_byte = i32::try_from(from).map_err(|_| SessionError::new("The edge does not fit."))?;
            let to_byte = i32::try_from(to).map_err(|_| SessionError::new("The edge does not fit."))?;
            let part = window.part(from_byte, to_byte).map_err(drive_err)?;
            let again = source.read_part(number, &part, from, to)?;
            let same = again.report.skips() == 0 && again.audio.as_slice() == &audio[from..to];
            if same {
                proved.push(name);
                continue;
            }
            read_once = false;
            say(
                hooks,
                &format!(
                    "Track {number}: its {name} 5 sectors, which AccurateRip leaves out, read differently the second time; reading the whole track again."
                ),
            );
            break;
        }
        if read_once {
            edges_read_twice = Some(format!("{} 5 sectors", proved.join(" and ")));
        }
    }

    let mut best_copy = None;
    if read_once {
        agreed = true;
    } else {
        let mut kept = vec![(audio.clone(), report)];
        while passes < max_passes {
            ensure_running(hooks)?;
            let again = source.read_track(number, &window)?;
            check_length(number, &again.audio, expected)?;
            passes += 1;
            let crc = again.report.track_crc.unwrap_or_else(|| audio::crc32(&again.audio));
            repairs += again.report.repairs();
            skips += again.report.skips();
            elapsed = again.report.elapsed;
            pass_finished(hooks, number, "copy", &again.report);
            copy_crc = Some(crc);
            if crc == previous && again.report.skips() == 0 {
                agreed = true;
                audio = again.audio;
                break;
            }
            say(hooks, &format!("Track {number}: pass {passes} differs from pass {}; reading again.", passes - 1));
            previous = crc;
            kept.push((again.audio.clone(), again.report));
            audio = again.audio;
        }
        if agreed {
            test_crc = copy_crc
                .ok_or_else(|| SessionError::new(format!("Track {number}: the agreeing read has no checksum.")))?;
        } else if kept.len() >= 2 {
            if kept.iter().any(|(_, item)| item.sectors.is_empty()) {
                return Err(SessionError::new(format!("Track {number}: a read came back with no sector states.")));
            }
            let count = kept.len();
            let start = window.track_start_in_window;
            let reads: Vec<&[u8]> = kept.iter().map(|(bytes, _)| bytes.as_slice()).collect();
            let voted =
                drive::vote(&reads, Some(&|read, at| sector_at(&kept[read].1, start, at))).map_err(drive_err)?;
            audio = voted.audio;
            copy_crc = Some(audio::crc32(&audio));
            let text = format!(
                "the best copy of the {count} reads, not verified: {} of {} sectors differed between them, {} decided by a majority, {} by the best single read",
                voted.voted + voted.no_majority,
                voted.sectors,
                voted.voted,
                voted.no_majority
            );
            say(hooks, &format!("Track {number}: no two reads alike; kept {text}."));
            best_copy = Some(text);
        }
        (v1, v2) = accuraterip::checksum(&audio, is_first, is_last).map_err(SessionError::new)?;
        verdict = accuraterip::verdict(looked, index, number, v1, v2);
        if best_copy.is_some() && verdict.is_accurate() {
            agreed = true;
            best_copy = Some(format!(
                "the best copy of {} reads, confirmed by AccurateRip ({} rips)",
                kept.len(),
                verdict.confidence()
            ));
        }
    }

    let reads = if read_once {
        let proof = one_read::proof(&verdict);
        match &edges_read_twice {
            Some(edges) => format!("1 ({proof}; the {edges} read twice alike)"),
            None => format!("1 ({proof})"),
        }
    } else if let Some(best) = &best_copy {
        format!("{passes} (no two reads alike; kept {best})")
    } else if !agreed {
        format!("{passes} (no two reads alike)")
    } else if passes == 2 {
        "2 (test and copy CRCs match)".to_string()
    } else {
        format!("{passes} (the last two reads match)")
    };
    Ok(Settled {
        audio,
        agreed,
        read_once,
        passes,
        test_crc,
        copy_crc,
        repairs,
        skips,
        elapsed,
        verdict,
        v1,
        v2,
        status: if agreed { "Copy OK".to_string() } else { "Copy NOT OK".to_string() },
        reads,
    })
}

fn say(hooks: &mut Hooks<'_>, message: &str) {
    if let Some(say) = hooks.say.as_mut() {
        say(message);
    }
}

fn stopped(hooks: &mut Hooks<'_>) -> bool {
    hooks.stop.as_mut().is_some_and(|stop| stop())
}

fn ensure_running(hooks: &mut Hooks<'_>) -> Result<(), SessionError> {
    if stopped(hooks) { Err(SessionError::stopped()) } else { Ok(()) }
}

fn pass_finished(hooks: &mut Hooks<'_>, number: i32, pass: &str, report: &ReadReport) {
    if let Some(finished) = hooks.pass_finished.as_mut() {
        finished(number, pass, report);
    }
}

fn drive_err(err: drive::DriveError) -> SessionError {
    SessionError::new(err.to_string())
}

fn audio_tracks(toc: &Toc) -> Vec<TocTrack> {
    toc.id_tracks().into_iter().filter(|track| track.is_audio).collect()
}

fn track_sectors(toc: &Toc, number: i32) -> Result<i32, SessionError> {
    let start = toc.track(number).ok_or_else(|| SessionError::new(format!("Track {number} is not on the disc.")))?;
    let end = toc.end_lsn(number).ok_or_else(|| SessionError::new(format!("Track {number} has no end.")))?;
    Ok(end - start.start_lsn)
}

fn check_length(number: i32, audio: &[u8], expected: i64) -> Result<(), SessionError> {
    if audio.len() as i64 == expected {
        Ok(())
    } else {
        Err(SessionError::new(format!(
            "Track {number} is {} bytes; the table of contents says {expected}.",
            audio.len()
        )))
    }
}

fn required_tag<'a>(tags: &'a [Tag], key: &str) -> Result<&'a str, SessionError> {
    tag_value(tags, key).ok_or_else(|| SessionError::new(format!("The release has no {key}.")))
}

fn tag_value<'a>(tags: &'a [Tag], key: &str) -> Option<&'a str> {
    tags.iter().find(|tag| tag.key == key).map(|tag| tag.value.as_str())
}

fn path_text(path: &Path) -> Result<&str, SessionError> {
    path.to_str().ok_or_else(|| SessionError::new(format!("{} is not a text path.", path.display())))
}

fn library_relative(library: &Path, file: &Path) -> String {
    file.strip_prefix(library).unwrap_or(file).to_string_lossy().replace('\\', "/")
}

/// The cover each file carries, when that was asked for and one came. One too
/// large for a FLAC stays beside the files, and the rip goes on.
fn front_to_embed<'a>(request: &RipRequest<'a>, hooks: &mut Hooks<'_>) -> Option<&'a [u8]> {
    let cover = request.cover.filter(|_| request.filing.embed_cover)?;
    if cover.len() > flac::MAX_PICTURE {
        say(hooks, "The front cover is too large to embed; it is beside the files only.");
        return None;
    }
    Some(cover)
}

fn write_cover(request: &RipRequest<'_>, album_dir: &Path, hooks: &mut Hooks<'_>) -> Result<(), SessionError> {
    if let Some(cover) = request.cover {
        let path = album_dir.join("cover.jpg");
        std::fs::write(&path, cover).map_err(|err| io_err(&path, err))?;
        say(hooks, "Front cover saved.");
        return Ok(());
    }
    // No bytes means none was fetched. The worker says whether it tried,
    // and a self-described disc has no release to ask. Saying it here would
    // report a miss for a cover nobody asked for.
    Ok(())
}

fn write_flac(
    path: &Path,
    audio: &[u8],
    tags: &[Tag],
    front: Option<&[u8]>,
    version: &str,
) -> Result<(), SessionError> {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("track").to_string();
    let encoded = flac::encode(audio, &format!("Deadwax {version}")).map_err(SessionError::new)?;
    let mut tagged = flac::write_tags(&encoded, tags).map_err(SessionError::new)?;
    if let Some(front) = front {
        tagged = flac::embed_front(&tagged, front).map_err(SessionError::new)?;
    }
    // The MD5 and the frames are checked on the bytes read back from the
    // file. A partial write never has the final name.
    commit_file(path, &tagged, |read_back| check_written_flac(&name, audio, read_back))
}

fn check_written_flac(name: &str, audio: &[u8], read_back: &[u8]) -> Result<(), SessionError> {
    if audio::flac_audio_md5(read_back).as_deref() != Some(audio::md5_hex(audio).as_str()) {
        return Err(SessionError::new(format!(
            "{name}: the FLAC's stored MD5 does not match the audio read. Not continuing."
        )));
    }
    match flac::decode_pcm(read_back) {
        Ok((pcm, _)) if pcm == audio => Ok(()),
        Ok(_) => Err(SessionError::new(format!("{name}: writing the tags changed the audio frames."))),
        Err(err) => Err(SessionError::new(format!("{name}: {err}"))),
    }
}

fn write_replay_gain(loudness: &[(PathBuf, LoudnessMeter)], hooks: &mut Hooks<'_>) -> Result<(), SessionError> {
    let meters: Vec<LoudnessMeter> = loudness.iter().map(|(_, meter)| meter.clone()).collect();
    let album_lufs = loudness::album_lufs(&meters);
    let album_peak = meters.iter().map(LoudnessMeter::peak).fold(0.0, f64::max);
    // A few files at once: each is decoded twice to prove its audio is the
    // same, and all of a long track is in memory while it is.
    for some in loudness.chunks(GAIN_AT_ONCE) {
        std::thread::scope(|scope| {
            let writing: Vec<_> = some
                .iter()
                .map(|(path, meter)| scope.spawn(move || add_gain(path, meter, album_lufs, album_peak)))
                .collect();
            // Every one is waited for, then the first error is the answer.
            let ended: Vec<_> = writing.into_iter().map(|one| one.join()).collect();
            ended
                .into_iter()
                .try_for_each(|one| one.map_err(|_| SessionError::new("Writing ReplayGain stopped unexpectedly."))?)
        })?;
    }
    if let Some(lufs) = album_lufs {
        let gain = loudness::gain(lufs, album_peak);
        say(hooks, &format!("ReplayGain: album {lufs:.1} LUFS, gain {gain:+.2} dB."));
    } else {
        say(hooks, "ReplayGain: the album is silent; no gain written.");
    }
    Ok(())
}

/// How many files get their ReplayGain tags at once.
const GAIN_AT_ONCE: usize = 4;

fn add_gain(path: &Path, meter: &LoudnessMeter, album_lufs: Option<f64>, album_peak: f64) -> Result<(), SessionError> {
    let extra: Vec<Tag> =
        loudness::tags(meter, album_lufs, album_peak).into_iter().map(|(key, value)| Tag::new(key, value)).collect();
    if extra.is_empty() { Ok(()) } else { add_tags(path, extra) }
}

/// Adds tags to a filed track. The file is written again beside itself, and
/// takes its place only when the audio read back is the same.
pub fn add_tags(path: &Path, extra: Vec<Tag>) -> Result<(), SessionError> {
    let bytes = std::fs::read(path).map_err(|err| io_err(path, err))?;
    let before = flac::decode_pcm(&bytes).map_err(SessionError::new)?.0;
    let mut tags = flac::read_tags(&bytes).map_err(SessionError::new)?;
    tags.extend(extra);
    let updated = flac::write_tags(&bytes, &tags).map_err(SessionError::new)?;
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("track").to_string();
    // Beside the finished file, then renamed into place. A failure
    // removes the new file and leaves the ripped one whole.
    commit_file(path, &updated, |read_back| {
        let after = flac::decode_pcm(read_back).map_err(SessionError::new)?.0;
        if before != after {
            return Err(SessionError::new(format!("{name}: writing the tags changed the audio frames.")));
        }
        Ok(())
    })
}

fn sector_at(report: &ReadReport, track_start: i32, at: usize) -> SectorState {
    let sectors = &report.sectors;
    if sectors.is_empty() {
        return SectorState::NotRead;
    }
    let at = i64::try_from(at).unwrap_or(i64::MAX);
    let sector = i64::try_from(drive::SECTOR_BYTES).unwrap_or(i64::MAX);
    let index = (i64::from(track_start) + at).div_euclid(sector);
    let index = usize::try_from(index).unwrap_or(0).min(sectors.len() - 1);
    sectors[index]
}

#[derive(Clone, Copy)]
struct AlbumNames<'a> {
    artist: &'a str,
    album: &'a str,
    disc_title: &'a str,
}

fn write_sidecars(
    request: &RipRequest<'_>,
    album_dir: &Path,
    names: &AlbumNames<'_>,
    tracks: &[SidecarTrack],
    log_tracks: &[LogTrack],
) -> Result<(), SessionError> {
    let AlbumNames { artist: album_artist, album, disc_title } = *names;
    let cddb = disc_id::cddb(request.toc);
    let disc_id = disc_id::musicbrainz(request.toc);
    let base = names::sidecar(album_artist, disc_title);
    if let Some(text) = request.toc_text {
        write_text(&album_dir.join(format!("{base}.toc")), text)?;
    }
    if request.filing.cue {
        let text = sidecars::cue(request.cue, cddb, album_artist, album, tracks, request.version)?;
        write_text(&album_dir.join(format!("{base}.cue")), &text)?;
    }
    if request.filing.m3u {
        write_text(&album_dir.join(format!("{base}.m3u")), &sidecars::m3u(tracks))?;
    }
    let release_id = request.release.get("id").and_then(JsonRead::as_str).map(str::to_string);
    let log = rip_log::write(
        &LogDisc {
            drive: request.drive.to_string(),
            engine: engine(request.version),
            read_offset: request.offset_samples,
            gap_detection: request.gap_detection.to_string(),
            is_cdr: request.is_cdr,
            album_artist: album_artist.to_string(),
            album: disc_title.to_string(),
            cddb_id: cddb,
            musicbrainz_id: disc_id.to_string(),
            musicbrainz_lookup_url: disc_id::attach_url(request.toc, release_id.as_deref()),
            release_id,
            toc: request.toc.clone(),
            speed_limit: request.speed_limit,
        },
        log_tracks,
        request.version,
        request.created_utc,
    );
    write_text(&album_dir.join(format!("{base}.log")), &log)
}

fn write_text(path: &Path, text: &str) -> Result<(), SessionError> {
    std::fs::write(path, text).map_err(|err| io_err(path, err))
}

fn io_err(path: &Path, err: std::io::Error) -> SessionError {
    SessionError::new(format!("{}: {err}", path.display()))
}

/// Writes `bytes` beside `path` and puts that file in its place only after
/// `check` accepts the bytes read back. A failure removes the new file.
/// `path` is left as it was.
fn commit_file(
    path: &Path,
    bytes: &[u8],
    check: impl FnOnce(&[u8]) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    let temp = create_temp(path, bytes)?;
    let outcome = (|| {
        let read_back = std::fs::read(&temp).map_err(|err| io_err(path, err))?;
        check(&read_back)?;
        std::fs::rename(&temp, path).map_err(|err| io_err(path, err))?;
        Ok(())
    })();
    if outcome.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    outcome
}

/// A new file in the same folder as `path`, created rather than reused.
/// The name leaves the track's title out, carries the process and the time,
/// and a second try uses another, so an existing file of that name is left alone.
fn create_temp(path: &Path, bytes: &[u8]) -> Result<PathBuf, SessionError> {
    let mut occupied = None;
    for n in 0..8u32 {
        let temp = temp_beside(path, n);
        let opened = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp);
        let mut file = match opened {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                occupied = Some(err);
                continue;
            }
            Err(err) => return Err(io_err(path, err)),
        };
        if let Err(err) = std::io::Write::write_all(&mut file, bytes) {
            drop(file);
            let _ = std::fs::remove_file(&temp);
            return Err(io_err(path, err));
        }
        // On disk before the rename, so a power cut cannot leave an empty file under the final name.
        if let Err(err) = file.sync_all() {
            drop(file);
            let _ = std::fs::remove_file(&temp);
            return Err(io_err(path, err));
        }
        return Ok(temp);
    }
    Err(io_err(path, occupied.unwrap_or_else(|| std::io::Error::other("no temporary name"))))
}

fn temp_beside(path: &Path, n: u32) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    // The title stays out. A track name may already be 240 bytes, and one
    // directory entry may be only 255.
    path.with_file_name(format!(".deadwax-{}-{nanos:x}-{n}.tmp", std::process::id()))
}

/// Largest sample magnitude as a fraction of full scale, as whipper reports it.
/// A sample of -32768 is full scale. Widening it before the absolute value
/// keeps that sample in range.
fn peak(audio: &[u8]) -> f64 {
    let mut max = 0i32;
    let mut i = 0;
    while i + 1 < audio.len() {
        let sample = i32::from(i16::from_le_bytes([audio[i], audio[i + 1]])).abs();
        if sample > max {
            max = sample;
        }
        i += 2;
    }
    f64::from(max) / 32768.0
}

fn ar_entry(blocks: Option<&[Block]>, index: usize, crc: u32, confidence: i32) -> ArEntry {
    let in_database = blocks.is_some_and(|blocks| blocks.iter().any(|block| index < block.tracks.len()));
    ArEntry { in_database, local_crc: crc, confidence, remote_crc: (confidence > 0).then_some(crc) }
}

#[cfg(test)]
mod tests {
    use super::{SessionError, commit_file};

    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!("deadwax-commit-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_rejected_write_leaves_the_old_file_and_no_temporary() {
        let dir = Dir::new("reject");
        let path = dir.0.join("track.flac");
        std::fs::write(&path, b"whole").unwrap();
        let err = commit_file(&path, b"new", |_| Err(SessionError::new("the check failed"))).unwrap_err();
        assert!(err.to_string().contains("the check failed"));
        assert_eq!(std::fs::read(&path).unwrap(), b"whole");
        let names: Vec<_> = std::fs::read_dir(&dir.0).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("track.flac")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_the_old_file_whole() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new("fail");
        let path = dir.0.join("track.flac");
        std::fs::write(&path, b"whole").unwrap();
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o555)).unwrap();
        let err = commit_file(&path, b"replaced", |_| Ok(())).unwrap_err();
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(err.to_string().contains("track.flac"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), b"whole");
        let names: Vec<_> = std::fs::read_dir(&dir.0).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("track.flac")]);
    }

    #[test]
    fn a_name_of_name_bytes_is_written() {
        let dir = Dir::new("long");
        let name = format!("{}.flac", "a".repeat(crate::names::NAME_BYTES - ".flac".len()));
        assert_eq!(name.len(), crate::names::NAME_BYTES);
        let path = dir.0.join(&name);
        std::fs::write(&path, b"whole").unwrap();
        commit_file(&path, b"kept", |_| Ok(())).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"kept");
        let names: Vec<_> = std::fs::read_dir(&dir.0).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from(name)]);
    }
}
