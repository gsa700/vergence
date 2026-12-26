//! Edit's saving and closing: saving a tab, the file dialog (Open, Save
//! as) and the name it suggests, closing tabs with the "Save changes?"
//! question. The window itself is in main.rs.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use vergence_widgets::ask::Said;
use vergence_widgets::{Program, Window};

use crate::keep::Stamp;
use crate::{APP_ID, DocTab, EditWindow, files, stamp};

/// An answer to "Save changes?", or to saving over a file changed on disk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Answer {
    Save,
    Discard,
    Cancel,
    /// Over a file that changed on disk: put this text in its place, or save
    /// under another name.
    SaveAnyway,
    SaveAs,
}

/// What came of a save.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Saved {
    Yes,
    /// Not written; the window says why.
    No,
    /// The file changed on disk: asked first (answered() goes on).
    Asked,
}

/// What a file dialog was opened for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Picking {
    Open,
    /// Save tab `tab` under a new name; then close it (the close question's Save).
    SaveAs {
        tab: u32,
        then_close: bool,
    },
}

/// A file dialog open over the window: what for, and where its answer lands.
pub(crate) struct Pick {
    pub(crate) what: Picking,
    pub(crate) answer: Rc<RefCell<Option<Vec<PathBuf>>>>,
}

/// A question open over the window, and what it leads to.
pub(crate) struct Asking {
    tab: u32,
    pub(crate) answer: Rc<Cell<Option<Answer>>>,
    /// The file as it was when asked about: saving anyway is agreed for that
    /// one, not for what may be written there meanwhile.
    seen: Option<Stamp>,
}

