//! A filter's URL pattern as WebKit's `url-filter`: a regular expression in
//! the small subset WebKit compiles to its automata. That subset has `.`,
//! character classes, groups, `*` `+` `?`, and `^` and `$` only at the ends;
//! no alternation, no counted repeats, no `\d`-style classes, ASCII only.

/// The scheme and any subdomains before a `||` pattern's host.
const HOST_ANCHOR: &str = r"^[a-z][a-z0-9.+-]*://([^/?#]*\.)?";

/// The filter syntax's separator (`^`): any character but a letter, a
/// digit, or one of `_ - . %`.
const SEPARATOR: &str = "[^a-zA-Z0-9_.%-]";

/// A `^` that ends a pattern: a separator, or the end of the address (its
/// other meaning, which a class cannot say). Without it, `||host/file.exe^`
/// never matched `https://host/file.exe` itself: URLhaus's lists are almost
/// all such rules. WebKit's subset has no alternation, so: an optional
/// separator and the rest, then the end.
const SEPARATOR_OR_END: &str = "([^a-zA-Z0-9_.%-].*)?$";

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
    // A last `^`: a separator or the end (then nothing more is to follow).
    let (rest, sep_end) = match rest.strip_suffix('^') {
        Some(r) if !r.ends_with('\\') => (r, true),
        _ => (rest, false),
    };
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
    if sep_end {
        // `^|`: a separator or nothing, then the end; `^`: either, then anything.
        out.push_str(if end { "[^a-zA-Z0-9_.%-]?$" } else { SEPARATOR_OR_END });
    } else if end {
        out.push('$');
    }
    if out.is_empty() || out == "^" {
        return Ok(".*".into());
    }
    Ok(out)
}

