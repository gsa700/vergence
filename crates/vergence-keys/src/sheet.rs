//! Every entry with its secrets as a CSV file with Bitwarden's columns, which
//! other programs read. Nothing in it is protected.

use crate::body::{Entry, kind, tag};
use crate::{Error, Store};
use vergence_dm::secret::Wiping;

pub struct Sheet {
    pub bytes: Wiping,
    pub entries: u32,
    /// Entries that hold something this has no column for, or that is not text.
    pub partly: u32,
}

const HEAD: &str =
    "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\r\n";

/// What may become of a text on its way.
#[derive(Clone, Copy, PartialEq)]
enum As {
    /// One line, and never a formula to a program that shows tables: a name or
    /// an address may come from elsewhere.
    Line,
    /// The same, of more than one line.
    Lines,
    /// To the letter, a formula or not: a password or a user name that is
    /// changed opens nothing.
    Exact,
}

pub fn sheet(store: &Store) -> Result<Sheet, Error> {
    // Room for all of it at once: a buffer that grows leaves copies behind.
    let room = |e: &Entry| 64 + e.fields.iter().map(|f| 4 + 2 * f.bytes.len()).sum::<usize>();
    let most = HEAD.len() + store.entries().iter().map(room).sum::<usize>();
    let mut out = Wiping(Vec::with_capacity(most));
    out.0.extend_from_slice(HEAD.as_bytes());
    let mut partly = 0;
    for e in store.entries() {
        let mut whole = e.fields.iter().all(|f| tag::KNOWN.contains(&f.tag));
        let plain = |t| e.get(t).unwrap_or_default();
        let (password, note) = (store.secret(&e.id, tag::PASSWORD)?, store.secret(&e.id, tag::NOTE)?);
        let only_a_note = e.kind == kind::NOTE && ![tag::PASSWORD, tag::USER, tag::PLACE].iter().any(|t| e.has(*t));
        out.0.extend_from_slice(if only_a_note { b",,note," } else { b",,login," });
        whole &= put(&mut out.0, plain(tag::NAME), As::Line);
        out.0.push(b',');
        whole &= put(&mut out.0, note.as_deref().unwrap_or_default(), As::Lines);
        out.0.extend_from_slice(b",,0,");
        whole &= put(&mut out.0, plain(tag::PLACE), As::Line);
        out.0.push(b',');
        whole &= put(&mut out.0, plain(tag::USER), As::Exact);
        out.0.push(b',');
        whole &= put(&mut out.0, password.as_deref().unwrap_or_default(), As::Exact);
        out.0.extend_from_slice(b",\r\n");
        partly += u32::from(!whole);
    }
    debug_assert!(out.len() <= most);
    Ok(Sheet { bytes: out, entries: store.entries().len() as u32, partly })
}

/// False: it is not text, and was left out.
fn put(out: &mut Vec<u8>, value: &[u8], how: As) -> bool {
    let Ok(text) = std::str::from_utf8(value) else { return false };
    if text.is_empty() {
        return true;
    }
    out.push(b'"');
    if how != As::Exact && text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        out.push(b' ');
    }
    for c in text.chars() {
        match c {
            '"' => out.extend_from_slice(b"\"\""),
            '\r' if how == As::Lines => {}
            '\n' | '\t' if how == As::Lines => out.push(c as u8),
            c if c.is_control() && how != As::Exact => out.push(b' '),
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out.push(b'"');
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(value: &[u8], how: As) -> String {
        let mut out = Vec::new();
        assert!(put(&mut out, value, how));
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_text_is_one_cell_and_no_formula() {
        assert_eq!(cell(b"", As::Line), "");
        assert_eq!(cell(b"a, \"b\"", As::Line), "\"a, \"\"b\"\"\"");
        for bad in ["=1+1", "+1", "-1", "@a", "\t=1", "\r=1"] {
            assert!(cell(bad.as_bytes(), As::Line).starts_with("\" "), "{bad:?}");
            assert!(cell(bad.as_bytes(), As::Lines).starts_with("\" "), "{bad:?}");
        }
        assert_eq!(cell("a\nb\u{1b}\u{9b}".as_bytes(), As::Line), "\"a b  \"");
        assert_eq!(cell(b"a\r\n\tb\0", As::Lines), "\"a\n\tb \"");
        // A password is what it is.
        assert_eq!(cell(b"=\"\t,", As::Exact), "\"=\"\"\t,\"");
        assert!(!put(&mut Vec::new(), b"\xff", As::Exact));
    }
}
