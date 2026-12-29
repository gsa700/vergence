//! The file's fixed header: 296 bytes, little-endian. It is readable by
//! anyone who has the file and trusted by nobody: the limits are checked before
//! anything is computed from it, and the body's seal covers every byte.

use crate::Error;
use crate::crypto::{Key, NONCE, SALT, SEAL, TAG};

pub(crate) const LEN: usize = 296;
const MAGIC: &[u8; 8] = b"VRGNKEYS";
const VERSION: u16 = 1;
/// Argon2id 1.3, XChaCha20-Poly1305, BLAKE2b. Another library that computes
/// the same needs no new number; another method does.
const METHOD: u16 = 1;

/// The body is padded to a multiple of this, so its size says little.
pub(crate) const BLOCK: usize = 4096;
pub(crate) const BODY_MOST: usize = 16 << 20;
pub(crate) const FILE_MOST: usize = LEN + BODY_MOST + TAG;
const COUNTER_MOST: u64 = 1 << 62;

/// A store key, sealed: its nonce, then 32 bytes and the tag.
pub(crate) const WRAP: usize = 32 + SEAL;

/// What stretching the password costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hardening {
    pub passes: u32,
    pub memory_kib: u32,
}

impl Default for Hardening {
    /// Under a second on a small ARM board, a fifth of one on a desktop.
    fn default() -> Hardening {
        Hardening { passes: 3, memory_kib: 256 * 1024 }
    }
}

