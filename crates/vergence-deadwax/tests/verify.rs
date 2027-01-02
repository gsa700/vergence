//! The drive-free checks, against Deadwax's own tests and the whipper logs
//! those tests use. The fixtures are the public golden files from that repo.

use std::path::PathBuf;

use vergence_deadwax::accuraterip::Verdict;
use vergence_deadwax::accuraterip::{self, AccurateRipId};
use vergence_deadwax::audio;
use vergence_deadwax::disc_id;
use vergence_deadwax::loudness::{self, LoudnessMeter};
use vergence_deadwax::one_read::{self, DEFAULT_CONFIDENCE, EDGE_BYTES};
use vergence_deadwax::toc::{Toc, TocTrack};
use vergence_deadwax::whipper_log::WhipperLog;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn samples(count: usize, value: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; count * 4];
    for i in 0..count {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn sum_positions(from: u64, to: u64) -> u32 {
    ((from + to) * (to - from + 1) / 2) as u32
}

#[test]
fn middle_track_weights_every_sample_by_position() {
    let (v1, v2) = accuraterip::checksum(&samples(6000, 1), false, false).unwrap();
    assert_eq!(v1, sum_positions(1, 6000));
    assert_eq!(v1, v2);
}

#[test]
fn first_and_last_tracks_skip_five_sectors() {
    let first = accuraterip::checksum(&samples(6000, 1), true, false).unwrap().0;
    let last = accuraterip::checksum(&samples(6000, 1), false, true).unwrap().0;
    assert_eq!(first, sum_positions(5 * 588, 6000));
    assert_eq!(last, sum_positions(1, 6000 - 5 * 588));
}

#[test]
fn v2_adds_the_high_half_of_each_product() {
    let (v1, v2) = accuraterip::checksum(&samples(2, 0xFFFF_FFFF), false, false).unwrap();
    assert_eq!(v1, 0xFFFF_FFFD);
    assert_eq!(v2, 0xFFFF_FFFE);
}

#[test]
fn verdict_takes_the_best_matching_entry() {
    let blocks = accuraterip::parse(&fixture_bytes("52nd-street.bin")).unwrap();
    let v = accuraterip::verdict(&blocks, 0, 1, 0x1234_5678, 0x8F0B_465F);
    assert!(v.is_accurate());
    assert_eq!(v.v1_confidence, 0);
    assert!(v.v2_confidence >= 20);
}

#[test]
fn ids_match_whipper() {
    for name in ["52nd-street.log", "turnstiles.log", "anthology-of-bread.log"] {
        let log = WhipperLog::parse(&fixture(name)).unwrap();
        let toc = log.to_toc().unwrap();
        assert_eq!(log.musicbrainz_toc().as_deref(), Some(disc_id::musicbrainz_toc(&toc)).as_deref(), "{name}");
        assert_eq!(log.musicbrainz_id.as_deref(), Some(disc_id::musicbrainz(&toc).as_str()), "{name}");
        assert_eq!(log.cddb_id, Some(disc_id::cddb(&toc)), "{name}");
    }
}

#[test]
fn gap_before_track_1_is_not_a_track() {
    let log = WhipperLog::parse(&fixture("anthology-of-bread.log")).unwrap();
    assert!(log.has_pre_track_gap());
    let toc = log.to_toc().unwrap();
    assert_eq!(toc.first_track(), 1);
    assert_eq!(toc.tracks().len(), 20);
    assert_eq!(toc.tracks()[0].start_lsn, 33);
}

#[test]
fn accuraterip_id_names_the_file_holding_whippers_checksums() {
    let log = WhipperLog::parse(&fixture("52nd-street.log")).unwrap();
    let toc = log.to_toc().unwrap();
    let id = AccurateRipId::of(&toc);
    assert_eq!(id.file_name(), "dBAR-009-000df00d-00671c3d-7c098609.bin");
    assert_eq!(id.url(), "https://www.accuraterip.com/accuraterip/d/0/0/dBAR-009-000df00d-00671c3d-7c098609.bin");
    let blocks = accuraterip::parse(&fixture_bytes("52nd-street.bin")).unwrap();
    assert!(!blocks.is_empty());
    assert!(blocks.iter().all(|b| (b.id1, b.id2, b.cddb) == (id.id1, id.id2, id.cddb)));
    assert_eq!(id.own(blocks.clone()), blocks);
    assert!(AccurateRipId { cddb: id.cddb ^ 1, ..id }.own(blocks.clone()).is_empty(), "another disc's say nothing");
    for track in log.tracks() {
        let v2 = track.v2.as_ref().unwrap();
        assert!(v2.is_match(), "track {}", track.number);
        assert!(blocks.iter().any(|b| b.tracks[track.number as usize - 1].crc == v2.remote_crc.unwrap()));
    }
}

#[test]
fn enhanced_cd_ids_stop_before_the_data_session() {
    let toc = Toc::new(
        vec![
            TocTrack { number: 1, start_lsn: 0, is_audio: true },
            TocTrack { number: 2, start_lsn: 20000, is_audio: true },
            TocTrack { number: 3, start_lsn: 60000, is_audio: false },
        ],
        90000,
    )
    .unwrap();
    assert_eq!(toc.id_tracks().len(), 2);
    assert_eq!(toc.audio_leadout_lsn(), 60000 - Toc::SESSION_GAP);
    assert!(disc_id::musicbrainz_toc(&toc).starts_with("1+2+"));
    assert_eq!(AccurateRipId::from_toc(&toc, 0).audio_tracks, 2);
    assert_eq!(disc_id::cddb(&toc) & 0xFF, 3);
}

#[test]
fn toc_rejects_tracks_out_of_order() {
    assert!(
        Toc::new(
            vec![
                TocTrack { number: 1, start_lsn: 100, is_audio: true },
                TocTrack { number: 2, start_lsn: 50, is_audio: true },
            ],
            200,
        )
        .is_err()
    );
    assert!(
        Toc::new(
            vec![
                TocTrack { number: 1, start_lsn: 0, is_audio: true },
                TocTrack { number: 3, start_lsn: 50, is_audio: true },
            ],
            200,
        )
        .is_err()
    );
    assert!(Toc::new(vec![TocTrack { number: 1, start_lsn: 0, is_audio: true }], 0).is_err());
}

#[test]
fn accuraterip_parse_refuses_a_short_block_and_a_huge_body() {
    assert!(accuraterip::parse(&[1, 0, 0, 0]).is_err());
    assert!(accuraterip::parse(&vec![0u8; accuraterip::MAX_BYTES + 1]).is_err());
}

#[test]
fn one_read_accepts_a_match_with_enough_rips_and_nothing_skipped() {
    let cases = [(0, 2, 0, true), (107, 0, 0, true), (1, 0, 0, false), (0, 0, 0, false), (0, 61, 1, false)];
    for (v1, v2, skips, accepted) in cases {
        let verdict = Verdict { track: 1, v1: 0, v2: 0, v1_confidence: v1, v2_confidence: v2 };
        assert_eq!(one_read::accepts(&verdict, skips, DEFAULT_CONFIDENCE), accepted);
    }
}

#[test]
fn proof_names_the_version_that_matched_more() {
    let v2 = Verdict { track: 1, v1: 0, v2: 0, v1_confidence: 0, v2_confidence: 61 };
    let v1 = Verdict { track: 1, v1: 0, v2: 0, v1_confidence: 9, v2_confidence: 3 };
    assert_eq!(one_read::proof(&v2), "AccurateRip v2, confidence 61");
    assert_eq!(one_read::proof(&v1), "AccurateRip v1, confidence 9");
}

#[test]
fn the_edges_cover_everything_accuraterip_leaves_out() {
    let mut audio = vec![0u8; 200 * 588 * 4];
    let before = accuraterip::checksum(&audio, true, true).unwrap();
    let end_edge = audio.len() - EDGE_BYTES;
    audio[EDGE_BYTES - 8] = 0x7f;
    audio[end_edge] = 0x7f;
    assert_eq!(before, accuraterip::checksum(&audio, true, true).unwrap());

    let mut start = audio.clone();
    start[EDGE_BYTES - 4] = 0x7f;
    assert_ne!(before, accuraterip::checksum(&start, true, true).unwrap());
    let mut end = audio.clone();
    let before_end_edge = audio.len() - EDGE_BYTES - 4;
    end[before_end_edge] = 0x7f;
    assert_ne!(before, accuraterip::checksum(&end, true, true).unwrap());
}

#[test]
fn crc_and_flac_md5_header() {
    assert_eq!(audio::crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(audio::md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
    let mut head = vec![0u8; 42];
    head[..4].copy_from_slice(b"fLaC");
    head[26..42].copy_from_slice(&[0x11; 16]);
    assert_eq!(audio::flac_audio_md5(&head).as_deref(), Some("11111111111111111111111111111111"));
    assert!(audio::flac_audio_md5(&head[..10]).is_none());
}

fn tone(dbfs: f64, seconds: f64, hz: f64) -> Vec<u8> {
    let frames = (seconds * 44100.0) as usize;
    let amplitude = 10f64.powf(dbfs / 20.0) * 32767.0;
    let mut bytes = vec![0u8; frames * 4];
    for i in 0..frames {
        let s = round_half_even(f64::sin(i as f64 * 2.0 * std::f64::consts::PI * hz / 44100.0) * amplitude) as i16;
        bytes[i * 4..i * 4 + 2].copy_from_slice(&s.to_le_bytes());
        bytes[i * 4 + 2..i * 4 + 4].copy_from_slice(&s.to_le_bytes());
    }
    bytes
}

fn round_half_even(x: f64) -> f64 {
    let neg = x < 0.0;
    let x = x.abs();
    let base = x.floor();
    let frac = x - base;
    let up = if frac > 0.5 || (frac == 0.5 && (base as i64).rem_euclid(2) != 0) { base + 1.0 } else { base };
    if neg { -up } else { up }
}

fn measure(parts: &[&[u8]]) -> LoudnessMeter {
    let mut meter = LoudnessMeter::new();
    for p in parts {
        meter.add(p);
    }
    meter
}

fn tag<'a>(tags: &'a [(String, String)], key: &str) -> &'a str {
    tags.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).unwrap_or_else(|| panic!("no {key}"))
}

