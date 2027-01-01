//! The tree of parts: a message's contents, or the parts a multipart
//! divides them into, each with headers of its own; a message carried
//! inside another is read as one too.

use std::ops::Range;

use crate::head::{self, Field};
use crate::{Limits, Note, charset, params, transfer};

/// How a part's contents are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// As they are (7bit, 8bit, binary, or nothing said).
    Plain,
    Base64,
    QuotedPrintable,
    /// One this cannot undo (uuencode and older): given as they are.
    Unknown,
}

/// What the sender asked of a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    /// Nothing said.
    Unsaid,
    /// Shown in the message.
    Inline,
    /// Offered as a file.
    Attachment,
}

/// One part of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Its type in small letters, as the part says: "text" and "plain".
    /// Nothing said, or nothing readable, is text/plain.
    pub kind: String,
    pub sub: String,
    /// The character set named for it, in small letters.
    pub charset: Option<String>,
    /// The file name given for it: never a path (see [`Part::name`]).
    pub name: Option<String>,
    pub disposition: Disposition,
    /// Its Content-ID without brackets: what an HTML part calls it by.
    pub content_id: Option<String>,
    pub encoding: Encoding,
    /// Where its contents are in the message, still encoded.
    pub body: Range<usize>,
    /// The parts inside it: a multipart's, or the one message it carries.
    pub children: Vec<Part>,
}

impl Part {
    /// False when the part names a character set that is not read here: its
    /// text is then shown as well as it can be, and the person should be
    /// told so beside it.
    pub fn charset_is_read(&self) -> bool {
        self.charset.as_deref().is_none_or(charset::known)
    }

    pub fn is(&self, kind: &str, sub: &str) -> bool {
        self.kind == kind && self.sub == sub
    }

    /// Whether a person would call it an attachment: offered as a file, or
    /// something with a file name or of a kind a message does not show in
    /// its text, that no HTML part refers to.
    pub fn is_attachment(&self) -> bool {
        if !self.children.is_empty() && self.kind == "multipart" {
            return false;
        }
        match self.disposition {
            Disposition::Attachment => true,
            Disposition::Inline => false,
            Disposition::Unsaid if self.kind == "text" => {
                self.name.is_some() && !matches!(self.sub.as_str(), "plain" | "html")
            }
            Disposition::Unsaid => self.content_id.is_none() || self.name.is_some(),
        }
    }

    pub(crate) fn leaves<'a>(&'a self, out: &mut Vec<&'a Part>) {
        // A carried message that is itself an attachment is one thing to
        // the person, not its parts.
        if self.children.is_empty() || (self.kind == "message" && self.disposition == Disposition::Attachment) {
            out.push(self);
        } else {
            for c in &self.children {
                c.leaves(out);
            }
        }
    }

    /// The contents with the transfer encoding undone, at most `most` bytes.
    /// `raw` is the message this part was read from.
    pub fn decoded(&self, raw: &[u8], most: usize) -> Vec<u8> {
        let body = &raw[crate::within(&self.body, raw.len())];
        match self.encoding {
            Encoding::Base64 => transfer::base64(body, most),
            Encoding::QuotedPrintable => transfer::quoted_printable(body, false, most),
            Encoding::Plain | Encoding::Unknown => body[..body.len().min(most)].to_vec(),
        }
    }

    /// The contents as text, for a part of text: at most `most` bytes of
    /// them, line ends made "\n". None for any other kind of part.
    pub fn text(&self, raw: &[u8], most: usize) -> Option<String> {
        if self.kind != "text" {
            return None;
        }
        let mut bytes = self.decoded(raw, most);
        // Cut in the middle of a UTF-8 letter: its first bytes go too, so
        // that the cut does not read as a broken message. Not in a set of
        // one byte to a letter, where the same bytes are whole letters.
        if bytes.len() == most && !self.charset.as_deref().is_some_and(charset::single_byte) {
            let lead = bytes.iter().rposition(|b| b & 0xC0 != 0x80).unwrap_or(0);
            let needs = match bytes.get(lead) {
                Some(0xC0..=0xDF) => 2,
                Some(0xE0..=0xEF) => 3,
                Some(0xF0..=0xF7) => 4,
                _ => 1,
            };
            if bytes.len() - lead < needs && bytes.len() - lead <= 3 {
                bytes.truncate(lead);
            }
        }
        let (text, _) = charset::decode(&bytes, self.charset.as_deref());
        Some(text.replace("\r\n", "\n").replace('\r', "\n"))
    }
}

/// A file name a part gave, made safe to show and to save under: its last
/// component only, no control or hidden characters, never empty, "." or
/// "..", and not longer than a file system takes.
pub(crate) fn file_name(given: &str) -> Option<String> {
    let last = given.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut name = crate::words::clean(last);
    while name.len() > 200 {
        name.pop();
    }
    let name = name.trim_matches(|c: char| c == ' ' || c == '.').to_string();
    (!name.is_empty()).then_some(name)
}

