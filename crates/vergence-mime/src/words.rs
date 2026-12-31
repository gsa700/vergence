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

/// One encoded word at the start of `s`: the set it names in small
/// letters, its bytes, and its length in `s`.
fn word(s: &[u8]) -> Option<(String, Vec<u8>, usize)> {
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
    Some((name.to_ascii_lowercase(), bytes, 2 + q1 + 3 + stop + 2))
}

/// A field's value as text: unfolded, its encoded words decoded, trimmed,
/// and nothing in it that could change how a line of a list reads.
pub(crate) fn text(value: &[u8], notes: &mut Vec<Note>) -> String {
    clean(&decoded(&head::unfolded(value), notes))
}

/// The same for bytes already unfolded, kept as they are otherwise.
pub(crate) fn decoded(value: &[u8], notes: &mut Vec<Note>) -> String {
    let mut out = String::new();
    // Encoded words of one set that stand together, their bytes joined
    // before they are made text: the standard forbids cutting a letter in
    // two between words, and older programs do it all the same.
    let mut words: Option<(String, Vec<u8>)> = None;
    let mut end_words = |words: &mut Option<(String, Vec<u8>)>, out: &mut String| {
        if let Some((set, bytes)) = words.take() {
            let (text, known) = charset::decode(&bytes, Some(&set));
            if !known {
                notes.push(Note::UnknownCharset);
            }
            out.push_str(&text);
        }
    };
    // Plain bytes waiting to be made text together (a UTF-8 letter may not
    // be cut in two).
    let mut plain: Vec<u8> = Vec::new();
    let mut after_word = false;
    let mut i = 0;
    while i < value.len() && out.len() + plain.len() + words.as_ref().map_or(0, |w| w.1.len()) < MOST {
        let start_of_word = i == 0 || value[i - 1].is_ascii_whitespace() || value[i - 1] == b'(' || after_word;
        if start_of_word
            && value[i] == b'='
            && let Some((set, bytes, len)) = word(&value[i..])
        {
            // White space between two encoded words is not text.
            if after_word && plain.iter().all(|b| b.is_ascii_whitespace()) {
                plain.clear();
            }
            if !plain.is_empty() || words.as_ref().is_some_and(|w| w.0 != set) {
                end_words(&mut words, &mut out);
                out.push_str(&charset::decode(&plain, None).0);
                plain.clear();
            }
            words.get_or_insert_with(|| (set, Vec::new())).1.extend_from_slice(&bytes);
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
    end_words(&mut words, &mut out);
    out.push_str(&charset::decode(&plain, None).0);
    // Bytes of an older set grow up to threefold as text: the limit is of
    // the text, which is also the most a helper's answer may carry of one.
    let mut end = out.len().min(MOST);
    while !out.is_char_boundary(end) {
        end -= 1;
    }
    out.truncate(end);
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
pub(crate) fn hidden(c: char) -> bool {
    matches!(c,
        '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
        | '\u{FFF9}'..='\u{FFFB}' | '\u{61C}' | '\u{180E}')
}

/// The longest address kept: a mailbox is 64 characters, a domain 255.
pub(crate) const MAILBOX: usize = 320;

/// An address as it is kept, from what was written or from what a helper
/// answered: no white space (but inside quotes, where it is part of the
/// address), no control characters, and none of the hidden ones, the two
/// joiners included: no address is written with them, and one that reads
/// backward or hides a letter is how a sender passes for another.
pub(crate) fn mailbox(s: &str) -> String {
    let mut quoted = false;
    let kept: String = s
        .chars()
        .filter_map(|c| {
            if c == '"' {
                quoted = !quoted;
            }
            match c {
                c if c.is_control() || hidden(c) || matches!(c, '\u{200C}' | '\u{200D}') => None,
                c if c.is_whitespace() => quoted.then_some(' '),
                c => Some(c),
            }
        })
        .take(MAILBOX)
        .collect();
    // Quotes that never close (or were cut off) quote nothing.
    if kept.matches('"').count() % 2 == 1 { kept.replace(' ', "") } else { kept }
}
