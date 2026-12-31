//! A mail message read: who it is from and to, its subject and date, and
//! its tree of parts with their contents decoded (mail milestone 1, step 1).
//!
//! A message is untrusted input, as a picture or an archive is (whitepaper
//! §6.10; APP-16), and a mail store reads tens of thousands of them. So
//! everything here holds for any bytes at all: [`parse`] never fails and
//! never panics, what it reads is bounded by [`Limits`] whatever the message
//! claims, and no part of the answer points outside the message. A message
//! that follows no rule is still one part of plain text.
//!
//! Nothing is copied while parsing: a [`Part`] names where its headers and
//! its contents are in the message ([`Part::body`]), and [`Part::decoded`]
//! and [`Part::text`] undo the transfer encoding and the character set when
//! a part is shown. The message's own bytes are never changed, so they can
//! be kept exactly as they came.
//!
//! Start reading: [`parse`], then head.rs (the header block), part.rs (the
//! tree), words.rs and charset.rs (encoded text), address.rs and date.rs.
//!
//! A program that handles mail does not call [`parse`] itself: it asks the
//! confined helper through [`helper::Reader`] (helper.rs), and gets the
//! same [`Message`] back, checked (wire.rs).
//!
//! Rule: the reading itself touches no file and no network and has no
//! `unsafe`; only helper.rs starts a process. What a program does with a
//! part (opening an attachment, drawing HTML) is that program's to confine.

mod address;
mod charset;
mod date;
mod head;
pub mod helper;
mod params;
mod part;
mod transfer;
pub mod wire;
mod words;

use std::ops::Range;

pub use address::Address;
pub use date::Date;
pub use head::Field;
pub use part::{Disposition, Encoding, Part};

/// What a message may cost, whatever it says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// A header block longer than this is cut there; the rest is contents.
    pub header_bytes: usize,
    /// Fields read from one header block.
    pub fields: usize,
    /// Parts inside parts. Deeper ones are not looked into.
    pub depth: usize,
    /// Parts in the whole message.
    pub parts: usize,
    /// Addresses read from one field.
    pub addresses: usize,
}

impl Limits {
    /// For mail as it comes: generous beside any real message, and small
    /// beside what a crafted one would ask for.
    pub const MAIL: Limits = Limits { header_bytes: 256 * 1024, fields: 1000, depth: 16, parts: 1000, addresses: 2000 };
}

/// What a list of messages shows, and what threads them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub from: Vec<Address>,
    pub sender: Vec<Address>,
    pub reply_to: Vec<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub subject: String,
    pub date: Option<Date>,
    /// Without its angle brackets.
    pub message_id: Option<String>,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    /// A mailing list's own name for itself (List-Id), without brackets.
    pub list_id: Option<String>,
}

/// Why something of the message was left out or guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Note {
    /// The header block was longer than [`Limits::header_bytes`].
    HeadersCut,
    /// More fields than [`Limits::fields`].
    FieldsCut,
    /// Parts nested deeper than [`Limits::depth`] were not looked into.
    TooDeep,
    /// More parts than [`Limits::parts`].
    PartsCut,
    /// More addresses in a field than [`Limits::addresses`].
    AddressesCut,
    /// A multipart whose boundary was missing or never found: shown as text.
    NoBoundary,
    /// Text in a character set this cannot read: shown as well as it can be.
    UnknownCharset,
}

/// A message, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub summary: Summary,
    /// The message's own header fields, in order.
    pub fields: Vec<Field>,
    /// The message itself as a part: its contents, or its parts.
    pub root: Part,
    /// Each kind once, sorted.
    pub notes: Vec<Note>,
}

/// Reads `raw`, a message as a server gave it. Any bytes are a message.
pub fn parse(raw: &[u8], limits: &Limits) -> Message {
    let mut notes = Vec::new();
    let mut left = limits.parts;
    let (fields, root) = part::read(raw, 0..raw.len(), limits, 0, &mut left, &mut notes);
    let summary = summary(raw, &fields, limits, &mut notes);
    notes.sort();
    notes.dedup();
    Message { summary, fields, root, notes }
}

fn summary(raw: &[u8], fields: &[Field], limits: &Limits, notes: &mut Vec<Note>) -> Summary {
    let mut s = Summary::default();
    let mut seen = [false; 12];
    for f in fields {
        let value = &raw[f.value.clone()];
        // The first of each is the message's own: a second one was added on
        // the way, or is there to mislead.
        let mut first = |i: usize| !std::mem::replace(&mut seen[i], true);
        let mut list = |into: &mut Vec<Address>| *into = address::list(value, limits.addresses, notes);
        match f.name.as_str() {
            "from" if first(0) => list(&mut s.from),
            "sender" if first(1) => list(&mut s.sender),
            "reply-to" if first(2) => list(&mut s.reply_to),
            "to" if first(3) => list(&mut s.to),
            "cc" if first(4) => list(&mut s.cc),
            "bcc" if first(5) => list(&mut s.bcc),
            "subject" if first(6) => s.subject = words::text(value, notes),
            "date" if first(7) => s.date = date::parse(value),
            "message-id" if first(8) => s.message_id = head::ids(value).into_iter().next(),
            "in-reply-to" if first(9) => s.in_reply_to = head::ids(value),
            "references" if first(10) => s.references = head::ids(value),
            "list-id" if first(11) => s.list_id = head::ids(value).into_iter().next(),
            _ => {}
        }
    }
    s
}

impl Message {
    /// A field's value as text, by its name in small letters: the first one.
    pub fn field(&self, raw: &[u8], name: &str) -> Option<String> {
        let f = self.fields.iter().find(|f| f.name == name)?;
        Some(words::text(raw.get(f.value.clone())?, &mut Vec::new()))
    }

    /// Every part that is neither a container nor inside an attachment,
    /// in the message's order.
    pub fn leaves(&self) -> Vec<&Part> {
        let mut out = Vec::new();
        self.root.leaves(&mut out);
        out
    }

    /// The parts a person would call attachments.
    pub fn attachments(&self) -> Vec<&Part> {
        self.leaves().into_iter().filter(|p| p.is_attachment()).collect()
    }

    /// The start of the message's plain text, for a list: white space made
    /// single spaces, at most `chars` characters. Empty when it has none.
    pub fn preview(&self, raw: &[u8], chars: usize) -> String {
        let Some(p) = self.leaves().into_iter().find(|p| p.is("text", "plain") && !p.is_attachment()) else {
            return String::new();
        };
        // Four bytes a character at most, and room for the encoding.
        let text = p.text(raw, chars.saturating_mul(8).saturating_add(256)).unwrap_or_default();
        let mut out = String::new();
        for word in text.split_whitespace() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
            if out.chars().count() >= chars {
                break;
            }
        }
        out.chars().take(chars).collect()
    }
}

/// `range` if it lies inside `len`, else an empty one: what a caller that
/// took a range from elsewhere (a store's index) asks before slicing.
pub fn within(range: &Range<usize>, len: usize) -> Range<usize> {
    if range.start <= range.end && range.end <= len { range.clone() } else { 0..0 }
}

#[cfg(test)]
mod tests;
