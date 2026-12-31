//! What the fuzz tests share (hostile input milestone 1): a deterministic
//! generator, the mutators that damage a valid sample, and the run's length.
//!
//! Test-only: a crate lists it under `[dev-dependencies]`, never as a
//! program's dependency. Our own, not a borrowed fuzzer: every run is the
//! same for a seed (a failure is repeated by its seed and iteration), it runs
//! inside `cargo test`, and `FUZZ_ITERS` lengthens it for the overnight run:
//! `FUZZ_ITERS=2000000 cargo test --release -p <crate> fuzz`.
//!
//! Random bytes rarely get past a format's first check, so the mutators start
//! from a valid sample and change it the ways a crafted or damaged file does:
//! bytes flipped, cut short, spans repeated or moved, and number fields set to
//! the values that break arithmetic (0, 1, the largest, one past a length).

/// A xorshift generator: fast, and the same sequence for a seed everywhere.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number in `0..n` (0 when `n` is 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }

    /// True about once in `n`.
    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next_u64() as u8).collect()
    }

    /// A value that breaks arithmetic more often than a random one does.
    pub fn edgy_u32(&mut self, near: usize) -> u32 {
        let near = near.min(u32::MAX as usize) as u32;
        match self.below(8) {
            0 => 0,
            1 => 1,
            2 => u32::MAX,
            3 => u32::MAX / 2 + 1,
            4 => near,
            5 => near.wrapping_add(1),
            6 => near.wrapping_sub(1),
            _ => self.next_u64() as u32,
        }
    }
}

/// The run's length: `default` in an ordinary `cargo test`, `FUZZ_ITERS` when
/// it is set (the overnight run).
pub fn iters(default: usize) -> usize {
    std::env::var("FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// [`iters`], but at most `most` in the overnight run: for a test whose tries wait
/// for another process, some milliseconds each, where the full count would take
/// longer than tools/fuzz-long.sh gives a crate.
pub fn iters_at_most(default: usize, most: usize) -> usize {
    iters(default).min(most)
}

/// The folder FUZZ_KEEP names, read once: where [`trying`] writes.
fn keep_dir() -> Option<&'static std::path::Path> {
    static DIR: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| std::env::var_os("FUZZ_KEEP").filter(|v| !v.is_empty()).map(Into::into)).as_deref()
}

/// Called with each input before it is tried. Nothing, unless FUZZ_KEEP
/// names a folder: then the input is written there as `<test>.bin`, over the
/// last one, so whatever was being tried when the run ended is on disk, an
/// abort (memory refused) or a loop stopped from outside as much as a panic.
/// A run is the same for its seed, so tools/fuzz-long.sh runs a failed
/// crate again with FUZZ_KEEP set to find the input (slow: a file a try).
pub fn trying(test: &str, data: &[u8]) {
    if let Some(dir) = keep_dir() {
        let _ = std::fs::write(dir.join(format!("{test}.bin")), data);
    }
}

/// One damage to `data`, picked at random: the sample changed the way a
/// crafted or broken file would be.
pub fn mutate_once(rng: &mut Rng, data: &mut Vec<u8>) {
    let n = data.len();
    match rng.below(9) {
        // A byte flipped, a bit at a time or all of it.
        0 if n > 0 => {
            let i = rng.below(n);
            data[i] ^= 1 << rng.below(8);
        }
        1 if n > 0 => {
            let i = rng.below(n);
            data[i] = rng.next_u64() as u8;
        }
        // Cut short, or a span cut out of the middle.
        2 if n > 0 => data.truncate(rng.below(n)),
        3 if n > 1 => {
            let a = rng.below(n);
            let b = (a + 1 + rng.below(16)).min(n);
            data.drain(a..b);
        }
        // Random bytes put in.
        4 => {
            let at = rng.below(n + 1);
            let k = 1 + rng.below(16);
            let more = rng.bytes(k);
            data.splice(at..at, more);
        }
        // A span repeated (a length field now short of its data).
        5 if n > 0 => {
            let a = rng.below(n);
            let b = (a + 1 + rng.below(32)).min(n);
            let span = data[a..b].to_vec();
            let at = rng.below(n + 1);
            data.splice(at..at, span);
        }
        // A number field set to an edge, big- or little-endian: where the
        // lengths, counts and offsets are, this is what breaks them.
        6 | 7 if n >= 4 => {
            let i = rng.below(n - 3);
            let v = rng.edgy_u32(n - i);
            let b = if rng.one_in(2) { v.to_be_bytes() } else { v.to_le_bytes() };
            data[i..i + 4].copy_from_slice(&b);
        }
        8 if n >= 2 => {
            let i = rng.below(n - 1);
            let v = rng.edgy_u32(n - i) as u16;
            let b = if rng.one_in(2) { v.to_be_bytes() } else { v.to_le_bytes() };
            data[i..i + 2].copy_from_slice(&b);
        }
        _ => data.push(rng.next_u64() as u8),
    }
}

/// `sample` damaged one to a handful of times.
pub fn mutate(rng: &mut Rng, sample: &[u8]) -> Vec<u8> {
    let mut data = sample.to_vec();
    let times = 1 + if rng.one_in(3) { rng.below(8) } else { 0 };
    for _ in 0..times {
        mutate_once(rng, &mut data);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_gives_the_same_run() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        let sample = b"VRMT\0\0\0\x04 a sample with some length to it".to_vec();
        for _ in 0..1000 {
            assert_eq!(mutate(&mut a, &sample), mutate(&mut b, &sample));
        }
    }

    #[test]
    fn mutations_change_things_and_never_panic() {
        let mut rng = Rng::new(1);
        let mut changed = 0;
        for len in 0..40 {
            let sample: Vec<u8> = (0..len as u8).collect();
            for _ in 0..200 {
                if mutate(&mut rng, &sample) != sample {
                    changed += 1;
                }
            }
        }
        assert!(changed > 7000, "most mutations change the sample ({changed} of 8000)");
    }
}
