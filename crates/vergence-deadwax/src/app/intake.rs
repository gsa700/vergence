//! The Intake page, as the Avalonia window lays it out.
//!
//! The cover fills the side column. The verdict, the steps into the library,
//! and the files sit on the right, and the buttons stay at the bottom.
//! Back cover, embedding the cover, and lyrics are not steps yet: each comes
//! in with its own work. A set that stays together has no "filed as its own
//! album" step.
//!
//! A normal build does not construct this page. The picture build does,
//! from `DEADWAX_SHOW`. Nothing here opens a drive, a folder, or a log.

use vergence_scene::Color;
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Span, Theme, button, column, drawing, label, panel, rich, row, space,
    stack,
};

use crate::disc::{self, Msg};

const MARK: f32 = 56.0;

/// One step of filing, and whether it came out right.
struct Step {
    name: &'static str,
    detail: &'static str,
    ok: bool,
}

pub(crate) struct Intake {
    verdict: &'static str,
    detail: &'static str,
    /// Every step came out right, so the mark is a check.
    all_good: bool,
    steps: Vec<Step>,
    folder: &'static str,
    /// The count line, then each file beside it. A name stays whole when the line wraps.
    summary: &'static str,
    files: &'static [&'static str],
}

/// The invented Harbor set, filed with the set kept together. Eight tracks,
/// each confirmed on one read. No cover was fetched.
pub(crate) fn done() -> Intake {
    let steps = vec![
        Step { name: "Read", detail: "8 tracks, each proven by AccurateRip on one read", ok: true },
        Step { name: "AccurateRip", detail: "8 of 8 accurate, 19\u{2013}44 matching rips", ok: true },
        Step { name: "Filed correctly", detail: "tags, file names and playlists check out", ok: true },
    ];
    Intake {
        verdict: "All 8 tracks accurately ripped",
        detail: "Every track's one read matched other people's rips in AccurateRip.",
        all_good: steps.iter().all(|step| step.ok),
        steps,
        folder: "~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)/",
        summary: "8 \u{00d7} FLAC, tagged, with MusicBrainz IDs",
        files: &[
            "Harbor - The Early Years (Disc 2 of 2).cue",
            "Harbor - The Early Years (Disc 2 of 2).log",
            "Harbor - The Early Years (Disc 2 of 2).m3u",
            "Harbor - The Early Years (Disc 2 of 2).toc",
        ],
    }
}

pub(crate) fn view(page: &Intake, t: &Theme) -> Element<Msg> {
    row(vec![side(t), main(page, t)]).width(Length::FILL).height(Length::FILL)
}

fn side(t: &Theme) -> Element<Msg> {
    let card = t.card;
    let cover = stack(vec![
        drawing(move |scene, _, rect, _| {
            scene.fill_rounded(rect, 4.0, card);
        })
        .width(Length::FILL)
        .height(Length::FILL)
        .name("Front cover")
        .value("No cover"),
        panel(label("No cover").dim().align(Align::Center).width(Length::FILL))
            .align(Align::Center)
            .width(Length::FILL)
            .height(Length::FILL),
    ])
    .width(Length::Fixed(disc::COVER))
    .height(Length::Fixed(disc::COVER));
    panel(cover)
        .color(t.sidebar)
        .padding(Padding::hv(disc::COLUMN_PAD_V, disc::COLUMN_PAD_H))
        .width(Length::Fixed(disc::COLUMN_W))
        .height(Length::FILL)
}

fn main(page: &Intake, t: &Theme) -> Element<Msg> {
    let steps: Vec<_> = page.steps.iter().map(|step| step_row(step, t)).collect();
    column(vec![
        verdict(page, t),
        column(vec![section("INTO THE LIBRARY"), card(t, column(steps).spacing(0.0).width(Length::FILL))])
            .spacing(12.0)
            .width(Length::FILL),
        column(vec![
            section("FILES"),
            card(
                t,
                column(vec![
                    label(page.folder).mono().size(13.0).wrap().width(Length::FILL),
                    // The wide gap is each name's own right margin. The row's
                    // spacing is also the gap between lines, so it stays small.
                    files(page).spacing(0.0).wrap().width(Length::FILL),
                ])
                .spacing(6.0)
                .padding(Padding::hv(16.0, 20.0))
                .width(Length::FILL),
            ),
        ])
        .spacing(12.0)
        .width(Length::FILL),
        space().height(Length::FILL),
        buttons(),
    ])
    .padding(Padding::hv(36.0, 40.0))
    .spacing(28.0)
    .width(Length::FILL)
    .height(Length::FILL)
}

