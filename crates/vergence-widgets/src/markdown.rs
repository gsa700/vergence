//! A Markdown document drawn (editor milestone 4, step 2): the tree
//! vergence-markdown reads, as elements. Headings at their sizes,
//! paragraphs wrapping with their bold, italic, code and links, lists with
//! their markers, quotes with a bar, code blocks colored by their language,
//! rules. Raw HTML is shown as the text it is, never run.
//!
//! The links are numbered in the order they come in the document
//! ([`links`]); a pressed one sends its number. Each top-level block is
//! keyed by its first source line, so a program can find where a line of
//! the source is drawn.
//!
//! Tables are laid out as tables (each column's share of the width by its
//! longest text; scrolled sideways when they are wide), task list items
//! show their box, ticked or not (never changed here: that would be editing
//! in the preview).
//!
//! **Pictures** come from the program ([`Handlers::picture`]): the decoded
//! picture for an address, still on its way, or why not. A paragraph of
//! nothing but pictures (and links around them) shows them; a picture in
//! the middle of text is its words, framed. Without a program's say, no
//! picture is shown.
//!
//! Drawn only from the tree: nothing here opens, fetches or runs anything.

use std::rc::Rc;
use std::sync::Arc;

use vergence_markdown::{Align as MdAlign, Block, BlockKind, Document, Inline, Item};
use vergence_scene::{Color, Image, Point, Rect};
use vergence_syntax as syntax;

use crate::{Align, Element, Length, Padding, Span, column, drawing, label, panel, picture, rich, row, rule, scroll};

/// What a program says of a picture's address ([`Handlers::picture`]).
#[derive(Clone)]
pub enum Pic {
    /// Decoded: shown.
    Shown(Arc<Image>),
    /// Being read: a place for it, said so.
    Waiting,
    /// Not shown, and why ("from the web: not loaded").
    Not(String),
}

/// The widest a picture is drawn, in points (larger ones are made smaller).
const PICTURE_MOST: f32 = 640.0;

/// What a picture's address (as written) comes to: [`Handlers::picture`].
pub type PictureFor = Rc<dyn Fn(&str) -> Pic>;

/// The widest a table's column is, in sizes of its text.
const COLUMN_MOST: f32 = 22.0;

/// How a document is drawn: its text size, in reference units to the em.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub size: f32,
    /// A source line (from 0) whose block is kept in view: the caret's.
    pub follow: Option<usize>,
}

impl Default for Look {
    fn default() -> Look {
        Look { size: 15.0, follow: None }
    }
}

/// Headings' sizes, from level 1, as a part of the text's.
const HEADING_SCALE: [f32; 6] = [1.9, 1.5, 1.25, 1.1, 1.0, 0.9];

/// The addresses of a document's links, by the number each one sends.
pub fn links(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    for b in &doc.blocks {
        block_links(b, &mut out);
    }
    out
}

fn block_links(b: &Block, out: &mut Vec<String>) {
    let inl = |i: &[Inline], out: &mut Vec<String>| inline_links(i, out);
    match &b.kind {
        BlockKind::Paragraph(i) | BlockKind::Heading { text: i, .. } => inl(i, out),
        BlockKind::Quote(bs) => bs.iter().for_each(|b| block_links(b, out)),
        BlockKind::List { items, .. } => items.iter().flat_map(|i| &i.blocks).for_each(|b| block_links(b, out)),
        BlockKind::Table { head, rows, .. } => {
            head.iter().chain(rows.iter().flatten()).for_each(|c| inl(c, out));
        }
        BlockKind::Rule | BlockKind::Code { .. } | BlockKind::Html(_) => {}
    }
}

fn inline_links(inlines: &[Inline], out: &mut Vec<String>) {
    for i in inlines {
        match i {
            Inline::Link { dest, content, .. } => {
                out.push(dest.clone());
                inline_links(content, out);
            }
            Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => inline_links(c, out),
            _ => {}
        }
    }
}

