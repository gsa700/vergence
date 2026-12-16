//! Patterns (regular expressions) for finding text: our own engine
//! (editor milestone 2), for Edit's find bar first and any app's find later.
//!
//! - **The syntax most people know** (as in Rust's regex, JavaScript and
//!   Python): `.`, `[abc]`, `[^a-z]`, `\d \w \s` and their capitals, `* + ?`,
//!   `{n}`, `{n,}`, `{n,m}` (each lazy with a `?` after), `( )`, `(?: )`,
//!   `(?<name> )`, `|`, `^ $` (a line's start and end), `\b \B`, and the escapes
//!   `\t \n \r \u{e9} \x41`. `\d` is the ASCII digits; `\w` is letters and digits
//!   of any script and `_`; `\s` is any space.
//! - **Never slow**: no back-references and no lookaround, the parts that make
//!   other engines try paths without end. A pattern is compiled ([`prog`]) and
//!   run as a Pike machine ([`vm`]): every way through the pattern is followed
//!   at once, one character at a time, so a search takes time proportional
//!   to the text times the pattern, whatever either holds. The pattern's own
//!   size is limited ([`PATTERN_MOST`], [`PROGRAM_MOST`], [`REPEAT_MOST`]).
//! - **Which match**: the leftmost; among those starting there, the one a
//!   backtracking engine would find first (greedy repetition takes as much
//!   as it can, `a|ab` prefers `a`), so results are what people expect from
//!   other tools.
//! - **Mistakes are said in words** ([`Error`]): what is wrong and where.
//!
//! Every pattern and every text is untrusted (typed by anyone, a file from
//! anywhere): the fuzz tests check both against a slow reference matcher.
//!
//! Start reading: [`Regex::new`], then parse.rs, prog.rs and vm.rs.

mod parse;
mod prog;
mod vm;

pub use parse::Error;

/// The longest pattern, in characters.
pub const PATTERN_MOST: usize = 4096;
/// The most instructions a pattern compiles to (`x{1000}{1000}` is refused).
pub const PROGRAM_MOST: usize = 100_000;
/// The largest count in `{n,m}`.
pub const REPEAT_MOST: u32 = 1000;
/// How deep groups may nest.
pub const DEPTH_MOST: usize = 128;

/// How a pattern matches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Letters match in either case.
    pub ignore_case: bool,
}

/// A compiled pattern.
#[derive(Clone, Debug)]
pub struct Regex {
    prog: prog::Program,
    names: Vec<(String, usize)>,
    line_break: bool,
}

/// Where a match and its groups are, in bytes of the text searched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Captures {
    slots: Vec<Option<usize>>,
}

impl Captures {
    /// The whole match.
    pub fn whole(&self) -> (usize, usize) {
        self.get(0).expect("a match has group 0")
    }

    /// Group `i` (0 is the whole match), if it took part in the match.
    pub fn get(&self, i: usize) -> Option<(usize, usize)> {
        match (self.slots.get(2 * i)?, self.slots.get(2 * i + 1)?) {
            (Some(a), Some(b)) => Some((*a, *b)),
            _ => None,
        }
    }