#[test]
fn calibration_tone_reads_its_level() {
    let audio = tone(-20.0, 20.0, 997.0);
    let meter = measure(&[&audio]);
    let lufs = meter.lufs().unwrap();
    assert!((-20.05..-19.95).contains(&lufs), "{lufs}");
    let tags = loudness::tags(&meter, meter.lufs(), meter.peak());
    assert_eq!(tag(&tags, "REPLAYGAIN_TRACK_GAIN"), "2.00 dB");
}

#[test]
fn fed_in_pieces_reads_the_same_as_all_at_once() {
    let audio = tone(-14.0, 9.37, 440.0);
    let whole = measure(&[&audio]);
    let pieces = measure(&[&audio[..123_456], &audio[123_456..777_772], &audio[777_772..]]);
    assert_eq!(whole.lufs(), pieces.lufs());
    assert_eq!(whole.peak(), pieces.peak());
    // 100_001 is inside a frame. Those bytes have to wait for the next piece.
    let split = measure(&[&audio[..100_001], &audio[100_001..100_002], &audio[100_002..]]);
    assert_eq!(whole.lufs(), split.lufs());
    assert_eq!(whole.peak(), split.peak());
}

#[test]
fn silence_has_no_loudness_and_gets_no_track_tags() {
    let audio = vec![0u8; 44100 * 4 * 5];
    let meter = measure(&[&audio]);
    assert!(meter.lufs().is_none());
    assert!(loudness::tags(&meter, None, 0.0).is_empty());
}

