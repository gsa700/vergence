//! The start page (start page milestone 1): what a new tab shows until
//! something is opened in it. Drawn here with the toolkit, in place of the
//! tab's page, so it is there at once, costs no web process, looks as the
//! rest of the desktop does, and nothing a page's script could read is in
//! it. A fresh start page sends nothing over the network: what it shows is
//! kept here or told by the web service.
//!
//! At the top, under the toolbar's glass: a hint pointing up at the address
//! field (there is no search box of the page's own: one would only hand its
//! typing to the field), and the Privacy Report card under the shield, an
//! arrow pointing up at it so the person learns where Protection lives.
//! Under the hint, What changed: the pages and parts the person watches,
//! read in the background by the web service, their changes since they
//! last looked. Then the Trails: the person's browsing gathered by task, each
//! trail a card with its pages in order and Resume (the web service keeps
//! them); the closed ones found by words.
//! The hint and the arrow go once they have done their work (vergence_browser::Hints):
//! after a few uses of the address field, and a few openings of the shield.

use vergence_protocol::web::{Every, TrailInfo, WatchInfo};
use vergence_scene::{Color, Point, Rect};
use vergence_widgets::{Align, Element, Length, Padding, Theme, column, drawing, label, panel, row, scroll, space};

use crate::{BAR_H, Msg, TOOL};

/// From the window's left to the address field's start: the toolbar's
/// padding, Back, Forward and Reload (a group, 2 points apart), its spacing.
const FIELD_X: f32 = 10.0 + 3.0 * TOOL + 2.0 * 2.0 + 10.0;

/// From the window's right to the shield's middle: the toolbar's padding
/// and half the shield (the last thing in the toolbar).
pub(crate) const SHIELD_FROM_RIGHT: f32 = 10.0 + TOOL / 2.0;

/// The card's width (as Protection's panel).
const CARD_W: f32 = 320.0;

/// The most sites the opened card lists.
const SITES_SHOWN: usize = 8;

/// What the start page shows of Protection, as the web service last told it.
pub struct Report<'a> {
    pub protection: Option<&'a vergence_widgets::Protection>,
    /// What it blocked over the last days (none yet: not told).
    pub blocked: Option<&'a vergence_widgets::BlockedReport>,
    /// The card is opened to the sites.
    pub sites_open: bool,
    /// Turned on from this card since the start page was opened: the
    /// filters' line is shown once they are ready.
    pub just_on: bool,
    /// Folded away: its name alone.
    pub hidden: bool,
}

/// The start page's parts, each folded away or shown as the person left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Changes,
    Trails,
    Report,
}

/// Hide (or Show) beside a part's name.
fn fold(section: Section, hidden: bool, what: &str, t: &Theme) -> Element<Msg> {
    let word = if hidden { "Show" } else { "Hide" };
    vergence_widgets::button(label(word).color(t.accent).size(t.text_size - 1.0))
        .look(vergence_widgets::ButtonLook::Plain)
        .padding(Padding::hv(2.0, 6.0))
        .name(format!("{word} {what}"))
        .on_press(Msg::Fold(section))
}

/// "412 ads and trackers blocked this week".
pub fn blocked_words(total: u32) -> String {
    match total {
        0 => "Nothing blocked this week yet.".into(),
        1 => "1 ad or tracker blocked this week.".into(),
        n => format!("{} ads and trackers blocked this week.", crate::thousands(n)),
    }
}

/// An arrow pointing up, `h` tall, its tip at the middle of its width.
fn arrow_up(h: f32, ink: Color) -> Element<Msg> {
    drawing(move |scene, _, r, _| {
        let x = r.x + r.w / 2.0;
        let (top, bottom) = (r.y + 2.0, r.y + r.h - 2.0);
        let w = 1.6;
        scene.line(Point::new(x, bottom), Point::new(x, top), w, ink);
        scene.line(Point::new(x - 6.0, top + 6.0), Point::new(x, top), w, ink);
        scene.line(Point::new(x + 6.0, top + 6.0), Point::new(x, top), w, ink);
    })
    .width(Length::Fixed(TOOL))
    .height(Length::Fixed(h))
}

/// The search hint: an arrow up at the address field and what it takes.
fn search_hint(t: &Theme) -> Element<Msg> {
    column(vec![
        row(vec![space().width(Length::Fixed(FIELD_X + 12.0)), arrow_up(28.0, t.dim)]),
        row(vec![
            space().width(Length::Fixed(FIELD_X + 4.0)),
            label("Search or type an address").color(t.dim).name("Search or type an address in the field above"),
        ]),
    ])
    .spacing(4.0)
}

