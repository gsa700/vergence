//! Passwords made for a person, from the system's random numbers.

use std::io::Read;

pub const SHORTEST: u8 = 8;
pub const LONGEST: u8 = 40;

/// Without those that are read for one another: l, I and 1, O and 0.
const LETTERS: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ";
const DIGITS: &[u8] = b"23456789";
/// None that a shell or a form is likely to take for something else.
const SYMBOLS: &[u8] = b"-_.!@#%&*+=?";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recipe {
    pub length: u8,
    pub letters: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for Recipe {
    fn default() -> Recipe {
        Recipe { length: 18, letters: true, digits: true, symbols: true }
    }
}

impl Recipe {
    fn kinds(&self) -> Vec<&'static [u8]> {
        let all = [(self.letters, LETTERS), (self.digits, DIGITS), (self.symbols, SYMBOLS)];
        all.into_iter().filter(|(on, _)| *on).map(|(_, k)| k).collect()
    }

    /// Nothing to make one of.
    pub fn is_empty(&self) -> bool {
        self.kinds().is_empty()
    }
}

/// None where the system gives no random numbers.
pub fn password(r: &Recipe) -> Option<String> {
    let mut f = std::io::BufReader::with_capacity(256, std::fs::File::open("/dev/urandom").ok()?);
    from(r, || {
        let mut b = [0];
        f.read_exact(&mut b).ok().map(|()| b[0])
    })
}

/// One of all those that have each kind, every one as likely as the next.
fn from(r: &Recipe, mut random: impl FnMut() -> Option<u8>) -> Option<String> {
    let kinds = r.kinds();
    let all = kinds.concat();
    let length = usize::from(r.length.clamp(SHORTEST, LONGEST));
    if all.is_empty() {
        return None;
    }
    // A byte past the last whole round of them would favor the first few.
    let fair = 256 - 256 % all.len();
    loop {
        let mut made = String::with_capacity(length);
        while made.len() < length {
            let b = usize::from(random()?);
            if b < fair {
                made.push(char::from(all[b % all.len()]));
            }
        }
        // Begun again whole: one put in its place would be easier to guess.
        if kinds.iter().all(|k| made.bytes().any(|b| k.contains(&b))) {
            return Some(made);
        }
        drop(vergence_dm::secret::Wiping(made.into_bytes()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_long_as_asked_and_of_each_kind() {
        for length in [8, 18, 40] {
            for bits in 1..8 {
                let r = Recipe { length, letters: bits & 1 > 0, digits: bits & 2 > 0, symbols: bits & 4 > 0 };
                for _ in 0..50 {
                    let p = password(&r).unwrap();
                    assert_eq!(p.len(), usize::from(length));
                    for (on, kind) in [(r.letters, LETTERS), (r.digits, DIGITS), (r.symbols, SYMBOLS)] {
                        assert_eq!(p.bytes().any(|b| kind.contains(&b)), on, "{p}");
                    }
                }
            }
        }
        assert!(password(&Recipe { letters: false, digits: false, symbols: false, length: 18 }).is_none());
        assert_ne!(password(&Recipe::default()), password(&Recipe::default()));
    }

    #[test]
    fn no_character_more_likely_than_another() {
        // Every byte once, over and over: each character as often as the next.
        let r = Recipe { length: 40, letters: true, digits: false, symbols: false };
        let mut n = 0u8;
        let mut next = || {
            n = n.wrapping_add(1);
            Some(n.wrapping_sub(1))
        };
        let whole = 256 - 256 % LETTERS.len();
        let mut seen = std::collections::HashMap::new();
        for _ in 0..whole {
            for b in from(&r, &mut next).unwrap().bytes() {
                *seen.entry(b).or_insert(0) += 1;
            }
        }
        assert_eq!(seen.len(), LETTERS.len());
        assert!(seen.values().all(|n| *n == whole * 40 / LETTERS.len()), "{seen:?}");
    }

    #[test]
    fn no_random_numbers_no_password() {
        assert_eq!(from(&Recipe::default(), || None), None);
    }
}