impl EditWindow {
    /// Saves tab `id`, asking first if its file changed on disk since it was
    /// read or last saved: looked at now, whether or not the change was
    /// noticed. `agreed`: the file the person said yes to saving over.
    pub(crate) fn save_or_ask_newer(&mut self, id: u32, agreed: Option<Stamp>, window: &mut Window) -> Saved {
        let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) else { return Saved::No };
        let now = t.path.as_deref().and_then(stamp);
        let mut newer = now.is_some() && now != t.disk && now != agreed;
        // Another time, but the same in it: there is nothing to lose.
        if newer && let Some(p) = t.path.clone() {
            newer = !t.only_touched(&p, now);
        }
        // What cannot be written at all is said by the save, with nothing asked.
        if !newer || t.read_only.is_some() || t.encoding.encode(&t.doc.borrow().text()).is_err() {
            return if self.save(id) { Saved::Yes } else { Saved::No };
        }
        t.changed_on_disk = true;
        let name = t.name();
        // One question at a time: its strip says so of this file until then.
        if self.asking.is_some() {
            return Saved::No;
        }
        self.front = id;
        let answer = Rc::new(Cell::new(None));
        let (said, waker) = (answer.clone(), self.waker.clone());
        let q = vergence_widgets::ask::Ask::choices(
            APP_ID,
            &format!("Save over the newer “{}”?", short(&name)),
            "The file changed on disk since it was opened or saved here. Saving anyway loses those changes.",
            &["Save anyway", "Save as…"],
            "Cancel",
        )
        .answer(move |a| {
            said.set(Some(match a {
                Said::Other(0) => Answer::SaveAnyway,
                Said::Other(1) => Answer::SaveAs,
                _ => Answer::Cancel,
            }));
            if let Some(w) = &waker {
                w.wake();
            }
        });
        self.asking = Some(Asking { tab: id, answer, seen: now });
        window.open_window(vergence_widgets::window(q));
        Saved::Asked
    }

    /// Saves tab `id`, over whatever is in its file. False if it could not be
    /// (a notice says why).
    pub(crate) fn save(&mut self, id: u32) -> bool {
        let Some(t) = self.tabs.iter().find(|t| t.id == id) else { return false };
        if t.read_only.is_some() {
            self.notice = Some(format!("{} is open read-only.", t.name()));
            return false;
        }
        let Some(path) = t.path.clone() else { return false };
        let text = t.doc.borrow().text();
        let bytes = match t.encoding.encode(&text) {
            Ok(b) => b,
            Err(c) => {
                // Never a character lost unsaid: the window asks (view.rs).
                self.cannot_hold = Some((id, c));
                return false;
            }
        };
        match files::save(&path, &bytes) {
            Ok(()) => {
                t.doc.borrow_mut().mark_saved();
                files::note_recent(&path);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    t.disk = stamp(&path);
                    t.content = Some(files::content(&bytes));
                    t.changed_on_disk = false;
                }
                // A crash now brings back the file, not the text from before.
                self.settle(id);
                self.keep_now();
                true
            }
            Err(e) => {
                self.notice = Some(e);
                false
            }
        }
    }

    /// Opens the file dialog: Open, or Save as for tab `tab`.
    pub(crate) fn pick(&mut self, what: Picking, window: &mut Window) {
        if self.picking.is_some() {
            // A closing would wait for an answer that never comes.
            if let Picking::SaveAs { then_close: true, .. } = what {
                self.stop_closing();
            }
            return;
        }
        let answer: Rc<RefCell<Option<Vec<PathBuf>>>> = Rc::new(RefCell::new(None));
        let (slot, waker) = (answer.clone(), self.waker.clone());
        let done = move |paths: Vec<PathBuf>| {
            *slot.borrow_mut() = Some(paths);
            if let Some(w) = &waker {
                w.wake();
            }
        };
        let theme = self.theme();
        // The dialog starts in the document's own folder, if it has one.
        let here = match what {
            Picking::Open => self.front_tab(),
            Picking::SaveAs { tab, .. } => self.tabs.iter().find(|t| t.id == tab),
        }
        .and_then(|t| t.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)));
        let dialog = match what {
            Picking::Open => vergence_widgets::filedialog::FileDialog::open(APP_ID, "Open", theme, done).filters(vec![
                vergence_widgets::filedialog::Filter::new("All files", &[]),
                // Every kind of text: scripts, Markdown, TOML, source code (files milestone 1).
                vergence_widgets::filedialog::Filter::of_types("Text files", &["text/plain"]),
            ]),
            Picking::SaveAs { tab, .. } => {
                let name = self.tabs.iter().find(|t| t.id == tab).map_or_else(|| "Untitled.txt".into(), suggested_name);
                vergence_widgets::filedialog::FileDialog::save(APP_ID, "Save as", &name, theme, done)
            }
        };
        let dialog = match here {
            Some(d) => dialog.folder(&d),
            None => dialog,
        };
        self.picking = Some(Pick { what, answer });
        window.open_window(vergence_widgets::window(dialog));
    }

    /// The file dialog answered (nothing: cancelled).
    pub(crate) fn picked(&mut self, what: Picking, paths: Vec<PathBuf>, window: &mut Window) {
        match what {
            Picking::Open => self.open_files(&paths),
            Picking::SaveAs { tab, then_close } => {
                let Some(p) = paths.into_iter().next() else {
                    // Cancelled: a close waiting on it stops.
                    if then_close {
                        self.stop_closing();
                    }
                    return;
                };
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
                    // Another file: the dialog has asked about replacing it as
                    // it is. The same one: a change on disk is still asked about.
                    let same = t.path.as_ref().is_some_and(|old| {
                        *old == p
                            || std::fs::canonicalize(old)
                                .ok()
                                .is_some_and(|o| std::fs::canonicalize(&p).ok() == Some(o))
                    });
                    if !same {
                        t.disk = stamp(&p);
                        t.content = None;
                        t.changed_on_disk = false;
                    }
                    // A new name may mean a new language (notes.txt saved as
                    // notes.py), unless one was chosen by hand.
                    if !t.lang_chosen {
                        t.lang = crate::tab::language_of(Some(&p), &t.doc);
                    }
                    t.path = Some(p);
                    t.read_only = None;
                }
                let saved = self.save_or_ask_newer(tab, None, window);
                if then_close {
                    self.saved_to_close(tab, saved, window);
                }
                self.apply_options();
            }
        }
    }

    /// Saves tab `id`, asking where first if it has never been saved.
    pub(crate) fn save_or_ask(&mut self, id: u32, window: &mut Window) {
        let untitled = self.tabs.iter().any(|t| t.id == id && t.path.is_none());
        if untitled {
            self.pick(Picking::SaveAs { tab: id, then_close: false }, window);
        } else {
            self.save_or_ask_newer(id, None, window);
        }
    }

    /// A save made for closing tab `id` came to its end: the tab goes and the
    /// closing goes on, or stops. Asked about: the answer decides.
    fn saved_to_close(&mut self, id: u32, saved: Saved, window: &mut Window) {
        match saved {
            Saved::Yes => {
                self.closing.retain(|t| *t != id);
                self.let_go(id);
                self.go_on_closing(window);
            }
            Saved::No => self.stop_closing(),
            Saved::Asked => {}
        }
    }

    /// Closes tab `id` (asking first if it has changes); the window goes
    /// with its last tab.
    pub(crate) fn close_tab(&mut self, id: u32, window: &mut Window) {
        if !self.closing.contains(&id) {
            self.closing.push(id);
        }
        self.go_on_closing(window);
    }

    /// Works through the tabs to close: those without changes go at once;
    /// the first with changes is asked about.
    pub(crate) fn go_on_closing(&mut self, window: &mut Window) {
        if self.asking.is_some() {
            return;
        }
        while let Some(&id) = self.closing.first() {
            match self.tabs.iter().find(|t| t.id == id) {
                Some(t) if t.modified() => {
                    self.front = id;
                    let answer = Rc::new(Cell::new(None));
                    let (said, waker) = (answer.clone(), self.waker.clone());
                    let q = vergence_widgets::ask::save_changes(APP_ID, &t.name()).answer(move |a| {
                        said.set(Some(match a {
                            Said::Save => Answer::Save,
                            Said::Go => Answer::Discard,
                            Said::Stay | Said::Other(_) => Answer::Cancel,
                        }));
                        if let Some(w) = &waker {
                            w.wake();
                        }
                    });
                    self.asking = Some(Asking { tab: id, answer, seen: None });
                    window.open_window(vergence_widgets::window(q));
                    return;
                }
                _ => {
                    self.closing.remove(0);
                    self.let_go(id);
                }
            }
        }
        if self.tabs.is_empty() || self.closing_window {
            self.closing_window = false;
            window.close();
        }
    }

    /// The question about a tab was answered.
    pub(crate) fn answered(&mut self, a: Answer, window: &mut Window) {
        let Some(asking) = self.asking.take() else { return };
        match a {
            Answer::Cancel => {
                self.stop_closing();
            }
            // Never saved: where to, first; the closing goes on after.
            Answer::Save if self.tabs.iter().any(|t| t.id == asking.tab && t.path.is_none()) => {
                self.pick(Picking::SaveAs { tab: asking.tab, then_close: true }, window);
            }
            Answer::Save | Answer::SaveAnyway => {
                let saved = self.save_or_ask_newer(asking.tab, asking.seen, window);
                // Asked as a plain save: the tab stays, unless its window was
                // asked to close since.
                if self.closing.contains(&asking.tab) {
                    self.saved_to_close(asking.tab, saved, window);
                } else {
                    // Another tab may have been, and waited for the answer.
                    self.go_on_closing(window);
                }
            }
            Answer::SaveAs => {
                let then_close = self.closing.contains(&asking.tab);
                self.pick(Picking::SaveAs { tab: asking.tab, then_close }, window);
            }
            Answer::Discard => {
                self.settle(asking.tab);
                self.saved_to_close(asking.tab, Saved::Yes, window);
            }
        }
    }
}

/// The name the Save dialog suggests: the file's own, or for a new
/// document its first words (as TextEdit does), else "Untitled".
pub(crate) fn suggested_name(t: &DocTab) -> String {
    if let Some(p) = &t.path {
        return files::name(p);
    }
    let doc = t.doc.borrow();
    let first = doc.buffer().lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let clean: String = first
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let mut name = String::new();
    for w in words {
        if name.chars().count() + w.chars().count() > 40 {
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(w);
    }
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
    if name.is_empty() { format!("{}.txt", t.name()) } else { format!("{name}.txt") }
}

/// A name as a question shows it: a long one without its middle, as the
/// question's window does not grow with its words.
fn short(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    if c.len() <= 40 {
        return name.to_string();
    }
    let part = |c: &[char]| c.iter().collect::<String>();
    format!("{}…{}", part(&c[..26]), part(&c[c.len() - 13..]))
}
