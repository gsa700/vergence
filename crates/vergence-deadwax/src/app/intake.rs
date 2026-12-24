//! The Intake page, as the Avalonia window lays it out.
//!
//! The cover fills the side column. The verdict, the steps into the library,
//! and the files sit on the right, and the buttons stay at the bottom.
//! The back cover and the lyrics are steps only when they were asked for. A set that stays together has no "filed as its own
//! album" step.
//!
//! The picture build fills it from `DEADWAX_SHOW`. A rip that finished
//! fills it from the folder it wrote. Nothing here opens a drive.

use std::sync::Arc;

use vergence_scene::{Color, Image};
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Span, Theme, button, column, drawing, label, panel, picture, rich,
    row, space, stack,
};

use crate::disc::{self, Msg};

const MARK: f32 = 56.0;

/// One step of filing, and whether it came out right.
struct Step {
    name: String,
    detail: String,
    ok: bool,
}

pub(crate) struct Intake {
    verdict: String,
    detail: String,
    /// Every step came out right, so the mark is a check.
    all_good: bool,
    steps: Vec<Step>,
    folder: String,
    /// The count line, then each file beside it. A name stays whole when the line wraps.
    summary: String,
    files: Vec<String>,
    /// Set when the log could not be opened. Absent on the picture page.
    trouble: Option<String>,
    /// The front cover the worker decoded. The picture page has none.
    cover: Option<Arc<Image>>,
}

/// The invented Harbor set, filed with the set kept together. Eight tracks,
/// each confirmed on one read. No cover was fetched.
#[cfg(any(test, feature = "show"))]
pub(crate) fn done() -> Intake {
    let steps = vec![
        Step { name: "Read".into(), detail: "8 tracks, each proven by AccurateRip on one read".into(), ok: true },
        Step { name: "AccurateRip".into(), detail: "8 of 8 accurate, 19\u{2013}44 matching rips".into(), ok: true },
        Step { name: "Filed correctly".into(), detail: "tags, file names and playlists check out".into(), ok: true },
    ];
    Intake {
        verdict: "All 8 tracks accurately ripped".into(),
        detail: "Every track's one read matched other people's rips in AccurateRip.".into(),
        all_good: steps.iter().all(|step| step.ok),
        steps,
        folder: "~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)/".into(),
        summary: "8 \u{00d7} FLAC, tagged, with MusicBrainz IDs".into(),
        files: vec![
            "Harbor - The Early Years (Disc 2 of 2).cue".into(),
            "Harbor - The Early Years (Disc 2 of 2).log".into(),
            "Harbor - The Early Years (Disc 2 of 2).m3u".into(),
            "Harbor - The Early Years (Disc 2 of 2).toc".into(),
        ],
        trouble: None,
        cover: None,
    }
}

/// What the rip wrote, counted the way the Intake page says it.
#[cfg(any(test, not(feature = "show")))]
pub(crate) struct Counts {
    pub all_ok: bool,
    pub tracks: usize,
    pub copy_ok: usize,
    pub accurate: usize,
    pub once: usize,
    pub min_conf: i32,
    pub max_conf: i32,
    pub issues: Vec<String>,
    /// The rip looked for a back cover.
    pub back_asked: bool,
    /// Why there is none, when the rip said.
    pub back_note: Option<String>,
    /// The tracks were put on the list to look up.
    pub lyrics_asked: bool,
}

/// The album a rip just wrote, in the Avalonia window's words. The picture's
/// verdict is built on its own.
#[cfg(not(any(test, feature = "show")))]
pub(crate) fn filed(
    folder: String,
    files: Vec<String>,
    summary: String,
    counts: Counts,
    cover: Option<Arc<Image>>,
) -> Intake {
    from_counts(folder, files, summary, counts, cover)
}

