// The launcher: the panel the orb at the dock's head opens (or the Super key
// tapped alone). A search field, the categories as chips, the person's
// favorites as large icons, every application by name in one list that
// scrolls, and a footer that locks the screen or ends the session. Its size
// is the same whatever is installed: with a line for each application and
// category it had grown taller with every one we added.
//
// Typing finds applications and named actions (actions.rs: "mu" finds Mute).
// A right click pins an application to the dock or makes it a favorite; one
// dragged out of the panel is dropped on the dock. Where everything stands,
// what a word finds and where the keys go are vergence-shell's (launcher.rs
// there); this file opens it, draws it and gives it the pointer and the keys.

use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Instant;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            },
            gles::GlesRenderer,
        },
    },
    input::keyboard::keysyms as key,
    reexports::calloop::timer::{TimeoutAction, Timer},
    utils::{Logical, Physical, Point, Rectangle, Transform},
};
use vergence_look::Rgb;
use vergence_scene::{Color, Image, Point as ScenePoint, Rect as SceneRect, Scene};
use vergence_shell::{
    Edge, Place, Rect,
    actions::Action,
    appmenu::{BAR_SETTLE, Key, WHEEL},
    field::Field,
    launcher::{self, Panel, Row, Spot, Step},
};
use vergence_text::Fonts;

use crate::{
    Server,
    appmenu::{CARET_BLINK_MS, caret_at, field_key, field_text},
    decor::SceneElement,
    shelf::Act,
};

/// The search field's letters, and where they start in the field.
const FIELD_SIZE: f32 = 14.5;
const FIELD_TEXT: f32 = 39.0;
const CHIP_SIZE: f32 = 11.5;
/// The room either side of a chip's name.
const CHIP_PAD: f32 = 6.5;
/// How far a press on an application moves before it is a drag.
const DRAG: f64 = 6.0;

#[derive(Default)]
pub struct Launcher {
    open: Option<Open>,
    /// A press on an application: where, and which (its entry's id). Let go
    /// there, it starts; moved, the launcher closes and it is dragged to the
    /// dock (so this outlives the panel).
    pick: Option<(Point<f64, Logical>, String)>,
    picture: Option<(u64, MemoryRenderBuffer)>,
    backdrop: crate::backdrop::Slot,
}

struct Open {
    at: Rectangle<i32, Logical>,
    field: Field,
    /// The category chosen (an index into TABS); None: All.
    tab: Option<usize>,
    chips: Vec<Chip>,
    /// How wide the chips are together, and how far their row is scrolled.
    chips_w: f32,
    chips_scroll: f32,
    chip_hover: Option<usize>,
    /// The favorite or row Enter starts: the pointer's or the arrows'.
    chosen: Option<Spot>,
    /// The footer's button under the pointer.
    foot_hover: Option<Spot>,
    scroll: i32,
    /// A finger down on it: where it came down, the scroll then, and whether
    /// it has moved far enough to scroll (a tap acts when the finger lifts).
    finger: Option<(Point<f64, Logical>, i32, bool)>,
    /// A press in the search field, held: moving selects.
    field_drag: bool,
    /// The scroll bar's thumb held (where in it), and whether the bar is
    /// wide: once the pointer has stayed near it, as every scroll bar.
    bar_drag: Option<i32>,
    bar_wide: bool,
    bar_wait: Option<Instant>,
    /// What the field last showed and since when: the caret blinks from there.
    blink: (Field, Instant),
    person: String,
}

/// A chip of the category row: its category (None: All), its name, its left
/// end in the row and its width.
struct Chip {
    tab: Option<usize>,
    name: &'static str,
    x: f32,
    w: f32,
}

/// What the panel shows now.
struct Shown {
    panel: Panel,
    /// Places in the shelf's list of applications.
    favorites: Vec<usize>,
    rows: Vec<Row>,
    /// The named actions found, which the rows point to.
    actions: Vec<Action>,
}

/// A row as it is drawn: the application's icon, or none for an action.
struct Tile {
    at: Rect,
    name: String,
    icon: Option<Arc<crate::shelf::Icon>>,
    action: bool,
    lit: bool,
}

impl Open {
    /// A point of the screens in the panel's own points.
    fn local(&self, pos: Point<f64, Logical>) -> (i32, i32) {
        (pos.x.floor() as i32 - self.at.loc.x, pos.y.floor() as i32 - self.at.loc.y)
    }

    fn chip_at(&self, panel: &Panel, x: i32) -> Option<usize> {
        let x = (x - panel.chips().x) as f32 + self.chips_scroll;
        self.chips.iter().position(|c| (c.x..c.x + c.w).contains(&x))
    }

    fn chips_max(&self, panel: &Panel) -> f32 {
        (self.chips_w - panel.chips().w as f32).max(0.0)
    }

    /// Another category, its chip brought into view.
    fn choose_tab(&mut self, panel: &Panel, chip: usize) {
        let Some(c) = self.chips.get(chip) else { return };
        self.tab = c.tab;
        // With a little of the next one, which says there are more.
        let (x, w, room) = (c.x, c.w, panel.chips().w as f32);
        self.chips_scroll = self.chips_scroll.min(x - 20.0).max(x + w + 20.0 - room).clamp(0.0, self.chips_max(panel));
        self.field.clear();
        (self.chosen, self.scroll) = (None, 0);
    }

    /// After the text changed: searching is over every category, its first
    /// find chosen (Enter takes it).
    fn typed(&mut self) {
        self.scroll = 0;
        self.chosen = None;
        if !self.field.is_blank() {
            (self.tab, self.chips_scroll) = (None, 0.0);
            self.chosen = Some(Spot::Row(0));
        }
    }
}

