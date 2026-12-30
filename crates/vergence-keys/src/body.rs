//! What the seal covers: the store's own fields, then the entries.
//!
//! A field is a tag, a length and bytes. Two bits of the tag are for versions
//! that do not know it: one says its bytes are sealed with the secret key (so
//! they are sealed anew when that key changes, whatever they are), the other
//! that it must be understood (so an older version does not write a store it
//! half understands). Unknown tags and kinds are kept as they are.
//!
//! The bytes were sealed by us, but the reader does not lean on that.

use crate::Error;
use crate::crypto::{SEAL, Wiped};
use crate::header::{BLOCK, BODY_MOST};
use std::collections::HashSet;

/// An entry's name in the file, for its life.
pub type Id = [u8; 16];

pub(crate) const ENTRIES_MOST: usize = 10_000;
/// The longest value of one field, before sealing.
pub(crate) const FIELD_MOST: usize = 64 << 10;

/// The tags. The numbers are in people's files: never reuse one.
pub mod tag {
    /// Its bytes are sealed with the secret key.
    pub const SEALED: u16 = 0x8000;
    /// A version that does not know this tag only reads the store.
    pub const MUST_KNOW: u16 = 0x4000;

    pub const NAME: u16 = 1;
    /// A web origin, or a machine's name.
    pub const PLACE: u16 = 2;
    pub const USER: u16 = 3;
    /// Times: 8 bytes, seconds since 1970.
    pub const MADE: u16 = 4;
    pub const CHANGED: u16 = 5;
    pub const USED: u16 = 6;
    /// The store's own: the save counter at which its key was made.
    pub const KEYS_SINCE: u16 = 7;
    /// How many times something was changed: the save counter also counts uses.
    pub const CHANGES: u16 = 8;
    /// The last backup: its time, and the changes there were then.
    pub const BACKED_UP: u16 = 9;
    pub const PASSWORD: u16 = SEALED | 1;
    pub const NOTE: u16 = SEALED | 2;

    pub(crate) const KNOWN: [u16; 11] =
        [NAME, PLACE, USER, MADE, CHANGED, USED, KEYS_SINCE, CHANGES, BACKED_UP, PASSWORD, NOTE];
}

/// What an entry is for.
pub use vergence_dm::keys::window::kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub tag: u16,
    /// For a sealed tag: the nonce and the sealed bytes.
    pub(crate) bytes: Wiped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: Id,
    pub kind: u16,
    pub(crate) fields: Vec<Field>,
}

impl Entry {
    /// Something in it has to be understood and is not.
    pub(crate) fn must_be_left(&self) -> bool {
        self.fields.iter().any(must_know)
    }

    /// A field that is not sealed.
    pub fn get(&self, tag: u16) -> Option<&[u8]> {
        if tag & tag::SEALED != 0 {
            return None;
        }
        self.fields.iter().find(|f| f.tag == tag).map(|f| &f.bytes[..])
    }

    pub fn text(&self, tag: u16) -> Option<&str> {
        self.get(tag).and_then(|b| std::str::from_utf8(b).ok())
    }

    pub fn time(&self, tag: u16) -> Option<u64> {
        self.get(tag)?.try_into().ok().map(u64::from_le_bytes)
    }

