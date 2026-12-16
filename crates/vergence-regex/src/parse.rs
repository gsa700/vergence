//! The pattern read into a tree ([`Node`]), or an [`Error`] that says what
//! is wrong and where, in words a person who types a pattern can act on.

use crate::{DEPTH_MOST, PATTERN_MOST, REPEAT_MOST};

/// What is wrong with a pattern: the words, and the character (counted from
/// 0) it was found at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    pub at: usize,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    LineStart,
    LineEnd,
    WordEdge,
    NotWordEdge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Perl {
    Digit,
    Word,
    Space,
}

impl Perl {
    pub(crate) fn has(self, c: char) -> bool {
        match self {
            Perl::Digit => c.is_ascii_digit(),
            Perl::Word => is_word(c),
            Perl::Space => c.is_whitespace(),
        }
    }
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Range(char, char),
    /// `\d`, `\w`, `\s`; true for their capitals (what they are not).
    Perl(Perl, bool),
}

/// `[...]`, or `\d` and the like on their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Class {
    pub(crate) items: Vec<Item>,
    pub(crate) negated: bool,
}

impl Class {
    /// Whether `c` is in the class as written (before negation and case).
    pub(crate) fn has_raw(&self, c: char) -> bool {
        self.items.iter().any(|i| match *i {
            Item::Range(a, b) => a <= c && c <= b,
            Item::Perl(p, not) => p.has(c) != not,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Empty,
    Char(char),
    /// `.`: any character but a line break.
    Any,
    Class(Class),
    Look(Look),
    /// A group, and its number if it captures.
    Group(Box<Node>, Option<usize>),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
}

pub(crate) struct Parsed {
    pub(crate) node: Node,
    /// Groups with group 0.
    pub(crate) groups: usize,
    pub(crate) names: Vec<(String, usize)>,
    pub(crate) line_break: bool,
}

pub(crate) fn parse(pattern: &str) -> Result<Parsed, Error> {
    let chars: Vec<char> = pattern.chars().collect();
    if chars.len() > PATTERN_MOST {
        return Err(Error {
            message: format!("The pattern is too long (the most is {PATTERN_MOST} characters)"),
            at: 0,
        });
    }
    let mut p = Parser { chars, i: 0, groups: 1, names: Vec::new(), depth: 0, line_break: false };
    let node = p.alt()?;
    if p.i < p.chars.len() {
        // alt() stops early only at a ) it was not inside.
        return Err(p.error("A ) has no ( before it", p.i));
    }
    Ok(Parsed { node, groups: p.groups, names: p.names, line_break: p.line_break })
}

struct Parser {
    chars: Vec<char>,
    i: usize,
    groups: usize,
    names: Vec<(String, usize)>,
    depth: usize,
    line_break: bool,
}

impl Parser {
    fn error(&self, message: impl Into<String>, at: usize) -> Error {
        Error { message: message.into(), at }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn peek_at(&self, k: usize) -> Option<char> {
        self.chars.get(self.i + k).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn alt(&mut self) -> Result<Node, Error> {
        let mut branches = vec![self.concat()?];
        while self.eat('|') {
            branches.push(self.concat()?);
        }
        Ok(if branches.len() == 1 { branches.pop().unwrap_or(Node::Empty) } else { Node::Alt(branches) })
    }

    fn concat(&mut self) -> Result<Node, Error> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            items.push(self.repeat(atom)?);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap_or(Node::Empty),
            _ => Node::Concat(items),
        })
    }

    fn atom(&mut self) -> Result<Node, Error> {
        let at = self.i;
        let Some(c) = self.peek() else { return Ok(Node::Empty) };
        self.i += 1;
        Ok(match c {
            '(' => return self.group(at),
            '[' => Node::Class(self.class(at)?),
            '.' => Node::Any,
            '^' => Node::Look(Look::LineStart),
            '$' => Node::Look(Look::LineEnd),
            '\\' => self.escape(at, false)?,
            '*' | '+' | '?' => return Err(self.error(format!("Nothing before {c} to repeat"), at)),
            '{' if self.counted_at(self.i) => return Err(self.error("Nothing before { to repeat", at)),
            c => Node::Char(c),
        })
    }

    fn group(&mut self, at: usize) -> Result<Node, Error> {
        if self.depth >= DEPTH_MOST {
            return Err(self.error(format!("Groups nest too deep (the most is {DEPTH_MOST})"), at));
        }
        let mut index = None;
        if self.eat('?') {
            let named = (self.peek() == Some('<') && !matches!(self.peek_at(1), Some('=' | '!')))
                || (self.peek() == Some('P') && self.peek_at(1) == Some('<'));
            if self.eat(':') {
            } else if named {
                if self.peek() == Some('P') {
                    self.i += 1;
                }
                self.i += 1;
                let start = self.i;
                while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    self.i += 1;
                }
                let name: String = self.chars[start..self.i].iter().collect();
                if !self.eat('>') || name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
                    return Err(self.error("A group's name is letters, digits and _, in < >: (?<name>...)", at));
                }
                if self.names.iter().any(|(n, _)| *n == name) {
                    return Err(self.error(format!("Two groups are named {name}"), at));
                }
                self.names.push((name, self.groups));
                index = Some(self.groups);
                self.groups += 1;
            } else if matches!(self.peek(), Some('=' | '!' | '<')) {
                return Err(self.error("Lookahead and lookbehind (?= (?! (?<= (?<! are not supported", at));
            } else {
                return Err(self.error("After (? comes : or a name in < >", at));
            }
        } else {
            index = Some(self.groups);
            self.groups += 1;
        }
        self.depth += 1;
        let inner = self.alt()?;
        self.depth -= 1;
        if !self.eat(')') {
            return Err(self.error("A group is not closed: add )", at));
        }
        Ok(Node::Group(Box::new(inner), index))
    }