/// What a document's links send: pressed (its number), and the pointer
/// over one (Some) or none (None).
pub struct Handlers<M> {
    pub on_link: Rc<dyn Fn(usize) -> M>,
    pub on_hover: Option<Rc<dyn Fn(Option<usize>) -> M>>,
    /// A block double-clicked: its first source line (from 0).
    pub on_line: Option<Rc<dyn Fn(usize) -> M>>,
    /// A picture's address, as written: shown, waited for, or not.
    pub picture: Option<PictureFor>,
}

impl<M> Clone for Handlers<M> {
    fn clone(&self) -> Self {
        Handlers {
            on_link: self.on_link.clone(),
            on_hover: self.on_hover.clone(),
            on_line: self.on_line.clone(),
            picture: self.picture.clone(),
        }
    }
}

/// `doc` drawn: a column of its blocks, as wide as its place.
pub fn view<M: 'static>(doc: &Document, look: Look, handlers: Handlers<M>) -> Element<M> {
    let mut b = Builder { look, handlers, next_link: 0 };
    // The block the followed line is in, or the last before it.
    let followed = look.follow.and_then(|l| doc.blocks.iter().rposition(|b| b.lines.first <= l));
    let blocks: Vec<Element<M>> = doc
        .blocks
        .iter()
        .enumerate()
        .map(|(n, blk)| {
            let e = b.block(blk, 0, false);
            // Keyed apart while followed: it is new to the layout each time
            // the caret comes into it, so it is scrolled into view then.
            if followed == Some(n) {
                e.key(blk.lines.first as u64 | FOLLOWED).keep_in_view()
            } else {
                e.key(blk.lines.first as u64)
            }
        })
        .collect();
    column(blocks).spacing(look.size * 0.8).width(Length::FILL)
}

/// Set in the key of the block that holds the followed line.
const FOLLOWED: u64 = 1 << 40;

/// The style a run of inline text is in, inherited by what is inside it.
#[derive(Clone, Copy, Default)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    dim: bool,
    link: Option<usize>,
}

struct Builder<M> {
    look: Look,
    handlers: Handlers<M>,
    /// The number the next link gets (the same order as [`links`]).
    next_link: usize,
}

