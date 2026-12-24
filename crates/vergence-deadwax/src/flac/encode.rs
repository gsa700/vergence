//! CD audio to a subset FLAC stream.
//!
//! The predictor search is integer after the window. Levinson-Durbin is the
//! only floating point, and it is written as separate `+`, `-`, `*` and `/`
//! so the same samples encode to the same bytes everywhere.

use super::BLOCK_SIZE;
use super::bits::{BitWriter, crc8, crc16, fold};
use super::decode;
use crate::hash;

const MAX_LPC_ORDER: usize = 8;
const MAX_PARTITION_ORDER: usize = 8;
const PRECISION: i32 = 12;

/// Encodes CD audio (16-bit stereo, 44.1 kHz, little-endian) to a FLAC stream.
/// The Vorbis comment is empty and names `vendor`.
pub fn encode(audio: &[u8], vendor: &str) -> Result<Vec<u8>, String> {
    if !audio.len().is_multiple_of(4) {
        return Err("CD audio is whole 16-bit stereo samples.".into());
    }
    let total = audio.len() / 4;
    if total == 0 || total > i32::MAX as usize {
        return Err("CD audio is empty or longer than one encode handles.".into());
    }
    let (samples, _) = audio.as_chunks::<4>();
    let mut left = Vec::with_capacity(total);
    let mut right = Vec::with_capacity(total);
    for s in samples {
        left.push(i32::from(i16::from_le_bytes([s[0], s[1]])));
        right.push(i32::from(i16::from_le_bytes([s[2], s[3]])));
    }
    let md5 = hash::md5(audio);
    let blocks = total.div_ceil(BLOCK_SIZE);
    let frames = encode_frames(&left, &right, total, blocks)?;
    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    out.extend_from_slice(&stream_info(total, &frames, &md5));
    out.extend_from_slice(&vendor_comment(vendor)?);
    for frame in &frames {
        out.extend_from_slice(frame);
    }
    Ok(out)
}

/// Cores the encoder takes at most. A track is encoded while the next one is
/// read, which leaves it seconds, and it starts just as the window shows the
/// change of track: on every core, it made that motion miss frames.
const MAX_WORKERS: usize = 4;

/// Every frame, in order. A frame depends on nothing before it, so the cores
/// share them, and the bytes are the same however many there are.
fn encode_frames(left: &[i32], right: &[i32], total: usize, blocks: usize) -> Result<Vec<Vec<u8>>, String> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let workers = (cores / 2).clamp(1, MAX_WORKERS).min(blocks);
    let share = blocks.div_ceil(workers);
    let encode_share = |first: usize| -> Result<Vec<Vec<u8>>, String> {
        (first..blocks.min(first + share))
            .map(|b| {
                let start = b * BLOCK_SIZE;
                encode_frame(left, right, start, BLOCK_SIZE.min(total - start), b)
            })
            .collect()
    };
    let mut frames = Vec::with_capacity(blocks);
    std::thread::scope(|scope| {
        let handles: Vec<_> =
            (0..blocks).step_by(share).map(|first| scope.spawn(move || encode_share(first))).collect();
        for handle in handles {
            frames.extend(handle.join().map_err(|_| "The FLAC encoder stopped.".to_string())??);
        }
        Ok(frames)
    })
}

fn stream_info(total: usize, frames: &[Vec<u8>], md5: &[u8; 16]) -> Vec<u8> {
    let min = frames.iter().map(Vec::len).min().unwrap_or(0) as u32;
    let max = frames.iter().map(Vec::len).max().unwrap_or(0) as u32;
    let mut w = BitWriter::new();
    w.write(0, 1);
    w.write(0, 7);
    w.write(34, 24);
    w.write(BLOCK_SIZE as u32, 16);
    w.write(BLOCK_SIZE as u32, 16);
    w.write(min, 24);
    w.write(max, 24);
    w.write(44100, 20);
    w.write(1, 3);
    w.write(15, 5);
    w.write((total as u64 >> 32) as u32, 4);
    w.write(total as u32, 32);
    let mut bytes = w.bytes().to_vec();
    bytes.extend_from_slice(md5);
    bytes
}

