//! A structured field's value and its parameters:
//! `text/plain; charset=utf-8; name="a b.txt"`.
//!
//! A parameter's value may be quoted, cut into numbered pieces (`name*0=`,
//! `name*1=`), and written in a character set with percent signs
//! (`name*=utf-8''caf%C3%A9.txt`). Many programs put an encoded word in
//! quotes instead, against the standard; that is read too.

use crate::{Note, charset, head, words};

/// Parameters read from one field; the longest value kept.
const MOST_PARAMS: usize = 64;
const MOST_VALUE: usize = 4096;

/// The value before the first semicolon, in small letters and without
/// comments or spaces, and the parameters, their names in small letters.
pub(crate) fn parse(value: &[u8], notes: &mut Vec<Note>) -> (String, Vec<(String, String)>) {
    let v = head::unfolded(value);
    let mut pieces: Vec<(Vec<u8>, bool)> = vec![(Vec::new(), false)];
    let (mut depth, mut in_quote) = (0u32, false);
    let mut i = 0;
    while i < v.len() {
        let b = v[i];
        i += 1;
        let (piece, quoted) = pieces.last_mut().expect("never empty");
        if in_quote {
            match b {
                b'"' => in_quote = false,
                b'\\' if i < v.len() => {
                    piece.push(v[i]);
                    i += 1;
                }
                _ => piece.push(b),
            }
        } else if depth > 0 {
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
        } else {
            match b {
                b'"' => {
                    in_quote = true;
                    *quoted = true;
                }
                b'(' => depth = 1,
                b';' => {
                    if pieces.len() > MOST_PARAMS * 4 {
                        break;
                    }
                    pieces.push((Vec::new(), false));
                }
                _ => piece.push(b),
            }
        }
    }
    let mut pieces = pieces.into_iter();
    let first = pieces.next().map(|(p, _)| p).unwrap_or_default();
    let main: String = String::from_utf8_lossy(&first)
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(200)
        .collect::<String>()
        .to_lowercase();

    // name -> (number of the piece, in a character set, bytes).
    let mut parts: Vec<(String, u32, bool, Vec<u8>, bool)> = Vec::new();
    for (p, quoted) in pieces {
        let Some(eq) = p.iter().position(|b| *b == b'=') else { continue };
        let name = String::from_utf8_lossy(&p[..eq]).trim().to_ascii_lowercase();
        let mut val = p[eq + 1..].to_vec();
        if !quoted {
            val = val.trim_ascii().to_vec();
        }
        val.truncate(MOST_VALUE);
        let mut bits = name.split('*');
        let base = bits.next().unwrap_or_default().to_string();
        let rest: Vec<&str> = bits.collect();
        // "name", "name*", "name*0", "name*0*".
        let (number, extended) = match rest.as_slice() {
            [] => (0, false),
            [""] => (0, true),
            [n] => (n.parse().unwrap_or(u32::MAX), false),
            [n, ""] => (n.parse().unwrap_or(u32::MAX), true),
            _ => continue,
        };
        if base.is_empty() || number > 1000 {
            continue;
        }
        parts.push((base, number, extended, val, quoted));
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let names: Vec<String> = parts.iter().map(|p| p.0.clone()).collect();
    for name in names {
        if out.iter().any(|(n, _)| *n == name) || out.len() >= MOST_PARAMS {
            continue;
        }
        let mut mine: Vec<_> = parts.iter().filter(|p| p.0 == name).collect();
        mine.sort_by_key(|p| p.1);
        let mut set: Option<String> = None;
        let mut bytes = Vec::new();
        let mut any_extended = false;
        let mut last = None;
        for (k, (_, number, extended, val, _)) in mine.iter().enumerate() {
            // The first of a name, or of a piece's number, counts.
            if last.replace(*number) == Some(*number) {
                continue;
            }
            let mut val = val.as_slice();
            if *extended {
                any_extended = true;
                // The first piece names the set: charset'language'text.
                if k == 0 {
                    let mut it = val.splitn(3, |b| *b == b'\'');
                    if let (Some(cs), Some(_), Some(rest)) = (it.next(), it.next(), it.next()) {
                        set = Some(String::from_utf8_lossy(cs).into_owned());
                        val = rest;
                    }
                }
                bytes.extend(percent(val));
            } else {
                bytes.extend_from_slice(val);
            }
            if bytes.len() > MOST_VALUE {
                bytes.truncate(MOST_VALUE);
                break;
            }
        }
        let text = if any_extended {
            let (text, known) = charset::decode(&bytes, set.as_deref().filter(|s| !s.is_empty()));
            if !known {
                notes.push(Note::UnknownCharset);
            }
            text
        } else {
            words::decoded(&bytes, notes)
        };
        out.push((name, text));
    }
    (main, out)
}

fn percent(v: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len());
    let mut i = 0;
    while i < v.len() {
        let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16)).map(|d| d as u8);
        match (v[i], hex(v.get(i + 1)), hex(v.get(i + 2))) {
            (b'%', Some(h), Some(l)) => {
                out.push(h << 4 | l);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

pub(crate) fn get<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}
