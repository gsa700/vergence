//! Edit's documents in tabs: a document (DocTab), reading files into tabs,
//! the tab in front, files changed on disk read again, the tab events.
//! The window itself (EditWindow, Shared, the Program wiring) is in main.rs.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use vergence_ui::TabEvent;
use vergence_widgets::{TextDoc, Window};

use crate::{EditWindow, cmd, files};

/// A file's modification time and length: changed on disk if these differ.
pub(crate) fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// One document in a tab.
/// A file read as running text rather than code: an untitled document, a
/// name with no extension (not a dotfile), or a prose extension.
pub(crate) fn is_prose(path: Option<&std::path::Path>) -> bool {
    let Some(path) = path else { return true };
    // A dotfile (.zshrc, .gitignore) is configuration, not prose.
    if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.')) {
        return false;
    }
    match path.extension().and_then(|e| e.to_str()) {
        None => true,
        Some(e) => matches!(
            e.to_ascii_lowercase().as_str(),
            "md" | "markdown" | "txt" | "text" | "rst" | "adoc" | "asciidoc" | "org" | "tex"
        ),
    }
}

pub(crate) struct DocTab {
    pub(crate) id: u32,
    pub(crate) doc: TextDoc,
    pub(crate) path: Option<PathBuf>,
    /// "Untitled", "Untitled 2", … for a document never saved.
    pub(crate) untitled: u32,
    pub(crate) read_only: Option<String>,
    /// What its file is written in (encoding.rs).
    pub(crate) encoding: crate::encoding::Encoding,
    /// Tab inserts spaces (from the file's own indenting, or the status line).
    pub(crate) spaces: Option<bool>,
    /// The tab width chosen in the status line for this document (else the setting's).
    pub(crate) tab_width: Option<usize>,
    /// The file as last read or written (step 8: changes on disk are noticed).
    pub(crate) disk: Option<(SystemTime, u64)>,
    /// The file changed on disk while this tab had changes of its own.
    pub(crate) changed_on_disk: bool,
    /// What the file held when it was read or saved here; None: not known.
    pub(crate) content: Option<files::Content>,
    /// The text's language, for its colors (None: plain text), and whether
    /// it was chosen in View > Language (then a new name does not change it).
    pub(crate) lang: Option<vergence_syntax::LangId>,
    pub(crate) lang_chosen: bool,
    /// Its Markdown preview is shown (preview.rs), and the document as last
    /// read for it.
    pub(crate) preview: bool,
    pub(crate) rendered: Option<crate::preview::Rendered>,
    /// Its unsaved text as last kept (session.rs).
    pub(crate) keeping: std::cell::RefCell<crate::session::Keeping>,
}

/// A document's language: by its file's extension, else its first line
/// (a `#!` line, a language's own opening). None: plain text.
pub(crate) fn language_of(path: Option<&Path>, doc: &TextDoc) -> Option<vergence_syntax::LangId> {
    let d = doc.borrow();
    let first = if d.buffer().line_count() > 0 { d.buffer().line(0) } else { "" };
    vergence_syntax::detect(path, first)
}

/// A document's name as shown: its file's, or its number while it has none.
pub(crate) fn name_of(path: Option<&Path>, untitled: u32) -> String {
    match path {
        Some(p) => files::name(p),
        None if untitled <= 1 => "Untitled".into(),
        None => format!("Untitled {untitled}"),
    }
}

impl DocTab {
    /// Whether its file, `now` with another time than when it was read or
    /// saved here, still holds the same (it was touched, or put back): then it
    /// is that one from now on.
    pub(crate) fn only_touched(&mut self, path: &Path, now: Option<crate::keep::Stamp>) -> bool {
        let same = now.is_some_and(|(_, len)| files::holds(path, len, self.content));
        if same {
            self.disk = now;
            self.changed_on_disk = false;
        }
        same
    }

    pub(crate) fn name(&self) -> String {
        name_of(self.path.as_deref(), self.untitled)
    }

