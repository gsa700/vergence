//! The app menu (app settings milestone 1): what opens from a window's app
//! button, for every app. One rule for every app (app settings milestone 1): the
//! app button is the app, a right click is the thing under the pointer (a
//! pane, a tab, a selection), the title bar is the window. So the menu holds
//! only what an app puts in it (its `featured` commands: New window, New
//! tab, Text size), the ones the user added, then the skeleton:
//!
//! 1. Search commands… (only for an app with many commands);
//! 2. the app's commands and the user's (starred); Zoom in, Zoom out and
//!    Actual size together as one Text size row, − 100% +, that leaves the
//!    menu open (a while's size; the lasting one is in the app's settings);
//! 3. the app's menus as submenus, File ›, View ›, Go › and the rest
//!    (every command with its keys, chosen from there, a right click adding
//!    one to the top level; an app's menus are one level up, not buried
//!    in Keyboard shortcuts);
//! 4. Settings…, About `<App>`, Quit `<App>`.
//!
//! An app that is not ours (no commands) gets the skeleton with a line saying
//! its own menu holds the rest. Everything here is plain data: the server
//! draws it and carries out what is chosen ([`Action`]).

use vergence_protocol::commands::{Command, MENUS, ROLES, Role};
use vergence_protocol::window::MenuLine;

use crate::Rect;
use crate::snap::Zone;

/// What a line does when chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// One of the app's commands: the app hears its id.
    Command(u32),
    /// The skeleton's own lines, for an app that did not send them: the
    /// desktop carries them out (its About, its settings window, closing
    /// every window of the app).
    About,
    Settings,
    Quit,
    /// The Window menu's.
    Window(WindowAct),
}

/// What the Window menu does: the layouts menu's (the server's menu.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAct {
    Snap(Zone),
    Maximize,
    Restore,
    Minimize,
    Close,
}

/// One line of a menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// The search field (top level only).
    Search,
    /// `pin`: what names the command across runs, for adding it to the
    /// first panel or taking it off (None: not a command of the app's);
    /// `pinned`: the user added it there.
    Item {
        action: Action,
        label: String,
        keys: String,
        enabled: bool,
        checked: Option<bool>,
        pin: Option<String>,
        pinned: bool,
    },
    /// A submenu, by its name.
    Sub(String),
    /// A menu's name over its commands (search results use it).
    Header(String),
    /// Text size: its three commands (smaller, as it was, larger) and what
    /// it is now ("110%", the Actual size command's label as the app sent it).
    Zoom {
        out: u32,
        reset: u32,
        grow: u32,
        now: String,
    },
    /// A line of words, not chosen (a foreign app's note).
    Note(String),
    Separator,
}

impl Line {
    /// Whether the keyboard and the pointer can rest on it.
    pub fn selectable(&self) -> bool {
        matches!(self, Line::Item { enabled: true, .. } | Line::Sub(_) | Line::Zoom { .. })
    }

    pub fn height(&self) -> i32 {
        match self {
            Line::Search => SEARCH_H,
            Line::Separator => SEP_H,
            Line::Note(_) => NOTE_H,
            Line::Header(_) => HEADER_H,
            _ => ITEM_H,
        }
    }
}

/// Sizes in points.
pub const WIDTH: i32 = vergence_look::MENU_W as i32;
pub const ITEM_H: i32 = vergence_look::MENU_ROW as i32;
pub const SEARCH_H: i32 = 36;
pub const SEP_H: i32 = vergence_look::MENU_SEP as i32;
pub const NOTE_H: i32 = 40;
pub const HEADER_H: i32 = 24;
/// An app with more commands than this has a search field at the top (the
/// terminal's 14 do not need one; typing searches anyway).
pub const SMALL: usize = 24;
pub const PAD: i32 = vergence_look::MENU_PAD as i32;
/// At most this many results while searching.
pub const MAX_FOUND: usize = 12;

/// Everything a window's app menu is made from.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The app's name, as its About and Quit say it.
    pub app: String,
    pub commands: Vec<Command>,
    /// Its Ctrl+letter keys are its programs' (crate::commands::keys_for).
    pub terminal: bool,
    /// Whether it is one of ours (it speaks the native protocol): if not,
    /// its own menu holds its commands.
    pub native: bool,
    /// The Window menu's lines, as the server offers them for this window.
    pub window: Vec<(WindowAct, String)>,
    /// The commands the user added to the first panel, by their keys
    /// (Command::key), in the order added.
    pub pins: Vec<String>,
    /// A window's own right-click menu (bus v20 `WinRequest::Menu`): these
    /// lines are the whole menu, with no skeleton, search or pins.
    pub given: Option<Vec<MenuLine>>,
    /// Given lines with a search field over them (the launcher, menus
    /// milestone 1): typing finds items in every submenu.
    pub searchable: bool,
}

/// A given line as the menu draws it.
fn given_line(l: &MenuLine) -> Line {
    match l {
        MenuLine::Item { id, label, keys, enabled, checked } => Line::Item {
            action: Action::Command(*id),
            label: label.clone(),
            keys: keys.clone(),
            enabled: *enabled,
            checked: *checked,
            pin: None,
            pinned: false,
        },
        MenuLine::Separator => Line::Separator,
        MenuLine::Sub { label, .. } => Line::Sub(label.clone()),
    }
}

impl Model {
    fn role(&self, role: Role) -> Option<&Command> {
        self.commands.iter().find(|c| c.role == role)
    }

    fn item(&self, c: &Command) -> Line {
        let key = c.key();
        let pinned = !c.featured && self.pins.contains(&key);
        Line::Item {
            action: Action::Command(c.id),
            label: c.label_shown(&self.app),
            keys: c.keys_shown_in(&self.commands, self.terminal),
            enabled: c.enabled,
            checked: c.checked,
            pin: Some(key),
            pinned,
        }
    }

    /// A skeleton line: the app's command for the role if it sent one, else the desktop's.
    fn skeleton(&self, role: Role, own: Action) -> Line {
        match self.role(role) {
            // The skeleton's lines are always there: nothing to add or take off.
            Some(c) => match self.item(c) {
                Line::Item { action, label, keys, enabled, checked, .. } => {
                    Line::Item { action, label, keys, enabled, checked, pin: None, pinned: false }
                }
                other => other,
            },
            None => {
                let info = role.info().expect("a role of the table");
                Line::Item {
                    action: own,
                    label: info.label.replace("{app}", &self.app),
                    keys: String::new(),
                    enabled: true,
                    checked: None,
                    pin: None,
                    pinned: false,
                }
            }
        }
    }