impl Server {
    pub fn launcher_is_open(&self) -> bool {
        self.launcher.open.is_some()
    }

    pub fn launcher_close(&mut self) {
        if self.launcher.open.take().is_some() {
            tracing::info!("apps: closed");
            self.launcher.picture = None;
            self.redraw_all();
        }
    }

    /// Is `pos` on the open panel (dispatch.rs: a press elsewhere closes it)?
    pub fn launcher_contains(&self, pos: Point<f64, Logical>) -> bool {
        self.launcher.open.as_ref().is_some_and(|o| o.at.to_f64().contains(pos))
    }

    /// Open the launcher (or close it, if open) over the dock's button: above
    /// it on a dock at the bottom, below it on one at the top, beside it on
    /// one at a side; in the middle of the pointer's screen without a dock.
    pub fn launcher_toggle(&mut self) {
        // No launcher at the login screen (review C3).
        if crate::greeter() {
            return;
        }
        if self.launcher_is_open() {
            return self.launcher_close();
        }
        let gap = vergence_look::SHELF_POPUP_GAP as i32;
        let items = self.shelf_items().len();
        let dock = self.shelf_dock(items);
        let screen = dock
            .and_then(|d| self.space.outputs().filter_map(|o| self.space.output_geometry(o)).find(|g| g.overlaps(d)))
            .or_else(|| self.output_at_pointer())
            .or_else(|| self.shelf_screen());
        let Some(screen) = screen else { return };
        let area = self.work_area(screen);
        let (top, foot) = (area.loc.y + gap, area.loc.y + area.size.h - gap);
        let w = launcher::WIDTH;
        let mut h = launcher::HEIGHT.min(foot - top);
        let placement = self.shelf.config.placement();
        let at: Point<i32, Logical> = match dock {
            Some(d) => {
                let mid = (screen.loc.x + screen.size.w / 2, screen.loc.y + screen.size.h / 2);
                let side = match placement.place {
                    Place::Edge(e) => e,
                    // A free dock: away from the nearer edge.
                    Place::Free { upright: true, .. } if d.loc.x < mid.0 => Edge::Left,
                    Place::Free { upright: true, .. } => Edge::Right,
                    Place::Free { .. } if d.loc.y < mid.1 => Edge::Top,
                    Place::Free { .. } => Edge::Bottom,
                };
                let x = d.loc.x - launcher::LEFT_OF_BUTTON;
                let beside = (d.loc.y - launcher::LEFT_OF_BUTTON).min(foot - h).max(top);
                match side {
                    Edge::Bottom => {
                        h = h.min(d.loc.y - gap - top);
                        (x, d.loc.y - gap - h)
                    }
                    Edge::Top => {
                        let y = d.loc.y + d.size.h + gap;
                        h = h.min(foot - y);
                        (x, y)
                    }
                    Edge::Left => (d.loc.x + d.size.w + gap, beside),
                    Edge::Right => (d.loc.x - gap - w, beside),
                }
                .into()
            }
            None => (area.loc.x + (area.size.w - w) / 2, area.loc.y + (area.size.h - h) / 2).into(),
        };
        let x = at.x.min(area.loc.x + area.size.w - gap - w).max(area.loc.x + gap);
        self.close_menu();
        self.app_menu_close();
        let (chips, chips_w) = self.launcher_chips();
        self.launcher.open = Some(Open {
            at: Rectangle::new((x, at.y).into(), (w, h).into()),
            field: Field::default(),
            tab: None,
            chips,
            chips_w,
            chips_scroll: 0.0,
            chip_hover: None,
            chosen: None,
            foot_hover: None,
            scroll: 0,
            finger: None,
            field_drag: false,
            bar_drag: None,
            bar_wide: false,
            bar_wait: None,
            blink: (Field::default(), Instant::now()),
            person: person_name(),
        });
        tracing::info!("apps: opened");
        self.redraw_all();
    }

    /// The chips: All, then each category that has an application.
    fn launcher_chips(&mut self) -> (Vec<Chip>, f32) {
        let fonts = self.shelf.fonts.get_or_insert_with(Fonts::system);
        let face = fonts.face("sans-serif", 500, false).or_else(|| fonts.face("sans-serif", 400, false));
        let mut chips: Vec<Chip> = std::iter::once(None)
            .chain(launcher::tabs(&self.shelf.apps).into_iter().map(Some))
            .map(|tab| {
                let name = tab.map_or("All", |t| launcher::TABS[t]);
                let w = face.map_or(0.0, |f| fonts.layout(f, CHIP_SIZE, name).1);
                Chip { tab, name, x: 0.0, w: w + 2.0 * CHIP_PAD }
            })
            .collect();
        let widths: Vec<f32> = chips.iter().map(|c| c.w).collect();
        let room = (launcher::WIDTH - 24) as f32;
        let (places, total) = launcher::chip_places(&widths, room);
        for (c, x) in chips.iter_mut().zip(places) {
            c.x = x;
        }
        (chips, total)
    }

    /// What the open panel shows now.
    fn launcher_shown(&self) -> Option<Shown> {
        let o = self.launcher.open.as_ref()?;
        let searching = !o.field.is_blank();
        let apps = launcher::search_in(&self.shelf.apps, &o.field.text, o.tab);
        let actions = if searching {
            let all = self.actions_all();
            vergence_shell::actions::search(&all, &o.field.text).into_iter().map(|i| all[i].clone()).collect()
        } else {
            Vec::new()
        };
        let favorites = if searching || o.tab.is_some() {
            Vec::new()
        } else {
            launcher::favorites(&self.shelf.apps, self.shelf.config.favorites.as_deref())
        };
        let rows = launcher::rows(&self.shelf.apps, &apps, &actions, &o.field.text);
        let panel = Panel { height: o.at.size.h, favorites: favorites.len(), rows: rows.len() };
        Some(Shown { panel, favorites, rows, actions })
    }

