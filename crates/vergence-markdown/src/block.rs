//! Blocks, line by line (the spec's appendix "A parsing strategy"): each
//! line first continues the open blocks it can (a quote's `>`, a list item's
//! indentation), then may start new ones, then what is left is text for the
//! deepest open block. A paragraph's text is read for inlines only when the
//! whole document is in, since a link's definition may come after it.

use std::collections::HashMap;

use crate::scan::{self, link_dest, link_label, link_title, normalize_label, spnl};
use crate::{Align, Block, BlockKind, Document, Inline, Item, Lines, MAX_DEPTH, MAX_FILLED_CELLS, Options, inline};

/// Link references: label (normalized) to destination and title.
pub type Refs = HashMap<String, (String, String)>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum K {
    Document,
    Quote,
    List,
    Item,
    Paragraph,
    Heading,
    Rule,
    Code,
    Html,
    Table,
}

impl K {
    fn can_contain(self, k: K) -> bool {
        match self {
            K::Document | K::Quote | K::Item => k != K::Item,
            K::List => k == K::Item,
            _ => false,
        }
    }

    fn accepts_lines(self) -> bool {
        matches!(self, K::Paragraph | K::Code | K::Html)
    }
}

#[derive(Clone, Copy, Default, Debug)]
struct ListData {
    ordered: bool,
    bullet: u8,
    start: u32,
    delim: u8,
    padding: usize,
    marker_offset: usize,
    tight: bool,
}

#[derive(Debug)]
struct Node {
    k: K,
    parent: usize,
    children: Vec<usize>,
    open: bool,
    /// Source lines, from 1 while parsing.
    first: usize,
    last: usize,
    content: String,
    list: ListData,
    fenced: bool,
    fence_char: u8,
    fence_len: usize,
    fence_offset: usize,
    html_type: u8,
    level: u8,
    align: Vec<Align>,
    rows: Vec<Vec<String>>,
    depth: usize,
}

enum Cont {
    Matched,
    No,
    /// The line is used up (a fence closed).
    Done,
}

#[derive(PartialEq)]
enum Start {
    None,
    Container,
    Leaf,
}

struct Parser {
    nodes: Vec<Node>,
    tip: usize,
    oldtip: usize,
    last_matched: usize,
    line: String,
    line_no: usize,
    offset: usize,
    column: usize,
    next_nonspace: usize,
    next_nonspace_column: usize,
    indent: usize,
    indented: bool,
    blank: bool,
    partially_consumed_tab: bool,
    all_closed: bool,
    refs: Refs,
    limited: bool,
    /// Cells missing from the table rows read so far (MAX_FILLED_CELLS).
    filled: usize,
    github: bool,
}

/// A Markdown text's lines: split at \n, \r\n or \r; a final line break ends
/// the last line rather than starting another.
fn lines(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\n' || b[i] == b'\r' {
            out.push(&text[start..i]);
            if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    if start < b.len() {
        out.push(&text[start..]);
    }
    out
}

pub fn parse(text: &str, options: Options) -> Document {
    let mut p = Parser {
        nodes: vec![Node::new(K::Document, 0, 1, 0)],
        tip: 0,
        oldtip: 0,
        last_matched: 0,
        line: String::new(),
        line_no: 0,
        offset: 0,
        column: 0,
        next_nonspace: 0,
        next_nonspace_column: 0,
        indent: 0,
        indented: false,
        blank: false,
        partially_consumed_tab: false,
        all_closed: true,
        refs: Refs::new(),
        limited: false,
        filled: 0,
        github: options.github,
    };
    let all = lines(text);
    for l in &all {
        p.incorporate(l);
    }
    let end = all.len();
    while p.tip != 0 || p.nodes[0].open {
        let t = p.tip;
        p.finalize(t, end);
        if t == 0 {
            break;
        }
    }
    let mut limited = p.limited;
    let blocks = p.blocks(0, &mut limited);
    Document { blocks, limited }
}

impl Node {
    fn new(k: K, parent: usize, line: usize, depth: usize) -> Node {
        Node {
            k,
            parent,
            children: Vec::new(),
            open: true,
            first: line,
            last: line,
            content: String::new(),
            list: ListData::default(),
            fenced: false,
            fence_char: 0,
            fence_len: 0,
            fence_offset: 0,
            html_type: 0,
            level: 0,
            align: Vec::new(),
            rows: Vec::new(),
            depth,
        }
    }
}

