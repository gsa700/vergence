//! The Markdown preview (editor milestone 4, step 3): a Markdown file drawn
//! beside its source, the toolkit's divider between them. Off by default;
//! remembered for each file in the session, its width for the window.
//!
//! - **Live**: read again a moment after the last change (PREVIEW_AFTER),
//!   never on every key; a file larger than PREVIEW_MOST has none, and the
//!   pane says why.
//! - **Following the caret**: the block the caret is in is kept in view
//!   (the toolkit's keep_in_view, by the block's key). Scrolling the
//!   preview moves nothing; a block double-clicked puts the caret at its
//!   source.
//! - **Links**: one to a heading here moves the caret to it (the preview
//!   follows); one to a file beside this one opens it in a tab; an address
//!   outside (web, mail) is asked about first, then given to the desktop's
//!   handler (vergence-open), as Reader does. Any other kind is not followed.
//!
//! Rule: nothing in a preview is fetched or run. Remote pictures and raw
//! HTML are drawn as what they are (vergence-widgets markdown.rs).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use vergence_markdown::{Block, BlockKind, Document, Inline};
use vergence_widgets::markdown::{self, Handlers, Look};
use vergence_widgets::{
    Axis, Divide, Element, Length, Padding, Pulled, column, divider, label, panel, row, scroll, space,
};

use crate::{DocTab, EditWindow, Msg};

/// A file larger than this has no live preview (the pane says so).
pub(crate) const PREVIEW_MOST: usize = 2 * 1024 * 1024;
/// How long after the last change the preview is drawn again.
pub(crate) const PREVIEW_AFTER: Duration = Duration::from_millis(150);
/// The pane's bounds once the divider is pulled (before, the text and
/// the preview share the window evenly).
const PREVIEW_MIN: f32 = 240.0;
const PREVIEW_MAX: f32 = 2400.0;

/// A document read for its preview.
pub(crate) struct Rendered {
    pub doc: Document,
    pub links: Vec<String>,
    /// Larger than PREVIEW_MOST: not read.
    pub too_big: bool,
}

impl Rendered {
    pub(crate) fn of(text: &str) -> Rendered {
        if text.len() > PREVIEW_MOST {
            return Rendered { doc: Document::default(), links: Vec::new(), too_big: true };
        }
        let doc = vergence_markdown::parse(text);
        let links = markdown::links(&doc);
        Rendered { doc, links, too_big: false }
    }
}

/// Whether a tab's text is Markdown (by its language: the file's name, or
/// the language chosen in the status line).
pub(crate) fn is_markdown(tab: &DocTab) -> bool {
    tab.lang.is_some() && tab.lang == vergence_syntax::by_name("markdown")
}

impl EditWindow {
    /// The preview is shown beside the front tab.
    pub(crate) fn preview_shown(&self) -> bool {
        self.front_tab().is_some_and(|t| t.preview && is_markdown(t))
    }

    /// The front tab's preview on or off.
    pub(crate) fn toggle_preview(&mut self) {
        let i = self.front_index();
        let Some(t) = self.tabs.get_mut(i) else { return };
        if !is_markdown(t) {
            return;
        }
        t.preview = !t.preview;
        if !t.preview {
            t.rendered = None;
            self.hovered_link = None;
        }
        self.ensure_preview();
    }

    /// The front tab's preview read now, if it is shown and has none yet.
    pub(crate) fn ensure_preview(&mut self) {
        let i = self.front_index();
        if let Some(t) = self.tabs.get_mut(i)
            && t.preview
            && is_markdown(t)
            && t.rendered.is_none()
        {
            let text = t.doc.borrow().text();
            t.rendered = Some(Rendered::of(&text));
        }
    }

    /// The front tab's text changed: its preview read again in a moment.
    pub(crate) fn preview_changed(&mut self, window: &mut vergence_widgets::Window) {
        if self.preview_shown() && !self.preview_pending {
            self.preview_pending = true;
            window.wake_at(crate::PREVIEW_TIMER, std::time::Instant::now() + PREVIEW_AFTER);
        }
    }

    /// The moment after a change: the front tab's preview read again.
    pub(crate) fn preview_due(&mut self) -> bool {
        self.preview_pending = false;
        let i = self.front_index();
        let Some(t) = self.tabs.get_mut(i) else { return false };
        if !(t.preview && is_markdown(t)) {
            return false;
        }
        let text = t.doc.borrow().text();
        t.rendered = Some(Rendered::of(&text));
        true
    }

