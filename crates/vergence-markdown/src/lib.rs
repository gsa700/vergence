//! Markdown read into a document tree (editor milestone 4, step 1): what a
//! preview draws, never drawing anything itself.
//!
//! [`parse`] reads CommonMark 0.31.2 and the GitHub extensions people expect
//! (tables, task lists, strikethrough, extended autolinks) into a
//! [`Document`]: blocks, each with the source lines it came from, and inline
//! runs inside them. The lines let a preview follow the caret and a click in
//! the preview find its source. Front matter is not special: a preview that
//! wants it skipped skips it.
//!
//! The parsing follows the spec's own description of it (its appendix "A
//! parsing strategy"): blocks first, line by line, keeping the open blocks;
//! then each paragraph's inlines, with the delimiter stack for emphasis and
//! the bracket stack for links.
//!
//! **Every file is untrusted.** Nesting is limited ([`MAX_DEPTH`] blocks
//! inside each other, [`MAX_INLINE_DEPTH`] inline runs), as are the cells that
//! fill short table rows ([`MAX_FILLED_CELLS`]), and a document past
//! a limit is read up to it, with [`Document::limited`] set so the preview
//! can say so. The time is linear in the text: the searches that could go
//! quadratic (a code span's closing backticks, an HTML comment's end, an
//! emphasis opener) remember where they failed, as the reference
//! implementations do. The fuzz tests (tests.rs) feed it damage and time it.
//!
//! [`to_html`] writes the tree as the spec's HTML: that is how the spec's
//! examples test it. It passes raw HTML through, as the spec says; it is for
//! the tests and never shown. A preview draws the tree.
//!
//! Start reading: [`Document`] and its blocks, then block.rs (the lines),
//! inline.rs (a paragraph's text), autolink.rs, entity.rs, html.rs.
//!
//! Rule: no part of this crate fetches, opens or runs anything; addresses
//! are only text here.

mod autolink;
mod block;
mod entity;
mod html;
mod inline;
mod scan;

#[cfg(test)]
mod tests;

pub use html::{Html, to_html};

/// Blocks inside blocks (quotes, lists, list items) deeper than this are read
/// as text of the deepest one.
pub const MAX_DEPTH: usize = 48;

/// Inline runs inside each other (emphasis, links) deeper than this keep
/// their text without the outer runs' styles.
pub const MAX_INLINE_DEPTH: usize = 32;

/// Cells added over a whole document to fill table rows up to their header's
/// width. A wide header over short rows would otherwise make cells in the square
/// of the text; past this, a row that needs filling ends its table and is read as
/// text.
pub const MAX_FILLED_CELLS: usize = 200_000;

/// A Markdown document read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// A limit was reached ([`MAX_DEPTH`], [`MAX_INLINE_DEPTH`],
    /// [`MAX_FILLED_CELLS`]): some of it is shown flatter than it was written.
    pub limited: bool,
}

/// A block and the source lines it came from: first and last, counted from 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub lines: Lines,
}

/// First and last source line, counted from 0, the last included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lines {
    pub first: usize,
    pub last: usize,
}

impl Lines {
    pub fn contains(&self, line: usize) -> bool {
        (self.first..=self.last).contains(&line)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockKind {
    Paragraph(Vec<Inline>),
    /// Level 1 to 6.
    Heading {
        level: u8,
        text: Vec<Inline>,
    },
    /// A thematic break: a line across.
    Rule,
    Quote(Vec<Block>),
    /// `start`: an ordered list's first number. `tight`: no blank lines
    /// between its items (drawn closer, paragraphs without space).
    List {
        ordered: bool,
        start: u32,
        tight: bool,
        items: Vec<Item>,
    },
    /// `info`: what follows a fence's opening (its first word is usually the
    /// language); empty for an indented block. `text` ends with a line break
    /// unless empty.
    Code {
        info: String,
        text: String,
    },
    /// Raw HTML, as written. A preview shows it as text: it is never run.
    Html(String),
    /// A table: every row has as many cells as `align`.
    Table {
        align: Vec<Align>,
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
}

/// A list item: its blocks, and for a task list item whether it is ticked.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
    pub lines: Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text(String),
    /// A code span.
    Code(String),
    Emph(Vec<Inline>),
    Strong(Vec<Inline>),
    Strike(Vec<Inline>),
    /// `dest` is percent-encoded as written; nothing has checked where it
    /// goes.
    Link {
        dest: String,
        title: String,
        content: Vec<Inline>,
    },
    Image {
        dest: String,
        title: String,
        alt: Vec<Inline>,
    },
    /// Raw HTML inside text, as written. Shown as text, never run.
    Html(String),
    /// A line break in the source that is not a hard one: a space when drawn.
    SoftBreak,
    HardBreak,
}

impl Inline {
    /// The words of inlines without their styles (an image's alt text, a
    /// heading's name in an outline).
    pub fn plain(inlines: &[Inline]) -> String {
        let mut out = String::new();
        plain_into(inlines, &mut out);
        out
    }
}

fn plain_into(inlines: &[Inline], out: &mut String) {
    for i in inlines {
        match i {
            Inline::Text(t) | Inline::Code(t) | Inline::Html(t) => out.push_str(t),
            Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => plain_into(c, out),
            Inline::Link { content, .. } => plain_into(content, out),
            Inline::Image { alt, .. } => plain_into(alt, out),
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
        }
    }
}

/// What to read beyond CommonMark.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// GitHub's extensions: tables, task lists, strikethrough, extended
    /// autolinks.
    pub github: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { github: true }
    }
}

/// Markdown text read into a document, with GitHub's extensions.
pub fn parse(text: &str) -> Document {
    block::parse(text, Options::default())
}

/// Markdown text read into a document, as asked.
pub fn parse_with(text: &str, options: Options) -> Document {
    block::parse(text, options)
}