/// The Privacy Report card: whether Protection is on, and a way to turn it
/// on where it is off.
fn privacy_card(report: &Report, t: &Theme) -> Element<Msg> {
    let p = report.protection;
    let on = p.is_some_and(|p| p.on);
    let mut lines = vec![
        row(vec![
            label("Privacy Report").weight(600).width(Length::FILL),
            fold(Section::Report, report.hidden, "the Privacy Report", t),
        ])
        .align(Align::Center)
        .width(Length::FILL),
    ];
    if report.hidden {
    } else if p.is_none() {
        lines.push(label("Asking the web service…").color(t.dim));
    } else if !on {
        lines.push(label("Protection is off. Ads and trackers can follow you.").wrap().width(Length::FILL));
        lines.push(
            row(vec![
                space().width(Length::FILL),
                vergence_widgets::button(label("Turn On"))
                    .look(vergence_widgets::ButtonLook::Accent)
                    .name("Turn Protection on")
                    .on_press(Msg::Protect(true)),
            ])
            .width(Length::FILL),
        );
    } else if p.is_some_and(|p| p.state != vergence_protocol::web::ProtectionState::Ready) {
        // Turned on just now: the lists being fetched and made.
        lines.push(label(crate::settings::protection_words(p)).color(t.dim).wrap().width(Length::FILL));
    } else {
        if report.just_on {
            lines.push(label(crate::settings::protection_words(p)).color(t.dim).wrap().width(Length::FILL));
        }
        let total = report.blocked.map_or(0, |b| b.total);
        let sites = report.blocked.map(|b| b.sites.as_slice()).unwrap_or_default();
        let mut quiet = vec![label(blocked_words(total)).wrap().width(Length::FILL)];
        if !sites.is_empty() {
            let words = if report.sites_open { "Hide Sites" } else { "Show Sites" };
            quiet.push(
                vergence_widgets::button(label(words).color(t.accent))
                    .look(vergence_widgets::ButtonLook::Plain)
                    .name(words)
                    .on_press(Msg::ReportSites),
            );
        }
        lines.push(row(quiet).spacing(10.0).align(Align::Center).width(Length::FILL));
        if report.sites_open {
            for (site, n) in sites.iter().take(SITES_SHOWN) {
                lines.push(
                    row(vec![
                        label(site.clone()).elide().width(Length::FILL),
                        label(crate::thousands(*n)).color(t.dim),
                    ])
                    .spacing(10.0)
                    .width(Length::FILL),
                );
            }
            if sites.len() > SITES_SHOWN {
                let more = sites.len() - SITES_SHOWN;
                lines.push(label(format!("and {more} more")).color(t.dim));
            }
        }
    }
    panel(column(lines).spacing(10.0).width(Length::FILL))
        .color(t.card)
        .edge(t.line, 1.0)
        .radius(10.0)
        .padding(Padding::all(14.0))
        .width(Length::Fixed(CARD_W))
        .name("Privacy Report")
}

/// The card with an arrow from it up at the shield, the arrow under the
/// shield's middle.
fn report_column(report: &Report, arrow: bool, t: &Theme) -> Element<Msg> {
    let mut items = Vec::new();
    if arrow && !report.hidden {
        items.push(
            row(vec![
                space().width(Length::FILL),
                arrow_up(28.0, t.dim).name("Protection's settings are under the shield"),
                space().width(Length::Fixed(SHIELD_FROM_RIGHT - TOOL / 2.0 - 10.0)),
            ])
            .width(Length::Fixed(CARD_W)),
        );
    }
    items.push(privacy_card(report, t));
    column(items).spacing(4.0).align(Align::End)
}

/// The trails as the start page shows them.
pub struct TrailsView<'a> {
    /// The open ones (none yet: not told), and how many are closed.
    pub open: Option<&'a [TrailInfo]>,
    pub closed: u32,
    /// The words typed to find closed ones, and what they found (none yet).
    pub query: &'a str,
    pub found: Option<&'a [TrailInfo]>,
    /// The trail being renamed, and the name typed so far.
    pub renaming: Option<(u64, &'a str)>,
    /// Folded away; else the most open ones shown (fewer where the window
    /// is short: as many as fit in `room` points), or all of them.
    pub hidden: bool,
    pub most: usize,
    pub all: bool,
    pub room: f32,
}

