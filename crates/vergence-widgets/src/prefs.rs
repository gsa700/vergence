//! An app's settings window (app settings milestone 1; whitepaper §6.10):
//! one per app, every app's alike. Its rows are the app's, in parts (the
//! app's own, then "On this desktop"), the parts in pages: an app with one
//! page has no sidebar; with two or more, a sidebar of pages as Settings'
//! (the Selected look); with more than [`SEARCH_FROM`] pages, or when the
//! app asks, a search field at the sidebar's top that keeps the pages whose
//! rows match. A row is described (a choice, a switch, a button, a
//! percentage) or drawn by the app ([`Control::App`], [`Control::Wide`]:
//! AlbumWall's libraries, Navigate's lists), in the same card under the
//! same heading. About is not a page: the app menu's About is the one
//! place. A row that has a desktop default is
//! an **inherit-or-override row**: its first choice says "Desktop default
//! (Dark)", naming what the desktop's setting is now and following it live,
//! and choosing it takes the app's own value away; a row with a value of
//! its own shows "Use the desktop's" under its name.
//!
//! What the window writes is the app's table in desktop.toml (`[terminal]`),
//! a key per row, edited line by line so the rest of the file (other
//! tables, comments) stays as it was; a key that is absent inherits. The app
//! and the server re-read the file within a second, so a change shows at
//! once, and the window re-reads it too, so a default it names follows the
//! settings app.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::{
    Align, ButtonLook, Element, Length, Padding, Program, Theme, Waker, Window, button, choice, column, field, label,
    panel, row, rule, scroll, space, switch,
};

/// More pages than this, and the sidebar has a search field.
pub const SEARCH_FROM: usize = 8;
/// The sidebar's width, as Settings'.
const SIDEBAR_W: f32 = 200.0;
/// The least height a window with pages opens at: room for most pages whole.
const PAGED_H: f64 = 640.0;

/// A value as written in desktop.toml.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    Number(i64),
    /// A fraction: an opacity.
    Decimal(f32),
    Flag(bool),
}

impl Value {
    /// As it is written after `key = `.
    pub fn written(&self) -> String {
        match self {
            Value::Text(t) => format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"")),
            Value::Number(n) => n.to_string(),
            Value::Decimal(d) => format!("{d}"),
            Value::Flag(b) => b.to_string(),
        }
    }

    /// As vergence_ui::table_value reads it back (quotes off).
    fn read(&self) -> String {
        match self {
            Value::Text(t) => t.clone(),
            Value::Number(n) => n.to_string(),
            Value::Decimal(d) => format!("{d}"),
            Value::Flag(b) => b.to_string(),
        }
    }
}

/// One choice of a row: what it says, and what it writes.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub label: String,
    pub value: Value,
}

impl Choice {
    pub fn text(label: &str, value: &str) -> Choice {
        Choice { label: label.into(), value: Value::Text(value.into()) }
    }

    pub fn number(label: &str, value: i64) -> Choice {
        Choice { label: label.into(), value: Value::Number(value) }
    }

    pub fn decimal(label: &str, value: f32) -> Choice {
        Choice { label: label.into(), value: Value::Decimal(value) }
    }
}

/// What a row holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// A choice. `desktop`: the first choice's words, for a row whose
    /// absent key means a default that is not one of the choices ("Desktop
    /// default (Dark)", following the desktop; "Built-in (Dark)", the app's
    /// own look); else `app_default` is the choice that holds while the key
    /// is absent.
    Choose { choices: Vec<Choice>, desktop: Option<String>, app_default: usize },
    /// On or off; absent is `default`.
    Switch { default: bool },
    /// A button the app answers ([`Rows::button`]): "Forget…".
    Button { label: String, id: u32 },
    /// A percentage typed in (an opacity, any value rather than a list in
    /// steps of 5), from `min` to 100, written as a fraction; empty
    /// is the default, which `desktop` names ("Desktop default (100)") and
    /// `now` is (where the slider beside it rests while the field is empty).
    Percent { min: u32, desktop: String, now: u32 },
    /// The app's own control at the row's right ([`Rows::view`] with this id).
    App { id: u32 },
    /// The app's own element across the row's whole width, under its name
    /// and help if it has them: a list, a table of numbers.
    Wide { id: u32 },
}

/// One row: the key it writes, its name, a line saying what it does.
/// `locked`: something else decides it now (the desktop's Style forcing
/// every app): the row says what, instead of offering a choice that would
/// not take effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub help: String,
    pub control: Control,
    pub locked: Option<String>,
}

impl Row {
    pub fn new(key: &str, name: &str, help: &str, control: Control) -> Row {
        Row { key: key.into(), name: name.into(), help: help.into(), control, locked: None }
    }

    pub fn locked(mut self, why: Option<String>) -> Row {
        self.locked = why;
        self
    }

    /// A row the app draws across its width, with no name of its own (its
    /// part's heading names it).
    pub fn wide(id: u32) -> Row {
        Row::new("", "", "", Control::Wide { id })
    }

    /// Whether `query` (small letters) is in its name or help.
    fn matches(&self, query: &str) -> bool {
        self.name.to_lowercase().contains(query) || self.help.to_lowercase().contains(query)
    }
}

/// A part of the window, under its heading.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub title: String,
    pub rows: Vec<Row>,
}

/// A page: its name in the sidebar, its parts. An app with one page gives
/// it no name.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub title: String,
    pub parts: Vec<Part>,
}