fn vendor_comment(vendor: &str) -> Result<Vec<u8>, String> {
    let text = vendor.as_bytes();
    let body_len = 4 + text.len() + 4;
    if body_len > 0x00ff_ffff {
        return Err("The vendor string does not fit in one comment block.".into());
    }
    let mut body = vec![0u8; body_len];
    body[..4].copy_from_slice(&(text.len() as u32).to_le_bytes());
    body[4..4 + text.len()].copy_from_slice(text);
    let mut block = vec![0x84, (body_len >> 16) as u8, (body_len >> 8) as u8, body_len as u8];
    block.extend_from_slice(&body);
    Ok(block)
}

fn encode_frame(left: &[i32], right: &[i32], start: usize, n: usize, number: usize) -> Result<Vec<u8>, String> {
    let l = left[start..start + n].to_vec();
    let r = right[start..start + n].to_vec();
    let mut side = vec![0i32; n];
    let mut mid = vec![0i32; n];
    for ((s, m), (&lv, &rv)) in side.iter_mut().zip(mid.iter_mut()).zip(l.iter().zip(&r)) {
        *s = lv - rv;
        *m = (lv + rv) >> 1;
    }
    let pl = subframe_best(&l, 16);
    let pr = subframe_best(&r, 16);
    let ps = subframe_best(&side, 17);
    let pm = subframe_best(&mid, 16);
    // Independent, left/side, side/right, mid/side. The smallest, the first on a tie.
    let choices = [(1i32, &pl, &pr), (8, &pl, &ps), (9, &ps, &pr), (10, &pm, &ps)];
    let mut best = 0;
    for i in 1..choices.len() {
        if choices[i].1.bits + choices[i].2.bits < choices[best].1.bits + choices[best].2.bits {
            best = i;
        }
    }
    let (code, a, b) = choices[best];

    let mut w = BitWriter::new();
    w.write(0xFFF8, 16);
    let size_code = if n == BLOCK_SIZE {
        12
    } else if n <= 256 {
        6
    } else {
        7
    };
    w.write(size_code, 4);
    w.write(9, 4);
    w.write(code as u32, 4);
    w.write(4, 3);
    w.write(0, 1);
    write_coded_number(&mut w, number as u32);
    if size_code == 6 {
        w.write(n as u32 - 1, 8);
    } else if size_code == 7 {
        w.write(n as u32 - 1, 16);
    }
    let header = crc8(w.bytes());
    w.write(u32::from(header), 8);
    a.write(&mut w);
    b.write(&mut w);
    w.align_to_byte();
    let footer = crc16(w.bytes());
    w.write(u32::from(footer), 16);
    let frame = w.bytes().to_vec();

    let mut channels = vec![Vec::new(), Vec::new()];
    let (used, got) = decode::decode_frame(&frame, 0, frame.len(), None, &mut channels)?;
    if got != n || used != frame.len() {
        return Err(format!("FLAC frame {number}: {got} samples decoded, {n} encoded."));
    }
    for i in 0..n {
        if channels[0][i] != i64::from(l[i]) || channels[1][i] != i64::from(r[i]) {
            return Err(format!("FLAC frame {number}: sample {i} decodes differently from what was encoded."));
        }
    }
    Ok(frame)
}

/// The frame number the way UTF-8 codes a character.
fn write_coded_number(w: &mut BitWriter, v: u32) {
    if v < 0x80 {
        w.write(v, 8);
        return;
    }
    let extra = if v < 0x800 {
        1
    } else if v < 0x1_0000 {
        2
    } else if v < 0x20_0000 {
        3
    } else if v < 0x400_0000 {
        4
    } else {
        5
    };
    let lead = (0xFF00u32 >> (extra + 1)) & 0xFF;
    w.write(lead | (v >> (6 * extra)), 8);
    for i in (0..extra).rev() {
        w.write(0x80 | ((v >> (6 * i)) & 0x3F), 8);
    }
}

struct Subframe {
    bits: i64,
    kind: i32,
    bps: i32,
    wasted: i32,
    order: i32,
    precision: i32,
    shift: i32,
    samples: Vec<i32>,
    coef: Vec<i32>,
    residual: Option<Residual>,
}