fn is_space_or_tab(b: Option<u8>) -> bool {
    matches!(b, Some(b' ' | b'\t'))
}

/// Strips the trailing run of lines holding only spaces (with their breaks).
fn strip_blank_tail(s: &str) -> &str {
    let b = s.as_bytes();
    let mut j = b.len();
    loop {
        let mut k = j;
        while k > 0 && b[k - 1] == b' ' {
            k -= 1;
        }
        if k > 0 && b[k - 1] == b'\n' {
            j = k - 1;
        } else {
            break;
        }
    }
    &s[..j]
}

impl Parser {
    fn peek(&self, i: usize) -> Option<u8> {
        self.line.as_bytes().get(i).copied()
    }

    fn find_next_nonspace(&mut self) {
        let b = self.line.as_bytes();
        let mut i = self.offset;
        let mut cols = self.column;
        while i < b.len() {
            match b[i] {
                b' ' => {
                    i += 1;
                    cols += 1;
                }
                b'\t' => {
                    i += 1;
                    cols += 4 - cols % 4;
                }
                _ => break,
            }
        }
        self.blank = i >= b.len();
        self.next_nonspace = i;
        self.next_nonspace_column = cols;
        self.indent = cols - self.column;
        self.indented = self.indent >= 4;
    }

    fn advance_next_nonspace(&mut self) {
        self.offset = self.next_nonspace;
        self.column = self.next_nonspace_column;
        self.partially_consumed_tab = false;
    }

    fn advance_offset(&mut self, mut count: usize, columns: bool) {
        let b = self.line.as_bytes();
        while count > 0 && self.offset < b.len() {
            if b[self.offset] == b'\t' {
                let to_tab = 4 - self.column % 4;
                if columns {
                    self.partially_consumed_tab = to_tab > count;
                    let n = to_tab.min(count);
                    self.column += n;
                    if !self.partially_consumed_tab {
                        self.offset += 1;
                    }
                    count -= n;
                } else {
                    self.partially_consumed_tab = false;
                    self.column += to_tab;
                    self.offset += 1;
                    count -= 1;
                }
            } else {
                self.partially_consumed_tab = false;
                self.offset += 1;
                self.column += 1;
                count -= 1;
            }
        }
    }

    fn add_line(&mut self) {
        let tip = self.tip;
        if self.partially_consumed_tab {
            self.offset += 1;
            let to_tab = 4 - self.column % 4;
            for _ in 0..to_tab {
                self.nodes[tip].content.push(' ');
            }
        }
        let rest = self.line.get(self.offset..).unwrap_or("");
        self.nodes[tip].content.push_str(rest);
        self.nodes[tip].content.push('\n');
    }

    fn add_child(&mut self, k: K, _offset: usize) -> usize {
        while !self.nodes[self.tip].k.can_contain(k) {
            let t = self.tip;
            self.finalize(t, self.line_no - 1);
        }
        let parent = self.tip;
        let depth = self.nodes[parent].depth + 1;
        let id = self.nodes.len();
        self.nodes.push(Node::new(k, parent, self.line_no, depth));
        self.nodes[parent].children.push(id);
        self.tip = id;
        id
    }

    /// Takes `child` out of `parent`: looked for from the end, where it
    /// nearly always is, so that many taken out cost no walk each.
    fn remove_child(&mut self, parent: usize, child: usize) {
        let children = &mut self.nodes[parent].children;
        if let Some(at) = children.iter().rposition(|c| *c == child) {
            children.remove(at);
        }
    }

    fn close_unmatched(&mut self) {
        if !self.all_closed {
            while self.oldtip != self.last_matched {
                let parent = self.nodes[self.oldtip].parent;
                let t = self.oldtip;
                self.finalize(t, self.line_no - 1);
                self.oldtip = parent;
            }
            self.all_closed = true;
        }
    }