/// The most pages of a trail shown.
const PAGES_SHOWN: usize = 5;

/// About how tall a trail's card is (points): its name, its pages' lines and
/// its last line, for counting how many fit.
fn card_height(tr: &TrailInfo) -> f32 {
    let earlier = tr.pages.len() > PAGES_SHOWN;
    let lines = tr.pages.len().min(PAGES_SHOWN) + usize::from(earlier);
    84.0 + 28.0 * lines as f32
}

/// How many of `open` the start page shows: as many as fit in `room` (one
/// at least), `most` at most.
fn trails_fitting(open: &[TrailInfo], most: usize, room: f32) -> usize {
    let mut used = 0.0;
    let mut n = 0;
    for tr in open.iter().take(most.max(1)) {
        used += card_height(tr) + 10.0;
        if n > 0 && used > room {
            break;
        }
        n += 1;
    }
    n
}

/// The width of the trails' column.
const TRAILS_W: f32 = 560.0;

/// Between the trails and What changed beside them, and the window's width
/// from which both and the Privacy Report's column fit side by side.
const BESIDE_GAP: f32 = 32.0;
const BESIDE_FROM: f32 = FIELD_X + 4.0 + TRAILS_W + BESIDE_GAP + CARD_W + 16.0 + CARD_W + 10.0;

/// A page as a trail's card names it: its title, else its address's host.
fn page_name(uri: &str, title: &str) -> String {
    if title.trim().is_empty() {
        let h = vergence_browser::host_of(uri);
        if h.is_empty() { uri.to_string() } else { h }
    } else {
        title.trim().to_string()
    }
}

/// "3 pages · Nov 30, 2:41 PM".
fn trail_line(tr: &TrailInfo) -> String {
    let n = tr.pages.len();
    let pages = if n == 1 { "1 page".to_string() } else { format!("{n} pages") };
    format!("{pages} · {}", crate::settings::when_words(tr.updated))
}

/// One open trail: its name (or the field renaming it), its pages in order
/// up to where it was left, and Resume.
fn trail_card(tr: &TrailInfo, renaming: Option<&str>, t: &Theme) -> Element<Msg> {
    let small = t.text_size - 1.0;
    let id = tr.id;
    let name: Element<Msg> = match renaming {
        Some(text) => vergence_widgets::field(text.to_string(), Msg::RenameText)
            .placeholder(tr.name.clone())
            .on_submit(Msg::RenameDone)
            .name("Trail name")
            .width(Length::FILL),
        None => label(tr.name.clone()).weight(600).elide().width(Length::FILL),
    };
    let plain = |words: &str, name: String, m: Msg| {
        vergence_widgets::button(label(words.to_string()).color(t.accent).size(small))
            .look(vergence_widgets::ButtonLook::Plain)
            .name(name)
            .on_press(m)
    };
    let mut lines = vec![
        row(vec![
            name,
            if renaming.is_some() {
                plain("Done", "Done renaming".into(), Msg::RenameDone)
            } else {
                plain("Rename", format!("Rename {}", tr.name), Msg::Rename(id))
            },
            plain("Close", format!("Close {}", tr.name), Msg::CloseTrail(id)),
        ])
        .spacing(8.0)
        .align(Align::Center)
        .width(Length::FILL),
    ];
    // The last few pages in the order they were reached (where it was left
    // among them), earlier ones counted; a branch's a step in, under the page
    // it came from. A click: the trail resumed at that page. A right click:
    // open it, or remove its branch.
    let last = (tr.last as usize).min(tr.pages.len().saturating_sub(1));
    let from = tr.pages.len().saturating_sub(PAGES_SHOWN).min(last);
    let end = (from + PAGES_SHOWN).min(tr.pages.len());
    if from > 0 {
        let more = if from == 1 { "1 earlier page".to_string() } else { format!("{from} earlier pages") };
        lines.push(label(more).size(small).color(t.dim));
    }
    for (i, (uri, title)) in tr.pages.iter().enumerate().take(end).skip(from) {
        let here = i == last;
        let branch = tr.branched.get(i).copied().unwrap_or(false);
        let words = page_name(uri, title);
        let l = label(if here { format!("{words}  ← left here") } else { words.clone() }).size(small).elide();
        let l = if here { l.weight(600) } else { l.color(t.dim) }.width(Length::FILL);
        // A link: the trail resumed at this page.
        let l: Element<Msg> = vergence_widgets::button(l)
            .look(vergence_widgets::ButtonLook::Plain)
            .padding(Padding::hv(2.0, 6.0))
            .name(format!("Go to {words} in {}{}", tr.name, if here { ", where it was left" } else { "" }))
            .on_press(Msg::ResumeAt(id, uri.clone()))
            .width(Length::FILL);
        let line: Element<Msg> =
            if branch { row(vec![space().width(Length::Fixed(16.0)), l]).width(Length::FILL) } else { l };
        lines.push(line.on_menu(Msg::PageMenu(id, uri.clone(), branch)));
    }
    lines.push(
        row(vec![
            label(trail_line(tr)).size(small).color(t.dim).width(Length::FILL),
            vergence_widgets::button(label("Resume"))
                .look(vergence_widgets::ButtonLook::Accent)
                .name(format!("Resume {}", tr.name))
                .on_press(Msg::Resume(id)),
        ])
        .spacing(10.0)
        .align(Align::Center)
        .width(Length::FILL),
    );
    panel(column(lines).spacing(6.0).width(Length::FILL))
        .color(t.card)
        .edge(t.line, 1.0)
        .radius(10.0)
        .padding(Padding::all(12.0))
        .width(Length::FILL)
}

