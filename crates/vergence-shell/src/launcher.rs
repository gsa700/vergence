//! The launcher (the panel the dock's orb opens): which applications a typed
//! word finds and in what order, which are its favorites, where everything
//! in the panel stands, and where the arrow keys take the choice. Plain data:
//! the server draws it and gives it the pointer and the keys.

use crate::{Rect, desktop::Entry};

/// The launcher's category tabs after "All": a short fixed list, each shown
/// only when it has an application (shelf milestone 2), from the
/// freedesktop main categories entries declare.
pub const TABS: [&str; 9] =
    ["Internet", "Office", "Graphics", "Sound & Video", "Development", "Games", "Education", "Utilities", "System"];

/// The tab an entry belongs in: the first of its categories that is one of
/// the main ones, folded into TABS; None for an entry that declares none
/// (it is found under All and by typing).
pub fn tab_of(e: &Entry) -> Option<usize> {
    e.categories.iter().find_map(|c| match c.as_str() {
        "Network" => Some(0),
        "Office" => Some(1),
        "Graphics" => Some(2),
        "AudioVideo" | "Audio" | "Video" => Some(3),
        "Development" => Some(4),
        "Game" => Some(5),
        "Education" | "Science" => Some(6),
        "Utility" => Some(7),
        "Settings" | "System" => Some(8),
        _ => None,
    })
}

/// The favorites until the person chooses their own, by desktop entry id.
pub const FAVORITES: [&str; 5] =
    ["vergence-files", "vergence-browser", "vergence-term", "vergence-edit", "vergence-settings"];

/// How many favorites stand in a row, and how many there may be.
pub const ACROSS: usize = 5;
pub const MOST_FAVORITES: usize = 2 * ACROSS;

/// The favorites' ids: the person's own, or the first ones ([`FAVORITES`]).
pub fn favorite_ids(chosen: Option<&[String]>) -> Vec<String> {
    match chosen {
        Some(ids) => ids.to_vec(),
        None => FAVORITES.iter().map(|s| s.to_string()).collect(),
    }
}

/// The favorites to show, as places in `entries`, in their own order (they
/// never move by being used: a place learned stays). One whose application
/// is gone or hidden is left out, and is back when the application is.
pub fn favorites(entries: &[Entry], chosen: Option<&[String]>) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for id in favorite_ids(chosen) {
        if let Some(i) = entries.iter().position(|e| e.id == id && !e.hidden && !e.no_display)
            && !out.contains(&i)
        {
            out.push(i);
        }
    }
    out.truncate(MOST_FAVORITES);
    out
}

/// The applications to show for what has been typed, as places in
/// `entries`. Nothing typed: every one that is to be shown (not hidden,
/// not NoDisplay), by name. Something typed: those whose name has a word
/// beginning with it, then those with it anywhere in the name, then in what
/// kind of program it is (GenericName: "browser" finds Firefox), then in a
/// keyword, then in its comment; by name within each. Case is not looked at.
pub fn search(entries: &[Entry], typed: &str) -> Vec<usize> {
    search_in(entries, typed, None)
}

/// [`search`] in one tab (an index into TABS), or all of them. Typing
/// searches every tab whatever is chosen: the tab chosen applies to the
/// list with nothing typed.
pub fn search_in(entries: &[Entry], typed: &str, tab: Option<usize>) -> Vec<usize> {
    let typed = typed.trim().to_lowercase();
    let mut found: Vec<(u8, String, usize)> = Vec::new();
    for (index, e) in entries.iter().enumerate() {
        if e.hidden || e.no_display {
            continue;
        }
        if typed.is_empty() && tab.is_some() && tab_of(e) != tab {
            continue;
        }
        let name = e.name.to_lowercase();
        let rank =
            if typed.is_empty() || name.split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(&typed)) {
                0
            } else if name.contains(&typed) {
                1
            } else if e.generic_name.to_lowercase().contains(&typed) {
                2
            } else if e.keywords.iter().any(|k| k.to_lowercase().contains(&typed)) {
                3
            } else if e.comment.to_lowercase().contains(&typed) {
                4
            } else {
                continue;
            };
        found.push((rank, name, index));
    }
    found.sort();
    found.into_iter().map(|(.., index)| index).collect()
}

/// A row of the list while something is typed: an application (its place in
/// the entries) or a named action (its place among those found).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    App(usize),
    Action(usize),
}

