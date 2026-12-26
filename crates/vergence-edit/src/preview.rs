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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vergence_markdown::{Block, BlockKind, Document, Inline};
use vergence_widgets::markdown::{self, Handlers, Look, Pic};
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

/// The most pictures one window reads for its previews, and the largest
/// picture file read.
const PICTURES_MOST: usize = 64;
const PICTURE_BYTES_MOST: u64 = 64 * 1024 * 1024;
/// The most pixels across or down a picture is read at.
const PICTURE_PIXELS: u32 = 1600;

/// The pictures a window's previews show, by file: read in the confined
/// decoder (vergence-decode) on a thread of their own, the window woken
/// when one is done.
#[derive(Clone, Default)]
pub(crate) struct Pictures {
    pub got: Arc<Mutex<HashMap<PathBuf, Pic>>>,
    pub done: Arc<AtomicUsize>,
}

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
            self.load_pictures();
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
        self.load_pictures();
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
                let pictures = self.pictures.clone();
                let base = tab.path.as_deref().and_then(Path::parent).map(Path::to_path_buf);
                let handlers = Handlers {
                    on_link: Rc::new(Msg::PreviewLink),
                    on_hover: Some(Rc::new(Msg::PreviewHover)),
                    on_line: Some(Rc::new(Msg::PreviewLine)),
                    picture: Some(Rc::new(move |dest: &str| picture_for(dest, base.as_deref(), &pictures))),
                };
                let page =
                    markdown::view(&r.doc, Look { follow: Some(caret), ..Look::default() }, handlers).max_width(760.0);
                if r.doc.limited {
                    column(vec![
                        label("Some of this file is nested too deeply, or has tables too wide, to show as written: those parts are shown flatter.")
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

    /// The front tab's pictures read, those not read yet (a thread each,
    /// at most PICTURES_MOST for the window).
    pub(crate) fn load_pictures(&mut self) {
        let Some(tab) = self.front_tab() else { return };
        let (Some(r), Some(base)) = (&tab.rendered, tab.path.as_deref().and_then(Path::parent)) else { return };
        let mut dests = Vec::new();
        for b in &r.doc.blocks {
            block_pictures(b, &mut dests);
        }
        let waker = self.waker.clone();
        for dest in dests {
            let Ok(path) = local_picture(&dest, base) else { continue };
            {
                let mut got = self.pictures.got.lock().unwrap_or_else(|e| e.into_inner());
                if got.contains_key(&path) || got.len() >= PICTURES_MOST {
                    continue;
                }
                got.insert(path.clone(), Pic::Waiting);
            }
            let p = self.pictures.clone();
            let waker = waker.clone();
            std::thread::spawn(move || {
                let pic = read_picture(&path);
                p.got.lock().unwrap_or_else(|e| e.into_inner()).insert(path, pic);
                p.done.fetch_add(1, Ordering::Relaxed);
                if let Some(w) = waker {
                    w.wake();
                }
            });
        }
    }

    /// Pictures read since the window last looked: true if any.
    pub(crate) fn pictures_came(&mut self) -> bool {
        let done = self.pictures.done.load(Ordering::Relaxed);
        let came = done != self.pictures_seen;
        self.pictures_seen = done;
        came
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

/// What a preview shows for a picture's address: one from the web is
/// never loaded; one beside the file is shown once read, if it stays in the
/// file's folder.
fn picture_for(dest: &str, base: Option<&Path>, pictures: &Pictures) -> Pic {
    if scheme_of(dest).is_some() {
        return Pic::Not("from the web: not loaded".into());
    }
    let Some(base) = base else { return Pic::Not("this document is not saved yet".into()) };
    match local_picture(dest, base) {
        Ok(path) => pictures.got.lock().unwrap_or_else(|e| e.into_inner()).get(&path).cloned().unwrap_or(Pic::Waiting),
        Err(why) => Pic::Not(why),
    }
}

/// A picture's address as a file in `base`'s folder or below it (after
/// links are followed): never above it, never an absolute path.
fn local_picture(dest: &str, base: &Path) -> Result<PathBuf, String> {
    let rel = percent_decode(dest.split(['#', '?']).next().unwrap_or(""));
    if rel.is_empty() || rel.starts_with('/') {
        return Err("not a file beside this one".into());
    }
    let full = std::fs::canonicalize(base.join(&rel)).map_err(|_| "not found".to_string())?;
    let root = std::fs::canonicalize(base).map_err(|_| "not found".to_string())?;
    if !full.starts_with(&root) {
        return Err("outside this file's folder".into());
    }
    Ok(full)
}

/// A picture file read in the confined decoder, at most PICTURE_PIXELS
/// each way.
fn read_picture(path: &Path) -> Pic {
    match std::fs::metadata(path) {
        Ok(m) if m.len() > PICTURE_BYTES_MOST => return Pic::Not("too large to show".into()),
        Ok(m) if !m.is_file() => return Pic::Not("not a file".into()),
        Err(_) => return Pic::Not("not found".into()),
        _ => {}
    }
    match vergence_decode::decode_file_within(path, PICTURE_PIXELS, PICTURE_PIXELS) {
        Ok(p) => match p.frames.into_iter().next() {
            Some(f) => Pic::Shown(Arc::new(vergence_scene::Image { width: p.width, height: p.height, rgba: f.rgba })),
            None => Pic::Not("no picture in it".into()),
        },
        Err(e) => Pic::Not(format!("could not be shown: {e}")),
    }
}

/// The pictures' addresses in a block and what is in it.
fn block_pictures(b: &Block, out: &mut Vec<String>) {
    fn inline(i: &[Inline], out: &mut Vec<String>) {
        for x in i {
            match x {
                Inline::Image { dest, .. } => out.push(dest.clone()),
                Inline::Link { content: c, .. } | Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => {
                    inline(c, out)
                }
                _ => {}
            }
        }
    }
    match &b.kind {
        BlockKind::Paragraph(i) | BlockKind::Heading { text: i, .. } => inline(i, out),
        BlockKind::Quote(bs) => bs.iter().for_each(|b| block_pictures(b, out)),
        BlockKind::List { items, .. } => items.iter().flat_map(|i| &i.blocks).for_each(|b| block_pictures(b, out)),
        BlockKind::Table { head, rows, .. } => head.iter().chain(rows.iter().flatten()).for_each(|c| inline(c, out)),
        _ => {}
    }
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

    /// A picture is read only from the file's folder or below it: never
    /// above it, never an absolute path, never the web.
    #[test]
    fn pictures_stay_in_the_files_folder() {
        let d = std::env::temp_dir().join(format!("vergence-preview-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("doc/pics")).unwrap();
        std::fs::write(d.join("doc/pics/a.png"), b"x").unwrap();
        std::fs::write(d.join("secret.png"), b"x").unwrap();
        let base = d.join("doc");
        assert!(local_picture("pics/a.png", &base).is_ok());
        assert!(local_picture("pics/a%2Epng", &base).is_ok(), "percent-encoded");
        assert_eq!(local_picture("../secret.png", &base), Err("outside this file's folder".into()));
        assert!(local_picture(&format!("{}", d.join("secret.png").display()), &base).is_err(), "absolute");
        assert!(local_picture("pics/none.png", &base).is_err());
        let pictures = Pictures::default();
        assert!(matches!(picture_for("https://example.com/a.png", Some(&base), &pictures), Pic::Not(_)));
        assert!(matches!(picture_for("pics/a.png", Some(&base), &pictures), Pic::Waiting));
        assert!(matches!(picture_for("pics/a.png", None, &pictures), Pic::Not(_)));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_file_too_large_is_not_read() {
        let big = "a".repeat(PREVIEW_MOST + 1);
        assert!(Rendered::of(&big).too_big);
        let r = Rendered::of("[x](https://example.com)\n");
        assert_eq!(r.links, vec!["https://example.com".to_string()]);
    }
}