    /// The application (its entry's id) a favorite or a row is; none for an action.
    fn launcher_app(&self, shown: &Shown, spot: Spot) -> Option<String> {
        let i = match spot {
            Spot::Favorite(i) => *shown.favorites.get(i)?,
            Spot::Row(i) => match shown.rows.get(i)? {
                Row::App(i) => *i,
                Row::Action(_) => return None,
            },
            _ => return None,
        };
        self.shelf.apps.get(i).map(|e| e.id.clone())
    }

    /// A click, a tap or Enter on something in the panel.
    fn launcher_do(&mut self, spot: Spot) {
        let Some(shown) = self.launcher_shown() else { return };
        match spot {
            Spot::Lock => {
                self.launcher_close();
                self.lock_request("the launcher");
            }
            Spot::Power => {
                self.launcher_close();
                self.session_dialog_open();
            }
            Spot::Favorite(_) | Spot::Row(_) => {
                if let Some(id) = self.launcher_app(&shown, spot) {
                    self.launcher_close();
                    return self.shelf_act(Act::Start(id));
                }
                let Spot::Row(i) = spot else { return };
                let Some(Row::Action(a)) = shown.rows.get(i) else { return };
                let a = &shown.actions[*a];
                self.launcher_close();
                if let Err(e) = self.action_run(&a.id) {
                    tracing::warn!("apps: {e}");
                }
            }
            Spot::Field | Spot::Chips | Spot::Bar => {}
        }
    }

    /// A key pressed while the panel is open.
    pub fn launcher_key(&mut self, sym: u32, typed: Option<char>, mods: vergence_seat::keyboard::Mods) {
        let Some(shown) = self.launcher_shown() else { return };
        let Some(o) = self.launcher.open.as_mut() else { return };
        // The field's clipboard keys (a field like any other).
        if mods.ctrl && !mods.alt {
            match sym {
                key::KEY_c | key::KEY_C => {
                    if let Some(t) = o.field.selected() {
                        self.server_copy(t);
                    }
                    return;
                }
                key::KEY_x | key::KEY_X => {
                    if let Some(t) = o.field.cut() {
                        o.typed();
                        self.server_copy(t);
                        self.redraw_all();
                    }
                    return;
                }
                key::KEY_v | key::KEY_V => {
                    return self.server_paste(|st, text| {
                        if let Some(o) = st.launcher.open.as_mut()
                            && o.field.paste(&text)
                        {
                            o.typed();
                            st.redraw_all();
                        }
                    });
                }
                _ => {}
            }
        }
        // Tab goes through the categories.
        if matches!(sym, key::KEY_Tab | key::KEY_ISO_Left_Tab) {
            let back = mods.shift || sym == key::KEY_ISO_Left_Tab;
            let (n, now) = (o.chips.len().max(1), o.chips.iter().position(|c| c.tab == o.tab).unwrap_or(0));
            o.choose_tab(&shown.panel, if back { now + n - 1 } else { now + 1 } % n);
            return self.redraw_all();
        }
        let Some(k) = field_key(sym, typed, mods) else { return };
        let empty = o.field.text.is_empty();
        let step = match k {
            Key::Enter => {
                if let Some(spot) = o.chosen {
                    self.launcher_do(spot);
                }
                return;
            }
            Key::Escape if empty => return self.launcher_close(),
            Key::Escape => {
                o.field.clear();
                o.typed();
                return self.redraw_all();
            }
            Key::Up => Some(Step::Up),
            Key::Down => Some(Step::Down),
            Key::PageUp => Some(Step::PageUp),
            Key::PageDown => Some(Step::PageDown),
            // In the text while there is some, else among the applications.
            Key::Left if empty => Some(Step::Left),
            Key::Right if empty => Some(Step::Right),
            Key::Home if empty => Some(Step::First),
            Key::End if empty => Some(Step::Last),
            _ => None,
        };
        if let Some(step) = step {
            o.chosen = shown.panel.step(o.chosen, step);
            match o.chosen {
                Some(Spot::Row(i)) => o.scroll = shown.panel.reveal(i, o.scroll),
                _ => o.scroll = 0,
            }
        } else if o.field.key(k) == Some(true) {
            o.typed();
        }
        self.redraw_all();
    }

    /// The byte of the search text nearest `pos`.
    fn launcher_caret(&mut self, pos: Point<f64, Logical>) -> Option<usize> {
        let o = self.launcher.open.as_ref()?;
        let x = (pos.x - o.at.loc.x as f64) as f32 - launcher_field().x as f32 - FIELD_TEXT;
        let fonts = self.shelf.fonts.get_or_insert_with(Fonts::system);
        let face = fonts.face("sans-serif", 400, false)?;
        Some(caret_at(fonts, face, FIELD_SIZE, &o.field.text, x))
    }