/// The rows for what is typed: the applications and actions with it in their
/// names, then those found by their other words. So "mu" gives Mute before
/// the players, which are only about music. Applications come first in each.
pub fn rows(entries: &[Entry], apps: &[usize], actions: &[crate::actions::Action], typed: &str) -> Vec<Row> {
    let typed = typed.trim().to_lowercase();
    let named = |name: &str| name.to_lowercase().contains(&typed);
    let (a, b): (Vec<usize>, Vec<usize>) = apps.iter().partition(|i| named(&entries[**i].name));
    let (c, d): (Vec<usize>, Vec<usize>) = (0..actions.len()).partition(|i| named(&actions[*i].name));
    let (app, action) = (|v: Vec<usize>| v.into_iter().map(Row::App), |v: Vec<usize>| v.into_iter().map(Row::Action));
    app(a).chain(action(c)).chain(app(b)).chain(action(d)).collect()
}

/// The tabs to show after All: indices into TABS, in its order, of those
/// with an application to show.
pub fn tabs(entries: &[Entry]) -> Vec<usize> {
    let shown: Vec<usize> = entries.iter().filter(|e| !e.hidden && !e.no_display).filter_map(tab_of).collect();
    (0..TABS.len()).filter(|t| shown.contains(t)).collect()
}

/// The panel's size and the room round its contents, in points. The size is
/// the same whatever is installed and whatever is typed: only the list in
/// it scrolls, so nothing in the panel moves as applications come.
pub const WIDTH: i32 = 440;
pub const HEIGHT: i32 = 560;
const PAD: i32 = 12;
const FIELD_H: i32 = 38;
const CHIPS_Y: i32 = PAD + FIELD_H + 10;
pub const CHIP_H: i32 = 24;
const FAVORITES_Y: i32 = CHIPS_Y + CHIP_H + 8;
const FAVORITE_H: i32 = 78;
/// The sizes of an application's icon among the favorites and in the list.
pub const FAVORITE_ICON: i32 = 48;
pub const ROW_ICON: i32 = 26;
pub const ROW_H: i32 = 36;
/// The room over the list's first row and under its last.
const LIST_PAD: i32 = 6;
const FOOT_H: i32 = 44;
const FOOT_BUTTON: i32 = 32;
/// How far left of the dock's button the panel begins, so it stands over
/// the button and not out from its edge.
pub const LEFT_OF_BUTTON: i32 = 36;
const MIN_THUMB: i32 = vergence_look::SCROLL_BAR_MIN_THUMB as i32;

/// Something in the panel that can be pointed at or chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spot {
    Field,
    /// The row of chips (which one: the server, which measures their names).
    Chips,
    /// A favorite, by its place among them.
    Favorite(usize),
    /// A row of the list.
    Row(usize),
    /// The scroll bar's strip.
    Bar,
    Lock,
    Power,
}

/// Where everything stands in the panel, from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panel {
    /// Its height ([`HEIGHT`], or less on a screen with less room).
    pub height: i32,
    /// The favorites shown now (none while searching or in a category).
    pub favorites: usize,
    /// The rows in the list.
    pub rows: usize,
}

impl Panel {
    pub fn field(&self) -> Rect {
        Rect::new(PAD, PAD, WIDTH - 2 * PAD, FIELD_H)
    }

    pub fn chips(&self) -> Rect {
        Rect::new(PAD, CHIPS_Y, WIDTH - 2 * PAD, CHIP_H)
    }

    pub fn favorite(&self, i: usize) -> Rect {
        let (row, col) = ((i / ACROSS) as i32, (i % ACROSS) as i32);
        let w = WIDTH - 2 * PAD;
        let (x0, x1) = (w * col / ACROSS as i32, w * (col + 1) / ACROSS as i32);
        Rect::new(PAD + x0, FAVORITES_Y + row * FAVORITE_H, x1 - x0, FAVORITE_H)
    }

    /// The line over the list.
    pub fn line(&self) -> Rect {
        let rows = self.favorites.div_ceil(ACROSS) as i32;
        Rect::new(PAD, FAVORITES_Y + rows * FAVORITE_H + if rows > 0 { 9 } else { 2 }, WIDTH - 2 * PAD, 1)
    }

    /// The part of the panel the list scrolls in.
    pub fn list(&self) -> Rect {
        let top = self.line().bottom();
        Rect::new(PAD, top, WIDTH - 2 * PAD, (self.foot_line().y - top).max(0))
    }

