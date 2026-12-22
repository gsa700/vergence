//! AccurateRip files are fetched over plain HTTP, so a damaged or crafted
//! body is tried here. A short `cargo test` run, longer with `FUZZ_ITERS`.
//! A failure names the input when `FUZZ_KEEP` is set.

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
