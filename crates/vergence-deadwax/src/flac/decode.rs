//! A FLAC decoder for the encoder's own check, and for reading a stream back.
//!
//! It accepts every subframe type, both Rice codings and escapes, wasted bits,
//! and every channel assignment. Both CRCs are checked on every frame, and the
//! MD5 at the end when STREAMINFO gives one. It decodes; it does not play.

use super::bits::{BitReader, crc8, crc16};

/// The most PCM one stream may decode to. STREAMINFO's sample count is not
/// trusted for the allocation: a short file can claim a huge one, and a
/// constant subframe can turn a small frame into a long one.
const MAX_PCM_BYTES: u64 = 1 << 30;

/// What STREAMINFO says about the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    pub min_block: u32,
    pub max_block: u32,
    pub min_frame: u32,
    pub max_frame: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits_per_sample: u32,
    pub total_samples: u64,
    pub md5: [u8; 16],
}

/// The whole stream as interleaved little-endian PCM. For CD audio that is the
/// bytes that were encoded. An all-zero MD5 means the encoder stored none.
pub fn decode_pcm(data: &[u8]) -> Result<(Vec<u8>, StreamInfo), String> {
    let (info, mut at) = read_stream_info(data)?;
    let bytes_per = u64::from(info.bits_per_sample.div_ceil(8));
    let expected = info.total_samples.saturating_mul(u64::from(info.channels)).saturating_mul(bytes_per);
    if expected > MAX_PCM_BYTES {
        return Err(format!("STREAMINFO claims {} samples, more than this decoder reads.", info.total_samples));
    }
    let mut pcm = Vec::new();
    let mut channels = vec![vec![0i64; info.max_block.max(1) as usize]; info.channels as usize];
    let mut row = vec![0u8; info.channels as usize * bytes_per as usize];
    let mut samples = 0u64;
    while at < data.len() {
        if at + 4 > data.len() {
            return Err(format!("A frame header is cut off at byte {at}."));
        }
        let code = data[at + 3] >> 4;
        let count = if code < 8 { u32::from(code) + 1 } else { 2 };
        if count != info.channels {
            return Err(format!("The frame at byte {at} has a different number of channels from STREAMINFO."));
        }
        let (used, block) = decode_frame(data, at, data.len(), Some(&info), &mut channels)?;
        if info.max_block > 0 && block as u32 > info.max_block {
            return Err(format!("The frame at byte {at} is longer than STREAMINFO's largest block."));
        }
        let row_len = u64::from(info.channels) * bytes_per;
        if pcm.len() as u64 + block as u64 * row_len > MAX_PCM_BYTES
            || (info.total_samples > 0 && samples + block as u64 > info.total_samples)
        {
            return Err("More audio than STREAMINFO says, or than this decoder reads.".into());
        }
        at += used;
        let channel_count = info.channels as usize;
        let width = bytes_per as usize;
        let mut i = 0;
        while i < block {
            for (c, ch) in channels.iter().take(channel_count).enumerate() {
                let v = ch[i];
                for (b, byte) in row[c * width..(c + 1) * width].iter_mut().enumerate() {
                    *byte = (v >> (8 * b)) as u8;
                }
            }
            pcm.extend_from_slice(&row);
            i += 1;
        }
        samples += block as u64;
    }
    if info.total_samples > 0 && samples != info.total_samples {
        return Err(format!("{samples} samples decoded, STREAMINFO says {}.", info.total_samples));
    }
    if info.md5.iter().any(|&b| b != 0) && crate::hash::md5(&pcm) != info.md5 {
        return Err("The decoded audio does not match the MD5 in STREAMINFO.".into());
    }
    Ok((pcm, info))
}