    /// Row `i` with the list scrolled by `scroll`; it may be out of the list's part.
    pub fn row(&self, i: usize, scroll: i32) -> Rect {
        let list = self.list();
        Rect::new(list.x, list.y + LIST_PAD + i as i32 * ROW_H - scroll, list.w - PAD - 2, ROW_H)
    }

    pub fn foot_line(&self) -> Rect {
        Rect::new(PAD, self.height - FOOT_H - 1, WIDTH - 2 * PAD, 1)
    }

    pub fn power(&self) -> Rect {
        Rect::new(
            WIDTH - PAD - FOOT_BUTTON - 8,
            self.height - FOOT_H + (FOOT_H - FOOT_BUTTON) / 2,
            FOOT_BUTTON,
            FOOT_BUTTON,
        )
    }

    pub fn lock(&self) -> Rect {
        let p = self.power();
        Rect::new(p.x - FOOT_BUTTON - 5, p.y, p.w, p.h)
    }

    /// What is at a point of the panel.
    pub fn at(&self, x: i32, y: i32, scroll: i32) -> Option<Spot> {
        let inside = |r: Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
        if inside(self.field()) {
            return Some(Spot::Field);
        }
        if inside(self.chips()) {
            return Some(Spot::Chips);
        }
        if let Some(i) = (0..self.favorites).find(|i| inside(self.favorite(*i))) {
            return Some(Spot::Favorite(i));
        }
        if inside(self.lock()) {
            return Some(Spot::Lock);
        }
        if inside(self.power()) {
            return Some(Spot::Power);
        }
        let list = self.list();
        if y < list.y || y >= list.bottom() {
            return None;
        }
        if self.max_scroll() > 0 && x >= WIDTH - vergence_look::SCROLL_BAR_NEAR as i32 - 4 && x < WIDTH {
            return Some(Spot::Bar);
        }
        (0..self.rows).find(|i| inside(self.row(*i, scroll))).map(Spot::Row)
    }

    /// The furthest the list scrolls.
    pub fn max_scroll(&self) -> i32 {
        (self.rows as i32 * ROW_H + 2 * LIST_PAD - self.list().h).max(0)
    }

    /// The scroll that shows row `i` whole, moving as little as it can.
    pub fn reveal(&self, i: usize, scroll: i32) -> i32 {
        let top = i as i32 * ROW_H;
        scroll.min(top).max(top + ROW_H + 2 * LIST_PAD - self.list().h).clamp(0, self.max_scroll())
    }

    /// The rows a page is.
    pub fn page(&self) -> usize {
        (self.list().h / ROW_H - 1).max(1) as usize
    }

    /// The scroll bar's track: the list's part, a little in from its ends.
    fn track(&self) -> Rect {
        let l = self.list();
        Rect::new(l.x, l.y + 4, l.w, (l.h - 8).max(1))
    }

    /// The scroll bar's thumb, when the rows don't fit.
    pub fn thumb(&self, scroll: i32, wide: bool) -> Option<Rect> {
        let max = self.max_scroll();
        if max == 0 {
            return None;
        }
        let (track, view) = (self.track(), self.list().h);
        let h = (track.h as i64 * view as i64 / (view + max) as i64) as i32;
        let h = h.max(MIN_THUMB).min(track.h);
        let y = track.y + ((track.h - h) as i64 * scroll.clamp(0, max) as i64 / max as i64) as i32;
        let w = if wide { vergence_look::SCROLL_BAR_WIDE } else { vergence_look::SCROLL_BAR_W } as i32;
        Some(Rect::new(track.right() + 2 - w, y, w, h))
    }

    /// The scroll for a thumb dragged so its top is at `top`.
    pub fn scroll_for_thumb(&self, top: i32) -> i32 {
        let Some(t) = self.thumb(0, false) else { return 0 };
        let track = self.track();
        let room = track.h - t.h;
        if room <= 0 {
            return 0;
        }
        ((top - track.y).clamp(0, room) as i64 * self.max_scroll() as i64 / room as i64) as i32
    }