    /// A button pressed on the panel.
    pub fn launcher_press(&mut self, pos: Point<f64, Logical>, button: u32) {
        if button == vergence_seat::BTN_RIGHT {
            return self.launcher_menu(pos);
        }
        if button != vergence_seat::BTN_LEFT {
            return;
        }
        let Some(shown) = self.launcher_shown() else { return };
        // As every scroll bar: a press on its track goes there, or a page
        // toward it, as chosen in Settings › Mouse.
        let paging = matches!(
            self.settings.current.get(&(crate::settings::LOOK.to_string(), "scroll-bar-click".to_string())),
            Some(vergence_protocol::bus::SettingValue::U32(1))
        );
        let Some(o) = self.launcher.open.as_mut() else { return };
        // A finger does nothing yet: lifted where it came down it is a tap,
        // moved it scrolls.
        if self.touch.fingers_last {
            o.finger = Some((pos, o.scroll, false));
            return;
        }
        let (x, y) = o.local(pos);
        match shown.panel.at(x, y, o.scroll) {
            Some(Spot::Field) => {
                o.field_drag = true;
                let shift = self.input.keys.as_ref().is_some_and(|k| k.mods().shift);
                self.launcher_place_caret(pos, shift);
            }
            Some(Spot::Bar) => {
                let Some(t) = shown.panel.thumb(o.scroll, false) else { return };
                let on_thumb = (t.y..t.bottom()).contains(&y);
                if paging && !on_thumb {
                    let page = shown.panel.list().h * 9 / 10;
                    o.scroll = (o.scroll + if y < t.y { -page } else { page }).clamp(0, shown.panel.max_scroll());
                } else {
                    let grab = if on_thumb { y - t.y } else { t.h / 2 };
                    o.bar_drag = Some(grab);
                    o.scroll = shown.panel.scroll_for_thumb(y - grab);
                }
                self.redraw_all();
            }
            // An application: a click when let go, a drag to the dock when moved.
            Some(spot) => match self.launcher_app(&shown, spot) {
                Some(id) => self.launcher.pick = Some((pos, id)),
                None => self.launcher_click(pos),
            },
            None => {}
        }
    }

    /// The caret put where the pointer is (`extend`: selecting to there).
    fn launcher_place_caret(&mut self, pos: Point<f64, Logical>, extend: bool) {
        let at = self.launcher_caret(pos);
        if let (Some(at), Some(o)) = (at, self.launcher.open.as_mut()) {
            o.field.place(at, extend);
            self.redraw_all();
        }
    }

    /// A click (or a tap) at `pos`.
    fn launcher_click(&mut self, pos: Point<f64, Logical>) {
        let Some(shown) = self.launcher_shown() else { return };
        let Some(o) = self.launcher.open.as_mut() else { return };
        let (x, y) = o.local(pos);
        match shown.panel.at(x, y, o.scroll) {
            Some(Spot::Field) => self.launcher_place_caret(pos, false),
            Some(Spot::Chips) => {
                if let Some(i) = o.chip_at(&shown.panel, x) {
                    o.choose_tab(&shown.panel, i);
                    self.redraw_all();
                }
            }
            Some(spot) => self.launcher_do(spot),
            None => {}
        }
    }

    /// The button let go, or the finger lifted.
    pub fn launcher_release(&mut self) {
        // An application dragged out: pinned if let go on the dock.
        if self.shelf_lifting_new() {
            self.launcher.pick = None;
            return self.shelf_drop_lifted();
        }
        let picked = self.launcher.pick.take();
        let Some(o) = self.launcher.open.as_mut() else { return };
        o.field_drag = false;
        if o.bar_drag.take().is_some() {
            return self.redraw_all();
        }
        let tapped = o.finger.take().filter(|(_, _, moved)| !moved).map(|(at, ..)| at);
        if let Some(at) = tapped.or(picked.map(|(at, _)| at)) {
            self.launcher_click(at);
        }
    }

    /// Escape during a drag out of the launcher (shelf.rs): the press is forgotten.
    pub fn launcher_pick_clear(&mut self) {
        self.launcher.pick = None;
    }

    /// A right press on an application: its menu, at the pointer.
    fn launcher_menu(&mut self, pos: Point<f64, Logical>) {
        let Some(shown) = self.launcher_shown() else { return };
        let Some(o) = self.launcher.open.as_mut() else { return };
        let (x, y) = o.local(pos);
        let Some(spot) = shown.panel.at(x, y, o.scroll) else { return };
        let Some(id) = self.launcher_app(&shown, spot) else { return };
        if let Some(o) = self.launcher.open.as_mut() {
            o.chosen = Some(spot);
        }
        let config = &self.shelf.config;
        let favorites = launcher::favorite_ids(config.favorites.as_deref());
        let mut acts = vec![
            (Act::Start(id.clone()), "Open".to_string()),
            if config.pinned.contains(&id) {
                (Act::Unpin(id.clone()), "Unpin from the dock".to_string())
            } else {
                (Act::Pin(id.clone()), "Pin to the dock".to_string())
            },
        ];
        if favorites.contains(&id) {
            acts.push((Act::Unfavorite(id), "Remove from favorites".to_string()));
        } else if launcher::favorites(&self.shelf.apps, config.favorites.as_deref()).len() < launcher::MOST_FAVORITES {
            acts.push((Act::Favorite(id), "Add to favorites".to_string()));
        }
        let at = Rectangle::new(pos.to_i32_floor(), (1, 1).into());
        self.open_shelf_menu(at, Edge::Bottom, acts);
        self.redraw_all();
    }