impl Page {
    pub fn new(title: &str, parts: Vec<Part>) -> Page {
        Page { title: title.into(), parts }
    }

    /// Whether any of its rows, or its name or a heading, has `query`.
    fn matches(&self, query: &str) -> bool {
        self.title.to_lowercase().contains(query)
            || self
                .parts
                .iter()
                .any(|p| p.title.to_lowercase().contains(query) || p.rows.iter().any(|r| r.matches(query)))
    }
}

/// What the app gives its settings window.
pub trait Rows: 'static {
    /// The parts and rows of an app with one page, from desktop.toml's text
    /// as it is now (a default a row names is read from it).
    fn parts(&self, _desktop: &str) -> Vec<Part> {
        Vec::new()
    }

    /// The pages: by default one, of `parts`.
    fn pages(&self, desktop: &str) -> Vec<Page> {
        vec![Page::new("", self.parts(desktop))]
    }

    /// A row's button was pressed.
    fn button(&self, _id: u32) {}

    /// The element of an app-drawn row ([`Control::App`], [`Control::Wide`]).
    /// Its messages are made with [`app_msg`].
    fn view(&self, _id: u32, _theme: &Theme) -> Element<PrefsMsg> {
        space()
    }

    /// A page the app asks the open window to show (AlbumWall's Keys, from
    /// its menu, with the window already open), asked once.
    fn page_asked(&self) -> Option<String> {
        None
    }

    /// An app-drawn row's message ([`app_msg`]), with the settings window
    /// (to open another over it: a library's own settings).
    fn message(&self, _id: u32, _message: &dyn Any, _window: &mut Window) {}

    /// The window's waker, for an app whose rows show what changes
    /// elsewhere (a library read again): it wakes the window to redraw.
    fn waker(&self, _waker: Waker) {}

    /// A search field even with few pages.
    fn searchable(&self) -> bool {
        false
    }
}

/// A page's parts as an app draws them itself: under each heading (the
/// first may have none), its lines, in the app's own messages.
pub struct Sections<M>(pub Vec<(String, Vec<Element<M>>)>);

impl<M> Sections<M> {
    /// Lines under no heading.
    pub fn from(lines: Vec<Element<M>>) -> Sections<M> {
        Sections(vec![(String::new(), lines)])
    }

    /// Lines under `heading`.
    pub fn headed(heading: &str, lines: Vec<Element<M>>) -> Sections<M> {
        Sections(vec![(heading.into(), lines)])
    }

    pub fn push(&mut self, line: Element<M>) {
        if self.0.is_empty() {
            self.0.push((String::new(), Vec::new()));
        }
        if let Some(last) = self.0.last_mut() {
            last.1.push(line);
        }
    }

    /// What follows is under `heading`.
    pub fn heading(&mut self, heading: &str) {
        self.0.push((heading.into(), Vec::new()));
    }
}

/// The lines of a Keys page: each key, and what it does beside it.
pub fn keys<M: 'static>(list: &[(&str, &str)]) -> Vec<Element<M>> {
    list.iter()
        .map(|(keys, does)| {
            row(vec![
                label(keys.to_string()).size(13.0).width(Length::Fixed(160.0)),
                label(does.to_string()).size(13.0).wrap().width(Length::FILL),
            ])
            .width(Length::FILL)
        })
        .collect()
}

/// An app whose settings are its own (lists, numbers, what another window
/// is told), drawn page by page: [`DrawnRows`] makes them the window's, a
/// part for each section, each part one row the app draws.
pub trait Drawn: 'static {
    type Msg: Clone + 'static;

    /// The pages' names, in the sidebar's order.
    fn page_names(&self) -> Vec<String>;

    /// Page `page`'s sections.
    fn page(&self, page: usize, theme: &Theme) -> Sections<Self::Msg>;

    /// One of its messages.
    fn update(&self, message: Self::Msg, window: &mut Window);

    /// Before each drawing: what has come in since (desktop.toml's text).
    fn refresh(&self, _desktop: &str) {}

    /// As [`Rows::waker`].
    fn waker(&self, _waker: Waker) {}

    /// As [`Rows::page_asked`].
    fn page_asked(&self) -> Option<String> {
        None
    }
}

/// [`Drawn`] pages as the window's: row `page * 100 + section`.
pub struct DrawnRows<D: Drawn>(pub D);

impl<D: Drawn> DrawnRows<D> {
    fn section(&self, id: u32, theme: &Theme) -> Vec<Element<D::Msg>> {
        let mut all = self.0.page((id / 100) as usize, theme).0;
        let at = (id % 100) as usize;
        if at < all.len() { all.swap_remove(at).1 } else { Vec::new() }
    }
}

impl<D: Drawn> Rows for DrawnRows<D> {
    fn pages(&self, desktop: &str) -> Vec<Page> {
        self.0.refresh(desktop);
        let theme = Theme::from_desktop(desktop, false, "[settings window]");
        self.0
            .page_names()
            .into_iter()
            .enumerate()
            .map(|(p, name)| {
                let parts = self
                    .0
                    .page(p, &theme)
                    .0
                    .into_iter()
                    .enumerate()
                    .map(|(i, (title, _))| Part { title, rows: vec![Row::wide((p * 100 + i) as u32)] })
                    .collect();
                Page::new(&name, parts)
            })
            .collect()
    }

    fn view(&self, id: u32, theme: &Theme) -> Element<PrefsMsg> {
        column(self.section(id, theme)).spacing(10.0).width(Length::FILL).map(move |m| app_msg(id, m))
    }