impl<M: 'static> Builder<M> {
    fn text(&mut self, inlines: &[Inline], dim: bool, line: usize) -> Element<M> {
        let mut spans = Vec::new();
        self.spans(inlines, Style { dim, ..Style::default() }, &mut spans);
        self.hear(rich(spans).size(self.look.size).width(Length::FILL), line)
    }

    /// A table: a row a line, each column as wide as its longest text needs
    /// (at most COLUMN_MOST sizes of its text: longer text wraps in it), the
    /// head bold on a shade; scrolled sideways when it is wider than its
    /// place. Widths are fixed so every row's columns line up and each row
    /// is as tall as its cells at the widths they are drawn at.
    fn table(
        &mut self,
        align: &[MdAlign],
        head: &[Vec<Inline>],
        rows: &[Vec<Vec<Inline>>],
        dim: bool,
        line: usize,
    ) -> Element<M> {
        let size = self.look.size;
        let chars = |c: &[Inline]| Inline::plain(c).chars().count();
        let pad = Padding::hv(size * 0.35, size * 0.6);
        let widths: Vec<f32> = (0..align.len())
            .map(|k| {
                let longest = std::iter::once(head)
                    .chain(rows.iter().map(|r| r.as_slice()))
                    .filter_map(|r| r.get(k))
                    .map(|c| chars(c))
                    .max()
                    .unwrap_or(0);
                // A character about 0.6 of the size across (bold, wide letters).
                ((longest as f32 * size * 0.6).clamp(size * 2.0, size * COLUMN_MOST) + pad.left + pad.right).ceil()
            })
            .collect();
        let total: f32 = widths.iter().sum();
        let mut lines: Vec<Element<M>> = Vec::new();
        for (n, r) in std::iter::once(head).chain(rows.iter().map(|r| r.as_slice())).enumerate() {
            let cells: Vec<Element<M>> = (0..align.len())
                .map(|k| {
                    let mut spans = Vec::new();
                    let st = Style { bold: n == 0, dim, ..Style::default() };
                    self.spans(r.get(k).map_or(&[][..], |c| c.as_slice()), st, &mut spans);
                    let a = match align[k] {
                        MdAlign::Center => Align::Center,
                        MdAlign::Right => Align::End,
                        _ => Align::Start,
                    };
                    let text = self.hear(rich(spans).size(size).align(a).width(Length::FILL), line);
                    panel(text).padding(pad).width(Length::Fixed(widths[k]))
                })
                .collect();
            let tr = row(cells).width(Length::Fixed(total));
            if n == 0 {
                lines.push(panel(tr).color(Color::rgba(128, 128, 128, 26)).radius(0.0).width(Length::Fixed(total)));
            } else {
                lines.push(rule());
                lines.push(tr);
            }
        }
        let grid = panel(column(lines).width(Length::Fixed(total)))
            .edge(Color::rgba(128, 128, 128, 90), 1.0)
            .radius(6.0)
            .clip()
            .width(Length::Fixed(total + 2.0));
        // In a row, so the scroll's stretching its child to the place leaves the frame its own width.
        scroll(row(vec![grid])).across().width(Length::FILL)
    }

    /// A paragraph of pictures (each perhaps in a link): drawn as the
    /// program says, side by side where they fit. Its links are counted as
    /// any (the numbers follow `links`'s).
    fn pictures(&mut self, inlines: &[Inline]) -> Element<M> {
        let mut out: Vec<Element<M>> = Vec::new();
        for i in inlines {
            let (dest, alt) = match i {
                Inline::Image { dest, alt, .. } => (dest, alt),
                Inline::Link { content, .. } => {
                    self.next_link += 1;
                    match content.iter().find(|c| matches!(c, Inline::Image { .. })) {
                        Some(Inline::Image { dest, alt, .. }) => (dest, alt),
                        _ => continue,
                    }
                }
                _ => continue,
            };
            let words = Inline::plain(alt);
            let pic = match &self.handlers.picture {
                Some(f) => f(dest),
                None => Pic::Not("pictures are not shown here".into()),
            };
            out.push(match pic {
                // Its own shape, no wider than its place or PICTURE_MOST.
                Pic::Shown(img) => {
                    picture(img).width(Length::Shrink).height(Length::Shrink).max_width(PICTURE_MOST).name(words)
                }
                Pic::Waiting => frame(format!("{}: loading…", or_picture(&words)), self.look.size),
                Pic::Not(why) => frame(format!("{} ({why})", or_picture(&words)), self.look.size),
            });
        }
        row(out).spacing(8.0).wrap().width(Length::FILL)
    }

    /// What a double-click on the block at `line` sends, if anything.
    fn double(&self, line: usize) -> Option<M> {
        self.handlers.on_line.as_ref().map(|f| f(line))
    }

    /// A rich text given the document's handlers: its links, the pointer
    /// over them, a double-click (its source line).
    fn hear(&self, e: Element<M>, line: usize) -> Element<M> {
        let h = self.handlers.clone();
        let mut e = e.on_link(move |k| (h.on_link)(k));
        if let Some(hover) = self.handlers.on_hover.clone() {
            e = e.on_link_hover(move |k| hover(k));
        }
        if let Some(on_line) = &self.handlers.on_line {
            e = e.on_double_click(on_line(line));
        }
        e
    }

    fn spans(&mut self, inlines: &[Inline], st: Style, out: &mut Vec<Span>) {
        let span = |t: &str, st: Style| Span {
            weight: if st.bold { 700 } else { 400 },
            italic: st.italic,
            strike: st.strike,
            dim: st.dim,
            link: st.link,
            ..Span::new(t)
        };
        for i in inlines {
            match i {
                Inline::Text(t) => out.push(span(t, st)),
                Inline::Code(t) => out.push(Span { mono: true, boxed: true, ..span(t, st) }),
                Inline::Emph(c) => self.spans(c, Style { italic: true, ..st }, out),
                Inline::Strong(c) => self.spans(c, Style { bold: true, ..st }, out),
                Inline::Strike(c) => self.spans(c, Style { strike: true, ..st }, out),
                Inline::Link { content, .. } => {
                    let k = self.next_link;
                    self.next_link += 1;
                    self.spans(content, Style { link: Some(k), ..st }, out);
                }
                // A picture's place until pictures are drawn: its words, framed.
                Inline::Image { alt, .. } => {
                    let words = Inline::plain(alt);
                    let words = if words.is_empty() { "picture".to_string() } else { words };
                    out.push(Span { boxed: true, dim: true, ..span(&words, st) });
                }
                // Raw HTML: shown as what it is, never run.
                Inline::Html(t) => out.push(Span { mono: true, dim: true, ..span(t, st) }),
                Inline::SoftBreak => out.push(span(" ", st)),
                Inline::HardBreak => out.push(span("\n", st)),
            }
        }
    }

    fn blocks(&mut self, blocks: &[Block], depth: usize, dim: bool, gap: f32) -> Element<M> {
        let items: Vec<Element<M>> = blocks.iter().map(|b| self.block(b, depth, dim)).collect();
        column(items).spacing(gap).width(Length::FILL)
    }

    fn block(&mut self, b: &Block, depth: usize, dim: bool) -> Element<M> {
        let size = self.look.size;
        match &b.kind {
            BlockKind::Paragraph(i) if pictures_only(i) => self.pictures(i),
            BlockKind::Paragraph(i) => self.text(i, dim, b.lines.first),
            BlockKind::Heading { level, text } => {
                let mut spans = Vec::new();
                self.spans(text, Style { bold: true, dim, ..Style::default() }, &mut spans);
                let t = self.hear(
                    rich(spans)
                        .size(size * HEADING_SCALE[(*level as usize).clamp(1, 6) - 1])
                        .heading(*level)
                        .width(Length::FILL),
                    b.lines.first,
                );
                // The two largest set off by a line under them, a little room above.
                let body =
                    if *level <= 2 { column(vec![t, rule()]).spacing(size * 0.3).width(Length::FILL) } else { t };
                column(vec![body]).padding(Padding { top: size * 0.4, ..Padding::default() }).width(Length::FILL)
            }
            BlockKind::Rule => column(vec![rule()]).padding(Padding::hv(size * 0.4, 0.0)).width(Length::FILL),
            BlockKind::Quote(inner) => {
                let bar = drawing(|scene, _, r, t| {
                    scene.fill_rounded(r, 1.5, Color { a: 110, ..t.dim });
                })
                .width(Length::Fixed(3.0))
                .height(Length::FILL);
                let body = self.blocks(inner, depth, true, size * 0.6);
                row(vec![bar, body]).spacing(size * 0.8).width(Length::FILL)
            }
            BlockKind::List { ordered, start, tight, items } => {
                let gap = if *tight { size * 0.25 } else { size * 0.6 };
                let rows: Vec<Element<M>> = items
                    .iter()
                    .enumerate()
                    .map(|(n, item)| self.item(item, *ordered, *start as usize + n, depth, dim, *tight))
                    .collect();
                column(rows).spacing(gap).width(Length::FILL)
            }
            BlockKind::Code { info, text } => code_block(info, text, size, self.double(b.lines.first)),
            BlockKind::Html(h) => code_block("", h, size, self.double(b.lines.first)).name("HTML, shown as text"),
            BlockKind::Table { align, head, rows } => self.table(align, head, rows, dim, b.lines.first),
        }
    }

    fn item(&mut self, item: &Item, ordered: bool, n: usize, depth: usize, dim: bool, tight: bool) -> Element<M> {
        let size = self.look.size;
        let slot = Length::Fixed((size * 1.6).round());
        let mark = match item.task {
            // A task's box in the marker's place, ticked or not.
            Some(done) => task_box(done, size).width(slot).name(if done { "Done" } else { "Not done" }),
            None => {
                let marker = if ordered { format!("{n}.") } else { ["•", "◦", "▪"][depth % 3].to_string() };
                label(marker).size(size).width(slot).align(Align::End)
            }
        };
        let gap = if tight { size * 0.25 } else { size * 0.6 };
        let body = self.blocks(&item.blocks, depth + 1, dim, gap);
        row(vec![mark, body]).spacing(size * 0.5).width(Length::FILL)
    }
}