    /// The pointer (or the finger) moved.
    pub fn launcher_hover(&mut self, pos: Point<f64, Logical>) {
        // A press on an application that moves: the launcher makes way and
        // the application goes with the pointer, to be let go on the dock.
        if let Some((from, id)) = self.launcher.pick.clone() {
            if self.shelf_lifting_new() {
                self.shelf_lift_at(pos);
            } else if ((pos.x - from.x).abs() > DRAG || (pos.y - from.y).abs() > DRAG)
                && let Some(e) = self.shelf.apps.iter().find(|e| e.id == id).cloned()
            {
                self.launcher_close();
                self.shelf_lift_new(e.id, e.name, e.icon, pos);
            }
            return;
        }
        // Under an application's own menu nothing else is chosen.
        if self.launcher.open.is_none() || self.menu_is_open() {
            return;
        }
        let Some(shown) = self.launcher_shown() else { return };
        let panel = shown.panel;
        let Some(o) = self.launcher.open.as_mut() else { return };
        if o.field_drag {
            return self.launcher_place_caret(pos, true);
        }
        let (x, y) = o.local(pos);
        if let Some((from, scroll, moved)) = o.finger {
            let dy = from.y - pos.y;
            if moved || dy.abs() > DRAG {
                o.finger = Some((from, scroll, true));
                o.scroll = (scroll + dy.round() as i32).clamp(0, panel.max_scroll());
                self.redraw_all();
            }
            return;
        }
        if let Some(grab) = o.bar_drag {
            let to = panel.scroll_for_thumb(y - grab);
            if to != o.scroll {
                o.scroll = to;
                self.redraw_all();
            }
            return;
        }
        let spot = panel.at(x, y, o.scroll);
        let was = (o.chosen, o.foot_hover, o.chip_hover, o.bar_wide);
        // Off them the choice stays: Enter still starts it.
        if let Some(s @ (Spot::Favorite(_) | Spot::Row(_))) = spot {
            o.chosen = Some(s);
        }
        o.foot_hover = spot.filter(|s| matches!(s, Spot::Lock | Spot::Power));
        o.chip_hover = if spot == Some(Spot::Chips) { o.chip_at(&panel, x) } else { None };
        let mut settle = None;
        if spot != Some(Spot::Bar) {
            (o.bar_wide, o.bar_wait) = (false, None);
        } else if !o.bar_wide && o.bar_wait.is_none() {
            let since = Instant::now();
            o.bar_wait = Some(since);
            settle = Some(since);
        }
        let changed = was != (o.chosen, o.foot_hover, o.chip_hover, o.bar_wide);
        if let Some(since) = settle {
            let _ = self.loop_handle.insert_source(Timer::from_duration(BAR_SETTLE), move |_, _, st| {
                // Still near it since then: wide now.
                if let Some(o) = st.launcher.open.as_mut().filter(|o| o.bar_wait == Some(since)) {
                    (o.bar_wide, o.bar_wait) = (true, None);
                    st.redraw_all();
                }
                TimeoutAction::Drop
            });
        }
        if changed {
            self.redraw_all();
        }
    }

    /// The wheel or a touchpad over the panel: the list scrolls, or the
    /// chips' row when it is wider than the panel.
    pub fn launcher_scroll(&mut self, pos: Point<f64, Logical>, dx: f64, dy: f64) {
        if !self.launcher_contains(pos) || self.menu_is_open() {
            return;
        }
        let Some(shown) = self.launcher_shown() else { return };
        let Some(o) = self.launcher.open.as_mut() else { return };
        let (x, y) = o.local(pos);
        let was = (o.scroll, o.chips_scroll);
        if shown.panel.at(x, y, o.scroll) == Some(Spot::Chips) {
            let by = if dx.abs() > dy.abs() { dx } else { dy };
            o.chips_scroll = (o.chips_scroll + (by * WHEEL) as f32).clamp(0.0, o.chips_max(&shown.panel));
        } else {
            o.scroll = (o.scroll + (dy * WHEEL).round() as i32).clamp(0, shown.panel.max_scroll());
        }
        if was != (o.scroll, o.chips_scroll) {
            self.launcher_hover(pos);
            self.redraw_all();
        }
    }

    /// For `vctl apps`: whether it is open; its place and what it shows.
    pub fn launcher_report(&self) -> String {
        let (Some(o), Some(shown)) = (self.launcher.open.as_ref(), self.launcher_shown()) else {
            return "closed".into();
        };
        let name = |i: &usize| self.shelf.apps[*i].name.as_str();
        let favorites: Vec<&str> = shown.favorites.iter().map(name).collect();
        let rows: Vec<&str> = shown
            .rows
            .iter()
            .take(40)
            .map(|r| match r {
                Row::App(i) => name(i),
                Row::Action(i) => shown.actions[*i].name.as_str(),
            })
            .collect();
        format!(
            "open at {},{} {}x{}; typed {:?}; category {}; chosen {:?}; scroll {} of {}\nfavorites: {}\nlist: {}",
            o.at.loc.x,
            o.at.loc.y,
            o.at.size.w,
            o.at.size.h,
            o.field.text,
            o.tab.map_or("All", |t| launcher::TABS[t]),
            o.chosen,
            o.scroll,
            shown.panel.max_scroll(),
            favorites.join(", "),
            rows.join(", ")
        )
    }