    fn finalize(&mut self, b: usize, line: usize) {
        let above = self.nodes[b].parent;
        self.nodes[b].open = false;
        self.nodes[b].last = line;
        match self.nodes[b].k {
            K::Paragraph => {
                let mut content = std::mem::take(&mut self.nodes[b].content);
                take_references(&mut content, &mut self.refs);
                if content.is_empty() {
                    // Only definitions: the paragraph is gone (and is no
                    // sibling for a list's looseness).
                    self.remove_child(above, b);
                }
                self.nodes[b].content = content;
            }
            K::Code => {
                let content = std::mem::take(&mut self.nodes[b].content);
                if self.nodes[b].fenced {
                    let (info, rest) = match content.find('\n') {
                        Some(n) => (&content[..n], &content[n + 1..]),
                        None => (content.as_str(), ""),
                    };
                    let info = scan::unescape(info.trim_matches([' ', '\t']));
                    self.nodes[b].rows = vec![vec![info]];
                    self.nodes[b].content = rest.to_string();
                } else {
                    let body = strip_blank_tail(&content);
                    let n = body.matches('\n').count() + 1;
                    self.nodes[b].last = self.nodes[b].first + n - 1;
                    self.nodes[b].content = format!("{body}\n");
                }
            }
            K::Html => {
                let content = std::mem::take(&mut self.nodes[b].content);
                self.nodes[b].content = strip_blank_tail(&content).to_string();
            }
            K::Item => {
                let last_child = self.nodes[b].children.last().copied();
                self.nodes[b].last = match last_child {
                    Some(c) => self.nodes[c].last,
                    None => self.nodes[b].first,
                };
            }
            K::List => {
                let items = self.nodes[b].children.clone();
                let mut tight = true;
                'items: for (n, &item) in items.iter().enumerate() {
                    if n + 1 < items.len() && self.ends_with_blank(item, items[n + 1]) {
                        tight = false;
                        break;
                    }
                    let subs = &self.nodes[item].children;
                    for (m, &sub) in subs.iter().enumerate() {
                        if m + 1 < subs.len() && self.ends_with_blank(sub, subs[m + 1]) {
                            tight = false;
                            break 'items;
                        }
                    }
                }
                self.nodes[b].list.tight = tight;
                if let Some(&c) = items.last() {
                    self.nodes[b].last = self.nodes[c].last;
                }
            }
            _ => {}
        }
        self.tip = above;
    }

    /// A blank line between a block and the one after it.
    fn ends_with_blank(&self, a: usize, next: usize) -> bool {
        self.nodes[a].last + 1 != self.nodes[next].first
    }

    fn cont(&mut self, c: usize) -> Cont {
        match self.nodes[c].k {
            K::Document | K::List => Cont::Matched,
            K::Quote => {
                if !self.indented && self.peek(self.next_nonspace) == Some(b'>') {
                    self.advance_next_nonspace();
                    self.advance_offset(1, false);
                    if is_space_or_tab(self.peek(self.offset)) {
                        self.advance_offset(1, true);
                    }
                    Cont::Matched
                } else {
                    Cont::No
                }
            }
            K::Item => {
                let l = self.nodes[c].list;
                if self.blank {
                    if self.nodes[c].children.is_empty() {
                        return Cont::No;
                    }
                    self.advance_next_nonspace();
                } else if self.indent >= l.marker_offset + l.padding {
                    self.advance_offset(l.marker_offset + l.padding, true);
                } else {
                    return Cont::No;
                }
                Cont::Matched
            }
            K::Heading | K::Rule => Cont::No,
            K::Code => {
                let n = &self.nodes[c];
                if n.fenced {
                    let (ch, len, off) = (n.fence_char, n.fence_len, n.fence_offset);
                    if self.indent <= 3 && self.peek(self.next_nonspace) == Some(ch) {
                        let rest = &self.line.as_bytes()[self.next_nonspace..];
                        let run = rest.iter().take_while(|b| **b == ch).count();
                        if run >= len && rest[run..].iter().all(|b| *b == b' ' || *b == b'\t') {
                            let line = self.line_no;
                            self.finalize(c, line);
                            return Cont::Done;
                        }
                    }
                    let mut i = off;
                    while i > 0 && is_space_or_tab(self.peek(self.offset)) {
                        self.advance_offset(1, true);
                        i -= 1;
                    }
                    Cont::Matched
                } else if self.indent >= 4 {
                    self.advance_offset(4, true);
                    Cont::Matched
                } else if self.blank {
                    self.advance_next_nonspace();
                    Cont::Matched
                } else {
                    Cont::No
                }
            }
            K::Html => {
                if self.blank && (self.nodes[c].html_type == 6 || self.nodes[c].html_type == 7) {
                    Cont::No
                } else {
                    Cont::Matched
                }
            }
            K::Paragraph | K::Table => {
                if self.blank {
                    Cont::No
                } else {
                    Cont::Matched
                }
            }
        }
    }

    fn incorporate(&mut self, ln: &str) {
        let mut container = 0;
        self.oldtip = self.tip;
        self.offset = 0;
        self.column = 0;
        self.blank = false;
        self.partially_consumed_tab = false;
        self.line_no += 1;
        self.line = if ln.contains('\0') { ln.replace('\0', "\u{fffd}") } else { ln.to_string() };

        let mut all_matched = true;
        while let Some(&last) = self.nodes[container].children.last() {
            if !self.nodes[last].open {
                break;
            }
            container = last;
            self.find_next_nonspace();
            match self.cont(container) {
                Cont::Matched => {}
                Cont::No => all_matched = false,
                Cont::Done => return,
            }
            if !all_matched {
                container = self.nodes[container].parent;
                break;
            }
        }
        self.all_closed = container == self.oldtip;
        self.last_matched = container;

        let mut matched_leaf = self.nodes[container].k != K::Paragraph && self.nodes[container].k.accepts_lines();
        while !matched_leaf {
            self.find_next_nonspace();
            let special = self.peek(self.next_nonspace).is_some_and(|b| b"#`~*+_=<>0123456789-|:".contains(&b));
            if !self.indented && !special {
                self.advance_next_nonspace();
                break;
            }
            match self.start(container) {
                Start::Container => container = self.tip,
                Start::Leaf => {
                    container = self.tip;
                    matched_leaf = true;
                }
                Start::None => {
                    self.advance_next_nonspace();
                    break;
                }
            }
        }

        if !self.all_closed && !self.blank && self.nodes[self.tip].k == K::Paragraph {
            // A lazy continuation line.
            self.add_line();
        } else {
            self.close_unmatched();
            let k = self.nodes[container].k;
            if k.accepts_lines() {
                self.add_line();
                let t = self.nodes[container].html_type;
                if k == K::Html
                    && (1..=5).contains(&t)
                    && html_block_closes(t, &self.line[self.offset.min(self.line.len())..])
                {
                    let line = self.line_no;
                    self.finalize(container, line);
                }
            } else if k == K::Table && !self.blank && self.offset < self.line.len() {
                let row = split_row(&self.line[self.offset.min(self.line.len())..]);
                let missing = self.nodes[container].align.len().saturating_sub(row.len());
                if self.filled + missing <= MAX_FILLED_CELLS {
                    self.filled += missing;
                    self.nodes[container].rows.push(row);
                } else {
                    self.limited = true;
                    self.finalize(container, self.line_no - 1);
                    let at = self.offset;
                    self.add_child(K::Paragraph, at);
                    self.advance_next_nonspace();
                    self.add_line();
                }
            } else if self.offset < self.line.len() && !self.blank {
                let at = self.offset;
                self.add_child(K::Paragraph, at);
                self.advance_next_nonspace();
                self.add_line();
            }
        }
    }

    /// Too deep to open another container: read as text instead.
    fn too_deep(&mut self, container: usize) -> bool {
        let deep = self.nodes[container].depth + 2 > MAX_DEPTH;
        if deep {
            self.limited = true;
        }
        deep
    }

    fn start(&mut self, container: usize) -> Start {
        let nn = self.next_nonspace;
        let first = self.peek(nn);
        let rest = self.line.as_bytes()[nn..].to_vec();
        let ck = self.nodes[container].k;

        // A block quote.
        if !self.indented && first == Some(b'>') && !self.too_deep(container) {
            self.advance_next_nonspace();
            self.advance_offset(1, false);
            if is_space_or_tab(self.peek(self.offset)) {
                self.advance_offset(1, true);
            }
            self.close_unmatched();
            self.add_child(K::Quote, nn);
            return Start::Container;
        }

        // An ATX heading.
        if !self.indented && first == Some(b'#') {
            let hashes = rest.iter().take_while(|b| **b == b'#').count();
            if hashes <= 6 && (rest.len() == hashes || rest[hashes] == b' ' || rest[hashes] == b'\t') {
                self.advance_next_nonspace();
                self.close_unmatched();
                let h = self.add_child(K::Heading, nn);
                self.nodes[h].level = hashes as u8;
                let text = String::from_utf8_lossy(&rest[hashes..]).into_owned();
                self.nodes[h].content = atx_text(&text).to_string();
                self.offset = self.line.len();
                return Start::Leaf;
            }
        }

        // A code fence.
        if !self.indented && matches!(first, Some(b'`' | b'~')) {
            let ch = first.unwrap_or(b'`');
            let run = rest.iter().take_while(|b| **b == ch).count();
            if run >= 3 && !(ch == b'`' && rest[run..].contains(&b'`')) {
                self.close_unmatched();
                let c = self.add_child(K::Code, nn);
                let indent = self.indent;
                let n = &mut self.nodes[c];
                n.fenced = true;
                n.fence_char = ch;
                n.fence_len = run;
                n.fence_offset = indent;
                self.advance_next_nonspace();
                self.advance_offset(run, false);
                return Start::Leaf;
            }
        }

        // An HTML block.
        if !self.indented && first == Some(b'<') {
            for t in 1..=7u8 {
                if html_block_starts(t, &rest)
                    && (t < 7
                        || (ck != K::Paragraph
                            && !(!self.all_closed && !self.blank && self.nodes[self.tip].k == K::Paragraph)))
                {
                    self.close_unmatched();
                    let at = self.offset;
                    let h = self.add_child(K::Html, at);
                    self.nodes[h].html_type = t;
                    return Start::Leaf;
                }
            }
        }

        // A setext heading's underline.
        if !self.indented && ck == K::Paragraph && matches!(first, Some(b'=' | b'-')) {
            let ch = first.unwrap_or(b'=');
            let run = rest.iter().take_while(|b| **b == ch).count();
            if rest[run..].iter().all(|b| *b == b' ' || *b == b'\t') {
                self.close_unmatched();
                let mut content = std::mem::take(&mut self.nodes[container].content);
                take_references(&mut content, &mut self.refs);
                if !content.is_empty() {
                    let n = &mut self.nodes[container];
                    n.k = K::Heading;
                    n.level = if ch == b'=' { 1 } else { 2 };
                    n.content = content;
                    let line = self.line_no;
                    self.finalize(container, line);
                    self.offset = self.line.len();
                    return Start::Leaf;
                }
                // Only definitions: no heading; the line is read on (as a
                // rule, or as the paragraph's text).
                self.nodes[container].content = content;
            }
        }

        // A thematic break.
        if !self.indented && matches!(first, Some(b'*' | b'_' | b'-')) {
            let ch = first.unwrap_or(b'*');
            let mut n = 0;
            let ok = rest.iter().all(|b| {
                if *b == ch {
                    n += 1;
                    true
                } else {
                    *b == b' ' || *b == b'\t'
                }
            });
            if ok && n >= 3 {
                self.close_unmatched();
                self.add_child(K::Rule, nn);
                self.offset = self.line.len();
                return Start::Leaf;
            }
        }

        // A list item.
        if (!self.indented || ck == K::List)
            && !self.too_deep(container)
            && let Some(data) = self.list_marker(container)
        {
            self.close_unmatched();
            let t = self.tip;
            let same = self.nodes[t].k == K::List && {
                let l = self.nodes[t].list;
                l.ordered == data.ordered && l.delim == data.delim && l.bullet == data.bullet
            };
            if !same {
                let l = self.add_child(K::List, nn);
                self.nodes[l].list = data;
            }
            let i = self.add_child(K::Item, nn);
            self.nodes[i].list = data;
            return Start::Container;
        }

        // Indented code.
        if self.indented && self.nodes[self.tip].k != K::Paragraph && !self.blank {
            self.advance_offset(4, true);
            self.close_unmatched();
            let at = self.offset;
            self.add_child(K::Code, at);
            return Start::Leaf;
        }

        // A table: a delimiter row under a paragraph whose last line has as
        // many cells.
        if self.github
            && !self.indented
            && ck == K::Paragraph
            && container == self.tip
            && let Some(align) = delimiter_row(&rest)
        {
            let content = &self.nodes[container].content;
            let body = content.strip_suffix('\n').unwrap_or(content);
            let before = body.rfind('\n').map_or(0, |n| n + 1);
            let head = split_row(&body[before..]);
            if head.len() == align.len() {
                let parent = self.nodes[container].parent;
                if before == 0 {
                    self.remove_child(parent, container);
                    self.nodes[container].open = false;
                    self.tip = parent;
                } else {
                    self.nodes[container].content.truncate(before);
                    let line = self.line_no - 2;
                    self.finalize(container, line);
                }
                self.oldtip = self.tip;
                self.last_matched = self.tip;
                let t = self.add_child(K::Table, nn);
                self.nodes[t].first = self.line_no - 1;
                self.nodes[t].align = align;
                self.nodes[t].rows = vec![head];
                self.offset = self.line.len();
                return Start::Leaf;
            }
        }
        Start::None
    }

    fn list_marker(&mut self, container: usize) -> Option<ListData> {
        if self.indent >= 4 {
            return None;
        }
        let nn = self.next_nonspace;
        let rest = &self.line.as_bytes()[nn..];
        let in_paragraph = self.nodes[container].k == K::Paragraph;
        let mut data = ListData { tight: true, marker_offset: self.indent, ..ListData::default() };
        let len = match rest.first()? {
            c @ (b'*' | b'+' | b'-') => {
                data.bullet = *c;
                1
            }
            b'0'..=b'9' => {
                let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
                if digits > 9 {
                    return None;
                }
                let d = *rest.get(digits)?;
                if d != b'.' && d != b')' {
                    return None;
                }
                let start: u32 = std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?;
                // Only a list starting at 1 may interrupt a paragraph.
                if in_paragraph && start != 1 {
                    return None;
                }
                data.ordered = true;
                data.start = start;
                data.delim = d;
                digits + 1
            }
            _ => return None,
        };
        let next = rest.get(len).copied();
        if !(next.is_none() || next == Some(b' ') || next == Some(b'\t')) {
            return None;
        }
        // An empty item cannot interrupt a paragraph.
        if in_paragraph && rest[len..].iter().all(|b| *b == b' ' || *b == b'\t') {
            return None;
        }
        self.advance_next_nonspace();
        self.advance_offset(len, true);
        let start_col = self.column;
        let start_off = self.offset;
        loop {
            self.advance_offset(1, true);
            let c = self.peek(self.offset);
            if !(self.column - start_col < 5 && is_space_or_tab(c)) {
                break;
            }
        }
        let blank_item = self.peek(self.offset).is_none();
        let after = self.column - start_col;
        if !(1..5).contains(&after) || blank_item {
            data.padding = len + 1;
            self.column = start_col;
            self.offset = start_off;
            self.partially_consumed_tab = false;
            if is_space_or_tab(self.peek(self.offset)) {
                self.advance_offset(1, true);
            }
        } else {
            data.padding = len + after;
        }
        Some(data)
    }

    /// The tree read, inlines and all.
    fn blocks(&self, of: usize, limited: &mut bool) -> Vec<Block> {
        let mut out = Vec::new();
        for &c in &self.nodes[of].children {
            if let Some(b) = self.block(c, limited) {
                out.push(b);
            }
        }
        out
    }

    fn block(&self, c: usize, limited: &mut bool) -> Option<Block> {
        let n = &self.nodes[c];
        let lines = Lines { first: n.first.saturating_sub(1), last: n.last.max(n.first).saturating_sub(1) };
        let inl = |s: &str, limited: &mut bool| {
            let (v, l) = inline::parse(s.trim_matches([' ', '\t', '\n']), &self.refs, self.github);
            *limited |= l;
            v
        };
        let kind = match n.k {
            K::Document | K::Item => return None,
            K::Paragraph => {
                if n.content.is_empty() {
                    return None;
                }
                BlockKind::Paragraph(inl(&n.content, limited))
            }
            K::Heading => BlockKind::Heading { level: n.level, text: inl(&n.content, limited) },
            K::Rule => BlockKind::Rule,
            K::Quote => BlockKind::Quote(self.blocks(c, limited)),
            K::List => {
                let items = n
                    .children
                    .iter()
                    .map(|&i| {
                        let it = &self.nodes[i];
                        let mut task = None;
                        let mut blocks = Vec::new();
                        for (m, &ch) in it.children.iter().enumerate() {
                            if m == 0
                                && self.github
                                && self.nodes[ch].k == K::Paragraph
                                && let Some((done, rest)) = task_marker(&self.nodes[ch].content)
                            {
                                task = Some(done);
                                let b = &self.nodes[ch];
                                blocks.push(Block {
                                    kind: BlockKind::Paragraph(inl(rest, limited)),
                                    lines: Lines { first: b.first - 1, last: b.last.max(b.first) - 1 },
                                });
                                continue;
                            }
                            if let Some(b) = self.block(ch, limited) {
                                blocks.push(b);
                            }
                        }
                        Item { task, blocks, lines: Lines { first: it.first - 1, last: it.last.max(it.first) - 1 } }
                    })
                    .collect();
                BlockKind::List { ordered: n.list.ordered, start: n.list.start, tight: n.list.tight, items }
            }
            K::Code => BlockKind::Code {
                info: n.rows.first().and_then(|r| r.first()).cloned().unwrap_or_default(),
                text: n.content.clone(),
            },
            K::Html => BlockKind::Html(n.content.clone()),
            K::Table => {
                let cols = n.align.len();
                let cell = |s: &String, limited: &mut bool| inl(&s.replace("\\|", "|"), limited);
                let fit = |row: &Vec<String>, limited: &mut bool| -> Vec<Vec<Inline>> {
                    (0..cols).map(|i| row.get(i).map(|s| cell(s, limited)).unwrap_or_default()).collect()
                };
                let head = fit(&n.rows[0], limited);
                let rows = n.rows[1..].iter().map(|r| fit(r, limited)).collect();
                BlockKind::Table { align: n.align.clone(), head, rows }
            }
        };
        Some(Block { kind, lines })
    }
}