    /// Where a key takes the choice (a favorite or a row): Down from nothing
    /// is the list's first row, Up from there the favorites over it; along
    /// the favorites Left and Right; none leaves the panel. Home and End are
    /// the list's ends.
    pub fn step(&self, from: Option<Spot>, step: Step) -> Option<Spot> {
        let row = |i: usize| (self.rows > 0).then(|| Spot::Row(i.min(self.rows - 1)));
        let favorite = |i: usize| (self.favorites > 0).then(|| Spot::Favorite(i.min(self.favorites - 1)));
        let last_line = self.favorites.saturating_sub(1) / ACROSS;
        let to = match (from, step) {
            (_, Step::First) => row(0),
            (_, Step::Last) => row(usize::MAX),
            (Some(Spot::Favorite(i)), Step::Left) => favorite(i.saturating_sub(1)),
            (Some(Spot::Favorite(i)), Step::Right) => favorite(i + 1),
            (Some(Spot::Favorite(i)), Step::Up | Step::PageUp) => favorite(if i >= ACROSS { i - ACROSS } else { i }),
            (Some(Spot::Favorite(i)), Step::Down) if i / ACROSS < last_line => favorite(i + ACROSS),
            (Some(Spot::Favorite(_)), Step::Down | Step::PageDown) => row(0),
            (Some(Spot::Row(0)), Step::Up) => favorite(last_line * ACROSS),
            (Some(Spot::Row(i)), Step::Up) => row(i - 1),
            (Some(Spot::Row(i)), Step::Down) => row(i + 1),
            (Some(Spot::Row(i)), Step::PageUp) => row(i.saturating_sub(self.page())),
            (Some(Spot::Row(i)), Step::PageDown) => row(i + self.page()),
            // Nothing chosen yet.
            (_, Step::Right) => favorite(0),
            (_, Step::Down | Step::PageDown) => row(0),
            _ => None,
        };
        to.or(from)
    }
}

/// A key that moves the choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
}