    /// The panel's elements on `out`: its picture, and the frost behind it.
    pub fn launcher_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        out: Rectangle<i32, Logical>,
        scale: f64,
    ) -> Vec<SceneElement> {
        let Some(shown) = self.launcher_shown() else { return Vec::new() };
        let motion = self.motion_wanted();
        let Some(o) = self.launcher.open.as_mut() else { return Vec::new() };
        let at = o.at;
        if !at.overlaps(out) {
            return Vec::new();
        }
        // An application came or went: still within the list.
        o.scroll = o.scroll.clamp(0, shown.panel.max_scroll());
        // The caret blinks, shown at once after a change; steady where
        // motion is not wanted.
        if o.blink.0 != o.field {
            o.blink = (o.field.clone(), Instant::now());
        }
        let since = o.blink.1.elapsed().as_millis();
        let caret_on = !motion || (since / CARET_BLINK_MS as u128).is_multiple_of(2);
        let (scroll, chosen) = (o.scroll, o.chosen);
        if motion {
            self.redraw_in_ms(crate::wake::until_next_step(since, CARET_BLINK_MS));
        }

        // The favorites and the rows in view, each with its icon once that has come.
        let panel = shown.panel;
        let list = panel.list();
        let pixels = |points: i32| (points as f64 * scale).round() as u32;
        let app = |st: &mut Server, i: usize, at: Rect, size: i32, spot: Spot| {
            let (name, icon) = (st.shelf.apps[i].name.clone(), st.shelf.apps[i].icon.clone());
            Tile { at, name, icon: st.shelf_icon(&icon, pixels(size)), action: false, lit: chosen == Some(spot) }
        };
        let mut favorites = Vec::new();
        for (k, i) in shown.favorites.iter().enumerate() {
            favorites.push(app(self, *i, panel.favorite(k), launcher::FAVORITE_ICON, Spot::Favorite(k)));
        }
        let mut rows = Vec::new();
        for k in 0..panel.rows {
            let r = panel.row(k, scroll);
            if r.bottom() <= list.y || r.y >= list.bottom() {
                continue;
            }
            rows.push(match shown.rows[k] {
                Row::App(i) => app(self, i, r, launcher::ROW_ICON, Spot::Row(k)),
                Row::Action(i) => Tile {
                    at: r,
                    name: shown.actions[i].name.clone(),
                    icon: None,
                    action: true,
                    lit: chosen == Some(Spot::Row(k)),
                },
            });
        }

        let light = self.light_style();
        // Frosted, its ground is the frost drawn under its picture.
        let frost = self.frost_program(renderer);
        let Some(o) = self.launcher.open.as_ref() else { return Vec::new() };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (&o.field, caret_on, o.tab, o.chips_scroll.to_bits(), o.chip_hover, o.foot_hover, scroll, &o.person)
            .hash(&mut hasher);
        (o.bar_wide || o.bar_drag.is_some(), light, frost.is_some(), scale.to_bits(), at.size.h).hash(&mut hasher);
        for t in favorites.iter().chain(&rows) {
            (t.at.x, t.at.y, &t.name, t.icon.is_some(), t.lit).hash(&mut hasher);
        }
        let stamp = hasher.finish();
        if self.launcher.picture.as_ref().map(|(k, _)| *k) != Some(stamp) {
            let accent = self.accent();
            let fonts = self.shelf.fonts.get_or_insert_with(Fonts::system);
            let scene = draw(o, &panel, &favorites, &rows, fonts, accent, caret_on, light, frost.is_none(), scale);
            match vergence_render::Cpu::new().render(&scene, fonts, scale as f32, Color::rgba(0, 0, 0, 0)) {
                Ok(p) => {
                    let size = (p.width as i32, p.height as i32);
                    let buffer =
                        MemoryRenderBuffer::from_slice(&p.data, Fourcc::Abgr8888, size, 1, Transform::Normal, None);
                    self.launcher.picture = Some((stamp, buffer));
                }
                Err(e) => {
                    tracing::warn!("apps: the launcher could not be drawn: {e}");
                    return Vec::new();
                }
            }
        }
        let Some((_, buffer)) = &self.launcher.picture else { return Vec::new() };
        let a = (at.loc - out.loc).to_f64().to_physical(scale).to_i32_round::<i32>();
        let b = (at.loc + at.size.to_point() - out.loc).to_f64().to_physical(scale).to_i32_round::<i32>();
        let src = Rectangle::<f64, Logical>::from_size(((b.x - a.x) as f64, (b.y - a.y) as f64).into());
        let mut elements = Vec::new();
        if let Ok(el) = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            a.to_f64(),
            buffer,
            None,
            Some(src),
            Some(at.size),
            Kind::Unspecified,
        ) {
            elements.push(SceneElement::Memory(el));
        }
        if let Some(program) = frost {
            let s = vergence_look::launcher_look(light);
            let step = vergence_look::frost_strength(self.look_setting("frost")) / vergence_look::FROST_STRENGTH;
            let look = crate::backdrop::Look {
                tint: crate::backdrop::unit(s.ground),
                strength: (s.strength * step).min(1.0),
                // The fainter ink is what must read on it (WCAG's 4.5:1 for text).
                ink: crate::backdrop::unit(s.ink_off),
                need: 4.5,
                radius: vergence_look::frost_radius(self.look_setting("frost")) * scale as f32,
                corner: vergence_look::LAUNCHER_RADIUS * scale as f32,
                bottom: true,
                cap: false,
                level: false,
            };
            let dst = Rectangle::<i32, Physical>::new(a, (b.x - a.x, b.y - a.y).into());
            let mut slot = self.launcher.backdrop.take();
            if let Some(e) = crate::backdrop::element(renderer, &mut slot, dst, program, &look) {
                elements.push(SceneElement::Backdrop(e));
            }
            self.launcher.backdrop = slot;
        }
        elements
    }
}

/// The search field's place in the panel (the same at every height).
fn launcher_field() -> Rect {
    Panel { height: launcher::HEIGHT, favorites: 0, rows: 0 }.field()
}

fn solid(c: Rgb) -> Color {
    Color::rgb(c.0, c.1, c.2)
}

fn over((c, a): (Rgb, u8)) -> Color {
    Color::rgba(c.0, c.1, c.2, a)
}

fn rect(r: Rect) -> SceneRect {
    SceneRect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32)
}