/// A task list item's box at the start of its first paragraph: `[ ]`,
/// `[x]` or `[X]` and a space. Ticked or not, and the text after it.
fn task_marker(s: &str) -> Option<(bool, &str)> {
    let b = s.as_bytes();
    if b.len() < 4 || b[0] != b'[' || b[2] != b']' || !matches!(b[3], b' ' | b'\t') {
        return None;
    }
    let done = match b[1] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    Some((done, &s[4..]))
}

/// An ATX heading's text: the closing run of #s (after a space) left out.
fn atx_text(s: &str) -> &str {
    let t = s.trim_matches([' ', '\t']);
    let without = t.trim_end_matches('#');
    if without.is_empty() {
        return "";
    }
    if without.len() < t.len() && (without.ends_with(' ') || without.ends_with('\t')) {
        return without.trim_end_matches([' ', '\t']);
    }
    t
}

/// The link definitions at a paragraph's start, read into `refs` and taken off
/// it: all at once, as each taken off alone would move the rest of the text.
fn take_references(content: &mut String, refs: &mut Refs) {
    let mut read = 0;
    while content[read..].starts_with('[')
        && let Some(n) = reference(&content[read..], refs)
    {
        read += n;
    }
    content.drain(..read);
}

/// A link reference definition at the start of `s`: kept in `refs` (the
/// first of a label wins); its length, through its line's end.
fn reference(s: &str, refs: &mut Refs) -> Option<usize> {
    let b = s.as_bytes();
    let end = link_label(b, 0)?;
    if b.get(end) != Some(&b':') {
        return None;
    }
    let i = spnl(b, end + 1);
    let (dest, j) = link_dest(s, i)?;
    if j == i && b.get(i) != Some(&b'<') {
        return None;
    }
    let line_end = |p: usize| {
        let mut q = p;
        while q < b.len() && (b[q] == b' ' || b[q] == b'\t') {
            q += 1;
        }
        (q == b.len() || b[q] == b'\n').then_some(q)
    };
    let k = spnl(b, j);
    let mut title = String::new();
    let mut fin = None;
    if k != j
        && let Some((t, e)) = link_title(s, k)
        && let Some(q) = line_end(e)
    {
        title = t;
        fin = Some(q);
    }
    let fin = match fin {
        Some(q) => q,
        None => line_end(j)?,
    };
    let label = normalize_label(&s[..end]);
    if label.is_empty() {
        return None;
    }
    refs.entry(label).or_insert((dest, title));
    Some((fin + 1).min(s.len()))
}

