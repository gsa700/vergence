//! The Rip page, as the Avalonia window lays it out.
//!
//! The header is padded 40 across and 28 down, and its cover is 112. The
//! table's rows are 48 high; extra width goes to the title. The disc map
//! keeps its own colors, and the bars use the accent. One drawing stands
//! for the map, named in words, so the cells are not a hundred nodes.
//!
//! The picture build fills the page from `DEADWAX_SHOW`. A rip the window
//! is running fills it from the worker. Nothing here opens a drive.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vergence_scene::{Color, Image, Rect};
use vergence_widgets::motion::{Tween, mix};
use vergence_widgets::{
    Align, Element, Length, Padding, Span, Theme, button, column, drawing, label, panel, picture, rich, row, rule,
    scroll, space, stack,
};

use crate::disc::Msg;

/// The header's cover, and the padding around the header (28 down, 40 across).
const COVER: f32 = 112.0;
const HEADER_PAD: Padding = Padding::hv(28.0, 40.0);
pub(crate) const ROW_H: f32 = 48.0;

/// The table's columns, after the title which takes what remains.
const COL_NUM: f32 = 44.0;
const COL_LEN: f32 = 80.0;
const COL_CRC: f32 = 110.0;
const COL_SPEED: f32 = 84.0;
const COL_AR: f32 = 300.0;
const HEAD_SPEED: f32 = 42.0;
const ROW_PAD: Padding = Padding { top: 0.0, right: 32.0, bottom: 0.0, left: 16.0 };

/// Cells across one row of the disc map. A cell is 150 sectors, about two
/// seconds, and the row wraps. How many cells there are comes from the lead-out.
const MAP_COLS: usize = 120;
/// Used by the live map. The picture's cells are drawn by hand.
#[cfg_attr(all(feature = "show", not(test)), allow(dead_code))]
const SECTORS_PER_CELL: i32 = 150;
const MAP_CELL: f32 = 10.0;
const MAP_PITCH: f32 = 12.0;

const LOG_BUTTON: &str = "Show engine log";
const LOG_HIDE: &str = "Hide engine log";
const STOP: &str = "Stop";
/// Said once, after the person confirms, while the read already sent finishes.
pub(crate) const STOPPING: &str = "Stopping after this read...";

/// How a two-second cell of the disc was read. The order is the order a
/// cell goes through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Unread,
    Reading,
    Again,
    Confirmed,
    Twice,
    Recovered,
    Failed,
}

#[derive(Debug)]
pub(crate) struct Track {
    number: u32,
    title: String,
    length: String,
    crc1: String,
    crc2: String,
    speed: String,
    /// The track in hand, and how far this pass is.
    progress: Option<f32>,
    status: String,
    detail: String,
    /// Its reads agreed, or AccurateRip knows its one read.
    proven: bool,
    /// The worker called it accurate.
    #[cfg_attr(any(test, feature = "show"), allow(dead_code))]
    accurate: bool,
    active: bool,
}

impl Track {
    fn finished(&self) -> bool {
        !self.active && !self.crc1.is_empty()
    }
}

#[derive(Debug)]
pub(crate) struct Rip {
    pub title: String,
    pub line: String,
    /// 0 to 1, the whole disc.
    pub overall: f32,
    pub now: String,
    pub speed: String,
    pub elapsed: String,
    pub tracks: Vec<Track>,
    cells: Vec<Cell>,
    pub log: Vec<String>,
    pub show_log: bool,
    /// The log was opened for trouble. Closed by hand after that, it stays closed.
    #[cfg_attr(all(feature = "show", not(test)), allow(dead_code))]
    trouble_shown: bool,
    /// The person confirmed a stop. The read already sent is left to finish.
    pub stopping: bool,
    /// The front cover, once the worker has decoded it.
    cover: Option<Arc<Image>>,
    /// Where the lead-out starts. The picture's map is drawn by hand and
    /// leaves this, and `spans`, empty.
    #[cfg_attr(all(feature = "show", not(test)), allow(dead_code))]
    leadout: i32,
    #[cfg_attr(all(feature = "show", not(test)), allow(dead_code))]
    spans: Vec<MapSpan>,
    /// The last change of track, while it is shown and after.
    turn: Option<Turn>,
    /// The map as it was when the last track finished, fading into the map now.
    fade: Option<(Tween, Vec<Cell>)>,
    /// Tracks finished when the page was last brought up to date.
    #[cfg_attr(all(feature = "show", not(test)), allow(dead_code))]
    done_seen: usize,
}

/// How long a change of track takes to show.
const TURN_MS: u64 = 320;

/// The page going from one track to the next. The mark moves down a row while
/// the list moves up one, on one clock, so the mark holds still on the screen
/// and the rows are seen to pass under it. Done in one frame, the words
/// seemed to be swapped in place.
#[derive(Debug, Clone, Copy)]
struct Turn {
    tween: Tween,
    /// The marked row, from and to.
    rows: (f32, f32),
    /// Where the list sits, from and to. None leaves it alone.
    list: Option<(f32, f32)>,
}

/// One audio track on the map: its number and the sectors it occupies,
/// the end exclusive. The picture's map does not use it.
#[derive(Debug)]
#[cfg_attr(all(feature = "show", not(test)), allow(dead_code))]
struct MapSpan {
    number: u32,
    start: i32,
    end: i32,
}