/// STREAMINFO, and the index of the first frame.
fn read_stream_info(data: &[u8]) -> Result<(StreamInfo, usize), String> {
    let mut at = 0usize;
    if data.len() >= 10 && data[0] == b'I' && data[1] == b'D' && data[2] == b'3' {
        let size = (usize::from(data[6] & 0x7f) << 21)
            | (usize::from(data[7] & 0x7f) << 14)
            | (usize::from(data[8] & 0x7f) << 7)
            | usize::from(data[9] & 0x7f);
        at = 10 + size + if data[5] & 0x10 != 0 { 10 } else { 0 };
    }
    if data.len() < at.saturating_add(42) || data.get(at..at + 4) != Some(b"fLaC") {
        return Err("Not a FLAC stream.".into());
    }
    at += 4;
    let mut info = None;
    loop {
        if at + 4 > data.len() {
            return Err("The metadata ends early.".into());
        }
        let last = data[at] & 0x80 != 0;
        let kind = data[at] & 0x7f;
        let size = (usize::from(data[at + 1]) << 16) | (usize::from(data[at + 2]) << 8) | usize::from(data[at + 3]);
        at += 4;
        if at + size > data.len() {
            return Err("A metadata block runs past the end.".into());
        }
        if kind == 0 {
            if size < 34 {
                return Err("STREAMINFO is too short.".into());
            }
            let mut r = BitReader::new(data, at, at + size);
            info = Some(StreamInfo {
                min_block: r.read(16)?,
                max_block: r.read(16)?,
                min_frame: r.read(24)?,
                max_frame: r.read(24)?,
                sample_rate: r.read(20)?,
                channels: r.read(3)? + 1,
                bits_per_sample: r.read(5)? + 1,
                total_samples: (u64::from(r.read(4)?) << 32) | u64::from(r.read(32)?),
                md5: data[at + 18..at + 34].try_into().expect("16 md5 bytes"),
            });
        }
        at += size;
        if last {
            break;
        }
    }
    Ok((info.ok_or_else(|| "No STREAMINFO.".to_string())?, at))
}

/// One frame at `data[start..end]`. Returns the frame's length and its block size.
pub(crate) fn decode_frame(
    data: &[u8],
    start: usize,
    end: usize,
    info: Option<&StreamInfo>,
    channels: &mut Vec<Vec<i64>>,
) -> Result<(usize, usize), String> {
    let mut r = BitReader::new(data, start, end);
    if r.read(14)? != 0b11_1111_1111_1110 || r.read(1)? != 0 {
        return Err(format!("No frame sync at byte {start}."));
    }
    r.read(1)?;
    let size_code = r.read(4)? as i32;
    let rate_code = r.read(4)? as i32;
    let channel_code = r.read(4)? as i32;
    let depth_code = r.read(3)? as i32;
    if r.read(1)? != 0 {
        return Err("A reserved frame-header bit is set.".into());
    }

    let first = r.read(8)?;
    let extra = if first < 0x80 {
        0
    } else if first < 0xc0 {
        -1
    } else if first < 0xe0 {
        1
    } else if first < 0xf0 {
        2
    } else if first < 0xf8 {
        3
    } else if first < 0xfc {
        4
    } else if first < 0xfe {
        5
    } else if first == 0xfe {
        6
    } else {
        -1
    };
    if extra < 0 {
        return Err("A malformed frame number.".into());
    }
    for _ in 0..extra {
        if r.read(8)? & 0xc0 != 0x80 {
            return Err("A malformed frame number.".into());
        }
    }

    let block = match size_code {
        1 => 192,
        2..=5 => 576 << (size_code - 2),
        6 => r.read(8)? as usize + 1,
        7 => r.read(16)? as usize + 1,
        8..=15 => 256usize << (size_code - 8),
        _ => return Err("A reserved block size code.".into()),
    };
    match rate_code {
        12 => {
            r.read(8)?;
        }
        13 | 14 => {
            r.read(16)?;
        }
        15 => return Err("A forbidden sample rate code.".into()),
        _ => {}
    }
    let bits = match depth_code {
        0 => info
            .map(|i| i.bits_per_sample as i32)
            .ok_or_else(|| "The sample size is in STREAMINFO, which is missing.".to_string())?,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        7 => 32,
        _ => return Err("A reserved sample size code.".into()),
    };
    let header_end = r.byte_position();
    if r.read(8)? != u32::from(crc8(&data[start..header_end])) {
        return Err(format!("Frame header CRC-8 mismatch at byte {start}."));
    }

    let count = if channel_code < 8 {
        channel_code as usize + 1
    } else if channel_code <= 10 {
        2
    } else {
        return Err("A reserved channel assignment.".into());
    };
    if channels.len() < count {
        channels.resize(count, Vec::new());
    }
    for ch in channels.iter_mut().take(count) {
        if ch.len() < block {
            ch.resize(block, 0);
        }
    }
    for (c, ch) in channels.iter_mut().enumerate().take(count) {
        let side = (channel_code == 8 && c == 1) || (channel_code == 9 && c == 0) || (channel_code == 10 && c == 1);
        subframe(&mut r, ch, block, bits + if side { 1 } else { 0 })?;
    }

    if count == 2 {
        let (left, right) = channels.split_at_mut(1);
        match channel_code {
            8 => {
                for (l, rgt) in left[0].iter().zip(right[0].iter_mut()).take(block) {
                    *rgt = *l - *rgt;
                }
            }
            9 => {
                for (l, rgt) in left[0].iter_mut().zip(right[0].iter()).take(block) {
                    *l += *rgt;
                }
            }
            10 => {
                for (l, rgt) in left[0].iter_mut().zip(right[0].iter_mut()).take(block) {
                    let mid = (*l << 1) | (*rgt & 1);
                    let side = *rgt;
                    *l = (mid + side) >> 1;
                    *rgt = (mid - side) >> 1;
                }
            }
            _ => {}
        }
    }

    r.align_to_byte();
    let crc_at = r.byte_position();
    let crc = r.read(16)?;
    if crc != u32::from(crc16(&data[start..crc_at])) {
        return Err(format!("Frame CRC-16 mismatch at byte {start}."));
    }
    Ok((r.byte_position() - start, block))
}