/// Where chips of these widths stand in a row `room` points wide (each
/// chip's left end) and how wide they are together: spread over the row
/// when they nearly fill it, close together otherwise. Wider than the row,
/// it scrolls sideways.
pub fn chip_places(widths: &[f32], room: f32) -> (Vec<f32>, f32) {
    let sum: f32 = widths.iter().sum();
    let gaps = widths.len().saturating_sub(1).max(1) as f32;
    let gap = ((room - sum) / gaps).clamp(3.0, 8.0);
    let mut x = 0.0;
    let places = widths
        .iter()
        .map(|w| {
            let at = x;
            x += w + gap;
            at
        })
        .collect();
    (places, (x - gap).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, generic: &str, categories: &str, keywords: &[&str], comment: &str) -> Entry {
        Entry {
            id: name.to_lowercase(),
            name: name.into(),
            generic_name: generic.into(),
            categories: categories.split(';').filter(|c| !c.is_empty()).map(str::to_string).collect(),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            comment: comment.into(),
            ..Entry::default()
        }
    }

    fn apps() -> Vec<Entry> {
        vec![
            app("Firefox", "Web Browser", "Network;WebBrowser;", &["internet", "www"], "Browse the World Wide Web"),
            app("Terminal", "Terminal", "System;TerminalEmulator;", &["shell", "command"], "Use the command line"),
            app("AlbumWall", "Music Player", "AudioVideo;Audio;Player;", &[], "Your albums on the wall"),
            app("Settings", "", "Settings;", &["preferences"], "Change the desktop's settings"),
            app("htop", "Process Viewer", "System;Monitor;ConsoleOnly;", &["cpu"], "Show what runs"),
            app("Notes", "", "", &[], "Jot things down"),
        ]
    }

    #[test]
    fn categories_fold_into_the_short_list_of_tabs() {
        let a = apps();
        let names: Vec<Option<&str>> = a.iter().map(|e| tab_of(e).map(|t| TABS[t])).collect();
        assert_eq!(
            names,
            [Some("Internet"), Some("System"), Some("Sound & Video"), Some("System"), Some("System"), None]
        );
    }

    #[test]
    fn what_kind_of_program_it_is_and_its_comment_are_searched() {
        let a = apps();
        let names = |found: Vec<usize>| found.into_iter().map(|i| a[i].name.clone()).collect::<Vec<_>>();
        assert_eq!(names(search(&a, "browser")), ["Firefox"], "GenericName finds it");
        assert_eq!(names(search(&a, "music")), ["AlbumWall"]);
        assert_eq!(names(search(&a, "jot")), ["Notes"], "the comment, last");
        assert_eq!(names(search(&a, "term")), ["Terminal"], "a name's word first");
        assert_eq!(names(search(&a, "cpu")), ["htop"], "a keyword");
    }

    #[test]
    fn a_tab_narrows_the_list_until_something_is_typed() {
        let a = apps();
        let names = |found: Vec<usize>| found.into_iter().map(|i| a[i].name.clone()).collect::<Vec<_>>();
        assert_eq!(names(search_in(&a, "", Some(8))), ["htop", "Settings", "Terminal"]);
        assert_eq!(names(search_in(&a, "", Some(0))), ["Firefox"]);
        assert_eq!(names(search_in(&a, "browser", Some(8))), ["Firefox"], "typing searches every tab");
        assert_eq!(search_in(&a, "", None).len(), 6);
    }

    #[test]
    fn only_tabs_with_applications_show() {
        let shown: Vec<&str> = tabs(&apps()).into_iter().map(|t| TABS[t]).collect();
        assert_eq!(shown, ["Internet", "Sound & Video", "System"]);
    }

    #[test]
    fn favorites_are_the_persons_or_the_first_ones_and_keep_their_places() {
        let mut list = apps();
        for id in ["vergence-settings", "vergence-files", "vergence-term"] {
            let mut e = app(id, "", "Utility;", &[], "");
            e.id = id.into();
            list.push(e);
        }
        let ids = |f: Vec<usize>| f.into_iter().map(|i| list[i].id.clone()).collect::<Vec<_>>();
        // The first ones that are installed, in their order.
        assert_eq!(ids(favorites(&list, None)), ["vergence-files", "vergence-term", "vergence-settings"]);
        let own: Vec<String> = ["htop", "gone", "firefox", "htop"].map(String::from).to_vec();
        assert_eq!(ids(favorites(&list, Some(&own))), ["htop", "firefox"], "each once, one not installed left out");
        assert!(favorites(&list, Some(&[])).is_empty(), "none is a choice too");
    }

    #[test]
    fn what_has_the_word_in_its_name_comes_before_what_is_about_it() {
        use crate::actions::{Action, search as find};
        let a = apps();
        let all = [Action::new("mute", "Mute sound", "quiet"), Action::new("next", "Next track", "music song")];
        let found: Vec<Action> = find(&all, "mu").into_iter().map(|i| all[i].clone()).collect();
        let names: Vec<&str> = rows(&a, &search(&a, "mu"), &found, "mu")
            .into_iter()
            .map(|r| match r {
                Row::App(i) => a[i].name.as_str(),
                Row::Action(i) => found[i].name.as_str(),
            })
            .collect();
        assert_eq!(names, ["Mute sound", "AlbumWall", "Next track"]);
        // Nothing typed: every application, as it was.
        assert_eq!(rows(&a, &[2, 0], &[], ""), [Row::App(2), Row::App(0)]);
    }

    #[test]
    fn the_panel_is_one_size_and_its_list_scrolls() {
        let p = Panel { height: HEIGHT, favorites: 5, rows: 40 };
        // Everything inside, nothing over anything else.
        let (l, f) = (p.list(), p.foot_line());
        assert!(p.field().bottom() < p.chips().y && p.chips().bottom() < p.favorite(0).y);
        assert!(p.favorite(4).bottom() < l.y && p.favorite(4).right() == WIDTH - PAD);
        assert_eq!(l.bottom(), f.y);
        assert!(p.power().bottom() < HEIGHT && p.power().right() < WIDTH && p.lock().right() < p.power().x);
        // More room for the list without the favorites, on the same panel.
        let searching = Panel { favorites: 0, ..p };
        assert!(searching.list().h > l.h + 70 && searching.foot_line() == f);
        // A second row of favorites comes out of the list.
        assert_eq!(Panel { favorites: 6, ..p }.list().h, l.h - 78);
        // What is where; a row scrolled out of the list is not there.
        assert_eq!(p.at(20, 20, 0), Some(Spot::Field));
        assert_eq!(p.at(20, p.chips().y + 3, 0), Some(Spot::Chips));
        assert_eq!(p.at(WIDTH / 2, p.favorite(2).y + 20, 0), Some(Spot::Favorite(2)));
        assert_eq!(p.at(60, l.y + 10, 0), Some(Spot::Row(0)));
        assert_eq!(p.at(60, l.y + 10, 72), Some(Spot::Row(2)));
        assert_eq!(p.at(60, f.y + 20, 72), None, "the footer, not the rows under it");
        assert_eq!(p.at(WIDTH - 12, l.y + 60, 0), Some(Spot::Bar));
        // Shown whole at both ends.
        let end = p.reveal(39, 0);
        assert_eq!(end, p.max_scroll());
        assert!(p.row(39, end).bottom() <= l.bottom());
        assert_eq!(p.reveal(0, end), 0);
        assert_eq!(p.reveal(1, 0), 0, "in view already: nothing moves");
        // The thumb from end to end, and back from where it is dragged.
        let (top, foot) = (p.thumb(0, false).unwrap(), p.thumb(end, false).unwrap());
        assert!(top.y >= l.y && foot.bottom() <= l.bottom() && foot.right() < WIDTH);
        assert_eq!((p.scroll_for_thumb(top.y), p.scroll_for_thumb(foot.y)), (0, end));
        assert_eq!(Panel { rows: 3, ..p }.thumb(0, false), None);
    }

    #[test]
    fn the_keys_go_through_the_favorites_and_the_list() {
        use Spot::{Favorite, Row};
        let p = Panel { height: HEIGHT, favorites: 7, rows: 20 };
        assert_eq!(p.step(None, Step::Down), Some(Row(0)));
        assert_eq!(p.step(None, Step::Up), None);
        assert_eq!(p.step(None, Step::Right), Some(Favorite(0)));
        assert_eq!(p.step(Some(Row(0)), Step::Up), Some(Favorite(5)), "the favorites' row just over it");
        assert_eq!(p.step(Some(Favorite(5)), Step::Up), Some(Favorite(0)));
        assert_eq!(p.step(Some(Favorite(3)), Step::Down), Some(Favorite(6)), "onto a short row's end");
        assert_eq!(p.step(Some(Favorite(6)), Step::Right), Some(Favorite(6)));
        assert_eq!(p.step(Some(Favorite(6)), Step::Down), Some(Row(0)));
        assert_eq!(p.step(Some(Row(19)), Step::Down), Some(Row(19)));
        assert_eq!(p.step(Some(Row(4)), Step::Last), Some(Row(19)));
        assert_eq!(p.step(Some(Row(4)), Step::Left), Some(Row(4)));
        // Searching: no favorites over the list; nothing found, nothing chosen.
        let searching = Panel { favorites: 0, rows: 2, ..p };
        assert_eq!(searching.step(Some(Row(0)), Step::Up), Some(Row(0)));
        assert_eq!(Panel { rows: 0, ..searching }.step(None, Step::Down), None);
    }

    #[test]
    fn chips_fill_their_row_or_stand_together() {
        let (x, w) = chip_places(&[100.0; 4], 416.0);
        assert!((w - 416.0).abs() < 0.01 && x[0] == 0.0, "spread over the row: {x:?}");
        assert_eq!(chip_places(&[50.0, 50.0], 416.0), (vec![0.0, 58.0], 108.0));
        let (_, w) = chip_places(&[100.0; 6], 416.0);
        assert_eq!(w, 615.0, "wider than the row: it scrolls");
    }

    fn entry(name: &str, keywords: &[&str]) -> Entry {
        Entry {
            id: name.to_lowercase().replace(' ', "-"),
            name: name.into(),
            exec: vec!["x".into()],
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            ..Entry::default()
        }
    }

    fn names<'a>(entries: &'a [Entry], typed: &str) -> Vec<&'a str> {
        search(entries, typed).into_iter().map(|i| entries[i].name.as_str()).collect()
    }

    #[test]
    fn typing_finds_by_word_start_then_anywhere_then_keywords() {
        let mut hidden = entry("Fire Hidden", &[]);
        hidden.no_display = true;
        let entries = vec![
            entry("Thunderbird", &["mail"]),
            entry("Firefox", &["web", "browser"]),
            entry("Campfire", &[]),
            entry("Web Fire Tool", &[]),
            entry("Files", &["firewire"]),
            hidden,
            entry("albumwall", &[]),
        ];
        // Nothing typed: all that are shown, by name, whatever their case.
        assert_eq!(names(&entries, ""), ["albumwall", "Campfire", "Files", "Firefox", "Thunderbird", "Web Fire Tool"]);
        // A word's start first, then anywhere in the name, then a keyword.
        assert_eq!(names(&entries, "fire"), ["Firefox", "Web Fire Tool", "Campfire", "Files"]);
        assert_eq!(names(&entries, "  FIRE "), names(&entries, "fire"));
        assert_eq!(names(&entries, "mail"), ["Thunderbird"]);
        assert!(names(&entries, "zzz").is_empty());
    }
}
