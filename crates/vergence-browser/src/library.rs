//! Navigate's Bookmarks & History window, opened from the app menu: the
//! folders at the left with History as the last of them, what is in the
//! one chosen at the right, and one search field over both. A bookmark or
//! a page of history chosen opens in the browser window's front tab (or a
//! new one); a bookmark is edited in place, moved to another folder, or
//! removed; a folder made; bookmarks imported from another browser's export.
//! A page is taken out of history, or its whole site forgotten (asked first:
//! its cookies go too). A right click on a line has what can be done with it.
//!
//! Like the settings window it holds no connection of its own to the web
//! service: it asks through the browser window (`Link::asks`), which sends
//! on a tab's view, and shows what the browser window was last told.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use crate::drops::{self, Dropped, Landing, Spot};
use vergence_protocol::web::{BOOKMARKS_OTHER, BOOKMARKS_TOOLBAR, BookmarkInfo, VisitInfo};
use vergence_ui::MenuLine;
use vergence_widgets::{
    Align, ButtonLook, DropOn, Edge, Element, Input, Length, Padding, Program, Theme, Waker, Window, button, choice,
    column, field, label, panel, row, scroll, space,
};

/// The right-click menu's lines.
mod cmd {
    pub const OPEN: u32 = 1;
    pub const OPEN_TAB: u32 = 2;
    pub const COPY_ADDRESS: u32 = 3;
    pub const BOOKMARK: u32 = 4;
    pub const EDIT: u32 = 5;
    pub const REMOVE: u32 = 6;
    pub const REMOVE_PAGE: u32 = 7;
    pub const FORGET_SITE: u32 = 8;
}

/// What the window asks the browser window to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// A page opened in the front tab, or in a new one.
    Open(String),
    OpenTab(String),
    /// A bookmark's name and address (a folder's name), its folder and place
    /// in it, removed; a folder made in a folder.
    Edit(u64, String, String),
    Move(u64, u64, u32),
    /// A page dropped in a folder: its folder and place, name and address.
    Keep(u64, u32, String, String),
    Remove(u64),
    NewFolder(u64, String),
    /// A page of history kept as a bookmark.
    Bookmark(String, String),
    /// Bookmarks imported from another browser's export.
    Import(String),
    /// History read from its newest (found by these words), and on.
    History(String),
    MoreHistory,
    /// A page gone from history and the trails; a site's pages, with its
    /// cookies and data.
    RemovePage(String),
    ForgetSite(String),
    /// The bookmarks read (the window just opened).
    Bookmarks,
}

/// What the browser window and this one share.
pub struct Link {
    /// The bookmarks, history and the last import, as last told.
    pub bookmarks: Option<vergence_widgets::Bookmarks>,
    pub history: Option<vergence_widgets::History>,
    pub imported: Option<vergence_widgets::Imported>,
    pub asks: Vec<Ask>,
    /// The window is open (one at a time), and the place it opens on.
    pub open: bool,
    pub start_on_history: bool,
    /// The bookmark being dragged, from this window or the bookmarks bar.
    pub dragging: Option<u64>,
    pub browser: Option<Waker>,
    pub library: Option<Waker>,
}

pub type Shared = Rc<RefCell<Link>>;

impl Link {
    pub fn new() -> Shared {
        Rc::new(RefCell::new(Link {
            bookmarks: None,
            history: None,
            imported: None,
            asks: Vec::new(),
            open: false,
            start_on_history: false,
            dragging: None,
            browser: None,
            library: None,
        }))
    }

    fn ask(link: &Shared, a: Ask) {
        let mut l = link.borrow_mut();
        l.asks.push(a);
        if let Some(w) = &l.browser {
            w.wake();
        }
    }
}

/// Where the window is: a folder, or History.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Folder(u64),
    History,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Place(Place),
    Search(String),
    /// A bookmark or folder chosen in the list (a folder chosen twice opens it).
    Choose(u64),
    /// A page of history chosen.
    ChooseVisit(String),
    /// A right click on a line: it is chosen, and its menu opens.
    MarkMenu(u64),
    VisitMenu(String),
    /// A bookmark or folder pulled away: a drag starts.
    MarkDrag(u64),
    /// The list's ground, under a drag.
    Ground,
    Open,
    OpenTab,
    Edit,
    EditName(String),
    EditAddress(String),
    EditDone,
    EditCancel,
    /// The chosen item moved to the folder at this index of the folder list.
    MoveTo(usize),
    Remove,
    NewFolder,
    BookmarkVisit,
    RemovePage,
    /// The chosen page's site forgotten: asked, answered.
    ForgetAsk,
    ForgetCancel,
    ForgetNow,
    Import,
    MoreHistory,
}