impl Subframe {
    fn write(&self, w: &mut BitWriter) {
        w.write(0, 1);
        w.write(self.kind as u32, 6);
        w.write(u32::from(self.wasted > 0), 1);
        if self.wasted > 0 {
            w.write_unary(self.wasted as u64 - 1);
        }
        match self.kind {
            0 => w.write_signed(i64::from(self.samples[0]), self.bps as u32),
            1 => {
                for &v in &self.samples {
                    w.write_signed(i64::from(v), self.bps as u32);
                }
            }
            _ => {
                for &sample in self.samples.iter().take(self.order as usize) {
                    w.write_signed(i64::from(sample), self.bps as u32);
                }
                if self.kind >= 32 {
                    w.write((self.precision as u32) - 1, 4);
                    w.write_signed(i64::from(self.shift), 5);
                    for &c in &self.coef {
                        w.write_signed(i64::from(c), self.precision as u32);
                    }
                }
                self.residual.as_ref().expect("a coded subframe has a residual").write(w);
            }
        }
    }

    fn residual_of(&self) -> Vec<i32> {
        let mut r = vec![0; self.samples.len()];
        if self.kind >= 32 {
            lpc_residual(&self.samples, &self.coef, self.shift, &mut r);
        } else {
            fixed_residual(&self.samples, self.order as usize, &mut r);
        }
        r
    }
}

fn subframe_best(x: &[i32], bps: i32) -> Subframe {
    let n = x.len();
    if x.iter().all(|&v| v == x[0]) {
        return Subframe {
            bits: 8 + i64::from(bps),
            kind: 0,
            bps,
            wasted: 0,
            order: 0,
            precision: 0,
            shift: 0,
            samples: x.to_vec(),
            coef: Vec::new(),
            residual: None,
        };
    }
    let mut mixed = 0i32;
    for &v in x {
        mixed |= v;
    }
    let wasted = mixed.trailing_zeros() as i32;
    let s: Vec<i32> = if wasted == 0 { x.to_vec() } else { x.iter().map(|v| v >> wasted).collect() };
    let b = bps - wasted;
    let head = 8 + i64::from(wasted);
    let mut best = Subframe {
        bits: head + n as i64 * i64::from(b),
        kind: 1,
        bps: b,
        wasted,
        order: 0,
        precision: 0,
        shift: 0,
        samples: s.clone(),
        coef: Vec::new(),
        residual: None,
    };
    let mut scratch = vec![0i32; n];
    for o in 0..=4.min(n - 1) {
        if !fixed_residual(&s, o, &mut scratch) {
            continue;
        }
        let estimate = head + o as i64 * i64::from(b) + estimate(&scratch, o, n);
        consider(&mut best, estimate, 8 + o as i32, o as i32, 0, 0, &[]);
    }
    if n > MAX_LPC_ORDER * 2 {
        let max_order = MAX_LPC_ORDER.min(n - 1);
        let lp = coefficients(&s, max_order);
        let mut best_order = 0usize;
        let mut best_estimate = i64::MAX;
        for o in 1..=lp.len() {
            let Some(c) = lp[o - 1].as_deref() else { continue };
            let Some((q, shift)) = quantize(c, PRECISION) else { continue };
            if !lpc_residual(&s, &q, shift, &mut scratch) {
                continue;
            }
            let estimate =
                head + o as i64 * i64::from(b) + 9 + o as i64 * i64::from(PRECISION) + estimate(&scratch, o, n);
            if estimate < best_estimate {
                best_estimate = estimate;
                best_order = o;
            }
            consider(&mut best, estimate, 31 + o as i32, o as i32, PRECISION, shift, &q);
        }
        if best_order > 0 {
            let c = lp[best_order - 1].as_deref().expect("the chosen order has coefficients");
            for p in (PRECISION + 1)..=15 {
                let Some((q, shift)) = quantize(c, p) else { continue };
                if !lpc_residual(&s, &q, shift, &mut scratch) {
                    continue;
                }
                let estimate = head
                    + best_order as i64 * i64::from(b)
                    + 9
                    + best_order as i64 * i64::from(p)
                    + estimate(&scratch, best_order, n);
                consider(&mut best, estimate, 31 + best_order as i32, best_order as i32, p, shift, &q);
            }
        }
    }
    if best.kind != 1 {
        let r = best.residual_of();
        let residual = plan(&r, best.order as usize, n);
        let coef_bits = if best.kind >= 32 { 9 + i64::from(best.order) * i64::from(best.precision) } else { 0 };
        let exact = head + i64::from(best.order) * i64::from(b) + coef_bits + residual.bits;
        if exact >= n as i64 * i64::from(b) + head {
            return verbatim(b, wasted, s, head, n);
        }
        best.bits = exact;
        best.residual = Some(residual);
    }
    best
}