#[cfg(any(test, not(feature = "show")))]
fn from_counts(
    folder: String,
    files: Vec<String>,
    summary: String,
    counts: Counts,
    cover: Option<Arc<Image>>,
) -> Intake {
    let read = if !counts.all_ok {
        Step {
            name: "Read".into(),
            detail: format!("{} track(s) never read the same twice", counts.tracks.saturating_sub(counts.copy_ok)),
            ok: false,
        }
    } else if counts.once == counts.copy_ok {
        Step {
            name: "Read".into(),
            detail: format!("{} tracks, each proven by AccurateRip on one read", counts.tracks),
            ok: true,
        }
    } else if counts.once == 0 {
        Step { name: "Read".into(), detail: format!("{} tracks, every one read twice alike", counts.tracks), ok: true }
    } else {
        Step {
            name: "Read".into(),
            detail: format!(
                "{} proven by AccurateRip on one read, {} read twice alike",
                counts.once,
                counts.tracks.saturating_sub(counts.once)
            ),
            ok: true,
        }
    };
    let accurate = if counts.accurate == 0 {
        Step { name: "AccurateRip".into(), detail: "No match (the disc may not be in the database)".into(), ok: false }
    } else {
        Step {
            name: "AccurateRip".into(),
            detail: format!(
                "{} of {} accurate, {}",
                counts.accurate,
                counts.tracks,
                matching_rips(counts.min_conf, counts.max_conf)
            ),
            ok: counts.accurate == counts.tracks,
        }
    };
    let filed = match counts.issues.as_slice() {
        [] => {
            Step { name: "Filed correctly".into(), detail: "tags, file names and playlists check out".into(), ok: true }
        }
        [one] => Step { name: "Filed correctly".into(), detail: one.clone(), ok: false },
        [first, rest @ ..] => Step {
            name: "Filed correctly".into(),
            detail: format!("{first} (and {} more; see the engine log)", rest.len()),
            ok: false,
        },
    };
    let mut steps = vec![read, accurate, filed];
    // Decided before the cover: a disc read right with no cover anywhere is still all good.
    let all_good = steps.iter().all(|step| step.ok);
    let saved = files.iter().any(|name| name == "cover.jpg");
    steps.push(Step {
        name: "Front cover".into(),
        detail: if saved { "cover.jpg".into() } else { "No cover came for this album".into() },
        ok: saved,
    });
    if counts.back_asked {
        let saved = files.iter().any(|name| name == "back.jpg");
        steps.push(Step {
            name: "Back cover".into(),
            detail: match counts.back_note {
                _ if saved => "back.jpg".into(),
                Some(why) => why,
                None => "None came for this album".into(),
            },
            ok: saved,
        });
    }
    if counts.lyrics_asked {
        steps.push(Step {
            name: "Lyrics".into(),
            detail: format!("Looking up {} tracks on LRCLIB in the background", counts.tracks),
            ok: true,
        });
    }
    let verdict = if counts.all_ok {
        if counts.tracks > 0 && counts.accurate == counts.tracks {
            format!("All {} tracks accurately ripped", counts.tracks)
        } else {
            format!("All {} tracks ripped", counts.tracks)
        }
    } else {
        "Ripped, with problems".into()
    };
    let detail = if counts.all_ok {
        if counts.once == 0 {
            "Every track read twice with the same result.".into()
        } else if counts.once == counts.tracks {
            "Every track's one read matched other people's rips in AccurateRip.".into()
        } else {
            "Every track proven: its one read matched AccurateRip, or two reads agreed.".into()
        }
    } else {
        "Some tracks never read the same way twice. Clean the disc and rip it again.".into()
    };
    Intake { verdict, detail, all_good, steps, folder, summary, files, trouble: None, cover }
}

/// One number when every accurate track was confirmed by the same count.
#[cfg(any(test, not(feature = "show")))]
fn matching_rips(min_conf: i32, max_conf: i32) -> String {
    if min_conf == max_conf {
        format!("{min_conf} matching rips")
    } else {
        format!("{min_conf}\u{2013}{max_conf} matching rips")
    }
}

/// The file line under the folder. `flacs` is the count of audio files.
#[cfg(not(any(test, feature = "show")))]
pub(crate) fn file_summary(flacs: usize, described: bool) -> String {
    if described {
        format!("{flacs} \u{00d7} FLAC, tagged from your description")
    } else {
        format!("{flacs} \u{00d7} FLAC, tagged, with MusicBrainz IDs")
    }
}

#[cfg(not(any(test, feature = "show")))]
pub(crate) fn note_trouble(page: &mut Intake, words: impl Into<String>) {
    page.trouble = Some(words.into());
}

pub(crate) fn view(page: &Intake, t: &Theme) -> Element<Msg> {
    row(vec![side(page, t), main(page, t)]).width(Length::FILL).height(Length::FILL)
}