pub struct Library {
    link: Shared,
    theme: Theme,
    place: Place,
    query: String,
    /// The bookmark or folder chosen, or the page of history.
    chosen: Option<u64>,
    chosen_visit: Option<String>,
    /// A bookmark being edited: its id, name and address as typed.
    editing: Option<(u64, String, String)>,
    /// The site to forget, waiting for a yes.
    forgetting: Option<String>,
    /// Where the last right press was (the menu opens there).
    right_at: (f32, f32),
    /// Where what is dragged over the window would land.
    landing: Option<Landing>,
    /// A folder just made, chosen and edited once it is told.
    named_folder: Option<String>,
    /// Paths an Open dialog chose (handed back when it closes).
    picked: Arc<Mutex<Vec<PathBuf>>>,
    waker: Option<Waker>,
}

/// Words of a search all in a bookmark's name or address (any case).
fn matches(words: &[String], name: &str, uri: &str) -> bool {
    let text = format!("{}\n{}", name.to_lowercase(), uri.to_lowercase());
    words.iter().all(|w| text.contains(w.as_str()))
}

/// A bookmark's name as shown: its own, else its address.
fn shown_name(b: &BookmarkInfo) -> String {
    if b.name.is_empty() { b.uri.clone() } else { b.name.clone() }
}

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// History's groups, by local day: the visits' heading for `at` seconds.
fn day_heading(at: u64, now: u64) -> String {
    let local = |secs: u64| vergence_widgets::files::local(secs as i64);
    let (Some(day), Some(today)) = (local(at), local(now)) else { return "Earlier".into() };
    // Yesterday's noon: a day is an hour short or long when the clocks change.
    let since_noon = (today.hour as i64 - 12) * 3600 + (today.min * 60 + today.sec) as i64;
    let yesterday = local((now as i64 - since_noon - 86_400).max(0) as u64);
    if (day.year, day.yday) == (today.year, today.yday) {
        return "Today".into();
    }
    if yesterday.is_some_and(|y| (day.year, day.yday) == (y.year, y.yday)) {
        return "Yesterday".into();
    }
    let month = MONTHS[day.month.clamp(0, 11) as usize];
    let name = DAYS[weekday(day.year, day.month, day.mday)];
    let year = if day.year == today.year { String::new() } else { format!(", {}", day.year) };
    format!("{name}, {month} {}{year}", day.mday)
}

/// The day of the week (0: Sunday) of a date, its month from 0.
fn weekday(year: i32, month: i32, day: i32) -> usize {
    const SHIFT: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let month = month.clamp(0, 11);
    let y = if month < 2 { year - 1 } else { year };
    (y + y / 4 - y / 100 + y / 400 + SHIFT[month as usize] + day).rem_euclid(7) as usize
}

/// When `at` was, for a line with no heading to say the day: the time
/// today, else "Dec 11", or "Dec 2025" of another year.
fn short_date(at: u64, now: u64) -> String {
    let local = |secs: u64| vergence_widgets::files::local(secs as i64);
    let (Some(day), Some(today)) = (local(at), local(now)) else { return String::new() };
    let month = &MONTHS[day.month.clamp(0, 11) as usize][..3];
    if day.year != today.year {
        format!("{month} {}", day.year)
    } else if day.yday != today.yday {
        format!("{month} {}", day.mday)
    } else {
        time_of_day(at)
    }
}

