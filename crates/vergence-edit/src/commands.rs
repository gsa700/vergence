//! Edit's commands: their numbers, what each does, the app menu's list
//! of them, and the keys that run them. The window itself is in main.rs.

use vergence_ui::{AppCommand as C, Role};
use vergence_widgets::{Input, Program, Window};

use crate::{APP_ID, EditWindow, Picking, ZOOM_MAX, ZOOM_MIN};

pub(crate) mod cmd {
    pub const NEW_WINDOW: u32 = 1;
    pub const NEW_TAB: u32 = 2;
    pub const OPEN: u32 = 3;
    pub const SAVE: u32 = 4;
    pub const SAVE_AS: u32 = 5;
    pub const CLOSE_TAB: u32 = 6;
    pub const UNDO: u32 = 10;
    pub const REDO: u32 = 11;
    pub const CUT: u32 = 12;
    pub const COPY: u32 = 13;
    pub const PASTE: u32 = 14;
    pub const SELECT_ALL: u32 = 15;
    pub const FIND: u32 = 16;
    pub const FIND_NEXT: u32 = 17;
    pub const FIND_PREV: u32 = 18;
    pub const REPLACE: u32 = 19;
    pub const ZOOM_IN: u32 = 20;
    pub const ZOOM_OUT: u32 = 21;
    pub const ZOOM_RESET: u32 = 22;
    pub const LINE_NUMBERS: u32 = 23;
    pub const WRAP: u32 = 24;
    pub const INVISIBLES: u32 = 25;
    pub const PREVIEW: u32 = 26;
    pub const NEXT_TAB: u32 = 30;
    pub const PREV_TAB: u32 = 31;
    pub const GO_TO_LINE: u32 = 32;
    /// The Lines section (editor milestone 2).
    pub const LINE_UP: u32 = 50;
    pub const LINE_DOWN: u32 = 51;
    pub const LINE_DUPLICATE: u32 = 52;
    pub const LINE_DELETE: u32 = 53;
    pub const LINE_JOIN: u32 = 54;
    pub const LINE_SORT: u32 = 55;
    pub const LINE_DEDUPE: u32 = 56;
    pub const LINE_TRIM: u32 = 57;
    pub const LINE_INDENT: u32 = 58;
    /// Change case (editor milestone 3).
    pub const CASE_UPPER: u32 = 60;
    pub const CASE_LOWER: u32 = 61;
    pub const CASE_TITLE: u32 = 62;
    pub const SETTINGS: u32 = 40;
    pub const ABOUT: u32 = 41;
    /// Open Recent (editor milestone 3): Clear, then each file (RECENT + its place).
    pub const RECENT_CLEAR: u32 = 290;
    pub const RECENT: u32 = 300;
    /// View > Language: Plain Text, then each language in the registry's
    /// order (LANGUAGE + 1 + its index).
    pub const LANGUAGE: u32 = 100;
}

/// The most files Open Recent lists.
const RECENT_MOST: usize = 10;

/// The desktop's recent files Edit opens (text by name, else by its first
/// bytes), that are still there, newest first.
fn recent_texts() -> Vec<std::path::PathBuf> {
    vergence_widgets::files::recent_files()
        .into_iter()
        .filter(|p| p.is_file())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mime = vergence_types::of_name(&name).unwrap_or_else(|| vergence_types::of_file(p));
            vergence_types::is_a(mime, "text/plain")
        })
        .take(RECENT_MOST)
        .collect()
}

/// The longest menu line the bus takes, in bytes (vergence-protocol
/// commands.rs MAX_LABEL): a longer one ends the connection.
const LABEL_MOST: usize = 80;

