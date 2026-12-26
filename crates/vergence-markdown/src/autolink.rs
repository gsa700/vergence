//! GitHub's extended autolinks: `www.example.com`, `https://example.com/a`
//! (and http, ftp) and `someone@example.com` in plain text become links, without the angle
//! brackets CommonMark asks for.

use crate::Inline;
use crate::scan::normalize_uri;

/// Text runs made links where they hold an address, in place; not inside
/// links, images or code.
pub fn linkify(inlines: &mut Vec<Inline>, depth: usize) {
    // Into a new list: links put into the old one would move all after them, each time.
    let mut out = Vec::with_capacity(inlines.len());
    for mut inline in inlines.drain(..) {
        match &mut inline {
            Inline::Text(t) => {
                let found = split(t);
                if found.len() > 1 || matches!(found.first(), Some(Inline::Link { .. })) {
                    out.extend(found);
                    continue;
                }
            }
            Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) if depth < crate::MAX_INLINE_DEPTH => {
                linkify(c, depth + 1)
            }
            _ => {}
        }
        out.push(inline);
    }
    *inlines = out;
}

fn boundary(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(c) => c.is_whitespace() || matches!(c, '*' | '_' | '~' | '('),
    }
}

/// A run of domain characters at the start of `s`: its length, if it is a
/// valid domain (a period between segments; no underscore in the last two).
/// If not, how far into the run no valid domain starts either: a long run is
/// refused at once, not again from each `www.` in it.
pub(crate) fn domain(s: &[u8]) -> Result<usize, usize> {
    let n = s.iter().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')).count();
    // A period at the end belongs to the sentence.
    let d = s[..n].strip_suffix(b".").unwrap_or(&s[..n]);
    // What is wrong with the run's end is wrong from any start before it.
    let Some(dot) = d.iter().rposition(|b| *b == b'.').filter(|dot| dot + 1 < d.len()) else { return Err(n) };
    let last_two = d[..dot].iter().rposition(|b| *b == b'.').map_or(0, |k| k + 1);
    if let Some(k) = d[last_two..].iter().rposition(|b| *b == b'_') {
        return Err(last_two + k + 1);
    }
    // An empty segment: two periods together, or one at the start.
    if let Some(k) = d.windows(2).rposition(|w| w == b"..") {
        return Err(k + 2);
    }
    if d[0] == b'.' {
        return Err(1);
    }
    Ok(n)
}

/// The end of an address's path, after trailing punctuation, unmatched
/// closing parentheses and a final entity-like run are left out.
fn trim_end(s: &str, mut end: usize) -> usize {
    let b = s.as_bytes();
    // The parentheses before `end`, opening and closing: counted once.
    let mut parens: Option<(usize, usize)> = None;
    loop {
        if end == 0 {
            return 0;
        }
        let c = b[end - 1];
        if matches!(c, b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"') {
            end -= 1;
        } else if c == b')' {
            let (open, close) = parens.get_or_insert_with(|| {
                let count = |p: u8| b[..end].iter().filter(|b| **b == p).count();
                (count(b'('), count(b')'))
            });
            if close > open {
                *close -= 1;
                end -= 1;
            } else {
                return end;
            }
        } else if c == b';' {
            let mut k = end - 1;
            while k > 0 && b[k - 1].is_ascii_alphanumeric() {
                k -= 1;
            }
            if k > 0 && b[k - 1] == b'&' && k < end - 1 {
                end = k - 1;
            } else {
                return end;
            }
        } else {
            return end;
        }
    }
}

/// A web address at `at`: its end and the address a link goes to. No domain
/// starts before `refused`, which moves on with each one refused.
fn web(s: &str, at: usize, refused: &mut usize) -> Option<(usize, String)> {
    let rest = &s[at..];
    let (skip, prefix) = if rest.starts_with("www.") {
        (0, "http://")
    } else if rest.starts_with("https://") {
        (8, "")
    } else if rest.starts_with("http://") {
        (7, "")
    } else if rest.starts_with("ftp://") {
        (6, "")
    } else {
        return None;
    };
    let b = rest.as_bytes();
    if at + skip < *refused {
        return None;
    }
    let d = match domain(&b[skip..]) {
        Ok(d) => d,
        Err(none_before) => {
            *refused = at + skip + none_before;
            return None;
        }
    };
    let mut end = skip + d;
    while end < b.len() && !b[end].is_ascii_whitespace() && b[end] != b'<' {
        end += 1;
    }
    let end = trim_end(rest, end);
    if end <= skip {
        return None;
    }
    let text = &rest[..end];
    Some((at + end, format!("{prefix}{}", normalize_uri(text))))
}

fn email_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+')
}

/// An email address around the `@` at `at`: its start, its end.
fn email(s: &str, at: usize) -> Option<(usize, usize)> {
    let b = s.as_bytes();
    let mut start = at;
    while start > 0 && email_char(b[start - 1]) {
        start -= 1;
    }
    if start == at {
        return None;
    }
    let mut end = at + 1;
    let mut dots = 0;
    while end < b.len() && (b[end].is_ascii_alphanumeric() || matches!(b[end], b'-' | b'_' | b'.')) {
        if b[end] == b'.' {
            if end + 1 < b.len() && (b[end + 1].is_ascii_alphanumeric() || matches!(b[end + 1], b'-' | b'_')) {
                dots += 1;
            } else {
                break;
            }
        }
        end += 1;
    }
    if dots == 0 || end == at + 1 || matches!(b[end - 1], b'-' | b'_') {
        return None;
    }
    Some((start, end))
}

/// A text run split into text and the addresses in it.
fn split(t: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut plain = 0;
    let mut i = 0;
    let mut refused = 0;
    let b = t.as_bytes();
    while i < b.len() {
        let prev = t[..i].chars().next_back();
        if matches!(b[i], b'w' | b'h' | b'f')
            && boundary(prev)
            && let Some((end, dest)) = web(t, i, &mut refused)
        {
            if i > plain {
                out.push(Inline::Text(t[plain..i].to_string()));
            }
            out.push(Inline::Link { dest, title: String::new(), content: vec![Inline::Text(t[i..end].to_string())] });
            i = end;
            plain = end;
            continue;
        }
        if b[i] == b'@'
            && let Some((start, end)) = email(t, i)
            && start >= plain
        {
            if start > plain {
                out.push(Inline::Text(t[plain..start].to_string()));
            }
            let addr = &t[start..end];
            out.push(Inline::Link {
                dest: format!("mailto:{}", normalize_uri(addr)),
                title: String::new(),
                content: vec![Inline::Text(addr.to_string())],
            });
            i = end;
            plain = end;
            continue;
        }
        i += t[i..].chars().next().map_or(1, char::len_utf8);
    }
    if plain < t.len() {
        out.push(Inline::Text(t[plain..].to_string()));
    }
    out
}
