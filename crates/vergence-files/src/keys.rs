//! FileView's keys and choosing: the keyboard (`on_key_first`), clicks, the
//! arrows moving the choice. The window itself is in main.rs.

use std::path::PathBuf;
use std::time::Instant;

use vergence_widgets::files::{self, Entry};
use vergence_widgets::{Boxing, Input, Window};

use crate::{PANE_W, ViewKind, Viewer, cmd};

/// How many icons fit a row of the icon view in a folder scroll `width`
/// points wide: cells 100 wide, 6 apart, in a panel padded 6 on each side
/// (files::icons, view.rs's folder_view).
pub(crate) fn icons_per_row(width: f32) -> isize {
    ((width - 2.0 * 6.0 + 6.0) / 106.0).floor().max(1.0) as isize
}

impl Viewer {
    pub(crate) fn cursor_entry(&self) -> Option<Entry> {
        let t = self.front_tab()?;
        let c = t.cursor.as_ref()?;
        t.entries.iter().find(|e| &e.path == c).cloned()
    }

    /// A click on visible row `k`, with the modifiers of its press.
    pub(crate) fn click(&mut self, k: usize) {
        let visible: Vec<PathBuf> = self.visible().iter().map(|e| e.path.clone()).collect();
        let Some(p) = visible.get(k).cloned() else { return };
        let now = Instant::now();
        let gap = self.double_gap();
        let double = self.last_click.as_ref().is_some_and(|(t, q)| *q == p && now.duration_since(*t) < gap);
        self.last_click = Some((now, p.clone()));
        let mods = self.mods;
        let Some(t) = self.front_mut() else { return };
        if mods.ctrl {
            match t.chosen.iter().position(|c| *c == p) {
                Some(i) => {
                    t.chosen.remove(i);
                }
                None => t.chosen.push(p.clone()),
            }
            t.cursor = Some(p);
        } else if mods.shift {
            let from = t.cursor.as_ref().and_then(|c| visible.iter().position(|v| v == c)).unwrap_or(k);
            let (a, b) = (from.min(k), from.max(k));
            t.chosen = visible[a..=b].to_vec();
        } else {
            t.chosen = vec![p.clone()];
            t.cursor = Some(p);
            if double {
                self.last_click = None;
                self.rename_after = None;
                self.open_chosen();
            }
        }
    }

    /// Files chosen by a box pulled over them, or a click on the bare ground,
    /// which lets go of what is chosen (Shift or Ctrl held, it stays).
    pub(crate) fn boxing(&mut self, b: Boxing) {
        let (shift, ctrl) = (self.mods.shift, self.mods.ctrl);
        self.last_click = None;
        match b {
            Boxing::Begin => {
                let Some(t) = self.front_mut() else { return };
                let before = t.chosen.clone();
                if !shift && !ctrl {
                    t.chosen.clear();
                }
                self.box_from = Some((before, shift, ctrl));
            }
            Boxing::Over(rows) => {
                let Some((before, shift, ctrl)) = &self.box_from else { return };
                let visible = self.visible();
                let over = rows.iter().filter_map(|&k| visible.get(k)).map(|e| e.path.clone()).collect();
                let chosen = files::box_choice(before, *shift, *ctrl, over);
                if let Some(t) = self.front_mut() {
                    t.chosen = chosen;
                }
            }
            // The arrows, and a Shift+click, go on from where the pointer was.
            Boxing::Done(k) => {
                self.box_from = None;
                let at = k.and_then(|k| self.visible().get(k).map(|e| e.path.clone()));
                if let Some(t) = self.front_mut()
                    && let Some(p) = at.filter(|p| t.chosen.contains(p))
                {
                    t.cursor = Some(p);
                }
            }
            Boxing::Canceled => {
                if let Some((before, ..)) = self.box_from.take()
                    && let Some(t) = self.front_mut()
                {
                    t.chosen = before;
                }
            }
            Boxing::Ground => {
                if !shift
                    && !ctrl
                    && let Some(t) = self.front_mut()
                {
                    t.chosen.clear();
                }
            }
        }
    }

    /// The arrows: the cursor moves by `by` among the visible rows (Shift: the choice grows).
    pub(crate) fn move_cursor(&mut self, by: isize) {
        let visible: Vec<PathBuf> = self.visible().iter().map(|e| e.path.clone()).collect();
        if visible.is_empty() {
            return;
        }
        let shift = self.mods.shift;
        let Some(t) = self.front_mut() else { return };
        let at = t.cursor.as_ref().and_then(|c| visible.iter().position(|v| v == c));
        let k = match at {
            None if by > 0 => 0,
            None => visible.len() - 1,
            Some(i) => (i as isize + by).clamp(0, visible.len() as isize - 1) as usize,
        };
        let p = visible[k].clone();
        if shift {
            if !t.chosen.contains(&p) {
                t.chosen.push(p.clone());
            }
        } else {
            t.chosen = vec![p.clone()];
        }
        t.cursor = Some(p);
        t.turn += 1;
    }