/// "notes.txt — ~/Documents", its folder cut from the left ("…/deep/folder")
/// and then its name from the right so the line fits [`LABEL_MOST`].
fn recent_label(name: &str, dir: &str) -> String {
    let sep = " \u{2014} ";
    let fits = |s: &str| s.len() <= LABEL_MOST;
    let whole = format!("{name}{sep}{dir}");
    if fits(&whole) {
        return whole;
    }
    // The end of the folder says the most: keep it, cut before.
    let room = LABEL_MOST.saturating_sub(name.len() + sep.len() + '\u{2026}'.len_utf8());
    if room >= 8 {
        let mut k = dir.len() - room.min(dir.len());
        while !dir.is_char_boundary(k) {
            k += 1;
        }
        return format!("{name}{sep}\u{2026}{}", &dir[k..]);
    }
    let mut k = LABEL_MOST - '\u{2026}'.len_utf8();
    while !name.is_char_boundary(k) {
        k -= 1;
    }
    format!("{}\u{2026}", &name[..k])
}

impl EditWindow {
    /// The menu's commands, as the app's own keys too.
    pub(crate) fn run(&mut self, id: u32, window: &mut Window) {
        let doc = self.doc();
        match id {
            cmd::NEW_WINDOW => {
                window.open_window(vergence_widgets::window(EditWindow::new(self.shared.clone(), Vec::new())))
            }
            cmd::NEW_TAB => {
                let t = self.untitled_tab();
                self.front = t.id;
                self.tabs.push(t);
                self.apply_options();
            }
            cmd::OPEN => self.pick(Picking::Open, window),
            cmd::SAVE => self.save_or_ask(self.front, window),
            cmd::SAVE_AS => self.pick(Picking::SaveAs { tab: self.front, then_close: false }, window),
            cmd::CLOSE_TAB => self.close_tab(self.front, window),
            cmd::UNDO => {
                if let Some(d) = doc {
                    d.borrow_mut().undo();
                }
            }
            cmd::REDO => {
                if let Some(d) = doc {
                    d.borrow_mut().redo();
                }
            }
            cmd::CUT | cmd::COPY => {
                if let Some(d) = doc {
                    let text = d.borrow().selected_text();
                    if !text.is_empty() {
                        window.copy(&text);
                        if id == cmd::CUT {
                            d.borrow_mut().insert("");
                        }
                    }
                }
            }
            cmd::PASTE => window.paste(),
            cmd::SELECT_ALL => {
                if let Some(d) = doc {
                    d.borrow_mut().select_all();
                }
            }
            cmd::ZOOM_IN => self.set_zoom(self.zoom * 1.1),
            cmd::ZOOM_OUT => self.set_zoom(self.zoom / 1.1),
            cmd::ZOOM_RESET => self.set_zoom(1.0),
            cmd::LINE_NUMBERS => self.toggle_setting("line-numbers", true),
            cmd::WRAP => self.toggle_setting("wrap", true),
            cmd::INVISIBLES => self.toggle_setting("invisibles", false),
            cmd::PREVIEW => self.toggle_preview(),
            cmd::FIND => self.open_find(false),
            cmd::GO_TO_LINE => {
                self.goto = Some(String::new());
                self.focus_turn += 1;
            }
            cmd::REPLACE => self.open_find(true),
            cmd::FIND_NEXT | cmd::FIND_PREV => {
                if self.find.is_none() {
                    self.open_find(false);
                }
                self.find_step(id == cmd::FIND_PREV);
            }
            cmd::LINE_UP..=cmd::LINE_TRIM => {
                use vergence_widgets::LineCommand as L;
                let c = match id {
                    cmd::LINE_UP => L::MoveUp,
                    cmd::LINE_DOWN => L::MoveDown,
                    cmd::LINE_DUPLICATE => L::Duplicate,
                    cmd::LINE_DELETE => L::Delete,
                    cmd::LINE_JOIN => L::Join,
                    cmd::LINE_SORT => L::Sort,
                    cmd::LINE_DEDUPE => L::RemoveDuplicates,
                    _ => L::TrimTrailing,
                };
                if let Some(d) = doc {
                    d.borrow_mut().line_command(c);
                }
            }
            cmd::LINE_INDENT => {
                // To whatever the document now uses (the status line says which).
                let spaces = doc.as_ref().is_some_and(|d| d.borrow().options().spaces);
                self.indent_choice(if spaces { 5 } else { 6 });
            }
            cmd::CASE_UPPER..=cmd::CASE_TITLE => {
                use vergence_widgets::Case;
                let to = match id {
                    cmd::CASE_UPPER => Case::Upper,
                    cmd::CASE_LOWER => Case::Lower,
                    _ => Case::Title,
                };
                if let Some(d) = doc {
                    d.borrow_mut().change_case(to);
                }
            }
            cmd::RECENT_CLEAR => vergence_widgets::files::clear_recent(),
            n if (cmd::RECENT..cmd::RECENT + RECENT_MOST as u32).contains(&n) => {
                if let Some(p) = recent_texts().get((n - cmd::RECENT) as usize) {
                    self.open_files(std::slice::from_ref(p));
                }
            }
            cmd::NEXT_TAB => self.step_tab(1),
            cmd::PREV_TAB => self.step_tab(-1),
            cmd::SETTINGS => self.open_settings(window),
            n if (cmd::LANGUAGE..=cmd::LANGUAGE + vergence_syntax::languages().len() as u32).contains(&n) => {
                let lang = (n > cmd::LANGUAGE).then(|| vergence_syntax::LangId((n - cmd::LANGUAGE - 1) as u16));
                self.set_language(lang);
            }
            cmd::ABOUT => {
                let about = vergence_widgets::about::About::new(
                    APP_ID,
                    "Edit",
                    env!("CARGO_PKG_VERSION"),
                    "A plain-text editor: tabs, line numbers, wrapping, undo; patterns in Find, line commands, change case, invisible characters, Open Recent; a Markdown file's preview beside it; UTF-8, UTF-16 and Western encodings; files saved whole or not at all.",
                    self.theme(),
                );
                window.open_window(vergence_widgets::window(about));
            }
            _ => {}
        }
    }