fn subframe(r: &mut BitReader<'_>, s: &mut [i64], n: usize, mut bits: i32) -> Result<(), String> {
    if r.read(1)? != 0 {
        return Err("A subframe's first bit is not zero.".into());
    }
    let kind = r.read(6)? as i32;
    let wasted = if r.read(1)? == 1 { r.read_unary()? as i32 + 1 } else { 0 };
    bits -= wasted;
    if bits <= 0 {
        return Err("More wasted bits than the sample has.".into());
    }
    if kind == 0 {
        let v = r.read_signed(bits)?;
        s[..n].fill(v);
    } else if kind == 1 {
        for sample in s.iter_mut().take(n) {
            *sample = r.read_signed(bits)?;
        }
    } else if (8..=12).contains(&kind) {
        let order = (kind - 8) as usize;
        if order > n {
            return Err("A predictor order longer than the block.".into());
        }
        for sample in s.iter_mut().take(order) {
            *sample = r.read_signed(bits)?;
        }
        residual(r, s, n, order)?;
        for i in order..n {
            s[i] += match order {
                0 => 0,
                1 => s[i - 1],
                2 => 2 * s[i - 1] - s[i - 2],
                3 => 3 * s[i - 1] - 3 * s[i - 2] + s[i - 3],
                _ => 4 * s[i - 1] - 6 * s[i - 2] + 4 * s[i - 3] - s[i - 4],
            };
        }
    } else if kind >= 32 {
        let order = (kind - 31) as usize;
        if order > n {
            return Err("A predictor order longer than the block.".into());
        }
        for sample in s.iter_mut().take(order) {
            *sample = r.read_signed(bits)?;
        }
        let precision = r.read(4)? as i32 + 1;
        if precision == 16 {
            return Err("An invalid coefficient precision.".into());
        }
        let shift = r.read_signed(5)?;
        if shift < 0 {
            return Err("A negative predictor shift.".into());
        }
        let mut coef = vec![0i64; order];
        for c in &mut coef {
            *c = r.read_signed(precision)?;
        }
        residual(r, s, n, order)?;
        for i in order..n {
            let mut sum = 0i64;
            for (j, &c) in coef.iter().enumerate() {
                sum += c * s[i - 1 - j];
            }
            s[i] += sum >> shift;
        }
    } else {
        return Err(format!("A reserved subframe type ({kind})."));
    }
    if wasted > 0 {
        for v in s.iter_mut().take(n) {
            *v <<= wasted;
        }
    }
    Ok(())
}

fn residual(r: &mut BitReader<'_>, s: &mut [i64], n: usize, order: usize) -> Result<(), String> {
    let method = r.read(2)? as i32;
    if method > 1 {
        return Err("A reserved residual coding method.".into());
    }
    let param_bits = if method == 0 { 4 } else { 5 };
    let escape = (1 << param_bits) - 1;
    let partition_order = r.read(4)? as usize;
    let parts = 1usize << partition_order;
    if (n >> partition_order) < order || ((n & (parts - 1)) != 0 && partition_order > 0) {
        return Err("A partition order the block cannot have.".into());
    }
    let mut i = order;
    for p in 0..parts {
        let count = (n >> partition_order) - if p == 0 { order } else { 0 };
        let k = r.read(param_bits)? as i32;
        if k == escape {
            let raw = r.read(5)? as i32;
            for _ in 0..count {
                s[i] = r.read_signed(raw)?;
                i += 1;
            }
        } else {
            for _ in 0..count {
                s[i] = r.read_rice(k)?;
                i += 1;
            }
        }
    }
    Ok(())
}
