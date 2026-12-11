//! Navigate's settings window, opened from the app menu (never a page in a
//! tab): pages in a sidebar at the left, the page at the right, laid out as
//! AlbumWall's. Protection's page: the switch, its lists with their counts
//! and when each was fetched, Update Now, and the sites it is turned off for.
//! Sites: what is kept of a new site's cookies and data, the sites with a
//! setting of their own, the permissions remembered for sites, and the sites
//! allowed to play sound by themselves.
//!
//! The window holds no connection of its own to the web service: it asks
//! through the browser window (`Link::asks`), which sends on a tab's view,
//! and shows what the browser window was last told (`Link::protection`).

use std::cell::RefCell;
use std::rc::Rc;

use vergence_protocol::web::{Keep, ProtectionState};
use vergence_widgets::{
    Align, AreaOptions, ButtonLook, Element, Length, Padding, Program, Protection, SiteData, TextDoc, Theme, Waker,
    Window, button, choice, column, field, label, panel, row, scroll, space, text_area,
};

use vergence_browser::thousands;

/// What the settings window asks the browser window to send.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Protect(bool),
    UpdateLists,
    Site(String, bool),
    AddList(String),
    RemoveList(String),
    MyFilters,
    SetMyFilters(String),
    Extra(String, bool),
    /// A site's own data setting (None: taken away), the one for new sites.
    SiteData(String, Option<Keep>),
    DataDefault(Keep),
    /// A remembered permission taken back: site, kind.
    ForgetPermission(String, String),
    /// A site allowed to play sound by itself, or not.
    Autoplay(String, bool),
    /// Zooming grows the text alone, or the whole page.
    ZoomTextOnly(bool),
    /// Every site back at its own size.
    ResetZooms,
    /// When the bookmarks toolbar shows.
    BookmarksBar(vergence_browser::MarksBar),
    /// Mood Lighting on or off, how strongly (percent), how fast (an index
    /// of MOOD_TRANSITIONS).
    PageColor(bool),
    PageColorLevel(u32),
    PageColorTransition(usize),
    /// A site's own color taken for Mood Lighting, or the colors in view alone.
    PageColorSite(bool),
    /// How many trails the start page shows at most.
    TrailsShown(u32),
    /// A certificate the person accepted taken back.
    ForgetCertificate(String),
    /// History kept this many days (0: all of it); cleared from a time on
    /// (0: all of it), named trails kept or not; told how long it is kept.
    HistoryDays(u32),
    ClearHistory(u64, bool),
    HistoryStatus,
}

/// A page of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Protection,
    Sites,
    /// How pages are shown (zoom).
    Pages,
    /// Bookmarks and history.
    Bookmarks,
    About,
}

/// The choices for what is kept of a site's cookies and data, in order.
pub const KEEPS: [Keep; 3] = [Keep::Keep, Keep::UntilQuit, Keep::Forget];

/// What is kept, in words (the shield's panel and the settings alike).
pub fn keep_words(k: Keep) -> &'static str {
    match k {
        Keep::Keep => "Keep",
        Keep::UntilQuit => "Keep until the session ends",
        Keep::Forget => "Forget when its tabs close",
    }
}

/// A permission's kind, named.
pub fn permission_name(kind: &str) -> &'static str {
    match kind {
        "geolocation" => "Location",
        "notifications" => "Notifications",
        "camera" => "Camera",
        "microphone" => "Microphone",
        "screen" => "Screen sharing",
        "clipboard" => "Clipboard",
        _ => "Other",
    }
}

impl Page {
    const ALL: [Page; 5] = [Page::Protection, Page::Sites, Page::Pages, Page::Bookmarks, Page::About];