    /// The menus the app fills, in their order: the standard ones it uses,
    /// then its own in the order it first names them.
    pub fn menus(&self) -> Vec<String> {
        let mut out: Vec<String> = MENUS
            .iter()
            .filter(|m| self.commands.iter().any(|c| c.menu_shown() == **m))
            .map(|m| m.to_string())
            .collect();
        for c in &self.commands {
            let m = c.menu_shown();
            if !m.is_empty() && !out.iter().any(|o| o == m) {
                out.push(m.to_string());
            }
        }
        out
    }

    /// The commands that go in menus (not the skeleton's About, Settings, Quit).
    fn menu_commands(&self) -> impl Iterator<Item = &Command> {
        self.commands.iter().filter(|c| !c.menu_shown().is_empty())
    }

    /// The first panel's own commands: the app's featured ones in the order it
    /// sent them, then those the user added in the order added.
    pub fn everyday(&self) -> Vec<Line> {
        let mut lines: Vec<Line> = self.menu_commands().filter(|c| c.featured).map(|c| self.item(c)).collect();
        for key in &self.pins {
            if let Some(c) = self.menu_commands().find(|c| !c.featured && c.key() == *key) {
                lines.push(self.item(c));
            }
        }
        lines
    }

    /// The Text size row, if the app put Zoom in and Zoom out in its menu.
    fn zoom(&self) -> Option<Line> {
        let find = |r: Role| self.commands.iter().find(|c| c.role == r);
        let (out, grow) = (find(Role::ZoomOut)?, find(Role::ZoomIn)?);
        if !(out.featured || grow.featured) {
            return None;
        }
        let reset = find(Role::ZoomReset);
        Some(Line::Zoom {
            out: out.id,
            reset: reset.map_or(0, |c| c.id),
            grow: grow.id,
            now: reset.map(|c| c.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| "Text size".into()),
        })
    }

    /// The top level.
    pub fn top(&self) -> Vec<Line> {
        if let Some(given) = &self.given {
            let search = self.searchable.then_some(Line::Search);
            return tidy(search.into_iter().chain(given.iter().map(given_line)).collect());
        }
        let mut lines = Vec::new();
        if self.native && self.menu_commands().count() > SMALL {
            lines.push(Line::Search);
        }
        if self.native {
            let zoom = self.zoom();
            let zooming = |l: &Line| {
                zoom.is_some()
                    && matches!(l, Line::Item { action: Action::Command(id), .. } if self.commands.iter().any(|c| c.id == *id && matches!(c.role, Role::ZoomIn | Role::ZoomOut | Role::ZoomReset)))
            };
            lines.extend(self.everyday().into_iter().filter(|l| !zooming(l)));
            lines.extend(zoom);
            // The app's menus, one level down from here.
            let menus = self.menus();
            if !menus.is_empty() {
                lines.push(Line::Separator);
                lines.extend(menus.into_iter().map(Line::Sub));
            }
        } else {
            lines.push(Line::Note(format!("{} keeps its own settings and commands in its own menu.", self.app)));
        }
        if !self.window.is_empty() {
            lines.push(Line::Separator);
            lines.push(Line::Sub("Window".into()));
        }
        lines.push(Line::Separator);
        lines.push(self.skeleton(Role::Settings, Action::Settings));
        lines.push(self.skeleton(Role::About, Action::About));
        lines.push(self.skeleton(Role::Quit, Action::Quit));
        tidy(lines)
    }

    /// One menu's commands: the roles in the table's order, then the app's
    /// own in the order it sent them.
    fn menu(&self, name: &str) -> Vec<Line> {
        let mut lines: Vec<Line> = ROLES
            .iter()
            .filter_map(|r| self.commands.iter().find(|c| c.role == r.role && r.menu == name))
            .map(|c| self.item(c))
            .collect();
        lines.extend(self.commands.iter().filter(|c| c.role == Role::Own && c.menu == name).map(|c| self.item(c)));
        lines
    }

    /// A submenu's lines: one of the app's menus, or Window.
    pub fn sub(&self, name: &str) -> Vec<Line> {
        if let Some(given) = &self.given {
            return given
                .iter()
                .find_map(|l| match l {
                    MenuLine::Sub { label, lines } if label == name => {
                        Some(tidy(lines.iter().map(given_line).collect()))
                    }
                    _ => None,
                })
                .unwrap_or_default();
        }
        if name == "Window" {
            return self
                .window
                .iter()
                .map(|(a, l)| Line::Item {
                    action: Action::Window(*a),
                    label: l.clone(),
                    keys: String::new(),
                    enabled: true,
                    checked: None,
                    pin: None,
                    pinned: false,
                })
                .collect();
        }
        if self.menus().iter().any(|m| m == name) {
            return self.menu(name);
        }
        Vec::new()
    }

    /// Search: every line that can be chosen, in every menu, whose label
    /// holds each typed word (case aside); each labeled with its menu. At
    /// most [`MAX_FOUND`].
    pub fn search(&self, typed: &str) -> Vec<(Line, String)> {
        let words: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut all: Vec<(Line, String)> = Vec::new();
        // Given lines: every item, those in submenus labeled with the submenu.
        if let Some(given) = &self.given {
            for l in given {
                match l {
                    MenuLine::Sub { label, lines } => all.extend(lines.iter().map(|l| (given_line(l), label.clone()))),
                    l => all.push((given_line(l), String::new())),
                }
            }
            all.retain(|(l, _)| match l {
                Line::Item { label, enabled: true, .. } => {
                    let label = label.to_lowercase();
                    words.iter().all(|w| label.contains(w.as_str()))
                }
                _ => false,
            });
            // The same item in two submenus (an app in two categories) once.
            let mut seen = std::collections::HashSet::new();
            all.retain(|(l, _)| match l {
                Line::Item { label, .. } => seen.insert(label.clone()),
                _ => true,
            });
            all.truncate(MAX_FOUND);
            return all;
        }
        if self.native {
            for m in self.menus() {
                all.extend(self.menu(&m).into_iter().map(|l| (l, m.clone())));
            }
        }
        all.extend(self.sub("Window").into_iter().map(|l| (l, "Window".to_string())));
        all.extend(
            self.top().into_iter().filter(|l| matches!(l, Line::Item { pin: None, .. })).map(|l| (l, String::new())),
        );
        all.retain(|(l, _)| match l {
            Line::Item { label, enabled: true, .. } => {
                let label = label.to_lowercase();
                words.iter().all(|w| label.contains(w.as_str()))
            }
            _ => false,
        });
        all.truncate(MAX_FOUND);
        all
    }
}

