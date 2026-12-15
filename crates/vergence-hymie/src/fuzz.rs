//! Damaged and crafted sound files (hostile input milestone 1, step 3).
//!
//! The damage tests in tests.rs walk each fixture's truncations and flipped
//! bytes once; this adds the long run and the tag readers on their own (a
//! tag is read for every file in a folder, before anything plays): ID3v2 of
//! each version with every kind of frame Hymie reads, Vorbis comments, FLAC's
//! PICTURE block, and every fixture (FLAC, MP3, ALAC and AAC in MP4) damaged
//! and opened, read, sought and read again. An error or wrong sound, never a
//! panic or a loop.
//!
//! Deterministic (a fixed seed); FUZZ_ITERS lengthens it for the overnight
//! run: `FUZZ_ITERS=2000000 cargo test --release -p vergence-hymie fuzz`.

use std::time::{Duration, Instant};

use vergence_fuzz::{Rng, iters, mutate, trying};

use crate::tags::{self, Tags};
use crate::{Track, flac_check, format_of, open, tags as file_tags};

const FIXTURES: [&[u8]; 8] = [
    include_bytes!("../fixtures/tone16.flac"),
    include_bytes!("../fixtures/tone24.flac"),
    include_bytes!("../fixtures/tone44.mp3"),
    include_bytes!("../fixtures/tone22.mp3"),
    include_bytes!("../fixtures/burst48.mp3"),
    include_bytes!("../fixtures/alac16.m4a"),
    include_bytes!("../fixtures/alac24.m4a"),
    include_bytes!("../fixtures/aac.m4a"),
];

/// A frame of ID3v2 (version 3 or 4: four-byte ids and sizes; 2: three).
fn id3_frame(version: u8, id: &str, body: &[u8]) -> Vec<u8> {
    let mut f = Vec::new();
    if version == 2 {
        f.extend(&id.as_bytes()[..3]);
        f.extend(&(body.len() as u32).to_be_bytes()[1..]);
    } else {
        f.extend(id.as_bytes());
        let n = body.len();
        if version == 4 {
            f.extend([(n >> 21) as u8 & 0x7f, (n >> 14) as u8 & 0x7f, (n >> 7) as u8 & 0x7f, n as u8 & 0x7f]);
        } else {
            f.extend((n as u32).to_be_bytes());
        }
        f.extend([0, 0]);
    }
    f.extend(body);
    f
}

fn id3_tag(version: u8, flags: u8, frames: &[u8]) -> Vec<u8> {
    let n = frames.len();
    let mut t = b"ID3".to_vec();
    t.extend([version, 0, flags]);
    t.extend([(n >> 21) as u8 & 0x7f, (n >> 14) as u8 & 0x7f, (n >> 7) as u8 & 0x7f, n as u8 & 0x7f]);
    t.extend(frames);
    t
}

/// Text in each of ID3's four encodings.
fn text(enc: u8, s: &str) -> Vec<u8> {
    let mut b = vec![enc];
    match enc {
        1 => {
            b.extend([0xff, 0xfe]);
            b.extend(s.encode_utf16().flat_map(|u| u.to_le_bytes()));
        }
        2 => b.extend(s.encode_utf16().flat_map(|u| u.to_be_bytes())),
        _ => b.extend(s.as_bytes()),
    }
    b
}

fn id3_samples() -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for version in [2u8, 3, 4] {
        for enc in 0..4u8 {
            let (title, artist, album, pic, txxx, lyrics) = if version == 2 {
                ("TT2", "TP1", "TAL", "PIC", "TXX", "ULT")
            } else {
                ("TIT2", "TPE1", "TALB", "APIC", "TXXX", "USLT")
            };
            let mut frames = Vec::new();
            frames.extend(id3_frame(version, title, &text(enc, "Été — a title")));
            frames.extend(id3_frame(version, artist, &text(enc, "Artist")));
            frames.extend(id3_frame(version, album, &text(enc, "Album 漢")));
            let mut t = text(enc, "REPLAYGAIN_TRACK_GAIN");
            t.extend(if enc == 1 || enc == 2 { &[0u8, 0][..] } else { &[0u8][..] });
            t.extend(&text(enc, "-6.5 dB")[1..]);
            frames.extend(id3_frame(version, txxx, &t));
            let mut l = vec![enc];
            l.extend(b"eng");
            l.extend(&text(enc, "")[1..]);
            l.extend(if enc == 1 || enc == 2 { &[0u8, 0][..] } else { &[0u8][..] });
            l.extend(&text(enc, "a line\nanother")[1..]);
            frames.extend(id3_frame(version, lyrics, &l));
            let mut p = vec![enc];
            if version == 2 {
                p.extend(b"PNG");
            } else {
                p.extend(b"image/png\0");
            }
            p.push(3); // front cover
            p.extend(&text(enc, "cover")[1..]);
            p.extend(if enc == 1 || enc == 2 { &[0u8, 0][..] } else { &[0u8][..] });
            p.extend(b"\x89PNG\r\n\x1a\n not really a picture");
            frames.extend(id3_frame(version, pic, &p));
            out.push(id3_tag(version, 0, &frames));
        }
        // Unsynchronisation on, and two tags one after another.
        let unsync: Vec<u8> = {
            let f = id3_frame(version, if version == 2 { "TT2" } else { "TIT2" }, b"\0\xff\0x");
            id3_tag(version, 0x80, &f)
        };
        let mut two = unsync.clone();
        two.extend(&out[out.len() - 1]);
        out.push(unsync);
        out.push(two);
    }
    out
}