/// A code block: monospace on a tinted ground, colored by its language when
/// it names one we know, scrolled sideways rather than wrapped.
fn code_block<M: 'static>(info: &str, text: &str, size: f32, on_double: Option<M>) -> Element<M> {
    let lang = info.split_whitespace().next().and_then(syntax::by_name);
    let mut spans = Vec::new();
    let body = text.strip_suffix('\n').unwrap_or(text);
    let mut state = syntax::State::default();
    for (n, line) in body.split('\n').enumerate() {
        if n > 0 {
            spans.push(Span::new("\n"));
        }
        match lang {
            Some(l) => {
                let marks = syntax::highlight(l, &mut state, line);
                let mut at = 0;
                for m in marks {
                    if m.start > at {
                        spans.push(Span { mono: true, ..Span::new(&line[at..m.start]) });
                    }
                    let end = m.end.min(line.len());
                    if end > m.start {
                        spans.push(Span { mono: true, syntax: Some(m.kind), ..Span::new(&line[m.start..end]) });
                    }
                    at = end.max(at);
                }
                if at < line.len() {
                    spans.push(Span { mono: true, ..Span::new(&line[at..]) });
                }
            }
            None => spans.push(Span { mono: true, ..Span::new(line) }),
        }
    }
    let mut code = rich::<M>(spans).size(size * 0.9).unwrapped();
    if let Some(m) = on_double {
        code = code.on_double_click(m);
    }
    panel(scroll(code).across())
        .padding(Padding::hv(size * 0.6, size * 0.8))
        .radius(6.0)
        .color(Color::rgba(128, 128, 128, 28))
        .width(Length::FILL)
}

