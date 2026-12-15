//! A document written as the spec's HTML. The spec's examples are pairs of
//! Markdown and this HTML, so this is how they test the reader; it is never
//! shown (it passes raw HTML through, as the spec says HTML output does).

use crate::{Align, Block, BlockKind, Document, Inline};

/// How to write it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Html {
    /// GitHub's tag filter: `<script>`, `<style>`, `<title>` and the
    /// like escaped in raw HTML.
    pub tagfilter: bool,
}

pub fn to_html(doc: &Document, how: Html) -> String {
    let mut w = W { out: String::new(), how };
    w.blocks(&doc.blocks, false);
    w.out
}

struct W {
    out: String,
    how: Html,
}

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

const FILTERED: &[&str] =
    &["title", "textarea", "style", "xmp", "iframe", "noembed", "noframes", "script", "plaintext"];

impl W {
    fn cr(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn raw(&mut self, s: &str) {
        if !self.how.tagfilter {
            self.out.push_str(s);
            return;
        }
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'<' {
                let at = if b.get(i + 1) == Some(&b'/') { i + 2 } else { i + 1 };
                let hit = FILTERED.iter().any(|t| {
                    b.len() >= at + t.len()
                        && b[at..at + t.len()].eq_ignore_ascii_case(t.as_bytes())
                        && matches!(b.get(at + t.len()), None | Some(b' ' | b'\t' | b'\n' | b'>' | b'/'))
                });
                if hit {
                    self.out.push_str("&lt;");
                    i += 1;
                    continue;
                }
            }
            let n = s[i..].chars().next().map_or(1, char::len_utf8);
            self.out.push_str(&s[i..i + n]);
            i += n;
        }
    }

    fn blocks(&mut self, blocks: &[Block], tight: bool) {
        for b in blocks {
            self.block(b, tight);
        }
    }

    fn block(&mut self, b: &Block, tight: bool) {
        match &b.kind {
            BlockKind::Paragraph(i) => {
                if tight {
                    self.inlines(i);
                } else {
                    self.cr();
                    self.out.push_str("<p>");
                    self.inlines(i);
                    self.out.push_str("</p>");
                    self.cr();
                }
            }
            BlockKind::Heading { level, text } => {
                self.cr();
                self.out.push_str(&format!("<h{level}>"));
                self.inlines(text);
                self.out.push_str(&format!("</h{level}>"));
                self.cr();
            }
            BlockKind::Rule => {
                self.cr();
                self.out.push_str("<hr />");
                self.cr();
            }
            BlockKind::Quote(inner) => {
                self.cr();
                self.out.push_str("<blockquote>");
                self.cr();
                self.blocks(inner, false);
                self.cr();
                self.out.push_str("</blockquote>");
                self.cr();
            }
            BlockKind::List { ordered, start, tight, items } => {
                self.cr();
                match (ordered, start) {
                    (false, _) => self.out.push_str("<ul>"),
                    (true, 1) => self.out.push_str("<ol>"),
                    (true, n) => self.out.push_str(&format!("<ol start=\"{n}\">")),
                }
                self.cr();
                for item in items {
                    self.cr();
                    self.out.push_str("<li>");
                    match item.task {
                        Some(true) => self.out.push_str("<input checked=\"\" disabled=\"\" type=\"checkbox\"> "),
                        Some(false) => self.out.push_str("<input disabled=\"\" type=\"checkbox\"> "),
                        None => {}
                    }
                    self.blocks(&item.blocks, *tight);
                    self.out.push_str("</li>");
                    self.cr();
                }
                self.cr();
                self.out.push_str(if *ordered { "</ol>" } else { "</ul>" });
                self.cr();
            }
            BlockKind::Code { info, text } => {
                self.cr();
                let lang = info.split([' ', '\t']).next().unwrap_or("");
                if lang.is_empty() {
                    self.out.push_str("<pre><code>");
                } else {
                    self.out.push_str("<pre><code class=\"language-");
                    esc(lang, &mut self.out);
                    self.out.push_str("\">");
                }
                esc(text, &mut self.out);
                self.out.push_str("</code></pre>");
                self.cr();
            }
            BlockKind::Html(h) => {
                self.cr();
                self.raw(h);
                self.cr();
            }
            BlockKind::Table { align, head, rows } => {
                self.cr();
                self.out.push_str("<table>\n<thead>\n<tr>\n");
                self.row(head, align, "th");
                self.out.push_str("</tr>\n</thead>\n");
                if !rows.is_empty() {
                    self.out.push_str("<tbody>\n");
                    for r in rows {
                        self.out.push_str("<tr>\n");
                        self.row(r, align, "td");
                        self.out.push_str("</tr>\n");
                    }
                    self.out.push_str("</tbody>\n");
                }
                self.out.push_str("</table>\n");
            }
        }
    }

    fn row(&mut self, cells: &[Vec<Inline>], align: &[Align], tag: &str) {
        for (c, a) in cells.iter().zip(align) {
            let a = match a {
                Align::None => "",
                Align::Left => " align=\"left\"",
                Align::Center => " align=\"center\"",
                Align::Right => " align=\"right\"",
            };
            self.out.push_str(&format!("<{tag}{a}>"));
            self.inlines(c);
            self.out.push_str(&format!("</{tag}>\n"));
        }
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        for i in inlines {
            match i {
                Inline::Text(t) => esc(t, &mut self.out),
                Inline::Code(t) => {
                    self.out.push_str("<code>");
                    esc(t, &mut self.out);
                    self.out.push_str("</code>");
                }
                Inline::Emph(c) => self.wrap("em", c),
                Inline::Strong(c) => self.wrap("strong", c),
                Inline::Strike(c) => self.wrap("del", c),
                Inline::Link { dest, title, content } => {
                    self.out.push_str("<a href=\"");
                    esc(dest, &mut self.out);
                    self.out.push('"');
                    if !title.is_empty() {
                        self.out.push_str(" title=\"");
                        esc(title, &mut self.out);
                        self.out.push('"');
                    }
                    self.out.push('>');
                    self.inlines(content);
                    self.out.push_str("</a>");
                }
                Inline::Image { dest, title, alt } => {
                    self.out.push_str("<img src=\"");
                    esc(dest, &mut self.out);
                    self.out.push_str("\" alt=\"");
                    esc(&Inline::plain(alt), &mut self.out);
                    self.out.push('"');
                    if !title.is_empty() {
                        self.out.push_str(" title=\"");
                        esc(title, &mut self.out);
                        self.out.push('"');
                    }
                    self.out.push_str(" />");
                }
                Inline::Html(h) => self.raw(h),
                Inline::SoftBreak => self.out.push('\n'),
                Inline::HardBreak => self.out.push_str("<br />\n"),
            }
        }
    }

    fn wrap(&mut self, tag: &str, c: &[Inline]) {
        self.out.push_str(&format!("<{tag}>"));
        self.inlines(c);
        self.out.push_str(&format!("</{tag}>"));
    }
}
