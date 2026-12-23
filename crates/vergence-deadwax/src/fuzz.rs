//! Damaged input is tried here. AccurateRip files arrive over plain HTTP, and
//! a FLAC from anywhere is decoded in this process. A short `cargo test` run
//! (overflow checks on), longer with `FUZZ_ITERS`. A failure names the input
//! when `FUZZ_KEEP` is set.

use vergence_fuzz::{Rng, iters, mutate, trying};

use crate::accuraterip::{self, MAX_BYTES};

#[test]
fn fuzz_accuraterip_files() {
    let seed = include_bytes!("../fixtures/52nd-street.bin");
    assert!(accuraterip::parse(seed).is_ok());
    let mut rng = Rng::new(0x4152_4950);
    for _ in 0..iters(4_000) {
        let random = rng.one_in(5);
        let data = if random {
            let n = rng.below(80);
            rng.bytes(n)
        } else {
            mutate(&mut rng, seed)
        };
        trying("deadwax-accuraterip", &data);
        if let Ok(blocks) = accuraterip::parse(&data) {
            for block in &blocks {
                assert_eq!(block.tracks.len(), block.track_count as usize);
            }
        }
    }
    let over = vec![0u8; MAX_BYTES + 1];
    assert!(accuraterip::parse(&over).is_err());
}

#[test]
fn fuzz_flac_files() {
    // A short stream the encoder really writes, so the mutators start from
    // frames rather than from random bytes that die on the first check.
    let mut pcm = Vec::with_capacity(512 * 4);
    let mut state = 2026u32;
    for i in 0..512i32 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = ((state >> 8) % 300) as i32 - 150;
        let left = (i.wrapping_mul(40) % 8_000 - 4_000 + noise) as i16;
        let right = (i.wrapping_mul(27) % 6_000 - 3_000 - noise) as i16;
        pcm.extend_from_slice(&left.to_le_bytes());
        pcm.extend_from_slice(&right.to_le_bytes());
    }
    let seed = crate::flac::encode(&pcm, "Deadwax test").expect("a short seed encodes");
    let (audio, info) = crate::flac::decode_pcm(&seed).expect("the seed decodes");
    assert_eq!(audio, pcm);
    assert_eq!(info.channels, 2);
    assert_eq!(info.bits_per_sample, 16);

    let mut rng = Rng::new(0x464c_4143);
    for _ in 0..iters(4_000) {
        let random = rng.one_in(5);
        let data = if random {
            let n = rng.below(80);
            rng.bytes(n)
        } else {
            mutate(&mut rng, &seed)
        };
        trying("deadwax-flac", &data);
        if let Ok((audio, info)) = crate::flac::decode_pcm(&data) {
            let width = info.bits_per_sample.div_ceil(8) as usize;
            let row = info.channels as usize * width;
            assert!(row > 0 && audio.len().is_multiple_of(row), "decoded PCM is whole samples");
        }
    }
}

#[test]
fn fuzz_titles() {
    // The two folder names that used to stop inside a character: a year mark
    // that is an en dash, and a subtitle ending in kanji in brackets.
    let seeds = ["1977 \u{2013} Rumours", "2013 - Box (Disc 1 of 2): Live (\u{6771}\u{4EAC})"];
    for seed in seeds {
        exercise_title(seed);
    }
    let mut rng = Rng::new(0x5449_544C);
    for _ in 0..iters(4_000) {
        let n = rng.below(32);
        let mut text = String::new();
        for _ in 0..n {
            if let Some(ch) = char::from_u32(rng.below(0x110000) as u32) {
                text.push(ch);
            }
        }
        exercise_title(&text);
    }
}

#[test]
fn fuzz_toc_answers() {
    // A short full TOC the parser accepts: one session, a lead-out, track 1
    // at the start. Mutators then shorten the stated length and cut the body.
    let mut body = vec![1, 1];
    body.extend_from_slice(&[1, 0x10, 0, 0xA2, 0, 0, 0, 0, 0, 15, 25]);
    body.extend_from_slice(&[1, 0x10, 0, 1, 0, 0, 0, 0, 0, 2, 0]);
    let mut seed = Vec::with_capacity(2 + body.len());
    seed.push((body.len() >> 8) as u8);
    seed.push(body.len() as u8);
    seed.extend(body);
    assert!(crate::drive::parse(&seed).is_ok());

    let mut rng = Rng::new(0x544F_4300);
    for _ in 0..iters(4_000) {
        let random = rng.one_in(5);
        let data = if random {
            let n = rng.below(80);
            rng.bytes(n)
        } else {
            mutate(&mut rng, &seed)
        };
        trying("deadwax-toc", &data);
        if let Ok((toc, control)) = crate::drive::parse(&data) {
            assert!(!toc.tracks().is_empty());
            let last = toc.tracks().last().expect("a parsed TOC has a track");
            assert!(toc.leadout_lsn() > last.start_lsn);
            for track in toc.tracks() {
                assert!(control.contains_key(&track.number));
            }
        }
    }
}

fn exercise_title(text: &str) {
    trying("deadwax-titles", text.as_bytes());
    let _ = crate::unbox::subtitle(text);
    let _ = crate::unbox::is_set_disc(text);
    let _ = crate::unbox::norm(text);
    let _ = crate::unbox::same_title(text, text);
}
