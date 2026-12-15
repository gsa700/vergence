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
//! Drawn only from the tree: nothing here opens, fetches or runs anything.

use std::rc::Rc;

use vergence_markdown::{Block, BlockKind, Document, Inline, Item};
use vergence_scene::Color;
use vergence_syntax as syntax;

use crate::{Element, Length, Padding, Span, column, drawing, label, panel, rich, row, rule, scroll};

/// How a document is drawn: its text size, in reference units to the em.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub size: f32,
}

impl Default for Look {
    fn default() -> Look {
        Look { size: 15.0 }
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
}

impl<M> Clone for Handlers<M> {
    fn clone(&self) -> Self {
        Handlers { on_link: self.on_link.clone(), on_hover: self.on_hover.clone() }
    }
}

/// `doc` drawn: a column of its blocks, as wide as its place.
pub fn view<M: 'static>(doc: &Document, look: Look, handlers: Handlers<M>) -> Element<M> {
    let mut b = Builder { look, handlers, next_link: 0 };
    let blocks: Vec<Element<M>> =
        doc.blocks.iter().map(|blk| b.block(blk, 0, false).key(blk.lines.first as u64)).collect();
    column(blocks).spacing(look.size * 0.8).width(Length::FILL)
}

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
    fn text(&mut self, inlines: &[Inline], dim: bool) -> Element<M> {
        let mut spans = Vec::new();
        self.spans(inlines, Style { dim, ..Style::default() }, &mut spans);
        let h = self.handlers.clone();
        let mut e = rich(spans).size(self.look.size).width(Length::FILL).on_link(move |k| (h.on_link)(k));
        if let Some(hover) = self.handlers.on_hover.clone() {
            e = e.on_link_hover(move |k| hover(k));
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
            BlockKind::Paragraph(i) => self.text(i, dim),
            BlockKind::Heading { level, text } => {
                let mut spans = Vec::new();
                self.spans(text, Style { bold: true, dim, ..Style::default() }, &mut spans);
                let h = self.handlers.clone();
                let mut t = rich(spans)
                    .size(size * HEADING_SCALE[(*level as usize).clamp(1, 6) - 1])
                    .heading(*level)
                    .width(Length::FILL)
                    .on_link(move |k| (h.on_link)(k));
                if let Some(hover) = self.handlers.on_hover.clone() {
                    t = t.on_link_hover(move |k| hover(k));
                }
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
            BlockKind::Code { info, text } => code_block(info, text, size),
            BlockKind::Html(h) => code_block("", h, size).name("HTML, shown as text"),
            BlockKind::Table { head, rows, .. } => {
                // Its cells as lines of text, until tables are drawn as tables.
                let mut lines: Vec<Vec<Inline>> = Vec::new();
                for r in std::iter::once(head).chain(rows.iter()) {
                    let mut line = Vec::new();
                    for (k, c) in r.iter().enumerate() {
                        if k > 0 {
                            line.push(Inline::Text("  |  ".into()));
                        }
                        line.extend(c.iter().cloned());
                    }
                    lines.push(line);
                }
                let joined: Vec<Inline> = lines
                    .into_iter()
                    .enumerate()
                    .flat_map(|(k, l)| if k == 0 { l } else { std::iter::once(Inline::HardBreak).chain(l).collect() })
                    .collect();
                self.text(&joined, dim)
            }
        }
    }

    fn item(&mut self, item: &Item, ordered: bool, n: usize, depth: usize, dim: bool, tight: bool) -> Element<M> {
        let size = self.look.size;
        let marker = if ordered { format!("{n}.") } else { ["•", "◦", "▪"][depth % 3].to_string() };
        let mark = label(marker).size(size).width(Length::Fixed((size * 1.6).round())).align(crate::Align::End);
        let gap = if tight { size * 0.25 } else { size * 0.6 };
        let body = self.blocks(&item.blocks, depth + 1, dim, gap);
        row(vec![mark, body]).spacing(size * 0.5).width(Length::FILL)
    }
}

/// A code block: monospace on a tinted ground, colored by its language when
/// it names one we know, scrolled sideways rather than wrapped.
fn code_block<M: 'static>(info: &str, text: &str, size: f32) -> Element<M> {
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
    let code = rich::<M>(spans).size(size * 0.9).unwrapped();
    panel(scroll(code).across())
        .padding(Padding::hv(size * 0.6, size * 0.8))
        .radius(6.0)
        .color(Color::rgba(128, 128, 128, 28))
        .width(Length::FILL)
}
