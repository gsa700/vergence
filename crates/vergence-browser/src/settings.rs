//! Navigate's settings window, opened from the app menu (never a page in a
//! tab): pages in a sidebar at the left, the page at the right, laid out as
//! AlbumWall's. Protection's page: the switch, its lists with their counts
//! and when each was fetched, Update Now, and the sites it is turned off for.
//!
//! The window holds no connection of its own to the web service: it asks
//! through the browser window (`Link::asks`), which sends on a tab's view,
//! and shows what the browser window was last told (`Link::protection`).

use std::cell::RefCell;
use std::rc::Rc;

use vergence_protocol::web::ProtectionState;
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Program, Protection, Theme, Waker, Window, button, column, label,
    panel, row, scroll, space,
};

use vergence_browser::thousands;

/// What the settings window asks the browser window to send.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Protect(bool),
    UpdateLists,
    Site(String, bool),
}

/// A page of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Protection,
    About,
}

impl Page {
    const ALL: [Page; 2] = [Page::Protection, Page::About];

    fn name(self) -> &'static str {
        match self {
            Page::Protection => "Protection",
            Page::About => "About",
        }
    }
}

/// What the browser window and its settings window share.
pub struct Link {
    /// Protection as the web service last told it.
    pub protection: Option<Protection>,
    /// Asked by the settings window, not yet sent.
    pub asks: Vec<Ask>,
    /// The settings window is open (one at a time), on this page.
    pub open: bool,
    pub page: Page,
    /// Wakes the browser window (to send what was asked) and the settings
    /// window (to show what was told).
    pub browser: Option<Waker>,
    pub settings: Option<Waker>,
}

pub type Shared = Rc<RefCell<Link>>;