/// The Trails column: the open trails, then the closed ones found by words.
fn trails_section(v: &TrailsView, t: &Theme) -> Element<Msg> {
    let mut items = vec![
        row(vec![
            label("Trails").weight(600).size(t.text_size + 3.0).width(Length::FILL),
            fold(Section::Trails, v.hidden, "Trails", t),
        ])
        .align(Align::Center)
        .width(Length::FILL),
    ];
    if v.hidden {
        return column(items).spacing(10.0).width(Length::Fixed(TRAILS_W));
    }
    match v.open {
        None => {}
        Some([]) => items.push(
            label(
                "The pages you go through for one thing gather here as a trail, in order, so you can pick up \
                 where you left off. They stay on this computer.",
            )
            .color(t.dim)
            .wrap()
            .width(Length::FILL),
        ),
        Some(open) => {
            let fitting = trails_fitting(open, v.most, v.room);
            for tr in open.iter().take(if v.all { open.len() } else { fitting }) {
                let renaming = v.renaming.filter(|(id, _)| *id == tr.id).map(|(_, text)| text);
                items.push(trail_card(tr, renaming, t));
            }
            if open.len() > fitting {
                let words = if v.all { "Show fewer".to_string() } else { format!("Show all {} trails", open.len()) };
                items.push(
                    row(vec![
                        space().width(Length::FILL),
                        vergence_widgets::button(label(words.clone()).color(t.accent))
                            .look(vergence_widgets::ButtonLook::Plain)
                            .name(words)
                            .on_press(Msg::AllTrails),
                    ])
                    .width(Length::FILL),
                );
            }
        }
    }
    if v.closed > 0 || !v.query.is_empty() {
        let closed = if v.closed == 1 { "1 closed trail".to_string() } else { format!("{} closed trails", v.closed) };
        items.push(
            row(vec![
                label(closed).color(t.dim).width(Length::FILL),
                vergence_widgets::field(v.query.to_string(), Msg::FindTrails)
                    .placeholder("Search closed trails")
                    .search()
                    .name("Search closed trails")
                    .width(Length::Fixed(240.0)),
            ])
            .spacing(10.0)
            .align(Align::Center)
            .width(Length::FILL),
        );
        if !v.query.trim().is_empty()
            && let Some(found) = v.found
        {
            if found.is_empty() {
                items.push(label("No closed trail has those words.").color(t.dim));
            }
            for tr in found {
                items.push(
                    row(vec![
                        label(tr.name.clone()).elide().width(Length::FILL),
                        label(trail_line(tr)).size(t.text_size - 1.0).color(t.dim),
                        vergence_widgets::button(label("Resume"))
                            .name(format!("Resume {}", tr.name))
                            .on_press(Msg::Resume(tr.id)),
                    ])
                    .spacing(10.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                );
            }
        }
    }
    column(items).spacing(10.0).width(Length::Fixed(TRAILS_W))
}

/// What the start page shows of the watched pages.
pub struct WatchesView<'a> {
    /// Every watch as last told (none yet: not told).
    pub watches: Option<&'a [WatchInfo]>,
    /// Folded away: its name alone.
    pub hidden: bool,
    /// Each watch's picture, where the service has made one.
    pub pictures: &'a Pictures,
    /// The list of every watch, with its settings, is open.
    pub list_open: bool,
}