    pub(crate) fn modified(&self) -> bool {
        self.doc.borrow().modified()
    }
}

impl EditWindow {
    pub(crate) fn new_tab_id(&self) -> u32 {
        let mut s = self.shared.borrow_mut();
        s.next_tab += 1;
        s.next_tab
    }

    pub(crate) fn untitled_tab(&self) -> DocTab {
        // The lowest number no open Untitled here has.
        let n = (1..).find(|n| !self.tabs.iter().any(|t| t.path.is_none() && t.untitled == *n)).unwrap_or(1);
        DocTab {
            id: self.new_tab_id(),
            doc: TextDoc::new(""),
            path: None,
            untitled: n,
            read_only: None,
            encoding: Default::default(),
            spaces: None,
            tab_width: None,
            disk: None,
            changed_on_disk: false,
            content: None,
            lang: None,
            lang_chosen: false,
            preview: false,
            rendered: None,
            keeping: Default::default(),
        }
    }

    /// A tab for `path`, read in; None (and a notice) if it cannot be.
    pub(crate) fn file_tab(&mut self, path: &Path) -> Option<DocTab> {
        match files::load(path) {
            Ok(l) => {
                files::note_recent(path);
                if l.notice.is_some() {
                    self.notice = l.notice.clone();
                }
                let doc = TextDoc::new(&l.text);
                doc.borrow_mut().mark_saved();
                let spaces = doc.borrow().buffer().uses_tabs().map(|tabs| !tabs);
                let lang = language_of(Some(path), &doc);
                Some(DocTab {
                    id: self.new_tab_id(),
                    doc,
                    path: Some(path.to_path_buf()),
                    untitled: 0,
                    read_only: l.read_only,
                    encoding: l.encoding,
                    spaces,
                    tab_width: None,
                    disk: stamp(path),
                    changed_on_disk: false,
                    content: l.content,
                    lang,
                    lang_chosen: false,
                    preview: false,
                    rendered: None,
                    keeping: Default::default(),
                })
            }
            Err(e) => {
                self.notice = Some(e);
                None
            }
        }
    }

    /// Opens files in tabs here (one already open comes to the front instead).
    pub(crate) fn open_files(&mut self, paths: &[PathBuf]) {
        for p in paths {
            if let Some(t) = self.tabs.iter().find(|t| t.path.as_deref() == Some(p.as_path())) {
                self.front = t.id;
                continue;
            }
            if let Some(t) = self.file_tab(p) {
                // An untouched empty Untitled gives way to the first file.
                let lone = self.tabs.len() == 1
                    && self.tabs[0].path.is_none()
                    && !self.tabs[0].modified()
                    && self.tabs[0].doc.borrow().buffer().bytes() == 0;
                if lone {
                    self.tabs.clear();
                }
                self.front = t.id;
                self.tabs.push(t);
            }
        }
        self.apply_options();
    }

    pub(crate) fn front_tab(&self) -> Option<&DocTab> {
        self.tabs.iter().find(|t| t.id == self.front).or(self.tabs.first())
    }

    pub(crate) fn front_index(&self) -> usize {
        self.tabs.iter().position(|t| t.id == self.front).unwrap_or(0)
    }

    pub(crate) fn doc(&self) -> Option<TextDoc> {
        self.front_tab().map(|t| t.doc.clone())
    }

    /// Open files changed on disk: one without changes of its own is read
    /// again (the caret kept where it was); one with them asks (a strip).
    pub(crate) fn check_disk(&mut self) -> bool {
        let mut changed = false;
        for i in 0..self.tabs.len() {
            let Some(p) = self.tabs[i].path.clone() else { continue };
            let now = stamp(&p);
            if now.is_none() || now == self.tabs[i].disk || self.tabs[i].changed_on_disk {
                continue;
            }
            if self.tabs[i].only_touched(&p, now) {
                continue;
            }
            if self.tabs[i].modified() {
                self.tabs[i].changed_on_disk = true;
            } else {
                self.reload(i);
            }
            changed = true;
        }
        changed
    }

