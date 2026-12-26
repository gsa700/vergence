//! Edit's window kept for next time (keep.rs writes and reads the file):
//! what a window keeps, writing it soon after changes, a window put back
//! as it was. The window itself is in main.rs.

use std::sync::Arc;

use vergence_widgets::{TextDoc, Window};

use crate::{DocTab, EditWindow, KEEP_AFTER, KEEP_TIMER, RETRY_TIMER, Shared, SharedRef, keep, stamp};

/// What a window closing for an exit keeps: its tabs as they were when it was
/// asked to close, though each goes from the window as its question is answered.
pub(crate) struct Leaving {
    front: u32,
    /// Each tab's id, and once it is gone what is kept of it (until then: as it is now).
    tabs: Vec<(u32, Option<keep::TabSnap>)>,
}

/// A tab's unsaved text as last kept: made again only when the text changed.
#[derive(Default)]
pub(crate) struct Keeping {
    /// The document's revision and line endings that text is of.
    of: Option<(u64, vergence_widgets::edit::Ending)>,
    text: Option<Arc<str>>,
    rev: u64,
    loaded: Option<keep::Kept>,
}

/// What is kept of a tab; None: nothing (an untitled document left empty).
fn tab_snap(t: &DocTab) -> Option<keep::TabSnap> {
    if t.path.is_none() && !t.modified() {
        return None;
    }
    let d = t.doc.borrow();
    let c = d.caret();
    let mut k = t.keeping.borrow_mut();
    if !d.modified() {
        *k = Keeping { rev: k.rev, ..Keeping::default() };
    } else if k.of != Some((d.revision(), d.buffer().ending())) {
        k.of = Some((d.revision(), d.buffer().ending()));
        k.text = Some(d.text().into());
        k.rev += 1;
    }
    Some(keep::TabSnap {
        id: t.id,
        rev: k.rev,
        loaded: k.loaded.clone(),
        path: t.path.clone(),
        untitled: t.untitled,
        text: k.text.clone(),
        disk: (d.modified() && t.path.is_some()).then_some(t.disk),
        caret: (c.line, c.col),
        encoding: t.encoding.key().to_string(),
        preview: t.preview,
    })
}

/// What a window says of unsaved work that could not be read at the start.
pub(crate) fn unread_words(unread: &[keep::Unread]) -> Option<String> {
    let at = &unread.first()?.at;
    if let [keep::Unread { of: Some((path, untitled)), .. }] = unread {
        let name = crate::tab::name_of(path.as_deref(), *untitled);
        return Some(format!(
            "The unsaved changes in “{name}” could not be read back. They were put aside, not removed: {}",
            vergence_widgets::files::tilde(at)
        ));
    }
    // A text alone, no list to say whose it is: ended before there was one.
    if unread.len() == 1 && !at.to_string_lossy().ends_with("-session") {
        return Some(format!(
            "Unsaved work from last time could not be brought back. It was put aside, not removed: {}",
            vergence_widgets::files::tilde(at)
        ));
    }
    // The list alone: it named no unsaved text.
    if unread.len() == 1 {
        return Some(format!(
            "What Edit had open last time could not be read back. The list was put aside, not removed: {}",
            vergence_widgets::files::tilde(at)
        ));
    }
    Some(format!(
        "Unsaved work from last time could not be read back. \
         It was put aside, not removed: the files named “unread-…” in {}",
        vergence_widgets::files::tilde(at.parent()?)
    ))
}

impl Shared {
    /// Writes what every window keeps: those open, those made but not open
    /// yet, and those of the last run still to come. A tab on its way to
    /// another window is that window's already: it is never in neither.
    pub(crate) fn keep(&mut self) {
        let settled = std::mem::take(&mut self.settled);
        let mut all = self.snaps.clone();
        for (into, _, t) in &self.transfers {
            let Some(snap) = tab_snap(t) else { continue };
            match all.iter_mut().find(|(id, _)| id == into) {
                Some((_, w)) => w.tabs.push(snap),
                None => all.push((*into, keep::WindowSnap { tabs: vec![snap], ..Default::default() })),
            }
        }
        let coming = self.held.iter().map(|(_, w)| w).chain(&self.pending).cloned();
        let all: Vec<keep::WindowSnap> = all
            .into_iter()
            .map(|(_, w)| w)
            .chain(coming)
            .filter(|w| !w.tabs.is_empty() || !w.token.is_empty())
            .collect();
        let windows: Vec<vergence_widgets::Waker> = self.windows.iter().map(|(_, w)| w.clone()).collect();
        self.keeper.save(all, settled, move || windows.iter().for_each(|w| w.wake()));
    }
}