const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

fn starts_ci(s: &[u8], p: &[u8]) -> bool {
    s.len() >= p.len() && s[..p.len()].eq_ignore_ascii_case(p)
}

fn html_block_starts(t: u8, s: &[u8]) -> bool {
    match t {
        1 => ["<script", "<pre", "<textarea", "<style"].iter().any(|p| {
            starts_ci(s, p.as_bytes()) && matches!(s.get(p.len()), None | Some(b' ' | b'\t' | b'>' | b'\x0b' | b'\x0c'))
        }),
        2 => s.starts_with(b"<!--"),
        3 => s.starts_with(b"<?"),
        4 => s.len() > 2 && s.starts_with(b"<!") && s[2].is_ascii_alphabetic(),
        5 => s.starts_with(b"<![CDATA["),
        6 => {
            let at = if s.get(1) == Some(&b'/') { 2 } else { 1 };
            let name_len = s[at.min(s.len())..].iter().take_while(|b| b.is_ascii_alphanumeric()).count();
            let name = &s[at.min(s.len())..at.min(s.len()) + name_len];
            BLOCK_TAGS.iter().any(|t| t.as_bytes().eq_ignore_ascii_case(name))
                && match s.get(at + name_len) {
                    None | Some(b' ' | b'\t' | b'>' | b'\x0b' | b'\x0c') => true,
                    Some(b'/') => s.get(at + name_len + 1) == Some(&b'>'),
                    _ => false,
                }
        }
        7 => {
            let end = if s.get(1) == Some(&b'/') { scan::close_tag(s, 0) } else { scan::open_tag(s, 0) };
            let Some(end) = end else { return false };
            let name_at = if s.get(1) == Some(&b'/') { 2 } else { 1 };
            let name_len = s[name_at..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'-').count();
            let name = &s[name_at..name_at + name_len];
            !["script", "style", "pre", "textarea"].iter().any(|t| t.as_bytes().eq_ignore_ascii_case(name))
                && s[end..].iter().all(|b| matches!(b, b' ' | b'\t'))
        }
        _ => false,
    }
}

