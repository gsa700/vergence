//! Text encodings other than UTF-8 (editor milestone 2): which a file is
//! in, its bytes read as text, and text written back as its bytes.
//!
//! - **Which**: a byte-order mark says UTF-8, UTF-16 LE or UTF-16 BE;
//!   without one, bytes that are valid UTF-8 are UTF-8, bytes with a zero
//!   byte are no text, and anything else is read as Western (Windows-1252),
//!   which most such files are and which reads ISO-8859-1's printable
//!   characters the same ([`detect`]).
//! - **The Western encodings** are a table each for bytes 0x80 to 0xFF
//!   (tables.rs, made from the WHATWG Encoding Standard's index files by
//!   tools/make-text-encodings.py); ISO-8859-1 is bytes as code points.
//! - **Writing never loses a character without saying so**: text an
//!   encoding cannot hold is refused ([`Cannot`]: how many and where the
//!   first is), and Edit asks before it saves it as UTF-8 instead.
//!
//! Every file is untrusted: reading never fails or panics, it says when the
//! text was damaged (a cut UTF-16 file, a lone surrogate), and the fuzz test
//! reads random bytes in every encoding.

mod tables;

/// An encoding Edit reads and writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    /// UTF-8 that begins with a byte-order mark (written back with it).
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
    Latin1,
    /// ISO-8859-15: ISO-8859-1 with the euro sign and seven other changes.
    Latin9,
}

/// Every encoding, in the order the status line lists them.
pub const ALL: [Encoding; 7] = [
    Encoding::Utf8,
    Encoding::Utf8Bom,
    Encoding::Utf16Le,
    Encoding::Utf16Be,
    Encoding::Windows1252,
    Encoding::Latin1,
    Encoding::Latin9,
];

const BOM8: &[u8] = &[0xEF, 0xBB, 0xBF];

/// Text an encoding cannot hold: how many characters, and the first one's
/// line (from 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cannot {
    pub count: usize,
    pub first_line: usize,
}

/// What a file's bytes are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detected {
    Text(Encoding),
    /// A zero byte and no UTF-16 mark: no text (opened read-only).
    NotText,
}

impl Encoding {
    /// The name people see.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 with BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Windows1252 => "Western (Windows-1252)",
            Encoding::Latin1 => "Western (ISO-8859-1)",
            Encoding::Latin9 => "Western (ISO-8859-15)",
        }
    }

    /// The name in the status line's narrow list (the standard's own).
    pub fn short(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Windows1252 => "Windows-1252",
            Encoding::Latin1 => "ISO-8859-1",
            Encoding::Latin9 => "ISO-8859-15",
        }
    }

    /// A short name for what is kept across restarts (keep.rs).
    pub fn key(self) -> &'static str {
        match self {
            Encoding::Utf8 => "utf-8",
            Encoding::Utf8Bom => "utf-8-bom",
            Encoding::Utf16Le => "utf-16le",
            Encoding::Utf16Be => "utf-16be",
            Encoding::Windows1252 => "windows-1252",
            Encoding::Latin1 => "iso-8859-1",
            Encoding::Latin9 => "iso-8859-15",
        }
    }

    pub fn from_key(key: &str) -> Option<Encoding> {
        ALL.into_iter().find(|e| e.key() == key)
    }

    fn upper(self) -> Option<&'static [char; 128]> {
        match self {
            Encoding::Windows1252 => Some(&tables::WINDOWS_1252),
            Encoding::Latin9 => Some(&tables::ISO_8859_15),
            _ => None,
        }
    }

    /// `bytes` as text, and whether anything in them was damaged (put in
    /// as U+FFFD): a file read so is opened read-only, never written back
    /// the worse for it. A byte-order mark is not part of the text.
    pub fn decode(self, bytes: &[u8]) -> (String, bool) {
        match self {
            Encoding::Utf8 | Encoding::Utf8Bom => {
                let b = bytes.strip_prefix(BOM8).unwrap_or(bytes);
                match std::str::from_utf8(b) {
                    Ok(s) => (s.to_string(), false),
                    Err(_) => (String::from_utf8_lossy(b).into_owned(), true),
                }
            }
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let le = self == Encoding::Utf16Le;
                let mark: &[u8] = if le { &[0xFF, 0xFE] } else { &[0xFE, 0xFF] };
                let b = bytes.strip_prefix(mark).unwrap_or(bytes);
                let (pairs, rest) = b.as_chunks::<2>();
                let units = pairs.iter().map(|c| if le { u16::from_le_bytes(*c) } else { u16::from_be_bytes(*c) });
                let mut damaged = !rest.is_empty();
                let text = char::decode_utf16(units)
                    .map(|r| {
                        r.unwrap_or_else(|_| {
                            damaged = true;
                            char::REPLACEMENT_CHARACTER
                        })
                    })
                    .collect();
                (text, damaged)
            }
            Encoding::Latin1 => (bytes.iter().map(|b| char::from(*b)).collect(), false),
            Encoding::Windows1252 | Encoding::Latin9 => {
                let up = self.upper().expect("a table");
                (
                    bytes.iter().map(|b| if *b < 0x80 { char::from(*b) } else { up[(*b - 0x80) as usize] }).collect(),
                    false,
                )
            }
        }
    }

    /// `text` as this encoding's bytes (with its byte-order mark, for the
    /// encodings that have one), or what it cannot hold.
    pub fn encode(self, text: &str) -> Result<Vec<u8>, Cannot> {
        match self {
            Encoding::Utf8 => Ok(text.as_bytes().to_vec()),
            Encoding::Utf8Bom => Ok([BOM8, text.as_bytes()].concat()),
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let le = self == Encoding::Utf16Le;
                let mut out = Vec::with_capacity(2 + text.len() * 2);
                for u in std::iter::once(0xFEFF).chain(text.encode_utf16()) {
                    out.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
                }
                Ok(out)
            }
            Encoding::Latin1 | Encoding::Windows1252 | Encoding::Latin9 => {
                let up = self.upper();
                let mut out = Vec::with_capacity(text.len());
                let (mut count, mut first_line, mut line) = (0, 0, 1);
                for c in text.chars() {
                    let byte = if (c as u32) < 0x80 {
                        Some(c as u8)
                    } else {
                        match up {
                            Some(t) => t.iter().position(|x| *x == c).map(|i| 0x80 + i as u8),
                            None => u8::try_from(c as u32).ok(),
                        }
                    };
                    match byte {
                        Some(b) => out.push(b),
                        None => {
                            if count == 0 {
                                first_line = line;
                            }
                            count += 1;
                        }
                    }
                    if c == '\n' {
                        line += 1;
                    }
                }
                if count > 0 { Err(Cannot { count, first_line }) } else { Ok(out) }
            }
        }
    }
}