fn side(page: &Intake, t: &Theme) -> Element<Msg> {
    let card = t.card;
    let cover = if let Some(image) = &page.cover {
        picture(Arc::clone(image))
            .width(Length::Fixed(disc::COVER))
            .height(Length::Fixed(disc::COVER))
            .radius(4.0)
            .name("Front cover")
            .value("Cover")
    } else {
        stack(vec![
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
        .height(Length::Fixed(disc::COVER))
    };
    panel(cover)
        .color(t.sidebar)
        .padding(Padding::hv(disc::COLUMN_PAD_V, disc::COLUMN_PAD_H))
        .width(Length::Fixed(disc::COLUMN_W))
        .height(Length::FILL)
}

fn main(page: &Intake, t: &Theme) -> Element<Msg> {
    let steps: Vec<_> = page.steps.iter().map(|step| step_row(step, t)).collect();
    let mut kids = vec![
        verdict(page, t),
        column(vec![section("INTO THE LIBRARY"), card(t, column(steps).spacing(0.0).width(Length::FILL))])
            .spacing(12.0)
            .width(Length::FILL),
        column(vec![
            section("FILES"),
            card(
                t,
                column(vec![
                    label(&page.folder).mono().size(13.0).wrap().width(Length::FILL),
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
    ];
    if let Some(words) = &page.trouble {
        kids.push(label(words).color(t.red).wrap().width(Length::FILL));
    }
    kids.push(buttons());
    column(kids).padding(Padding::hv(36.0, 40.0)).spacing(28.0).width(Length::FILL).height(Length::FILL)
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
        let mut span = Span::new(page.verdict.clone());
        span.weight = 700;
        rich(vec![span]).size(26.0).heading(1)
    };
    row(vec![
        badge,
        column(vec![title, label(&page.detail).dim().size(14.0).wrap().width(Length::FILL)])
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
        label(&step.name).weight(600).size(14.0).width(Length::Fixed(220.0)),
        label(&step.detail).dim().size(14.0).wrap().width(Length::FILL),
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
    let mut names = vec![file_name(&page.summary)];
    names.extend(page.files.iter().map(|name| file_name(name)));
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
        let names: Vec<_> = page.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names, ["Read", "AccurateRip", "Filed correctly"]);
        assert!(page.trouble.is_none());
        assert!(page.files.iter().all(|name| !name.contains("back.jpg") && !name.contains("cover.jpg")));
        assert!(page.folder.ends_with('/'));
        let theme = Theme::from_desktop("", true, "[deadwax]");
        let _ = view(&page, &theme);
    }

    fn counts(all_ok: bool, tracks: usize, copy_ok: usize, accurate: usize, once: usize) -> Counts {
        Counts {
            all_ok,
            tracks,
            copy_ok,
            accurate,
            once,
            min_conf: 19,
            max_conf: 44,
            issues: Vec::new(),
            back_asked: false,
            back_note: None,
            lyrics_asked: false,
        }
    }

    #[test]
    fn a_disc_read_twice_alike_and_missing_from_accuraterip_is_not_all_good() {
        let page = from_counts("folder".into(), Vec::new(), String::new(), counts(true, 4, 4, 0, 0), None);
        assert_eq!(page.verdict, "All 4 tracks ripped");
        assert_eq!(page.detail, "Every track read twice with the same result.");
        assert_ne!(page.verdict, page.detail);
        assert!(!page.all_good);
        assert_eq!(page.steps[1].detail, "No match (the disc may not be in the database)");
        assert!(!page.steps[1].ok);
        assert!(page.steps[0].ok && page.steps[2].ok);
    }

    #[test]
    fn problems_and_several_filing_issues_are_named() {
        let mut bad = counts(false, 3, 1, 1, 1);
        bad.issues = vec!["no TITLE".into(), "no DATE".into(), "no ARTIST".into()];
        let page = from_counts("folder".into(), Vec::new(), String::new(), bad, None);
        assert_eq!(page.verdict, "Ripped, with problems");
        assert!(page.detail.contains("Clean the disc"));
        assert!(page.steps[2].detail.contains("and 2 more"));
        assert!(!page.all_good);

        let page = from_counts("folder".into(), Vec::new(), String::new(), counts(true, 8, 8, 8, 8), None);
        assert_eq!(page.verdict, "All 8 tracks accurately ripped");
        assert!(page.detail.contains("one read matched"));
        assert!(page.all_good);
        assert!(page.steps[1].detail.contains("19\u{2013}44"));

        assert_eq!(page.steps[3].detail, "No cover came for this album");
        assert!(!page.steps[3].ok);
        let page = from_counts("f".into(), vec!["cover.jpg".into()], String::new(), counts(true, 8, 8, 8, 8), None);
        assert!(page.steps[3].ok);
        assert_eq!(page.steps.len(), 4);

        let mut asked = counts(true, 8, 8, 8, 8);
        asked.back_asked = true;
        let page = from_counts("f".into(), vec!["back.jpg".into()], String::new(), asked, None);
        assert_eq!(page.steps[4].name, "Back cover");
        assert!(page.steps[4].ok && page.all_good);
        let mut asked = counts(true, 8, 8, 8, 8);
        asked.back_asked = true;
        asked.back_note = Some("MusicBrainz was busy.".into());
        let page = from_counts("f".into(), Vec::new(), String::new(), asked, None);
        assert!(!page.steps[4].ok && page.all_good);
        assert_eq!(page.steps[4].detail, "MusicBrainz was busy.");

        let mut asked = counts(true, 8, 8, 8, 8);
        asked.lyrics_asked = true;
        let page = from_counts("f".into(), Vec::new(), String::new(), asked, None);
        assert_eq!(page.steps[4].name, "Lyrics");
        assert!(page.steps[4].detail.starts_with("Looking up 8 tracks"));

        let mut same = counts(true, 12, 12, 12, 12);
        same.min_conf = 200;
        same.max_conf = 200;
        let page = from_counts("folder".into(), Vec::new(), String::new(), same, None);
        assert_eq!(page.steps[1].detail, "12 of 12 accurate, 200 matching rips");
        assert!(!page.steps[1].detail.contains('\u{2013}'));
    }
}