/// No separator first, last or twice.
fn tidy(lines: Vec<Line>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::with_capacity(lines.len());
    for l in lines {
        if l == Line::Separator && matches!(out.last(), None | Some(Line::Separator) | Some(Line::Search)) {
            continue;
        }
        out.push(l);
    }
    while out.last() == Some(&Line::Separator) {
        out.pop();
    }
    out
}

/// Where each line sits in a panel whose top left is `at`.
pub fn rows(at: (i32, i32), lines: &[Line]) -> Vec<Rect> {
    let mut y = at.1 + PAD;
    lines
        .iter()
        .map(|l| {
            let r = Rect::new(at.0 + PAD, y, WIDTH - 2 * PAD, l.height());
            y += l.height();
            r
        })
        .collect()
}

/// The Text size row's three buttons (smaller, the size now, larger) in a
/// row's rectangle, at its right end; its name is written at its left.
pub fn zoom_parts(r: Rect) -> [Rect; 3] {
    let (b, mid, gap) = (30, 58, 2);
    let right = r.x + r.w - 4;
    let grow = Rect::new(right - b, r.y + 2, b, r.h - 4);
    let now = Rect::new(grow.x - gap - mid, r.y + 2, mid, r.h - 4);
    let out = Rect::new(now.x - gap - b, r.y + 2, b, r.h - 4);
    [out, now, grow]
}

/// A panel's height for its lines.
pub fn height(lines: &[Line]) -> i32 {
    lines.iter().map(Line::height).sum::<i32>() + 2 * PAD
}

/// The open menu: what is typed, which line is chosen, which submenu is
/// open and whether the keyboard is in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub typed: String,
    /// The search field's caret and the other end of its selection, as
    /// byte offsets in `typed`, so it edits as a real text field does (the
    /// apps roadmap): the same where nothing is selected.
    pub caret: usize,
    pub anchor: usize,
    /// The chosen line of the top level (or of the results while searching).
    pub top: Option<usize>,
    /// The open submenu: the top-level line it hangs from.
    pub open: Option<usize>,
    /// The chosen line of the open submenu, when the keyboard is in it.
    pub sub: Option<usize>,
    /// How far each panel (top, submenu) is scrolled, in points, and how tall
    /// each is shown (0: not yet known): a menu longer than the screen holds
    /// scrolls (bookmark menus milestone 1). The server sets `view` and calls
    /// [`State::settle`] after each change.
    pub scroll: [i32; 2],
    pub view: [i32; 2],
    /// The submenu `scroll[1]` is of: another one opened starts at its top.
    pub scrolled_sub: Option<usize>,
}

/// A key the menu understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Back,
    Char(char),
    /// A panel's worth of lines down or up (the menu's own keys, as Home and
    /// End are when the search field is empty).
    PageUp,
    PageDown,
    /// The search field's own keys: Home, End, Delete, Ctrl+Backspace (a
    /// word back), Ctrl+A; and Shift with Left, Right, Home, End to select.
    Home,
    End,
    Delete,
    BackWord,
    SelectAll,
    SelectLeft,
    SelectRight,
    SelectHome,
    SelectEnd,
}

/// What a key did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Did {
    Nothing,
    Moved,
    Chosen(Action),
    Close,
}

impl State {
    /// The lines the top panel shows now: the top level, or the search field
    /// and what it found.
    pub fn shown(&self, m: &Model) -> Vec<Line> {
        if self.typed.trim().is_empty() || (m.given.is_some() && !m.searchable) {
            m.top()
        } else {
            std::iter::once(Line::Search).chain(m.search(&self.typed).into_iter().map(|(l, _)| l)).collect()
        }
    }

    /// The open submenu's lines.
    pub fn sub_lines(&self, m: &Model) -> Vec<Line> {
        match self.open.and_then(|i| self.shown(m).get(i).cloned()) {
            Some(Line::Sub(name)) => m.sub(&name),
            _ => Vec::new(),
        }
    }