fn html_block_closes(t: u8, s: &str) -> bool {
    let lower;
    let s = if t == 1 {
        lower = s.to_ascii_lowercase();
        lower.as_str()
    } else {
        s
    };
    match t {
        1 => ["</script>", "</pre>", "</textarea>", "</style>"].iter().any(|e| s.contains(e)),
        2 => s.contains("-->"),
        3 => s.contains("?>"),
        4 => s.contains('>'),
        5 => s.contains("]]>"),
        _ => false,
    }
}

/// A table row's cells: split at the pipes not escaped (a pipe at either end
/// ends the row rather than making an empty cell), each trimmed. A `\\|` stays
/// escaped here; it becomes a pipe before the cell is read.
fn split_row(line: &str) -> Vec<String> {
    let t = line.trim_matches([' ', '\t']);
    let t = t.strip_prefix('|').unwrap_or(t);
    let b = t.as_bytes();
    let mut cells = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'|' => {
                cells.push(t[start..i].trim_matches([' ', '\t']).to_string());
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    let last = t[start.min(t.len())..].trim_matches([' ', '\t']);
    if !last.is_empty() || start == 0 || start < t.len() {
        cells.push(last.to_string());
    }
    cells
}

/// A table's delimiter row (`| --- | :-: |`): each column's alignment.
fn delimiter_row(s: &[u8]) -> Option<Vec<Align>> {
    let line = std::str::from_utf8(s).ok()?.trim_matches([' ', '\t']);
    if line.is_empty() {
        return None;
    }
    let has_pipe = line.contains('|');
    let inner = line.strip_prefix('|').unwrap_or(line);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let mut out = Vec::new();
    for cell in inner.split('|') {
        let c = cell.trim_matches([' ', '\t']);
        let left = c.starts_with(':');
        let right = c.len() > 1 && c.ends_with(':');
        let dashes = &c[left as usize..c.len() - right as usize];
        if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
            return None;
        }
        out.push(match (left, right) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            _ => Align::None,
        });
    }
    // A lone column of dashes without a pipe is a setext underline or a rule.
    (has_pipe || out.len() > 1 || line.contains(':')).then_some(out)
}