    fn message(&self, _id: u32, message: &dyn Any, window: &mut Window) {
        if let Some(m) = message.downcast_ref::<D::Msg>() {
            self.0.update(m.clone(), window);
        }
    }

    fn waker(&self, waker: Waker) {
        self.0.waker(waker);
    }

    fn page_asked(&self) -> Option<String> {
        self.0.page_asked()
    }
}

/// A message of an app-drawn row: `id` is the row's, `message` the app's own.
pub fn app_msg<T: Any>(id: u32, message: T) -> PrefsMsg {
    PrefsMsg::App(id, AppMsg(Rc::new(message)))
}

/// An app's own message, carried for it.
#[derive(Clone)]
pub struct AppMsg(Rc<dyn Any>);

impl std::fmt::Debug for AppMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppMsg")
    }
}

/// The window.
thread_local! {
    /// What the settings window says went wrong (APP-30): set by the
    /// window's own writes, or by an app's row through [`tell`]; shown until
    /// the next thing done in the window.
    static SAID: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Words for the settings window to show, under a "Not done" chip, until the
/// next thing done in it: for a row's action that failed (a button that
/// starts a program, a list that could not be kept). APP-30: the person is
/// told in the window, not only on stderr.
pub fn tell(words: impl Into<String>) {
    SAID.with(|s| *s.borrow_mut() = Some(words.into()));
}

pub struct Prefs {
    /// The app's name ("Terminal") and id, its table ("`[terminal]`"), and
    /// whether its look is dark under "App default".
    pub app: String,
    pub app_id: String,
    pub section: String,
    pub default_dark: bool,
    pub rows: Box<dyn Rows>,
    /// Set while the window is open: the app opens no second one.
    pub open: Rc<Cell<bool>>,
    /// Told after each change it writes (the app shows it at once).
    pub on_write: Option<Box<dyn Fn()>>,
    text: String,
    stamp: Option<vergence_config::Stamp>,
    alive: Arc<AtomicBool>,
    /// What is typed in a percentage's field, by key, until it is a value.
    drafts: std::collections::HashMap<String, String>,
    /// Its size now, kept when it closes so it reopens as the user left it,
    /// per app, in ~/.local/state/vergence/settings-windows.toml.
    size: Option<(f32, f32)>,
    /// The page shown, by its name (the pages are the app's, made again
    /// from desktop.toml each time), and what is typed in the search field.
    page: String,
    query: String,
    /// A page chosen in the sidebar: kept when the window closes.
    chosen: bool,
}

impl Prefs {
    pub fn new(
        app: &str,
        app_id: &str,
        section: &str,
        default_dark: bool,
        rows: Box<dyn Rows>,
        open: Rc<Cell<bool>>,
    ) -> Prefs {
        open.set(true);
        let mut p = Prefs {
            app: app.into(),
            app_id: app_id.into(),
            section: section.into(),
            default_dark,
            rows,
            open,
            on_write: None,
            text: String::new(),
            stamp: None,
            alive: Arc::new(AtomicBool::new(true)),
            drafts: Default::default(),
            size: None,
            page: String::new(),
            query: String::new(),
            chosen: false,
        };
        p.reread();
        p.page = kept_page(&p.app_id).unwrap_or_default();
        p
    }

    /// Opened at page `title` (Navigate's shield: Protection).
    pub fn at(mut self, title: &str) -> Prefs {
        self.page = title.into();
        self
    }

    /// The pages the sidebar shows: those matching the search, if any.
    fn shown_pages(&self, pages: &[Page]) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        (0..pages.len()).filter(|&i| q.is_empty() || pages[i].matches(&q)).collect()
    }

    /// The page to show: the one chosen if the sidebar shows it, else its first.
    fn current(&self, pages: &[Page]) -> Option<usize> {
        let shown = self.shown_pages(pages);
        shown.iter().copied().find(|&i| pages[i].title == self.page).or(shown.first().copied())
    }

    /// desktop.toml again, if it changed. True if it did.
    fn reread(&mut self) -> bool {
        let Some(path) = desktop_path() else { return false };
        let stamp = Some(vergence_config::stamp_with(Some(&path)));
        if stamp == self.stamp && self.stamp.is_some() {
            return false;
        }
        self.stamp = stamp;
        // What is shown is what is in effect; `write` below reads the
        // person's file alone, so no default is copied into it.
        self.text = vergence_config::effective_text_with(Some(&path));
        true
    }

    /// Writes `key` in the app's table (None: takes it away).
    fn write(&mut self, key: &str, value: Option<&Value>) {
        let Some(path) = desktop_path() else { return };
        let written = value.map(Value::written);
        // One change, as every writer of desktop.toml makes it (vergence-config).
        match vergence_config::change_text(&path, |text| Some(set_key(text, &self.section, key, written.as_deref()))) {
            Ok(Some(_)) => {}
            Ok(None) => return,
            Err(e) => {
                eprintln!("{} settings: {e}", self.app_id);
                tell(crate::words::not_kept(&e));
                return;
            }
        }
        // What is shown is what is in effect, as `reread` has it.
        self.text = vergence_config::effective_text_with(Some(&path));
        self.stamp = Some(vergence_config::stamp_with(Some(&path)));
        if let Some(f) = &self.on_write {
            f();
        }
    }

    /// Something to call after each change it writes.
    pub fn on_write(mut self, f: impl Fn() + 'static) -> Prefs {
        self.on_write = Some(Box::new(f));
        self
    }

    fn value(&self, key: &str) -> Option<String> {
        vergence_ui::table_value(&self.text, &self.section, key)
    }

    fn row_view(&self, r: &Row, theme: &Theme) -> Element<PrefsMsg> {
        let own = self.value(&r.key);
        let mut left = vec![label(r.name.clone())];
        if !r.help.is_empty() {
            left.push(label(r.help.clone()).size(11.0).dim().wrap().width(Length::FILL));
        }
        if let Some(why) = &r.locked {
            return panel(
                row(vec![
                    column(left).spacing(2.0).width(Length::FILL),
                    label(why.clone()).size(12.0).dim().wrap().width(Length::Fixed(230.0)),
                ])
                .spacing(16.0)
                .align(Align::Center)
                .width(Length::FILL),
            )
            .padding(Padding::hv(8.0, 12.0))
            .width(Length::FILL);
        }
        let control: Element<PrefsMsg> = match &r.control {
            Control::Choose { choices, desktop, app_default } => {
                let same = |c: &Choice, v: &str| match c.value {
                    Value::Decimal(d) => v.parse::<f32>().is_ok_and(|x| (x - d).abs() < 0.001),
                    _ => c.value.read() == v,
                };
                // A value of the app's own that is not among the choices (set by
                // hand: an opacity of 0.97) is shown as itself, last, and kept.
                let mut choices = choices.clone();
                if let Some(v) = own.as_ref().filter(|v| !choices.iter().any(|c| same(c, v))) {
                    let shown = match (v.parse::<f32>(), choices.first().map(|c| &c.value)) {
                        (Ok(x), Some(Value::Decimal(_))) => Choice::decimal(&format!("{:.0}%", x * 100.0), x),
                        (Ok(x), Some(Value::Number(_))) if x.fract() == 0.0 => Choice::number(v, x as i64),
                        _ => Choice::text(v, v),
                    };
                    choices.push(shown);
                }
                let at = own.as_ref().and_then(|v| choices.iter().position(|c| same(c, v)));
                let mut names: Vec<String> = Vec::new();
                let mut values: Vec<Option<Value>> = Vec::new();
                if let Some(d) = desktop {
                    names.push(d.clone());
                    values.push(None);
                }
                for (i, c) in choices.iter().enumerate() {
                    names.push(c.label.clone());
                    // The app's own default writes nothing: absent is that.
                    values.push(if desktop.is_none() && i == *app_default { None } else { Some(c.value.clone()) });
                }
                let selected = match (desktop.is_some(), at) {
                    (true, None) => Some(0),
                    (true, Some(i)) => Some(i + 1),
                    (false, None) => Some(*app_default),
                    (false, Some(i)) => Some(i),
                };
                if let (Some(d), Some(_)) = (desktop, at) {
                    let key = r.key.clone();
                    let back = if d.starts_with("Built-in") { "Use the built-in" } else { "Use the desktop's" };
                    left.push(
                        row(vec![
                            button(label(back).size(11.0).color(theme.accent))
                                .look(ButtonLook::Plain)
                                .padding(Padding::hv(0.0, 0.0))
                                .on_press(PrefsMsg::Set(key, None))
                                .name(format!("{}: {}", r.name, back.to_lowercase())),
                            space().width(Length::FILL),
                        ])
                        .width(Length::FILL),
                    );
                }
                let key = r.key.clone();
                choice(names, selected, move |i| PrefsMsg::Set(key.clone(), values.get(i).cloned().flatten()))
                    .width(Length::Fixed(230.0))
                    .name(r.name.clone())
            }
            Control::Switch { default } => {
                let on = own.as_deref().map_or(*default, |v| v == "true");
                let (key, default) = (r.key.clone(), *default);
                switch(on, move |b| PrefsMsg::Set(key.clone(), (b != default).then_some(Value::Flag(b))))
                    .name(r.name.clone())
            }
            Control::Button { label: words, id } => button(label(words.clone()).size(12.0))
                .padding(Padding::hv(4.0, 12.0))
                .on_press(PrefsMsg::Button(*id))
                .name(words.clone()),
            Control::App { id } => self.rows.view(*id, theme),
            Control::Wide { id } => {
                let mut col = Vec::new();
                if !r.name.is_empty() {
                    col.push(column(left).spacing(2.0).width(Length::FILL));
                }
                col.push(self.rows.view(*id, theme));
                return panel(column(col).spacing(8.0).width(Length::FILL))
                    .padding(Padding::hv(10.0, 12.0))
                    .width(Length::FILL);
            }
            Control::Percent { min, desktop, now } => {
                let shown = self.drafts.get(&r.key).cloned().unwrap_or_else(|| {
                    own.as_deref()
                        .and_then(|v| v.parse::<f32>().ok())
                        .map(|x| format!("{:.0}", x * 100.0))
                        .unwrap_or_default()
                });
                if own.is_none() {
                    left.push(label(desktop.clone()).size(11.0).dim());
                }
                if own.is_some() {
                    let key = r.key.clone();
                    let back = if desktop.starts_with("Built-in") { "Use the built-in" } else { "Use the desktop's" };
                    left.push(
                        row(vec![
                            button(label(back).size(11.0).color(theme.accent))
                                .look(ButtonLook::Plain)
                                .padding(Padding::hv(0.0, 0.0))
                                .on_press(PrefsMsg::Set(key, None))
                                .name(format!("{}: {}", r.name, back.to_lowercase())),
                            space().width(Length::FILL),
                        ])
                        .width(Length::FILL),
                    );
                }
                let help = format!("{min} to 100");
                let (key, min) = (r.key.clone(), *min);
                // A slider for a quick change, the
                // field beside it for an exact one; the slider writes when let go.
                let at = shown.parse::<u32>().ok().filter(|n| (min..=100).contains(n)).unwrap_or(*now) as f32;
                let (k1, k2) = (key.clone(), key.clone());
                row(vec![
                    crate::slider(min as f32, 100.0, at, move |v| PrefsMsg::Slid(k1.clone(), v.round() as u32))
                        .step(1.0)
                        .on_release(PrefsMsg::Let(k2, min))
                        .width(Length::Fixed(150.0))
                        .name(format!("{} slider", r.name)),
                    crate::field(shown, move |t| PrefsMsg::Typed(key.clone(), t, min))
                        .placeholder(now.to_string())
                        .width(Length::Fixed(64.0))
                        .name(format!("{} ({help})", r.name)),
                    label("%").size(13.0),
                ])
                .spacing(6.0)
                .align(Align::Center)
                .into()
            }
        };
        panel(
            row(vec![column(left).spacing(2.0).width(Length::FILL), control])
                .spacing(16.0)
                .align(Align::Center)
                .width(Length::FILL),
        )
        .padding(Padding::hv(8.0, 12.0))
        .width(Length::FILL)
    }
}