impl Hardening {
    /// Too little makes guessing cheap; too much is a file made to stop the machine.
    pub(crate) fn sane(self) -> bool {
        (3..=10).contains(&self.passes)
            && (64 * 1024..=1024 * 1024).contains(&self.memory_kib)
            && u64::from(self.passes) * u64::from(self.memory_kib) <= 4 * 1024 * 1024
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Header {
    pub store_id: [u8; 16],
    pub hardening: Hardening,
    pub salt: [u8; SALT],
    pub password_wrap: [u8; WRAP],
    pub recovery_wrap: [u8; WRAP],
    /// One more at every save.
    pub counter: u64,
    /// Seconds since 1970.
    pub saved_at: u64,
    /// The sealed body's length, its tag included.
    pub body_len: u64,
    pub body_nonce: [u8; NONCE],
    /// Which machine's key the password wrap was made with.
    pub account_id: [u8; 16],
    /// New with every store key: tells versions under an old one apart.
    pub key_id: [u8; 16],
}

impl Header {
    pub fn to_bytes(&self) -> [u8; LEN] {
        let mut out = [0u8; LEN];
        let mut at = 0;
        let mut put = |bytes: &[u8]| {
            out[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        };
        put(MAGIC);
        put(&VERSION.to_le_bytes());
        put(&METHOD.to_le_bytes());
        put(&(LEN as u32).to_le_bytes());
        put(&self.store_id);
        put(&self.hardening.passes.to_le_bytes());
        put(&self.hardening.memory_kib.to_le_bytes());
        put(&self.salt);
        put(&self.password_wrap);
        put(&self.recovery_wrap);
        put(&self.counter.to_le_bytes());
        put(&self.saved_at.to_le_bytes());
        put(&self.body_len.to_le_bytes());
        put(&self.body_nonce);
        put(&self.account_id);
        put(&self.key_id);
        out
    }

    /// The header in front of file, whose whole length must agree with it.
    pub fn parse(file: &[u8]) -> Result<Header, Error> {
        let Some((head, body)) = file.split_first_chunk::<LEN>() else {
            return Err(Error::Damaged("cut short"));
        };
        if &head[..8] != MAGIC {
            return Err(Error::Damaged("not a store"));
        }
        let mut rest = &head[8..];
        if u16::from_le_bytes(take(&mut rest)) != VERSION || u16::from_le_bytes(take(&mut rest)) != METHOD {
            return Err(Error::TooNew);
        }
        if u32::from_le_bytes(take(&mut rest)) as usize != LEN {
            return Err(Error::Damaged("header length"));
        }
        let header = Header {
            store_id: take(&mut rest),
            hardening: Hardening {
                passes: u32::from_le_bytes(take(&mut rest)),
                memory_kib: u32::from_le_bytes(take(&mut rest)),
            },
            salt: take(&mut rest),
            password_wrap: take(&mut rest),
            recovery_wrap: take(&mut rest),
            counter: u64::from_le_bytes(take(&mut rest)),
            saved_at: u64::from_le_bytes(take(&mut rest)),
            body_len: u64::from_le_bytes(take(&mut rest)),
            body_nonce: take(&mut rest),
            account_id: take(&mut rest),
            key_id: take(&mut rest),
        };
        if take::<16>(&mut rest) != [0; 16] {
            return Err(Error::Damaged("reserved bytes"));
        }
        if !header.hardening.sane() {
            return Err(Error::Damaged("hardening settings"));
        }
        if header.counter >= COUNTER_MOST {
            return Err(Error::Damaged("save counter"));
        }
        let plain = body.len().checked_sub(TAG).ok_or(Error::Damaged("cut short"))?;
        if header.body_len != body.len() as u64 || plain == 0 || plain > BODY_MOST || plain % BLOCK != 0 {
            return Err(Error::Damaged("length"));
        }
        Ok(header)
    }

    /// What the password wrap is bound to: the settings too, so weaker ones
    /// written into the file open nothing.
    pub fn password_bound(&self) -> Vec<u8> {
        let head = self.to_bytes();
        [b"vergence-keys 1 password wrap", &head[..56], &self.account_id, &self.key_id].concat()
    }

    /// What the recovery wrap is bound to: not the settings, so changing them
    /// does not need the paper.
    pub fn recovery_bound(&self) -> Vec<u8> {
        let head = self.to_bytes();
        [b"vergence-keys 1 recovery wrap", &head[..32], &self.key_id].concat()
    }

    /// The id a machine's key is known by in the file.
    pub fn account_id_of(account: &Key<32>) -> Result<[u8; 16], Error> {
        let id = account.derive("vergence-keys 1 account id", &[])?;
        Ok(std::array::from_fn(|i| id.bytes()[i]))
    }
}

/// The next N bytes; the callers' sizes add up to the header's.
fn take<const N: usize>(rest: &mut &[u8]) -> [u8; N] {
    let (head, tail) = rest.split_first_chunk::<N>().expect("the header's fields add up to its length");
    *rest = tail;
    *head
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample() -> Header {
        Header {
            store_id: [1; 16],
            hardening: Hardening { passes: 3, memory_kib: 65536 },
            salt: [2; 16],
            password_wrap: [3; WRAP],
            recovery_wrap: [4; WRAP],
            counter: 5,
            saved_at: 6,
            body_len: (BLOCK + TAG) as u64,
            body_nonce: [7; NONCE],
            account_id: [8; 16],
            key_id: [9; 16],
        }
    }

    fn file(h: &Header) -> Vec<u8> {
        let mut f = h.to_bytes().to_vec();
        f.resize(LEN + BLOCK + TAG, 0);
        f
    }

    #[test]
    fn comes_back_and_sits_where_the_format_says() {
        let h = sample();
        let f = file(&h);
        assert_eq!(Header::parse(&f).unwrap(), h);
        for (at, byte) in [(16, 1), (40, 2), (56, 3), (128, 4), (200, 5), (208, 6), (224, 7), (248, 8), (264, 9)] {
            assert!(f[at] == byte && f[at - 1] != byte, "at {at}");
        }
        assert_eq!(f[280..LEN], [0; 16]);
    }

    #[test]
    fn limits() {
        let bad = |change: fn(&mut Header)| {
            let mut h = sample();
            change(&mut h);
            Header::parse(&file(&h)).is_err()
        };
        assert!(bad(|h| h.hardening.passes = 2));
        assert!(bad(|h| h.hardening.passes = 11));
        assert!(bad(|h| h.hardening.memory_kib = 65535));
        assert!(bad(|h| h.hardening.memory_kib = (1 << 20) + 1));
        assert!(bad(|h| h.hardening = Hardening { passes: 5, memory_kib: 1 << 20 }));
        assert!(bad(|h| h.counter = COUNTER_MOST));
        assert!(bad(|h| h.body_len += 1));
        assert!(!bad(|h| h.hardening = Hardening { passes: 4, memory_kib: 1 << 20 }));
        assert!(Hardening::default().sane());
    }

    #[test]
    fn every_length_but_the_right_one_is_refused() {
        let f = file(&sample());
        for n in 0..f.len() {
            assert!(Header::parse(&f[..n]).is_err());
        }
        assert!(Header::parse(&[&f[..], &[0]].concat()).is_err());
        let mut newer = f;
        newer[8] = 2;
        assert!(matches!(Header::parse(&newer), Err(Error::TooNew)));
    }
}