fn verbatim(b: i32, wasted: i32, samples: Vec<i32>, head: i64, n: usize) -> Subframe {
    Subframe {
        bits: head + n as i64 * i64::from(b),
        kind: 1,
        bps: b,
        wasted,
        order: 0,
        precision: 0,
        shift: 0,
        samples,
        coef: Vec::new(),
        residual: None,
    }
}

fn consider(best: &mut Subframe, estimate: i64, kind: i32, order: i32, precision: i32, shift: i32, coef: &[i32]) {
    if estimate >= best.bits {
        return;
    }
    // The bit width and the wasted-bit shift stay with the samples. Only the predictor changes.
    let samples = best.samples.clone();
    let bps = best.bps;
    let wasted = best.wasted;
    *best = Subframe {
        bits: estimate,
        kind,
        bps,
        wasted,
        order,
        precision,
        shift,
        samples,
        coef: coef.to_vec(),
        residual: None,
    };
}

fn fixed_residual(s: &[i32], order: usize, r: &mut [i32]) -> bool {
    for i in order..s.len() {
        let p = match order {
            0 => 0,
            1 => i64::from(s[i - 1]),
            2 => 2 * i64::from(s[i - 1]) - i64::from(s[i - 2]),
            3 => 3 * i64::from(s[i - 1]) - 3 * i64::from(s[i - 2]) + i64::from(s[i - 3]),
            _ => 4 * i64::from(s[i - 1]) - 6 * i64::from(s[i - 2]) + 4 * i64::from(s[i - 3]) - i64::from(s[i - 4]),
        };
        let e = i64::from(s[i]) - p;
        if e > i64::from(i32::MAX) || e < i64::from(i32::MIN) {
            return false;
        }
        r[i] = e as i32;
    }
    true
}

fn lpc_residual(s: &[i32], q: &[i32], shift: i32, r: &mut [i32]) -> bool {
    let order = q.len();
    for i in order..s.len() {
        let mut sum = 0i64;
        for (j, &coef) in q.iter().enumerate() {
            sum += i64::from(coef) * i64::from(s[i - 1 - j]);
        }
        let e = i64::from(s[i]) - (sum >> shift);
        if e > i64::from(i32::MAX) || e < i64::from(i32::MIN) {
            return false;
        }
        r[i] = e as i32;
    }
    true
}

struct Residual {
    bits: i64,
    order: usize,
    partition_order: usize,
    method: i32,
    params: Vec<i32>,
    r: Vec<i32>,
}

impl Residual {
    fn write(&self, w: &mut BitWriter) {
        let n = self.r.len();
        w.write(self.method as u32, 2);
        w.write(self.partition_order as u32, 4);
        let param_bits = if self.method == 0 { 4 } else { 5 };
        let escape = (1u32 << param_bits) - 1;
        let size = n >> self.partition_order;
        for (p, &k) in self.params.iter().enumerate() {
            let from = if p == 0 { self.order } else { p * size };
            let to = (p + 1) * size;
            if k < 0 {
                let width = -1 - k;
                w.write(escape, param_bits);
                w.write(width as u32, 5);
                if width > 0 {
                    for &sample in &self.r[from..to] {
                        w.write_signed(i64::from(sample), width as u32);
                    }
                }
            } else {
                w.write(k as u32, param_bits);
                for &sample in &self.r[from..to] {
                    w.write_rice(sample, k as u32);
                }
            }
        }
    }
}

/// The size at partition order 0, around the mean. It chooses a predictor.
/// The winner is then sized exactly by [`plan`].
fn estimate(r: &[i32], order: usize, n: usize) -> i64 {
    let mut sum = 0u64;
    for &sample in &r[order..n] {
        sum += fold(sample);
    }
    let count = n - order;
    if count == 0 {
        return 6 + 4;
    }
    let mean = sum / count as u64;
    let k0 = if mean == 0 { 0 } else { 63 - mean.leading_zeros() as i32 };
    let mut best = i64::MAX;
    let mut k = (k0 - 1).max(0);
    let last = (k0 + 1).min(30);
    while k <= last {
        let mut q = 0u64;
        for &sample in &r[order..n] {
            q += fold(sample) >> k;
        }
        let bits = q as i64 + count as i64 * i64::from(k + 1);
        if bits < best {
            best = bits;
        }
        k += 1;
    }
    2 + 4 + 5 + best
}