/// A paragraph with nothing but pictures in it (each perhaps in a link),
/// and spaces or line breaks between: drawn as pictures.
fn pictures_only(inlines: &[Inline]) -> bool {
    let picture = |i: &Inline| match i {
        Inline::Image { .. } => true,
        Inline::Link { content, .. } => {
            content.iter().any(|c| matches!(c, Inline::Image { .. }))
                && content.iter().all(|c| matches!(c, Inline::Image { .. }) || is_blank(c))
        }
        _ => false,
    };
    inlines.iter().any(picture) && inlines.iter().all(|i| picture(i) || is_blank(i))
}

fn is_blank(i: &Inline) -> bool {
    match i {
        Inline::SoftBreak | Inline::HardBreak => true,
        Inline::Text(t) => t.trim().is_empty(),
        _ => false,
    }
}

fn or_picture(words: &str) -> &str {
    if words.trim().is_empty() { "Picture" } else { words }
}

/// A picture's place when it is not shown: its words and why, framed.
fn frame<M: 'static>(words: String, size: f32) -> Element<M> {
    panel(label(words).size(size * 0.85).dim().wrap())
        .padding(Padding::hv(size * 0.5, size * 0.7))
        .edge(Color::rgba(128, 128, 128, 110), 1.0)
        .radius(6.0)
}

/// A task list item's box: ticked (filled, a check in it) or not.
fn task_box<M: 'static>(done: bool, size: f32) -> Element<M> {
    drawing(move |scene, _, r, t| {
        let s = (size * 0.85).round();
        // On the first line's middle, at the slot's end (where a bullet sits).
        let b = Rect::new(r.x + r.w - s, r.y + ((size * 1.25 - s) / 2.0).round(), s, s);
        if done {
            scene.fill_rounded(b, 3.0, t.accent);
            let white = Color::rgb(255, 255, 255);
            let p = |fx: f32, fy: f32| Point::new(b.x + b.w * fx, b.y + b.h * fy);
            scene.line(p(0.22, 0.52), p(0.42, 0.72), 1.8, white);
            scene.line(p(0.42, 0.72), p(0.78, 0.3), 1.8, white);
        } else {
            scene.stroke(b, 3.0, 1.3, t.dim);
        }
    })
    .height(Length::Fixed((size * 1.25).round()))
}
