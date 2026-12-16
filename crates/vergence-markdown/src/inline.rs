//! A paragraph's text read for inlines (the spec's appendix "Phase 2:
//! inline structure"): code spans, links and images, autolinks, raw HTML,
//! character references, and emphasis by the delimiter stack.
//!
//! The nodes are kept in an arena with links to their neighbors, as the
//! process moves runs of them into emphasis and links; the result is the
//! crate's plain tree.

use std::collections::HashMap;

use crate::block::Refs;
use crate::scan::{self, HtmlMemo, is_punct, is_ws, link_dest, link_label, link_title, normalize_label, spnl};
use crate::{Inline, MAX_INLINE_DEPTH, autolink, entity};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum T {
    Root,
    Text,
    Code,
    Emph,
    Strong,
    Strike,
    Link,
    Image,
    Html,
    Soft,
    Hard,
}

#[derive(Debug)]
struct N {
    t: T,
    text: String,
    dest: String,
    title: String,
    parent: Option<usize>,
    prev: Option<usize>,
    next: Option<usize>,
    first: Option<usize>,
    last: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
struct Delim {
    cc: u8,
    num: usize,
    orig: usize,
    node: usize,
    prev: Option<usize>,
    next: Option<usize>,
    can_open: bool,
    can_close: bool,
}

#[derive(Debug, Clone, Copy)]
struct Bracket {
    node: usize,
    prev: Option<usize>,
    prev_delim: Option<usize>,
    /// Where its `[` is.
    index: usize,
    image: bool,
    active: bool,
    bracket_after: bool,
}

struct Ip<'a> {
    s: &'a str,
    b: &'a [u8],
    pos: usize,
    nodes: Vec<N>,
    delims: Vec<Delim>,
    delim_top: Option<usize>,
    brackets: Vec<Bracket>,
    bracket_top: Option<usize>,
    refs: &'a Refs,
    /// Where the last run of each length of backticks starts, once the rest
    /// of the text has been looked through (`ticks_scanned`): a closing run
    /// of a length not there, or only before, is not searched for again.
    ticks: HashMap<usize, usize>,
    ticks_scanned: bool,
    html: HtmlMemo,
    github: bool,
}

/// Inline text read; and whether a limit flattened some of it.
pub fn parse(s: &str, refs: &Refs, github: bool) -> (Vec<Inline>, bool) {
    let mut p = Ip {
        s,
        b: s.as_bytes(),
        pos: 0,
        nodes: vec![N::new(T::Root, String::new())],
        delims: Vec::new(),
        delim_top: None,
        brackets: Vec::new(),
        bracket_top: None,
        refs,
        ticks: HashMap::new(),
        ticks_scanned: false,
        html: HtmlMemo::default(),
        github,
    };
    while p.pos < p.b.len() {
        p.inline();
    }
    p.process_emphasis(None);
    let mut limited = false;
    let mut out = p.convert(0, 0, &mut limited);
    if github {
        autolink::linkify(&mut out, 0);
    }
    (out, limited)
}

impl N {
    fn new(t: T, text: String) -> N {
        N {
            t,
            text,
            dest: String::new(),
            title: String::new(),
            parent: None,
            prev: None,
            next: None,
            first: None,
            last: None,
        }
    }
}

