//! A filter's URL pattern as WebKit's `url-filter`: a regular expression in
//! the small subset WebKit compiles to its automata. That subset has `.`,
//! character classes, groups, `*` `+` `?`, and `^` and `$` only at the ends;
//! no alternation, no counted repeats, no `\d`-style classes, ASCII only.

/// The scheme and any subdomains before a `||` pattern's host.
const HOST_ANCHOR: &str = r"^[a-z][a-z0-9.+-]*://([^/?#]*\.)?";

/// The filter syntax's separator (`^`): any character but a letter, a
/// digit, or one of `_ - . %`. Its other meaning, the end of the address,
/// has no place in a class; an address always has a `/` after its host, so
/// `||host^` loses nothing by it.
const SEPARATOR: &str = "[^a-zA-Z0-9_.%-]";

/// A plain pattern (`||ads.example^*/banner`) as a `url-filter`.
pub fn plain(p: &str) -> Result<String, &'static str> {
    if !p.is_ascii() {
        return Err("non-ASCII pattern");
    }
    let (mut out, rest) = if let Some(r) = p.strip_prefix("||") {
        (HOST_ANCHOR.to_string(), r)
    } else if let Some(r) = p.strip_prefix('|') {
        ("^".to_string(), r)
    } else {
        (String::new(), p)
    };
    let (rest, end) = match rest.strip_suffix('|') {
        Some(r) => (r, true),
        None => (rest, false),
    };
    // Leading and trailing wildcards say nothing a search does not.
    let rest = if out.is_empty() { rest.trim_start_matches('*') } else { rest };
    let rest = if end { rest } else { rest.trim_end_matches('*') };
    for c in rest.chars() {
        match c {
            '*' => out.push_str(".*"),
            '^' => out.push_str(SEPARATOR),
            '.' | '?' | '+' | '(' | ')' | '[' | ']' | '{' | '}' | '\\' | '$' | '|' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_ascii_control() || c == ' ' => return Err("unreadable pattern"),
            c => out.push(c),
        }
    }
    if end {
        out.push('$');
    }
    if out.is_empty() || out == "^" {
        return Ok(".*".into());
    }
    Ok(out)
}

/// A `/regex/` filter as a `url-filter`, if it fits WebKit's subset: `\d`
/// and `\w` become their classes; anything else outside it is refused.
pub fn regex(re: &str) -> Result<String, &'static str> {
    if !re.is_ascii() {
        return Err("non-ASCII pattern");
    }
    let b = re.as_bytes();
    let mut out = String::with_capacity(re.len() + 8);
    let mut i = 0;
    let mut in_class = false;
    while i < b.len() {
        let c = b[i] as char;
        match c {
            '\\' => {
                let Some(&n) = b.get(i + 1) else { return Err("regex WebKit cannot compile") };
                match n {
                    b'd' if !in_class => out.push_str("[0-9]"),
                    b'w' if !in_class => out.push_str("[a-zA-Z0-9_]"),
                    b'd' => out.push_str("0-9"),
                    b'w' => out.push_str("a-zA-Z0-9_"),
                    b'D' | b'W' | b's' | b'S' | b'b' | b'B' | b'0'..=b'9' | b'u' | b'x' | b'c' | b'k' => {
                        return Err("regex WebKit cannot compile");
                    }
                    other => {
                        out.push('\\');
                        out.push(other as char);
                    }
                }
                i += 2;
                continue;
            }
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '|' | '{' if !in_class => return Err("regex WebKit cannot compile"),
            '(' if !in_class && b.get(i + 1) == Some(&b'?') => return Err("regex WebKit cannot compile"),
            '^' if !in_class && i != 0 => return Err("regex WebKit cannot compile"),
            '$' if !in_class && i + 1 != b.len() => return Err("regex WebKit cannot compile"),
            // A lazy repeat (`*?`, `+?`, `??`).
            '?' if !in_class && i > 0 && matches!(b[i - 1], b'*' | b'+' | b'?') && (i < 2 || b[i - 2] != b'\\') => {
                return Err("regex WebKit cannot compile");
            }
            _ => {}
        }
        out.push(c);
        i += 1;
    }
    if in_class || out.is_empty() {
        return Err("regex WebKit cannot compile");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_patterns() {
        assert_eq!(plain("||ads.example^").unwrap(), format!(r"{HOST_ANCHOR}ads\.example{SEPARATOR}"));
        assert_eq!(plain("|https://x.example/a|").unwrap(), r"^https://x\.example/a$");
        assert_eq!(plain("/banner/*/img").unwrap(), "/banner/.*/img");
        assert_eq!(plain("*ad_frame*").unwrap(), "ad_frame");
        assert_eq!(plain("").unwrap(), ".*");
        assert_eq!(plain("*").unwrap(), ".*");
        assert_eq!(plain("a?b+c(d)").unwrap(), r"a\?b\+c\(d\)");
        assert!(plain("pübli").is_err());
    }

    #[test]
    fn regexes_in_the_subset() {
        assert_eq!(regex(r"^https?://ads\.[a-z]+/\d+$").unwrap(), r"^https?://ads\.[a-z]+/[0-9]+$");
        assert_eq!(regex(r"[\w-]+\.js").unwrap(), r"[a-zA-Z0-9_-]+\.js");
        assert!(regex("a|b").is_err());
        assert!(regex("a{2}").is_err());
        assert!(regex("(?:a)").is_err());
        assert!(regex(r"\bad").is_err());
        assert!(regex("a.*?b").is_err());
        assert!(regex("[ab").is_err());
        assert!(regex("a$b").is_err());
        assert_eq!(regex("[|{]").unwrap(), "[|{]");
    }
}