/// The panel's picture. `ground`: with its ground (no frost under it).
#[allow(clippy::too_many_arguments)]
fn draw(
    o: &Open,
    panel: &Panel,
    favorites: &[Tile],
    rows: &[Tile],
    fonts: &mut Fonts,
    accent: Color,
    caret_on: bool,
    light: bool,
    ground: bool,
    scale: f64,
) -> Scene {
    let s = vergence_look::launcher_look(light);
    let (ink, ink_off) = (solid(s.ink), solid(s.ink_off));
    let regular = fonts.face("sans-serif", 400, false);
    let medium = fonts.face("sans-serif", 500, false).or(regular);
    let (w, h) = (launcher::WIDTH as f32, panel.height as f32);
    let mut scene = Scene::new(w, h);
    let whole = SceneRect::new(0.0, 0.0, w, h);
    if ground {
        scene.fill_rounded(whole, vergence_look::LAUNCHER_RADIUS, solid(s.ground));
    }
    scene.stroke(whole, vergence_look::LAUNCHER_RADIUS, vergence_look::EDGE, over(s.edge));

    // The search field: a magnifier, then what is typed or what to do.
    let f = rect(panel.field());
    scene.fill_rounded(f, 11.0, over(s.field));
    scene.stroke(f, 11.0, vergence_look::EDGE, over(s.edge));
    let (cx, cy) = (f.x + 20.0, f.y + f.h / 2.0 - 1.0);
    scene.stroke(SceneRect::new(cx - 5.0, cy - 5.0, 10.0, 10.0), 5.0, 1.6, ink_off);
    scene.line(ScenePoint::new(cx + 3.6, cy + 3.6), ScenePoint::new(cx + 7.6, cy + 7.6), 1.6, ink_off);
    if let Some(face) = regular {
        let field = SceneRect::new(f.x + FIELD_TEXT, f.y + 9.0, f.w - FIELD_TEXT - 12.0, f.h - 18.0);
        let hint = "Search apps and actions";
        field_text(&mut scene, fonts, face, FIELD_SIZE, &o.field, field, (ink, ink_off, accent), caret_on, hint);
    }

    // The chips, cut off at the row's ends; the chosen one the orb's.
    let row = rect(panel.chips());
    scene.push_clip(row, 0.0);
    for (i, c) in o.chips.iter().enumerate() {
        let r = SceneRect::new(row.x + c.x - o.chips_scroll, row.y, c.w, row.h);
        if r.x + r.w < row.x || r.x > row.x + row.w {
            continue;
        }
        let on = c.tab == o.tab;
        if on {
            gradient(&mut scene, r, r.h / 2.0, vergence_look::ORB_TOP, vergence_look::ORB_FOOT);
        } else {
            scene.fill_rounded(r, r.h / 2.0, over(if o.chip_hover == Some(i) { s.hover } else { s.chip }));
        }
        if let Some(face) = medium {
            let color = if on { solid(vergence_look::ORB_INK) } else { ink };
            let base = baseline(fonts, face, CHIP_SIZE, r);
            vergence_render::text(
                &mut scene,
                fonts,
                face,
                CHIP_SIZE,
                color,
                ScenePoint::new(r.x + CHIP_PAD, base),
                c.name,
            );
        }
    }
    scene.pop_clip();

    for t in favorites {
        let r = rect(t.at);
        if t.lit {
            scene.fill_rounded(SceneRect::new(r.x + 2.0, r.y, r.w - 4.0, r.h), 10.0, over(s.hover));
        }
        let side = launcher::FAVORITE_ICON as f32;
        icon(&mut scene, fonts, t, SceneRect::new(r.x + (r.w - side) / 2.0, r.y + 6.0, side, side), light, scale);
        if let Some(face) = medium {
            let label = fitted(fonts, face, CHIP_SIZE, &t.name, r.w - 6.0);
            let x = (r.x + (r.w - fonts.layout(face, CHIP_SIZE, &label).1) / 2.0).round();
            let base = baseline(fonts, face, CHIP_SIZE, SceneRect::new(r.x, r.y + 55.0, r.w, 20.0));
            vergence_render::text(&mut scene, fonts, face, CHIP_SIZE, ink, ScenePoint::new(x, base), &label);
        }
    }
    scene.fill(rect(panel.line()), over(s.line));

    // The list, cut off at its part's edges.
    let list = rect(panel.list());
    scene.push_clip(list, 0.0);
    for t in rows {
        let r = rect(t.at);
        if t.lit {
            scene.fill_rounded(r, 8.0, over(s.hover));
        }
        let side = launcher::ROW_ICON as f32;
        icon(&mut scene, fonts, t, SceneRect::new(r.x + 8.0, r.y + (r.h - side) / 2.0, side, side), light, scale);
        if let Some(face) = regular {
            let x = r.x + 8.0 + side + 12.0;
            let label = fitted(fonts, face, 13.5, &t.name, r.x + r.w - 8.0 - x);
            let base = baseline(fonts, face, 13.5, r);
            vergence_render::text(&mut scene, fonts, face, 13.5, ink, ScenePoint::new(x, base), &label);
        }
    }
    if rows.is_empty()
        && let Some(face) = regular
    {
        let base = baseline(fonts, face, 13.5, SceneRect::new(list.x, list.y + 6.0, list.w, 36.0));
        let said = if o.field.is_blank() { "No applications" } else { "Nothing of that name" };
        vergence_render::text(&mut scene, fonts, face, 13.5, ink_off, ScenePoint::new(list.x + 10.0, base), said);
    }
    scene.pop_clip();
    if let Some(t) = panel.thumb(o.scroll, o.bar_wide || o.bar_drag.is_some()) {
        let t = rect(t);
        scene.fill_rounded(t, t.w / 2.0, over(s.bar));
    }

    // The footer: the person, Lock, and Power (which asks what to do).
    scene.fill(rect(panel.foot_line()), over(s.line));
    let (lock, power) = (rect(panel.lock()), rect(panel.power()));
    if let Some(face) = medium {
        let x = list.x + 10.0;
        let name = fitted(fonts, face, 13.5, &o.person, lock.x - 8.0 - x);
        let base = baseline(fonts, face, 13.5, lock);
        vergence_render::text(&mut scene, fonts, face, 13.5, ink, ScenePoint::new(x, base), &name);
    }
    for (spot, r) in [(Spot::Lock, lock), (Spot::Power, power)] {
        if o.foot_hover == Some(spot) {
            scene.fill_rounded(r, 8.0, over(s.hover));
        }
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        use std::f32::consts::{FRAC_PI_2, PI};
        if spot == Spot::Lock {
            scene.stroke(SceneRect::new(cx - 5.5, cy - 0.8, 11.0, 7.6), 1.8, 1.5, ink);
            arc(&mut scene, (cx, cy - 3.4), 3.0, PI, 2.0 * PI, ink);
            for x in [cx - 3.0, cx + 3.0] {
                scene.line(ScenePoint::new(x, cy - 3.4), ScenePoint::new(x, cy - 0.8), 1.5, ink);
            }
        } else {
            arc(&mut scene, (cx, cy + 0.6), 6.0, -FRAC_PI_2 + 0.7, 1.5 * PI - 0.7, ink);
            scene.line(ScenePoint::new(cx, cy - 6.6), ScenePoint::new(cx, cy - 0.4), 1.5, ink);
        }
    }
    scene
}