    /// Whether it has the field, sealed or not.
    pub fn has(&self, tag: u16) -> bool {
        self.fields.iter().any(|f| f.tag == tag)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Body {
    /// The store's own.
    pub fields: Vec<Field>,
    pub entries: Vec<Entry>,
}

fn must_know(f: &Field) -> bool {
    f.tag & tag::MUST_KNOW != 0 && !tag::KNOWN.contains(&f.tag)
}

fn field_most(tag: u16) -> usize {
    if tag & tag::SEALED != 0 { FIELD_MOST + SEAL } else { FIELD_MOST }
}

impl Body {
    /// Numbers of the store's own; zeros where there is no such field.
    fn own<const N: usize>(&self, tag: u16) -> [u64; N] {
        let field = self.fields.iter().find(|f| f.tag == tag).filter(|f| f.bytes.len() == 8 * N);
        let number = |i: usize, f: &Field| u64::from_le_bytes(f.bytes[8 * i..8 * i + 8].try_into().expect("8 bytes"));
        std::array::from_fn(|i| field.map_or(0, |f| number(i, f)))
    }

    fn set_own(&mut self, tag: u16, numbers: &[u64]) {
        self.fields.retain(|f| f.tag != tag);
        self.fields.push(Field { tag, bytes: Wiped(numbers.iter().flat_map(|n| n.to_le_bytes()).collect()) });
    }

    /// The save counter at which this store's key was made.
    pub fn keys_since(&self) -> u64 {
        let [counter] = self.own(tag::KEYS_SINCE);
        counter
    }

    pub fn set_keys_since(&mut self, counter: u64) {
        self.set_own(tag::KEYS_SINCE, &[counter]);
    }

    pub fn changes(&self) -> u64 {
        let [changes] = self.own(tag::CHANGES);
        changes
    }

    pub fn changed(&mut self) {
        self.set_own(tag::CHANGES, &[self.changes().saturating_add(1)]);
    }

    /// When the last backup was made, 0 for never, and at how many changes.
    pub fn backed_up(&self) -> [u64; 2] {
        self.own(tag::BACKED_UP)
    }

    pub fn set_backed_up(&mut self, at: u64, changes: u64) {
        self.set_own(tag::BACKED_UP, &[at, changes]);
    }

    /// Something here has to be understood and is not.
    pub fn read_only(&self) -> bool {
        self.fields.iter().chain(self.entries.iter().flat_map(|e| &e.fields)).any(must_know)
    }

    /// The bytes to seal, padded. The limits are the reader's, so nothing is
    /// ever written that would not open again.
    pub fn to_bytes(&self) -> Result<Wiped, Error> {
        let size = |fields: &[Field]| fields.iter().map(|f| 6 + f.bytes.len()).sum::<usize>();
        if self.entries.len() > ENTRIES_MOST {
            return Err(Error::TooBig("too many entries"));
        }
        let all = self.fields.iter().chain(self.entries.iter().flat_map(|e| &e.fields));
        if all.into_iter().any(|f| f.bytes.len() > field_most(f.tag)) {
            return Err(Error::TooBig("one field"));
        }
        let used = 8 + size(&self.fields) + self.entries.iter().map(|e| 22 + size(&e.fields)).sum::<usize>();
        let padded = used.next_multiple_of(BLOCK);
        if padded > BODY_MOST {
            return Err(Error::TooBig("the store"));
        }
        let mut out = Vec::with_capacity(padded);
        let put = |out: &mut Vec<u8>, fields: &[Field]| {
            for f in fields {
                out.extend_from_slice(&f.tag.to_le_bytes());
                out.extend_from_slice(&(f.bytes.len() as u32).to_le_bytes());
                out.extend_from_slice(&f.bytes);
            }
        };
        out.extend_from_slice(&(size(&self.fields) as u32).to_le_bytes());
        put(&mut out, &self.fields);
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for e in &self.entries {
            out.extend_from_slice(&((18 + size(&e.fields)) as u32).to_le_bytes());
            out.extend_from_slice(&e.id);
            out.extend_from_slice(&e.kind.to_le_bytes());
            put(&mut out, &e.fields);
        }
        out.resize(padded, 0);
        Ok(Wiped(out))
    }

    pub fn parse(bytes: &[u8]) -> Result<Body, Error> {
        let mut rest = bytes;
        let own = length(&mut rest)?;
        let fields = parse_fields(cut(&mut rest, own)?)?;
        let count = length(&mut rest)?;
        // Before any memory is set aside for them.
        if count > ENTRIES_MOST {
            return Err(Error::Damaged("too many entries"));
        }
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        for _ in 0..count {
            let len = length(&mut rest)?;
            let mut one = cut(&mut rest, len)?;
            let id: Id = array(&mut one)?;
            let kind = u16::from_le_bytes(array(&mut one)?);
            if !seen.insert(id) {
                return Err(Error::Damaged("an entry twice"));
            }
            entries.push(Entry { id, kind, fields: parse_fields(one)? });
        }
        if rest.len() >= BLOCK || rest.iter().any(|b| *b != 0) {
            return Err(Error::Damaged("padding"));
        }
        Ok(Body { fields, entries })
    }
}

fn parse_fields(mut rest: &[u8]) -> Result<Vec<Field>, Error> {
    let mut fields: Vec<Field> = Vec::new();
    let mut seen = HashSet::new();
    while !rest.is_empty() {
        let tag = u16::from_le_bytes(array(&mut rest)?);
        let len = length(&mut rest)?;
        if len > field_most(tag) || (tag & tag::SEALED != 0 && len < SEAL) {
            return Err(Error::Damaged("a field's length"));
        }
        if !seen.insert(tag) {
            return Err(Error::Damaged("a field twice"));
        }
        fields.push(Field { tag, bytes: Wiped(cut(&mut rest, len)?.to_vec()) });
    }
    Ok(fields)
}

fn cut<'a>(rest: &mut &'a [u8], len: usize) -> Result<&'a [u8], Error> {
    let (head, tail) = rest.split_at_checked(len).ok_or(Error::Damaged("the list is cut short"))?;
    *rest = tail;
    Ok(head)
}