    /// Whether a counted repetition's inside (`2}`, `2,}`, `2,5}`) starts at `k`,
    /// just after a `{`; anything else with a `{` is the character itself.
    fn counted_at(&self, mut k: usize) -> bool {
        let digits = |k: &mut usize| {
            let s = *k;
            while self.chars.get(*k).is_some_and(|c| c.is_ascii_digit()) {
                *k += 1;
            }
            *k > s
        };
        if !digits(&mut k) {
            return false;
        }
        if self.chars.get(k) == Some(&',') {
            k += 1;
            digits(&mut k);
        }
        self.chars.get(k) == Some(&'}')
    }

    fn count(&mut self, at: usize) -> Result<u32, Error> {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        let s: String = self.chars[start..self.i].iter().collect();
        match s.parse::<u32>() {
            Ok(n) if n <= REPEAT_MOST => Ok(n),
            _ => Err(self.error(format!("A count can be at most {REPEAT_MOST}"), at)),
        }
    }

    fn quantifier_here(&self) -> bool {
        match self.peek() {
            Some('*' | '+' | '?') => true,
            Some('{') => self.counted_at(self.i + 1),
            _ => false,
        }
    }

    fn repeat(&mut self, atom: Node) -> Result<Node, Error> {
        let at = self.i;
        if !self.quantifier_here() {
            return Ok(atom);
        }
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            _ => {
                self.i += 1;
                let min = self.count(at)?;
                let max = if self.eat(',') {
                    if self.peek() == Some('}') { None } else { Some(self.count(at)?) }
                } else {
                    Some(min)
                };
                if max.is_some_and(|m| m < min) {
                    return Err(self.error("In {n,m}, m is less than n", at));
                }
                (min, max)
            }
        };
        // The *, +, ? or the } (counted_at saw it).
        self.i += 1;
        let greedy = !self.eat('?');
        if self.quantifier_here() {
            return Err(self.error("A repetition is repeated: put the first in a group ( )", self.i));
        }
        Ok(Node::Repeat { node: Box::new(atom), min, max, greedy })
    }

    /// After a backslash: a character, a class (`\d`), or an assertion (`\b`,
    /// outside brackets).
    fn escape(&mut self, at: usize, in_class: bool) -> Result<Node, Error> {
        let Some(c) = self.peek() else {
            return Err(self.error("A \\ at the end escapes nothing (\\\\ is a backslash)", at));
        };
        self.i += 1;
        let perl = |p, not| Node::Class(Class { items: vec![Item::Perl(p, not)], negated: false });
        Ok(match c {
            'd' => perl(Perl::Digit, false),
            'D' => perl(Perl::Digit, true),
            'w' => perl(Perl::Word, false),
            'W' => perl(Perl::Word, true),
            's' => perl(Perl::Space, false),
            'S' => perl(Perl::Space, true),
            'b' if !in_class => Node::Look(Look::WordEdge),
            'B' if !in_class => Node::Look(Look::NotWordEdge),
            'b' | 'B' => return Err(self.error(format!("\\{c} means nothing inside [ ]"), at)),
            't' => Node::Char('\t'),
            'n' | 'r' => {
                self.line_break = true;
                Node::Char(if c == 'n' { '\n' } else { '\r' })
            }
            'f' => Node::Char('\u{c}'),
            'v' => Node::Char('\u{b}'),
            '0' => Node::Char('\0'),
            '1'..='9' => return Err(self.error(format!("Back-references like \\{c} are not supported"), at)),
            'u' | 'x' => Node::Char(self.code_point(at, c)?),
            c if c.is_ascii_alphanumeric() => return Err(self.error(format!("\\{c} is not an escape"), at)),
            c => Node::Char(c),
        })
    }

    /// A character by its number: in braces after u or x (any length up to
    /// six), or four hexadecimal digits after u, two after x.
    fn code_point(&mut self, at: usize, kind: char) -> Result<char, Error> {
        let digits: String = if self.eat('{') {
            let start = self.i;
            while self.peek().is_some_and(|c| c != '}') {
                self.i += 1;
            }
            let s = self.chars[start..self.i].iter().collect();
            if !self.eat('}') {
                return Err(self.error(format!("\\{kind}{{ is not closed: add }}"), at));
            }
            s
        } else {
            let n = if kind == 'u' { 4 } else { 2 };
            let end = (self.i + n).min(self.chars.len());
            let s: String = self.chars[self.i..end].iter().collect();
            self.i = end;
            s
        };
        u32::from_str_radix(&digits, 16)
            .ok()
            .filter(|_| !digits.is_empty() && digits.len() <= 6)
            .and_then(char::from_u32)
            .ok_or_else(|| self.error(format!("\\{kind} needs a character's number in hexadecimal"), at))
    }

    fn class(&mut self, at: usize) -> Result<Class, Error> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        if self.peek() == Some(']') {
            return Err(self.error("Empty brackets [] match nothing", at));
        }
        loop {
            let Some(c) = self.peek() else {
                return Err(self.error("A [ is not closed: add ]", at));
            };
            if c == ']' {
                self.i += 1;
                break;
            }
            let lo_at = self.i;
            let lo = self.class_char(at)?;
            let range = self.peek() == Some('-') && self.peek_at(1).is_some_and(|c| c != ']');
            match (lo, range) {
                (Node::Char(a), true) => {
                    self.i += 1;
                    let Node::Char(b) = self.class_char(at)? else {
                        return Err(self.error("A range ends with a character, not \\d, \\w or \\s", lo_at));
                    };
                    if a > b {
                        return Err(self.error(format!("The range {a}-{b} is backwards"), lo_at));
                    }
                    items.push(Item::Range(a, b));
                }
                (Node::Char(a), false) => items.push(Item::Range(a, a)),
                (Node::Class(k), false) => items.extend(k.items),
                _ => return Err(self.error("A range starts with a character, not \\d, \\w or \\s", lo_at)),
            }
        }
        Ok(Class { items, negated })
    }

    fn class_char(&mut self, open: usize) -> Result<Node, Error> {
        let at = self.i;
        let c = self.peek().ok_or_else(|| self.error("A [ is not closed: add ]", open))?;
        self.i += 1;
        if c == '\\' {
            // Inside brackets an escape is a character or a class (escape()
            // refuses \\b there).
            return self.escape(at, true);
        }
        Ok(Node::Char(c))
    }
}
