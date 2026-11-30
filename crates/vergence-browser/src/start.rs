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
//! The hint and the arrow go once they have done their work (vergence_browser::Hints):
//! after a few uses of the address field, and a few openings of the shield.

use vergence_scene::{Color, Point};
use vergence_widgets::{Align, Element, Length, Padding, Theme, column, drawing, label, panel, row, space};

use crate::{BAR_H, Msg, TOOL};

/// From the window's left to the address field's start: the toolbar's
/// padding, Back, Forward and Reload (a group, 2 points apart), its spacing.
const FIELD_X: f32 = 10.0 + 3.0 * TOOL + 2.0 * 2.0 + 10.0;

/// From the window's right to the shield's middle: the toolbar's padding,
/// the throbber, the menu, the spacing between them, half the shield.
const SHIELD_FROM_RIGHT: f32 = 10.0 + TOOL + 10.0 + TOOL + 10.0 + TOOL / 2.0;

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
    let mut lines = vec![label("Privacy Report").weight(600)];
    if p.is_none() {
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
    if arrow {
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

/// The start page over the window, its top under the glass (`top`: the
/// bar's height; the toolbar's follows).
pub fn start_page(report: &Report, hints: vergence_browser::Hints, top: f32, t: &Theme) -> Element<Msg> {
    let content = column(vec![
        row(vec![
            if hints.search_hint() { search_hint(t) } else { space().width(Length::Fixed(0.0)) },
            space().width(Length::FILL),
            report_column(report, hints.shield_arrow(), t),
            space().width(Length::Fixed(10.0)),
        ])
        .width(Length::FILL),
        space().height(Length::FILL),
    ])
    .width(Length::FILL)
    .height(Length::FILL);
    panel(content)
        .color(t.page)
        .radius(0.0)
        .padding(Padding { top: top + BAR_H + 4.0, bottom: 0.0, left: 0.0, right: 0.0 })
        .width(Length::FILL)
        .height(Length::FILL)
        .name("Start page")
}
