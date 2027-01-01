//! Bytes in a named character set made text.
//!
//! Read here: UTF-8 and US-ASCII, and the single-byte sets of Europe, of
//! Cyrillic, Greek, Turkish, Hebrew, Arabic, Thai and Vietnamese writing
//! (tables.rs has them all, and their names). As browsers do it, mail that
//! says ISO-8859-1 is read as Windows-1252, ISO-8859-9 as Windows-1254 and
//! ISO-8859-11 as Windows-874: each is the other with more in it, and
//! programs have long named the one and meant the other.
//!
//! Not read: the sets of Chinese, Japanese and Korean writing, and UTF-16.
//! For those the caller is told, and the text is shown as UTF-8 if it is
//! that, else as Windows-1252, so that its plain letters can still be read.
//!
//! Hebrew in ISO-8859-8 may be written in the order it is seen, right to
//! left; it is given here in the order of its bytes.

pub(crate) mod tables;

/// The sets read here.
#[derive(Clone, Copy)]
enum Set {
    Utf8,
    /// What it has at 0x80 and above.
    Single(&'static [char; 128]),
}

fn named(name: &str) -> Option<Set> {
    let n = name.trim().to_ascii_lowercase();
    if matches!(n.as_str(), "utf-8" | "utf8" | "us-ascii" | "ascii" | "ansi_x3.4-1968" | "iso646-us") {
        return Some(Set::Utf8);
    }
    // A few names mail uses that the standard's list has not.
    let n = match n.as_str() {
        "iso8859-1" | "x-cp1252" => "windows-1252",
        "latin9" | "latin-9" => "iso-8859-15",
        n => n,
    };
    tables::TABLES.iter().find(|t| t.labels.contains(&n)).map(|t| Set::Single(&t.high))
}

/// Windows-1252: what text is taken for when nothing better is known.
fn latin1(b: u8) -> char {
    const WINDOWS: &[char; 128] = match named_table("windows-1252") {
        Some(t) => t,
        None => panic!("no Windows-1252"),
    };
    if b < 0x80 { b as char } else { WINDOWS[(b - 0x80) as usize] }
}

const fn named_table(label: &str) -> Option<&'static [char; 128]> {
    let mut i = 0;
    while i < tables::TABLES.len() {
        let labels = tables::TABLES[i].labels;
        let mut j = 0;
        while j < labels.len() {
            if same(labels[j].as_bytes(), label.as_bytes()) {
                return Some(&tables::TABLES[i].high);
            }
            j += 1;
        }
        i += 1;
    }
    None
}

const fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Bytes that should be UTF-8 and are not quite. If any letter of more
/// than one byte in them is sound, they are UTF-8 with damage: the sound
/// letters are kept and each bad byte is marked, where reading all of it as
/// an older set would turn every letter to nonsense for one stray byte.
/// With no such letter they are an older set's, from a program that named
/// the wrong one.
fn damaged(bytes: &[u8]) -> String {
    if bytes.utf8_chunks().any(|c| !c.valid().is_ascii()) {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        bytes.iter().map(|b| latin1(*b)).collect()
    }
}

/// Whether a set of this name has one byte to a letter, so that text in it
/// can be cut anywhere.
pub(crate) fn single_byte(name: &str) -> bool {
    matches!(named(name), Some(Set::Single(_)))
}

/// Whether a set of this name is read here.
pub(crate) fn known(name: &str) -> bool {
    named(name).is_some()
}

/// `bytes` as text. The second answer is false when the set is not one read
/// here, or when the bytes were not what it said (broken UTF-8, or a byte
/// its set has nothing at, which is then U+FFFD).
pub(crate) fn decode(bytes: &[u8], charset: Option<&str>) -> (String, bool) {
    match charset.map(named) {
        // None named: plain letters, by the standard; in practice UTF-8.
        None | Some(Some(Set::Utf8)) => match std::str::from_utf8(bytes) {
            Ok(s) => (s.to_string(), true),
            Err(_) => (damaged(bytes), charset.is_none()),
        },
        Some(Some(Set::Single(high))) => {
            let text: String =
                bytes.iter().map(|b| if *b < 0x80 { *b as char } else { high[(*b - 0x80) as usize] }).collect();
            // A byte the set has nothing at: not what it said it was.
            let whole = !text.contains('\u{FFFD}');
            (text, whole)
        }
        Some(None) => match std::str::from_utf8(bytes) {
            // All plain letters read the same in nearly every set; but
            // some sets write other letters with plain ones after an
            // escape (ISO-2022-JP), and those are not read.
            Ok(s) => (s.to_string(), bytes.is_ascii() && !bytes.contains(&0x1B)),
            Err(_) => (damaged(bytes), false),
        },
    }
}