    /// The divider pulled: the pane is on its right, so it grows as the
    /// line goes left (the toolkit's pull grows the pane before the line;
    /// the positions are turned around for it). Until it is first pulled the
    /// two halves are even, so the pane is as wide as the line is far from
    /// the window's left.
    pub(crate) fn preview_divide(&mut self, e: Divide) -> bool {
        if let Divide::Press(at) = e
            && self.preview_w.is_none()
        {
            self.preview_w = Some((at - vergence_widgets::divider::THICKNESS / 2.0).max(PREVIEW_MIN));
        }
        let size = self.preview_w.unwrap_or(PREVIEW_MIN);
        let e = match e {
            Divide::Press(a) => Divide::Press(-a),
            Divide::Move(a) => Divide::Move(-a),
            other => other,
        };
        match self.pull.apply(e, size, PREVIEW_MIN, PREVIEW_MAX) {
            Pulled::To(w) => {
                self.preview_w = Some(w);
                false
            }
            Pulled::Done(w) => {
                self.preview_w = Some(w);
                true
            }
            // Double-clicked: even halves again.
            Pulled::Reset => {
                self.preview_w = None;
                true
            }
            Pulled::Nothing => false,
        }
    }

    /// The text and its preview side by side, the divider between.
    pub(crate) fn with_preview(&self, area: Element<Msg>, tab: &DocTab, under: f32) -> Element<Msg> {
        let caret = tab.doc.borrow().caret().line;
        let pad = Padding { top: under + 16.0, right: 24.0, bottom: 24.0, left: 24.0 };
        let body: Element<Msg> = match &tab.rendered {
            None => space(),
            Some(r) if r.too_big => label(format!(
                "The preview is off for this file: it is larger than {} MB.",
                PREVIEW_MOST / (1024 * 1024)
            ))
            .dim()
            .wrap()
            .width(Length::FILL),
            Some(r) => {
                let handlers = Handlers {
                    on_link: Rc::new(Msg::PreviewLink),
                    on_hover: Some(Rc::new(Msg::PreviewHover)),
                    on_line: Some(Rc::new(Msg::PreviewLine)),
                };
                let page =
                    markdown::view(&r.doc, Look { follow: Some(caret), ..Look::default() }, handlers).max_width(760.0);
                if r.doc.limited {
                    column(vec![
                        label("Some of this file is nested too deeply to show as written: the deepest parts are shown flatter.")
                            .size(12.0)
                            .dim()
                            .wrap()
                            .width(Length::FILL),
                        page,
                    ])
                    .spacing(12.0)
                    .width(Length::FILL)
                } else {
                    page
                }
            }
        };
        let pane = scroll(panel(body).padding(pad).width(Length::FILL))
            .width(self.preview_w.map_or(Length::FILL, Length::Fixed))
            .height(Length::FILL)
            .name("Preview");
        row(vec![area, divider(Axis::Side, "Preview width", Msg::PreviewDivide), pane])
            .width(Length::FILL)
            .height(Length::FILL)
    }

    /// The pointer over a link of the preview (or off one).
    pub(crate) fn preview_hover(&mut self, k: Option<usize>) {
        self.hovered_link =
            k.and_then(|k| self.front_tab().and_then(|t| t.rendered.as_ref()).and_then(|r| r.links.get(k).cloned()));
    }

    /// A link of the preview pressed.
    pub(crate) fn follow_link(&mut self, k: usize) {
        let Some(tab) = self.front_tab() else { return };
        let Some(r) = &tab.rendered else { return };
        let Some(dest) = r.links.get(k).cloned() else { return };
        if let Some(fragment) = dest.strip_prefix('#') {
            let want = percent_decode(fragment).to_lowercase();
            match headings(&r.doc).into_iter().find(|(slug, _)| *slug == want) {
                Some((_, line)) => self.preview_line(line),
                None => self.notice = Some(format!("No heading here is called “{}”.", percent_decode(fragment))),
            }
            return;
        }
        if let Some(scheme) = scheme_of(&dest) {
            if openable(&dest) {
                self.asking_link = Some(dest);
            } else {
                self.notice = Some(format!("Links to “{scheme}:” addresses are not followed from the preview."));
            }
            return;
        }
        // A file beside this one.
        let file = dest.split(['#', '?']).next().unwrap_or("");
        let file = percent_decode(file);
        let Some(base) = tab.path.as_deref().and_then(Path::parent) else {
            self.notice = Some("This document is not saved yet, so a link to a file beside it leads nowhere.".into());
            return;
        };
        let path: PathBuf = if file.is_empty() { tab.path.clone().unwrap_or_default() } else { base.join(&file) };
        if path.is_file() {
            self.open_files(&[path]);
            self.ensure_preview();
        } else {
            self.notice = Some(format!("“{file}” is not there."));
        }
    }