#[test]
fn quiet_passage_is_gated_out() {
    let loud = tone(-20.0, 10.0, 997.0);
    let quiet = tone(-40.0, 10.0, 997.0);
    let meter = measure(&[&loud, &quiet]);
    let lufs = meter.lufs().unwrap();
    assert!((-20.3..-19.9).contains(&lufs), "{lufs}");
}

#[test]
fn album_is_measured_over_all_blocks_not_averaged() {
    let loud = measure(&[&tone(-20.0, 10.0, 997.0)]);
    let quiet = measure(&[&tone(-30.0, 10.0, 997.0)]);
    let lufs = loudness::album_lufs(&[loud, quiet]).unwrap();
    assert!((-22.7..-22.5).contains(&lufs), "{lufs}");
}

#[test]
fn positive_gain_is_held_back_at_full_scale() {
    assert!((loudness::gain(-11.0, 1.0) - -7.0).abs() < 1e-6);
    let limited = -20.0 * 0.9f64.log10();
    assert!((loudness::gain(-25.0, 0.9) - limited).abs() < 1e-6);
    assert!((loudness::gain(-25.0, 0.2) - 7.0).abs() < 1e-6);
}

#[test]
fn peak_halves_round_to_even() {
    assert_eq!(loudness::format_fraction(28928.0 / 32768.0), "0.882812");
    assert_eq!(loudness::format_fraction(32000.0 / 32768.0), "0.976562");
    assert_eq!(loudness::format_fraction(32767.0 / 32768.0), "0.999969");
}

#[test]
fn tags_are_written_as_rsgain_writes_them() {
    let meter = measure(&[&tone(-6.0, 5.0, 997.0)]);
    let tags = loudness::tags(&meter, meter.lufs(), meter.peak());
    let gain = tag(&tags, "REPLAYGAIN_TRACK_GAIN");
    assert!(gain.ends_with(" dB") && gain[..gain.len() - 3].contains('.'), "{gain}");
    let peak = tag(&tags, "REPLAYGAIN_ALBUM_PEAK");
    assert_eq!(peak.len(), 8, "{peak}");
    assert_eq!(
        tags.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["REPLAYGAIN_TRACK_GAIN", "REPLAYGAIN_TRACK_PEAK", "REPLAYGAIN_ALBUM_GAIN", "REPLAYGAIN_ALBUM_PEAK"]
    );
    let quiet = measure(&[&vec![0u8; 44100 * 4]]);
    let album_only = loudness::tags(&quiet, Some(-18.0), 0.5);
    assert_eq!(
        album_only.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["REPLAYGAIN_ALBUM_GAIN", "REPLAYGAIN_ALBUM_PEAK"]
    );
}