/// What the window's widgets say.
#[derive(Debug, Clone)]
pub enum PrefsMsg {
    Set(String, Option<Value>),
    Button(u32),
    /// A percentage's field: the key, what is typed, the least allowed.
    Typed(String, String, u32),
    /// Its slider moved, and was let go.
    Slid(String, u32),
    Let(String, u32),
    /// A page chosen in the sidebar, by its name.
    Page(String),
    /// The sidebar's search field.
    Search(String),
    /// An app-drawn row's message.
    App(u32, AppMsg),
}

impl Program for Prefs {
    type Message = PrefsMsg;

    fn title(&self) -> String {
        // "Terminal Settings"; the settings app's own is not "Settings Settings".
        if self.app == "Settings" { "Settings for the Settings app".into() } else { format!("{} Settings", self.app) }
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    /// Light, whatever the app's own look, unless the desktop's Style forces
    /// Dark, since settings are hard to read dark with small text (app
    /// settings milestone 1); not the app's opacity either: no section of its own.
    fn theme(&self) -> Theme {
        Theme::from_desktop(&self.text, false, "[settings window]")
    }

    /// Its bar light too, unless the desktop's Style forces one.
    fn bar_style(&self) -> Option<vergence_ui::BarStyle> {
        Some(vergence_ui::bar_style_setting(&self.text, "[settings window]", vergence_ui::BarStyle::Light))
    }

    fn view(&self, theme: &Theme) -> Element<PrefsMsg> {
        let pages = self.rows.pages(&self.text);
        let current = self.current(&pages);
        let parts = current.map(|i| pages[i].parts.clone()).unwrap_or_default();
        let mut all: Vec<Element<PrefsMsg>> = Vec::new();
        if let Some(said) = SAID.with(|s| s.borrow().clone()) {
            all.push(
                row(vec![
                    crate::marks::chip(theme, "Not done", crate::marks::Chip::Bad),
                    label(said).size(12.0).wrap().width(Length::FILL),
                ])
                .spacing(10.0)
                .align(Align::Center)
                .width(Length::FILL),
            );
        }
        if pages.len() > 1
            && let Some(i) = current
        {
            all.push(label(pages[i].title.clone()).size(20.0).weight(600));
        }
        for part in parts {
            let mut inner = Vec::new();
            for (i, r) in part.rows.iter().enumerate() {
                if i > 0 {
                    inner.push(panel(rule()).padding(Padding::hv(0.0, 12.0)).width(Length::FILL));
                }
                inner.push(self.row_view(r, theme));
            }
            let card = panel(column(inner).width(Length::FILL))
                .color(theme.card)
                .radius(10.0)
                .padding(2.0)
                .width(Length::FILL);
            let mut part_col = Vec::new();
            if !part.title.is_empty() {
                part_col.push(label(part.title).size(14.0).weight(600));
            }
            part_col.push(card);
            all.push(column(part_col).spacing(6.0).width(Length::FILL));
        }
        let page = scroll(
            panel(column(all).spacing(18.0).width(Length::FILL))
                .padding(Padding { top: 18.0, bottom: 22.0, left: 20.0, right: 20.0 })
                .width(Length::FILL),
        )
        .name(format!("{} Settings", self.app));
        if pages.len() < 2 {
            return page;
        }
        row(vec![self.sidebar(&pages, current, theme), crate::vrule(), page]).width(Length::FILL).height(Length::FILL)
    }

    fn update(&mut self, m: PrefsMsg, window: &mut Window) {
        // What was said is for the last thing done; this one may say anew.
        SAID.with(|s| s.borrow_mut().take());
        match m {
            PrefsMsg::Page(title) => {
                self.page = title;
                self.chosen = true;
            }
            PrefsMsg::Search(q) => self.query = q,
            PrefsMsg::App(id, AppMsg(m)) => self.rows.message(id, &*m, window),
            PrefsMsg::Set(key, value) => {
                self.drafts.remove(&key);
                self.write(&key, value.as_ref());
            }
            PrefsMsg::Button(id) => self.rows.button(id),
            // Written as soon as it is a value in range; empty is the default.
            PrefsMsg::Typed(key, typed, min) => {
                let digits: String = typed.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
                match percent_of(&digits, min) {
                    Some(v) => self.write(&key, Some(&Value::Decimal(v))),
                    None if digits.is_empty() => self.write(&key, None),
                    None => {}
                }
                self.drafts.insert(key, digits);
            }
            PrefsMsg::Slid(key, n) => {
                self.drafts.insert(key, n.to_string());
            }
            PrefsMsg::Let(key, min) => {
                if let Some(v) = self.drafts.get(&key).and_then(|d| percent_of(d, min)) {
                    self.write(&key, Some(&Value::Decimal(v)));
                }
            }
        }
        window.redraw();
    }

    /// desktop.toml is looked at once a second while the window is open, so
    /// the defaults it names follow the settings app.
    fn waker(&mut self, waker: Waker) {
        self.rows.waker(waker.clone());
        let alive = self.alive.clone();
        let _ = std::thread::Builder::new().name("prefs-watch".into()).spawn(move || {
            let mut last = vergence_config::stamp_with(desktop_path().as_deref());
            while alive.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(1));
                let now = vergence_config::stamp_with(desktop_path().as_deref());
                if now != last {
                    last = now;
                    waker.wake();
                }
            }
        });
    }

    /// Woken by desktop.toml's change, or by the app (its rows changed):
    /// drawn again either way.
    fn woken(&mut self, _window: &mut Window) -> bool {
        self.reread();
        if let Some(page) = self.rows.page_asked() {
            self.page = page;
            self.query.clear();
        }
        true
    }

    fn style(&self) -> vergence_ui::Style {
        // Small enough to be made short (it scrolls); it opens as tall as its rows
        // want, or at the size it was last left at.
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: false,
            min: (520.0, 260.0),
            max: (900.0, 0.0),
            alone: false,
            frosted: false,
            ..Default::default()
        }
    }

    /// With pages it opens at the size it was last left at. With one it
    /// opens at a guess from its rows (the width kept from before), then fits its height to what it holds: sized to its content first, then to
    /// the room on the screen (a guess alone comes out too tall once the font
    /// changes). The server keeps it on the screen, where a long one scrolls.
    fn opening_size(&self) -> Option<(u32, u32)> {
        let pages = self.rows.pages(&self.text);
        // Paged: the tallest page's guess, and room for the sidebar.
        let tall = pages
            .iter()
            .map(|p| {
                let rows: usize = p.parts.iter().map(|p| p.rows.len()).sum();
                60.0 + p.parts.len() as f64 * 44.0 + rows as f64 * 56.0 + if pages.len() > 1 { 40.0 } else { 0.0 }
            })
            .fold(0.0, f64::max)
            .clamp(if pages.len() > 1 { PAGED_H } else { 300.0 }, 900.0)
            .round() as u32;
        if pages.len() > 1 {
            return Some(kept_size(&paged_key(&self.app_id)).unwrap_or((800, tall)));
        }
        Some((kept_size(&self.app_id).map_or(580, |(w, _)| w), tall))
    }

    /// With pages it keeps its height: fitted to the page it opens on, it
    /// was too short for the next.
    fn fit_content(&self) -> bool {
        self.rows.pages(&self.text).len() < 2
    }

    fn resized(&mut self, width: f32, height: f32) {
        if width > 0.0 && height > 0.0 {
            self.size = Some((width, height));
        }
    }
}

