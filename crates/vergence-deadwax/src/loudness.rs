//! ReplayGain 2.0, measured here rather than by a tool the user would install.
//!
//! Loudness is ITU-R BS.1770 / EBU R128 integrated loudness: K-weighting (a
//! high shelf, then a high-pass), mean square power in 400 ms blocks stepped
//! every 100 ms, an absolute gate at -70 LUFS and a relative gate 10 LU under
//! what survives it. Album loudness gates every block of every track together.
//! It is not an average of the track figures. Gain is the step to -18 LUFS,
//! ReplayGain 2.0's reference. A positive gain is held back so it never lifts
//! the peak over full scale.
//!
//! The figures are meant to be rsgain's to the hundredth of a dB. The filter
//! arithmetic is transcribed in order and is not fused: a fused multiply-add
//! would move the result.

pub const REFERENCE_LUFS: f64 = -18.0;
const RATE: i32 = 44100;
const STEP_FRAMES: usize = (RATE / 10) as usize;
fn absolute_gate() -> f64 {
    10f64.powf((-70.0 + 0.691) / 10.0)
}

/// One track's meter. Feed it 16-bit little-endian stereo at 44.1 kHz, in
/// pieces if needed. A piece may end inside a frame: those bytes are kept
/// and finished by the next piece, so a split on any byte reads the same as
/// the whole.
#[derive(Debug, Clone)]
pub struct LoudnessMeter {
    left: [Biquad; 2],
    right: [Biquad; 2],
    steps: Vec<f64>,
    step_energy: f64,
    step_frames: usize,
    peak: i32,
    /// Bytes of a frame the last piece did not finish. At most 3.
    pending: [u8; 3],
    pending_len: usize,
}

impl Default for LoudnessMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl LoudnessMeter {
    pub fn new() -> Self {
        let left = k_weighting();
        let right = k_weighting();
        Self {
            left,
            right,
            steps: Vec::new(),
            step_energy: 0.0,
            step_frames: 0,
            peak: 0,
            pending: [0; 3],
            pending_len: 0,
        }
    }

    pub fn add(&mut self, mut audio: &[u8]) {
        if self.pending_len > 0 {
            let need = 4 - self.pending_len;
            if audio.len() < need {
                self.pending[self.pending_len..self.pending_len + audio.len()].copy_from_slice(audio);
                self.pending_len += audio.len();
                return;
            }
            let mut frame = [0u8; 4];
            frame[..self.pending_len].copy_from_slice(&self.pending[..self.pending_len]);
            frame[self.pending_len..].copy_from_slice(&audio[..need]);
            self.pending_len = 0;
            self.frame(&frame);
            audio = &audio[need..];
        }
        let whole = audio.len() / 4 * 4;
        let (frames, _) = audio[..whole].as_chunks::<4>();
        for frame in frames {
            self.frame(frame);
        }
        let rest = &audio[whole..];
        self.pending[..rest.len()].copy_from_slice(rest);
        self.pending_len = rest.len();
    }

    fn frame(&mut self, audio: &[u8]) {
        let l = i16::from_le_bytes([audio[0], audio[1]]) as i32;
        let r = i16::from_le_bytes([audio[2], audio[3]]) as i32;
        self.peak = self.peak.max(l.abs()).max(r.abs());
        let fl = filter(&mut self.left, l as f64 / 32768.0);
        let fr = filter(&mut self.right, r as f64 / 32768.0);
        self.step_energy += fl * fl + fr * fr;
        self.step_frames += 1;
        if self.step_frames == STEP_FRAMES {
            self.steps.push(self.step_energy);
            self.step_energy = 0.0;
            self.step_frames = 0;
        }
    }

    /// Largest sample magnitude as a fraction of full scale.
    pub fn peak(&self) -> f64 {
        self.peak as f64 / 32768.0
    }

    /// Mean square of each whole 400 ms block. A part-block at the end is not
    /// measured.
    pub fn blocks(&self) -> Vec<f64> {
        let mut out = Vec::new();
        if self.steps.len() < 4 {
            return out;
        }
        for i in 0..=self.steps.len() - 4 {
            let sum = self.steps[i] + self.steps[i + 1] + self.steps[i + 2] + self.steps[i + 3];
            out.push(sum / (4.0 * STEP_FRAMES as f64));
        }
        out
    }

    /// Integrated loudness in LUFS. `None` when nothing passes the gates.
    pub fn lufs(&self) -> Option<f64> {
        integrated(&self.blocks())
    }
}

/// The album's loudness: every track's blocks gated together.
pub fn album_lufs(tracks: &[LoudnessMeter]) -> Option<f64> {
    let mut blocks = Vec::new();
    for t in tracks {
        blocks.extend(t.blocks());
    }
    integrated(&blocks)
}