    /// Icons per row in the icon view, for Up and Down (and which thumbnails
    /// are on screen): from the folder's own width as the toolkit laid it out
    /// (Program::scroll_span); before the first layout, from the window's,
    /// less the sidebar (its own width, which the person may pull) and the
    /// preview pane.
    pub(crate) fn per_row(&self) -> isize {
        let folder = match self.folder_span {
            Some(s) if s.across > 0.0 => s.across,
            _ => {
                let side = if self.trash_window { 0.0 } else { self.side_w + vergence_widgets::divider::THICKNESS };
                self.width - side - 24.0 - if self.pane && !self.trash_window { PANE_W + 8.0 } else { 0.0 }
            }
        };
        icons_per_row(folder)
    }

    /// This item alone chosen, the arrows starting from it.
    pub(crate) fn choose_only(&mut self, p: PathBuf) {
        if let Some(t) = self.front_mut() {
            t.chosen = vec![p.clone()];
            t.cursor = Some(p);
            t.turn += 1;
        }
    }

    pub(crate) fn chosen_paths(&self) -> Vec<PathBuf> {
        self.front_tab().map(|t| t.chosen.clone()).unwrap_or_default()
    }

    pub(crate) fn on_key_first(&mut self, input: &Input, window: &mut Window) -> Option<bool> {
        const UP: u32 = 0xff52;
        const DOWN: u32 = 0xff54;
        const LEFT: u32 = 0xff51;
        const RIGHT: u32 = 0xff53;
        const RETURN: u32 = 0xff0d;
        const KP_ENTER: u32 = 0xff8d;
        const ESCAPE: u32 = 0xff1b;
        const BACKSPACE: u32 = 0xff08;
        const SPACE: u32 = 0x20;
        const DELETE: u32 = 0xffff;
        let Input::Key { sym, pressed: true, modifiers: m, .. } = input else { return None };
        self.mods = *m;
        // A name being typed: its field has the keys (Escape cancels it).
        if self.naming.is_some() {
            if *sym == ESCAPE {
                self.naming = None;
                window.redraw();
                return Some(true);
            }
            return None;
        }
        // The path being typed: Escape lets go; the field has the other keys.
        if self.path_edit.is_some() {
            if *sym == ESCAPE {
                self.path_edit = None;
                window.redraw();
                return Some(true);
            }
            return None;
        }
        let typing = !self.narrow.is_empty();
        // A key with Ctrl or Alt is a command's (Ctrl+C, Alt+Up, Ctrl+L and
        // the rest): it comes as the command, from the table in
        // `command_list`, after the control with the keyboard has had it,
        // so the search field keeps Ctrl+V for text. Here are the plain
        // keys, which a focused row must not take first.
        if m.ctrl || m.alt || m.logo {
            return None;
        }
        // In the search field the keys that edit its text are the field's:
        // Space types, Backspace and Delete rub out, Left and Right move in
        // it. Up, Down and Enter still work the list under it.
        if self.searching && matches!(*sym, SPACE | BACKSPACE | DELETE | LEFT | RIGHT) {
            return None;
        }
        match *sym {
            ESCAPE if self.ask.is_some() => self.ask = None,
            DELETE if m.shift && !typing => self.run(cmd::DELETE, window),
            DELETE if !typing => self.run(cmd::TRASH, window),
            UP => {
                self.move_cursor(if self.shown_view() == ViewKind::Icons { -self.per_row() } else { -1 });
                self.want_picture();
            }
            DOWN => {
                self.move_cursor(if self.shown_view() == ViewKind::Icons { self.per_row() } else { 1 });
                self.want_picture();
            }
            LEFT if self.shown_view() == ViewKind::Icons || self.peek_open() => {
                self.move_cursor(-1);
                self.want_picture();
            }
            RIGHT if self.shown_view() == ViewKind::Icons || self.peek_open() => {
                self.move_cursor(1);
                self.want_picture();
            }
            // Shift+Enter on sound and video: after what the media player
            // plays, not in its place.
            RETURN | KP_ENTER if m.shift && !self.in_trash() && self.chosen_media() => {
                self.run(cmd::ADD_TO_QUEUE, window)
            }
            RETURN | KP_ENTER => {
                self.close_peek();
                self.run(cmd::OPEN, window)
            }
            ESCAPE if self.peek_open() => self.close_peek(),
            ESCAPE if typing => self.narrow.clear(),
            SPACE if !typing => self.run(cmd::PREVIEW, window),
            BACKSPACE if !typing => self.run(cmd::UP, window),
            _ => return None,
        }
        window.redraw();
        Some(true)
    }
}