impl Drop for Prefs {
    fn drop(&mut self) {
        self.open.set(false);
        self.alive.store(false, Ordering::Relaxed);
        if let Some((w, h)) = self.size {
            let paged = self.rows.pages(&self.text).len() > 1;
            let key = if paged { paged_key(&self.app_id) } else { self.app_id.clone() };
            keep_size(&key, w.round() as u32, h.round() as u32);
        }
        if self.chosen {
            keep_line(&format!("{}/page", self.app_id), &self.page);
        }
    }
}

impl Prefs {
    /// The sidebar: a search field when there are many pages, the pages.
    fn sidebar(&self, pages: &[Page], current: Option<usize>, theme: &Theme) -> Element<PrefsMsg> {
        let mut items: Vec<Element<PrefsMsg>> = Vec::new();
        if pages.len() > SEARCH_FROM || self.rows.searchable() {
            items.push(
                field(self.query.clone(), PrefsMsg::Search)
                    .placeholder("Search")
                    .search()
                    .width(Length::FILL)
                    .name("Search settings"),
            );
            items.push(space().height(Length::Fixed(8.0)));
        }
        let shown = self.shown_pages(pages);
        for &i in &shown {
            let on = Some(i) == current;
            items.push(
                button(
                    row(vec![
                        label(pages[i].title.clone()).weight(if on { 600 } else { 400 }),
                        space().width(Length::FILL),
                    ])
                    .width(Length::FILL),
                )
                .look(if on { ButtonLook::Selected } else { ButtonLook::Plain })
                .padding(Padding::hv(5.0, 10.0))
                .on_press(PrefsMsg::Page(pages[i].title.clone()))
                .width(Length::FILL)
                .name(format!("page: {}", pages[i].title)),
            );
        }
        if shown.is_empty() {
            items.push(label("Nothing by that name.").size(12.0).dim());
        }
        let list = panel(column(items).spacing(2.0).width(Length::FILL))
            .padding(Padding { top: 14.0 + theme.top, bottom: 12.0, left: 10.0, right: 10.0 })
            .radius(0.0)
            .width(Length::FILL);
        panel(scroll(list)).radius(0.0).width(Length::Fixed(SIDEBAR_W)).height(Length::FILL).name("Pages")
    }
}

