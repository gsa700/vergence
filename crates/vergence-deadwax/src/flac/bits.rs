//! Bits most significant first, as every field of a FLAC frame is written.

pub(crate) struct BitWriter {
    buf: Vec<u8>,
    pending: u64,
    pending_bits: u32,
}

impl BitWriter {
    pub(crate) fn new() -> Self {
        Self { buf: Vec::with_capacity(1 << 16), pending: 0, pending_bits: 0 }
    }

    /// The low `bits` bits of `value`. `bits` is 0 to 32.
    pub(crate) fn write(&mut self, value: u32, bits: u32) {
        if bits == 0 {
            return;
        }
        let mask = if bits == 32 { u32::MAX } else { (1u32 << bits) - 1 };
        self.pending = (self.pending << bits) | u64::from(value & mask);
        self.pending_bits += bits;
        while self.pending_bits >= 8 {
            self.pending_bits -= 8;
            let byte = (self.pending >> self.pending_bits) as u8;
            self.buf.push(byte);
        }
        self.pending &= (1u64 << self.pending_bits) - 1;
    }

    /// A two's-complement number in `bits` bits.
    pub(crate) fn write_signed(&mut self, value: i64, bits: u32) {
        let mask = if bits == 32 { u64::from(u32::MAX) } else { (1u64 << bits) - 1 };
        self.write((value as u64 & mask) as u32, bits);
    }

    /// `zeros` zero bits, then a one.
    pub(crate) fn write_unary(&mut self, mut zeros: u64) {
        while zeros >= 32 {
            self.write(0, 32);
            zeros -= 32;
        }
        self.write(1, zeros as u32 + 1);
    }

    /// One residual, Rice coded with parameter `k`.
    pub(crate) fn write_rice(&mut self, residual: i32, k: u32) {
        let folded = fold(residual);
        self.write_unary(folded >> k);
        if k > 0 {
            let rest = (folded & ((1u64 << k) - 1)) as u32;
            self.write(rest, k);
        }
    }

    pub(crate) fn align_to_byte(&mut self) {
        if self.pending_bits > 0 {
            self.write(0, 8 - self.pending_bits);
        }
    }

    /// Whole bytes written so far. The caller has aligned.
    pub(crate) fn bytes(&self) -> &[u8] {
        debug_assert_eq!(self.pending_bits, 0);
        &self.buf
    }
}

/// A residual folded to an unsigned Rice value.
pub(crate) fn fold(r: i32) -> u64 {
    if r >= 0 { u64::from(r as u32) << 1 } else { (((-(i64::from(r))) as u64) << 1) - 1 }
}

/// Most-significant-bit first, through a 64-bit cache.
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    next: usize,
    end: usize,
    cache: u64,
    cache_bits: i32,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(data: &'a [u8], start: usize, end: usize) -> Self {
        Self { data, next: start, end, cache: 0, cache_bits: 0 }
    }

    /// The byte the next unread bit is in, or the next byte on a boundary.
    pub(crate) fn byte_position(&self) -> usize {
        self.next - (self.cache_bits as usize) / 8
    }

    fn refill(&mut self) {
        while self.cache_bits <= 56 && self.next < self.end {
            self.cache |= u64::from(self.data[self.next]) << (56 - self.cache_bits);
            self.next += 1;
            self.cache_bits += 8;
        }
    }

    fn drop_bits(&mut self, bits: i32) {
        self.cache = if bits >= 64 { 0 } else { self.cache << bits };
        self.cache_bits -= bits;
    }

    pub(crate) fn read(&mut self, bits: i32) -> Result<u32, String> {
        if bits == 0 {
            return Ok(0);
        }
        if self.cache_bits < bits {
            self.refill();
        }
        if self.cache_bits < bits {
            return Err("The frame ends early.".into());
        }
        let value = (self.cache >> (64 - bits)) as u32;
        self.drop_bits(bits);
        Ok(value)
    }

    pub(crate) fn read_signed(&mut self, bits: i32) -> Result<i64, String> {
        if bits == 0 {
            return Ok(0);
        }
        // A side channel of 32-bit audio is 33 bits wide.
        let v = if bits > 32 {
            (i64::from(self.read(bits - 32)?) << 32) | i64::from(self.read(32)?)
        } else {
            i64::from(self.read(bits)?)
        };
        let sign = 1i64 << (bits - 1);
        Ok(if v & sign != 0 { v - (1i64 << bits) } else { v })
    }

    pub(crate) fn read_unary(&mut self) -> Result<u64, String> {
        let mut zeros = 0u64;
        loop {
            if self.cache_bits == 0 {
                self.refill();
                if self.cache_bits == 0 {
                    return Err("The frame ends early.".into());
                }
            }
            let lead = self.cache.leading_zeros();
            if lead as i32 >= self.cache_bits {
                zeros += self.cache_bits as u64;
                self.cache = 0;
                self.cache_bits = 0;
                continue;
            }
            zeros += u64::from(lead);
            self.drop_bits(lead as i32 + 1);
            return Ok(zeros);
        }
    }

    pub(crate) fn read_rice(&mut self, k: i32) -> Result<i64, String> {
        let q = self.read_unary()?;
        let folded = (q << k) | u64::from(self.read(k)?);
        Ok(if folded & 1 == 0 { (folded >> 1) as i64 } else { -((folded >> 1) as i64) - 1 })
    }

    pub(crate) fn align_to_byte(&mut self) {
        self.drop_bits(self.cache_bits & 7);
    }
}

/// CRC-8 over a frame header: x^8 + x^2 + x + 1, starting at zero.
pub(crate) fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |crc, &b| CRC8[usize::from(crc ^ b)])
}

/// CRC-16 over a whole frame: x^16 + x^15 + x^2 + 1, starting at zero.
pub(crate) fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |crc, &b| {
        let index = usize::from((crc >> 8) ^ u16::from(b));
        (crc << 8) ^ CRC16[index]
    })
}

const CRC8: [u8; 256] = build8();
const CRC16: [u16; 256] = build16();

const fn build8() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u8;
        let mut j = 0;
        while j < 8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
            j += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

const fn build16() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut j = 0;
        while j < 8 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 };
            j += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}