struct Part {
    sums: [u64; 31],
    count: i64,
    lo: i64,
    hi: i64,
}

/// The exact best residual: every partition order, both parameter widths,
/// every parameter, and the escape to raw bits.
fn plan(r: &[i32], order: usize, n: usize) -> Residual {
    let mut max_p = 0;
    while max_p < MAX_PARTITION_ORDER && n.is_multiple_of(1 << (max_p + 1)) && (n >> (max_p + 1)) > order {
        max_p += 1;
    }
    let size = n >> max_p;
    let mut parts = Vec::with_capacity(1 << max_p);
    for p in 0..(1 << max_p) {
        let from = if p == 0 { order } else { p * size };
        let to = (p + 1) * size;
        let mut part = Part { sums: [0; 31], count: (to - from) as i64, lo: 0, hi: 0 };
        for &sample in &r[from..to] {
            let u = fold(sample);
            let mut k = 0;
            while k < 31 && u >> k != 0 {
                part.sums[k] += u >> k;
                k += 1;
            }
            if i64::from(sample) < part.lo {
                part.lo = i64::from(sample);
            }
            if i64::from(sample) > part.hi {
                part.hi = i64::from(sample);
            }
        }
        parts.push(part);
    }

    let mut best: Option<Residual> = None;
    let mut level = max_p;
    loop {
        if level < max_p {
            let half = 1 << level;
            let mut merged = Vec::with_capacity(half);
            for p in 0..half {
                let a = &parts[2 * p];
                let b = &parts[2 * p + 1];
                let mut sums = [0u64; 31];
                for (sum, (left, right)) in sums.iter_mut().zip(a.sums.iter().zip(&b.sums)) {
                    *sum = left + right;
                }
                merged.push(Part { sums, count: a.count + b.count, lo: a.lo.min(b.lo), hi: a.hi.max(b.hi) });
            }
            parts = merged;
        }
        for method in 0..=1 {
            let param_bits = if method == 0 { 4 } else { 5 };
            let max_k = if method == 0 { 14 } else { 30 };
            let mut bits = 2 + 4i64;
            let mut chosen = vec![0i32; parts.len()];
            for (p, part) in parts.iter().enumerate() {
                let mut part_best = i64::MAX;
                for k in 0..=max_k {
                    let cost = part.sums[k] as i64 + part.count * (k as i64 + 1);
                    if cost < part_best {
                        part_best = cost;
                        chosen[p] = k as i32;
                    }
                    if part.sums[k] == 0 {
                        break;
                    }
                }
                let width = signed_width(part.lo, part.hi);
                if width <= 31 && 5 + part.count * i64::from(width) < part_best {
                    part_best = 5 + part.count * i64::from(width);
                    chosen[p] = -1 - width;
                }
                bits += i64::from(param_bits) + part_best;
            }
            if best.as_ref().is_none_or(|have| bits < have.bits) {
                best = Some(Residual { bits, order, partition_order: level, method, params: chosen, r: r.to_vec() });
            }
        }
        if level == 0 {
            break;
        }
        level -= 1;
    }
    best.expect("a block has a partition order")
}

fn signed_width(lo: i64, hi: i64) -> i32 {
    if lo == 0 && hi == 0 {
        return 0;
    }
    fn one(v: i64) -> i32 {
        if v >= 0 { 64 - (v as u64).leading_zeros() as i32 + 1 } else { 64 - ((!v) as u64).leading_zeros() as i32 + 1 }
    }
    one(lo).max(one(hi))
}

