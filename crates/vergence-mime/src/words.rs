//! A header's text: encoded words made letters.
//!
//! A field may only hold plain letters, so anything else is written as
//! `=?utf-8?B?...?=` or `=?iso-8859-1?Q?...?=`, a word at a time. Between two
//! such words the white space is theirs, not the text's, and is dropped.
//! Bytes that are not plain letters and stand there anyway (many programs
//! write them so) are read as UTF-8, else as Windows-1252.

use crate::{Note, charset, head, transfer};

/// The longest text a field gives: a subject or a name beyond this is cut.
pub(crate) const MOST: usize = 64 * 1024;

/// The longest encoded word looked for.
const WORD: usize = 4096;

/// One encoded word at the start of `s`: its text and its length in `s`.
fn word(s: &[u8], notes: &mut Vec<Note>) -> Option<(String, usize)> {
    let rest = s.strip_prefix(b"=?")?;
    // A word is 75 bytes by the standard and often longer in practice; a
    // field of "=?" with no end must not be searched to its end each time.
    let rest = &rest[..rest.len().min(WORD)];
    let q1 = rest.iter().position(|b| *b == b'?')?;
    let name = std::str::from_utf8(&rest[..q1]).ok()?;
    // "utf-8*en": a language after the set, which changes nothing here.
    let name = name.split('*').next().unwrap_or(name);
    let kind = *rest.get(q1 + 1)?;
    if *rest.get(q1 + 2)? != b'?' || name.is_empty() || name.len() > 40 {
        return None;
    }
    let body = &rest[q1 + 3..];
    let stop = body.windows(2).position(|w| w == b"?=")?;
    let body = &body[..stop];
    if body.iter().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    let bytes = match kind {
        b'B' | b'b' => transfer::base64(body, MOST),
        b'Q' | b'q' => transfer::quoted_printable(body, true, MOST),
        _ => return None,
    };
    let (text, known) = charset::decode(&bytes, Some(name));
    if !known {
        notes.push(Note::UnknownCharset);
    }
    Some((text, 2 + q1 + 3 + stop + 2))
}

/// A field's value as text: unfolded, its encoded words decoded, trimmed,
/// and nothing in it that could change how a line of a list reads.
pub(crate) fn text(value: &[u8], notes: &mut Vec<Note>) -> String {
    clean(&decoded(&head::unfolded(value), notes))
}

/// The same for bytes already unfolded, kept as they are otherwise.
pub(crate) fn decoded(value: &[u8], notes: &mut Vec<Note>) -> String {
    let mut out = String::new();
    // Plain bytes waiting to be made text together (a UTF-8 letter may not
    // be cut in two).
    let mut plain: Vec<u8> = Vec::new();
    let mut after_word = false;
    let mut i = 0;
    while i < value.len() && out.len() + plain.len() < MOST {
        let start_of_word = i == 0 || value[i - 1].is_ascii_whitespace() || value[i - 1] == b'(' || after_word;
        if start_of_word
            && value[i] == b'='
            && let Some((text, len)) = word(&value[i..], notes)
        {
            // White space between two encoded words is not text.
            if after_word && plain.iter().all(|b| b.is_ascii_whitespace()) {
                plain.clear();
            }
            out.push_str(&charset::decode(&plain, None).0);
            plain.clear();
            out.push_str(&text);
            i += len;
            after_word = true;
            continue;
        }
        if !value[i].is_ascii_whitespace() {
            after_word = false;
        }
        plain.push(value[i]);
        i += 1;
    }
    out.push_str(&charset::decode(&plain, None).0);
    out
}

/// Trimmed, white space of any kind made one space, and without control
/// characters or the invisible ones that reorder or hide text.
pub(crate) fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
        } else if c.is_control() || hidden(c) {
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    out
}

/// Characters that take no room and change how the rest reads: a sender's
/// name must not be able to put its end before its start. The two joiners
/// stay: some scripts and many emoji are written with them.
fn hidden(c: char) -> bool {
    matches!(c,
        '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
        | '\u{FFF9}'..='\u{FFFB}' | '\u{61C}' | '\u{180E}')
}