fn array<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], Error> {
    let (head, tail) = rest.split_first_chunk::<N>().ok_or(Error::Damaged("the list is cut short"))?;
    *rest = tail;
    Ok(*head)
}

fn length(rest: &mut &[u8]) -> Result<usize, Error> {
    Ok(u32::from_le_bytes(array(rest)?) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_fuzz::{Rng, iters, mutate_once, trying};

    fn field(tag: u16, len: usize) -> Field {
        Field { tag, bytes: Wiped(vec![tag as u8; len]) }
    }

    fn sample() -> Body {
        let entry = |n: u8, fields| Entry { id: [n; 16], kind: n.into(), fields };
        Body {
            fields: vec![field(77, 3)],
            entries: vec![
                entry(1, vec![field(tag::NAME, 5), field(tag::PASSWORD, SEAL + 9), field(0x1234, 0)]),
                entry(2, vec![]),
                entry(250, vec![field(tag::NOTE, SEAL), field(tag::USED, 8)]),
            ],
        }
    }

    #[test]
    fn comes_back_with_what_it_does_not_know() {
        for body in [Body::default(), sample()] {
            let bytes = body.to_bytes().unwrap();
            assert_eq!(bytes.len(), BLOCK);
            assert_eq!(Body::parse(&bytes).unwrap(), body);
        }
    }

    #[test]
    fn twice_is_refused() {
        let mut b = sample();
        b.entries[1].id = [1; 16];
        assert!(Body::parse(&b.to_bytes().unwrap()).is_err());
        let mut b = sample();
        b.entries[0].fields.push(field(tag::NAME, 1));
        assert!(Body::parse(&b.to_bytes().unwrap()).is_err());
    }

    #[test]
    fn padding_is_zeros_and_less_than_a_block() {
        let mut bytes = sample().to_bytes().unwrap();
        *bytes.0.last_mut().unwrap() = 1;
        assert!(Body::parse(&bytes).is_err());
        *bytes.0.last_mut().unwrap() = 0;
        bytes.0.resize(3 * BLOCK, 0);
        assert!(Body::parse(&bytes).is_err());
    }

    #[test]
    fn what_must_be_known_and_is_not_makes_it_read_only() {
        let mut b = sample();
        assert!(!b.read_only());
        b.entries[1].fields.push(field(tag::MUST_KNOW | 99, 1));
        assert!(b.read_only());
    }

    #[test]
    fn the_writer_keeps_the_readers_limits() {
        let mut b = sample();
        b.entries[1].fields.push(field(tag::NAME, FIELD_MOST));
        assert_eq!(Body::parse(&b.to_bytes().unwrap()).unwrap(), b);
        b.entries[1].fields[0].bytes.0.push(0);
        assert!(matches!(b.to_bytes(), Err(Error::TooBig(_))));
        let entry = |n: u32, len| {
            let mut id = [0; 16];
            id[..4].copy_from_slice(&n.to_le_bytes());
            Entry { id, kind: 1, fields: vec![field(tag::NAME, len)] }
        };
        b.entries = (0..10_000).map(|n| entry(n, 1000)).collect();
        assert_eq!(Body::parse(&b.to_bytes().unwrap()).unwrap(), b);
        b.entries.push(entry(10_000, 1));
        assert!(b.to_bytes().is_err());
        b.entries = (0..260).map(|n| entry(n, FIELD_MOST)).collect();
        assert!(b.to_bytes().is_err());
    }

    #[test]
    fn fuzz_body() {
        let (mut rng, good) = (Rng::new(0x6b65_7973), sample().to_bytes().unwrap());
        for _ in 0..iters(20_000) {
            // Mostly the part with something in it, not the padding.
            let mut data = good[..if rng.one_in(4) { good.len() } else { 200 }].to_vec();
            for _ in 0..=rng.below(3) {
                mutate_once(&mut rng, &mut data);
            }
            trying("keys-body", &data);
            if let Ok(body) = Body::parse(&data) {
                assert_eq!(Body::parse(&body.to_bytes().unwrap()).unwrap(), body);
            }
        }
    }
}