/// Where settings windows' last sizes are kept (owner only).
fn sizes_path() -> Option<std::path::PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state")))?;
    Some(state.join("vergence/settings-windows.toml"))
}

/// An app's settings window's last size: a line `app-id = "580x700"`.
fn kept_size(app: &str) -> Option<(u32, u32)> {
    let text = std::fs::read_to_string(sizes_path()?).ok()?;
    sizes_from(&text, app)
}

fn sizes_from(text: &str, app: &str) -> Option<(u32, u32)> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        if k.trim().trim_matches('"') != app {
            return None;
        }
        let (w, h) = v.trim().trim_matches('"').split_once('x')?;
        let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
        ((200..=8000).contains(&w) && (200..=8000).contains(&h)).then_some((w, h))
    })
}

/// A window with pages keeps its size, height too, under a key of its own:
/// the app's own may hold a height that was fitted to one short page.
fn paged_key(app: &str) -> String {
    format!("{app}/size")
}

fn keep_size(app: &str, w: u32, h: u32) {
    keep_line(app, &format!("{w}x{h}"));
}

/// The page an app's settings window was last left on: `"app-id/page" = "Sites"`.
fn kept_page(app: &str) -> Option<String> {
    let text = std::fs::read_to_string(sizes_path()?).ok()?;
    line_value(&text, &format!("{app}/page"))
}