impl Rip {
    pub(crate) fn log_button(&self) -> &'static str {
        if self.show_log { LOG_HIDE } else { LOG_BUTTON }
    }

    pub(crate) fn toggle_log(&mut self) {
        self.show_log = !self.show_log;
    }

    pub(crate) fn active_index(&self) -> Option<usize> {
        self.tracks.iter().position(|track| track.active)
    }

    /// Marks row `index`, and moves the list if `list` says where from and to.
    /// `at_once` is for reduced motion, and for the first track.
    pub(crate) fn turn_to(&mut self, index: usize, list: Option<(f32, f32)>, at_once: bool) {
        let to = index as f32;
        let from = self.marked_row(Instant::now()).unwrap_or(to);
        self.turn = Some(Turn { tween: Tween::new(TURN_MS, at_once), rows: (from, to), list });
    }

    /// The marked row, between two while the mark moves. It stays on a
    /// finished track until the next one starts.
    pub(crate) fn marked_row(&self, now: Instant) -> Option<f32> {
        match &self.turn {
            Some(turn) => Some(mix(turn.rows.0, turn.rows.1, turn.tween.in_out(now))),
            None => self.active_index().map(|index| index as f32),
        }
    }

    /// Where the moving list belongs now. The last place is given once.
    pub(crate) fn list_place(&mut self, now: Instant) -> Option<f32> {
        let turn = self.turn.as_mut()?;
        let (from, to) = turn.list?;
        if !turn.tween.running(now) {
            turn.list = None;
        }
        Some(mix(from, to, turn.tween.in_out(now)))
    }

    /// Whether a change of track is still being shown, and a moment past its
    /// end, so the last frame drawn is the settled one.
    pub(crate) fn moving(&self) -> bool {
        let busy = |tween: &Tween| tween.start.elapsed() < tween.duration + Duration::from_millis(60);
        self.turn.as_ref().is_some_and(|turn| busy(&turn.tween)) || self.fade.as_ref().is_some_and(|(t, _)| busy(t))
    }

    /// Ends the motion now, as its last frame would.
    #[cfg(test)]
    pub(crate) fn settle(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.tween.duration = Duration::ZERO;
        }
    }

    pub(crate) fn map_spoken(&self) -> String {
        map_spoken(&self.cells)
    }

    /// How far to scroll the track list so the row in hand stays on screen,
    /// with the finished row above it and up to three after it when they fit.
    /// `at` is where the list sits now. None when those rows are already in view.
    pub(crate) fn follow_offset(&self, view: f32, at: f32) -> Option<f32> {
        if view < 1.0 {
            return None;
        }
        let index = self.tracks.iter().position(|track| track.active)?;
        let h = ROW_H;
        let n = self.tracks.len();
        let top = index as f32 * h;
        let ahead = (n - 1).saturating_sub(index).min(3);
        let want_top = (top - h).max(0.0);
        let want_bottom = top + h * (1 + ahead) as f32;
        if want_top >= at && want_bottom <= at + view {
            return None;
        }
        let offset = if want_bottom - view <= want_top {
            at.clamp(want_bottom - view, want_top)
        } else {
            (want_bottom - view).min(top)
        };
        let max = (n as f32 * h - view).max(0.0);
        let offset = offset.clamp(0.0, max);
        ((offset - at).abs() > 0.5).then_some(offset)
    }
}

/// A rip of the invented Harbor set, on the second read of track 7. The
/// tracks before it were confirmed; the last has not been read.
#[cfg(any(test, feature = "show"))]
pub(crate) fn reread() -> Rip {
    let done = |number: u32, title: &str, length: &str, crc: &str, speed: &str, n: u32| Track {
        number,
        title: title.into(),
        length: length.into(),
        crc1: crc.into(),
        crc2: "—".into(),
        speed: speed.into(),
        progress: None,
        status: "✓ Accurate".into(),
        detail: format!("{n} matching rips · one read"),
        proven: true,
        accurate: true,
        active: false,
    };
    let tracks = vec![
        done(1, "Opening", "3:40", "A4C1E290", "8.1×", 40),
        done(2, "North Wind", "4:12", "B81D4402", "7.4×", 36),
        done(3, "Harbor Light", "5:01", "C30A19BE", "7.9×", 28),
        done(4, "Low Tide", "3:55", "D55280C1", "8.6×", 44),
        done(5, "The Channel", "6:10", "E0B74D33", "8.0×", 19),
        done(6, "Pilot", "4:44", "F19C2280", "9.2×", 33),
        Track {
            number: 7,
            title: "Breakwater".into(),
            length: "5:28".into(),
            crc1: String::new(),
            crc2: String::new(),
            speed: "4.2×".into(),
            progress: Some(0.42),
            status: String::new(),
            detail: "reading again".into(),
            proven: false,
            accurate: false,
            active: true,
        },
        Track {
            number: 8,
            title: "Home".into(),
            length: "8:02".into(),
            crc1: String::new(),
            crc2: String::new(),
            speed: String::new(),
            progress: None,
            status: "Waiting".into(),
            detail: String::new(),
            proven: false,
            accurate: false,
            active: false,
        },
    ];
    // About two seconds a cell, from each track's length. Track 7 is the
    // re-read: a stretch read again, then sectors recovered, then the part
    // of that track still on its first read. Track 8 has not started.
    let mut cells = Vec::new();
    let lengths = [220usize, 252, 301, 235, 370, 284, 328, 482];
    for (i, seconds) in lengths.iter().enumerate() {
        let n = seconds / 2;
        let kind = if i < 6 { Cell::Confirmed } else { Cell::Unread };
        cells.extend(std::iter::repeat_n(kind, n));
    }
    let start = cells.len() - 482 / 2 - 328 / 2;
    for cell in cells.iter_mut().skip(start).take(50) {
        *cell = Cell::Again;
    }
    for cell in cells.iter_mut().skip(start + 50).take(18) {
        *cell = Cell::Recovered;
    }
    for cell in cells.iter_mut().skip(start + 68).take(328 / 2 - 68) {
        *cell = Cell::Reading;
    }
    Rip {
        title: "The Early Years (Disc 2 of 2)".into(),
        line: "Harbor · 2019".into(),
        overall: 0.78,
        now: "Track 7 of 8 · reading again, to confirm it".into(),
        speed: "4.2×".into(),
        elapsed: "6:18".into(),
        tracks,
        cells,
        log: vec![
            "Track 1, Opening: AccurateRip confirmed it, 40 matching rips".into(),
            "Track 2, North Wind: AccurateRip confirmed it, 36 matching rips".into(),
            "Track 6, Pilot: AccurateRip confirmed it, 33 matching rips".into(),
            "Track 7, Breakwater: reading again, to confirm it".into(),
        ],
        show_log: false,
        trouble_shown: false,
        stopping: false,
        cover: None,
        leadout: 0,
        spans: Vec::new(),
        turn: None,
        fade: None,
        done_seen: 0,
    }
}

