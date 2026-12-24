//! A rip filed from audio the caller already read. No drive, no socket.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use vergence_deadwax::accuraterip::{self, Block, Entry};
use vergence_deadwax::drive::{ReadReport, ReadWindow, SECTOR_BYTES, SectorState};
use vergence_deadwax::filing::Filing;
use vergence_deadwax::flac::{self, decode_pcm};
use vergence_deadwax::json::{self, Json, JsonRead};
use vergence_deadwax::one_read;
use vergence_deadwax::session::{self, Hooks, Pass, Pressings, RipRequest, SessionError, TrackSource};
use vergence_deadwax::sidecars::{CueDisc, CueTrack};
use vergence_deadwax::toc::{Toc, TocTrack};

const RELEASE: &str = r#"{
  "id": "11111111-1111-4111-8111-111111111111",
  "title": "Mechanical",
  "date": "1986-01-01",
  "artist-credit": [{"name": "Tesla", "joinphrase": "", "artist": {"id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"}}],
  "media": [{
    "position": 1,
    "track-count": 2,
    "tracks": [
      {"position": 1, "title": "EZ", "artist-credit": [{"name": "Tesla", "joinphrase": "", "artist": {"id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"}}], "recording": {"id": "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"}},
      {"position": 2, "title": "Cumin", "artist-credit": [{"name": "Tesla", "joinphrase": "", "artist": {"id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"}}], "recording": {"id": "cccccccc-cccc-4ccc-8ccc-cccccccccccc"}}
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

fn report(audio: &[u8], skips: i32) -> ReadReport {
    let sectors = vec![SectorState::Clean; audio.len().div_ceil(SECTOR_BYTES).max(1)];
    ReadReport::finished(0, sectors, skips, 0, Duration::from_secs(1), Some(true))
}

struct Script {
    reads: HashMap<i32, Vec<Vec<u8>>>,
    cursor: HashMap<i32, usize>,
    edges: HashMap<(i32, usize), Vec<u8>>,
    part_starts: Vec<i32>,
    reads_done: i32,
}

impl Script {
    fn same(audio: &[u8]) -> Self {
        let mut reads = HashMap::new();
        reads.insert(1, vec![audio.to_vec()]);
        reads.insert(2, vec![audio.to_vec()]);
        Self { reads, cursor: HashMap::new(), edges: HashMap::new(), part_starts: Vec::new(), reads_done: 0 }
    }
}

impl TrackSource for Script {
    fn read_track(&mut self, number: i32, _window: &ReadWindow) -> Result<Pass, SessionError> {
        self.reads_done += 1;
        let list = self.reads.get(&number).ok_or_else(|| SessionError::new(format!("no track {number}")))?;
        let cursor = self.cursor.entry(number).or_insert(0);
        let audio = list.get(*cursor).or_else(|| list.last()).cloned().ok_or_else(|| SessionError::new("no audio"))?;
        if *cursor + 1 < list.len() {
            *cursor += 1;
        }
        let report = report(&audio, 0);
        Ok(Pass { audio, report })
    }

    fn read_part(&mut self, number: i32, window: &ReadWindow, from: usize, to: usize) -> Result<Pass, SessionError> {
        self.part_starts.push(window.track_start_in_window);
        let audio = if let Some(edge) = self.edges.get(&(number, from)) {
            edge.clone()
        } else {
            let first = &self.reads[&number][0];
            first[from..to].to_vec()
        };
        let report = report(&audio, 0);
        Ok(Pass { audio, report })
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("deadwax-session-{label}-{n}-{}", std::process::id()));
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

struct Disc {
    release: Json,
    toc: Toc,
    cue: CueDisc,
    blocks: Vec<Block>,
}

impl Disc {
    fn new(audio: &[u8]) -> Self {
        let release = json::parse(RELEASE).unwrap();
        let (_, crc1) = accuraterip::checksum(audio, true, false).unwrap();
        let (_, crc2) = accuraterip::checksum(audio, false, true).unwrap();
        let blocks = vec![Block {
            track_count: 2,
            id1: 1,
            id2: 2,
            cddb: 3,
            tracks: vec![
                Entry { confidence: 8, crc: crc1, frame450_crc: 0 },
                Entry { confidence: 8, crc: crc2, frame450_crc: 0 },
            ],
        }];
        let cue = CueDisc {
            catalog: None,
            tracks: vec![
                CueTrack { number: 1, pregap_sectors: 0, pre_emphasis: false, isrc: None },
                CueTrack { number: 2, pregap_sectors: 0, pre_emphasis: false, isrc: None },
            ],
        };
        Self { release, toc: toc(), cue, blocks }
    }

    fn medium(&self) -> &Json {
        &self.release.get("media").and_then(JsonRead::as_array).unwrap()[0]
    }
}

fn request<'a>(disc: &'a Disc, library: &'a Path, pressings: Pressings<'a>) -> RipRequest<'a> {
    RipRequest {
        toc: &disc.toc,
        release: &disc.release,
        medium: disc.medium(),
        library,
        year: "1986",
        offset_samples: 0,
        filing: Filing::default(),
        cue: &disc.cue,
        pressings,
        cover: Some(b"not-a-jpeg"),
        folder_artist: None,
        keep_disambiguation: false,
        max_passes: 5,
        one_read: Some(one_read::DEFAULT_CONFIDENCE),
        drive: "Pioneer BD-RW BDR-209D",
        gap_detection: "not read",
        is_cdr: None,
        speed_limit: None,
        version: "test",
        created_utc: "1986-01-01T00:00:00Z",
        toc_text: None,
    }
}

fn album(library: &Path) -> PathBuf {
    library.join("Tesla").join("1986 - Mechanical")
}

#[test]
fn one_read_files_the_album_when_accuraterip_agrees() {
    let audio = tone(1);
    let disc = Disc::new(&audio);
    let scratch = Scratch::new("once");
    let mut source = Script::same(&audio);
    let mut said = Vec::new();
    let mut request = request(&disc, scratch.0.as_path(), Pressings::OnFile(&disc.blocks));
    request.offset_samples = 667;
    request.filing.embed_cover = true;
    let result = session::rip(
        &request,
        &mut source,
        &mut Hooks { say: Some(&mut |line| said.push(line.to_string())), ..Hooks::default() },
    )
    .unwrap();

    assert!(result.all_ok());
    assert!(result.tracks.iter().all(|track| track.passes == 1 && track.copy_ok));
    assert!(source.part_starts.iter().any(|start| *start != 0));
    let dir = album(&scratch.0);
    assert_eq!(result.album_directory, dir);
    assert_eq!(std::fs::read(dir.join("cover.jpg")).unwrap(), b"not-a-jpeg");
    let cue = std::fs::read_to_string(dir.join("Tesla - Mechanical.cue")).unwrap();
    assert!(cue.contains("TITLE \"EZ\""));
    assert!(cue.contains("TITLE \"Cumin\""));
    let log = std::fs::read_to_string(dir.join("Tesla - Mechanical.log")).unwrap();
    assert!(vergence_deadwax::rip_log::verify(&log));
    assert!(log.contains("Read offset correction: 667"));
    assert!(log.contains("Extraction engine: Deadwax test secure read (Linux SG_IO, C2)"));
    assert!(log.contains("Copy OK"));
    assert!(log.contains("read twice alike"));
    assert!(said.iter().any(|line| line.contains("AccurateRip: 1 pressing(s) on file.")));
    assert!(said.iter().any(|line| line == "Front cover embedded in 2 files."), "{said:?}");
    assert!(said.iter().any(|line| line.contains("ReplayGain: the album is silent")));
    let flac = std::fs::read(dir.join("Tesla - 01 - EZ.flac")).unwrap();
    let tags = flac::read_tags(&flac).unwrap();
    assert!(tags.iter().any(|tag| tag.key == "TITLE" && tag.value == "EZ"));
    assert!(flac::has_front_cover(&flac));
    assert!(flac.windows(10).any(|bytes| bytes == b"not-a-jpeg"));
    assert_eq!(decode_pcm(&flac).unwrap().0, audio);

    let again = session::rip(&request, &mut source, &mut Hooks::default());
    assert!(again.unwrap_err().to_string().contains("already exists"));
}

#[test]
fn a_different_edge_is_read_again_and_the_second_pass_can_agree() {
    let audio = tone(2);
    let disc = Disc::new(&audio);
    let scratch = Scratch::new("edge");
    let mut source = Script::same(&audio);
    let mut flipped = audio[..one_read::EDGE_BYTES].to_vec();
    flipped[0] ^= 0xff;
    source.edges.insert((1, 0), flipped);
    source.reads.insert(1, vec![audio.clone(), audio.clone()]);
    let mut said = Vec::new();
    let request = request(&disc, scratch.0.as_path(), Pressings::OnFile(&disc.blocks));
    let result = session::rip(
        &request,
        &mut source,
        &mut Hooks { say: Some(&mut |line| said.push(line.to_string())), ..Hooks::default() },
    )
    .unwrap();

    let first = &result.tracks[0];
    assert!(first.copy_ok);
    assert_eq!(first.passes, 2);
    assert_eq!(result.tracks[1].passes, 1);
    assert!(said.iter().any(|line| line.contains("first 5 sectors") && line.contains("read differently")));
    let log = std::fs::read_to_string(album(&scratch.0).join("Tesla - Mechanical.log")).unwrap();
    assert!(log.contains("2 (test and copy CRCs match)"));
}

#[test]
fn none_of_the_reads_agreeing_keeps_the_best_copy() {
    let disc = Disc::new(&tone(1));
    let scratch = Scratch::new("vote");
    let mut reads = HashMap::new();
    reads.insert(1, vec![tone(1), tone(2), tone(3)]);
    reads.insert(2, vec![tone(4), tone(5), tone(6)]);
    let mut source =
        Script { reads, cursor: HashMap::new(), edges: HashMap::new(), part_starts: Vec::new(), reads_done: 0 };
    let mut request = request(&disc, scratch.0.as_path(), Pressings::Off);
    request.max_passes = 3;
    request.one_read = None;
    let result = session::rip(&request, &mut source, &mut Hooks::default()).unwrap();

    assert!(!result.all_ok());
    assert!(result.tracks.iter().all(|track| !track.copy_ok && track.passes == 3));
    let file = std::fs::read(album(&scratch.0).join("Tesla - 01 - EZ.flac")).unwrap();
    assert_eq!(decode_pcm(&file).unwrap().0, tone(3));
    let log = std::fs::read_to_string(album(&scratch.0).join("Tesla - Mechanical.log")).unwrap();
    assert!(vergence_deadwax::rip_log::verify(&log));
    assert!(log.contains("best copy"));
    assert!(log.contains("Copy NOT OK"));
}

#[test]
fn two_passes_when_one_read_is_off() {
    let audio = tone(7);
    let disc = Disc::new(&audio);
    let scratch = Scratch::new("twice");
    let mut source = Script::same(&audio);
    source.reads.insert(1, vec![audio.clone(), audio.clone()]);
    source.reads.insert(2, vec![audio.clone(), audio.clone()]);
    let mut request = request(&disc, scratch.0.as_path(), Pressings::OnFile(&disc.blocks));
    request.one_read = None;
    let result = session::rip(&request, &mut source, &mut Hooks::default()).unwrap();
    assert!(result.all_ok());
    assert!(result.tracks.iter().all(|track| track.passes == 2));
}

#[test]
fn an_existing_folder_is_not_written_over() {
    let audio = tone(1);
    let disc = Disc::new(&audio);
    let scratch = Scratch::new("exists");
    let dir = album(&scratch.0);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("keep"), b"leave this").unwrap();
    let err = session::rip(
        &request(&disc, scratch.0.as_path(), Pressings::Off),
        &mut Script::same(&audio),
        &mut Hooks::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("already exists"));
    assert_eq!(std::fs::read(dir.join("keep")).unwrap(), b"leave this");
    assert!(std::fs::read_dir(&dir).unwrap().all(|entry| entry.unwrap().file_name() == "keep"));
}

#[test]
fn a_stop_before_the_first_track_writes_no_audio() {
    let audio = tone(1);
    let disc = Disc::new(&audio);
    let scratch = Scratch::new("stop");
    let mut request = request(&disc, scratch.0.as_path(), Pressings::Absent);
    request.cover = None;
    let err =
        session::rip(&request, &mut Script::same(&audio), &mut Hooks { stop: Some(&mut || true), ..Hooks::default() })
            .unwrap_err();
    assert!(err.to_string().contains("stopped"));
    let dir = album(&scratch.0);
    assert!(dir.is_dir());
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
}

#[test]
fn a_stop_after_the_first_pass_reads_no_further_pass() {
    let audio = tone(1);
    let disc = Disc::new(&audio);
    let scratch = Scratch::new("stop-pass");
    let mut request = request(&disc, scratch.0.as_path(), Pressings::Off);
    request.cover = None;
    request.one_read = None;
    request.max_passes = 5;
    let seen = std::cell::Cell::new(0i32);
    let mut pass_finished = |_: i32, _: &str, _: &ReadReport| {
        seen.set(seen.get() + 1);
    };
    let mut stop = || seen.get() > 0;
    let mut source = Script::same(&audio);
    let err = session::rip(
        &request,
        &mut source,
        &mut Hooks { pass_finished: Some(&mut pass_finished), stop: Some(&mut stop), ..Hooks::default() },
    )
    .unwrap_err();
    assert!(err.to_string().contains("stopped"), "{err}");
    assert_eq!(source.reads_done, 1);
    assert_eq!(seen.get(), 1);
    let dir = album(&scratch.0);
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
}