fn line_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim().trim_matches('"') == key).then(|| v.trim().trim_matches('"').to_string())
    })
}

/// Sets `"key" = "value"` in the sizes file, the other lines as they were.
fn keep_line(key: &str, value: &str) {
    let Some(path) = sizes_path() else { return };
    let bad = |s: &str| s.is_empty() || s.contains(['"', '\n', '=', '\\']);
    if bad(key) || bad(value) || value.len() > 80 {
        return;
    }
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = old
        .lines()
        .filter(|l| l.split_once('=').is_none_or(|(k, _)| k.trim().trim_matches('"') != key))
        .map(String::from)
        .collect();
    lines.push(format!("\"{key}\" = \"{value}\""));
    let _ = vergence_config::write_private(&path, (lines.join("\n") + "\n").as_bytes());
}

/// What a percentage's field holds, as a fraction, if it is `min` to 100.
fn percent_of(digits: &str, min: u32) -> Option<f32> {
    let n: u32 = digits.parse().ok()?;
    (min..=100).contains(&n).then(|| n as f32 / 100.0)
}

/// ~/.config/vergence/desktop.toml.
pub fn desktop_path() -> Option<std::path::PathBuf> {
    vergence_config::user_path()
}

/// desktop.toml's text with `key` in table `section` ("`[terminal]`") set to
/// `value` (as written after `= `), or taken away (None). Line by line:
/// every other line, comments included, stays as it was; a missing table is
/// added at the end.
pub fn set_key(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    vergence_config::set_key(text, section, key, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_set_changed_and_taken_away_and_the_rest_stays() {
        let t = "# mine\n[appearance]\ncolor-scheme = \"dark\"\n\n[terminal]\nopacity = 0.97 # see-through\nscheme = \"tango\"\n\n[[touch.panel]]\nname = \"x\"\n";
        let a = set_key(t, "[terminal]", "style", Some("\"light\""));
        assert_eq!(
            a,
            "# mine\n[appearance]\ncolor-scheme = \"dark\"\n\n[terminal]\nopacity = 0.97 # see-through\nscheme = \"tango\"\nstyle = \"light\"\n\n[[touch.panel]]\nname = \"x\"\n"
        );
        let b = set_key(&a, "[terminal]", "style", Some("\"dark\""));
        assert!(b.contains("style = \"dark\"") && !b.contains("light"));
        let c = set_key(&b, "[terminal]", "style", None);
        assert_eq!(c, t, "back as it was");
        assert_eq!(set_key(t, "[terminal]", "nothing", None), t);
        // A table that is not there is added; another table's key of the same name is left.
        let d = set_key(t, "[settings]", "opacity", Some("0.9"));
        assert!(d.ends_with("name = \"x\"\n\n[settings]\nopacity = 0.9\n"));
        assert!(d.contains("opacity = 0.97 # see-through"));
        assert_eq!(set_key("", "[terminal]", "style", Some("\"dark\"")), "[terminal]\nstyle = \"dark\"\n");
    }

    #[test]
    fn a_kept_size_is_read_back_for_its_app_only() {
        let t = "\"vergence-term\" = \"600x720\"\n\"vergence-settings\" = \"540x320\"\n\"odd\" = \"9x9\"\n";
        assert_eq!(sizes_from(t, "vergence-term"), Some((600, 720)));
        assert_eq!(sizes_from(t, "vergence-settings"), Some((540, 320)));
        assert_eq!(sizes_from(t, "odd"), None, "too small to be real");
        assert_eq!(sizes_from(t, "firefox"), None);
    }

    #[test]
    fn a_percentage_is_a_value_only_in_its_range() {
        assert_eq!(percent_of("85", 30), Some(0.85));
        assert_eq!(percent_of("100", 30), Some(1.0));
        assert_eq!(percent_of("8", 30), None, "on its way to 85");
        assert_eq!(percent_of("101", 30), None);
        assert_eq!(percent_of("", 30), None);
    }

    #[test]
    fn values_are_written_as_toml_reads_them() {
        assert_eq!(Value::Text("a \"b\"".into()).written(), "\"a \\\"b\\\"\"");
        assert_eq!(Value::Number(10000).written(), "10000");
        assert_eq!(Value::Flag(false).written(), "false");
    }
}

#[cfg(test)]
mod page_tests {
    use super::*;

    fn row(name: &str) -> Row {
        Row::new(name, name, "", Control::Switch { default: false })
    }

    struct Two;
    impl Rows for Two {
        fn pages(&self, _: &str) -> Vec<Page> {
            vec![
                Page::new(
                    "Playback",
                    vec![Part { title: "When it opens".into(), rows: vec![row("Pick up where I left off")] }],
                ),
                Page::new("Appearance", vec![Part { title: "The wall".into(), rows: vec![row("Show meters")] }]),
            ]
        }
    }

    struct One;
    impl Rows for One {
        fn parts(&self, _: &str) -> Vec<Part> {
            vec![Part { title: "Terminal".into(), rows: vec![row("Cursor blinks")] }]
        }
    }

    fn window(rows: Box<dyn Rows>) -> Prefs {
        let mut p = Prefs::new("Test", "vergence-test-prefs", "[test]", false, rows, Rc::new(Cell::new(false)));
        p.page.clear();
        p
    }

    /// Pages an app draws: two sections on its first page, one on its second.
    struct Drawer(Cell<bool>);
    impl Drawn for Drawer {
        type Msg = u8;
        fn page_names(&self) -> Vec<String> {
            vec!["Library".into(), "Keys".into()]
        }
        fn page(&self, page: usize, _: &Theme) -> Sections<u8> {
            let mut s = Sections::from(vec![label("Libraries")]);
            if page == 0 {
                s.heading("Numbers");
                s.push(label("12 albums"));
            }
            s
        }
        fn update(&self, _: u8, _: &mut Window) {}
        fn page_asked(&self) -> Option<String> {
            (!self.0.replace(true)).then(|| "Keys".into())
        }
    }

    #[test]
    fn drawn_pages_are_parts_of_one_row_each() {
        let rows = DrawnRows(Drawer(Cell::new(false)));
        let pages = rows.pages("");
        assert_eq!(pages.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Library", "Keys"]);
        let titles: Vec<&str> = pages[0].parts.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["", "Numbers"]);
        assert_eq!(pages[0].parts[1].rows.len(), 1);
        assert_eq!(pages[0].parts[1].rows[0].control, Control::Wide { id: 1 });
        assert_eq!(pages[1].parts[0].rows[0].control, Control::Wide { id: 100 });
    }

    #[test]
    fn a_page_asked_once() {
        let rows = DrawnRows(Drawer(Cell::new(false)));
        assert_eq!(rows.page_asked().as_deref(), Some("Keys"));
        assert_eq!(rows.page_asked(), None);
    }

    #[test]
    fn one_page_by_parts_as_before() {
        let p = window(Box::new(One));
        let pages = p.rows.pages("");
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].title, "");
        assert_eq!(p.current(&pages), Some(0));
    }

    #[test]
    fn with_pages_it_opens_tall_and_keeps_its_height() {
        let paged = window(Box::new(Two));
        assert!(paged.opening_size().is_some_and(|(_, h)| h >= PAGED_H as u32));
        assert!(!paged.fit_content());
        let one = window(Box::new(One));
        assert!(one.opening_size().is_some_and(|(_, h)| h < PAGED_H as u32));
        assert!(one.fit_content());
    }

    #[test]
    fn the_page_chosen_or_the_first() {
        let p = window(Box::new(Two)).at("Appearance");
        let pages = p.rows.pages("");
        assert_eq!(p.current(&pages), Some(1));
        let p = window(Box::new(Two)).at("Nowhere");
        assert_eq!(p.current(&pages), Some(0));
    }

    #[test]
    fn search_keeps_the_pages_whose_rows_match() {
        let mut p = window(Box::new(Two));
        let pages = p.rows.pages("");
        p.query = "METERS".into();
        assert_eq!(p.shown_pages(&pages), vec![1]);
        assert_eq!(p.current(&pages), Some(1), "the page chosen is not shown: the first found");
        p.query = "the wall".into();
        assert_eq!(p.shown_pages(&pages), vec![1], "a heading matches");
        p.query = "nothing like it".into();
        assert!(p.shown_pages(&pages).is_empty());
        assert_eq!(p.current(&pages), None);
    }

    #[test]
    fn a_kept_line_is_read_back_by_its_key() {
        let t = "\"vergence-albumwall\" = \"800x600\"\n\"vergence-albumwall/page\" = \"Playback\"\n";
        assert_eq!(line_value(t, "vergence-albumwall/page").as_deref(), Some("Playback"));
        assert_eq!(sizes_from(t, "vergence-albumwall"), Some((800, 600)));
        assert_eq!(line_value(t, "vergence-term/page"), None);
        assert_eq!(sizes_from(t, &paged_key("vergence-albumwall")), None, "a fitted height is not taken");
        let t = "\"vergence-albumwall/size\" = \"820x700\"\n";
        assert_eq!(sizes_from(t, &paged_key("vergence-albumwall")), Some((820, 700)));
    }

    #[test]
    fn an_app_message_comes_back_as_itself() {
        let PrefsMsg::App(id, AppMsg(m)) = app_msg(7, String::from("add a folder")) else { panic!() };
        assert_eq!(id, 7);
        assert_eq!(m.downcast_ref::<String>().map(String::as_str), Some("add a folder"));
    }
}
