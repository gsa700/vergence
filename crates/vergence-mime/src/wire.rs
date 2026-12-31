//! What the helper is asked and what it answers, as bytes.
//!
//! A request is a kind, its numbers, and the message's bytes with their
//! length before them. An answer is a length and that many bytes. Numbers
//! are little-endian; text is its length and UTF-8.
//!
//! The answer is read with as much distrust as the message was: a helper
//! that a crafted message took over says whatever it likes. So [`message`]
//! takes nothing on its word: every count is checked against the limits and
//! against the bytes that are there, every place against the message's
//! length and the part it lies in, and every text is cleaned again here.

use std::ops::Range;

use crate::part::{Disposition, Encoding, Part};
use crate::{Address, Date, Field, Limits, Message, Note, Summary, words};

/// Request kinds.
pub(crate) const READ: u8 = 1;
pub(crate) const CONTENTS: u8 = 2;

/// The largest message handed to the helper. A larger one is kept and
/// listed, but not read into.
pub const MOST_MESSAGE: usize = 64 << 20;
/// The largest answer to a read: far above any message's that keeps to the
/// limits.
pub(crate) const MOST_ANSWER: usize = 8 << 20;
/// The longest text taken from an answer.
const MOST_TEXT: usize = 64 * 1024;

const NOTES: [Note; 7] = [
    Note::HeadersCut,
    Note::FieldsCut,
    Note::TooDeep,
    Note::PartsCut,
    Note::AddressesCut,
    Note::NoBoundary,
    Note::UnknownCharset,
];

pub(crate) fn encoding_byte(e: Encoding) -> u8 {
    match e {
        Encoding::Plain => 0,
        Encoding::Base64 => 1,
        Encoding::QuotedPrintable => 2,
        Encoding::Unknown => 3,
    }
}

pub(crate) fn encoding_from(b: u8) -> Option<Encoding> {
    [Encoding::Plain, Encoding::Base64, Encoding::QuotedPrintable, Encoding::Unknown].into_iter().nth(b as usize)
}

// ---- written by the helper ----

fn put_u32(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n.min(u32::MAX as usize) as u32).to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    let mut end = s.len().min(MOST_TEXT);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    put_u32(out, end);
    out.extend_from_slice(&s.as_bytes()[..end]);
}

fn put_opt(out: &mut Vec<u8>, s: Option<&str>) {
    out.push(s.is_some() as u8);
    if let Some(s) = s {
        put_str(out, s);
    }
}

fn put_list(out: &mut Vec<u8>, list: &[String]) {
    put_u32(out, list.len());
    for s in list {
        put_str(out, s);
    }
}

fn put_part(out: &mut Vec<u8>, p: &Part) {
    put_str(out, &p.kind);
    put_str(out, &p.sub);
    put_opt(out, p.charset.as_deref());
    put_opt(out, p.name.as_deref());
    out.push(match p.disposition {
        Disposition::Unsaid => 0,
        Disposition::Inline => 1,
        Disposition::Attachment => 2,
    });
    put_opt(out, p.content_id.as_deref());
    out.push(encoding_byte(p.encoding));
    put_u32(out, p.body.start);
    put_u32(out, p.body.end);
    put_u32(out, p.children.len());
    for c in &p.children {
        put_part(out, c);
    }
}

/// A read message and its preview, for the pipe.
pub fn written(m: &Message, preview: &str) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, m.notes.len());
    out.extend(m.notes.iter().map(|n| NOTES.iter().position(|x| x == n).unwrap_or(0) as u8));
    let s = &m.summary;
    for list in [&s.from, &s.sender, &s.reply_to, &s.to, &s.cc, &s.bcc] {
        put_u32(&mut out, list.len());
        for a in list {
            put_str(&mut out, &a.name);
            put_str(&mut out, &a.mailbox);
        }
    }
    put_str(&mut out, &s.subject);
    out.push(s.date.is_some() as u8);
    if let Some(d) = s.date {
        out.extend_from_slice(&d.secs.to_le_bytes());
        out.extend_from_slice(&d.offset.to_le_bytes());
    }
    put_opt(&mut out, s.message_id.as_deref());
    put_list(&mut out, &s.in_reply_to);
    put_list(&mut out, &s.references);
    put_opt(&mut out, s.list_id.as_deref());
    put_u32(&mut out, m.fields.len());
    for f in &m.fields {
        put_str(&mut out, &f.name);
        put_u32(&mut out, f.value.start);
        put_u32(&mut out, f.value.end);
    }
    put_part(&mut out, &m.root);
    put_str(&mut out, preview);
    out
}

// ---- read by the program that asked ----

/// Why an answer was refused. Said in a log; to the person it is "this
/// message could not be read".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bad(pub &'static str);

struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn left(&self) -> usize {
        self.data.len() - self.at
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Bad> {
        if n > self.left() {
            return Err(Bad("shorter than it says"));
        }
        let s = &self.data[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, Bad> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<usize, Bad> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")) as usize)
    }

    /// A count of things that each take at least `each` bytes: never more
    /// than the bytes left could hold, so a made-up count reserves nothing.
    fn count(&mut self, each: usize, most: usize) -> Result<usize, Bad> {
        let n = self.u32()?;
        if n > most || n.saturating_mul(each) > self.left() {
            return Err(Bad("a count beyond its limit"));
        }
        Ok(n)
    }

    fn str(&mut self) -> Result<String, Bad> {
        let n = self.u32()?;
        if n > MOST_TEXT {
            return Err(Bad("a text beyond its limit"));
        }
        let s = std::str::from_utf8(self.take(n)?).map_err(|_| Bad("a text that is not UTF-8"))?;
        Ok(s.to_string())
    }

    /// Text shown in a list or a header: cleaned here again.
    fn shown(&mut self) -> Result<String, Bad> {
        Ok(words::clean(&self.str()?))
    }

    fn opt(&mut self, read: impl Fn(&mut Self) -> Result<String, Bad>) -> Result<Option<String>, Bad> {
        match self.u8()? {
            0 => Ok(None),
            1 => read(self).map(Some),
            _ => Err(Bad("neither there nor not")),
        }
    }

    /// An identifier, a character set's name, a field's name: no white
    /// space, nothing hidden.
    fn word(&mut self) -> Result<String, Bad> {
        let s = self.str()?;
        if s.is_empty() || s.len() > 998 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Bad("a word that is not one"));
        }
        Ok(s)
    }

    fn words(&mut self) -> Result<Vec<String>, Bad> {
        let n = self.count(5, 1000)?;
        (0..n).map(|_| self.word()).collect()
    }

    fn range(&mut self, inside: &Range<usize>) -> Result<Range<usize>, Bad> {
        let (start, end) = (self.u32()?, self.u32()?);
        if start > end || start < inside.start || end > inside.end {
            return Err(Bad("a place outside the message"));
        }
        Ok(start..end)
    }

    fn part(&mut self, inside: &Range<usize>, depth: usize, limits: &Limits, left: &mut usize) -> Result<Part, Bad> {
        let type_word = |s: String| {
            let ok =
                !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_graphic() && !b.is_ascii_uppercase());
            ok.then_some(s).ok_or(Bad("a type that is not one"))
        };
        let kind = type_word(self.str()?)?;
        let sub = type_word(self.str()?)?;
        let charset = self.opt(Self::word)?;
        // A name is a name: whatever the helper made of it, made one again.
        let name = self.opt(Self::str)?.and_then(|n| crate::part::file_name(&n));
        let disposition = match self.u8()? {
            0 => Disposition::Unsaid,
            1 => Disposition::Inline,
            2 => Disposition::Attachment,
            _ => return Err(Bad("no such disposition")),
        };
        let content_id = self.opt(Self::word)?;
        let encoding = encoding_from(self.u8()?).ok_or(Bad("no such encoding"))?;
        let body = self.range(inside)?;
        // The least a part takes on the pipe.
        let n = self.count(24, limits.parts)?;
        if n > 0 && depth >= limits.depth {
            return Err(Bad("parts deeper than the limit"));
        }
        let mut children = Vec::with_capacity(n);
        for _ in 0..n {
            *left = left.checked_sub(1).ok_or(Bad("more parts than the limit"))?;
            children.push(self.part(&body, depth + 1, limits, left)?);
        }
        Ok(Part { kind, sub, charset, name, disposition, content_id, encoding, body, children })
    }
}

/// The answer to a read of a message `len` bytes long: the message as the
/// helper found it, and its preview of at most `preview` characters.
pub fn message(answer: &[u8], len: usize, limits: &Limits, preview: usize) -> Result<(Message, String), Bad> {
    let mut c = Cursor { data: answer, at: 0 };
    let whole = 0..len;
    let mut notes = Vec::new();
    for _ in 0..c.count(1, NOTES.len())? {
        notes.push(*NOTES.get(c.u8()? as usize).ok_or(Bad("no such note"))?);
    }
    notes.sort();
    notes.dedup();
    let mut lists: [Vec<Address>; 6] = Default::default();
    for list in &mut lists {
        for _ in 0..c.count(8, limits.addresses)? {
            let name = c.shown()?;
            let mailbox: String = c.str()?.chars().filter(|ch| !ch.is_whitespace() && !ch.is_control()).collect();
            list.push(Address { name, mailbox });
        }
    }
    let [from, sender, reply_to, to, cc, bcc] = lists;
    let subject = c.shown()?;
    let date = match c.u8()? {
        0 => None,
        1 => {
            let secs = i64::from_le_bytes(c.take(8)?.try_into().expect("eight bytes"));
            let offset = i32::from_le_bytes(c.take(4)?.try_into().expect("four bytes"));
            if !(-1440..=1440).contains(&offset) {
                return Err(Bad("a zone a day or more from UTC"));
            }
            Some(Date { secs, offset })
        }
        _ => return Err(Bad("neither a date nor none")),
    };
    let message_id = c.opt(Cursor::word)?;
    let in_reply_to = c.words()?;
    let references = c.words()?;
    let list_id = c.opt(Cursor::word)?;
    let mut fields = Vec::new();
    for _ in 0..c.count(12, limits.fields)? {
        let name = c.word()?;
        if name.chars().any(|ch| ch.is_ascii_uppercase()) {
            return Err(Bad("a field's name not in small letters"));
        }
        fields.push(Field { name, value: c.range(&whole)? });
    }
    let mut left = limits.parts;
    let root = c.part(&whole, 0, limits, &mut left)?;
    let text = c.shown()?;
    if c.left() != 0 {
        return Err(Bad("longer than it says"));
    }
    let summary =
        Summary { from, sender, reply_to, to, cc, bcc, subject, date, message_id, in_reply_to, references, list_id };
    Ok((Message { summary, fields, root, notes }, text.chars().take(preview).collect()))
}