impl Link {
    pub fn new() -> Shared {
        Rc::new(RefCell::new(Link {
            protection: None,
            asks: Vec::new(),
            open: false,
            page: Page::Protection,
            browser: None,
            settings: None,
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

/// What Protection is doing, in a sentence (the shield's panel and the
/// settings window say it alike).
pub fn protection_words(p: Option<&Protection>) -> String {
    let Some(p) = p else { return "Asking the web service…".into() };
    if !p.on {
        return "Off. Turned on, Navigate blocks ads and trackers on every site with public filter lists \
                (EasyList, EasyPrivacy, uBlock's), fetched then and kept up to date."
            .into();
    }
    match p.state {
        ProtectionState::Fetching => "Fetching the filter lists…".into(),
        ProtectionState::Compiling => "Making the filters…".into(),
        ProtectionState::Ready => {
            let carried: u32 = p.lists.iter().map(|l| l.carried).sum();
            let fetched = p.lists.iter().filter(|l| l.updated > 0).count();
            if carried == 0 {
                return "No filters yet: the lists could not be fetched.".into();
            }
            let lists = if fetched == 1 { "list" } else { "lists" };
            let filters = if carried == 1 { "filter" } else { "filters" };
            format!("Blocking ads and trackers with {} {filters} from {fetched} {lists}.", thousands(carried))
        }
    }
}

/// Seconds since 1970 as "Nov 28, 9:47 PM", local time.
fn when_words(secs: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let Some(l) = vergence_widgets::files::local(secs as i64) else { return "a while ago".into() };
    let (h, half) = match l.hour {
        0 => (12, "AM"),
        1..=11 => (l.hour, "AM"),
        12 => (12, "PM"),
        _ => (l.hour - 12, "PM"),
    };
    format!("{} {}, {h}:{:02} {half}", MONTHS[l.month.clamp(0, 11) as usize], l.mday, l.min)
}

#[derive(Debug, Clone)]
pub enum Msg {
    Page(Page),
    Protect(bool),
    UpdateLists,
    SiteOn(String),
}

pub struct Settings {
    link: Shared,
    theme: Theme,
}

impl Settings {
    pub fn new(link: Shared, theme: Theme) -> Settings {
        link.borrow_mut().open = true;
        Settings { link, theme }
    }

    fn sidebar(&self, page: Page) -> Element<Msg> {
        let items = Page::ALL
            .iter()
            .map(|&p| {
                let picked = p == page;
                let words = label(p.name()).weight(if picked { 600 } else { 400 });
                let item = button(row(vec![words, space().width(Length::FILL)]).width(Length::FILL))
                    .look(if picked { ButtonLook::Chosen } else { ButtonLook::Plain })
                    .padding(Padding::hv(7.0, 12.0))
                    .width(Length::FILL)
                    .on_press(Msg::Page(p))
                    .name(format!("page: {}", p.name()));
                // About is set apart at the foot: a page about the app, not a setting.
                let gap = if p == Page::About { 18.0 } else { 0.0 };
                panel(item).padding(Padding { top: gap, bottom: 2.0, ..Padding::all(0.0) }).width(Length::FILL)
            })
            .collect();
        column(items).width(Length::Fixed(168.0)).name("Settings pages")
    }

    fn protection_page(&self, t: &Theme) -> Element<Msg> {
        let l = self.link.borrow();
        let p = l.protection.as_ref();
        let on = p.is_some_and(|p| p.on);
        let note = |s: String| label(s).dim().wrap().width(Length::FILL);
        let heading =
            |s: &str| panel(label(s.to_string()).weight(600)).padding(Padding { top: 10.0, ..Padding::all(0.0) });
        let mut lines = vec![
            label("Protection").size(t.text_size + 5.0).weight(600),
            row(vec![
                label("Block ads and trackers").width(Length::FILL),
                vergence_widgets::switch(on, Msg::Protect).name("Protection for every site"),
            ])
            .align(Align::Center)
            .width(Length::FILL),
            note(protection_words(p)),
        ];
        if let Some(p) = p.filter(|p| !p.error.is_empty()) {
            lines.push(note(format!("The last update failed: {}", p.error)));
        }
        if on && let Some(p) = p {
            lines.push(heading("Filter lists"));
            for list in &p.lists {
                let counts = if list.filters == 0 {
                    String::new()
                } else {
                    format!("{} of {} filters in use", thousands(list.carried), thousands(list.filters))
                };
                let when = if list.updated == 0 {
                    "Not fetched yet".to_string()
                } else {
                    format!("Updated {}", when_words(list.updated))
                };
                let mut about = vec![
                    row(vec![label(list.name.clone()).weight(600).width(Length::FILL), label(counts).dim()])
                        .spacing(10.0)
                        .width(Length::FILL),
                    label(when).dim(),
                    label(list.address.clone()).size(t.text_size - 1.0).dim().elide().width(Length::FILL),
                ];
                if !list.error.is_empty() {
                    about.push(note(format!("The last fetch failed: {}", list.error)));
                }
                lines.push(
                    panel(column(about).spacing(3.0).width(Length::FILL))
                        .edge(t.line, 1.0)
                        .radius(6.0)
                        .padding(Padding::hv(8.0, 10.0))
                        .width(Length::FILL),
                );
            }
            let busy = p.state != ProtectionState::Ready;
            let b = button(label("Update Now")).name("Update Now");
            lines.push(
                row(vec![
                    note("Each list is fetched again when it says it is due (every few days).".into()),
                    if busy { b } else { b.on_press(Msg::UpdateLists) },
                ])
                .spacing(12.0)
                .align(Align::Center)
                .width(Length::FILL),
            );
        }
        lines.push(heading("Sites where Protection is off"));
        match p {
            Some(p) if !p.sites_off.is_empty() => {
                for site in &p.sites_off {
                    lines.push(
                        row(vec![
                            label(site.clone()).elide().width(Length::FILL),
                            button(label("Turn On"))
                                .name(format!("Turn on for {site}"))
                                .on_press(Msg::SiteOn(site.clone())),
                        ])
                        .spacing(10.0)
                        .align(Align::Center)
                        .width(Length::FILL),
                    );
                }
            }
            _ => lines.push(note(
                "None. Turn Protection off for one site from the shield in the toolbar, while on it.".into(),
            )),
        }
        column(lines).spacing(10.0).width(Length::FILL)
    }

    fn about_page(&self, t: &Theme) -> Element<Msg> {
        column(vec![
            label("Navigate").size(t.text_size + 5.0).weight(600),
            label(format!("Version {}", env!("CARGO_PKG_VERSION"))).dim(),
            label(
                "Vergence's web browser. Pages are shown by vergence-web, the session's web service, \
                 with WPE WebKit kept out of the browser itself.",
            )
            .wrap()
            .width(Length::FILL),
        ])
        .spacing(10.0)
        .width(Length::FILL)
    }
}

impl Program for Settings {
    type Message = Msg;

    fn title(&self) -> String {
        "Navigate Settings".into()
    }

    fn app_id(&self) -> String {
        crate::APP_ID.into()
    }

    fn role(&self) -> String {
        "settings".into()
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let page = self.link.borrow().page;
        let body = match page {
            Page::Protection => self.protection_page(t),
            Page::About => self.about_page(t),
        };
        panel(
            row(vec![
                self.sidebar(page),
                panel(
                    scroll(panel(body).padding(Padding { right: 14.0, ..Padding::all(0.0) }).width(Length::FILL))
                        .name(format!("page {}", page.name()))
                        .width(Length::FILL)
                        .height(Length::FILL),
                )
                .color(t.card)
                .edge(t.line, 1.0)
                .radius(6.0)
                .padding(Padding { top: 20.0, right: 8.0, bottom: 20.0, left: 22.0 })
                .width(Length::FILL)
                .height(Length::FILL),
            ])
            .spacing(12.0)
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
        match m {
            Msg::Page(p) => self.link.borrow_mut().page = p,
            Msg::Protect(on) => Link::ask(&self.link, Ask::Protect(on)),
            Msg::UpdateLists => Link::ask(&self.link, Ask::UpdateLists),
            Msg::SiteOn(site) => Link::ask(&self.link, Ask::Site(site, true)),
        }
        window.redraw();
    }

    fn waker(&mut self, waker: Waker) {
        self.link.borrow_mut().settings = Some(waker);
    }

    /// The browser window was told something new.
    fn woken(&mut self, _window: &mut Window) -> bool {
        true
    }

    fn closed(&mut self) {
        let mut l = self.link.borrow_mut();
        l.open = false;
        l.settings = None;
    }

    fn opening_size(&self) -> Option<(u32, u32)> {
        Some((780, 600))
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { kind: vergence_ui::WinKind::Dialog, min: (640.0, 440.0), ..Default::default() }
    }
}
