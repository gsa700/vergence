//! A header block: where it ends, and its fields.
//!
//! Lines end with CR LF, or with LF alone (messages kept by other programs
//! often do). A line that starts with a space or a tab continues the field
//! before it. The block ends at the first empty line, or where the bytes do.

use std::ops::Range;

use crate::{Limits, Note};

/// One header field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Its name in small letters ("content-type").
    pub name: String,
    /// Where its value is in the message: after the colon, to the end of its
    /// last line, the line ends inside it still there.
    pub value: Range<usize>,
}

/// The next line in `raw[at..end]`: its bytes without the line end, and
/// where the line after it starts.
pub(crate) fn line(raw: &[u8], at: usize, end: usize) -> (Range<usize>, usize) {
    let stop = raw[at..end].iter().position(|b| *b == b'\n').map_or(end, |i| at + i);
    let next = (stop + 1).min(end);
    let text_end = if stop > at && raw[stop - 1] == b'\r' { stop - 1 } else { stop };
    (at..text_end, next)
}

/// The fields of the header block at the start of `within`, and where the
/// contents begin.
pub(crate) fn fields(raw: &[u8], within: Range<usize>, limits: &Limits, notes: &mut Vec<Note>) -> (Vec<Field>, usize) {
    let end = within.end;
    let mut out: Vec<Field> = Vec::new();
    let mut at = within.start;
    while at < end {
        if at - within.start >= limits.header_bytes {
            notes.push(Note::HeadersCut);
            return (out, at);
        }
        let (text, next) = line(raw, at, end);
        if text.is_empty() {
            return (out, next);
        }
        let bytes = &raw[text.clone()];
        if bytes[0] == b' ' || bytes[0] == b'\t' {
            // More of the field before; before any field, nothing.
            if let Some(f) = out.last_mut() {
                f.value.end = text.end;
            }
        } else if let Some(colon) = name_end(bytes) {
            if out.len() >= limits.fields {
                notes.push(Note::FieldsCut);
                // To the block's end without keeping more.
                return (out, skip_to_blank(raw, next, end));
            }
            let name = String::from_utf8_lossy(&bytes[..colon]).trim_end().to_ascii_lowercase();
            out.push(Field { name, value: text.start + colon + 1..text.end });
        } else if out.is_empty() && bytes.starts_with(b"From ") {
            // The line a mailbox file puts before each message.
        } else {
            // Not a field: the contents begin here, with no empty line
            // between (a message written by hand, or not a message at all).
            return (out, at);
        }
        at = next;
    }
    (out, end)
}

fn skip_to_blank(raw: &[u8], mut at: usize, end: usize) -> usize {
    while at < end {
        let (text, next) = line(raw, at, end);
        at = next;
        if text.is_empty() {
            break;
        }
    }
    at
}

/// Where a field's name ends on this line: at a colon, with only printable
/// characters and no space before it (spaces just before the colon allowed).
fn name_end(line: &[u8]) -> Option<usize> {
    let colon = line.iter().position(|b| *b == b':')?;
    let name = line[..colon].trim_ascii_end();
    (!name.is_empty() && name.len() <= 200 && name.iter().all(|b| (33..127).contains(b))).then_some(colon)
}

/// A value with its line ends taken out: the lines of a folded field joined
/// as they were written, the space that began each kept.
pub(crate) fn unfolded(value: &[u8]) -> Vec<u8> {
    value.iter().copied().filter(|b| *b != b'\r' && *b != b'\n').collect()
}

/// The identifiers in a field such as Message-ID or References: what stands
/// between angle brackets, each once, in order.
pub(crate) fn ids(value: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = None;
    for (i, b) in value.iter().enumerate() {
        match b {
            b'<' => open = Some(i + 1),
            b'>' => {
                if let Some(start) = open.take() {
                    let id: String = String::from_utf8_lossy(&value[start..i])
                        .chars()
                        .filter(|c| !c.is_whitespace() && !c.is_control())
                        .collect();
                    if !id.is_empty() && id.len() <= 998 && !out.contains(&id) && out.len() < 1000 {
                        out.push(id);
                    }
                }
            }
            _ => {}
        }
    }
    out
}