    /// A key.
    pub fn key(&mut self, m: &Model, key: Key) -> Did {
        let lines = self.shown(m);
        if let Some(s) = self.sub {
            let sub = self.sub_lines(m);
            return match key {
                Key::Up | Key::Down => {
                    self.sub = step(&sub, Some(s), key == Key::Down);
                    Did::Moved
                }
                Key::Left | Key::Escape => {
                    self.sub = None;
                    Did::Moved
                }
                Key::Enter | Key::Right => match sub.get(s) {
                    Some(Line::Item { action, enabled: true, .. }) => Did::Chosen(*action),
                    _ => Did::Nothing,
                },
                Key::Char(_) | Key::Back => {
                    self.sub = None;
                    self.open = None;
                    self.key(m, key)
                }
                Key::Home | Key::End => {
                    self.sub = end_of(&sub, key == Key::End);
                    Did::Moved
                }
                Key::PageUp | Key::PageDown => {
                    self.sub = page(&sub, Some(s), key == Key::PageDown, self.view[1]);
                    Did::Moved
                }
                // The field's own keys do nothing in a submenu.
                Key::Delete
                | Key::BackWord
                | Key::SelectAll
                | Key::SelectLeft
                | Key::SelectRight
                | Key::SelectHome
                | Key::SelectEnd => Did::Nothing,
            };
        }
        // While there is text, the field has the keys a field has: Left and
        // Right move in the text, not along the menu.
        if self.searching(m) {
            let edited = match key {
                // Plain: a selection collapses to that end, else a letter on.
                Key::Left => {
                    let (a, b) = self.selection();
                    self.move_caret(if a != b { a } else { self.prev(self.caret) }, false)
                }
                Key::Right => {
                    let (a, b) = self.selection();
                    self.move_caret(if a != b { b } else { self.next(self.caret) }, false)
                }
                Key::SelectLeft => self.move_caret(self.prev(self.caret), true),
                Key::SelectRight => self.move_caret(self.next(self.caret), true),
                Key::Home | Key::SelectHome => self.move_caret(0, key == Key::SelectHome),
                Key::End | Key::SelectEnd => self.move_caret(self.typed.len(), key == Key::SelectEnd),
                Key::SelectAll => {
                    (self.anchor, self.caret) = (0, self.typed.len());
                    Some(false)
                }
                Key::Delete => Some(self.delete(false, false)),
                Key::BackWord => Some(self.delete(true, true)),
                _ => None,
            };
            if let Some(text_changed) = edited {
                if text_changed {
                    self.after_typing(m);
                }
                return Did::Moved;
            }
        }
        match key {
            // The search field empty (or none): the menu's own ends.
            Key::Home | Key::End => {
                self.top = end_of(&lines, key == Key::End);
                self.open = self.top.filter(|i| matches!(lines.get(*i), Some(Line::Sub(_))));
                Did::Moved
            }
            Key::PageUp | Key::PageDown => {
                self.top = page(&lines, self.top, key == Key::PageDown, self.view[0]);
                self.open = self.top.filter(|i| matches!(lines.get(*i), Some(Line::Sub(_))));
                Did::Moved
            }
            Key::Delete
            | Key::BackWord
            | Key::SelectAll
            | Key::SelectLeft
            | Key::SelectRight
            | Key::SelectHome
            | Key::SelectEnd => Did::Nothing,
            Key::Up | Key::Down => {
                self.top = step(&lines, self.top, key == Key::Down);
                self.open = self.top.filter(|i| matches!(lines.get(*i), Some(Line::Sub(_))));
                Did::Moved
            }
            Key::Left | Key::Right | Key::Enter
                if matches!(self.top.and_then(|i| lines.get(i)), Some(Line::Zoom { .. })) =>
            {
                match (key, self.top.and_then(|i| lines.get(i))) {
                    (Key::Left, Some(Line::Zoom { out, .. })) => Did::Chosen(Action::Command(*out)),
                    (Key::Right, Some(Line::Zoom { grow, .. })) => Did::Chosen(Action::Command(*grow)),
                    (Key::Enter, Some(Line::Zoom { reset, .. })) if *reset != 0 => Did::Chosen(Action::Command(*reset)),
                    _ => Did::Nothing,
                }
            }
            Key::Right | Key::Enter => match self.top.and_then(|i| lines.get(i)) {
                Some(Line::Sub(_)) => {
                    self.open = self.top;
                    let sub = self.sub_lines(m);
                    self.sub = step(&sub, None, true);
                    Did::Moved
                }
                Some(Line::Item { action, enabled: true, .. }) if key == Key::Enter => Did::Chosen(*action),
                _ => Did::Nothing,
            },
            Key::Left => Did::Nothing,
            Key::Escape if !self.typed.is_empty() => {
                self.typed.clear();
                (self.caret, self.anchor) = (0, 0);
                (self.top, self.open) = (None, None);
                Did::Moved
            }
            Key::Escape => Did::Close,
            // A right-click menu has no search.
            Key::Char(_) | Key::Back if m.given.is_some() && !m.searchable => Did::Nothing,
            Key::Back => {
                self.delete(true, false);
                self.after_typing(m);
                Did::Moved
            }
            Key::Char(c) if !c.is_control() => {
                if self.insert(&c.to_string()) {
                    self.after_typing(m);
                }
                Did::Moved
            }
            Key::Char(_) => Did::Nothing,
        }
    }

    /// The field has text: its keys are the field's.
    fn searching(&self, m: &Model) -> bool {
        !self.typed.is_empty() && self.sub.is_none() && (m.given.is_none() || m.searchable)
    }

    /// The selection, in order.
    pub fn selection(&self) -> (usize, usize) {
        let (a, b) = (self.caret.min(self.typed.len()), self.anchor.min(self.typed.len()));
        (a.min(b), a.max(b))
    }

    /// The selected text, for Copy (none selected: none).
    pub fn selected(&self) -> Option<String> {
        let (a, b) = self.selection();
        (a != b).then(|| self.typed[a..b].to_string())
    }

    /// Cut: the selected text taken out and given back.
    pub fn cut(&mut self, m: &Model) -> Option<String> {
        let t = self.selected()?;
        self.delete(true, false);
        self.after_typing(m);
        Some(t)
    }

    /// Paste: the text's first line, over the selection.
    pub fn paste(&mut self, m: &Model, text: &str) -> Did {
        let line: String = text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
        if line.is_empty() || (m.given.is_some() && !m.searchable) {
            return Did::Nothing;
        }
        if self.insert(&line) {
            self.after_typing(m);
        }
        Did::Moved
    }

    /// The caret put at byte `at` of the text (a click; `extend`: Shift or a drag).
    pub fn place(&mut self, at: usize, extend: bool) {
        let mut at = at.min(self.typed.len());
        while !self.typed.is_char_boundary(at) {
            at -= 1;
        }
        self.caret = at;
        if !extend {
            self.anchor = at;
        }
    }

    /// `text` over the selection, as much as the field holds (60 letters).
    fn insert(&mut self, text: &str) -> bool {
        let (a, b) = self.selection();
        let room = 60usize.saturating_sub(self.typed.chars().count() - self.typed[a..b].chars().count());
        let text: String = text.chars().take(room).collect();
        if text.is_empty() && a == b {
            return false;
        }
        self.typed.replace_range(a..b, &text);
        self.caret = a + text.len();
        self.anchor = self.caret;
        true
    }

    /// Backspace (`back`) or Delete: the selection, else the letter (or,
    /// `word`, the word) beside the caret. True if anything went.
    fn delete(&mut self, back: bool, word: bool) -> bool {
        let (mut a, mut b) = self.selection();
        if a == b {
            if back {
                a = if word { self.word_start(a) } else { self.prev(a) };
            } else {
                b = self.next(b);
            }
        }
        if a == b {
            return false;
        }
        self.typed.replace_range(a..b, "");
        (self.caret, self.anchor) = (a, a);
        true
    }

    /// Moves the caret (Shift: the selection's end); Some(false): moved.
    fn move_caret(&mut self, to: usize, extend: bool) -> Option<bool> {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
        Some(false)
    }

    fn prev(&self, at: usize) -> usize {
        self.typed[..at.min(self.typed.len())].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self, at: usize) -> usize {
        let at = at.min(self.typed.len());
        self.typed[at..].chars().next().map_or(at, |c| at + c.len_utf8())
    }