    /// How many groups, with group 0.
    pub fn len(&self) -> usize {
        self.slots.len() / 2
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

impl Regex {
    /// Compiles `pattern`, or says what is wrong with it.
    pub fn new(pattern: &str, options: Options) -> Result<Regex, Error> {
        let parsed = parse::parse(pattern)?;
        let prog = prog::compile(&parsed.node, parsed.groups, options.ignore_case)?;
        Ok(Regex { prog, names: parsed.names, line_break: parsed.line_break })
    }

    /// How many groups, with group 0 (the whole match).
    pub fn groups(&self) -> usize {
        self.prog.slots / 2
    }

    /// The number of the group named `name`.
    pub fn group_named(&self, name: &str) -> Option<usize> {
        self.names.iter().find(|(n, _)| n == name).map(|(_, i)| *i)
    }

    /// Whether the pattern names a line break (`\n` or `\r`): one that is
    /// matched within a line (Edit's) finds nothing with it.
    pub fn mentions_line_break(&self) -> bool {
        self.line_break
    }

    /// The first match starting at or after byte `start` (a character
    /// boundary; the text before it still counts for `^` and `\b`).
    pub fn captures_at(&self, text: &str, start: usize) -> Option<Captures> {
        if start > text.len() || !text.is_char_boundary(start) {
            return None;
        }
        vm::search(&self.prog, text, start).map(|slots| Captures { slots })
    }

    pub fn find_at(&self, text: &str, start: usize) -> Option<(usize, usize)> {
        self.captures_at(text, start).map(|c| c.whole())
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.find_at(text, 0).is_some()
    }

    /// Every match in `text`, in order and not overlapping. An empty match
    /// right where the one before ended is passed over, so `a*` in "baa"
    /// finds "" and "aa", as Rust's regex does.
    pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> CapturesIter<'r, 't> {
        CapturesIter { re: self, text, pos: 0, last_end: None }
    }

    /// The matches' places alone.
    pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> impl Iterator<Item = (usize, usize)> + use<'r, 't> {
        self.captures_iter(text).map(|c| c.whole())
    }

    /// The replacement for a match: `with` with `$1` (a group by number),
    /// `${name}` or `$name` (by name), `${1}`, `$0` (the whole match) and `$$` (a
    /// dollar sign) put in, and `\n`, `\t` and `\\` as a line break, a tab and a
    /// backslash. A group that took no part, or does not exist, is nothing.
    pub fn expand(&self, caps: &Captures, text: &str, with: &str) -> String {
        let mut out = String::with_capacity(with.len());
        let group = |i: Option<usize>, out: &mut String| {
            if let Some((a, b)) = i.and_then(|i| caps.get(i)) {
                out.push_str(&text[a..b]);
            }
        };
        let mut rest = with;
        while let Some(c) = rest.chars().next() {
            rest = &rest[c.len_utf8()..];
            match c {
                '$' => {
                    let Some(n) = rest.chars().next() else {
                        out.push('$');
                        break;
                    };
                    if n == '$' {
                        out.push('$');
                        rest = &rest[1..];
                    } else if n.is_ascii_digit() {
                        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
                        group(rest[..end].parse().ok(), &mut out);
                        rest = &rest[end..];
                    } else if n == '{' {
                        match rest.find('}') {
                            Some(end) => {
                                let name = &rest[1..end];
                                group(name.parse().ok().or_else(|| self.group_named(name)), &mut out);
                                rest = &rest[end + 1..];
                            }
                            None => out.push('$'),
                        }
                    } else if n.is_alphabetic() || n == '_' {
                        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
                        group(self.group_named(&rest[..end]), &mut out);
                        rest = &rest[end..];
                    } else {
                        out.push('$');
                    }
                }
                '\\' => match rest.chars().next() {
                    Some('n') => {
                        out.push('\n');
                        rest = &rest[1..];
                    }
                    Some('t') => {
                        out.push('\t');
                        rest = &rest[1..];
                    }
                    Some('\\') => {
                        out.push('\\');
                        rest = &rest[1..];
                    }
                    _ => out.push('\\'),
                },
                c => out.push(c),
            }
        }
        out
    }
}

/// [`Regex::captures_iter`]'s matches.
pub struct CapturesIter<'r, 't> {
    re: &'r Regex,
    text: &'t str,
    pos: usize,
    last_end: Option<usize>,
}

impl Iterator for CapturesIter<'_, '_> {
    type Item = Captures;

    fn next(&mut self) -> Option<Captures> {
        loop {
            if self.pos > self.text.len() {
                return None;
            }
            let caps = self.re.captures_at(self.text, self.pos)?;
            let (a, b) = caps.whole();
            if a == b && self.last_end == Some(b) {
                // An empty match where the last one ended: one character on.
                match self.text[self.pos..].chars().next() {
                    Some(c) => self.pos += c.len_utf8(),
                    None => self.pos = self.text.len() + 1,
                }
                continue;
            }
            self.pos = b;
            self.last_end = Some(b);
            return Some(caps);
        }
    }
}

#[cfg(test)]
mod tests;
