//! roff's markup taken out of a man page's text: font changes, escapes for
//! characters, and the quoting of a macro's arguments. Only what reading
//! options needs; a man page viewer would need much more.

/// A line's text with roff's escapes replaced: `\-` a dash, `\fB` and the
/// other font changes gone, `\(aq` a quote, `\e` a backslash.
pub fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(e) = chars.next() else { break };
        match e {
            '-' | '.' | '\'' | '`' => out.push(if e == '`' { '\'' } else { e }),
            'e' | '\\' => out.push('\\'),
            ' ' | '~' | '0' => out.push(' '),
            // Zero-width and spacing hints: nothing to read.
            '&' | ',' | '/' | '|' | '^' | ')' | ':' | 'c' | '%' => {}
            // A comment: the rest of the line.
            '"' | '#' => break,
            // Font, size and other one-argument escapes: \fB, \f(CW, \f[CR], \s-1, \*(Lq.
            'f' | 's' | 'F' | 'm' | 'n' | 'k' | 'g' | 'z' | '*' | 'Y' | 'V' => {
                let name = arg(&mut chars, e == 's');
                if e == '*' {
                    out.push_str(string(&name));
                }
            }
            // A named character: \(aq, \[em].
            '(' => {
                let name: String = chars.by_ref().take(2).collect();
                out.push_str(character(&name));
            }
            '[' => {
                let name: String = chars.by_ref().take_while(|c| *c != ']').collect();
                out.push_str(character(&name));
            }
            // Escapes with a quoted argument (\h'1n', \w'x', \v'...'): skipped whole.
            'h' | 'v' | 'w' | 'o' | 'D' | 'l' | 'L' | 'N' | 'X' | 'b' | 'x' | 'R' | 'A' | 'B' | 'Z' | 'C' => {
                if let Some(q) = chars.next() {
                    for d in chars.by_ref() {
                        if d == q {
                            break;
                        }
                    }
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// An escape's argument: one character, `(xy`, or `[name]`; a size's sign too.
fn arg(chars: &mut std::iter::Peekable<std::str::Chars>, size: bool) -> String {
    if size && matches!(chars.peek(), Some('+' | '-')) {
        chars.next();
    }
    match chars.next() {
        Some('(') => chars.by_ref().take(2).collect(),
        Some('[') => chars.by_ref().take_while(|c| *c != ']').collect(),
        Some(c) => {
            if size && c.is_ascii_digit() && chars.peek().is_some_and(char::is_ascii_digit) && c != '0' {
                chars.next();
            }
            c.to_string()
        }
        None => String::new(),
    }
}

fn character(name: &str) -> &'static str {
    match name {
        "aq" | "cq" | "oq" | "rq" | "lq" => "'",
        "dq" | "Lq" | "Rq" => "\"",
        "em" | "en" | "hy" | "mi" | "-" | "\\-" => "-",
        "bu" => "*",
        "ga" => "`",
        "ti" | "a~" => "~",
        "ha" | "a^" => "^",
        "rs" => "\\",
        "lB" => "[",
        "rB" => "]",
        "lC" => "{",
        "rC" => "}",
        "la" => "<",
        "ra" => ">",
        "co" => "(C)",
        "Fo" => "«",
        "Fc" => "»",
        "<=" => "<=",
        ">=" => ">=",
        "->" => "->",
        _ => "",
    }
}

fn string(name: &str) -> &'static str {
    match name {
        "Lq" | "Rq" | "lq" | "rq" => "\"",
        "R" => "(R)",
        "Tm" => "(TM)",
        _ => "",
    }
}

/// A macro line's name and its arguments, with roff's quoting: `"a b" c`
/// is two arguments. Arguments are left uncleaned.
pub fn macro_line(line: &str) -> Option<(&str, Vec<String>)> {
    let rest = line.strip_prefix('.').or_else(|| line.strip_prefix('\''))?;
    let rest = rest.trim_start();
    let (name, args) = rest.split_once([' ', '\t']).unwrap_or((rest, ""));
    let mut out = Vec::new();
    let mut chars = args.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ' ' || *c == '\t') {
            chars.next();
        }
        let Some(&first) = chars.peek() else { break };
        let mut word = String::new();
        if first == '"' {
            chars.next();
            while let Some(c) = chars.next() {
                if c == '"' {
                    // "" inside quotes is one quote.
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        word.push('"');
                        continue;
                    }
                    break;
                }
                word.push(c);
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ' ' || c == '\t' {
                    break;
                }
                word.push(c);
                chars.next();
                if c == '\\'
                    && let Some(n) = chars.next()
                {
                    word.push(n);
                }
            }
        }
        if word.starts_with("\\\"") {
            break;
        }
        out.push(word);
    }
    Some((name, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        assert_eq!(clean(r"\fB\-a\fR, \fB\-\-all\fR"), "-a, --all");
        assert_eq!(clean(r"\fB\-\-block\-size\fR=\fI\,SIZE\/\fR"), "--block-size=SIZE");
        assert_eq!(clean(r"\fB\-\-color\fR[=\fI\,WHEN\/\fR]"), "--color[=WHEN]");
        assert_eq!(clean(r"it\(aqs \f(CWcode\fP \[em] done"), "it's code - done");
        assert_eq!(clean(r"\s-1small\s0 text"), "small text");
        assert_eq!(clean(r#"text \" a comment"#), "text ");
        assert_eq!(clean(r"a\h'1n'b \e"), r"ab \");
    }

    #[test]
    fn macro_arguments() {
        let (name, args) = macro_line(r#".IP "\-a, \-\-append" 4"#).unwrap();
        assert_eq!(name, "IP");
        assert_eq!(args, [r"\-a, \-\-append", "4"]);
        let (name, args) = macro_line(".It Fl C , Fl -config Ar dir").unwrap();
        assert_eq!(name, "It");
        assert_eq!(args, ["Fl", "C", ",", "Fl", "-config", "Ar", "dir"]);
        assert_eq!(macro_line(r#".B "say ""hi""""#).unwrap().1, [r#"say "hi""#]);
        assert!(macro_line("text").is_none());
    }
}