    /// Reads tab `i`'s file again, the caret kept on its line.
    pub(crate) fn reload(&mut self, i: usize) {
        // An encoding other than UTF-8 was found or chosen: kept. UTF-8 is
        // looked at again (the file may no longer be).
        let e = self.tabs[i].encoding;
        self.reload_as(i, (e != crate::encoding::Encoding::Utf8).then_some(e));
    }

    /// Reads tab `i`'s file again in `encoding` (None: the one its bytes say).
    pub(crate) fn reload_as(&mut self, i: usize, encoding: Option<crate::encoding::Encoding>) {
        let Some(p) = self.tabs[i].path.clone() else { return };
        match files::load_as(&p, encoding) {
            Ok(l) => {
                let t = &mut self.tabs[i];
                let mut d = t.doc.borrow_mut();
                let c = d.caret();
                d.set_text(&l.text);
                d.mark_saved();
                d.set_selection(c, c);
                drop(d);
                t.encoding = l.encoding;
                t.read_only = l.read_only;
                t.disk = stamp(&p);
                t.changed_on_disk = false;
                t.content = l.content;
                // Read again for its preview.
                t.rendered = None;
            }
            Err(e) => self.notice = Some(e),
        }
    }

    pub(crate) fn remove_tab(&mut self, id: u32) -> Option<DocTab> {
        let i = self.tabs.iter().position(|t| t.id == id)?;
        let t = self.tabs.remove(i);
        if self.front == id
            && let Some(n) = self.tabs.get(i.min(self.tabs.len().saturating_sub(1)))
        {
            self.front = n.id;
        }
        Some(t)
    }

    pub(crate) fn step_tab(&mut self, by: isize) {
        let n = self.tabs.len() as isize;
        if n > 1 {
            let i = (self.front_index() as isize + by).rem_euclid(n) as usize;
            self.front = self.tabs[i].id;
        }
    }

    pub(crate) fn on_tab(&mut self, event: TabEvent, window: &mut Window) {
        match event {
            TabEvent::Chosen(id) => {
                self.front = id;
                if self.find.is_some() {
                    self.refind();
                }
            }
            TabEvent::Close(id) => self.close_tab(id, window),
            TabEvent::CloseOthers(id) => {
                for t in self.tabs.iter().map(|t| t.id).filter(|t| *t != id).collect::<Vec<_>>() {
                    if !self.closing.contains(&t) {
                        self.closing.push(t);
                    }
                }
                self.go_on_closing(window);
            }
            TabEvent::New => self.run(cmd::NEW_TAB, window),
            TabEvent::Moved { tab, to } => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
                    let t = self.tabs.remove(i);
                    self.tabs.insert((to as usize).min(self.tabs.len()), t);
                }
            }
            TabEvent::Out { tab, .. } => {
                if self.tabs.len() > 1
                    && let Some(t) = self.remove_tab(tab)
                {
                    let mut w = EditWindow::new(self.shared.clone(), vec![t]);
                    w.zoom = self.zoom;
                    w.apply_options();
                    w.hold();
                    self.keep_now();
                    window.open_window(vergence_widgets::window(w));
                }
            }
            TabEvent::Join { tab, into, to } => {
                if let Some(t) = self.remove_tab(tab) {
                    let waker = {
                        let mut s = self.shared.borrow_mut();
                        s.transfers.push((into, to, t));
                        s.windows.iter().find(|(id, _)| *id == into).map(|(_, w)| w.clone())
                    };
                    self.keep_now();
                    if let Some(w) = waker {
                        w.wake();
                    }
                    if self.tabs.is_empty() {
                        window.close();
                    }
                }
            }
            // No sound plays in its tabs.
            TabEvent::Menu { .. } | TabEvent::Mute(_) => {}
        }
        self.keep_soon(window);
    }
}