/// A watch's name: its page's title, else its host; a part's text after it.
fn watch_name(w: &WatchInfo) -> String {
    let page = if w.title.trim().is_empty() { vergence_browser::host_of(&w.uri) } else { w.title.trim().to_string() };
    if w.part.is_empty() {
        page
    } else {
        let part: String = w.part.lines().next().unwrap_or("").chars().take(40).collect();
        format!("{page}: \u{201c}{part}\u{201d}")
    }
}

/// What changed on one watch, as its card says it: a part as it was and is
/// now, a page by the lines that came and went.
/// A watch's picture as the start page shows it (the page, or the part
/// watched, as it looked when last read), or its place while there is none.
fn watch_picture(w: &WatchInfo, pictures: &Pictures, t: &Theme) -> Element<Msg> {
    match pictures.get(&w.id) {
        Some((_, p)) => vergence_widgets::picture(p.clone())
            .fit(vergence_widgets::Fit::Cover)
            .radius(6.0)
            .width(Length::Fixed(PICTURE_W))
            .height(Length::Fixed(PICTURE_H))
            .name(format!("Picture of {}", watch_name(w))),
        None => panel(space())
            .color(t.card)
            .edge(t.line, 1.0)
            .radius(6.0)
            .width(Length::Fixed(PICTURE_W))
            .height(Length::Fixed(PICTURE_H)),
    }
}

/// The watches' pictures by watch (with each file's time), and the size one
/// is shown at (the service keeps them at twice that).
pub type Pictures = std::collections::HashMap<u64, (std::time::SystemTime, std::sync::Arc<vergence_scene::Image>)>;
const PICTURE_W: f32 = 96.0;
const PICTURE_H: f32 = 68.0;

fn change_card(w: &WatchInfo, pictures: &Pictures, t: &Theme) -> Element<Msg> {
    let small = t.text_size - 1.0;
    let mut lines = vec![
        row(vec![
            watch_picture(w, pictures, t),
            column(vec![
                label(watch_name(w)).weight(600).wrap().width(Length::FILL),
                label(crate::settings::when_words(w.changed)).size(small).color(t.dim),
            ])
            .spacing(4.0)
            .width(Length::FILL),
        ])
        .spacing(10.0)
        .width(Length::FILL),
    ];
    let one = |s: &str| s.lines().collect::<Vec<_>>().join(" ").chars().take(160).collect::<String>();
    if w.part.is_empty() {
        for l in w.after.lines().take(4) {
            lines.push(label(format!("+ {}", one(l))).size(small).elide().width(Length::FILL));
        }
        for l in w.before.lines().take(2) {
            lines.push(label(format!("\u{2212} {}", one(l))).size(small).color(t.dim).elide().width(Length::FILL));
        }
    } else {
        lines.push(
            row(vec![
                label(one(&w.before)).size(small).color(t.dim).elide(),
                label("\u{2192}").size(small).color(t.dim),
                label(one(&w.after)).size(small).weight(600).elide(),
            ])
            .spacing(6.0)
            .width(Length::FILL),
        );
    }
    lines.push(
        row(vec![
            space().width(Length::FILL),
            vergence_widgets::button(label("Open"))
                .look(vergence_widgets::ButtonLook::Accent)
                .name(format!("Open {}", watch_name(w)))
                .on_press(Msg::OpenWatched(w.uri.clone())),
        ])
        .width(Length::FILL),
    );
    panel(column(lines).spacing(6.0).width(Length::FILL))
        .color(t.card)
        .edge(t.accent, 1.0)
        .radius(10.0)
        .padding(Padding::all(12.0))
        .width(Length::FILL)
}