fn vorbis_sample() -> Vec<u8> {
    let mut b = Vec::new();
    let put = |b: &mut Vec<u8>, s: &[u8]| {
        b.extend((s.len() as u32).to_le_bytes());
        b.extend(s);
    };
    put(&mut b, b"reference libFLAC 1.4.3");
    let entries: [&[u8]; 4] = [b"TITLE=A title", b"ARTIST=Someone", b"REPLAYGAIN_TRACK_GAIN=-3.1 dB", b"=no key"];
    b.extend((entries.len() as u32).to_le_bytes());
    for e in entries {
        put(&mut b, e);
    }
    b
}

fn flac_picture_sample() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(3u32.to_be_bytes());
    b.extend((b"image/png".len() as u32).to_be_bytes());
    b.extend(b"image/png");
    b.extend(5u32.to_be_bytes());
    b.extend(b"cover");
    b.extend([0u8; 16]); // width, height, depth, colors
    let data = b"\x89PNG\r\n\x1a\nsome bytes";
    b.extend((data.len() as u32).to_be_bytes());
    b.extend(data);
    b
}

/// What any reading of tags must hold: the picture's bytes and the values
/// came from the input, so they are no larger than it.
fn sound(tags: &Tags, input: usize, i: usize) {
    if let Some(p) = &tags.picture {
        assert!(p.data.len() <= input, "iteration {i}: a picture larger than its file");
    }
    let text: usize = tags.values.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>()
        + [&tags.title, &tags.artist, &tags.album].iter().map(|t| t.as_ref().map_or(0, |s| s.len())).sum::<usize>();
    // UTF-16 read as UTF-8 at most triples a character's bytes (and a lossy
    // byte becomes three); never more.
    assert!(text <= input * 3 + 16, "iteration {i}: {text} bytes of text from {input}");
}

#[test]
fn damaged_id3_tags_read_what_they_can() {
    let samples = id3_samples();
    let mut rng = Rng::new(20);
    for i in 0..iters(20_000) {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("hymie-id3", &data);
        let mut t = Tags::default();
        let took = tags::read_id3(&data, 0, &mut t);
        // What it says the tags take: whole tags as their headers count them
        // (one that says more than is there is skipped, not read past).
        assert!(took == tags::id3_size(&data), "iteration {i}");
        sound(&t, data.len(), i);
    }
}

#[test]
fn damaged_vorbis_comments_and_pictures_read_what_they_can() {
    let (vc, pic) = (vorbis_sample(), flac_picture_sample());
    let mut rng = Rng::new(21);
    for i in 0..iters(20_000) {
        let mut t = Tags::default();
        let a = mutate(&mut rng, &vc);
        trying("hymie-vorbis", &a);
        tags::vorbis_comments(&a, &mut t);
        sound(&t, a.len(), i);
        let mut t = Tags::default();
        let b = mutate(&mut rng, &pic);
        trying("hymie-flac-picture", &b);
        tags::flac_picture(&b, &mut t);
        sound(&t, b.len(), i);
    }
}

/// A track read the way a player does: some, a seek, some more; bounded, so
/// a damaged file that never ends is found by the clock.
fn play(t: &mut dyn Track, rng: &mut Rng) {
    let ch = t.channels().clamp(1, 64) as usize;
    let mut buf = vec![0f32; 1024 * ch];
    for _ in 0..48 {
        match t.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => assert!(n <= 1024, "{n} frames into a buffer of 1024"),
        }
    }
    let frames = t.frames();
    let to = if frames > 0 && rng.one_in(2) { rng.next_u64() % frames } else { rng.next_u64() };
    if t.seek(to).is_ok() {
        for _ in 0..8 {
            if !matches!(t.read(&mut buf), Ok(n) if n > 0) {
                break;
            }
        }
    }
    assert!(buf.iter().all(|s| s.is_finite()), "samples that are not numbers");
}

#[test]
fn damaged_sound_files_open_or_are_refused() {
    let mut rng = Rng::new(22);
    // Each iteration decodes some of a file: fewer by default than the
    // in-memory readers above.
    for i in 0..iters(300) {
        let k = rng.below(FIXTURES.len());
        let data = mutate(&mut rng, FIXTURES[k]);
        trying("hymie-file", &data);
        let started = Instant::now();
        let _ = format_of(&data);
        let _ = flac_check(&data);
        sound(&file_tags(&data), data.len(), i);
        if let Ok(mut t) = open(data.clone()) {
            assert!(t.channels() > 0 && t.rate() > 0, "iteration {i}: a track of no channels or rate");
            play(t.as_mut(), &mut rng);
        }
        assert!(started.elapsed() < Duration::from_secs(3), "iteration {i} (fixture {k}): {:?}", started.elapsed());
    }
}

/// Inputs a fuzz run broke something with (fixtures/README.md), replayed.
#[test]
fn what_fuzzing_found_stays_fixed() {
    let claims = include_bytes!("../fixtures/fuzz-flac-claims-597gb.flac");
    // The MD5 check said nothing but an abort before; now an answer, at once.
    let t = Instant::now();
    let _ = flac_check(claims);
    assert!(t.elapsed() < Duration::from_secs(2));
    let mut rng = Rng::new(1);
    if let Ok(mut track) = open(claims.to_vec()) {
        play(track.as_mut(), &mut rng);
    }
}