    /// A block of the preview double-clicked, or a heading linked to: the
    /// caret to its first line, and the keyboard back to the text.
    pub(crate) fn preview_line(&mut self, line: usize) {
        self.go_to(&(line + 1).to_string());
        self.focus_turn += 1;
    }

    /// The address asked about: given to the desktop's handler.
    pub(crate) fn open_link(&mut self) {
        if let Some(u) = self.asking_link.take()
            && openable(&u)
        {
            let _ = std::process::Command::new("vergence-open").arg(u).spawn();
        }
    }
}

/// Addresses given to the desktop's handler (after a question): the web, mail, FTP.
pub(crate) fn openable(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    ["http://", "https://", "mailto:", "ftp://"].iter().any(|s| lower.starts_with(s))
}

/// An address's scheme ("https", "javascript"), if it has one: letters,
/// digits, + - . from a letter, then a colon before any slash, ? or #.
fn scheme_of(dest: &str) -> Option<&str> {
    let end = dest.find(':')?;
    let s = &dest[..end];
    let ok = s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && !dest[..end].contains(['/', '?', '#']);
    ok.then_some(s)
}

/// %XX sequences turned back into their bytes (UTF-8; a bad one kept as written).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A heading's name in a link, as GitHub makes it: lowercase, spaces made
/// hyphens, punctuation other than - and _ left out.
pub(crate) fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// The document's headings, anywhere, by their link names (a name used
/// again gets -1, -2, as GitHub's do) and first lines.
fn headings(doc: &Document) -> Vec<(String, usize)> {
    fn walk(blocks: &[Block], out: &mut Vec<(String, usize)>) {
        for b in blocks {
            match &b.kind {
                BlockKind::Heading { text, .. } => {
                    let base = slug(&Inline::plain(text));
                    let used = out.iter().filter(|(s, _)| *s == base || s.starts_with(&format!("{base}-"))).count();
                    let name = if used == 0 { base } else { format!("{base}-{used}") };
                    out.push((name, b.lines.first));
                }
                BlockKind::Quote(inner) => walk(inner, out),
                BlockKind::List { items, .. } => items.iter().for_each(|i| walk(&i.blocks, out)),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.blocks, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_sorted_by_where_they_go() {
        assert_eq!(scheme_of("https://example.com"), Some("https"));
        assert_eq!(scheme_of("javascript:alert(1)"), Some("javascript"));
        assert_eq!(scheme_of("notes/other.md"), None);
        assert_eq!(scheme_of("other.md#a:b"), None, "a colon after the path is not a scheme's");
        assert!(openable("mailto:someone@example.com"));
        assert!(!openable("file:///etc/passwd"));
        assert_eq!(percent_decode("my%20notes.md"), "my notes.md");
        assert_eq!(percent_decode("bad%zz"), "bad%zz");
    }

    #[test]
    fn headings_are_found_by_githubs_names() {
        let doc = vergence_markdown::parse("# Getting Started!\n\ntext\n\n## Getting started\n\n- ### In a list\n");
        let h = headings(&doc);
        assert_eq!(h, vec![("getting-started".into(), 0), ("getting-started-1".into(), 4), ("in-a-list".into(), 6)]);
    }

    #[test]
    fn a_file_too_large_is_not_read() {
        let big = "a".repeat(PREVIEW_MOST + 1);
        assert!(Rendered::of(&big).too_big);
        let r = Rendered::of("[x](https://example.com)\n");
        assert_eq!(r.links, vec!["https://example.com".to_string()]);
    }
}