fn integrated(blocks: &[f64]) -> Option<f64> {
    let gate = absolute_gate();
    let loud: Vec<f64> = blocks.iter().copied().filter(|b| *b >= gate).collect();
    if loud.is_empty() {
        return None;
    }
    let relative = average(&loud) * 0.1;
    let kept: Vec<f64> = loud.into_iter().filter(|b| *b >= relative).collect();
    if kept.is_empty() {
        return None;
    }
    Some(-0.691 + 10.0 * average(&kept).log10())
}

fn average(xs: &[f64]) -> f64 {
    let mut sum = 0.0;
    for x in xs {
        sum += *x;
    }
    sum / xs.len() as f64
}

/// Gain to the reference, held back so a positive gain never lifts the peak
/// over full scale.
pub fn gain(lufs: f64, peak: f64) -> f64 {
    let mut g = REFERENCE_LUFS - lufs;
    if g > 0.0 && peak > 0.0 && peak * 10f64.powf(g / 20.0) > 1.0 {
        g = -20.0 * peak.log10();
    }
    g
}

/// The ReplayGain tags, as rsgain writes them (`-9.71 dB`, `0.999969`), in
/// the order a file keeps: the track's gain and peak, then the album's.
/// Vorbis comments stay in the order they were written, and a sorted map
/// would put the album first. A track with no measurable loudness gets the
/// album tags only.
pub fn tags(track: &LoudnessMeter, album_lufs: Option<f64>, album_peak: f64) -> Vec<(String, String)> {
    let mut tags = Vec::with_capacity(4);
    if let Some(t) = track.lufs() {
        tags.push(("REPLAYGAIN_TRACK_GAIN".to_string(), format_db(gain(t, track.peak()))));
        tags.push(("REPLAYGAIN_TRACK_PEAK".to_string(), format_fraction(track.peak())));
    }
    if let Some(a) = album_lufs {
        tags.push(("REPLAYGAIN_ALBUM_GAIN".to_string(), format_db(gain(a, album_peak))));
        tags.push(("REPLAYGAIN_ALBUM_PEAK".to_string(), format_fraction(album_peak)));
    }
    tags
}

/// `-0.00` is printed as `0.00`. The rounded value is used only for that
/// test; the printed digits are the unrounded gain, to two places, ties to even.
fn format_db(gain: f64) -> String {
    let shown = if round_ties_even(gain, 2) == 0.0 { 0.0 } else { gain };
    format!("{} dB", format_fixed(shown, 2))
}

/// A peak of n/32768 can land exactly halfway. printf, and so rsgain, rounds
/// ties to even.
pub fn format_fraction(peak: f64) -> String {
    format_fixed(peak, 6)
}

fn format_fixed(x: f64, digits: u32) -> String {
    let neg = x < 0.0;
    let n = round_ties_even_to_int(x.abs(), digits);
    let scale = 10i64.pow(digits);
    let whole = n / scale;
    let frac = (n % scale) as u32;
    let body = format!("{whole}.{frac:0width$}", width = digits as usize);
    if neg && n != 0 { format!("-{body}") } else { body }
}

fn round_ties_even(x: f64, digits: u32) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let n = round_ties_even_to_int(x.abs(), digits);
    sign * (n as f64) / 10f64.powi(digits as i32)
}

fn round_ties_even_to_int(x: f64, digits: u32) -> i64 {
    let scale = 10f64.powi(digits as i32);
    let scaled = x * scale;
    let base = scaled.floor();
    let frac = scaled - base;
    let up = if frac > 0.5 || (frac == 0.5 && (base as i64).rem_euclid(2) != 0) { base + 1.0 } else { base };
    up as i64
}

fn filter(stages: &mut [Biquad; 2], mut x: f64) -> f64 {
    for s in stages.iter_mut() {
        x = s.run(x);
    }
    x
}

/// BS.1770's two stages, designed for 44.1 kHz the way libebur128 does it.
/// The standard prints coefficients for 48 kHz only.
fn k_weighting() -> [Biquad; 2] {
    let mut f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let mut q = 0.7071752369554196;
    let mut k = (std::f64::consts::PI * f0 / RATE as f64).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let mut a0 = 1.0 + k / q + k * k;
    let shelf = Biquad::new(
        (vh + vb * k / q + k * k) / a0,
        2.0 * (k * k - vh) / a0,
        (vh - vb * k / q + k * k) / a0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / q + k * k) / a0,
    );

    f0 = 38.13547087602444;
    q = 0.5003270373238773;
    k = (std::f64::consts::PI * f0 / RATE as f64).tan();
    a0 = 1.0 + k / q + k * k;
    let high_pass = Biquad::new(1.0, -2.0, 1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0);
    [shelf, high_pass]
}

#[derive(Debug, Clone)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn new(b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> Self {
        Self { b0, b1, b2, a1, a2, z1: 0.0, z2: 0.0 }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}
