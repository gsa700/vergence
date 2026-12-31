//! Bytes in a named character set made text.
//!
//! Read here: UTF-8, US-ASCII, ISO-8859-1 and Windows-1252 (mail that says
//! the first almost always means the second, as browsers take it), and
//! ISO-8859-15. Any other is not known: the caller is told, and the text is
//! shown as UTF-8 if it is that, else as Windows-1252, so that its plain
//! letters can still be read.

/// The sets read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Set {
    Utf8,
    Latin1,
    Latin9,
}

fn named(name: &str) -> Option<Set> {
    let n = name.trim().to_ascii_lowercase();
    Some(match n.as_str() {
        "utf-8" | "utf8" | "us-ascii" | "ascii" | "ansi_x3.4-1968" | "iso646-us" => Set::Utf8,
        "iso-8859-1" | "iso8859-1" | "iso_8859-1" | "latin1" | "l1" | "windows-1252" | "cp1252" | "x-cp1252" => {
            Set::Latin1
        }
        "iso-8859-15" | "iso8859-15" | "iso_8859-15" | "latin9" | "latin-9" => Set::Latin9,
        _ => return None,
    })
}

/// What Windows-1252 has at 0x80 to 0x9F; the five it leaves empty are the
/// control characters ISO-8859-1 has there.
const WINDOWS: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2C6}', '\u{2030}',
    '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}',
    '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}',
    '\u{17E}', '\u{178}',
];

fn latin1(b: u8) -> char {
    if (0x80..0xA0).contains(&b) { WINDOWS[(b - 0x80) as usize] } else { b as char }
}

fn latin9(b: u8) -> char {
    match b {
        0xA4 => '\u{20AC}',
        0xA6 => '\u{160}',
        0xA8 => '\u{161}',
        0xB4 => '\u{17D}',
        0xB8 => '\u{17E}',
        0xBC => '\u{152}',
        0xBD => '\u{153}',
        0xBE => '\u{178}',
        _ => b as char,
    }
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

/// Whether a set of this name is read here.
pub(crate) fn known(name: &str) -> bool {
    named(name).is_some()
}

/// `bytes` as text. The second answer is false when the set is not one read
/// here, or when the bytes were not what it said (broken UTF-8).
pub(crate) fn decode(bytes: &[u8], charset: Option<&str>) -> (String, bool) {
    match charset.map(named) {
        // None named: plain letters, by the standard; in practice UTF-8.
        None | Some(Some(Set::Utf8)) => match std::str::from_utf8(bytes) {
            Ok(s) => (s.to_string(), true),
            Err(_) => (damaged(bytes), charset.is_none()),
        },
        Some(Some(Set::Latin1)) => (bytes.iter().map(|b| latin1(*b)).collect(), true),
        Some(Some(Set::Latin9)) => (bytes.iter().map(|b| latin9(*b)).collect(), true),
        Some(None) => match std::str::from_utf8(bytes) {
            // All plain letters read the same in nearly every set.
            Ok(s) => (s.to_string(), bytes.is_ascii()),
            Err(_) => (damaged(bytes), false),
        },
    }
}