/// An application's icon in `square`: its picture, or until that has come
/// (and for one with none) its first letter on a tile; an action's mark.
fn icon(scene: &mut Scene, fonts: &mut Fonts, t: &Tile, square: SceneRect, light: bool, scale: f64) {
    if let Some(i) = &t.icon {
        let (w, h) = (i.width as f32 / scale as f32, i.height as f32 / scale as f32);
        let picture = scene.image(Image { width: i.width, height: i.height, rgba: i.rgba.clone() });
        let at = SceneRect::new(square.x + (square.w - w) / 2.0, square.y + (square.h - h) / 2.0, w, h);
        scene.draw_image(picture, at, 1.0);
        return;
    }
    let s = vergence_look::shelf_look(light);
    scene.fill_rounded(square, square.w * 0.23, solid(s.tile));
    let letter = if t.action {
        "\u{203a}".to_string()
    } else {
        t.name.chars().find(|c| c.is_alphanumeric()).map_or("?".into(), |c| c.to_uppercase().collect())
    };
    let Some(face) = fonts.face("sans-serif", 700, false) else { return };
    let size = square.h * 0.5;
    let x = square.x + (square.w - fonts.layout(face, size, &letter).1) / 2.0;
    let base = baseline(fonts, face, size, square);
    vergence_render::text(scene, fonts, face, size, solid(s.tile_ink), ScenePoint::new(x, base), &letter);
}

/// The baseline that sets a line of text in the middle of `r`.
fn baseline(fonts: &mut Fonts, face: vergence_text::FaceId, size: f32, r: SceneRect) -> f32 {
    let m = fonts.metrics(face, size);
    (r.y + (r.h - (m.ascent + m.descent)) / 2.0 + m.ascent).round()
}

/// `text`, or as much of it as `room` holds with an ellipsis.
fn fitted(fonts: &mut Fonts, face: vergence_text::FaceId, size: f32, text: &str, room: f32) -> String {
    let mut t: String = text.chars().filter(|c| !c.is_control()).take(120).collect();
    if fonts.layout(face, size, &t).1 <= room {
        return t;
    }
    while t.pop().is_some() {
        let cut = format!("{}\u{2026}", t.trim_end());
        if fonts.layout(face, size, &cut).1 <= room {
            return cut;
        }
    }
    t
}

/// `r` filled from `top` to `foot`, a point at a time.
fn gradient(scene: &mut Scene, r: SceneRect, radius: f32, top: Rgb, foot: Rgb) {
    scene.push_clip(r, radius);
    let steps = r.h.ceil() as i32;
    for i in 0..steps {
        let k = i as f32 / (steps - 1).max(1) as f32;
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
        let c = Color::rgb(mix(top.0, foot.0), mix(top.1, foot.1), mix(top.2, foot.2));
        scene.fill(SceneRect::new(r.x, r.y + i as f32, r.w, 1.0), c);
    }
    scene.pop_clip();
}

/// An arc of a circle from angle `a` to `b` (radians, y down), as short lines.
fn arc(scene: &mut Scene, (cx, cy): (f32, f32), r: f32, a: f32, b: f32, ink: Color) {
    let steps = 24;
    let at = |i: i32| {
        let t = a + (b - a) * i as f32 / steps as f32;
        ScenePoint::new(cx + r * t.cos(), cy + r * t.sin())
    };
    for i in 0..steps {
        scene.line(at(i), at(i + 1), 1.5, ink);
    }
}

/// The person's name for the footer: their full name in the password file,
/// else their login.
fn person_name() -> String {
    let login = std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).unwrap_or_default();
    let full = std::fs::read_to_string("/etc/passwd").ok().and_then(|t| {
        let line = t.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() > 4 && f[0] == login)?;
        Some(line[4].split(',').next().unwrap_or("").trim().to_string())
    });
    let name = full.filter(|n| !n.is_empty()).unwrap_or(login);
    name.chars().filter(|c| !c.is_control()).take(40).collect()
}
