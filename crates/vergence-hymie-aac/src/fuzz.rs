//! Damaged AAC in MP4 (hostile input milestone 1, step 3): the long run of
//! tests.rs's damage test. Every fixture damaged, opened as a player opens
//! it, read, sought and read again: an error or wrong sound, never a panic
//! or a loop. Deterministic; FUZZ_ITERS lengthens it:
//! `FUZZ_ITERS=200000 cargo test --release -p vergence-hymie-aac fuzz`.

use std::time::{Duration, Instant};

use vergence_fuzz::{Rng, iters, mutate, trying};

use super::*;

const FIXTURES: [&[u8]; 4] = [
    include_bytes!("../../vergence-hymie/fixtures/aac44.m4a"),
    include_bytes!("../../vergence-hymie/fixtures/aac48.m4a"),
    include_bytes!("../../vergence-hymie/fixtures/aacburst.m4a"),
    include_bytes!("../../vergence-hymie/fixtures/aac.m4a"),
];

#[test]
fn damaged_aac_opens_or_is_refused() {
    let mut rng = Rng::new(30);
    for i in 0..iters(300) {
        let k = rng.below(FIXTURES.len());
        let data = mutate(&mut rng, FIXTURES[k]);
        trying("aac-file", &data);
        let started = Instant::now();
        if let Ok(mut t) = open(data) {
            let ch = t.channels().clamp(1, 64) as usize;
            let mut buf = vec![0f32; 1024 * ch];
            for _ in 0..48 {
                if !matches!(t.read(&mut buf), Ok(n) if n > 0) {
                    break;
                }
            }
            let to = rng.next_u64() % t.frames().max(1);
            if t.seek(to).is_ok() {
                let _ = t.read(&mut buf);
            }
            assert!(buf.iter().all(|s| s.is_finite()), "iteration {i}: samples that are not numbers");
        }
        assert!(started.elapsed() < Duration::from_secs(3), "iteration {i} (fixture {k}): {:?}", started.elapsed());
    }
}