/// A `/regex/` filter as a `url-filter`, if it fits WebKit's subset: `\d`
/// and `\w` become their classes; anything else outside it is refused. Its
/// syntax is checked too (parentheses that pair, a repeat with something to
/// repeat, ranges that go upward, no empty class or group): WebKit refuses a
/// whole filter for one rule it cannot compile, so one bad rule would sink
/// every list's blocking.
pub fn regex(re: &str) -> Result<String, &'static str> {
    const NO: &str = "regex WebKit cannot compile";
    if !re.is_ascii() {
        return Err("non-ASCII pattern");
    }
    let b = re.as_bytes();
    let mut out = String::with_capacity(re.len() + 8);
    let mut i = 0;
    let mut in_class = false;
    // Open groups; whether what came last can be repeated; in a class, the
    // last plain character (for a range's start) and whether a range is open.
    let mut depth = 0usize;
    let mut can_repeat = false;
    let mut class_last: Option<u8> = None;
    let mut class_len = 0usize;
    let mut range_from: Option<u8> = None;
    while i < b.len() {
        let c = b[i] as char;
        match c {
            '\\' => {
                let Some(&n) = b.get(i + 1) else { return Err(NO) };
                match n {
                    b'd' if !in_class => out.push_str("[0-9]"),
                    b'w' if !in_class => out.push_str("[a-zA-Z0-9_]"),
                    b'd' => out.push_str("0-9"),
                    b'w' => out.push_str("a-zA-Z0-9_"),
                    b'D' | b'W' | b's' | b'S' | b'b' | b'B' | b'0'..=b'9' | b'u' | b'x' | b'c' | b'k' => {
                        return Err(NO);
                    }
                    other => {
                        out.push('\\');
                        out.push(other as char);
                    }
                }
                if in_class {
                    // An escape ends a range as a plain character would.
                    if let Some(from) = range_from.take()
                        && (matches!(n, b'd' | b'w') || n < from)
                    {
                        return Err(NO);
                    }
                    class_last = if matches!(n, b'd' | b'w') { None } else { Some(n) };
                    class_len += 1;
                } else {
                    can_repeat = true;
                }
                i += 2;
                continue;
            }
            '[' if !in_class => {
                in_class = true;
                class_last = None;
                class_len = 0;
                range_from = None;
                out.push(c);
                // A leading `^` negates; it is not a member.
                if b.get(i + 1) == Some(&b'^') {
                    out.push('^');
                    i += 1;
                }
                i += 1;
                continue;
            }
            ']' if in_class => {
                if class_len == 0 || range_from.is_some() {
                    return Err(NO);
                }
                in_class = false;
                can_repeat = true;
            }
            '-' if in_class && class_last.is_some() && b.get(i + 1).is_some_and(|n| *n != b']') => {
                range_from = class_last.take();
            }
            _ if in_class => {
                if let Some(from) = range_from.take()
                    && (c as u8) < from
                {
                    return Err(NO);
                }
                class_last = Some(c as u8);
                class_len += 1;
            }
            '|' | '{' => return Err(NO),
            '(' => {
                if b.get(i + 1) == Some(&b'?') || b.get(i + 1) == Some(&b')') {
                    return Err(NO);
                }
                depth += 1;
                can_repeat = false;
            }
            ')' => {
                if depth == 0 {
                    return Err(NO);
                }
                depth -= 1;
                can_repeat = true;
            }
            '^' if i != 0 => return Err(NO),
            '^' => can_repeat = false,
            '$' if i + 1 != b.len() => return Err(NO),
            '*' | '+' | '?' => {
                // Nothing before it to repeat (`*a`, `(+`, `^?`), or a repeat
                // repeated (`a**`, and the lazy `*?`).
                if !can_repeat {
                    return Err(NO);
                }
                can_repeat = false;
            }
            _ => can_repeat = true,
        }
        out.push(c);
        i += 1;
    }
    if in_class || depth != 0 || out.is_empty() {
        return Err(NO);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real lists' regex rules: those refused by the syntax check, to
    /// look at (VERGENCE_REAL_LISTS=<folder of .txt lists>).
    #[test]
    #[ignore]
    fn real_regexes() {
        let Ok(dir) = std::env::var("VERGENCE_REAL_LISTS") else { return };
        let (mut seen, mut refused) = (0, Vec::new());
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            for line in text.lines() {
                let rule = line.split('$').next().unwrap_or("");
                if rule.len() > 2 && rule.starts_with('/') && rule.ends_with('/') && !rule.contains("##") {
                    seen += 1;
                    let re = &rule[1..rule.len() - 1];
                    if regex(re).is_err() && regex_old_subset(re) {
                        refused.push(re.to_string());
                    }
                }
            }
        }
        println!("regex rules {seen}; newly refused {}", refused.len());
        for r in refused.iter().take(40) {
            println!("  {r}");
        }
    }

    /// The features refused before the syntax check (for real_regexes).
    fn regex_old_subset(re: &str) -> bool {
        re.is_ascii() && !re.contains('|') && !re.contains('{') && !re.contains("(?")
    }

    #[test]
    fn a_regex_webkit_would_refuse_is_refused_here() {
        for bad in ["(ads", "ads)", "*banner", "(*a)", "^*x", "a**", "a+*", "[z-a]", "[]", "()", "a*?", "[a-]x[b"] {
            assert!(regex(bad).is_err(), "{bad} should be refused");
        }
        for good in
            ["ads[0-9]+", "^https?://x\\.com/", "a(b)*c", "[a-z-]x", "[-a]", "x$", "[^a-c]d", "a\\*b", "(a)(b)?"]
        {
            assert!(regex(good).is_ok(), "{good} should be carried");
        }
    }

    #[test]
    fn plain_patterns() {
        assert_eq!(plain("||ads.example^").unwrap(), format!(r"{HOST_ANCHOR}ads\.example{SEPARATOR_OR_END}"));
        assert_eq!(
            plain("||150.co.il/rustdesk.exe^").unwrap(),
            format!(r"{HOST_ANCHOR}150\.co\.il/rustdesk\.exe{SEPARATOR_OR_END}"),
            "a last ^ also matches the end of the address"
        );
        assert_eq!(plain("/ads^banner").unwrap(), format!("/ads{SEPARATOR}banner"), "a ^ inside is a separator");
        assert_eq!(plain("/x^|").unwrap(), "/x[^a-zA-Z0-9_.%-]?$");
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
