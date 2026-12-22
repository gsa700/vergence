//! The encoder's own checks: every kind of signal round-trips, and one input
//! makes one file. The file hash is the encoder's, with the vendor string
//! "Deadwax test", so a change in rounding shows up here.

use vergence_deadwax::audio;
use vergence_deadwax::flac::{self, BLOCK_SIZE};

struct Lcg(u32);

impl Lcg {
    fn next(&mut self, range: u32) -> i32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.0 >> 8) % range) as i32
    }
}

fn pcm(frames: usize, mut sample: impl FnMut(usize) -> (i32, i32)) -> Vec<u8> {
    let mut bytes = vec![0u8; frames * 4];
    for i in 0..frames {
        let (l, r) = sample(i);
        let l = l.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let r = r.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        bytes[i * 4..i * 4 + 2].copy_from_slice(&l.to_le_bytes());
        bytes[i * 4 + 2..i * 4 + 4].copy_from_slice(&r.to_le_bytes());
    }
    bytes
}

fn round_trip(audio: &[u8]) -> Vec<u8> {
    let encoded = flac::encode(audio, "Deadwax test").expect("encode");
    let (back, info) = flac::decode_pcm(&encoded).expect("decode");
    assert_eq!(audio, back);
    assert_eq!(audio::md5_hex(audio), hex(&info.md5));
    assert_eq!(
        (44100, 2, 16, audio.len() as u64 / 4),
        (info.sample_rate, info.channels, info.bits_per_sample, info.total_samples)
    );
    encoded
}

#[test]
fn every_kind_of_signal_round_trips_exactly() {
    for signal in [
        "silence",
        "one sample",
        "a frame and one sample",
        "short",
        "tone",
        "noise",
        "full-scale square",
        "wasted bits",
        "mono in stereo",
        "opposite channels",
        "music-like",
    ] {
        let mut rng = Lcg(7);
        let audio = match signal {
            "silence" => pcm(10_000, |_| (0, 0)),
            "one sample" => pcm(1, |_| (1234, -5678)),
            "a frame and one sample" => pcm(BLOCK_SIZE + 1, |i| ((i % 300) as i32 - 150, -((i % 77) as i32))),
            "short" => pcm(100, |i| (i as i32 * 50, -(i as i32) * 30)),
            "tone" => pcm(20_000, |i| {
                let i = i as f64;
                ((12_000.0 * (i * 0.03).sin()) as i32, (9_000.0 * (i * 0.05).sin()) as i32)
            }),
            "noise" => pcm(20_000, |_| (rng.next(65536) - 32768, rng.next(65536) - 32768)),
            "full-scale square" => pcm(20_000, |i| {
                let l = if (i / 50).is_multiple_of(2) { i32::from(i16::MAX) } else { i32::from(i16::MIN) };
                let r = if (i / 37).is_multiple_of(2) { i32::from(i16::MIN) } else { i32::from(i16::MAX) };
                (l, r)
            }),
            "wasted bits" => pcm(20_000, |i| (((i % 512) as i32 - 256) * 8, ((i % 300) as i32 - 150) * 4)),
            "mono in stereo" => pcm(20_000, |i| {
                let v = (10_000.0 * (i as f64 * 0.01).sin()) as i32 + rng.next(64);
                (v, v)
            }),
            "opposite channels" => pcm(20_000, |i| {
                let v = (10_000.0 * (i as f64 * 0.02).sin()) as i32;
                (v, -v)
            }),
            _ => pcm(50_000, |i| {
                let i = i as f64;
                let l = (8_000.0 * (i * 0.013).sin() + 3_000.0 * (i * 0.11).sin()) as i32 + rng.next(200);
                let r = (7_000.0 * (i * 0.017).sin() + 2_500.0 * (i * 0.09).sin()) as i32 + rng.next(200);
                (l, r)
            }),
        };
        round_trip(&audio);
    }
}

#[test]
fn silence_and_mono_compress_to_almost_nothing() {
    let silence = round_trip(&pcm(44_100, |_| (0, 0)));
    assert!(silence.len() < 400, "{} bytes for a second of silence", silence.len());
    let mut rng = Lcg(3);
    let mono = round_trip(&pcm(44_100, |i| {
        let v = (10_000.0 * (i as f64 * 0.01).sin()) as i32 + rng.next(64);
        (v, v)
    }));
    let mut rng = Lcg(3);
    let stereo = round_trip(&pcm(44_100, |i| {
        let i = i as f64;
        ((10_000.0 * (i * 0.01).sin()) as i32 + rng.next(64), (10_000.0 * (i * 0.013).sin()) as i32 + rng.next(64))
    }));
    assert!(
        mono.len() < stereo.len() * 7 / 10,
        "left = right should cost about one channel ({} vs {})",
        mono.len(),
        stereo.len()
    );
}

/// The same samples and the vendor string "Deadwax test" produce this file.
const INPUT_HASH: &str = "aa3d252dce414c1addd646c4b7f973ccad24e354011e3d90406b9a7632f14fab";
const OUTPUT_HASH: &str = "d00b5b2fe3ff8338510f964aa96af7ab9bda7a25d778c5e04314f0f02e04cf33";

#[test]
fn the_same_input_makes_the_same_bytes() {
    assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let mut rng = Lcg(2026);
    let audio = pcm(3 * BLOCK_SIZE + 1234, |i| {
        let i = i as f64;
        let l = (9_000.0 * (i * 0.021).sin() + 4_000.0 * (i * 0.0071).sin()) as i32 + rng.next(300) - 150;
        let r = (8_000.0 * (i * 0.019 + 1.0).sin() + 3_000.0 * (i * 0.0053).sin()) as i32 + rng.next(300) - 150;
        (l, r)
    });
    assert_eq!(hex(&sha256(&audio)), INPUT_HASH, "the samples differ, so the file hash would not be comparable");
    let bytes = round_trip(&audio);
    assert_eq!(hex(&sha256(&bytes)), OUTPUT_HASH);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(message: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
        0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
        0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
        0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
        0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let bit_len = (message.len() as u64).wrapping_mul(8);
    let mut msg = message.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut a: u32 = h[0];
        let mut b: u32 = h[1];
        let mut c: u32 = h[2];
        let mut d: u32 = h[3];
        let mut e: u32 = h[4];
        let mut f: u32 = h[5];
        let mut g: u32 = h[6];
        let mut hh: u32 = h[7];
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}