fn cover_face(image: Option<&Arc<Image>>, side: f32, t: &Theme) -> Element<Msg> {
    let card = t.card;
    if let Some(image) = image {
        picture(image.clone())
            .width(Length::Fixed(side))
            .height(Length::Fixed(side))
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
        .width(Length::Fixed(side))
        .height(Length::Fixed(side))
    }
}

pub(crate) fn view(rip: &Rip, t: &Theme, content_w: f32) -> Element<Msg> {
    column(vec![header(rip, t), tracks(rip, t, content_w), surface(rip, t), foot(rip, t)])
        .spacing(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
}

fn header(rip: &Rip, t: &Theme) -> Element<Msg> {
    let cover = cover_face(rip.cover.as_ref(), COVER, t);
    let title = {
        let mut span = Span::new(rip.title.clone());
        span.weight = 700;
        rich(vec![span]).size(24.0).heading(1)
    };
    let mut lines = vec![
        column(vec![title, label(&rip.line).dim().size(14.0)]).spacing(2.0).width(Length::FILL),
        bar(t.accent, t.line, rip.overall, 10.0, "Whole disc"),
        row(vec![
            label(&rip.now).size(13.0).weight(600),
            // As wide as any speed, so the time beside it holds still.
            label(&rip.speed).dim().mono().size(13.0).width(Length::Fixed(HEAD_SPEED)),
            label(&rip.elapsed).dim().mono().size(13.0),
        ])
        .spacing(28.0)
        .align(Align::Center),
    ];
    if rip.stopping {
        lines.push(label(STOPPING).color(t.red).size(13.0).wrap().width(Length::FILL));
    }
    let words = column(lines).spacing(10.0).width(Length::FILL);
    panel(row(vec![cover, words]).spacing(24.0).align(Align::Center).width(Length::FILL))
        .color(t.sidebar)
        .padding(HEADER_PAD)
        .width(Length::FILL)
}

fn tracks(rip: &Rip, t: &Theme, content_w: f32) -> Element<Msg> {
    // The headers stay. The rows scroll, and the bar sits in their right
    // padding: a fixed width is not narrowed for the gutter.
    let inner = (content_w - 80.0).max(0.0);
    let rows: Vec<_> = rip.tracks.iter().map(|track| track_row(track, t)).collect();
    // One mark under all the rows, not a ground on one of them: it moves
    // between rows. See [`Turn`].
    let mark = rip.marked_row(Instant::now());
    let color = t.hover;
    let height = rip.tracks.len() as f32 * ROW_H;
    let ground = drawing(move |scene, _, rect, _| {
        if let Some(row) = mark {
            scene.fill(Rect::new(rect.x, rect.y + row * ROW_H, rect.w, ROW_H), color);
        }
    })
    .width(Length::FILL)
    .height(Length::FILL);
    let list = stack(vec![ground, column(rows).spacing(0.0).width(Length::FILL)])
        .width(Length::Fixed(inner))
        .height(Length::Fixed(height));
    column(vec![
        headings(),
        rule().width(Length::FILL),
        scroll(list).width(Length::FILL).height(Length::FILL).name("Tracks"),
    ])
    .padding(Padding { top: 24.0, right: 40.0, bottom: 20.0, left: 40.0 })
    .width(Length::FILL)
    .height(Length::FILL)
}

fn headings() -> Element<Msg> {
    let h = |words: &str, width| label(words).size(12.0).weight(600).dim().width(width);
    row(vec![
        h("#", Length::Fixed(COL_NUM)),
        h("TITLE", Length::FILL),
        h("LENGTH", Length::Fixed(COL_LEN)),
        h("READ 1 CRC", Length::Fixed(COL_CRC)),
        h("READ 2 CRC", Length::Fixed(COL_CRC)),
        h("SPEED", Length::Fixed(COL_SPEED)),
        h("ACCURATERIP", Length::Fixed(COL_AR)),
    ])
    .padding(Padding { top: 0.0, right: 32.0, bottom: 10.0, left: 16.0 })
    .width(Length::FILL)
    .align(Align::Center)
}

fn track_row(track: &Track, t: &Theme) -> Element<Msg> {
    let ink = if track.active || track.finished() { t.text } else { t.dim };
    let cells = vec![
        label(format!("{:02}", track.number)).mono().dim().size(14.0).width(Length::Fixed(COL_NUM)),
        label(&track.title).size(14.0).weight(500).color(ink).elide().width(Length::FILL),
        label(&track.length).mono().size(14.0).color(ink).width(Length::Fixed(COL_LEN)),
        label(&track.crc1).mono().size(13.0).width(Length::Fixed(COL_CRC)),
        label(&track.crc2).mono().size(13.0).width(Length::Fixed(COL_CRC)),
        label(&track.speed).mono().size(13.0).width(Length::Fixed(COL_SPEED)),
        proof(track, t),
    ];
    let row = row(cells).padding(ROW_PAD).width(Length::FILL).height(Length::Fixed(ROW_H)).align(Align::Center);
    // The row's name is this drawing: a panel is not in the meaning tree.
    let rule_color = t.line;
    let name = spoken(track);
    stack(vec![
        drawing(move |scene, _, rect, _| {
            let line = Rect::new(rect.x, rect.y + rect.h - 1.0, rect.w, 1.0);
            scene.fill(line, rule_color);
        })
        .width(Length::FILL)
        .height(Length::FILL)
        .name(name),
        row,
    ])
    .width(Length::FILL)
    .height(Length::Fixed(ROW_H))
}

fn proof(track: &Track, t: &Theme) -> Element<Msg> {
    let mut kids = Vec::new();
    // The track in hand has its bar from the start, empty, so the words beside
    // it do not move when the drive first reports.
    if let Some(fraction) = track.progress.or(track.active.then_some(0.0)) {
        kids.push(bar(t.accent, t.line, fraction, 6.0, &format!("Track {}", track.number)).width(Length::Fixed(110.0)));
    }
    if !track.status.is_empty() {
        let mut status = label(&track.status).size(14.0).weight(600);
        if track.proven {
            status = status.color(t.green);
        } else if track.finished() {
            status = status.color(t.red);
        } else {
            status = status.dim();
        }
        kids.push(status);
    }
    if !track.detail.is_empty() {
        kids.push(label(&track.detail).dim().size(13.0));
    }
    row(kids).spacing(8.0).align(Align::Center).width(Length::Fixed(COL_AR))
}

fn surface(rip: &Rip, t: &Theme) -> Element<Msg> {
    column(vec![
        row(vec![
            label("DISC SURFACE").size(12.0).weight(600).dim(),
            label("Each cell is about two seconds of audio. Re-reads show as they happen.").dim().size(13.0),
        ])
        .spacing(12.0)
        .align(Align::Center),
        map(rip, t),
        legend(t).wrap(),
    ])
    .spacing(10.0)
    .padding(Padding { top: 0.0, right: 40.0, bottom: 20.0, left: 40.0 })
    .width(Length::FILL)
}

fn map(rip: &Rip, t: &Theme) -> Element<Msg> {
    let mut colors: Vec<Color> = rip.cells.iter().map(|cell| cell_color(*cell, t)).collect();
    if let Some((tween, before)) = &rip.fade
        && !t.reduced_motion
        && tween.running(Instant::now())
    {
        let p = tween.in_out(Instant::now());
        for (color, was) in colors.iter_mut().zip(before) {
            *color = between(cell_color(*was, t), *color, p);
        }
    }
    let spoken = rip.map_spoken();
    let rows = colors.len().div_ceil(MAP_COLS).max(1);
    let height = rows as f32 * MAP_PITCH;
    drawing(move |scene, _, rect, _| {
        let slot = if rect.w > 0.0 { rect.w / MAP_COLS as f32 } else { MAP_PITCH };
        for (i, color) in colors.iter().enumerate() {
            let col = (i % MAP_COLS) as f32;
            let row_i = (i / MAP_COLS) as f32;
            let r =
                Rect::new(rect.x + col * slot + 1.0, rect.y + row_i * MAP_PITCH + 1.0, (slot - 2.0).max(1.0), MAP_CELL);
            scene.fill_rounded(r, 1.5, *color);
        }
    })
    .width(Length::FILL)
    .height(Length::Fixed(height))
    .name("Disc surface")
    .value(spoken)
}

fn legend(t: &Theme) -> Element<Msg> {
    let one = |cell: Cell, words: &str| {
        row(vec![
            panel(space())
                .width(Length::Fixed(10.0))
                .height(Length::Fixed(10.0))
                .radius(2.0)
                .color(cell_color(cell, t)),
            label(words).dim().size(12.0),
        ])
        .spacing(6.0)
        .align(Align::Center)
    };
    row(vec![
        one(Cell::Unread, "Not read yet"),
        one(Cell::Reading, "Reading"),
        one(Cell::Again, "Reading again"),
        one(Cell::Confirmed, "Confirmed by AccurateRip"),
        one(Cell::Twice, "Read twice alike"),
        one(Cell::Recovered, "Re-read, recovered"),
        one(Cell::Failed, "Could not read"),
    ])
    .spacing(20.0)
    .align(Align::Center)
    .width(Length::FILL)
}

/// The log button, Stop at the far side, and the log when it is open. The
/// log's height is fixed, so opening it shortens the track list and does
/// not move the rows' headings.
fn foot(rip: &Rip, t: &Theme) -> Element<Msg> {
    let mut kids = vec![log_row(rip)];
    if rip.show_log {
        kids.push(log_card(rip, t));
    }
    column(kids).spacing(8.0).padding(Padding { top: 0.0, right: 40.0, bottom: 20.0, left: 40.0 }).width(Length::FILL)
}

fn log_row(rip: &Rip) -> Element<Msg> {
    row(vec![quiet(rip.log_button(), Msg::ToggleLog), space().width(Length::FILL), quiet(STOP, Msg::AskStop)])
        .width(Length::FILL)
        .align(Align::Center)
}

fn log_card(rip: &Rip, t: &Theme) -> Element<Msg> {
    let lines =
        column(rip.log.iter().map(|line| label(line).dim().mono().size(12.0).wrap().width(Length::FILL)).collect())
            .spacing(2.0)
            .width(Length::FILL);
    let height = log_height(rip.cells.len().div_ceil(MAP_COLS));
    panel(scroll(lines).width(Length::FILL).height(Length::Fixed(height)).name("Engine log"))
        .color(t.card)
        .radius(8.0)
        .padding(Padding::hv(12.0, 16.0))
        .width(Length::FILL)
}

/// Ten lines of log, and fewer under a tall map, down to five: the map and
/// the log together must leave the track list two rows at the opening size.
fn log_height(map_rows: usize) -> f32 {
    (160.0 - map_rows.saturating_sub(9) as f32 * MAP_PITCH).max(80.0)
}

fn quiet(words: &str, message: Msg) -> Element<Msg> {
    button(label(words).size(13.0)).height(Length::Fixed(34.0)).padding(Padding::hv(0.0, 14.0)).on_press(message)
}

/// A bar in the accent. The words go with it: the name is what it measures.
fn bar(accent: Color, track: Color, fraction: f32, height: f32, name: &str) -> Element<Msg> {
    let fraction = fraction.clamp(0.0, 1.0);
    let name = name.to_string();
    drawing(move |scene, _, rect, _| {
        scene.fill_rounded(rect, height / 2.0, track);
        if fraction > 0.0 {
            let mut filled = rect;
            filled.w = (rect.w * fraction).max(height);
            filled.w = filled.w.min(rect.w);
            scene.fill_rounded(filled, height / 2.0, accent);
        }
    })
    .height(Length::Fixed(height))
    .width(Length::FILL)
    .name(name)
}

fn spoken(track: &Track) -> String {
    let status = track.status.trim_start_matches('✓').trim();
    let mut parts = vec![format!("track {}", track.number), track.title.clone(), track.length.clone()];
    if !status.is_empty() {
        parts.push(status.into());
    }
    if !track.detail.is_empty() {
        parts.push(track.detail.clone());
    }
    if !track.crc1.is_empty() {
        parts.push(format!("read 1 CRC {}", track.crc1));
    }
    if !track.crc2.is_empty() && track.crc2 != "—" {
        parts.push(format!("read 2 CRC {}", track.crc2));
    }
    parts.join(", ")
}

fn map_spoken(cells: &[Cell]) -> String {
    if cells.is_empty() {
        return "Disc surface".into();
    }
    let mut parts = vec![format!("Disc surface, {} cells", cells.len())];
    for (kind, words) in [
        (Cell::Unread, "not read yet"),
        (Cell::Reading, "reading"),
        (Cell::Again, "reading again"),
        (Cell::Confirmed, "confirmed by AccurateRip"),
        (Cell::Twice, "read twice alike"),
        (Cell::Recovered, "re-read and recovered"),
        (Cell::Failed, "could not read"),
    ] {
        let n = cells.iter().filter(|cell| **cell == kind).count();
        if n > 0 {
            parts.push(format!("{n} {words}"));
        }
    }
    parts.join(", ")
}

/// Reading again is lighter than the Avalonia olive, so it separates from
/// confirmed green at this size. The rest keep that window's colors, and
/// the three that follow the desktop (unread, recovered, could not read)
/// use its line, warning and failure so light and dark both carry them.
fn cell_color(cell: Cell, t: &Theme) -> Color {
    match cell {
        Cell::Unread => t.line,
        Cell::Reading => Color::rgb(138, 106, 30),
        Cell::Again => Color::rgb(198, 211, 106),
        Cell::Confirmed => t.green,
        Cell::Twice => Color::rgb(43, 127, 140),
        Cell::Recovered => t.orange,
        Cell::Failed => t.red,
    }
}

/// A color `t` of the way from one to another.
fn between(from: Color, to: Color, t: f32) -> Color {
    let part = |a: u8, b: u8| mix(f32::from(a), f32::from(b), t).round() as u8;
    Color { r: part(from.r, to.r), g: part(from.g, to.g), b: part(from.b, to.b), a: part(from.a, to.a) }
}

/// A rip the window is running. The picture's page is built separately.
#[cfg(any(test, not(feature = "show")))]
impl Rip {
    /// `toc` sizes the map: one cell per 150 sectors of the lead-out, and
    /// each track occupies the cells its own sectors fall in.
    pub(crate) fn begin(
        title: String,
        line: String,
        tracks: Vec<(u32, String, String)>,
        toc: &vergence_deadwax::toc::Toc,
    ) -> Rip {
        let spans = toc
            .tracks()
            .iter()
            .filter(|track| track.is_audio)
            .map(|track| MapSpan {
                number: track.number as u32,
                start: track.start_lsn,
                end: toc.end_lsn(track.number).unwrap_or(track.start_lsn),
            })
            .collect();
        Rip {
            title,
            line,
            overall: 0.0,
            now: "Starting".into(),
            speed: String::new(),
            elapsed: String::new(),
            tracks: tracks
                .into_iter()
                .map(|(number, title, length)| Track {
                    number,
                    title,
                    length,
                    crc1: String::new(),
                    crc2: String::new(),
                    speed: String::new(),
                    progress: None,
                    status: "Waiting".into(),
                    detail: String::new(),
                    proven: false,
                    accurate: false,
                    active: false,
                })
                .collect(),
            cells: vec![Cell::Unread; cell_count(toc.leadout_lsn())],
            log: Vec::new(),
            show_log: false,
            trouble_shown: false,
            stopping: false,
            cover: None,
            leadout: toc.leadout_lsn(),
            spans,
            turn: None,
            fade: None,
            done_seen: 0,
        }
    }

    /// How many tracks the worker called accurate.
    #[cfg(not(test))]
    #[allow(dead_code)]
    pub(crate) fn confirmed(&self) -> usize {
        self.tracks.iter().filter(|track| track.accurate).count()
    }

    /// Copies the worker's news onto the page. A track is called accurate
    /// only when the worker said it was.
    pub(crate) fn show(&mut self, state: &super::run::State) {
        self.log.clone_from(&state.log);
        self.stopping = state.stopping;
        if state.trouble && !self.trouble_shown {
            self.trouble_shown = true;
            self.show_log = true;
        }
        // A finished track's own line is for the log. Up here it would flash
        // by between two tracks.
        let finished = state.track().is_some_and(|number| state.done.iter().any(|done| done.number as u32 == number));
        if !state.current.is_empty() && !finished {
            self.now = state.current.clone();
        }
        for track in &mut self.tracks {
            track.active = false;
        }
        for done in &state.done {
            let Some(row) = self.tracks.iter_mut().find(|track| track.number == done.number as u32) else {
                continue;
            };
            let once = done.copy_ok && done.passes == 1;
            row.accurate = done.accurate;
            row.proven = done.copy_ok;
            row.progress = None;
            row.crc1 = format!("{:08X}", done.crc);
            // Read once: there is no second sum to show.
            row.crc2 = if once { "—".into() } else { row.crc1.clone() };
            (row.status, row.detail) = if !done.copy_ok {
                ("Never read alike".into(), format!("{} passes", done.passes))
            } else if done.accurate {
                ("✓ Accurate".into(), format!("{} matching rips", done.confidence))
            } else {
                ("Copy OK".into(), "no AccurateRip match".into())
            };
            if once {
                row.detail.push_str(" · one read");
            } else if done.copy_ok && done.passes > 2 {
                row.detail.push_str(&format!(" · {} passes", done.passes));
            }
        }
        let reading = state.track();
        let mut active = false;
        if let Some(number) = reading
            && !state.done.iter().any(|done| done.number as u32 == number)
            && let Some(row) = self.tracks.iter_mut().find(|track| track.number == number)
        {
            row.active = true;
            active = true;
            row.status = if state.stopping { "Stopping".into() } else { String::new() };
            row.detail = if state.confirming { "reading again".into() } else { "reading".into() };
            // None until the drive has reported a fraction. Nothing is invented.
            row.progress = state.progress;
            // The short edge read would replace the full read's speed with
            // the speed of a few sectors. The column keeps the full read.
            if !state.partial {
                row.speed.clone_from(&state.speed);
            }
        }
        if let Some(image) = state.cover.as_ref().and_then(|cover| cover.image.clone()) {
            self.cover = Some(image);
        }
        if active && let Some(number) = reading {
            let total = self.tracks.len();
            self.now = if state.retrying && !state.retry_note.is_empty() {
                format!("Track {number} · {}", state.retry_note)
            } else if state.confirming && state.one_read {
                format!("Track {number} of {total} · reading again, to confirm it")
            } else if state.confirming {
                format!("Track {number} of {total} · reading again")
            } else {
                format!("Track {number} of {total} · reading")
            };
        }
        if !active && !self.tracks.is_empty() && state.done.len() == self.tracks.len() {
            self.now = "Every track read · finishing the files".into();
        }
        // Between two reads the last speed stays, instead of a gap.
        if !state.speed.is_empty() {
            self.speed.clone_from(&state.speed);
        }
        self.elapsed.clone_from(&state.elapsed);
        self.overall = self.overall.max(overall(&self.spans, state, reading.filter(|_| active)));
        let cells = map_from(self, state);
        let before = std::mem::replace(&mut self.cells, cells);
        if state.done.len() > self.done_seen {
            self.done_seen = state.done.len();
            self.fade = Some((Tween::new(TURN_MS, false), before));
        }
    }

    /// The decoded front cover, for the Intake page once the rip is filed.
    #[cfg_attr(any(test, feature = "show"), allow(dead_code))]
    pub(crate) fn cover_image(&self) -> Option<Arc<Image>> {
        self.cover.clone()
    }
}

/// Cells from the table of contents. A finished track takes its own cells.
/// The pass in hand paints the cells of the sectors it has reached, and a
/// damaged sector keeps the colour of its own cell.
#[cfg(any(test, not(feature = "show")))]
fn map_from(rip: &Rip, state: &super::run::State) -> Vec<Cell> {
    let n = cell_count(rip.leadout);
    let mut cells = vec![Cell::Unread; n];
    let active = rip.tracks.iter().find(|track| track.active).map(|track| track.number);
    for span in &rip.spans {
        let range = track_cells(span.start, span.end, n);
        if let Some(done) = state.done.iter().find(|done| done.number as u32 == span.number) {
            let kind = if !done.copy_ok {
                Cell::Failed
            } else if done.accurate {
                Cell::Confirmed
            } else {
                Cell::Twice
            };
            for cell in range {
                cells[cell] = kind;
            }
        } else if Some(span.number) == active {
            if state.confirming {
                for cell in range.clone() {
                    cells[cell] = Cell::Reading;
                }
            }
            // The edge read covers a few sectors at one end, not the track from its start.
            if state.pass_done > 0 && !state.partial {
                let kind = if state.confirming { Cell::Again } else { Cell::Reading };
                paint_reached(&mut cells, state.pass_origin, state.pass_done, kind, range);
            }
        }
    }
    paint_marks(&mut cells, &state.marks);
    cells
}

/// How much of the disc's audio is read, by length. When every track is read
/// twice, each read is half of its track. When one read can be enough, the
/// first read is the whole of it and a second adds nothing.
#[cfg(any(test, not(feature = "show")))]
fn overall(spans: &[MapSpan], state: &super::run::State, reading: Option<u32>) -> f32 {
    let mut all = 0.0;
    let mut read = 0.0;
    for span in spans {
        let length = (span.end - span.start).max(0) as f32;
        all += length;
        if state.done.iter().any(|done| done.number as u32 == span.number) {
            read += length;
        } else if reading == Some(span.number) {
            let pass = state.progress.unwrap_or(0.0);
            read += length
                * match (state.one_read, state.confirming) {
                    (true, false) => pass,
                    (true, true) => 1.0,
                    (false, false) => pass / 2.0,
                    (false, true) => 0.5 + pass / 2.0,
                };
        }
    }
    if all > 0.0 { (read / all).clamp(0.0, 1.0) } else { 0.0 }
}

#[cfg(any(test, not(feature = "show")))]
fn cell_count(leadout: i32) -> usize {
    let sectors = usize::try_from(leadout).unwrap_or(0);
    sectors.div_ceil(SECTORS_PER_CELL as usize).max(1)
}

#[cfg(any(test, not(feature = "show")))]
fn cell_of(sector: i32) -> Option<usize> {
    let sector = u32::try_from(sector).ok()?;
    usize::try_from(sector / SECTORS_PER_CELL as u32).ok()
}

/// Cells from `start` through the last sector before `end`.
#[cfg(any(test, not(feature = "show")))]
fn track_cells(start: i32, end: i32, n: usize) -> std::ops::Range<usize> {
    let Some(first) = cell_of(start) else { return 0..0 };
    let Some(last) = cell_of(end.saturating_sub(1)) else { return 0..0 };
    let end_i = (last + 1).min(n);
    first.min(end_i)..end_i
}

/// The cells of the sectors this pass has reached, inside one track.
#[cfg(any(test, not(feature = "show")))]
fn paint_reached(cells: &mut [Cell], origin: i32, done: i32, kind: Cell, limit: std::ops::Range<usize>) {
    let last_sector = origin.saturating_add(done).saturating_sub(1);
    let Some(from) = cell_of(origin.max(0)) else { return };
    let Some(to) = cell_of(last_sector.max(0)) else { return };
    for cell in from..=to {
        if limit.contains(&cell)
            && let Some(slot) = cells.get_mut(cell)
        {
            *slot = kind;
        }
    }
}

/// A damaged sector colours its own cell. A sector the drive skipped wins
/// over one it recovered, and either wins over the pass's colour.
#[cfg(any(test, not(feature = "show")))]
fn paint_marks(cells: &mut [Cell], marks: &[(i32, vergence_deadwax::drive::SectorState)]) {
    use vergence_deadwax::drive::SectorState;
    let mut worst = std::collections::BTreeMap::<usize, Cell>::new();
    for (sector, state) in marks {
        if *state < SectorState::Recovered {
            continue;
        }
        let Some(cell) = cell_of(*sector) else { continue };
        let kind = if *state >= SectorState::Skipped { Cell::Failed } else { Cell::Recovered };
        worst
            .entry(cell)
            .and_modify(|had| {
                if kind == Cell::Failed {
                    *had = Cell::Failed;
                }
            })
            .or_insert(kind);
    }
    for (cell, kind) in worst {
        if let Some(slot) = cells.get_mut(cell) {
            *slot = kind;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reread_names_the_track_in_hand_and_the_map() {
        let rip = reread();
        assert_eq!(rip.now, "Track 7 of 8 · reading again, to confirm it");
        assert_eq!(rip.log_button(), "Show engine log");
        let map = rip.map_spoken();
        assert!(map.contains("1235 cells"), "{map}");
        assert!(map.contains("241 not read yet"), "{map}");
        assert!(map.contains("96 reading,"), "{map}");
        assert!(map.contains("50 reading again"), "{map}");
        assert!(map.contains("830 confirmed by AccurateRip"), "{map}");
        assert!(map.contains("18 re-read and recovered"), "{map}");
        assert!(!map.contains("could not read"), "{map}");
        assert!(!map.contains("read twice alike"), "{map}");
        assert_eq!(spoken(&rip.tracks[6]), "track 7, Breakwater, 5:28, reading again");
        let followed = rip.follow_offset(305.0, 0.0).unwrap();
        assert!((followed - 79.0).abs() < 0.5, "{followed}");
        assert!(rip.follow_offset(400.0, 0.0).is_none());
        assert!(rip.follow_offset(305.0, followed).is_none());
        let shorter = rip.follow_offset(125.0, followed).unwrap();
        assert!(shorter > followed + 1.0, "{shorter}");
        let first = spoken(&rip.tracks[0]);
        assert!(first.contains("read 1 CRC A4C1E290"), "{first}");
        assert!(!first.contains("read 2"), "{first}");
        let theme = Theme::from_desktop("", true, "[deadwax]");
        let _ = view(&rip, &theme, 1200.0);
    }

    #[test]
    fn the_log_opens_without_losing_the_page() {
        let mut rip = reread();
        rip.toggle_log();
        assert_eq!(rip.log_button(), "Hide engine log");
        assert!(rip.show_log);
        let theme = Theme::from_desktop("", true, "[deadwax]");
        let _ = view(&rip, &theme, 1200.0);
    }

    #[test]
    fn a_live_rip_calls_a_track_accurate_only_when_the_worker_did() {
        let toc = vergence_deadwax::toc::Toc::new(
            vec![vergence_deadwax::toc::TocTrack { number: 1, start_lsn: 0, is_audio: true }],
            6_750,
        )
        .unwrap();
        let mut rip =
            Rip::begin("North Wind".into(), "Harbor".into(), vec![(1, "Opening".into(), "1:30".into())], &toc);
        assert!(!rip.stopping);
        let mut state = super::super::run::State {
            current: "Track 1: reading.".into(),
            log: vec!["Track 1: reading.".into()],
            ..Default::default()
        };
        rip.show(&state);
        assert!(rip.tracks[0].progress.is_none());
        assert_eq!(rip.tracks[0].detail, "reading");
        assert!(rip.speed.is_empty());
        assert!(rip.cells.iter().all(|cell| *cell == Cell::Unread));
        state.progress = Some(0.5);
        state.pass_origin = 0;
        state.pass_done = 3_375;
        state.pass_total = 6_750;
        state.speed = "9.0×".into();
        state.elapsed = "0:04".into();
        state.retrying = true;
        state.retry_note = "re-reading damaged sector 12 (try 2 of 5)".into();
        rip.show(&state);
        assert_eq!(rip.tracks[0].progress, Some(0.5));
        assert_eq!((rip.tracks[0].status.as_str(), rip.tracks[0].detail.as_str()), ("", "reading"));
        assert_eq!(rip.tracks[0].speed, "9.0×");
        assert_eq!(rip.speed, "9.0×");
        assert_eq!(rip.elapsed, "0:04");
        state.partial = true;
        state.speed = "1.6×".into();
        rip.show(&state);
        assert_eq!(rip.tracks[0].speed, "9.0×");
        assert_eq!(rip.speed, "1.6×");
        state.partial = false;
        state.speed = "9.0×".into();
        rip.show(&state);
        assert!(rip.now.contains("re-reading damaged sector 12 (try 2 of 5)"), "{}", rip.now);
        assert!(rip.cells.contains(&Cell::Reading));
        assert!(rip.cells.contains(&Cell::Unread));
        assert!(!rip.cells.contains(&Cell::Again));
        state.retrying = false;
        state.retry_note.clear();
        state.confirming = true;
        state.one_read = true;
        rip.show(&state);
        assert_eq!(rip.tracks[0].detail, "reading again");
        assert!(rip.now.contains("reading again, to confirm it"), "{}", rip.now);
        assert!(rip.cells.contains(&Cell::Again));
        state.one_read = false;
        rip.show(&state);
        assert!(rip.now.contains("reading again"), "{}", rip.now);
        assert!(!rip.now.contains("to confirm it"), "{}", rip.now);
        state.done.push(super::super::run::DoneTrack {
            number: 1,
            copy_ok: true,
            passes: 2,
            accurate: false,
            confidence: 0,
            crc: 0x11,
        });
        state.stopping = true;
        state.log.push(super::STOPPING.into());
        rip.show(&state);
        assert!(rip.stopping);
        assert_eq!((rip.tracks[0].status.as_str(), rip.tracks[0].detail.as_str()), ("Copy OK", "no AccurateRip match"));
        assert_eq!(rip.tracks[0].crc2, rip.tracks[0].crc1);
        assert!(rip.tracks[0].progress.is_none(), "a finished track has no bar");
        assert!(!rip.tracks[0].status.contains("Accurate"));
        state.done[0].accurate = true;
        state.done[0].confidence = 8;
        rip.show(&state);
        assert_eq!((rip.tracks[0].status.as_str(), rip.tracks[0].detail.as_str()), ("✓ Accurate", "8 matching rips"));
        assert_eq!(rip.now, "Every track read · finishing the files");
        state.done[0].passes = 1;
        rip.show(&state);
        assert_eq!((rip.tracks[0].crc2.as_str(), rip.tracks[0].detail.as_str()), ("—", "8 matching rips · one read"));
        state.done[0].copy_ok = false;
        state.done[0].accurate = false;
        state.done[0].passes = 5;
        rip.show(&state);
        assert_eq!((rip.tracks[0].status.as_str(), rip.tracks[0].detail.as_str()), ("Never read alike", "5 passes"));
    }

    #[test]
    fn the_whole_disc_bar_goes_by_length_and_never_back() {
        use vergence_deadwax::toc::{Toc, TocTrack};
        let toc = Toc::new(
            vec![
                TocTrack { number: 1, start_lsn: 0, is_audio: true },
                TocTrack { number: 2, start_lsn: 9_000, is_audio: true },
            ],
            12_000,
        )
        .unwrap();
        let rows = vec![(1, "One".into(), "2:00".into()), (2, "Two".into(), "0:40".into())];
        let mut state = super::super::run::State { current: "Track 1: reading.".into(), ..Default::default() };
        let mut rip = Rip::begin("Full".into(), "Act".into(), rows.clone(), &toc);
        state.one_read = true;
        state.progress = Some(1.0);
        rip.show(&state);
        assert_eq!(rip.overall, 0.75);
        // The second read of the same track starts at nothing.
        state.confirming = true;
        state.progress = None;
        rip.show(&state);
        assert_eq!(rip.overall, 0.75);

        let mut twice = Rip::begin("Full".into(), "Act".into(), rows, &toc);
        state.one_read = false;
        twice.show(&state);
        assert_eq!(twice.overall, 0.375);
        // A third read does not take back what the second one showed.
        state.progress = Some(1.0);
        twice.show(&state);
        state.progress = Some(0.0);
        twice.show(&state);
        assert_eq!(twice.overall, 0.75);
    }

    #[test]
    fn trouble_opens_the_log_once() {
        let toc = vergence_deadwax::toc::Toc::new(
            vec![vergence_deadwax::toc::TocTrack { number: 1, start_lsn: 0, is_audio: true }],
            6_750,
        )
        .unwrap();
        let mut rip = Rip::begin("A".into(), "B".into(), vec![(1, "One".into(), "1:30".into())], &toc);
        let mut state = super::super::run::State::default();
        rip.show(&state);
        assert!(!rip.show_log);
        state.trouble = true;
        rip.show(&state);
        assert!(rip.show_log);
        rip.toggle_log();
        rip.show(&state);
        assert!(!rip.show_log, "closed by hand, it stays closed");
    }

    #[test]
    fn a_full_length_disc_maps_one_cell_to_each_two_seconds() {
        use vergence_deadwax::drive::SectorState;
        use vergence_deadwax::toc::{Toc, TocTrack};
        // Eighty minutes. Hysteria's lead-out, 281781, is the 16-row disc.
        let full = 80 * 60 * 75;
        assert_eq!(cell_count(full), 2_400);
        assert_eq!(cell_count(281_781).div_ceil(MAP_COLS), 16);
        let toc = Toc::new(
            vec![
                TocTrack { number: 1, start_lsn: 0, is_audio: true },
                TocTrack { number: 2, start_lsn: 150 * 100, is_audio: true },
            ],
            full,
        )
        .unwrap();
        let mut rip = Rip::begin(
            "Full".into(),
            "Act".into(),
            vec![(1, "One".into(), "3:20".into()), (2, "Two".into(), "76:40".into())],
            &toc,
        );
        assert_eq!(rip.cells.len(), 2_400);
        let mut state = super::super::run::State::default();
        state.done.push(super::super::run::DoneTrack {
            number: 1,
            copy_ok: true,
            passes: 1,
            accurate: true,
            confidence: 200,
            crc: 1,
        });
        // One damaged sector inside track 2, which has not been read.
        state.marks.push((150 * 100 + 10, SectorState::Recovered));
        rip.show(&state);
        assert_eq!(rip.cells[0], Cell::Confirmed);
        assert_eq!(rip.cells[99], Cell::Confirmed);
        assert_eq!(rip.cells[100], Cell::Recovered);
        assert_eq!(rip.cells[101], Cell::Unread);
        assert_eq!(rip.cells.iter().filter(|cell| **cell == Cell::Recovered).count(), 1);

        let rows = cell_count(281_781).div_ceil(MAP_COLS);
        let map_h = rows as f32 * MAP_PITCH;
        let header = COVER + HEADER_PAD.top + HEADER_PAD.bottom;
        // The label, the legend, and the gaps around the map, then the log
        // button. The log starts closed, so it does not take a place yet.
        let around = map_h + 78.0 + 34.0 + 20.0 + 24.0 + 22.0 + 20.0;
        let fixed = header + around;
        for (name, content) in [("scale 1", 800.0 - 36.0), ("scale 1.25", 780.0 - 36.0)] {
            let tracks = content - fixed;
            assert!(tracks > ROW_H, "{name}: {tracks} left for the track list");
        }
        // Opened, the log gives way to a tall map. An 80-minute disc has 20 rows.
        assert_eq!(log_height(9), 160.0);
        assert_eq!(log_height(20), 80.0);
        let _ = view(&rip, &Theme::from_desktop("", true, "[deadwax]"), 1200.0);
    }
}