/// Predictor coefficients for every order up to `max_order`. `None` where the
/// recursion ended early. The samples are windowed by an integer Tukey(0.5)
/// table, autocorrelated in 64-bit integers, then run through Levinson-Durbin.
fn coefficients(x: &[i32], max_order: usize) -> Vec<Option<Vec<f64>>> {
    let n = x.len();
    let window = tukey_q15(n);
    let mut xw = vec![0i64; n];
    for i in 0..n {
        xw[i] = (i64::from(x[i]) * i64::from(window[i])) >> 15;
    }
    let mut autoc = vec![0.0; max_order + 1];
    for lag in 0..=max_order {
        let mut sum = 0i64;
        for i in lag..n {
            sum += xw[i] * xw[i - lag];
        }
        // Below 2^53, so the integer is exact as a double.
        autoc[lag] = sum as f64;
    }
    let mut result = vec![None; max_order];
    if autoc[0] == 0.0 {
        return result;
    }
    let mut a = vec![0.0; max_order + 1];
    let mut err = autoc[0];
    for m in 1..=max_order {
        let mut acc = autoc[m];
        for j in 1..m {
            acc -= a[j] * autoc[m - j];
        }
        let k = acc / err;
        let mut next = a.clone();
        next[m] = k;
        for j in 1..m {
            next[j] = a[j] - k * a[m - j];
        }
        a = next;
        err *= 1.0 - k * k;
        result[m - 1] = Some(a[1..=m].to_vec());
        if err <= 0.0 {
            break;
        }
    }
    result
}

/// Coefficients as `precision`-bit integers and a right shift of 0 to 15.
/// The shift comes from the largest coefficient's binary exponent, read from
/// the double's bits. Rounding error is carried to the next coefficient.
fn quantize(c: &[f64], precision: i32) -> Option<(Vec<i32>, i32)> {
    let mut cmax = 0.0;
    for &v in c {
        if !v.is_finite() {
            return None;
        }
        let abs = v.abs();
        if abs > cmax {
            cmax = abs;
        }
    }
    if cmax <= 0.0 {
        return None;
    }
    let exponent = ((cmax.to_bits() >> 52) & 0x7ff) as i32 - 1022;
    let shift = 15.min(precision - 1 - exponent);
    if shift < 0 {
        return None;
    }
    let qmax = (1i64 << (precision - 1)) - 1;
    let qmin = -(1i64 << (precision - 1));
    let scale = (1i64 << shift) as f64;
    let mut q = vec![0i32; c.len()];
    let mut error = 0.0;
    for (j, &coef) in c.iter().enumerate() {
        error += coef * scale;
        let v = error.round() as i64;
        q[j] = v.clamp(qmin, qmax) as i32;
        error -= f64::from(q[j]);
    }
    Some((q, shift))
}

/// Tukey(0.5) as integers scaled to 2^15. The cosine is [`deterministic_cos`].
fn tukey_q15(n: usize) -> Vec<i32> {
    let mut w = vec![1 << 15; n];
    let np = (0.25 * n as f64) as i32 - 1;
    if np > 0 {
        let np = np as usize;
        let pi = std::f64::consts::PI;
        for i in 0..=np {
            let a = 0.5 - 0.5 * deterministic_cos(pi * i as f64 / np as f64);
            let b = 0.5 - 0.5 * deterministic_cos(pi * (i + np) as f64 / np as f64);
            w[i] = (a * f64::from(1 << 15)).round() as i32;
            w[n - np - 1 + i] = (b * f64::from(1 << 15)).round() as i32;
        }
    }
    w
}

/// cos(x) for x in [0, 2π], from `+`, `-`, `*` and `/` only.
pub(crate) fn deterministic_cos(mut x: f64) -> f64 {
    let pi = std::f64::consts::PI;
    if x > pi {
        x = 2.0 * pi - x;
    }
    let t = x - pi / 2.0;
    let t2 = t * t;
    let mut s = 1.0 / 51090942171709440000.0;
    s = 1.0 / 121645100408832000.0 - t2 * s;
    s = 1.0 / 355687428096000.0 - t2 * s;
    s = 1.0 / 1307674368000.0 - t2 * s;
    s = 1.0 / 6227020800.0 - t2 * s;
    s = 1.0 / 39916800.0 - t2 * s;
    s = 1.0 / 362880.0 - t2 * s;
    s = 1.0 / 5040.0 - t2 * s;
    s = 1.0 / 120.0 - t2 * s;
    s = 1.0 / 6.0 - t2 * s;
    s = 1.0 - t2 * s;
    -(t * s)
}

#[cfg(test)]
mod tests {
    use super::deterministic_cos;

    #[test]
    fn deterministic_cos_is_accurate() {
        for i in 0..=1000 {
            let x = 2.0 * std::f64::consts::PI * i as f64 / 1000.0;
            let off = (deterministic_cos(x) - x.cos()).abs();
            assert!(off < 1e-14, "cos({x}) off by {off}");
        }
    }
}
