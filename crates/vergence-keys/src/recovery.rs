//! The recovery key as it stands on paper: 30 characters in six groups of
//! five, in Crockford's base 32 (no I, L, O or U, which are misread or
//! misheard). A version, the 128 bits, and a check that catches a slip of the
//! pen before the store is blamed.

use crate::Error;
use crate::crypto::{Key, Locked};

const DIGITS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const VERSION: u8 = 1;
const CHARS: usize = 30;
/// 5 bits of version, 128 of key, 17 of check: 150 bits, two short of 19 bytes.
const BYTES: usize = 19;

/// 128 random bits, never chosen by a person: too many to guess, so nothing
/// has to make guessing slow.
#[derive(Debug)]
pub struct RecoveryKey(pub(crate) Key<16>);

impl RecoveryKey {
    pub fn random() -> Result<RecoveryKey, Error> {
        Ok(RecoveryKey(Key::random()?))
    }

    /// Whether the two are the same key.
    pub fn same(&self, other: &RecoveryKey) -> bool {
        self.0.bytes() == other.0.bytes()
    }

    /// As it is written down, ASCII, with dashes between the groups.
    pub fn to_text(&self) -> Result<Locked, Error> {
        let mut bits = Locked::new(BYTES)?;
        let check = self.check()?;
        put(&mut bits, 0, 5, VERSION.into());
        for (i, b) in self.0.bytes().iter().enumerate() {
            put(&mut bits, 5 + 8 * i, 8, (*b).into());
        }
        put(&mut bits, 133, 17, check);
        let mut text = Locked::new(CHARS + CHARS / 5 - 1)?;
        for i in 0..CHARS {
            if i > 0 && i % 5 == 0 {
                text[i + i / 5 - 1] = b'-';
            }
            text[i + i / 5] = DIGITS[get(&bits, 5 * i, 5) as usize];
        }
        Ok(text)
    }

    /// Reads what a person typed: any case, dashes and spaces anywhere, O for
    /// 0, I or L for 1.
    pub fn parse(typed: &[u8]) -> Result<RecoveryKey, Error> {
        let mut bits = Locked::new(BYTES)?;
        let mut n = 0;
        for c in typed.iter().map(u8::to_ascii_uppercase).filter(|c| !matches!(c, b'-' | b' ' | b'\n' | b'\r' | b'\t'))
        {
            let c = match c {
                b'O' => b'0',
                b'I' | b'L' => b'1',
                c => c,
            };
            let digit = DIGITS.iter().position(|d| *d == c).ok_or(Error::Mistyped)?;
            if n == CHARS {
                return Err(Error::Mistyped);
            }
            put(&mut bits, 5 * n, 5, digit as u32);
            n += 1;
        }
        if n != CHARS || get(&bits, 0, 5) != u32::from(VERSION) {
            return Err(Error::Mistyped);
        }
        let mut key = Key::<16>::zeroed()?;
        for i in 0..16 {
            key.bytes_mut()[i] = get(&bits, 5 + 8 * i, 8) as u8;
        }
        let key = RecoveryKey(key);
        if key.check()? != get(&bits, 133, 17) { Err(Error::Mistyped) } else { Ok(key) }
    }

    fn check(&self) -> Result<u32, Error> {
        let sum = self.0.derive("vergence-keys 1 recovery check", &[&[VERSION]])?;
        let b = sum.bytes();
        Ok((u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2])) >> 7)
    }
}

/// Writes the low count bits of value at bit at, first bit first, into zeros.
fn put(bits: &mut [u8], at: usize, count: usize, value: u32) {
    for i in 0..count {
        let bit = (value >> (count - 1 - i) & 1) as u8;
        bits[(at + i) / 8] |= bit << (7 - (at + i) % 8);
    }
}

fn get(bits: &[u8], at: usize, count: usize) -> u32 {
    (at..at + count).fold(0, |v, i| v << 1 | u32::from(bits[i / 8] >> (7 - i % 8) & 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_however_it_is_typed() {
        for _ in 0..200 {
            let key = RecoveryKey::random().unwrap();
            let text = String::from_utf8(key.to_text().unwrap().to_vec()).unwrap();
            assert!(text.len() == 35 && text.split('-').all(|g| g.len() == 5), "{text}");
            let sloppy = text.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l");
            for typed in [&text, &sloppy, &text.replace('-', "")] {
                assert_eq!(RecoveryKey::parse(typed.as_bytes()).unwrap().0.bytes(), key.0.bytes());
            }
        }
    }

    #[test]
    fn slips_are_caught() {
        let text = RecoveryKey::random().unwrap().to_text().unwrap().to_vec();
        let mut missed = 0;
        for i in (0..text.len()).filter(|i| text[*i] != b'-') {
            for d in DIGITS.iter().filter(|d| **d != text[i]) {
                let mut wrong = text.clone();
                wrong[i] = *d;
                missed += usize::from(RecoveryKey::parse(&wrong).is_ok());
            }
        }
        // 930 slips, each missed once in 131,072.
        assert!(missed <= 1, "{missed} missed");
        assert!(RecoveryKey::parse(&text[..34]).is_err());
        assert!(RecoveryKey::parse(&[&text[..], b"0"].concat()).is_err());
        assert!(RecoveryKey::parse(b"").is_err() && RecoveryKey::parse("ü".as_bytes()).is_err());
    }
}