/// The header block and the part at `within`. `left`: parts the whole
/// message may still have.
pub(crate) fn read(
    raw: &[u8],
    within: Range<usize>,
    limits: &Limits,
    depth: usize,
    left: &mut usize,
    notes: &mut Vec<Note>,
) -> (Vec<Field>, Part) {
    let (fields, body_start) = head::fields(raw, within.clone(), limits, notes);
    let value = |name: &str| fields.iter().find(|f| f.name == name).map(|f| &raw[f.value.clone()]);

    let (main, type_params) = value("content-type").map(|v| params::parse(v, notes)).unwrap_or_default();
    let (kind, sub) = match main.split_once('/') {
        Some((k, s)) if token(k) && token(s) => (k.to_string(), s.to_string()),
        _ => ("text".to_string(), "plain".to_string()),
    };
    let (how, disp_params) = value("content-disposition").map(|v| params::parse(v, notes)).unwrap_or_default();
    let disposition = match how.as_str() {
        "attachment" => Disposition::Attachment,
        "inline" => Disposition::Inline,
        _ => Disposition::Unsaid,
    };
    let encoding = match value("content-transfer-encoding")
        // A comment may follow the word ("7bit (as sent)").
        .map(|v| {
            String::from_utf8_lossy(&head::unfolded(v))
                .split('(')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
        .as_deref()
    {
        None | Some("" | "7bit" | "8bit" | "binary" | "7-bit" | "8-bit") => Encoding::Plain,
        Some("base64") => Encoding::Base64,
        Some("quoted-printable") => Encoding::QuotedPrintable,
        Some(_) => Encoding::Unknown,
    };
    let name = params::get(&disp_params, "filename").or_else(|| params::get(&type_params, "name")).and_then(file_name);
    let mut part = Part {
        // A set's name is one word; anything else names none.
        charset: params::get(&type_params, "charset")
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty() && c.len() <= 40 && c.bytes().all(|b| b.is_ascii_graphic())),
        name,
        disposition,
        content_id: value("content-id").and_then(|v| head::ids(v).into_iter().next()),
        encoding,
        body: body_start..within.end,
        children: Vec::new(),
        kind,
        sub,
    };

    if part.kind == "text" && part.charset.as_deref().is_some_and(|c| !charset::known(c)) {
        notes.push(Note::UnknownCharset);
    }
    // Only contents written as they are can hold a message to be found.
    let open = part.encoding == Encoding::Plain;
    if part.kind == "multipart" {
        // A multipart may only be written as it is, so an encoding named
        // for one is a mistake of the program that wrote it: its parts are
        // looked for all the same, or the person is shown the source.
        let named = std::mem::replace(&mut part.encoding, Encoding::Plain);
        let boundary =
            params::get(&type_params, "boundary").map(str::as_bytes).filter(|b| !b.is_empty() && b.len() <= 256);
        let inner = boundary.map(|b| divide(raw, part.body.clone(), b)).unwrap_or_default();
        if inner.is_empty() {
            part.encoding = named;
        }
        if inner.is_empty() {
            // Nothing to divide it by: its contents are shown as text.
            notes.push(Note::NoBoundary);
            (part.kind, part.sub) = ("text".into(), "plain".into());
        } else if depth >= limits.depth {
            notes.push(Note::TooDeep);
        } else {
            for r in inner {
                if *left == 0 {
                    notes.push(Note::PartsCut);
                    break;
                }
                *left -= 1;
                part.children.push(read(raw, r, limits, depth + 1, left, notes).1);
            }
        }
    } else if part.is("message", "rfc822") && open && !part.body.is_empty() {
        if depth >= limits.depth {
            notes.push(Note::TooDeep);
        } else if *left == 0 {
            notes.push(Note::PartsCut);
        } else {
            *left -= 1;
            part.children.push(read(raw, part.body.clone(), limits, depth + 1, left, notes).1);
        }
    }
    (fields, part)
}

fn token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b))
}

/// The pieces a multipart's contents are divided into by its boundary: each
/// from after a "--boundary" line to before the next, the line end before a
/// boundary being the boundary's. What stands before the first and after
/// the closing one is for readers that know no parts, and is left out. A
/// closing line that never comes ends the last piece at the end.
fn divide(raw: &[u8], within: Range<usize>, boundary: &[u8]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut at = within.start;
    // Where the line end before the current line begins.
    let mut before = within.start;
    while at < within.end {
        let (text, next) = head::line(raw, at, within.end);
        let l = &raw[text.clone()];
        let rest = l.strip_prefix(b"--").and_then(|l| l.strip_prefix(boundary));
        // After the boundary only spaces may follow, or "--" and spaces.
        let (is_boundary, closing) = match rest {
            Some(r) if r.trim_ascii_end().is_empty() => (true, false),
            Some(r) if r.strip_prefix(b"--").is_some_and(|r| r.trim_ascii_end().is_empty()) => (true, true),
            _ => (false, false),
        };
        if is_boundary {
            if let Some(s) = start {
                out.push(s..before.max(s));
            }
            start = (!closing).then_some(next);
            if closing {
                return out;
            }
        }
        before = text.end;
        at = next;
    }
    if let Some(s) = start {
        out.push(s..within.end);
    }
    out
}