/// One watch in the list of them all: how often it is read, whether a change
/// is notified, Unwatch; when it was last read, or why it could not be.
fn watch_row(w: &WatchInfo, pictures: &Pictures, t: &Theme) -> Element<Msg> {
    let small = t.text_size - 1.0;
    let id = w.id;
    let every = ["Hourly", "Daily", "Weekly"].map(String::from).to_vec();
    let at = match w.every {
        Every::Hour => 0,
        Every::Day => 1,
        Every::Week => 2,
    };
    let notify = w.notify;
    let state = if !w.error.is_empty() {
        format!("Could not be read: {}.", w.error)
    } else if w.checked == 0 {
        "Not read yet.".to_string()
    } else {
        format!("Read {}.", crate::settings::when_words(w.checked))
    };
    // In the narrow column beside the trails: its picture with its name and
    // when it was last read, then how often it is read and whether a change
    // is notified.
    column(vec![
        row(vec![
            watch_picture(w, pictures, t),
            column(vec![
                label(watch_name(w)).elide().width(Length::FILL),
                label(state).size(small).color(t.dim).wrap().width(Length::FILL),
            ])
            .spacing(4.0)
            .width(Length::FILL),
        ])
        .spacing(10.0)
        .width(Length::FILL),
        row(vec![
            vergence_widgets::choice(every, Some(at), move |i| {
                Msg::SetWatch(id, [Every::Hour, Every::Day, Every::Week][i.min(2)], notify)
            })
            .name(format!("How often {} is read", watch_name(w)))
            .width(Length::Fixed(100.0)),
            space().width(Length::FILL),
            label("Notify").size(small).color(t.dim),
            vergence_widgets::switch(w.notify, move |on| {
                Msg::SetWatch(id, [Every::Hour, Every::Day, Every::Week][at], on)
            })
            .name(format!("Notify when {} changes", watch_name(w))),
            vergence_widgets::button(label("Unwatch").size(small))
                .name(format!("Unwatch {}", watch_name(w)))
                .on_press(Msg::Unwatch(id)),
        ])
        .spacing(10.0)
        .align(Align::Center)
        .width(Length::FILL),
    ])
    .spacing(6.0)
    .width(Length::FILL)
}

/// What changed, in the narrow column: the changes not yet looked at, then
/// the watches themselves (listed until hidden).
fn changes_section(v: &WatchesView, t: &Theme) -> Element<Msg> {
    let Some(watches) = v.watches else { return space().height(Length::Fixed(0.0)) };
    let mut head = vec![label("What changed").weight(600).size(t.text_size + 3.0).width(Length::FILL)];
    if !watches.is_empty() {
        head.push(
            vergence_widgets::button(label("Check Now").color(t.accent))
                .look(vergence_widgets::ButtonLook::Plain)
                .name("Check watched pages now")
                .on_press(Msg::CheckNow),
        );
    }
    if !watches.is_empty() && v.hidden {
        head.pop();
    }
    head.push(fold(Section::Changes, v.hidden, "What changed", t));
    let mut items = vec![row(head).spacing(10.0).align(Align::Center).width(Length::FILL)];
    if v.hidden {
        return column(items).spacing(10.0).width(Length::Fixed(CARD_W));
    }
    if watches.is_empty() {
        items.push(
            label(
                "Watch a page from the menu (Watch This Page), or part of one: select it, right-click, Watch This \
                 Part. What changes on it shows here; it is checked on this computer, daily unless you say otherwise.",
            )
            .color(t.dim)
            .wrap()
            .width(Length::FILL),
        );
        return column(items).spacing(10.0).width(Length::Fixed(CARD_W));
    }
    let new: Vec<&WatchInfo> = watches.iter().filter(|w| !w.seen && w.changed > 0).collect();
    if new.is_empty() {
        items.push(label("Nothing new since you last looked.").color(t.dim));
    }
    for w in new {
        items.push(change_card(w, v.pictures, t));
    }
    let n = watches.len();
    let count = if n == 1 { "Watching 1 page".to_string() } else { format!("Watching {n} pages") };
    let toggle = if v.list_open { "Hide" } else { "Show" };
    items.push(
        row(vec![
            label(count).color(t.dim).width(Length::FILL),
            vergence_widgets::button(label(toggle).color(t.accent))
                .look(vergence_widgets::ButtonLook::Plain)
                .name(format!("{toggle} watched pages"))
                .on_press(Msg::WatchList),
        ])
        .align(Align::Center)
        .width(Length::FILL),
    );
    if v.list_open {
        for w in watches {
            items.push(watch_row(w, v.pictures, t));
        }
    }
    column(items).spacing(10.0).width(Length::Fixed(CARD_W))
}