fn verdict(page: &Intake, t: &Theme) -> Element<Msg> {
    let mark = if page.all_good { "\u{2713}" } else { "!" };
    let ink = if page.all_good { t.green } else { t.orange };
    let wash = Color { a: 48, ..ink };
    let spoken = format!("{}, {}", page.verdict, page.detail);
    let badge = stack(vec![
        drawing(move |scene, _, rect, _| {
            scene.fill_rounded(rect, rect.w.min(rect.h) / 2.0, wash);
        })
        .width(Length::FILL)
        .height(Length::FILL)
        .name(spoken),
        panel(label(mark).color(ink).weight(700).size(28.0))
            .align(Align::Center)
            .width(Length::FILL)
            .height(Length::FILL),
    ])
    .width(Length::Fixed(MARK))
    .height(Length::Fixed(MARK));
    let title = {
        let mut span = Span::new(page.verdict);
        span.weight = 700;
        rich(vec![span]).size(26.0).heading(1)
    };
    row(vec![
        badge,
        column(vec![title, label(page.detail).dim().size(14.0).wrap().width(Length::FILL)])
            .spacing(4.0)
            .width(Length::FILL),
    ])
    .spacing(20.0)
    .align(Align::Center)
    .width(Length::FILL)
}

fn step_row(step: &Step, t: &Theme) -> Element<Msg> {
    let mark = if step.ok { "\u{2713}" } else { "!" };
    let ink = if step.ok { t.green } else { t.orange };
    row(vec![
        label(mark).color(ink).weight(700).size(15.0).width(Length::Fixed(28.0)),
        label(step.name).weight(600).size(14.0).width(Length::Fixed(220.0)),
        label(step.detail).dim().size(14.0).wrap().width(Length::FILL),
    ])
    .align(Align::Center)
    .padding(Padding::hv(12.0, 20.0))
    .width(Length::FILL)
}

fn buttons() -> Element<Msg> {
    row(vec![
        space().width(Length::FILL),
        quiet("View log", Msg::ViewLog),
        quiet("Open folder", Msg::OpenFolder),
        button(label("Eject, next disc").size(14.0).weight(700))
            .padding(Padding::hv(12.0, 28.0))
            .look(ButtonLook::Accent)
            .on_press(Msg::NextDisc),
    ])
    .spacing(12.0)
    .width(Length::FILL)
    .align(Align::Center)
}

/// One name in the wrap: 24 points before the next name, 4 before the next line.
fn file_name(words: &str) -> Element<Msg> {
    panel(label(words).dim().mono().size(13.0)).padding(Padding { top: 0.0, right: 24.0, bottom: 4.0, left: 0.0 })
}

fn files(page: &Intake) -> Element<Msg> {
    let mut names = vec![file_name(page.summary)];
    names.extend(page.files.iter().copied().map(file_name));
    row(names)
}

fn section(words: &str) -> Element<Msg> {
    label(words).size(12.0).weight(600).dim()
}

fn card(t: &Theme, child: Element<Msg>) -> Element<Msg> {
    panel(child).color(t.card).radius(8.0).width(Length::FILL)
}

fn quiet(words: &str, message: Msg) -> Element<Msg> {
    button(label(words).size(14.0)).padding(Padding::hv(12.0, 20.0)).on_press(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_rip_names_the_verdict_and_leaves_out_what_is_not_built() {
        let page = done();
        assert!(page.all_good);
        assert_eq!(page.verdict, "All 8 tracks accurately ripped");
        assert!(page.detail.contains("one read matched"));
        let names: Vec<_> = page.steps.iter().map(|step| step.name).collect();
        assert_eq!(names, ["Read", "AccurateRip", "Filed correctly"]);
        assert!(page.files.iter().all(|name| !name.contains("back.jpg") && !name.contains("cover.jpg")));
        assert!(page.folder.ends_with('/'));
        let theme = Theme::from_desktop("", true, "[deadwax]");
        let _ = view(&page, &theme);
    }
}