    pub(crate) fn on_commands(&self) -> Option<(bool, Vec<C>)> {
        let (undo, redo, selected, editable) = match self.front_tab() {
            Some(t) => {
                let d = t.doc.borrow();
                let (a, b) = d.selection();
                (d.can_undo(), d.can_redo(), a != b, t.read_only.is_none())
            }
            None => (false, false, false, false),
        };
        let lang = self.front_tab().and_then(|t| t.lang);
        let mut list = vec![
            C::role(cmd::NEW_TAB, Role::NewTab).featured(),
            C::role(cmd::NEW_WINDOW, Role::NewWindow),
            C::role(cmd::OPEN, Role::Open).featured(),
            C::role(cmd::SAVE, Role::Save).enabled(editable).featured(),
            C::role(cmd::SAVE_AS, Role::SaveAs),
            C::role(cmd::CLOSE_TAB, Role::CloseTab),
            C::role(cmd::UNDO, Role::Undo).enabled(undo && editable),
            C::role(cmd::REDO, Role::Redo).enabled(redo && editable),
            C::role(cmd::CUT, Role::Cut).enabled(selected && editable),
            C::role(cmd::COPY, Role::Copy).enabled(selected),
            C::role(cmd::PASTE, Role::Paste).enabled(editable),
            C::role(cmd::SELECT_ALL, Role::SelectAll),
            C::role(cmd::FIND, Role::Find).featured(),
            C::role(cmd::FIND_NEXT, Role::FindNext),
            C::own(cmd::FIND_PREV, "Edit", "Find previous", "Ctrl+Shift+G"),
            C::role(cmd::REPLACE, Role::Replace).enabled(editable),
            C::own(cmd::GO_TO_LINE, "Edit", "Go to line…", "Ctrl+L"),
            // The app menu's "− 100% +" Text size row, as the terminal's
            // (see app settings milestone 1): for now, this window; the lasting
            // size is the editor's own settings window's.
            C::role(cmd::ZOOM_OUT, Role::ZoomOut).enabled(self.zoom > ZOOM_MIN + 0.001).featured(),
            C {
                label: format!("{}%", (self.zoom * 100.0).round()),
                ..C::role(cmd::ZOOM_RESET, Role::ZoomReset).featured()
            },
            C::role(cmd::ZOOM_IN, Role::ZoomIn).enabled(self.zoom < ZOOM_MAX - 0.001).featured(),
            C::own(cmd::LINE_NUMBERS, "View", "Line numbers", "").checked(self.flag("line-numbers", true)).featured(),
            C::own(cmd::WRAP, "View", "Wrap lines", "").checked(self.flag("wrap", true)),
            C::own(cmd::INVISIBLES, "View", "Show invisible characters", "").checked(self.flag("invisibles", false)),
            C::own(cmd::PREVIEW, "View", "Markdown preview", "")
                .checked(self.front_tab().is_some_and(|t| t.preview))
                .enabled(self.front_tab().is_some_and(crate::preview::is_markdown)),
            C::own(cmd::LANGUAGE, "Language", "Plain Text", "").checked(lang.is_none()),
            C::own(cmd::LINE_UP, "Lines", "Move line up", "Alt+Up").enabled(editable),
            C::own(cmd::LINE_DOWN, "Lines", "Move line down", "Alt+Down").enabled(editable),
            C::own(cmd::LINE_DUPLICATE, "Lines", "Duplicate line", "Ctrl+Shift+D").enabled(editable),
            C::own(cmd::LINE_DELETE, "Lines", "Delete line", "Ctrl+Shift+K").enabled(editable),
            C::own(cmd::LINE_JOIN, "Lines", "Join lines", "Ctrl+J").enabled(editable),
            C::own(cmd::LINE_SORT, "Lines", "Sort lines", "").enabled(editable),
            C::own(cmd::LINE_DEDUPE, "Lines", "Remove duplicate lines", "").enabled(editable),
            C::own(cmd::LINE_TRIM, "Lines", "Trim trailing spaces", "").enabled(editable),
            C::own(cmd::LINE_INDENT, "Lines", "Convert indentation", "").enabled(editable),
            C::own(cmd::CASE_UPPER, "Change case", "UPPERCASE", "").enabled(editable),
            C::own(cmd::CASE_LOWER, "Change case", "lowercase", "").enabled(editable),
            C::own(cmd::CASE_TITLE, "Change case", "Title Case", "").enabled(editable),
            C::role(cmd::NEXT_TAB, Role::NextTab),
            C::role(cmd::PREV_TAB, Role::PreviousTab),
            C::role(cmd::SETTINGS, Role::Settings),
            C::role(cmd::ABOUT, Role::About),
        ];
        // Open Recent: the desktop's recent text files, or why there are none.
        let recent = if vergence_widgets::files::recent_on() { recent_texts() } else { Vec::new() };
        if !vergence_widgets::files::recent_on() {
            list.push(C::own(cmd::RECENT, "Open Recent", vergence_widgets::files::RECENT_OFF, "").enabled(false));
        } else if recent.is_empty() {
            list.push(C::own(cmd::RECENT, "Open Recent", "Nothing opened or saved yet", "").enabled(false));
        }
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        for (i, p) in recent.iter().enumerate() {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let dir = p.parent().map(|d| match home.as_deref().and_then(|h| d.strip_prefix(h).ok()) {
                Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
                Some(rest) => format!("~/{}", rest.display()),
                None => d.display().to_string(),
            });
            let label = recent_label(&name, &dir.unwrap_or_default());
            list.push(C::own(cmd::RECENT + i as u32, "Open Recent", &label, ""));
        }
        list.push(C::own(cmd::RECENT_CLEAR, "Open Recent", "Clear recent files", "").enabled(!recent.is_empty()));
        // View > Language: every language the registry has (built in or added).
        for (i, l) in vergence_syntax::languages().iter().enumerate() {
            let id = vergence_syntax::LangId(i as u16);
            list.push(C::own(cmd::LANGUAGE + 1 + i as u32, "Language", &l.name, "").checked(lang == Some(id)));
        }
        Some((false, list))
    }