    /// Where the word before `at` starts (spaces before it included).
    fn word_start(&self, at: usize) -> usize {
        let before = &self.typed[..at];
        let trimmed = before.trim_end();
        trimmed.rfind(char::is_whitespace).map_or(0, |i| i + 1)
    }

    /// Searching chooses the first result (Enter takes it).
    fn after_typing(&mut self, m: &Model) {
        let lines = self.shown(m);
        self.open = None;
        self.sub = None;
        self.top = if self.typed.trim().is_empty() { None } else { step(&lines, None, true) };
    }

    /// The pointer is over line `i` of the top panel: it is chosen, and a
    /// submenu there opens.
    pub fn hover_top(&mut self, m: &Model, i: Option<usize>) {
        let lines = self.shown(m);
        match i.filter(|i| lines.get(*i).is_some_and(Line::selectable)) {
            Some(i) => {
                self.top = Some(i);
                self.sub = None;
                self.open = matches!(lines[i], Line::Sub(_)).then_some(i);
            }
            None => {
                if self.open.is_none() {
                    self.top = None;
                }
            }
        }
    }

    /// The pointer is over line `i` of the open submenu.
    pub fn hover_sub(&mut self, m: &Model, i: Option<usize>) {
        let sub = self.sub_lines(m);
        self.sub = i.filter(|i| sub.get(*i).is_some_and(Line::selectable));
    }

    /// After a change (a key, the pointer, the wheel, new lines): another
    /// submenu starts at its top, each panel's scroll stays within its
    /// lines, and with `reveal` (a key moved it) the chosen line is scrolled
    /// into view; not for the pointer or the wheel, which leave it where
    /// they put it.
    pub fn settle(&mut self, m: &Model, reveal_chosen: bool) {
        if self.scrolled_sub != self.open {
            self.scroll[1] = 0;
            self.scrolled_sub = self.open;
        }
        let panels = [(self.shown(m), self.top), (self.sub_lines(m), self.sub)];
        for (k, (lines, chosen)) in panels.into_iter().enumerate() {
            if self.view[k] <= 0 {
                continue;
            }
            self.scroll[k] = clamp_scroll(self.scroll[k], &lines, self.view[k]);
            if let Some(i) = chosen.filter(|_| reveal_chosen) {
                self.scroll[k] = reveal(self.scroll[k], &lines, i, self.view[k]);
            }
        }
    }

    /// Panel `k` (0 top, 1 submenu) scrolled by `dy` points (the wheel).
    pub fn wheel(&mut self, m: &Model, k: usize, dy: i32) {
        let lines = if k == 0 { self.shown(m) } else { self.sub_lines(m) };
        self.scroll[k] = clamp_scroll(self.scroll[k] + dy, &lines, self.view[k]);
    }
}

// Scrolling (bookmark menus milestone 1): a panel is as tall as its lines,
// or as the room it is given; then its lines scroll under a thin bar at its
// right edge, the toolkit's scroll bar's look (vergence-widgets ui.rs).

/// The scroll bar's width, and its width once the pointer has come for it
/// (within BAR_NEAR points of the panel's right edge): the toolkit's
/// numbers, from vergence-look.
pub const BAR_W: i32 = vergence_look::SCROLL_BAR_W as i32;
pub const BAR_W_WIDE: i32 = vergence_look::SCROLL_BAR_WIDE as i32;
pub const BAR_NEAR: i32 = vergence_look::SCROLL_BAR_NEAR as i32;
/// The shortest thumb, so it can be caught.
const MIN_THUMB: i32 = vergence_look::SCROLL_BAR_MIN_THUMB as i32;
/// How long the pointer stays near the bar before it widens.
pub const BAR_SETTLE: std::time::Duration = std::time::Duration::from_millis(vergence_look::SCROLL_BAR_SETTLE_MS);
/// Points scrolled for each point of the wheel's value (as the toolkit's).
pub const WHEEL: f64 = 2.0;

/// A panel's height for its lines, in `room` points: all of them, or the
/// room (never under three lines' worth), and then it scrolls.
pub fn panel_height(lines: &[Line], room: i32) -> i32 {
    height(lines).min(room.max(3 * ITEM_H + 2 * PAD))
}

/// How far a panel `view` points tall may scroll.
pub fn max_scroll(lines: &[Line], view: i32) -> i32 {
    (height(lines) - view).max(0)
}

fn clamp_scroll(scroll: i32, lines: &[Line], view: i32) -> i32 {
    scroll.clamp(0, max_scroll(lines, view))
}

/// The scroll that shows line `i` whole, moving as little as it can.
pub fn reveal(scroll: i32, lines: &[Line], i: usize, view: i32) -> i32 {
    let Some(r) = rows((0, 0), lines).get(i).copied() else { return scroll };
    let mut s = scroll;
    if r.y - s < PAD {
        s = r.y - PAD;
    }
    if r.y + r.h - s > view - PAD {
        s = r.y + r.h - view + PAD;
    }
    clamp_scroll(s, lines, view)
}

/// The scroll bar's thumb in a panel `view` points tall scrolled by
/// `scroll` (panel points, its top left at 0, 0), when its lines don't fit.
pub fn thumb(lines: &[Line], view: i32, scroll: i32, wide: bool) -> Option<Rect> {
    let content = height(lines);
    if content <= view {
        return None;
    }
    let track = view - 2 * PAD;
    let h = (track as i64 * view as i64 / content as i64) as i32;
    let h = h.max(MIN_THUMB).min(track);
    let y = PAD + ((track - h) as i64 * scroll as i64 / max_scroll(lines, view) as i64) as i32;
    let w = if wide { BAR_W_WIDE } else { BAR_W };
    Some(Rect::new(WIDTH - w - vergence_look::SCROLL_BAR_INSET as i32, y, w, h))
}

/// The scroll for a thumb dragged so its top is at `top` (panel points).
pub fn scroll_for_thumb(lines: &[Line], view: i32, top: i32) -> i32 {
    let Some(t) = thumb(lines, view, 0, false) else { return 0 };
    let room = view - 2 * PAD - t.h;
    if room <= 0 {
        return 0;
    }
    let max = max_scroll(lines, view);
    ((top - PAD).clamp(0, room) as i64 * max as i64 / room as i64) as i32
}

/// The first or last line that can be chosen.
fn end_of(lines: &[Line], last: bool) -> Option<usize> {
    if last { lines.iter().rposition(Line::selectable) } else { lines.iter().position(Line::selectable) }
}