    fn name(self) -> &'static str {
        match self {
            Page::Protection => "Protection",
            Page::Sites => "Sites",
            Page::Pages => "Pages",
            Page::Bookmarks => "Bookmarks & History",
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
    /// The person's own filters as the web service last told them.
    pub my_filters: Option<String>,
    /// Site data's settings and remembered permissions, as last told.
    pub site_data: Option<SiteData>,
    /// Zooming grows the text alone; how many sites have a zoom of their own.
    pub zoom_text_only: bool,
    pub zoomed_sites: usize,
    /// The bookmarks toolbar is shown.
    pub bookmarks_bar: vergence_browser::MarksBar,
    /// Mood Lighting, how strongly (percent), how fast.
    pub page_color: bool,
    pub page_color_level: u32,
    pub page_color_transition: usize,
    pub page_color_site: bool,
    pub trails_shown: u32,
    /// How many days history is kept, as last told (0: all of it).
    pub history_days: Option<u32>,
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
            my_filters: None,
            site_data: None,
            zoom_text_only: false,
            zoomed_sites: 0,
            bookmarks_bar: vergence_browser::MarksBar::NewTabs,
            page_color: true,
            page_color_level: 40,
            page_color_transition: vergence_browser::MOOD_TRANSITION,
            page_color_site: true,
            trails_shown: vergence_browser::Prefs::default().trails_shown,
            history_days: None,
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
                (uBlock Origin's own: EasyList, EasyPrivacy and more), fetched then and kept up to date."
            .into();
    }
    match p.state {
        ProtectionState::Fetching => "Fetching the filter lists…".into(),
        ProtectionState::Compiling => "Making the filters…".into(),
        ProtectionState::Ready => {
            let carried: u32 = p.lists.iter().map(|l| l.carried).sum();
            // Fetched, or built in.
            let fetched = p.lists.iter().filter(|l| l.updated > 0 || l.address == "built in").count();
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
pub(crate) fn when_words(secs: u64) -> String {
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
    NewList(String),
    AddList,
    RemoveList(String),
    MineChanged,
    SaveMine,
    CookieNotices(bool),
    DataDefault(usize),
    SiteDefault(String),
    ForgetPermission(String, String),
    AutoplayOff(String),
    ZoomTextOnly(bool),
    ResetZooms,
    BookmarksBar(usize),
    PageColor(bool),
    PageColorLevel(f32),
    PageColorTransition(usize),
    PageColorSite(bool),
    /// How many trails the start page shows at most.
    TrailsShown(u32),
    ForgetCertificate(String),
    KeepHistory(usize),
    /// Clear History: asked (the range chosen, named trails kept), the
    /// range changed, named trails kept or not, cancelled, done.
    ClearAsk,
    ClearRange(usize),
    ClearKeepNamed(bool),
    ClearCancel,
    ClearNow,
}

pub struct Settings {
    link: Shared,
    theme: Theme,
    /// The address being typed for a list of one's own.
    new_list: String,
    /// The person's own filters being edited, and the text last saved (or
    /// told by the service): Save is offered while they differ.
    mine: TextDoc,
    mine_saved: Option<String>,
    /// Clear History asked, waiting for its yes: how far back (an index
    /// into CLEAR_RANGES), and whether named trails stay.
    clearing: Option<(usize, bool)>,
    /// Just cleared: said so until the page is left.
    cleared: bool,
}

/// How long history may be kept: the choices and their days (0: all of it).
const KEEP_DAYS: [(&str, u32); 4] = [("Always", 0), ("A year", 365), ("A month", 30), ("A week", 7)];

/// How far back Clear History reaches.
const CLEAR_RANGES: [&str; 4] = ["The last hour", "Today", "The last week", "Everything"];

/// From when (seconds since 1970) Clear History's range `i` clears, now
/// being `now` (0: everything).
fn clear_since(i: usize, now: u64) -> u64 {
    match i {
        0 => now.saturating_sub(3600),
        1 => match vergence_widgets::files::local(now as i64) {
            // Local midnight.
            Some(l) => now.saturating_sub((l.hour * 3600 + l.min * 60 + l.sec) as u64),
            None => now.saturating_sub(86_400),
        },
        2 => now.saturating_sub(7 * 86_400),
        _ => 0,
    }
}

impl Settings {
    pub fn new(link: Shared, theme: Theme) -> Settings {
        {
            let mut l = link.borrow_mut();
            l.open = true;
            l.my_filters = None;
        }
        // Their own filters, asked for now; shown when told.
        Link::ask(&link, Ask::MyFilters);
        let options = AreaOptions {
            line_numbers: false,
            current_line: false,
            complete: false,
            spell: false,
            ..AreaOptions::default()
        };
        // How long history is kept, for its page.
        Link::ask(&link, Ask::HistoryStatus);
        Settings {
            link,
            theme,
            new_list: String::new(),
            mine: TextDoc::with_options("", options),
            mine_saved: None,
            clearing: None,
            cleared: false,
        }
    }

    fn sidebar(&self, page: Page) -> Element<Msg> {
        let items = Page::ALL
            .iter()
            .map(|&p| {
                let picked = p == page;
                let words = label(p.name()).weight(if picked { 600 } else { 400 });
                let item = button(row(vec![words, space().width(Length::FILL)]).width(Length::FILL))
                    .look(if picked { ButtonLook::Selected } else { ButtonLook::Plain })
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
            let cookies = p.extras.iter().any(|x| x == "cookie-notices");
            lines.push(
                row(vec![
                    label("Hide cookie notices").width(Length::FILL),
                    vergence_widgets::switch(cookies, Msg::CookieNotices).name("Hide cookie notices"),
                ])
                .align(Align::Center)
                .width(Length::FILL),
            );
            lines.push(note(
                "Hides the cookie consent banners many sites show, with EasyList's Cookie List. A site that \
                 waits for an answer may not work until Protection is off for it."
                    .into(),
            ));
            lines.push(heading("Filter lists"));
            for list in &p.lists {
                let counts = if list.filters == 0 {
                    String::new()
                } else {
                    format!("{} of {} filters in use", thousands(list.carried), thousands(list.filters))
                };
                // Our own list, built into Vergence: nothing fetched.
                let built_in = list.address == "built in";
                let when = if built_in {
                    "Built into Vergence: social trackers (Facebook, Instagram, X, Pinterest, LinkedIn, \
                     Reddit, TikTok and others, where other sites load them), and Google's AdMob"
                        .to_string()
                } else if list.updated == 0 {
                    "Not fetched yet".to_string()
                } else {
                    format!("Updated {}", when_words(list.updated))
                };
                let mut about = vec![
                    row(vec![label(list.name.clone()).weight(600).width(Length::FILL), label(counts).dim()])
                        .spacing(10.0)
                        .width(Length::FILL),
                    label(when).dim().wrap().width(Length::FILL),
                ];
                if !built_in {
                    about.push(label(list.address.clone()).size(t.text_size - 1.0).dim().elide().width(Length::FILL));
                }
                if !list.error.is_empty() {
                    about.push(note(format!("The last fetch failed: {}", list.error)));
                }
                if p.own.contains(&list.address) {
                    about.push(
                        row(vec![
                            space().width(Length::FILL),
                            button(label("Remove"))
                                .name(format!("Remove {}", list.name))
                                .on_press(Msg::RemoveList(list.address.clone())),
                        ])
                        .width(Length::FILL),
                    );
                }
                lines.push(
                    panel(column(about).spacing(3.0).width(Length::FILL))
                        .edge(t.line, 1.0)
                        .radius(6.0)
                        .padding(Padding::hv(8.0, 10.0))
                        .width(Length::FILL),
                );
            }
            if !p.missing.is_empty() {
                let rules: u32 = p.missing.iter().map(|(_, n)| n).sum();
                let names: Vec<String> = p.missing.iter().take(8).map(|(name, n)| format!("{name} ({n})")).collect();
                let more =
                    if p.missing.len() > 8 { format!(", and {} more", p.missing.len() - 8) } else { String::new() };
                lines.push(note(format!(
                    "{} rules call page scripts Navigate does not have yet, left out: {}{more}.",
                    thousands(rules),
                    names.join(", ")
                )));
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
            // A list of one's own, by its address.
            let typed = self.new_list.trim().starts_with("https://") || self.new_list.trim().starts_with("file:///");
            let add = button(label("Add List")).name("Add List");
            lines.push(
                row(vec![
                    field(self.new_list.clone(), Msg::NewList)
                        .placeholder("Add a list by its address: https://…")
                        .on_submit(Msg::AddList)
                        .name("New list address")
                        .width(Length::FILL),
                    if typed { add.on_press(Msg::AddList) } else { add },
                ])
                .spacing(10.0)
                .align(Align::Center)
                .width(Length::FILL),
            );

            lines.push(heading("My Filters"));
            lines.push(note(
                "Filters of your own, one a line, in the lists' language: ||ads.example^ blocks a site, \
                 example.org##.banner hides a part of a page, @@||example.org^ lets a site through."
                    .into(),
            ));
            lines.push(
                panel(text_area(&self.mine).on_change(Msg::MineChanged).name("My Filters"))
                    .edge(t.line, 1.0)
                    .radius(6.0)
                    .padding(Padding::all(4.0))
                    .width(Length::FILL)
                    .height(Length::Fixed(150.0)),
            );
            let changed = self.mine_saved.as_deref().is_some_and(|s| s != self.mine.borrow().text());
            let in_effect = match p.mine {
                0 => "None of your filters are in effect yet.".to_string(),
                1 => "1 of your filters is in effect.".to_string(),
                n => format!("{} of your filters are in effect.", thousands(n)),
            };
            let save = button(label("Save")).name("Save My Filters");
            lines.push(
                row(vec![note(in_effect), if changed { save.on_press(Msg::SaveMine) } else { save }])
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

    fn sites_page(&self, t: &Theme) -> Element<Msg> {
        let l = self.link.borrow();
        let d = l.site_data.clone().unwrap_or_default();
        let note = |s: String| label(s).dim().wrap().width(Length::FILL);
        let heading =
            |s: &str| panel(label(s.to_string()).weight(600)).padding(Padding { top: 10.0, ..Padding::all(0.0) });
        let line = |words: String, value: String, button_words: &str, name: String, m: Msg| {
            row(vec![
                label(words).elide().width(Length::FILL),
                label(value).dim(),
                button(label(button_words.to_string())).name(name).on_press(m),
            ])
            .spacing(10.0)
            .align(Align::Center)
            .width(Length::FILL)
        };
        let mut lines = vec![
            label("Sites").size(t.text_size + 5.0).weight(600),
            heading("Cookies and site data"),
            row(vec![
                label("For a new site").width(Length::FILL),
                choice(
                    KEEPS.iter().map(|k| keep_words(*k).to_string()).collect(),
                    KEEPS.iter().position(|k| *k == d.default),
                    Msg::DataDefault,
                )
                .width(Length::Fixed(240.0))
                .name("Cookies and site data for a new site"),
            ])
            .align(Align::Center)
            .width(Length::FILL),
            note(
                "A site's cookies keep you signed in to it. Forgotten when its tabs close, they go a few \
                 seconds after its last tab closes; kept until the session ends, when you next log in. \
                 Cookies from other sites than the one shown are always refused."
                    .into(),
            ),
            heading("Sites with their own setting"),
        ];
        if d.sites.is_empty() {
            lines.push(note("None. Choose one for a site from the shield in the toolbar, while on it.".into()));
        }
        for (site, keep) in &d.sites {
            lines.push(line(
                site.clone(),
                keep_words(*keep).to_string(),
                "Remove",
                format!("Remove the setting for {site}"),
                Msg::SiteDefault(site.clone()),
            ));
        }
        lines.push(heading("Permissions"));
        if d.permissions.is_empty() {
            lines.push(note(
                "None remembered. When a site asks for your location, notifications, camera or the like, \
                 your answer is remembered for it here."
                    .into(),
            ));
        }
        for p in &d.permissions {
            let name = permission_name(&p.kind);
            lines.push(line(
                format!("{}: {name}", p.site),
                if p.allow { "Allowed" } else { "Blocked" }.to_string(),
                "Forget",
                format!("Forget {} for {}", name.to_lowercase(), p.site),
                Msg::ForgetPermission(p.site.clone(), p.kind.clone()),
            ));
        }
        lines.push(heading("Play sound by itself"));
        if d.autoplay.is_empty() {
            lines.push(note(
                "None. Video and sound with it wait for a click; muted video may start by itself. Allow a \
                 site from the shield in the toolbar, while on it."
                    .into(),
            ));
        }
        for site in &d.autoplay {
            lines.push(line(
                site.clone(),
                "Allowed".to_string(),
                "Remove",
                format!("Stop {site} playing sound by itself"),
                Msg::AutoplayOff(site.clone()),
            ));
        }
        lines.push(heading("Certificates you accepted"));
        if d.certificates.is_empty() {
            lines.push(note(
                "None. When a site's certificate isn't trusted (a router's or a server's own, for one), \
                 Navigate warns you; accepted from there, it is remembered here."
                    .into(),
            ));
        } else {
            lines.push(note(
                "Each is that very certificate: if the site's changes, you're warned again. A removed one is \
                 refused again the next time Navigate starts."
                    .into(),
            ));
        }
        for c in &d.certificates {
            let short: String = c.fingerprint.chars().take(23).collect();
            lines.push(line(
                c.host.clone(),
                format!("SHA-256 {short}…"),
                "Remove",
                format!("Remove the certificate accepted for {}", c.host),
                Msg::ForgetCertificate(c.host.clone()),
            ));
        }
        column(lines).spacing(10.0).width(Length::FILL)
    }

    /// How pages are shown: zoom.
    fn pages_page(&self, t: &Theme) -> Element<Msg> {
        let (text_only, zoomed) = {
            let l = self.link.borrow();
            (l.zoom_text_only, l.zoomed_sites)
        };
        let mut lines = vec![
            label("Zoom").weight(600),
            row(vec![
                label("Zoom text only").width(Length::FILL),
                vergence_widgets::switch(text_only, Msg::ZoomTextOnly).name("Zoom text only"),
            ])
            .spacing(10.0)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
            label(
                "Ctrl+plus and Ctrl+minus zoom a page, Ctrl+0 brings it back to its own size; each site keeps \
                 its zoom. With Zoom text only, the text grows and the pictures and layout stay as they are.",
            )
            .size(t.text_size - 1.0)
            .color(t.dim)
            .wrap()
            .width(Length::FILL),
        ];
        if zoomed > 0 {
            let sites = if zoomed == 1 { "1 site has".to_string() } else { format!("{zoomed} sites have") };
            lines.push(
                row(vec![
                    label(format!("{sites} a zoom of its own.")).width(Length::FILL),
                    vergence_widgets::button(label("Reset All"))
                        .name("Reset every site's zoom")
                        .on_press(Msg::ResetZooms),
                ])
                .spacing(10.0)
                .align(vergence_widgets::Align::Center)
                .width(Length::FILL),
            );
        }
        let (on, level, transition, site) = {
            let l = self.link.borrow();
            (l.page_color, l.page_color_level, l.page_color_transition, l.page_color_site)
        };
        lines.push(space().height(Length::Fixed(8.0)));
        lines.push(label("Mood Lighting").weight(600));
        lines.push(
            row(vec![
                label("Shade the toolbar with the page's colors").width(Length::FILL),
                vergence_widgets::switch(on, Msg::PageColor).name("Mood Lighting"),
            ])
            .spacing(10.0)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
        );
        if on {
            lines.push(
                row(vec![
                    label("Strength").width(Length::FILL),
                    vergence_widgets::slider(0.0, 100.0, level as f32, Msg::PageColorLevel)
                        .name("Mood Lighting strength")
                        .width(Length::Fixed(220.0)),
                    label(format!("{level}%")).align(vergence_widgets::Align::End).width(Length::Fixed(44.0)),
                ])
                .spacing(10.0)
                .align(vergence_widgets::Align::Center)
                .width(Length::FILL),
            );
            let names: Vec<String> = vergence_browser::MOOD_TRANSITIONS.iter().map(|(n, ..)| n.to_string()).collect();
            lines.push(
                row(vec![
                    label("Transition").width(Length::FILL),
                    choice(names, Some(transition), Msg::PageColorTransition).name("Mood Lighting transition"),
                ])
                .spacing(10.0)
                .align(vergence_widgets::Align::Center)
                .width(Length::FILL),
            );
            lines.push(
                row(vec![
                    label("Use the color a site names for itself").width(Length::FILL),
                    vergence_widgets::switch(site, Msg::PageColorSite).name("Mood Lighting site colors"),
                ])
                .spacing(10.0)
                .align(vergence_widgets::Align::Center)
                .width(Length::FILL),
            );
        }
        lines.push(
            label(
                "The toolbar and the tab in front take a soft tone of the page's own color: the color the site \
                 names for itself (unless you turn that off), or the colors of what is in view, changing as you \
                 scroll at the speed chosen. Plain white pages, the start page and warnings take a soft tone of \
                 your accent color.",
            )
            .size(t.text_size - 1.0)
            .color(t.dim)
            .wrap()
            .width(Length::FILL),
        );
        // The start page: how many trails before "Show all".
        let shown = self.link.borrow().trails_shown;
        let counts = vergence_browser::TRAILS_SHOWN;
        let names: Vec<String> = counts.iter().map(|n| n.to_string()).collect();
        lines.push(space().height(Length::Fixed(8.0)));
        lines.push(label("Start page").weight(600));
        lines.push(
            row(vec![
                label("Trails shown at most").width(Length::FILL),
                choice(names, counts.iter().position(|n| *n == shown), move |i| {
                    Msg::TrailsShown(counts[i.min(counts.len() - 1)])
                })
                .name("Trails shown at most"),
            ])
            .spacing(10.0)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
        );
        lines.push(
            label(
                "Fewer in a short window: as many as fit without scrolling. Show all, under them, shows the \
                 rest. Each part of the start page folds away with Hide beside its name, and stays so.",
            )
            .size(t.text_size - 1.0)
            .color(t.dim)
            .wrap()
            .width(Length::FILL),
        );
        column(lines).spacing(10.0).width(Length::FILL)
    }

    fn bookmarks_page(&self, t: &Theme) -> Element<Msg> {
        let bar = self.link.borrow().bookmarks_bar;
        let lines = vec![
            label("Bookmarks").weight(600),
            row(vec![
                label("Show the bookmarks toolbar").width(Length::FILL),
                choice(
                    vergence_browser::MARKS_BARS.iter().map(|(_, n, _)| n.to_string()).collect(),
                    Some(bar.index()),
                    Msg::BookmarksBar,
                )
                .name("Show the bookmarks toolbar"),
            ])
            .spacing(10.0)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
            label(
                "A row under the address field with the bookmarks in the Toolbar folder: a folder opens as a \
                 menu, and a right click opens one in a new tab, edits it or removes it. On new tabs, it is \
                 there when a new tab opens and out of the way once you go to a page.",
            )
            .size(t.text_size - 1.0)
            .color(t.dim)
            .wrap()
            .width(Length::FILL),
        ];
        let mut lines = lines;
        let note = |s: &str| label(s.to_string()).size(t.text_size - 1.0).color(t.dim).wrap().width(Length::FILL);
        lines.push(space().height(Length::Fixed(8.0)));
        lines.push(label("History").weight(600));
        let days = self.link.borrow().history_days;
        let at = days.and_then(|d| KEEP_DAYS.iter().position(|(_, k)| *k == d));
        let names: Vec<String> = KEEP_DAYS.iter().map(|(n, _)| n.to_string()).collect();
        lines.push(
            row(vec![
                label("Keep history").width(Length::FILL),
                choice(names, at, Msg::KeepHistory).name("Keep history"),
            ])
            .spacing(10.0)
            .align(vergence_widgets::Align::Center)
            .width(Length::FILL),
        );
        lines.push(note(
            "History is the pages you visit, gathered by task as Trails on the start page and listed by day in \
             the Bookmarks & History window. Older pages go as they pass the time chosen.",
        ));
        match self.clearing {
            None => {
                lines.push(
                    row(vec![
                        space().width(Length::FILL),
                        button(label("Clear History…")).name("Clear History").on_press(Msg::ClearAsk),
                    ])
                    .width(Length::FILL),
                );
                if self.cleared {
                    lines.push(note("Cleared."));
                }
            }
            Some((range, keep_named)) => {
                let ranges: Vec<String> = CLEAR_RANGES.iter().map(|r| r.to_string()).collect();
                lines.push(
                    row(vec![
                        label("Clear").width(Length::FILL),
                        choice(ranges, Some(range), Msg::ClearRange).name("Clear how far back"),
                    ])
                    .spacing(10.0)
                    .align(vergence_widgets::Align::Center)
                    .width(Length::FILL),
                );
                lines.push(
                    vergence_widgets::checkbox(keep_named, "Keep trails you named")
                        .name("Keep trails you named")
                        .on_press(Msg::ClearKeepNamed(!keep_named)),
                );
                lines.push(note(
                    "Trails and history are one record: the pages cleared go from the start page's trails too. \
                     This can't be undone.",
                ));
                lines.push(
                    row(vec![
                        space().width(Length::FILL),
                        button(label("Cancel")).name("Cancel").on_press(Msg::ClearCancel),
                        button(label("Clear History"))
                            .look(ButtonLook::Accent)
                            .name("Clear History now")
                            .on_press(Msg::ClearNow),
                    ])
                    .spacing(8.0)
                    .width(Length::FILL),
                );
            }
        }
        column(lines).spacing(10.0).width(Length::FILL)
    }

    fn about_page(&self, t: &Theme) -> Element<Msg> {
        column(vec![
            label("Navigate").size(t.text_size + 5.0).weight(600),
            label(format!(
                "Version {}, for Vergence {}",
                env!("CARGO_PKG_VERSION"),
                vergence_widgets::about::vergence_version()
            ))
            .dim(),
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
            Page::Sites => self.sites_page(t),
            Page::Pages => self.pages_page(t),
            Page::Bookmarks => self.bookmarks_page(t),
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
            Msg::Page(p) => {
                self.link.borrow_mut().page = p;
                self.cleared = false;
            }
            Msg::Protect(on) => Link::ask(&self.link, Ask::Protect(on)),
            Msg::UpdateLists => Link::ask(&self.link, Ask::UpdateLists),
            Msg::ZoomTextOnly(on) => Link::ask(&self.link, Ask::ZoomTextOnly(on)),
            Msg::ResetZooms => Link::ask(&self.link, Ask::ResetZooms),
            Msg::BookmarksBar(i) => {
                if let Some((m, ..)) = vergence_browser::MARKS_BARS.get(i) {
                    Link::ask(&self.link, Ask::BookmarksBar(*m));
                }
            }
            Msg::PageColor(on) => Link::ask(&self.link, Ask::PageColor(on)),
            Msg::PageColorTransition(i) => Link::ask(&self.link, Ask::PageColorTransition(i)),
            Msg::PageColorSite(on) => Link::ask(&self.link, Ask::PageColorSite(on)),
            Msg::TrailsShown(n) => Link::ask(&self.link, Ask::TrailsShown(n)),
            // In steps of 5: the toolbar follows the slider, and the file is
            // written at most twenty times across it.
            Msg::PageColorLevel(v) => {
                let n = ((v / 5.0).round() * 5.0).clamp(0.0, 100.0) as u32;
                if n != self.link.borrow().page_color_level {
                    Link::ask(&self.link, Ask::PageColorLevel(n));
                }
            }
            Msg::ForgetCertificate(host) => Link::ask(&self.link, Ask::ForgetCertificate(host)),
            Msg::KeepHistory(i) => {
                if let Some((_, days)) = KEEP_DAYS.get(i) {
                    Link::ask(&self.link, Ask::HistoryDays(*days));
                    self.link.borrow_mut().history_days = Some(*days);
                }
            }
            Msg::ClearAsk => {
                self.clearing = Some((1, true));
                self.cleared = false;
            }
            Msg::ClearRange(i) => {
                if let Some(c) = &mut self.clearing {
                    c.0 = i.min(CLEAR_RANGES.len() - 1);
                }
            }
            Msg::ClearKeepNamed(on) => {
                if let Some(c) = &mut self.clearing {
                    c.1 = on;
                }
            }
            Msg::ClearCancel => self.clearing = None,
            Msg::ClearNow => {
                if let Some((i, keep_named)) = self.clearing.take() {
                    let now =
                        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    Link::ask(&self.link, Ask::ClearHistory(clear_since(i, now), keep_named));
                    self.cleared = true;
                }
            }
            Msg::SiteOn(site) => Link::ask(&self.link, Ask::Site(site, true)),
            Msg::NewList(s) => self.new_list = s,
            Msg::AddList => {
                let a = self.new_list.trim().to_string();
                if a.starts_with("https://") || a.starts_with("file:///") {
                    Link::ask(&self.link, Ask::AddList(a));
                    self.new_list.clear();
                }
            }
            Msg::RemoveList(a) => Link::ask(&self.link, Ask::RemoveList(a)),
            Msg::MineChanged => {}
            Msg::CookieNotices(on) => Link::ask(&self.link, Ask::Extra("cookie-notices".into(), on)),
            Msg::DataDefault(i) => {
                if let Some(k) = KEEPS.get(i) {
                    Link::ask(&self.link, Ask::DataDefault(*k));
                }
            }
            Msg::SiteDefault(site) => Link::ask(&self.link, Ask::SiteData(site, None)),
            Msg::ForgetPermission(site, kind) => Link::ask(&self.link, Ask::ForgetPermission(site, kind)),
            Msg::AutoplayOff(site) => Link::ask(&self.link, Ask::Autoplay(site, false)),
            Msg::SaveMine => {
                let text = self.mine.borrow().text();
                self.mine_saved = Some(text.clone());
                Link::ask(&self.link, Ask::SetMyFilters(text));
            }
        }
        window.redraw();
    }

    fn waker(&mut self, waker: Waker) {
        self.link.borrow_mut().settings = Some(waker);
    }

    /// The browser window was told something new: their own filters, the
    /// first time, go into the box.
    fn woken(&mut self, _window: &mut Window) -> bool {
        if self.mine_saved.is_none()
            && let Some(text) = self.link.borrow().my_filters.clone()
        {
            self.mine.borrow_mut().set_text(&text);
            self.mine_saved = Some(text);
        }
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