    /// The status line's indentation menu: what Tab inserts, the tab width,
    /// or the document's indentation converted (and Tab then inserts the same).
    pub(crate) fn indent_choice(&mut self, k: usize) {
        let i = self.front_index();
        let Some(t) = self.tabs.get_mut(i) else { return };
        match k {
            0 | 1 => t.spaces = Some(k == 0),
            2..=4 => t.tab_width = Some([2, 4, 8][k - 2]),
            5 | 6 => {
                t.doc.borrow_mut().convert_indentation(k == 5);
                t.spaces = Some(k == 5);
            }
            _ => {}
        }
        self.apply_options();
    }

    /// The front document's language, chosen by hand (View > Language, or
    /// the status line): kept when the file is saved under a new name.
    pub(crate) fn set_language(&mut self, lang: Option<vergence_syntax::LangId>) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == self.front) {
            t.lang = lang;
            t.lang_chosen = true;
        }
        self.apply_options();
    }

    pub(crate) fn on_input(&mut self, input: &Input, window: &mut Window) -> bool {
        const PAGE_UP: u32 = 0xff55;
        const PAGE_DOWN: u32 = 0xff56;
        const ESCAPE: u32 = 0xff1b;
        let Input::Key { sym, pressed: true, modifiers: m, .. } = input else { return false };
        if *sym == ESCAPE && self.goto.is_some() {
            self.goto = None;
            self.focus_turn += 1;
            return true;
        }
        if *sym == ESCAPE && self.find.is_some() && !self.doc().is_some_and(|d| d.borrow().completing()) {
            self.close_find();
            return true;
        }
        const UP: u32 = 0xff52;
        const DOWN: u32 = 0xff54;
        // Alt+Up/Down move lines (the text area leaves them to us).
        if m.alt && !(m.ctrl || m.logo) && matches!(*sym, UP | DOWN) {
            self.run(if *sym == UP { cmd::LINE_UP } else { cmd::LINE_DOWN }, window);
            self.keep_soon(window);
            return true;
        }
        // Alt+R: Pattern on or off in the find bar (as in VS Code).
        if m.alt
            && !(m.ctrl || m.logo)
            && self.find.is_some()
            && char::from_u32(*sym).is_some_and(|c| c.eq_ignore_ascii_case(&'r'))
        {
            self.update_find_pattern();
            return true;
        }
        if !(m.ctrl || m.logo) || m.alt {
            return false;
        }
        let letter = char::from_u32(*sym).map(|c| c.to_ascii_lowercase());
        let id = match (letter, *sym) {
            (Some('s'), _) if m.shift => cmd::SAVE_AS,
            (Some('d'), _) if m.shift => cmd::LINE_DUPLICATE,
            (Some('k'), _) if m.shift => cmd::LINE_DELETE,
            (Some('j'), _) if !m.shift => cmd::LINE_JOIN,
            (Some('s'), _) => cmd::SAVE,
            (Some('n'), _) => cmd::NEW_WINDOW,
            (Some('o'), _) => cmd::OPEN,
            (Some('t'), _) => cmd::NEW_TAB,
            (Some('w'), _) => cmd::CLOSE_TAB,
            (Some('=' | '+'), _) => cmd::ZOOM_IN,
            (Some('-'), _) => cmd::ZOOM_OUT,
            (Some('0'), _) => cmd::ZOOM_RESET,
            (Some(','), _) => cmd::SETTINGS,
            (Some('f'), _) => cmd::FIND,
            (Some('l'), _) => cmd::GO_TO_LINE,
            (Some('h'), _) => cmd::REPLACE,
            (Some('g'), _) if m.shift => cmd::FIND_PREV,
            (Some('g'), _) => cmd::FIND_NEXT,
            (_, PAGE_DOWN) => cmd::NEXT_TAB,
            (_, PAGE_UP) => cmd::PREV_TAB,
            _ => return false,
        };
        self.run(id, window);
        self.keep_soon(window);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A menu line longer than the bus takes would end the connection.
    #[test]
    fn recent_lines_fit_the_bus() {
        assert_eq!(recent_label("a.txt", "~/Documents"), "a.txt \u{2014} ~/Documents");
        let deep = "~/".to_string() + &"folder/".repeat(30) + "last";
        let l = recent_label("notes.txt", &deep);
        assert!(l.len() <= LABEL_MOST && l.ends_with("folder/last") && l.contains('\u{2026}'), "{l}");
        let long = "\u{e9}".repeat(100);
        let l = recent_label(&long, "~");
        assert!(l.len() <= LABEL_MOST && l.ends_with('\u{2026}'), "{l}");
    }
}
