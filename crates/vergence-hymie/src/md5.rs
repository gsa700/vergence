//! MD5 (RFC 1321), copied from vergence-thumbs: only for checking a FLAC
//! decode against the MD5 its STREAMINFO keeps, never for security.

const S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15,
    21,
];

/// The digest of `data`, as 32 lower-case hex digits.
#[cfg(test)]
pub fn hex(data: &[u8]) -> String {
    let mut m = Md5::new();
    m.update(data);
    m.hex()
}

/// MD5 taken a piece at a time: a FLAC's whole decode is hashed as it is
/// made, never held (a damaged STREAMINFO claimed 597 GB of samples).
pub struct Md5 {
    state: [u32; 4],
    pending: Vec<u8>,
    len: u64,
    k: [u32; 64],
}

impl Md5 {
    pub fn new() -> Md5 {
        // K[i] = floor(abs(sin(i + 1)) * 2^32).
        let k = std::array::from_fn(|i| (((i as f64) + 1.0).sin().abs() * 4294967296.0) as u32);
        Md5 { state: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476], pending: Vec::with_capacity(64), len: 0, k }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        if !self.pending.is_empty() {
            let take = (64 - self.pending.len()).min(data.len());
            self.pending.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.pending.len() < 64 {
                return;
            }
            let block: [u8; 64] = self.pending[..].try_into().unwrap_or([0; 64]);
            self.block(&block);
            self.pending.clear();
        }
        let (blocks, rest) = data.as_chunks::<64>();
        for c in blocks {
            self.block(c);
        }
        self.pending.extend_from_slice(rest);
    }

    pub fn hex(mut self) -> String {
        let bits = self.len.wrapping_mul(8);
        let mut tail = std::mem::take(&mut self.pending);
        tail.push(0x80);
        while tail.len() % 64 != 56 {
            tail.push(0);
        }
        tail.extend_from_slice(&bits.to_le_bytes());
        for c in tail.as_chunks::<64>().0 {
            self.block(c);
        }
        self.state.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
    }

    // `i` picks the round's function and message word as well as S and K.
    #[allow(clippy::needless_range_loop)]
    fn block(&mut self, chunk: &[u8; 64]) {
        let m: [u32; 16] =
            std::array::from_fn(|i| u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap_or([0; 4])));
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(self.k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_rfc_1321_test_suite() {
        assert_eq!(super::hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(super::hex(b"a"), "0cc175b9c0f1b6a831c399e269772661");
        assert_eq!(super::hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(super::hex(b"message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
        assert_eq!(super::hex(b"abcdefghijklmnopqrstuvwxyz"), "c3fcd3d76192e4007dfb496cca67e13b");
        assert_eq!(
            super::hex(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890"),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
    }

    #[test]
    fn pieces_hash_as_the_whole() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7 + i / 13) as u8).collect();
        for cut in [0, 1, 55, 56, 63, 64, 65, 127, 500, 999, 1000] {
            let mut m = super::Md5::new();
            m.update(&data[..cut]);
            for piece in data[cut..].chunks(37) {
                m.update(piece);
            }
            assert_eq!(m.hex(), super::hex(&data), "cut at {cut}");
        }
    }
}
