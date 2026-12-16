//! The small scanners blocks and inlines share: characters' classes, escapes,
//! link labels, destinations and titles, HTML tags.

use crate::entity;

/// ASCII punctuation, which a backslash escapes.
pub fn escapable(b: u8) -> bool {
    b.is_ascii_punctuation()
}

/// Unicode whitespace as the spec counts it: the Zs category, tab, line
/// feed, form feed, carriage return.
pub fn is_ws(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t' | '\n' | '\x0c' | '\r' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// Unicode punctuation as the spec counts it: the P and S categories. Our own
/// table of the blocks that hold them, not the whole of Unicode's: what
/// decides emphasis next to a character from elsewhere is only whether a
/// star or underscore around it opens or closes.
pub fn is_punct(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    let u = c as u32;
    matches!(u,
        0xA1..=0xA9 | 0xAB..=0xB1 | 0xB4 | 0xB6..=0xB8 | 0xBB | 0xBF | 0xD7 | 0xF7
        | 0x2C2..=0x2C5 | 0x2D2..=0x2DF | 0x2E5..=0x2EB | 0x2ED | 0x2EF..=0x2FF
        | 0x37E | 0x387 | 0x55A..=0x55F | 0x589..=0x58A | 0x5BE | 0x5C0 | 0x5C3 | 0x5C6 | 0x5F3..=0x5F4
        | 0x606..=0x60F | 0x61B | 0x61D..=0x61F | 0x66A..=0x66D | 0x6D4 | 0x964..=0x965 | 0x970
        | 0xE3F | 0xE4F | 0xE5A..=0xE5B | 0x10FB | 0x1360..=0x1368 | 0x166E | 0x169B..=0x169C
        | 0x16EB..=0x16ED | 0x17D4..=0x17DB | 0x1800..=0x180A
        | 0x2010..=0x2027 | 0x2030..=0x205E | 0x207A..=0x207E | 0x208A..=0x208E | 0x20A0..=0x20C0
        | 0x2100..=0x2101 | 0x2103..=0x2106 | 0x2108..=0x2109 | 0x2114 | 0x2116..=0x2118
        | 0x211E..=0x2123 | 0x2125 | 0x2127 | 0x2129 | 0x212E | 0x213A..=0x213B | 0x2140..=0x2144
        | 0x214A..=0x214D | 0x214F | 0x218A..=0x218B
        | 0x2190..=0x245F | 0x249C..=0x24E9 | 0x2500..=0x2775 | 0x2794..=0x2BFF
        | 0x2CE5..=0x2CEA | 0x2CF9..=0x2CFC | 0x2CFE..=0x2CFF | 0x2E00..=0x2E7F | 0x2E80..=0x2FFF
        | 0x3001..=0x3004 | 0x3008..=0x3020 | 0x3030 | 0x3036..=0x3037 | 0x303D..=0x303F
        | 0x309B..=0x309C | 0x30A0 | 0x30FB | 0xA4D0..=0xA4FF | 0xA700..=0xA716 | 0xA720..=0xA721
        | 0xA789..=0xA78A | 0xFD3E..=0xFD3F | 0xFE10..=0xFE19 | 0xFE30..=0xFE52 | 0xFE54..=0xFE66
        | 0xFE68..=0xFE6B | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65
        | 0xFFE0..=0xFFE6 | 0xFFE8..=0xFFEE | 0xFFFC..=0xFFFD
        | 0x1F000..=0x1F0FF | 0x1F10D..=0x1F1AD | 0x1F300..=0x1FAFF
    )
}

/// Backslash escapes and entities replaced (in link destinations, titles,
/// a fence's info).
pub fn unescape(s: &str) -> String {
    if !s.contains(['\\', '&']) {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut plain = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() && escapable(b[i + 1]) {
            out.push_str(&s[plain..i]);
            out.push(b[i + 1] as char);
            i += 2;
            plain = i;
        } else if b[i] == b'&' {
            if let Some((text, n)) = entity::at(&s[i..]) {
                out.push_str(&s[plain..i]);
                out.push_str(&text);
                i += n;
                plain = i;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out.push_str(&s[plain..]);
    out
}

/// A link's address percent-encoded as browsers and the spec's HTML want it:
/// what is already encoded (a % and two hex digits) kept, every byte outside
/// the safe set encoded.
pub fn normalize_uri(s: &str) -> String {
    const SAFE: &[u8] = b";/?:@&=+$,-_.!~*'()#";
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            out.push_str(&s[i..i + 3]);
            i += 3;
            continue;
        }
        if c.is_ascii_alphanumeric() || SAFE.contains(&c) {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
        i += 1;
    }
    out
}

/// A link label as references match it: case folded (Unicode's full folding
/// for the cases that differ from lowercasing: ß and ẞ match "ss"), spaces and
/// line breaks inside made one space, trimmed.
pub fn normalize_label(s: &str) -> String {
    let inner = &s[1..s.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut space = false;
    for c in inner.trim_matches(|c: char| c == ' ' || c == '\t' || c == '\n' || c == '\r').chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r') {
            space = true;
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            _ => out.extend(c.to_lowercase().flat_map(|l| l.to_uppercase()).flat_map(|u| u.to_lowercase())),
        }
    }
    out
}

/// Spaces and tabs, then at most one line break, then spaces and tabs: the
/// room allowed between a link's parts.
pub fn spnl(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && (s[i] == b' ' || s[i] == b'\t') {
        i += 1;
    }
    if i < s.len() && s[i] == b'\n' {
        i += 1;
        while i < s.len() && (s[i] == b' ' || s[i] == b'\t') {
            i += 1;
        }
    }
    i
}

/// A link label at `i` (`[` ... `]`, at most 999 characters inside, no
/// unescaped bracket): its end, after the `]`.
pub fn link_label(s: &[u8], i: usize) -> Option<usize> {
    if s.get(i) != Some(&b'[') {
        return None;
    }
    let mut j = i + 1;
    let mut chars = 0;
    while j < s.len() {
        match s[j] {
            // A label of only spaces is found here and matches nothing
            // (its normalized form is empty).
            b']' => return Some(j + 1),
            b'[' => return None,
            b'\\' if j + 1 < s.len() && s[j + 1] != b'\n' => {
                j += 2;
            }
            c => {
                j += 1;
                if c & 0xC0 == 0x80 {
                    continue;
                }
            }
        }
        chars += 1;
        if chars > 999 {
            return None;
        }
    }
    None
}

/// A link destination at `i`: `<...>` or bare (balanced parentheses, no
/// spaces or control characters). Its text (unescaped, encoded) and its end.
pub fn link_dest(src: &str, i: usize) -> Option<(String, usize)> {
    let s = src.as_bytes();
    if s.get(i) == Some(&b'<') {
        let mut j = i + 1;
        while j < s.len() {
            match s[j] {
                b'>' => return Some((normalize_uri(&unescape(&src[i + 1..j])), j + 1)),
                b'<' | b'\n' => return None,
                b'\\' if j + 1 < s.len() && escapable(s[j + 1]) => j += 2,
                _ => j += 1,
            }
        }
        return None;
    }
    let mut j = i;
    let mut depth = 0usize;
    while j < s.len() {
        let c = s[j];
        if c == b'\\' && j + 1 < s.len() && escapable(s[j + 1]) {
            j += 2;
        } else if c == b'(' {
            depth += 1;
            // Deeper parentheses than any address has: not a destination.
            if depth > 32 {
                return None;
            }
            j += 1;
        } else if c == b')' {
            if depth == 0 {
                break;
            }
            depth -= 1;
            j += 1;
        } else if c <= b' ' || c == 0x7f {
            break;
        } else {
            j += 1;
        }
    }
    if j == i && s.get(j) != Some(&b')') {
        return None;
    }
    if depth != 0 {
        return None;
    }
    Some((normalize_uri(&unescape(&src[i..j])), j))
}

/// A link title at `i`: "...", '...' or (...). Its text (unescaped) and end.
pub fn link_title(src: &str, i: usize) -> Option<(String, usize)> {
    let s = src.as_bytes();
    let close = match s.get(i)? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut j = i + 1;
    while j < s.len() {
        let c = s[j];
        if c == b'\\' && j + 1 < s.len() && escapable(s[j + 1]) {
            j += 2;
        } else if c == close {
            return Some((unescape(&src[i + 1..j]), j + 1));
        } else if close == b')' && c == b'(' {
            return None;
        } else {
            j += 1;
        }
    }
    None
}

fn tag_name(s: &[u8], mut i: usize) -> Option<usize> {
    if !s.get(i)?.is_ascii_alphabetic() {
        return None;
    }
    i += 1;
    while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'-') {
        i += 1;
    }
    Some(i)
}

fn html_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

fn skip_ws(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && html_ws(s[i]) {
        i += 1;
    }
    i
}

/// An open tag at `i` (`<name attr="v" ...>`): its end.
pub fn open_tag(s: &[u8], i: usize) -> Option<usize> {
    if s.get(i) != Some(&b'<') {
        return None;
    }
    let mut j = tag_name(s, i + 1)?;
    loop {
        // An attribute needs space before it.
        let k = skip_ws(s, j);
        if k > j && k < s.len() && (s[k].is_ascii_alphabetic() || s[k] == b'_' || s[k] == b':') {
            let mut e = k + 1;
            while e < s.len() && (s[e].is_ascii_alphanumeric() || matches!(s[e], b'_' | b'.' | b':' | b'-')) {
                e += 1;
            }
            j = e;
            // A value, optionally.
            let v = skip_ws(s, j);
            if s.get(v) == Some(&b'=') {
                let v = skip_ws(s, v + 1);
                match s.get(v)? {
                    q @ (b'"' | b'\'') => {
                        let end = s[v + 1..].iter().position(|b| b == q)?;
                        j = v + 1 + end + 1;
                    }
                    _ => {
                        let mut e = v;
                        while e < s.len() && !(s[e] <= b' ' || matches!(s[e], b'"' | b'\'' | b'=' | b'<' | b'>' | b'`'))
                        {
                            e += 1;
                        }
                        if e == v {
                            return None;
                        }
                        j = e;
                    }
                }
            }
            continue;
        }
        let k = skip_ws(s, j);
        if s.get(k) == Some(&b'/') && s.get(k + 1) == Some(&b'>') {
            return Some(k + 2);
        }
        if s.get(k) == Some(&b'>') {
            return Some(k + 1);
        }
        return None;
    }
}

/// A closing tag at `i` (`</name >`): its end.
pub fn close_tag(s: &[u8], i: usize) -> Option<usize> {
    if s.get(i) != Some(&b'<') || s.get(i + 1) != Some(&b'/') {
        return None;
    }
    let j = skip_ws(s, tag_name(s, i + 2)?);
    (s.get(j) == Some(&b'>')).then_some(j + 1)
}

/// Where a search for the end of a comment, processing instruction,
/// declaration or CDATA section found none: a later one, starting later,
/// finds none either, so it is not searched for again (a paragraph of many
/// `<!--` would otherwise take time in the square of its length).
#[derive(Default)]
pub struct HtmlMemo {
    no_comment_end: bool,
    no_pi_end: bool,
    no_decl_end: bool,
    no_cdata_end: bool,
}

fn find(s: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    if from > s.len() {
        return None;
    }
    s[from..].windows(pat.len()).position(|w| w == pat).map(|p| from + p)
}

/// Inline raw HTML at `i`: a tag, comment, processing instruction,
/// declaration or CDATA section. Its end.
pub fn html_tag(s: &[u8], i: usize, memo: &mut HtmlMemo) -> Option<usize> {
    if s.get(i) != Some(&b'<') {
        return None;
    }
    match s.get(i + 1)? {
        b'/' => close_tag(s, i),
        b'?' => {
            if memo.no_pi_end {
                return None;
            }
            let e = find(s, i + 2, b"?>");
            memo.no_pi_end = e.is_none();
            e.map(|e| e + 2)
        }
        b'!' => {
            if s[i..].starts_with(b"<!--") {
                if s[i..].starts_with(b"<!-->") {
                    return Some(i + 5);
                }
                if s[i..].starts_with(b"<!--->") {
                    return Some(i + 6);
                }
                if memo.no_comment_end {
                    return None;
                }
                let e = find(s, i + 4, b"-->");
                memo.no_comment_end = e.is_none();
                e.map(|e| e + 3)
            } else if s[i..].starts_with(b"<![CDATA[") {
                if memo.no_cdata_end {
                    return None;
                }
                let e = find(s, i + 9, b"]]>");
                memo.no_cdata_end = e.is_none();
                e.map(|e| e + 3)
            } else if s.get(i + 2).is_some_and(|b| b.is_ascii_alphabetic()) {
                if memo.no_decl_end {
                    return None;
                }
                let e = s[i + 2..].iter().position(|b| *b == b'>');
                memo.no_decl_end = e.is_none();
                e.map(|e| i + 2 + e + 1)
            } else {
                None
            }
        }
        _ => open_tag(s, i),
    }
}