/// A panel's worth of chosen lines on from `from`, stopping at the ends
/// (no wrapping round, as Page Down never does).
fn page(lines: &[Line], from: Option<usize>, down: bool, view: i32) -> Option<usize> {
    let n = ((view - 2 * PAD) / ITEM_H - 1).max(1) as usize;
    let Some(mut i) = from else { return end_of(lines, !down) };
    let mut moved = 0;
    let mut at = i;
    while moved < n {
        let next = if down { at.checked_add(1).filter(|j| *j < lines.len()) } else { at.checked_sub(1) };
        let Some(j) = next else { break };
        at = j;
        if lines[j].selectable() {
            i = j;
            moved += 1;
        }
    }
    Some(i)
}

/// The next line that can be chosen, down or up, wrapping round.
fn step(lines: &[Line], from: Option<usize>, down: bool) -> Option<usize> {
    let n = lines.len();
    if n == 0 {
        return None;
    }
    let mut i = match (from, down) {
        (None, true) => n - 1,
        (None, false) => 0,
        (Some(i), _) => i,
    };
    for _ in 0..n {
        i = if down { (i + 1) % n } else { (i + n - 1) % n };
        if lines[i].selectable() {
            return Some(i);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal() -> Model {
        Model {
            app: "Terminal".into(),
            commands: vec![
                Command::role(1, Role::Copy).enabled(false),
                Command::role(2, Role::Paste),
                Command::role(3, Role::NewTab).featured(),
                Command::own(4, "Tab", "Split side by side", "Ctrl+Shift+R"),
                Command::role(5, Role::Settings),
                Command::role(6, Role::NextTab),
                Command::own(7, "Shell", "Clear", ""),
                Command::role(8, Role::NewWindow).featured(),
                Command::role(9, Role::ZoomOut).featured(),
                Command { label: "110%".into(), ..Command::role(10, Role::ZoomReset).featured() },
                Command::role(11, Role::ZoomIn).featured(),
            ],
            terminal: true,
            native: true,
            window: Vec::new(),
            pins: Vec::new(),
            given: None,
            searchable: false,
        }
    }

    fn labels(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Line::Search => "[search]".into(),
                Line::Item { label, keys, pinned, .. } => {
                    let star = if *pinned { " *" } else { "" };
                    if keys.is_empty() { format!("{label}{star}") } else { format!("{label} ({keys}){star}") }
                }
                Line::Sub(n) => format!("{n} >"),
                Line::Header(n) => format!("# {n}"),
                Line::Note(_) => "[note]".into(),
                Line::Zoom { now, .. } => format!("[- {now} +]"),
                Line::Separator => "---".into(),
            })
            .collect()
    }

    /// A right-click menu of `n` lines, as Navigate's bookmark folders send.
    fn long(n: u32) -> Model {
        let lines = (0..n).map(|i| MenuLine::item(1000 + i, &format!("Bookmark {i}"), "")).collect();
        Model { given: Some(lines), searchable: false, ..terminal() }
    }

    #[test]
    fn a_long_menu_is_as_tall_as_its_room_and_scrolls() {
        let m = long(200);
        let lines = m.top();
        // 200 lines in 600 points: the room, and three lines at the least.
        assert_eq!(panel_height(&lines, 600), 600);
        assert_eq!(panel_height(&lines, 10), 3 * ITEM_H + 2 * PAD);
        assert_eq!(panel_height(&long(3).top(), 600), height(&long(3).top()), "a short one: its lines");
        assert_eq!(max_scroll(&lines, 600), height(&lines) - 600);
        // A line below the view: scrolled until it shows whole, no further.
        let r = rows((0, 0), &lines)[100];
        let s = reveal(0, &lines, 100, 600);
        assert_eq!(r.y + r.h - s, 600 - PAD);
        assert_eq!(reveal(s, &lines, 100, 600), s, "already in view: stays");
        assert_eq!(reveal(s, &lines, 0, 600), 0);
    }

    #[test]
    fn the_thumb_follows_the_scroll_and_a_drag_back() {
        let m = long(200);
        let lines = m.top();
        assert_eq!(thumb(&long(3).top(), 600, 0, false), None, "no bar when it fits");
        let t0 = thumb(&lines, 600, 0, false).unwrap();
        assert_eq!((t0.y, t0.w), (PAD, BAR_W));
        assert!(t0.h >= 24 && t0.h < 600);
        let max = max_scroll(&lines, 600);
        let end = thumb(&lines, 600, max, true).unwrap();
        assert_eq!(end.y + end.h, 600 - PAD, "scrolled to the end: the thumb at the bottom");
        assert_eq!(end.w, BAR_W_WIDE);
        assert_eq!(scroll_for_thumb(&lines, 600, end.y), max);
        assert_eq!(scroll_for_thumb(&lines, 600, 0), 0);
        let mid = thumb(&lines, 600, max / 2, false).unwrap();
        assert!((scroll_for_thumb(&lines, 600, mid.y) - max / 2).abs() <= 4);
    }

    #[test]
    fn keys_reach_every_line_of_a_long_menu() {
        let m = long(200);
        let mut s = State { view: [600, 0], ..State::default() };
        s.key(&m, Key::End);
        s.settle(&m, true);
        assert_eq!(s.top, Some(199));
        assert_eq!(s.scroll[0], max_scroll(&m.top(), 600), "the last line in view");
        s.key(&m, Key::Home);
        s.settle(&m, true);
        assert_eq!((s.top, s.scroll[0]), (Some(0), 0));
        // Page Down: a panel's worth less one line, and the view follows.
        let per = ((600 - 2 * PAD) / ITEM_H - 1) as usize;
        s.key(&m, Key::PageDown);
        s.settle(&m, true);
        assert_eq!(s.top, Some(per));
        let r = rows((0, 0), &m.top())[per];
        assert!(r.y + r.h - s.scroll[0] <= 600 - PAD, "in view");
        s.key(&m, Key::PageDown);
        s.settle(&m, true);
        assert!(s.scroll[0] > 0, "the next page scrolls");
        // Page Down stops at the last line (Down still wraps, as before).
        s.top = Some(198);
        s.key(&m, Key::PageDown);
        assert_eq!(s.top, Some(199));
        s.key(&m, Key::PageUp);
        assert_eq!(s.top, Some(199 - per));
        // The wheel: within the lines.
        s.wheel(&m, 0, 1_000_000);
        assert_eq!(s.scroll[0], max_scroll(&m.top(), 600));
        s.wheel(&m, 0, -1_000_000);
        assert_eq!(s.scroll[0], 0);
    }

    /// The terminal with enough commands of its own to have a search field.
    fn big() -> Model {
        let mut m = terminal();
        for i in 0..20 {
            m.commands.push(Command::own(100 + i, "Shell", &format!("Thing {i}"), ""));
        }
        m
    }

    #[test]
    fn the_launcher_searches_its_submenus() {
        use vergence_protocol::window::MenuLine;
        let mut m = big();
        m.given = Some(vec![
            MenuLine::item(1, "FileView", ""),
            MenuLine::Separator,
            MenuLine::Sub {
                label: "Internet".into(),
                lines: vec![MenuLine::item(2, "Firefox", ""), MenuLine::item(3, "Mail", "")],
            },
            MenuLine::Sub { label: "Office".into(), lines: vec![MenuLine::item(3, "Mail", "")] },
        ]);
        m.searchable = true;
        assert_eq!(m.top()[0], Line::Search, "a search field first");
        let mut s = State::default();
        assert_eq!(s.key(&m, Key::Char('f')), Did::Moved);
        let names: Vec<String> = s
            .shown(&m)
            .iter()
            .filter_map(|l| if let Line::Item { label, .. } = l { Some(label.clone()) } else { None })
            .collect();
        assert_eq!(names, vec!["FileView", "Firefox"], "from the top and from a submenu");
        s.key(&m, Key::Back);
        s.key(&m, Key::Char('m'));
        assert_eq!(m.search("mail").len(), 1, "an app in two categories found once");
        assert_eq!(s.key(&m, Key::Enter), Did::Chosen(Action::Command(3)));
    }

    #[test]
    fn a_right_click_menu_is_its_lines_alone() {
        use vergence_protocol::window::MenuLine;
        let mut m = big();
        m.given = Some(vec![
            MenuLine::Separator,
            MenuLine::item(1, "Open", "Enter"),
            MenuLine::Sub {
                label: "Open With".into(),
                lines: vec![MenuLine::item(10, "Edit", ""), MenuLine::item(11, "Close-Up", "")],
            },
            MenuLine::Separator,
            MenuLine::Separator,
            MenuLine::item(2, "Rename…", "F2").enabled(false),
            MenuLine::Separator,
        ]);
        assert_eq!(labels(&m.top()), ["Open (Enter)", "Open With >", "---", "Rename… (F2)"]);
        assert_eq!(labels(&m.sub("Open With")), ["Edit", "Close-Up"]);
        assert!(m.sub("File").is_empty(), "a right-click menu's submenus are its own");
        // No search: typing does nothing; the keys walk past the faint line.
        let mut s = State::default();
        assert_eq!(s.key(&m, Key::Char('x')), Did::Nothing);
        assert_eq!(labels(&s.shown(&m)), labels(&m.top()));
        s.key(&m, Key::Down);
        assert_eq!(s.key(&m, Key::Enter), Did::Chosen(Action::Command(1)));
        s.key(&m, Key::Down);
        s.key(&m, Key::Right);
        s.key(&m, Key::Down);
        assert_eq!(s.key(&m, Key::Enter), Did::Chosen(Action::Command(11)));
        s.key(&m, Key::Left);
        s.key(&m, Key::Down);
        assert_eq!(s.top, Some(0), "wrapped past the faint Rename");
    }

    #[test]
    fn the_menu_is_the_apps_own_few_then_the_skeleton() {
        let m = terminal();
        assert_eq!(
            labels(&m.top()),
            [
                "New tab (Ctrl+Shift+T)",
                "New window (Ctrl+Shift+N)",
                "[- 110% +]",
                "---",
                "File >",
                "Edit >",
                "View >",
                "Tab >",
                "Shell >",
                "---",
                "Settings… (Ctrl+,)",
                "About Terminal",
                "Quit Terminal"
            ]
        );
        // Each of the app's menus one level down, its commands with their keys.
        assert_eq!(labels(&m.sub("File")), ["New window (Ctrl+Shift+N)", "New tab (Ctrl+Shift+T)"]);
        assert_eq!(labels(&m.sub("Edit")), ["Copy (Ctrl+C)", "Paste (Ctrl+V)"]);
        assert_eq!(labels(&m.sub("View")), ["Zoom in (Ctrl+=)", "Zoom out (Ctrl+-)", "Actual size (Ctrl+0)"]);
        assert_eq!(labels(&m.sub("Tab")), ["Next tab (Ctrl+Page Down)", "Split side by side (Ctrl+Shift+R)"]);
        assert_eq!(labels(&m.sub("Shell")), ["Clear"]);
        assert!(m.sub("Nowhere").is_empty());
        assert!(matches!(&big().top()[0], Line::Search), "many commands: a search field");
    }

    #[test]
    fn the_text_size_row_takes_left_right_and_enter() {
        let m = terminal();
        let mut s = State::default();
        s.hover_top(&m, Some(2));
        assert_eq!(s.key(&m, Key::Left), Did::Chosen(Action::Command(9)));
        assert_eq!(s.key(&m, Key::Right), Did::Chosen(Action::Command(11)));
        assert_eq!(s.key(&m, Key::Enter), Did::Chosen(Action::Command(10)));
    }

    #[test]
    fn what_the_user_added_follows_the_apps_own_starred() {
        let mut m = terminal();
        m.pins = vec!["Shell/Clear".into(), "role:11".into(), "gone/away".into(), "Tab/Split side by side".into()];
        let top = labels(&m.top());
        assert_eq!(
            &top[..5],
            [
                "New tab (Ctrl+Shift+T)",
                "New window (Ctrl+Shift+N)",
                "Clear *",
                "Split side by side (Ctrl+Shift+R) *",
                "[- 110% +]"
            ]
        );
        assert!(labels(&m.sub("Shell")).contains(&"Clear *".to_string()));
        match &m.top()[2] {
            Line::Item { pin, pinned: true, .. } => assert_eq!(pin.as_deref(), Some("Shell/Clear")),
            l => panic!("{l:?}"),
        }
    }

    #[test]
    fn the_desktops_lines_stand_in_where_the_app_sent_none() {
        let m = terminal();
        let top = m.top();
        let n = top.len();
        assert!(matches!(&top[n - 3], Line::Item { action: Action::Command(5), pin: None, .. }));
        assert!(matches!(&top[n - 2], Line::Item { action: Action::About, .. }));
        assert!(matches!(&top[n - 1], Line::Item { action: Action::Quit, .. }));
    }

    #[test]
    fn a_foreign_app_gets_the_skeleton_and_a_note() {
        let m = Model {
            app: "Firefox".into(),
            commands: vec![],
            terminal: false,
            native: false,
            window: Vec::new(),
            pins: Vec::new(),
            given: None,
            searchable: false,
        };
        assert_eq!(labels(&m.top()), ["[note]", "---", "Settings…", "About Firefox", "Quit Firefox"]);
    }

    #[test]
    fn search_finds_commands_in_every_menu_with_their_keys_and_skips_disabled_ones() {
        let m = terminal();
        let found = m.search("split");
        assert_eq!(found.len(), 1);
        assert_eq!(labels(&[found[0].0.clone()]), ["Split side by side (Ctrl+Shift+R)"]);
        assert_eq!(found[0].1, "Tab");
        assert!(m.search("copy").is_empty(), "Copy is disabled");
        assert_eq!(m.search("TAB").len(), 2, "New tab and Next tab, case aside");
        assert_eq!(m.search("quit").len(), 1);
        assert!(m.search("   ").is_empty());
    }

    #[test]
    fn keys_move_open_the_shortcuts_and_choose() {
        let m = terminal();
        let mut s = State::default();
        assert_eq!(s.key(&m, Key::Down), Did::Moved);
        assert_eq!(s.top, Some(0));
        assert_eq!(s.key(&m, Key::Enter), Did::Chosen(Action::Command(3)));
        // Down to File (past the Text size row and the line): it opens; Right goes in.
        for _ in 0..3 {
            s.key(&m, Key::Down);
        }
        assert_eq!(s.open, Some(4));
        s.key(&m, Key::Right);
        assert_eq!(s.sub, Some(0), "New window, first in File");
        assert_eq!(s.key(&m, Key::Enter), Did::Chosen(Action::Command(8)));
        assert_eq!(s.key(&m, Key::Left), Did::Moved);
        assert_eq!(s.sub, None);
        let mut s = State::default();
        s.key(&m, Key::Up);
        assert_eq!(s.key(&m, Key::Enter), Did::Chosen(Action::Quit));
        assert_eq!(s.key(&m, Key::Escape), Did::Close);
    }

    #[test]
    fn typing_searches_even_without_the_field_and_enter_takes_the_first_result() {
        let m = terminal();
        let mut s = State::default();
        for c in "new t".chars() {
            s.key(&m, Key::Char(c));
        }
        assert_eq!(labels(&s.shown(&m)), ["[search]", "New tab (Ctrl+Shift+T)"]);
        assert_eq!(s.key(&m, Key::Enter), Did::Chosen(Action::Command(3)));
        assert_eq!(s.key(&m, Key::Escape), Did::Moved);
        assert_eq!(s.typed, "");
        assert_eq!(s.key(&m, Key::Escape), Did::Close);
    }

    #[test]
    fn the_pointer_opens_an_apps_menu_and_chooses_in_it() {
        let m = terminal();
        let mut s = State::default();
        s.hover_top(&m, Some(5));
        assert_eq!((s.top, s.open), (Some(5), Some(5)));
        assert_eq!(labels(&s.sub_lines(&m)), labels(&m.sub("Edit")));
        s.hover_sub(&m, Some(1));
        assert_eq!(s.sub, Some(1));
        s.hover_sub(&m, Some(0));
        assert_eq!(s.sub, None, "Copy is faint: not chosen");
        s.hover_top(&m, Some(3));
        assert_eq!(s.top, Some(5), "a separator is not chosen");
    }

    #[test]
    fn rows_stack_from_the_top_with_the_padding() {
        let m = terminal();
        let top = m.top();
        let r = rows((100, 50), &top);
        assert_eq!(r[0], Rect::new(106, 56, WIDTH - 12, ITEM_H));
        assert_eq!(r[1].y, 56 + ITEM_H);
        assert_eq!(height(&top), top.iter().map(Line::height).sum::<i32>() + 12);
    }

    #[test]
    fn the_search_field_is_a_real_field() {
        let m = big();
        let mut s = State::default();
        for c in "pste".chars() {
            s.key(&m, Key::Char(c));
        }
        // Left moves in the text: the a goes where it was left out.
        s.key(&m, Key::Left);
        s.key(&m, Key::Left);
        s.key(&m, Key::Left);
        s.key(&m, Key::Char('a'));
        assert_eq!((s.typed.as_str(), s.caret), ("paste", 2));
        // Shift+End selects to the end, typing replaces it.
        s.key(&m, Key::SelectEnd);
        assert_eq!(s.selected().as_deref(), Some("ste"));
        s.key(&m, Key::Char('y'));
        assert_eq!(s.typed, "pay");
        // Home, Delete; Ctrl+A and Backspace clears.
        s.key(&m, Key::Home);
        s.key(&m, Key::Delete);
        assert_eq!(s.typed, "ay");
        s.key(&m, Key::SelectAll);
        s.key(&m, Key::Back);
        assert_eq!((s.typed.as_str(), s.caret), ("", 0));
        // Paste: the first line, at the caret; Ctrl+Backspace takes a word.
        s.paste(&m, "new tab\nignored");
        assert_eq!(s.typed, "new tab");
        assert!(matches!(s.shown(&m).get(1), Some(Line::Item { .. })), "and it searches: {:?}", s.shown(&m));
        s.key(&m, Key::BackWord);
        assert_eq!(s.typed, "new ");
        // A click places the caret; Shift+click selects; cut takes it out.
        s.place(1, false);
        s.place(3, true);
        assert_eq!(s.cut(&m).as_deref(), Some("ew"));
        assert_eq!(s.typed, "n ");
        // Escape clears first, then closes.
        assert_eq!(s.key(&m, Key::Escape), Did::Moved);
        assert_eq!((s.typed.as_str(), s.caret), ("", 0));
        assert_eq!(s.key(&m, Key::Escape), Did::Close);
        // Letters beyond ASCII move a whole letter at a time.
        s.paste(&m, "café");
        s.key(&m, Key::Left);
        assert_eq!(s.caret, "caf".len());
        s.key(&m, Key::Delete);
        assert_eq!(s.typed, "caf");
    }
}