impl Ip<'_> {
    fn add(&mut self, t: T, text: String) -> usize {
        self.nodes.push(N::new(t, text));
        self.nodes.len() - 1
    }

    fn unlink(&mut self, n: usize) {
        let (prev, next, parent) = (self.nodes[n].prev, self.nodes[n].next, self.nodes[n].parent);
        match prev {
            Some(p) => self.nodes[p].next = next,
            None => {
                if let Some(par) = parent {
                    self.nodes[par].first = next;
                }
            }
        }
        match next {
            Some(x) => self.nodes[x].prev = prev,
            None => {
                if let Some(par) = parent {
                    self.nodes[par].last = prev;
                }
            }
        }
        let n = &mut self.nodes[n];
        n.prev = None;
        n.next = None;
        n.parent = None;
    }

    fn append_to(&mut self, parent: usize, n: usize) {
        self.unlink(n);
        let last = self.nodes[parent].last;
        self.nodes[n].parent = Some(parent);
        self.nodes[n].prev = last;
        match last {
            Some(l) => self.nodes[l].next = Some(n),
            None => self.nodes[parent].first = Some(n),
        }
        self.nodes[parent].last = Some(n);
    }

    fn insert_after(&mut self, a: usize, n: usize) {
        self.unlink(n);
        let next = self.nodes[a].next;
        let parent = self.nodes[a].parent;
        self.nodes[n].next = next;
        self.nodes[n].prev = Some(a);
        self.nodes[n].parent = parent;
        self.nodes[a].next = Some(n);
        match next {
            Some(x) => self.nodes[x].prev = Some(n),
            None => {
                if let Some(par) = parent {
                    self.nodes[par].last = Some(n);
                }
            }
        }
    }

    fn append(&mut self, t: T, text: String) -> usize {
        let n = self.add(t, text);
        self.append_to(0, n);
        n
    }

    fn text(&mut self, s: &str) -> usize {
        self.append(T::Text, s.to_string())
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn inline(&mut self) {
        let c = self.b[self.pos];
        let done = match c {
            b'\n' => self.newline(),
            b'\\' => self.backslash(),
            b'`' => self.backticks(),
            b'~' if !self.github => false,
            b'*' | b'_' | b'~' => self.delim(c),
            b'[' => {
                let n = self.text("[");
                self.add_bracket(n, self.pos, false);
                self.pos += 1;
                true
            }
            b'!' => self.bang(),
            b']' => self.close_bracket(),
            b'<' => self.autolink() || self.html_tag(),
            b'&' => self.entity(),
            _ => self.string(),
        };
        if !done {
            // One character as text.
            let len = self.s[self.pos..].chars().next().map_or(1, char::len_utf8);
            let t = self.s[self.pos..self.pos + len].to_string();
            self.pos += len;
            self.append(T::Text, t);
        }
    }

    fn string(&mut self) -> bool {
        let start = self.pos;
        while self.pos < self.b.len()
            && !matches!(self.b[self.pos], b'\n' | b'\\' | b'`' | b'*' | b'_' | b'~' | b'[' | b']' | b'!' | b'<' | b'&')
        {
            self.pos += 1;
        }
        if self.pos == start {
            return false;
        }
        let t = self.s[start..self.pos].to_string();
        self.append(T::Text, t);
        true
    }

    fn newline(&mut self) -> bool {
        self.pos += 1;
        let mut hard = false;
        if let Some(l) = self.nodes[0].last
            && self.nodes[l].t == T::Text
            && self.nodes[l].text.ends_with(' ')
        {
            let t = &mut self.nodes[l].text;
            hard = t.ends_with("  ");
            let keep = t.trim_end_matches(' ').len();
            t.truncate(keep);
        }
        self.append(if hard { T::Hard } else { T::Soft }, String::new());
        while self.peek() == Some(b' ') {
            self.pos += 1;
        }
        true
    }

    fn backslash(&mut self) -> bool {
        self.pos += 1;
        match self.peek() {
            Some(b'\n') => {
                self.pos += 1;
                self.append(T::Hard, String::new());
                while self.peek() == Some(b' ') {
                    self.pos += 1;
                }
            }
            Some(c) if scan::escapable(c) => {
                self.pos += 1;
                self.append(T::Text, (c as char).to_string());
            }
            _ => {
                self.text("\\");
            }
        }
        true
    }

    /// The end of the next run of exactly `n` backticks from `from`.
    fn closing_ticks(&mut self, from: usize, n: usize) -> Option<usize> {
        if self.ticks_scanned && self.ticks.get(&n).is_none_or(|at| *at < from) {
            return None;
        }
        let mut i = from;
        loop {
            while i < self.b.len() && self.b[i] != b'`' {
                i += 1;
            }
            if i >= self.b.len() {
                self.ticks_scanned = true;
                return None;
            }
            let start = i;
            while i < self.b.len() && self.b[i] == b'`' {
                i += 1;
            }
            let run = i - start;
            self.ticks.insert(run, start);
            if run == n {
                return Some(i);
            }
        }
    }

    fn backticks(&mut self) -> bool {
        let start = self.pos;
        while self.peek() == Some(b'`') {
            self.pos += 1;
        }
        let n = self.pos - start;
        let after = self.pos;
        match self.closing_ticks(after, n) {
            Some(end) => {
                let inner = self.s[after..end - n].replace('\n', " ");
                let b = inner.as_bytes();
                let code = if b.len() >= 2 && b[0] == b' ' && b[b.len() - 1] == b' ' && b.iter().any(|c| *c != b' ') {
                    inner[1..inner.len() - 1].to_string()
                } else {
                    inner
                };
                self.pos = end;
                self.append(T::Code, code);
            }
            None => {
                let t = self.s[start..after].to_string();
                self.append(T::Text, t);
            }
        }
        true
    }

    fn char_before(&self, at: usize) -> char {
        if at == 0 { '\n' } else { self.s[..at].chars().next_back().unwrap_or('\n') }
    }

    fn delim(&mut self, cc: u8) -> bool {
        let start = self.pos;
        let mut n = 0;
        while self.b.get(start + n) == Some(&cc) {
            n += 1;
        }
        let before = self.char_before(start);
        let after = self.s[start + n..].chars().next().unwrap_or('\n');
        let (aw, ap, bw, bp) = (is_ws(after), is_punct(after), is_ws(before), is_punct(before));
        let left = !aw && (!ap || bw || bp);
        let right = !bw && (!bp || aw || ap);
        let (can_open, can_close) =
            if cc == b'_' { (left && (!right || bp), right && (!left || ap)) } else { (left, right) };
        self.pos = start + n;
        let node = self.text(&self.s[start..start + n]);
        // Strikethrough takes one or two tildes; more are text.
        if cc == b'~' && n > 2 {
            return true;
        }
        if can_open || can_close {
            let d = Delim { cc, num: n, orig: n, node, prev: self.delim_top, next: None, can_open, can_close };
            self.delims.push(d);
            let id = self.delims.len() - 1;
            if let Some(t) = self.delim_top {
                self.delims[t].next = Some(id);
            }
            self.delim_top = Some(id);
        }
        true
    }

    fn remove_delim(&mut self, d: usize) {
        let Delim { prev, next, .. } = self.delims[d];
        if let Some(p) = prev {
            self.delims[p].next = next;
        }
        match next {
            Some(x) => self.delims[x].prev = prev,
            None => self.delim_top = prev,
        }
    }

    fn add_bracket(&mut self, node: usize, index: usize, image: bool) {
        if let Some(t) = self.bracket_top {
            self.brackets[t].bracket_after = true;
        }
        self.brackets.push(Bracket {
            node,
            prev: self.bracket_top,
            prev_delim: self.delim_top,
            index,
            image,
            active: true,
            bracket_after: false,
        });
        self.bracket_top = Some(self.brackets.len() - 1);
    }

    fn remove_bracket(&mut self) {
        if let Some(t) = self.bracket_top {
            self.bracket_top = self.brackets[t].prev;
        }
    }

    fn bang(&mut self) -> bool {
        let start = self.pos;
        self.pos += 1;
        if self.peek() == Some(b'[') {
            self.pos += 1;
            let n = self.text("![");
            self.add_bracket(n, start + 1, true);
        } else {
            self.text("!");
        }
        true
    }

    fn close_bracket(&mut self) -> bool {
        self.pos += 1;
        let start = self.pos;
        let Some(op) = self.bracket_top else {
            self.text("]");
            return true;
        };
        let opener = self.brackets[op];
        if !opener.active {
            self.text("]");
            self.remove_bracket();
            return true;
        }
        let mut found: Option<(String, String)> = None;
        // An inline link: (destination "title").
        if self.peek() == Some(b'(') {
            let i = spnl(self.b, self.pos + 1);
            if let Some((dest, j)) = link_dest(self.s, i) {
                let k = spnl(self.b, j);
                let mut title = String::new();
                let mut end = k;
                if k > j
                    && let Some((t, e)) = link_title(self.s, k)
                {
                    title = t;
                    end = spnl(self.b, e);
                }
                if self.b.get(end) == Some(&b')') {
                    self.pos = end + 1;
                    found = Some((dest, title));
                }
            }
        }
        if found.is_none() {
            // A reference: full [text][label], collapsed [text][], shortcut [text].
            let before = self.pos;
            let label_end = link_label(self.b, before);
            let label = match label_end {
                Some(e) if e - before > 2 => Some(self.s[before..e].to_string()),
                _ if !opener.bracket_after => Some(self.s[opener.index..start].to_string()),
                _ => None,
            };
            let empty = self.b.get(before) == Some(&b'[') && self.b.get(before + 1) == Some(&b']');
            if let Some(l) = label
                && let Some((d, t)) = self.refs.get(&normalize_label(&l))
            {
                found = Some((d.clone(), t.clone()));
                self.pos = match label_end {
                    Some(e) if e - before > 2 => e,
                    _ if empty => before + 2,
                    _ => before,
                };
            }
        }
        let Some((dest, title)) = found else {
            self.remove_bracket();
            self.pos = start;
            self.text("]");
            return true;
        };
        let t = if opener.image { T::Image } else { T::Link };
        let link = self.add(t, String::new());
        self.nodes[link].dest = dest;
        self.nodes[link].title = title;
        let mut tmp = self.nodes[opener.node].next;
        while let Some(x) = tmp {
            tmp = self.nodes[x].next;
            self.append_to(link, x);
        }
        self.append_to(0, link);
        self.process_emphasis(opener.prev_delim);
        self.remove_bracket();
        self.unlink(opener.node);
        // No link inside a link: the openers before this one are spent.
        if !opener.image {
            let mut o = self.bracket_top;
            while let Some(b) = o {
                if !self.brackets[b].image {
                    self.brackets[b].active = false;
                }
                o = self.brackets[b].prev;
            }
        }
        true
    }

    fn autolink(&mut self) -> bool {
        let b = &self.b[self.pos..];
        // <scheme:...>
        if b.len() > 3 && b[1].is_ascii_alphabetic() {
            let mut i = 2;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'+' | b'.' | b'-')) {
                i += 1;
            }
            if (3..=33).contains(&i) && b.get(i) == Some(&b':') {
                let mut j = i + 1;
                while j < b.len() && b[j] > b' ' && b[j] != b'<' && b[j] != b'>' {
                    j += 1;
                }
                if b.get(j) == Some(&b'>') {
                    let uri = self.s[self.pos + 1..self.pos + j].to_string();
                    let l = self.append(T::Link, String::new());
                    self.nodes[l].dest = scan::normalize_uri(&uri);
                    let t = self.add(T::Text, uri);
                    self.append_to(l, t);
                    self.pos += j + 1;
                    return true;
                }
            }
        }
        // <user@example.com>
        let mut i = 1;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b[i])) {
            i += 1;
        }
        if i > 1 && b.get(i) == Some(&b'@') {
            let mut j = i + 1;
            loop {
                let seg = j;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-') && j - seg < 63 {
                    j += 1;
                }
                if j == seg || b[seg] == b'-' || b[j - 1] == b'-' {
                    return false;
                }
                match b.get(j) {
                    Some(b'.') => j += 1,
                    Some(b'>') => break,
                    _ => return false,
                }
            }
            let addr = self.s[self.pos + 1..self.pos + j].to_string();
            let l = self.append(T::Link, String::new());
            self.nodes[l].dest = format!("mailto:{}", scan::normalize_uri(&addr));
            let t = self.add(T::Text, addr);
            self.append_to(l, t);
            self.pos += j + 1;
            return true;
        }
        false
    }

    fn html_tag(&mut self) -> bool {
        match scan::html_tag(self.b, self.pos, &mut self.html) {
            Some(end) => {
                let t = self.s[self.pos..end].to_string();
                self.pos = end;
                self.append(T::Html, t);
                true
            }
            None => false,
        }
    }

    fn entity(&mut self) -> bool {
        match entity::at(&self.s[self.pos..]) {
            Some((t, n)) => {
                self.pos += n;
                self.append(T::Text, t);
                true
            }
            None => false,
        }
    }

    fn process_emphasis(&mut self, bottom: Option<usize>) {
        // Where a search for an opener stopped, by closer: character,
        // whether it can open too, and its length modulo 3 (strikethrough:
        // its length).
        let mut floor: [[Option<usize>; 6]; 3] = [[bottom; 6]; 3];
        let slot = |d: &Delim| -> (usize, usize) {
            match d.cc {
                b'*' => (0, d.can_open as usize * 3 + d.orig % 3),
                b'_' => (1, d.can_open as usize * 3 + d.orig % 3),
                _ => (2, d.orig.min(5)),
            }
        };
        // The first delimiter above the bottom.
        let mut closer = self.delim_top;
        while let Some(c) = closer {
            if self.delims[c].prev == bottom {
                break;
            }
            closer = self.delims[c].prev;
        }
        while let Some(c) = closer {
            let cd = self.delims[c];
            if !cd.can_close {
                closer = cd.next;
                continue;
            }
            let (a, s) = slot(&cd);
            let mut opener = cd.prev;
            let mut found = false;
            while let Some(o) = opener {
                if Some(o) == bottom || Some(o) == floor[a][s] {
                    break;
                }
                let od = self.delims[o];
                let odd = (cd.can_open || od.can_close)
                    && !cd.orig.is_multiple_of(3)
                    && (od.orig + cd.orig).is_multiple_of(3);
                let fits = if cd.cc == b'~' { od.num == cd.num } else { !odd };
                if od.cc == cd.cc && od.can_open && fits {
                    found = true;
                    break;
                }
                opener = od.prev;
            }
            if let (true, Some(o)) = (found, opener) {
                let od = self.delims[o];
                let use_n = if cd.cc == b'~' {
                    cd.num
                } else if cd.num >= 2 && od.num >= 2 {
                    2
                } else {
                    1
                };
                self.delims[o].num -= use_n;
                self.delims[c].num -= use_n;
                let (on, cn) = (od.node, cd.node);
                let ol = self.nodes[on].text.len() - use_n;
                self.nodes[on].text.truncate(ol);
                let cl = self.nodes[cn].text.len() - use_n;
                self.nodes[cn].text.truncate(cl);
                let t = match (cd.cc, use_n) {
                    (b'~', _) => T::Strike,
                    (_, 1) => T::Emph,
                    _ => T::Strong,
                };
                let e = self.add(t, String::new());
                let mut tmp = self.nodes[on].next;
                while let Some(x) = tmp {
                    if x == cn {
                        break;
                    }
                    tmp = self.nodes[x].next;
                    self.append_to(e, x);
                }
                self.insert_after(on, e);
                // The delimiters between them are spent.
                if self.delims[c].prev != Some(o) {
                    self.delims[o].next = Some(c);
                    self.delims[c].prev = Some(o);
                }
                if self.delims[o].num == 0 {
                    self.unlink(on);
                    self.remove_delim(o);
                }
                if self.delims[c].num == 0 {
                    self.unlink(cn);
                    let next = self.delims[c].next;
                    self.remove_delim(c);
                    closer = next;
                }
            } else {
                closer = cd.next;
                floor[a][s] = cd.prev;
                if !cd.can_open {
                    self.remove_delim(c);
                }
            }
        }
        while let Some(t) = self.delim_top {
            if Some(t) == bottom {
                break;
            }
            self.remove_delim(t);
        }
    }

    /// The arena's tree as the crate's, at most MAX_INLINE_DEPTH deep.
    fn convert(&self, n: usize, depth: usize, limited: &mut bool) -> Vec<Inline> {
        let mut out: Vec<Inline> = Vec::new();
        let mut c = self.nodes[n].first;
        while let Some(x) = c {
            let node = &self.nodes[x];
            c = node.next;
            let deep =
                matches!(node.t, T::Emph | T::Strong | T::Strike | T::Link | T::Image) && depth + 1 >= MAX_INLINE_DEPTH;
            if deep {
                *limited = true;
                push_text(&mut out, &self.plain(x));
                continue;
            }
            let kids = |l: &mut bool| self.convert(x, depth + 1, l);
            match node.t {
                T::Root => {}
                T::Text => push_text(&mut out, &node.text),
                T::Code => out.push(Inline::Code(node.text.clone())),
                T::Html => out.push(Inline::Html(node.text.clone())),
                T::Soft => out.push(Inline::SoftBreak),
                T::Hard => out.push(Inline::HardBreak),
                T::Emph => out.push(Inline::Emph(kids(limited))),
                T::Strong => out.push(Inline::Strong(kids(limited))),
                T::Strike => out.push(Inline::Strike(kids(limited))),
                T::Link => out.push(Inline::Link {
                    dest: node.dest.clone(),
                    title: node.title.clone(),
                    content: kids(limited),
                }),
                T::Image => {
                    out.push(Inline::Image { dest: node.dest.clone(), title: node.title.clone(), alt: kids(limited) })
                }
            }
        }
        out
    }

    /// A subtree's words, walked without recursion (it may be deep).
    fn plain(&self, n: usize) -> String {
        let mut out = String::new();
        let mut stack = vec![n];
        while let Some(x) = stack.pop() {
            let node = &self.nodes[x];
            match node.t {
                T::Text | T::Code | T::Html => out.push_str(&node.text),
                T::Soft | T::Hard => out.push(' '),
                _ => {}
            }
            // Children pushed last first, so the first comes off first.
            let mut kids = Vec::new();
            let mut c = node.first;
            while let Some(k) = c {
                kids.push(k);
                c = self.nodes[k].next;
            }
            stack.extend(kids.into_iter().rev());
        }
        out
    }
}

fn push_text(out: &mut Vec<Inline>, t: &str) {
    if t.is_empty() {
        return;
    }
    if let Some(Inline::Text(last)) = out.last_mut() {
        last.push_str(t);
    } else {
        out.push(Inline::Text(t.to_string()));
    }
}
