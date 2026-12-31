//! The addresses in a field such as From or To.
//!
//! Read as mail is written, not as the standard wishes: a name before an
//! address in angle brackets, an address alone, a name in a comment after
//! it, groups ("friends: a@b, c@d;"), quoted names, encoded words in names,
//! and semicolons where commas belong.

use crate::{Note, head, words};

/// One sender or recipient.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Address {
    /// The name written with it; often empty.
    pub name: String,
    /// The address itself ("ada@example.org"), as written.
    pub mailbox: String,
}

/// What one address was written as, before its parts are cleaned.
#[derive(Default)]
struct Item {
    /// Outside brackets and comments.
    plain: Vec<u8>,
    /// Inside angle brackets, if there were any.
    angle: Option<Vec<u8>>,
    /// The last comment's text.
    comment: Vec<u8>,
    /// Some of `plain` stood in quotes, as a name does.
    quoted: bool,
    /// Where in `plain` the quotes now open began, and whether a name was
    /// quoted before them.
    quote_at: (usize, bool),
    /// The quotes were an address's own first half ("john doe"@example.org).
    quoted_mailbox: bool,
}

impl Item {
    fn address(self, notes: &mut Vec<Note>) -> Option<Address> {
        let name_of = |bytes: &[u8], notes: &mut Vec<Note>| words::clean(&words::decoded(bytes, notes));
        let mailbox_of = |bytes: &[u8]| {
            let s = String::from_utf8_lossy(bytes);
            // A route before the address ("@a,@b:ada@c") is long obsolete.
            let s = if s.trim_start().starts_with('@') { s.split_once(':').map_or(s.as_ref(), |(_, a)| a) } else { &s };
            words::mailbox(s)
        };
        let (name, mailbox) = match &self.angle {
            Some(a) => (name_of(&self.plain, notes), mailbox_of(a)),
            None if (self.quoted && !self.quoted_mailbox) || !self.plain.contains(&b'@') => {
                // No address to be found: a name alone, kept as one.
                (name_of(&self.plain, notes), String::new())
            }
            None => (name_of(&self.comment, notes), mailbox_of(&self.plain)),
        };
        (!name.is_empty() || !mailbox.is_empty()).then_some(Address { name, mailbox })
    }
}

/// Every address in a field's value, at most `most`.
pub(crate) fn list(value: &[u8], most: usize, notes: &mut Vec<Note>) -> Vec<Address> {
    let v = head::unfolded(value);
    let mut out = Vec::new();
    let mut item = Item::default();
    let (mut depth, mut in_quote, mut in_angle) = (0u32, false, false);
    let mut i = 0;
    let end = |item: &mut Item, out: &mut Vec<Address>, notes: &mut Vec<Note>| {
        if let Some(a) = std::mem::take(item).address(notes) {
            if out.len() < most {
                out.push(a);
            } else {
                notes.push(Note::AddressesCut);
            }
        }
    };
    while i < v.len() {
        let b = v[i];
        i += 1;
        if in_quote {
            match b {
                b'"' => {
                    in_quote = false;
                    // Quotes that end at the @ are the address's, and stay
                    // in it: without them it is another address.
                    if v.get(i) == Some(&b'@') {
                        item.plain.insert(item.quote_at.0, b'"');
                        item.plain.push(b'"');
                        item.quoted = item.quote_at.1;
                        item.quoted_mailbox = true;
                    }
                }
                b'\\' if i < v.len() => {
                    item.plain.push(v[i]);
                    i += 1;
                }
                _ => item.plain.push(b),
            }
        } else if depth > 0 {
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b'\\' if i < v.len() => {
                    item.comment.push(v[i]);
                    i += 1;
                }
                _ => item.comment.push(b),
            }
        } else if in_angle {
            match b {
                b'>' => in_angle = false,
                _ => item.angle.get_or_insert_default().push(b),
            }
        } else {
            match b {
                b'"' => {
                    in_quote = true;
                    item.quote_at = (item.plain.len(), item.quoted);
                    item.quoted = true;
                }
                b'(' => {
                    depth = 1;
                    item.comment.clear();
                }
                b'<' => {
                    in_angle = true;
                    item.angle = Some(Vec::new());
                }
                b',' | b';' => end(&mut item, &mut out, notes),
                // A group's name: what follows are its members.
                b':' if item.angle.is_none() && !item.plain.contains(&b'@') => {
                    item = Item::default();
                }
                _ => item.plain.push(b),
            }
        }
    }
    end(&mut item, &mut out, notes);
    out
}