impl EditWindow {
    /// What this window keeps for next time (keep.rs).
    pub(crate) fn snap(&self) -> keep::WindowSnap {
        let now = |t: &DocTab| Some((t.id, tab_snap(t)?));
        let (front, tabs): (u32, Vec<(u32, keep::TabSnap)>) = match &self.leaving {
            None => (self.front, self.tabs.iter().filter_map(now).collect()),
            Some(l) => {
                let asked = l.tabs.iter().filter_map(|(id, gone)| match gone {
                    Some(snap) => Some((*id, snap.clone())),
                    None => self.tabs.iter().find(|t| t.id == *id).and_then(now),
                });
                // One come since (a file handed over).
                let since = self.tabs.iter().filter(|t| !l.tabs.iter().any(|(id, _)| *id == t.id)).filter_map(now);
                (l.front, asked.chain(since).collect())
            }
        };
        let front = tabs.iter().position(|(id, _)| *id == front).unwrap_or(0);
        let tabs = tabs.into_iter().map(|(_, t)| t).collect();
        let preview_width = self.preview_w.map(|w| w.round() as u32);
        keep::WindowSnap { token: self.token.clone(), front, tabs, preview_width }
    }

    /// The window is asked to close for an exit: what it keeps is its tabs as
    /// they are now, each less its unsaved text once that is answered for.
    pub(crate) fn leave(&mut self) {
        self.leaving.get_or_insert_with(|| Leaving {
            front: self.front,
            tabs: self.tabs.iter().map(|t| (t.id, None)).collect(),
        });
    }

    /// Tab `id` goes from the window, saved or its changes thrown away. At an
    /// exit its file comes back in the next session, as it is on disk.
    pub(crate) fn let_go(&mut self, id: u32) {
        let gone = self.remove_tab(id);
        let (Some(l), Some(t)) = (self.leaving.as_mut(), gone) else { return };
        if t.path.is_none() {
            l.tabs.retain(|(i, _)| *i != id);
        } else if let Some(slot) = l.tabs.iter_mut().find(|(i, _)| *i == id) {
            slot.1 = tab_snap(&t).map(|s| keep::TabSnap { text: None, disk: None, loaded: None, ..s });
        }
    }

    /// Tab `id`'s unsaved text is answered for, saved or thrown away: what is
    /// kept of it goes with the next `keep_now`, also with no room for a new list.
    pub(crate) fn settle(&mut self, id: u32) {
        let loaded = self.tabs.iter().find(|t| t.id == id).and_then(|t| t.keeping.borrow().loaded.clone());
        self.shared.borrow_mut().settled.push((id, loaded.map(|k| k.name)));
    }

    /// The closing asked for stops: what is still open stays open.
    pub(crate) fn stop_closing(&mut self) {
        self.closing.clear();
        self.closing_window = false;
        self.leaving = None;
    }

    /// Writes what every window keeps, this one's as it is now.
    pub(crate) fn keep_now(&mut self) {
        self.keep_pending = false;
        let Some(me) = self.me else { return };
        let snap = self.snap();
        let held = self.held.take();
        let mut s = self.shared.borrow_mut();
        s.held.retain(|(k, _)| Some(*k) != held);
        match s.snaps.iter_mut().find(|(id, _)| *id == me) {
            Some(slot) => slot.1 = snap,
            None => s.snaps.push((me, snap)),
        }
        s.keep();
    }

    /// While keeping fails, one window (the first) tries again every few
    /// seconds: nothing else would, with nothing typed. True if what this
    /// window says of it changed.
    pub(crate) fn watch_keeping(&mut self, window: &mut Window) -> bool {
        let s = self.shared.borrow();
        let first = s.windows.first().is_some_and(|(id, _)| Some(*id) == self.me);
        if first && !self.retrying && s.keeper.failing() {
            self.retrying = true;
            window.wake_at(RETRY_TIMER, std::time::Instant::now() + keep::RETRY);
        }
        drop(s);
        let words = self.not_kept_words();
        let changed = words != self.not_kept_said;
        self.not_kept_said = words;
        changed
    }