/// The page's ground washed with `from` at its top, fading to the page's own
/// color three quarters of the way down: thin bands, each less than a level
/// from the next (the toolkit draws no gradients).
fn wash(from: Color) -> Element<Msg> {
    drawing(move |scene, _, r, t: &Theme| {
        const BAND: f32 = 4.0;
        let reach = (r.h * 0.75).max(1.0);
        let mut y = 0.0;
        while y < reach {
            let v = (y / reach).clamp(0.0, 1.0);
            let k = v * v * (3.0 - 2.0 * v);
            let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
            let c = Color::rgb(m(from.r, t.page.r), m(from.g, t.page.g), m(from.b, t.page.b));
            scene.fill(Rect::new(r.x, r.y + y, r.w, BAND.min(reach - y)), c);
            y += BAND;
        }
    })
    .width(Length::FILL)
    .height(Length::FILL)
}

/// The start page over the window, its top under the glass (`top`: the
/// bar's height; the toolbar's follows). `lit`: the color its ground is
/// washed with from the top (Mood Lighting), or plain.
pub fn start_page(
    report: &Report,
    watches: &WatchesView,
    trails: &TrailsView,
    hints: vergence_browser::Hints,
    (top, wide): (f32, f32),
    lit: Option<Color>,
    t: &Theme,
) -> Element<Msg> {
    // Trails from the top of the page, in the wide column; the Privacy
    // Report and What changed beside them, in the narrow one.
    let mut left = Vec::new();
    if hints.search_hint() {
        left.push(search_hint(t));
    }
    // What changed beside the trails where the window has the room for
    // both and the Privacy Report's column; in a narrower one, under the
    // report.
    let beside = wide >= BESIDE_FROM;
    let mut main = vec![space().width(Length::Fixed(FIELD_X + 4.0)), trails_section(trails, t)];
    if beside {
        main.push(space().width(Length::Fixed(BESIDE_GAP)));
        main.push(changes_section(watches, t));
    }
    left.push(row(main));
    left.push(space().height(Length::Fixed(24.0)));
    let mut right = vec![report_column(report, hints.shield_arrow(), t)];
    if !beside {
        right.push(changes_section(watches, t));
    }
    right.push(space().height(Length::Fixed(24.0)));
    let right = column(right).spacing(20.0).width(Length::Fixed(CARD_W));
    let content = row(vec![
        scroll(column(left).spacing(20.0).width(Length::FILL)),
        scroll(right).width(Length::Fixed(CARD_W)).height(Length::FILL),
    ])
    .spacing(16.0)
    .width(Length::FILL)
    .height(Length::FILL);
    // The gap under the bars is inside the wash, not a plain strip above it.
    // The narrow column ends where the toolbar does (its padding from the
    // window's edge), so the arrow over it stands under the shield.
    let content = row(vec![content, space().width(Length::Fixed(10.0))]).width(Length::FILL).height(Length::FILL);
    let content = column(vec![space().height(Length::Fixed(4.0)), content]).width(Length::FILL).height(Length::FILL);
    let content = match lit {
        Some(from) => vergence_widgets::stack(vec![wash(from), content]).width(Length::FILL).height(Length::FILL),
        None => content,
    };
    panel(content)
        .color(t.page)
        .radius(0.0)
        .padding(Padding { top: top + BAR_H, bottom: 0.0, left: 0.0, right: 0.0 })
        .width(Length::FILL)
        .height(Length::FILL)
        .name("Start page")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trail(pages: usize) -> TrailInfo {
        TrailInfo {
            id: 1,
            name: "a trail".into(),
            pages: (0..pages).map(|i| (format!("https://example.org/{i}"), format!("page {i}"))).collect(),
            last: 0,
            branched: Vec::new(),
            updated: 0,
            closed: false,
        }
    }

    #[test]
    fn as_many_trails_as_fit_one_at_least_the_most_at_most() {
        // One page: 112 points and 10 between; five or more: 224 or 252.
        let short: Vec<TrailInfo> = (0..8).map(|_| trail(1)).collect();
        assert_eq!(trails_fitting(&short, 6, 2000.0), 6, "room for all: the most");
        assert_eq!(trails_fitting(&short, 6, 400.0), 3, "a short window: those that fit");
        assert_eq!(trails_fitting(&short, 6, 10.0), 1, "never none");
        assert_eq!(trails_fitting(&short[..2], 6, 2000.0), 2, "no more than there are");
        let long: Vec<TrailInfo> = (0..4).map(|_| trail(9)).collect();
        assert_eq!(trails_fitting(&long, 6, 600.0), 2, "taller cards, fewer");
        assert_eq!(trails_fitting(&[], 6, 600.0), 0);
    }
}