/// Which encoding `bytes` are in (see the module's notes).
pub fn detect(bytes: &[u8]) -> Detected {
    if bytes.starts_with(BOM8) {
        return Detected::Text(Encoding::Utf8Bom);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Detected::Text(Encoding::Utf16Le);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Detected::Text(Encoding::Utf16Be);
    }
    if bytes.contains(&0) {
        return Detected::NotText;
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Detected::Text(Encoding::Utf8);
    }
    Detected::Text(Encoding::Windows1252)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detected_by_mark_validity_and_zero_bytes() {
        assert_eq!(detect(b"plain"), Detected::Text(Encoding::Utf8));
        assert_eq!(detect("caf\u{e9}".as_bytes()), Detected::Text(Encoding::Utf8));
        assert_eq!(detect(b"caf\xe9"), Detected::Text(Encoding::Windows1252));
        assert_eq!(detect(b"\xef\xbb\xbfa"), Detected::Text(Encoding::Utf8Bom));
        assert_eq!(detect(b"\xff\xfea\0"), Detected::Text(Encoding::Utf16Le));
        assert_eq!(detect(b"\xfe\xff\0a"), Detected::Text(Encoding::Utf16Be));
        assert_eq!(detect(b"ELF\0\x01"), Detected::NotText);
    }

    #[test]
    fn each_encoding_reads_and_writes_back() {
        let text = "Caf\u{e9} \u{20ac}5 \u{201c}ok\u{201d}\n\u{1f642}";
        for e in [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be] {
            let bytes = e.encode(text).unwrap();
            assert_eq!(detect(&bytes), Detected::Text(e), "{e:?}");
            assert_eq!(e.decode(&bytes), (text.to_string(), false), "{e:?}");
        }
        // Windows-1252: the euro and curly quotes are bytes; the emoji is not.
        let w = Encoding::Windows1252;
        assert_eq!(w.encode(text), Err(Cannot { count: 1, first_line: 2 }));
        let ok = "Caf\u{e9} \u{20ac}5 \u{201c}ok\u{201d}";
        let bytes = w.encode(ok).unwrap();
        assert_eq!(bytes, b"Caf\xe9 \x805 \x93ok\x94");
        assert_eq!(w.decode(&bytes), (ok.to_string(), false));
        // ISO-8859-1 holds no euro; ISO-8859-15 has it at 0xA4.
        assert_eq!(Encoding::Latin1.encode("\u{20ac}\u{20ac}"), Err(Cannot { count: 2, first_line: 1 }));
        assert_eq!(Encoding::Latin9.encode("\u{20ac}").unwrap(), b"\xa4");
        assert_eq!(Encoding::Latin1.decode(b"\xa4\x80"), ("\u{a4}\u{80}".into(), false));
        for e in ALL {
            assert_eq!(Encoding::from_key(e.key()), Some(e));
        }
    }

    #[test]
    fn damage_is_said() {
        assert!(Encoding::Utf16Le.decode(b"\xff\xfea\0b").1, "cut in half a unit");
        assert!(Encoding::Utf16Le.decode(b"\xff\xfe\x00\xd8a\0").1, "a lone surrogate");
        assert!(Encoding::Utf8.decode(b"a\xffb").1);
    }

    /// Random bytes in every encoding (FUZZ_ITERS for the long run): reading never panics; what reads
    /// whole writes back to the same bytes (the single-byte encodings and
    /// valid UTF-8/16 without a mark of their own).
    #[test]
    fn fuzz_round_trips() {
        let mut rng = vergence_fuzz::Rng::new(1252);
        for _ in 0..vergence_fuzz::iters(3000) {
            let n = rng.below(64);
            let bytes = rng.bytes(n);
            let _ = detect(&bytes);
            for e in ALL {
                let (text, damaged) = e.decode(&bytes);
                // A mark inside the text, right after the one taken off, is
                // read again as a mark: not a round trip, and no real file's.
                if damaged || text.starts_with('\u{feff}') {
                    continue;
                }
                let back = e.encode(&text).expect("what was read can be written");
                match e {
                    Encoding::Latin1 | Encoding::Windows1252 | Encoding::Latin9 => assert_eq!(back, bytes, "{e:?}"),
                    _ => assert_eq!(e.decode(&back), (text, false), "{e:?}"),
                }
            }
        }
    }
}
