//! The 31-band analyzer's arithmetic (the Avalonia app's Spectrum.cs).
//!
//! - **Third-octave bands, 20 Hz to 20 kHz**: the ISO 266 centers (1 kHz x
//!   10^(n/10)), each a tenth of a decade wide, as a hardware analyzer
//!   draws them.
//! - **One 4096-point transform** of the samples being heard, on the app's
//!   thread while the analyzer shows, rather than a bank of 31 filters on
//!   the audio thread (which only keeps the samples: player::Tap). The
//!   price is the bottom of the scale: at 44.1 kHz a bin is 10.8 Hz and the
//!   20 Hz band 4.6 Hz wide, so the lowest bands share bins and read
//!   smoothed. Each band takes the bins it overlaps, by the overlap.
//! - **A full-scale sine reads 0 dB in its band.**

use std::f64::consts::PI;
use std::sync::OnceLock;

pub const SIZE: usize = 4096;
pub const BANDS: usize = 31;

/// The bands' centers in Hz.
pub fn center(band: usize) -> f64 {
    1000.0 * 10f64.powf((band as f64 - 17.0) / 10.0)
}

struct Tables {
    hann: Vec<f64>,
    cos: Vec<f64>,
    sin: Vec<f64>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| Tables {
        hann: (0..SIZE).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / SIZE as f64).cos()).collect(),
        cos: (0..SIZE / 2).map(|i| (-2.0 * PI * i as f64 / SIZE as f64).cos()).collect(),
        sin: (0..SIZE / 2).map(|i| (-2.0 * PI * i as f64 / SIZE as f64).sin()).collect(),
    })
}

/// A sine of amplitude A puts A² x 3N²/32 into its half of a Hann-windowed
/// transform (Parseval, with the window's sum of squares 3N/8): divided by
/// that, a full-scale sine reads 0 dB.
const FULL_SCALE: f64 = 3.0 * (SIZE * SIZE) as f64 / 32.0;

/// The bands of `samples` (SIZE of them, one channel) at `rate`, in dB
/// (negative infinity: nothing in the band).
pub fn third_octaves(samples: &[f32], rate: u32, bands: &mut [f32; BANDS]) {
    let t = tables();
    let mut re: Vec<f64> = samples.iter().take(SIZE).zip(&t.hann).map(|(s, w)| *s as f64 * w).collect();
    re.resize(SIZE, 0.0);
    let mut im = vec![0.0; SIZE];
    fft(&mut re, &mut im, t);
    let power: Vec<f64> = (0..=SIZE / 2).map(|k| (re[k] * re[k] + im[k] * im[k]) / FULL_SCALE).collect();
    let bin = rate.max(1) as f64 / SIZE as f64;
    let edge = 10f64.powf(1.0 / 20.0);
    for (b, out) in bands.iter_mut().enumerate() {
        let lo = center(b) / edge / bin;
        let hi = (center(b) * edge / bin).min(SIZE as f64 / 2.0 + 0.5);
        let mut p = 0.0;
        // Bin k covers [k - 0.5, k + 0.5).
        let mut k = (lo + 0.5).floor().max(0.0) as usize;
        while k <= SIZE / 2 && (k as f64) - 0.5 < hi {
            let overlap = hi.min(k as f64 + 0.5) - lo.max(k as f64 - 0.5);
            if overlap > 0.0 {
                p += power[k] * overlap;
            }
            k += 1;
        }
        *out = if p > 0.0 { (10.0 * p.log10()) as f32 } else { f32::NEG_INFINITY };
    }
}

/// In-place radix-2 transform of SIZE points.
fn fft(re: &mut [f64], im: &mut [f64], t: &Tables) {
    let mut j = 0;
    for i in 1..SIZE {
        let mut bit = SIZE >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= SIZE {
        let (step, half) = (SIZE / len, len / 2);
        for i in (0..SIZE).step_by(len) {
            for k in 0..half {
                let (wr, wi) = (t.cos[k * step], t.sin[k * step]);
                let (a, b) = (i + k, i + k + half);
                let tr = re[b] * wr - im[b] * wi;
                let ti = re[b] * wi + im[b] * wr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, amplitude: f64, rate: u32) -> Vec<f32> {
        (0..SIZE).map(|i| (amplitude * (2.0 * PI * hz * i as f64 / rate as f64).sin()) as f32).collect()
    }

    #[test]
    fn a_full_scale_sine_reads_zero_in_its_band() {
        let mut bands = [0.0; BANDS];
        third_octaves(&sine(1000.0, 1.0, 48000), 48000, &mut bands);
        // 1 kHz is band 17.
        assert!(bands[17].abs() < 0.5, "1 kHz band: {}", bands[17]);
        let loudest = (0..BANDS).max_by(|a, b| bands[*a].total_cmp(&bands[*b])).unwrap();
        assert_eq!(loudest, 17);
        // Far bands hear next to nothing (the window's leakage only).
        assert!(bands[5] < -60.0 && bands[29] < -60.0, "{bands:?}");
    }

    #[test]
    fn half_the_amplitude_is_six_db_down() {
        let mut bands = [0.0; BANDS];
        third_octaves(&sine(4000.0, 0.5, 44100), 44100, &mut bands);
        // 4 kHz is band 23.
        assert!((bands[23] + 6.02).abs() < 0.6, "{}", bands[23]);
    }

    #[test]
    fn silence_reads_nothing() {
        let mut bands = [0.0; BANDS];
        third_octaves(&[0.0; SIZE], 44100, &mut bands);
        assert!(bands.iter().all(|b| *b == f32::NEG_INFINITY));
    }

    #[test]
    fn the_centers_run_twenty_hertz_to_twenty_kilohertz() {
        assert!((center(0) - 19.95).abs() < 0.01);
        assert!((center(17) - 1000.0).abs() < 1e-9);
        assert!((center(30) - 19952.6).abs() < 0.1);
    }
}