/// The time of day of `at` seconds, as "2:03 PM".
fn time_of_day(at: u64) -> String {
    match vergence_widgets::files::local(at as i64) {
        Some(l) => {
            let h = if l.hour % 12 == 0 { 12 } else { l.hour % 12 };
            format!("{h}:{:02} {}", l.min, if l.hour < 12 { "AM" } else { "PM" })
        }
        None => String::new(),
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Library {
    pub fn new(link: Shared, theme: Theme) -> Library {
        let on_history = {
            let mut l = link.borrow_mut();
            l.open = true;
            std::mem::take(&mut l.start_on_history)
        };
        Link::ask(&link, Ask::Bookmarks);
        Link::ask(&link, Ask::History(String::new()));
        Library {
            link,
            theme,
            place: if on_history { Place::History } else { Place::Folder(BOOKMARKS_TOOLBAR) },
            query: String::new(),
            chosen: None,
            chosen_visit: None,
            editing: None,
            forgetting: None,
            right_at: (0.0, 0.0),
            landing: None,
            named_folder: None,
            picked: Arc::new(Mutex::new(Vec::new())),
            waker: None,
        }
    }

    fn bookmarks(&self) -> Option<vergence_widgets::Bookmarks> {
        self.link.borrow().bookmarks.clone()
    }

    /// The folders, each with its level, the fixed two first (the list at
    /// the left and the Move To choice alike).
    fn folders(list: &vergence_widgets::Bookmarks) -> Vec<(u64, String, usize)> {
        list.folders().into_iter().map(|(f, level)| (f.id, f.name.clone(), level)).collect()
    }

    fn sidebar(&self, list: Option<&vergence_widgets::Bookmarks>, t: &Theme) -> Element<Msg> {
        let mut items: Vec<Element<Msg>> = Vec::new();
        let item = |words: String, level: usize, picked: bool, place: Place, name: String| {
            let words = label(words).weight(if picked { 600 } else { 400 }).elide();
            button(
                row(vec![space().width(Length::Fixed(14.0 * level as f32)), words, space().width(Length::FILL)])
                    .width(Length::FILL),
            )
            .look(if self.lit(place) {
                ButtonLook::Chosen
            } else if picked {
                ButtonLook::Selected
            } else {
                ButtonLook::Plain
            })
            .padding(Padding::hv(5.0, 10.0))
            .width(Length::FILL)
            .on_press(Msg::Place(place))
            .on_drop(Msg::Place(place))
            .name(name)
        };
        if let Some(list) = list {
            for (id, name, level) in Library::folders(list) {
                let place = Place::Folder(id);
                items.push(item(name.clone(), level, self.place == place, place, format!("folder: {name}")));
            }
        }
        items.push(space().height(Length::Fixed(10.0)));
        items.push(item("History".into(), 0, self.place == Place::History, Place::History, "History".into()));
        panel(scroll(column(items).spacing(1.0).width(Length::FILL)))
            .color(t.card)
            .edge(t.line, 1.0)
            .radius(6.0)
            .padding(6.0)
            .width(Length::Fixed(230.0))
            .height(Length::FILL)
            .name("Folders")
    }

    /// What is dragged would go into the folder `place`.
    fn lit(&self, place: Place) -> bool {
        matches!(place, Place::Folder(id) if self.landing.is_some_and(|l| l.lights(id)))
    }

    /// Where a drop on `on` lands. What a search found is in no order of its
    /// own: only the folders at the left take a drop then.
    fn landing(&self, kinds: &[String], on: Option<DropOn<Msg>>) -> Option<Landing> {
        let action = drops::action(kinds);
        let (on, list) = (on?, self.bookmarks()?);
        let listed = self.query.trim().is_empty();
        let spot = match (on.message, self.place) {
            (Msg::Place(Place::Folder(id)), _) => Spot::Folder(id),
            (Msg::MarkMenu(id), Place::Folder(_)) if listed => Spot::Item(id, on.down),
            (Msg::Ground, Place::Folder(id)) if listed => Spot::End(id),
            _ => return None,
        };
        let moved = self.link.borrow().dragging.filter(|_| action == vergence_ui::DROP_MOVE);
        drops::landing(&list, spot, moved).filter(|_| action != vergence_ui::DROP_NONE)
    }

    /// A bookmark's or folder's line in the list.
    fn mark_row(&self, b: &BookmarkInfo, t: &Theme) -> Element<Msg> {
        let picked = self.chosen == Some(b.id);
        let look = if b.folder && self.lit(Place::Folder(b.id)) {
            ButtonLook::Chosen
        } else if picked {
            ButtonLook::Selected
        } else {
            ButtonLook::Plain
        };
        let words = if b.folder {
            row(vec![label(format!("▸ {}", b.name)).weight(600).elide().width(Length::FILL)])
        } else {
            row(vec![
                label(shown_name(b)).elide().width(Length::Fill(3)),
                label(b.uri.clone()).size(t.text_size - 1.0).color(t.dim).elide().width(Length::Fill(2)),
            ])
            .spacing(12.0)
        };
        button(words.width(Length::FILL))
            .look(look)
            .padding(Padding::hv(5.0, 10.0))
            .width(Length::FILL)
            .on_press(Msg::Choose(b.id))
            .on_menu(Msg::MarkMenu(b.id))
            .on_drag(Msg::MarkDrag(b.id))
            .name(if b.folder { format!("folder {}", b.name) } else { format!("bookmark {}", shown_name(b)) })
    }

    /// A page of history; `dated`: with its day, no heading above says it.
    fn visit_row(&self, v: &VisitInfo, dated: bool, t: &Theme) -> Element<Msg> {
        let picked = self.chosen_visit.as_deref() == Some(v.uri.as_str());
        let title = if v.title.is_empty() { v.uri.clone() } else { v.title.clone() };
        button(
            row(vec![
                label(if dated { short_date(v.at, now_secs()) } else { time_of_day(v.at) })
                    .size(t.text_size - 1.0)
                    .color(t.dim)
                    .width(Length::Fixed(72.0)),
                label(title.clone()).elide().width(Length::Fill(3)),
                label(vergence_browser::host_of(&v.uri))
                    .size(t.text_size - 1.0)
                    .color(t.dim)
                    .elide()
                    .width(Length::Fill(1)),
            ])
            .spacing(12.0)
            .width(Length::FILL),
        )
        .look(if picked { ButtonLook::Selected } else { ButtonLook::Plain })
        .padding(Padding::hv(5.0, 10.0))
        .width(Length::FILL)
        .on_press(Msg::ChooseVisit(v.uri.clone()))
        .on_menu(Msg::VisitMenu(v.uri.clone()))
        .name(format!("page {title}"))
    }

    fn heading(words: &str) -> Element<Msg> {
        panel(label(words.to_string()).weight(600)).padding(Padding { top: 10.0, bottom: 4.0, left: 10.0, right: 0.0 })
    }

    /// The list at the right: the place's items, or what a search found.
    fn list(&self, list: Option<&vergence_widgets::Bookmarks>, t: &Theme) -> Element<Msg> {
        let mut lines: Vec<Element<Msg>> = Vec::new();
        let words: Vec<String> = self.query.split_whitespace().map(str::to_lowercase).collect();
        let note = |s: &str| {
            panel(label(s.to_string()).color(t.dim).wrap().width(Length::FILL)).padding(Padding::hv(8.0, 10.0))
        };
        let history = self.link.borrow().history.clone();
        if !words.is_empty() {
            // A search: the bookmarks found, then the history found.
            let found: Vec<&BookmarkInfo> = list
                .map(|l| l.items.iter().filter(|b| !b.folder && matches(&words, &b.name, &b.uri)).take(200).collect())
                .unwrap_or_default();
            lines.push(Library::heading("Bookmarks"));
            if found.is_empty() {
                lines.push(note("No bookmarks have those words."));
            }
            lines.extend(found.into_iter().map(|b| self.mark_row(b, t)));
            lines.push(Library::heading("History"));
            match history.as_ref().filter(|h| h.query == self.query.trim()) {
                Some(h) if !h.visits.is_empty() => lines.extend(h.visits.iter().map(|v| self.visit_row(v, true, t))),
                Some(_) => lines.push(note("No pages in history have those words.")),
                None => lines.push(note("Looking…")),
            }
        } else {
            match self.place {
                Place::Folder(id) => match list {
                    None => lines.push(note("Asking the web service…")),
                    Some(list) => {
                        let items: Vec<&BookmarkInfo> = list.in_folder(id).collect();
                        if items.is_empty() {
                            lines.push(note(if id == BOOKMARKS_TOOLBAR {
                                "Nothing here yet. Bookmarks in this folder show on the bookmarks toolbar and on \
                                 the start page as Pinned."
                            } else {
                                "Nothing in this folder yet."
                            }));
                        }
                        let count = items.len();
                        lines.extend(items.into_iter().enumerate().map(|(i, b)| {
                            let line = self.landing.and_then(|l| l.line(id, i, count));
                            let edge = line.map(|after| if after { Edge::Bottom } else { Edge::Top });
                            self.mark_row(b, t).drop_line(edge)
                        }));
                    }
                },
                Place::History => match &history {
                    None => lines.push(note("Asking the web service…")),
                    Some(h) if h.visits.is_empty() => {
                        lines.push(note("No history yet: the pages you visit are listed here by day."))
                    }
                    Some(h) => {
                        let now = now_secs();
                        let mut last = String::new();
                        for v in &h.visits {
                            let heading = day_heading(v.at, now);
                            if heading != last {
                                lines.push(Library::heading(&heading));
                                last = heading;
                            }
                            lines.push(self.visit_row(v, false, t));
                        }
                        if h.more {
                            lines.push(
                                panel(button(label("Show More")).name("Show more history").on_press(Msg::MoreHistory))
                                    .padding(Padding::hv(8.0, 10.0)),
                            );
                        }
                    }
                },
            }
        }
        panel(scroll(column(lines).spacing(1.0).width(Length::FILL)))
            .color(t.card)
            .edge(t.line, 1.0)
            .radius(6.0)
            .padding(6.0)
            .width(Length::FILL)
            .height(Length::FILL)
            .on_drop(Msg::Ground)
            .name("List")
    }

    /// The row of what can be done with what is chosen.
    fn actions(&self, list: Option<&vergence_widgets::Bookmarks>, t: &Theme) -> Element<Msg> {
        let b = |words: &str, m: Option<Msg>| {
            let e = button(label(words.to_string())).name(words.to_string());
            match m {
                Some(m) => e.on_press(m),
                None => e,
            }
        };
        if let Some((_, name, uri)) = &self.editing {
            let folder = list.and_then(|l| self.chosen.and_then(|id| l.get(id))).is_some_and(|i| i.folder);
            let mut items = vec![
                label("Name").color(t.dim),
                field(name.clone(), Msg::EditName).on_submit(Msg::EditDone).name("Name").autofocus(),
            ];
            if !folder {
                items.push(label("Address").color(t.dim));
                items.push(field(uri.clone(), Msg::EditAddress).on_submit(Msg::EditDone).name("Address"));
            }
            items.push(b("Cancel", Some(Msg::EditCancel)));
            items.push(button(label("Save")).look(ButtonLook::Accent).name("Save").on_press(Msg::EditDone));
            return row(items).spacing(8.0).align(Align::Center).width(Length::FILL);
        }
        if let Some(site) = &self.forgetting {
            let words = format!(
                "Forget {site}? Its pages leave history and your trails, and its cookies and data on this computer \
                 are deleted: you are signed out there. Bookmarks stay."
            );
            return row(vec![
                label(words).wrap().width(Length::FILL),
                b("Cancel", Some(Msg::ForgetCancel)),
                button(label("Forget This Site"))
                    .look(ButtonLook::Accent)
                    .name("Forget This Site now")
                    .on_press(Msg::ForgetNow),
            ])
            .spacing(8.0)
            .align(Align::Center)
            .width(Length::FILL);
        }
        let chosen = list.and_then(|l| self.chosen.and_then(|id| l.get(id)));
        let mut items: Vec<Element<Msg>> = Vec::new();
        if self.place == Place::History || self.chosen_visit.is_some() {
            let some = self.chosen_visit.is_some();
            items.push(b("Open", some.then_some(Msg::Open)));
            items.push(b("Open in New Tab", some.then_some(Msg::OpenTab)));
            items.push(b("Bookmark", some.then_some(Msg::BookmarkVisit)));
            items.push(b("Remove from History", some.then_some(Msg::RemovePage)));
            items.push(b("Forget This Site…", self.chosen_site().map(|_| Msg::ForgetAsk)));
        } else {
            let page = chosen.filter(|c| !c.folder).is_some();
            let fixed = chosen.is_some_and(|c| c.parent == 0);
            let removable = chosen.is_some_and(|c| list.is_some_and(|l| Library::removable(l, c)));
            items.push(b("Open", page.then_some(Msg::Open)));
            items.push(b("Open in New Tab", page.then_some(Msg::OpenTab)));
            items.push(b("Edit", (chosen.is_some() && !fixed).then_some(Msg::Edit)));
            items.push(b("Remove", removable.then_some(Msg::Remove)));
            if let (Some(c), Some(list)) = (chosen.filter(|c| c.parent != 0), list) {
                let folders = Library::folders(list);
                let names = folders.iter().map(|(_, n, level)| format!("{}{n}", "    ".repeat(*level))).collect();
                let at = folders.iter().position(|(id, _, _)| *id == c.parent);
                items.push(label("Move to").color(t.dim));
                items.push(choice(names, at, Msg::MoveTo).name("Move to"));
            }
        }
        items.push(space().width(Length::FILL));
        if self.place != Place::History {
            items.push(b("New Folder", Some(Msg::NewFolder)));
        }
        row(items).spacing(8.0).align(Align::Center).width(Length::FILL)
    }

    /// The site of the page of history chosen (none: a file).
    fn chosen_site(&self) -> Option<String> {
        self.chosen_visit.as_deref().map(vergence_browser::host_of).filter(|h| !h.is_empty())
    }

    /// A bookmark or folder that can go: not one of the fixed two, nor a
    /// folder with anything in it.
    fn removable(list: &vergence_widgets::Bookmarks, b: &BookmarkInfo) -> bool {
        b.parent != 0 && (!b.folder || list.in_folder(b.id).next().is_none())
    }

    /// The folder the window is in (a new folder goes there).
    fn folder(&self) -> u64 {
        match self.place {
            Place::Folder(id) => id,
            Place::History => BOOKMARKS_OTHER,
        }
    }
}

impl Program for Library {
    type Message = Msg;

    fn title(&self) -> String {
        "Bookmarks & History".into()
    }

    fn app_id(&self) -> String {
        crate::APP_ID.into()
    }

    fn role(&self) -> String {
        "library".into()
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let list = self.bookmarks();
        let imported = self.link.borrow().imported.clone();
        let mut top = vec![
            field(self.query.clone(), Msg::Search)
                .placeholder("Search bookmarks and history")
                .search()
                .name("Search bookmarks and history")
                .width(Length::FILL),
            button(label("Import from Firefox…")).name("Import from Firefox").on_press(Msg::Import),
        ];
        if let Some(i) = imported {
            let words = if !i.error.is_empty() {
                format!("Could not import: {}", i.error)
            } else {
                let mut w = format!("Imported {} bookmarks in {} folders", i.bookmarks, i.folders);
                if i.already > 0 {
                    w.push_str(&format!("; {} already here", i.already));
                }
                if i.skipped > 0 {
                    w.push_str(&format!("; {} left out (not pages on the web)", i.skipped));
                }
                w + "."
            };
            top.insert(1, label(words).size(t.text_size - 1.0).color(t.dim).elide().max_width(380.0));
        }
        panel(
            column(vec![
                row(top).spacing(10.0).align(Align::Center).width(Length::FILL),
                row(vec![self.sidebar(list.as_ref(), t), self.list(list.as_ref(), t)])
                    .spacing(10.0)
                    .width(Length::FILL)
                    .height(Length::FILL),
                self.actions(list.as_ref(), t),
            ])
            .spacing(10.0)
            .width(Length::FILL)
            .height(Length::FILL),
        )
        .color(t.page)
        .radius(0.0)
        .padding(12.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        let list = self.bookmarks();
        let chosen = list.as_ref().and_then(|l| self.chosen.and_then(|id| l.get(id).cloned()));
        // Anything else done meanwhile: the question is moot.
        let forgetting = self.forgetting.take();
        match m {
            Msg::Place(p) => {
                self.place = p;
                self.query.clear();
                self.chosen = None;
                self.chosen_visit = None;
                self.editing = None;
                if p == Place::History {
                    Link::ask(&self.link, Ask::History(String::new()));
                }
            }
            Msg::Search(q) => {
                if q.trim() != self.query.trim() && !q.trim().is_empty() {
                    Link::ask(&self.link, Ask::History(q.trim().to_string()));
                } else if q.trim().is_empty() && !self.query.trim().is_empty() {
                    Link::ask(&self.link, Ask::History(String::new()));
                }
                self.query = q;
                self.editing = None;
            }
            Msg::Choose(id) => {
                self.editing = None;
                self.chosen_visit = None;
                let folder = list.as_ref().and_then(|l| l.get(id)).is_some_and(|b| b.folder);
                // A folder chosen again opens; a bookmark chosen again opens its page.
                if self.chosen == Some(id) {
                    if folder {
                        self.place = Place::Folder(id);
                        self.query.clear();
                        self.chosen = None;
                    } else if let Some(b) = list.as_ref().and_then(|l| l.get(id)) {
                        Link::ask(&self.link, Ask::Open(b.uri.clone()));
                    }
                } else {
                    self.chosen = Some(id);
                }
            }
            Msg::ChooseVisit(uri) => {
                self.editing = None;
                self.chosen = None;
                if self.chosen_visit.as_deref() == Some(uri.as_str()) {
                    Link::ask(&self.link, Ask::Open(uri));
                } else {
                    self.chosen_visit = Some(uri);
                }
            }
            Msg::MarkDrag(id) => {
                let Some(b) = list.as_ref().and_then(|l| l.get(id)) else { return };
                self.link.borrow_mut().dragging = Some(id);
                window.start_drag(&shown_name(b), drops::mark(b));
            }
            // Only ever under a drag.
            Msg::Ground => {}
            Msg::MarkMenu(id) => {
                let Some(list) = &list else { return };
                let Some(b) = list.get(id) else { return };
                self.editing = None;
                self.chosen_visit = None;
                self.chosen = Some(id);
                let mut lines = vec![MenuLine::item(cmd::OPEN, "Open", "")];
                if !b.folder {
                    lines.push(MenuLine::item(cmd::OPEN_TAB, "Open in New Tab", ""));
                    lines.push(MenuLine::Separator);
                    lines.push(MenuLine::item(cmd::COPY_ADDRESS, "Copy Address", ""));
                }
                lines.push(MenuLine::item(cmd::EDIT, "Edit", "").enabled(b.parent != 0));
                lines.push(MenuLine::Separator);
                lines.push(MenuLine::item(cmd::REMOVE, "Remove", "").enabled(Library::removable(list, b)));
                window.menu(self.right_at.0, self.right_at.1, lines);
            }
            Msg::VisitMenu(uri) => {
                self.editing = None;
                self.chosen = None;
                self.chosen_visit = Some(uri);
                let lines = vec![
                    MenuLine::item(cmd::OPEN, "Open", ""),
                    MenuLine::item(cmd::OPEN_TAB, "Open in New Tab", ""),
                    MenuLine::Separator,
                    MenuLine::item(cmd::COPY_ADDRESS, "Copy Address", ""),
                    MenuLine::item(cmd::BOOKMARK, "Bookmark", ""),
                    MenuLine::Separator,
                    MenuLine::item(cmd::REMOVE_PAGE, "Remove from History", ""),
                    MenuLine::item(cmd::FORGET_SITE, "Forget This Site…", "").enabled(self.chosen_site().is_some()),
                ];
                window.menu(self.right_at.0, self.right_at.1, lines);
            }
            Msg::RemovePage => {
                if let Some(uri) = self.chosen_visit.take() {
                    Link::ask(&self.link, Ask::RemovePage(uri));
                }
            }
            Msg::ForgetAsk => self.forgetting = self.chosen_site(),
            Msg::ForgetCancel => {}
            Msg::ForgetNow => {
                if let Some(site) = forgetting {
                    self.chosen_visit = None;
                    Link::ask(&self.link, Ask::ForgetSite(site));
                }
            }
            Msg::Open | Msg::OpenTab => {
                let uri = self.chosen_visit.clone().or(chosen.filter(|c| !c.folder).map(|c| c.uri));
                if let Some(uri) = uri {
                    let tab = matches!(m, Msg::OpenTab);
                    Link::ask(&self.link, if tab { Ask::OpenTab(uri) } else { Ask::Open(uri) });
                }
            }
            Msg::Edit => {
                if let Some(c) = chosen.filter(|c| c.parent != 0) {
                    self.editing = Some((c.id, c.name, c.uri));
                }
            }
            Msg::EditName(s) => {
                if let Some(e) = &mut self.editing {
                    e.1 = s;
                }
            }
            Msg::EditAddress(s) => {
                if let Some(e) = &mut self.editing {
                    e.2 = s;
                }
            }
            Msg::EditDone => {
                if let Some((id, name, uri)) = self.editing.take() {
                    Link::ask(&self.link, Ask::Edit(id, name, uri.trim().to_string()));
                }
            }
            Msg::EditCancel => self.editing = None,
            Msg::MoveTo(i) => {
                if let (Some(c), Some(list)) = (chosen, list.as_ref())
                    && let Some((folder, _, _)) = Library::folders(list).get(i)
                    && *folder != c.parent
                {
                    Link::ask(&self.link, Ask::Move(c.id, *folder, u32::MAX));
                }
            }
            Msg::Remove => {
                if let Some(c) = chosen {
                    Link::ask(&self.link, Ask::Remove(c.id));
                    self.chosen = None;
                }
            }
            Msg::NewFolder => {
                self.named_folder = Some("New Folder".into());
                Link::ask(&self.link, Ask::NewFolder(self.folder(), "New Folder".into()));
            }
            Msg::BookmarkVisit => {
                let history = self.link.borrow().history.clone();
                if let Some(v) = self
                    .chosen_visit
                    .as_ref()
                    .and_then(|u| history.as_ref().and_then(|h| h.visits.iter().find(|v| v.uri == *u).cloned()))
                {
                    Link::ask(&self.link, Ask::Bookmark(v.title, v.uri));
                }
            }
            Msg::Import => {
                let picked = self.picked.clone();
                let waker = self.waker.clone();
                let d = vergence_widgets::filedialog::FileDialog::open(
                    crate::APP_ID,
                    "Import from Firefox",
                    self.theme.clone(),
                    move |paths| {
                        if !paths.is_empty() {
                            picked.lock().unwrap_or_else(|e| e.into_inner()).extend(paths);
                            if let Some(w) = &waker {
                                w.wake();
                            }
                        }
                    },
                )
                .filters(vec![
                    vergence_widgets::filedialog::Filter::new("Bookmark exports (HTML)", &["*.html", "*.htm"]),
                    vergence_widgets::filedialog::Filter::new("All files", &[]),
                ]);
                window.open_window(vergence_widgets::window(d));
            }
            Msg::MoreHistory => Link::ask(&self.link, Ask::MoreHistory),
        }
    }

    fn drag_over_on(
        &mut self,
        _x: f32,
        _y: f32,
        kinds: &[String],
        _keys: vergence_ui::DragKeys,
        on: Option<DropOn<Msg>>,
    ) -> u8 {
        self.landing = self.landing(kinds, on);
        self.landing.map_or(vergence_ui::DROP_NONE, |_| drops::action(kinds))
    }

    fn drag_left(&mut self) {
        self.landing = None;
    }

    fn dropped_on(
        &mut self,
        _x: f32,
        _y: f32,
        _action: u8,
        items: &[(String, Vec<u8>)],
        on: Option<DropOn<Msg>>,
        _window: &mut Window,
    ) {
        self.landing = None;
        let kinds: Vec<String> = items.iter().map(|(k, _)| k.clone()).collect();
        let Some(l) = self.landing(&kinds, on) else { return };
        let ask = match drops::dropped(items) {
            Some(Dropped::Mark(id)) => Ask::Move(id, l.folder, l.index as u32),
            Some(Dropped::Page { name, uri }) => Ask::Keep(l.folder, l.index as u32, name, uri),
            None => return,
        };
        Link::ask(&self.link, ask);
    }

    fn drag_ended(&mut self, _action: u8, _window: &mut Window) {
        self.landing = None;
        self.link.borrow_mut().dragging = None;
    }

    /// Where a right press was, before its line's message comes.
    fn saw(&mut self, input: &Input) {
        if let Input::Button { button: vergence_ui::Button::Right, pressed: true, x, y, .. } = input {
            self.right_at = (*x, *y);
        }
    }

    /// A line of the right-click menu, for the line it opened on.
    fn command(&mut self, id: u32, window: &mut Window) {
        let list = self.bookmarks();
        let mark = list.as_ref().and_then(|l| self.chosen.and_then(|id| l.get(id)));
        let m = match id {
            cmd::OPEN => match mark {
                Some(b) if b.folder => Msg::Place(Place::Folder(b.id)),
                _ => Msg::Open,
            },
            cmd::OPEN_TAB => Msg::OpenTab,
            cmd::COPY_ADDRESS => {
                if let Some(uri) = self.chosen_visit.as_deref().or(mark.map(|b| b.uri.as_str())) {
                    window.copy(uri);
                }
                return;
            }
            cmd::BOOKMARK => Msg::BookmarkVisit,
            cmd::EDIT => Msg::Edit,
            cmd::REMOVE => Msg::Remove,
            cmd::REMOVE_PAGE => Msg::RemovePage,
            cmd::FORGET_SITE => Msg::ForgetAsk,
            _ => return,
        };
        self.update(m, window);
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        self.link.borrow_mut().library = Some(waker);
    }

    /// The browser window was told something new, or a file was chosen to
    /// import; a folder just made is chosen and named.
    fn woken(&mut self, _window: &mut Window) -> bool {
        let picked: Vec<PathBuf> = std::mem::take(&mut *self.picked.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(p) = picked.first() {
            Link::ask(&self.link, Ask::Import(p.to_string_lossy().into_owned()));
        }
        // Asked for history while open (Show All History, Ctrl+H).
        if std::mem::take(&mut self.link.borrow_mut().start_on_history) && self.place != Place::History {
            self.place = Place::History;
            self.query.clear();
            self.chosen = None;
            self.chosen_visit = None;
            self.editing = None;
            Link::ask(&self.link, Ask::History(String::new()));
        }
        if let Some(name) = self.named_folder.clone()
            && let Some(list) = self.bookmarks()
            && let Some(f) = list.in_folder(self.folder()).filter(|b| b.folder && b.name == name).last()
        {
            self.named_folder = None;
            self.chosen = Some(f.id);
            self.editing = Some((f.id, f.name.clone(), String::new()));
        }
        true
    }

    fn closed(&mut self) {
        let mut l = self.link.borrow_mut();
        l.open = false;
        l.library = None;
    }

    fn opening_size(&self) -> Option<(u32, u32)> {
        Some((900, 620))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_has_its_day_of_the_week() {
        // From the calendar: the month counts from 0.
        assert_eq!(DAYS[weekday(2026, 11, 22)], "Tuesday");
        assert_eq!(DAYS[weekday(2026, 11, 11)], "Friday");
        assert_eq!(DAYS[weekday(2024, 1, 29)], "Thursday");
        assert_eq!(DAYS[weekday(2000, 0, 1)], "Saturday");
        assert_eq!(DAYS[weekday(1970, 0, 1)], "Thursday");
    }

    #[test]
    fn history_is_headed_by_day() {
        let now = now_secs();
        assert_eq!(day_heading(now, now), "Today");
        assert_eq!(short_date(now, now), time_of_day(now));
        // Every day of the last 400 but the first two is named whole, a year
        // that is not this one with it, and no two days alike.
        let day = 86_400;
        let noon = |k: u64| {
            let l = vergence_widgets::files::local(now as i64).unwrap();
            now + 12 * 3600 - (l.hour as u64 * 3600 + l.min as u64 * 60 + l.sec as u64) - k * day
        };
        assert_eq!(day_heading(noon(1), now), "Yesterday");
        let this_year = vergence_widgets::files::local(now as i64).unwrap().year;
        let mut seen = std::collections::HashSet::new();
        for k in 2..400 {
            let h = day_heading(noon(k), now);
            let year = vergence_widgets::files::local(noon(k) as i64).unwrap().year;
            assert_eq!(h.matches(", ").count(), if year == this_year { 1 } else { 2 }, "{h}");
            assert!(DAYS.iter().any(|d| h.starts_with(d)), "{h}");
            assert!(seen.insert(h.clone()));
            // "Friday, December 11" is "Dec 11"; another year's, "Dec 2025".
            let date: Vec<&str> = h.split(", ").collect();
            let (month, mday) = date[1].split_once(' ').unwrap();
            let last = date.get(2).copied().unwrap_or(mday);
            assert_eq!(short_date(noon(k), now), format!("{} {last}", &month[..3]));
        }
    }
}