    /// The strip for unsaved work in this window that is not being kept.
    pub(crate) fn not_kept_words(&self) -> Option<String> {
        let (why, docs) = self.shared.borrow().keeper.not_kept()?;
        let lost = self.tabs.iter().filter(|t| t.modified() && docs.contains(&t.id));
        let mut names: Vec<String> = lost.map(|t| format!("“{}”", t.name())).collect();
        let more = names.len().saturating_sub(3);
        names.truncate(3);
        if more > 0 {
            names.push(format!("{more} more"));
        }
        let last = names.pop()?;
        let names = if names.is_empty() { last } else { format!("{} and {last}", names.join(", ")) };
        Some(format!(
            "Edit cannot keep a copy of the unsaved changes in {names}. {why} \
             A crash or a power cut would lose them, so save them soon."
        ))
    }

    /// This window is made but has no number yet, so it cannot keep anything
    /// itself: what it holds is kept for it until it does.
    pub(crate) fn hold(&mut self) {
        let key = self.new_tab_id();
        self.shared.borrow_mut().held.push((key, self.snap()));
        self.held = Some(key);
    }

    /// What is kept is written a second from now (once, however many changes).
    pub(crate) fn keep_soon(&mut self, window: &mut Window) {
        if !self.keep_pending {
            self.keep_pending = true;
            window.wake_at(KEEP_TIMER, std::time::Instant::now() + KEEP_AFTER);
        }
    }

    /// A tab for a kept text its file holds already.
    fn saved_tab(&mut self, t: &keep::TabSnap) -> Option<DocTab> {
        let (text, path) = (t.text.as_deref()?, t.path.as_deref()?);
        stamp(path)?;
        let encoding = crate::encoding::Encoding::from_key(&t.encoding).unwrap_or_default();
        if crate::files::load_as(path, Some(encoding)).ok()?.text != text {
            return None;
        }
        self.file_tab(path).filter(|tab| tab.doc.borrow().text() == text)
    }

    /// A window as it was kept: its token, its files, its unsaved texts.
    pub(crate) fn from_snap(shared: SharedRef, snap: &keep::WindowSnap) -> EditWindow {
        let mut w = EditWindow::new(shared, Vec::new());
        w.tabs.clear();
        w.token = snap.token.clone();
        for t in &snap.tabs {
            // Saved after all, and ended before that was kept: the file has the text.
            let saved = w.saved_tab(t);
            let tab = match (&t.text, &t.path) {
                _ if saved.is_some() => saved,
                // Unsaved work: its text, marked as not saved.
                (Some(text), path) => {
                    let doc = TextDoc::new(text);
                    // Changed since that text was made from it: asked about, as while open.
                    let now = path.as_deref().and_then(stamp);
                    let disk = t.disk.unwrap_or(now);
                    doc.borrow_mut().mark_unsaved();
                    let spaces = doc.borrow().buffer().uses_tabs().map(|tabs| !tabs);
                    let lang = crate::tab::language_of(path.as_deref(), &doc);
                    let of = Some((doc.borrow().revision(), doc.borrow().buffer().ending()));
                    let keeping = Keeping { of, text: Some(text.clone()), rev: t.rev, loaded: t.loaded.clone() };
                    Some(DocTab {
                        id: w.new_tab_id(),
                        doc,
                        path: path.clone(),
                        untitled: t.untitled,
                        read_only: None,
                        encoding: crate::encoding::Encoding::from_key(&t.encoding).unwrap_or_default(),
                        spaces,
                        tab_width: None,
                        disk,
                        changed_on_disk: now.is_some() && now != disk,
                        content: None,
                        lang,
                        lang_chosen: false,
                        preview: false,
                        rendered: None,
                        keeping: keeping.into(),
                    })
                }
                (None, Some(p)) => w.file_tab(p),
                (None, None) => None,
            };
            if let Some(mut tab) = tab {
                let caret = vergence_widgets::edit::Pos::new(t.caret.0, t.caret.1);
                tab.doc.borrow_mut().set_selection(caret, caret);
                tab.preview = t.preview;
                w.tabs.push(tab);
            }
        }
        if w.tabs.is_empty() {
            let t = w.untitled_tab();
            w.tabs.push(t);
        }
        w.front = w.tabs.get(snap.front).or(w.tabs.first()).map_or(0, |t| t.id);
        w.preview_w = snap.preview_width.map(|pw| pw as f32);
        w.apply_options();
        w.ensure_preview();
        w
    }
}
