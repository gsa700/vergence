//! The process list: under a resource page's graphs, sorted for that page
//! (Processors by CPU, Memory by memory, ...), or the whole window's height
//! on All processes. One list behind every page: the selection, the search
//! and the tree view carry over; only the columns up front and the sort
//! change. Its columns and words follow htop's (PID, PRI, NI, S, CPU%,
//! TIME+, RES, VIRT, SHR), with the kind of core (P or E) and the GPU's
//! columns as Activity Monitor has them.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use std::sync::Arc;

use vergence_scene::{Color, Image, Rect};
use vergence_sysinfo::bytes_text;
use vergence_sysinfo::procs::{Details, Process};
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Theme, button, column, drawing, grid, label, panel, picture, row,
    scroll, space,
};

/// The kinds of core in color, the same in the core grid, the list and the
/// details: green for Performance, orange for Efficiency (a little lighter
/// on a dark ground, so both read).
pub fn kind_color(k: vergence_sysinfo::CoreKind, t: &Theme) -> Option<Color> {
    use vergence_sysinfo::CoreKind;
    match (k, t.dark) {
        (CoreKind::Performance, false) => Some(Color { r: 30, g: 150, b: 70, a: 255 }),
        (CoreKind::Performance, true) => Some(Color { r: 90, g: 200, b: 120, a: 255 }),
        (CoreKind::Efficiency, false) => Some(Color { r: 214, g: 120, b: 20, a: 255 }),
        (CoreKind::Efficiency, true) => Some(Color { r: 250, g: 165, b: 70, a: 255 }),
        (CoreKind::Plain, _) => None,
    }
}

/// Which list a page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum List {
    Cpu,
    Memory,
    Disk,
    Gpu,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Col {
    Name,
    Pid,
    User,
    Priority,
    Nice,
    State,
    Cpu,
    CpuTime,
    Threads,
    /// The kinds of core it ran on in the last second (P, E, P+E).
    Cores,
    /// Its share of time on Performance cores since first seen.
    PShare,
    Resident,
    Virtual,
    Shared,
    Read,
    Write,
    Gpu,
    GpuTime,
    GpuMem,
}

impl Col {
    pub fn heading(self) -> &'static str {
        match self {
            Col::Name => "Name",
            Col::Pid => "PID",
            Col::User => "User",
            Col::Priority => "PRI",
            Col::Nice => "NI",
            Col::State => "S",
            Col::Cpu => "% CPU",
            Col::CpuTime => "CPU Time",
            Col::Threads => "Threads",
            Col::Cores => "Cores",
            Col::PShare => "On P",
            Col::Resident => "Memory",
            Col::Virtual => "Virtual",
            Col::Shared => "Shared",
            Col::Read => "Read/s",
            Col::Write => "Written/s",
            Col::Gpu => "% GPU",
            Col::GpuTime => "GPU Time",
            Col::GpuMem => "GPU Memory",
        }
    }

    /// What the heading says to the screen reader and on hover, where the
    /// heading itself is short.
    pub fn words(self) -> &'static str {
        match self {
            Col::Priority => "Priority",
            Col::Nice => "Nice",
            Col::State => "State",
            Col::Cores => "Kind of core it ran on",
            Col::PShare => "Share of its time on Performance cores",
            Col::Resident => "Memory in use",
            Col::Virtual => "Address space",
            Col::Shared => "Shared memory",
            c => c.heading(),
        }
    }

    fn width(self) -> f32 {
        match self {
            Col::Name => 0.0,
            Col::Pid => 64.0,
            Col::User => 92.0,
            Col::Priority | Col::Nice => 38.0,
            Col::State => 22.0,
            Col::Cpu | Col::Gpu => 56.0,
            Col::CpuTime | Col::GpuTime => 82.0,
            Col::Threads => 58.0,
            Col::Cores => 46.0,
            Col::PShare => 66.0,
            Col::Resident | Col::Virtual | Col::Shared | Col::GpuMem => 84.0,
            Col::Read | Col::Write => 84.0,
        }
    }

    /// Which go first when the list is narrow: higher first.
    fn drop_rank(self) -> u8 {
        match self {
            Col::Nice => 9,
            Col::Priority => 8,
            Col::State | Col::Shared => 7,
            Col::Threads => 6,
            Col::Cores | Col::PShare | Col::Virtual => 5,
            Col::GpuMem => 4,
            Col::User | Col::CpuTime | Col::GpuTime => 3,
            Col::Gpu | Col::Pid => 2,
            Col::Read | Col::Write | Col::Resident => 1,
            Col::Cpu | Col::Name => 0,
        }
    }

    /// Numbers sit at their column's end and sort largest first.
    fn numeric(self) -> bool {
        !matches!(self, Col::Name | Col::User | Col::State | Col::Cores)
    }
}

/// A list's columns after the name; the kinds of core only on a chip with
/// two kinds.
pub fn columns(list: List, hybrid: bool) -> Vec<Col> {
    use Col::*;
    let v = match list {
        List::Cpu => vec![Cpu, CpuTime, Threads, Cores, PShare, Pid, User],
        List::Memory => vec![Resident, Virtual, Shared, Cpu, Pid, User],
        List::Disk => vec![Read, Write, Cpu, Resident, Pid, User],
        List::Gpu => vec![Gpu, GpuTime, GpuMem, Cpu, Pid, User],
        List::All => vec![Pid, User, Priority, Nice, State, Cpu, CpuTime, Resident, Threads, Cores, Gpu],
    };
    v.into_iter().filter(|c| hybrid || !matches!(c, Cores | PShare)).collect()
}

/// The room the name keeps, at least, when columns are dropped.
const NAME_MIN: f32 = 150.0;

/// The columns that fit `width` beside a name of at least NAME_MIN: the
/// least telling dropped first, never the page's own first column.
pub fn fit(mut cols: Vec<Col>, width: f32) -> Vec<Col> {
    let need = |c: &[Col]| NAME_MIN + ICON + 6.0 + 2.0 * PAD + c.iter().map(|c| c.width() + GAP).sum::<f32>();
    while cols.len() > 1 && need(&cols) > width {
        let (k, _) = cols.iter().enumerate().skip(1).max_by_key(|(i, c)| (c.drop_rank(), *i)).unwrap();
        cols.remove(k);
    }
    cols
}

/// Words with no space to break at (a path) broken where a line of about
/// `n` letters would end: after a '/' or '-' when one is near, else there.
pub fn break_long(s: &str, n: usize) -> String {
    s.split(' ')
        .map(|w| {
            let chars: Vec<char> = w.chars().collect();
            if chars.len() <= n {
                return w.to_string();
            }
            let mut out = String::new();
            let mut start = 0;
            while chars.len() - start > n {
                let end = start + n;
                let cut = (start + n / 2..end).rev().find(|&i| matches!(chars[i], '/' | '-')).map_or(end, |i| i + 1);
                out.extend(&chars[start..cut]);
                out.push('\n');
                start = cut;
            }
            out.extend(&chars[start..]);
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sort a list starts with: its first column, largest first.
pub fn first_sort(list: List) -> (Col, bool) {
    match list {
        List::All => (Col::Cpu, false),
        l => (columns(l, true)[0], false),
    }
}

/// "1:02:03" past an hour, "2:15.42" under it (Activity Monitor's CPU Time).
pub fn time_text(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}.{:02}", s / 60, s % 60, ms % 1000 / 10)
    }
}

fn rate_text(r: Option<u64>) -> String {
    match r {
        Some(0) => "0".into(),
        Some(b) => format!("{}/s", bytes_text(b)),
        None => "—".into(),
    }
}

pub fn name_text(p: &Process) -> String {
    if p.kernel { format!("[{}]", p.name) } else { p.name.clone() }
}

pub fn cell(p: &Process, c: Col) -> String {
    match c {
        Col::Name => name_text(p),
        Col::Pid => p.pid.to_string(),
        Col::User => p.user.clone(),
        Col::Priority => p.priority.to_string(),
        Col::Nice => p.nice.to_string(),
        Col::State => p.state.letter().to_string(),
        Col::Cpu => format!("{:.1}", p.cpu_percent),
        Col::CpuTime => time_text(p.cpu_ms),
        Col::Threads => p.threads.to_string(),
        Col::Cores => p.kind_now().to_string(),
        Col::PShare => p.performance_share().map_or(String::new(), |s| format!("{:.0}%", s * 100.0)),
        Col::Resident => bytes_text(p.resident),
        Col::Virtual => bytes_text(p.virtual_size),
        Col::Shared => p.shared.map_or("—".into(), bytes_text),
        Col::Read => rate_text(p.disk_read_rate),
        Col::Write => rate_text(p.disk_write_rate),
        Col::Gpu => p.gpu.as_ref().map_or("—".into(), |g| format!("{:.1}", g.percent)),
        Col::GpuTime => p.gpu.as_ref().map_or("—".into(), |g| time_text(g.ms)),
        Col::GpuMem => p.gpu.as_ref().map_or("—".into(), |g| bytes_text(g.memory)),
    }
}

/// Smallest first by `c`; ties by name, then pid.
pub fn compare(a: &Process, b: &Process, c: Col) -> Ordering {
    let f = |x: f64, y: f64| x.total_cmp(&y);
    let o = match c {
        Col::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        Col::Pid => a.pid.cmp(&b.pid),
        Col::User => a.user.cmp(&b.user),
        Col::Priority => a.priority.cmp(&b.priority),
        Col::Nice => a.nice.cmp(&b.nice),
        Col::State => a.state.letter().cmp(&b.state.letter()),
        Col::Cpu => f(a.cpu_percent as f64, b.cpu_percent as f64),
        Col::CpuTime => a.cpu_ms.cmp(&b.cpu_ms),
        Col::Threads => a.threads.cmp(&b.threads),
        Col::Cores => a.kind_now().cmp(b.kind_now()),
        Col::PShare => {
            f(a.performance_share().map_or(-1.0, |s| s as f64), b.performance_share().map_or(-1.0, |s| s as f64))
        }
        Col::Resident => a.resident.cmp(&b.resident),
        Col::Virtual => a.virtual_size.cmp(&b.virtual_size),
        Col::Shared => a.shared.cmp(&b.shared),
        Col::Read => a.disk_read_rate.cmp(&b.disk_read_rate),
        Col::Write => a.disk_write_rate.cmp(&b.disk_write_rate),
        Col::Gpu => {
            f(a.gpu.as_ref().map_or(-1.0, |g| g.percent as f64), b.gpu.as_ref().map_or(-1.0, |g| g.percent as f64))
        }
        Col::GpuTime => a.gpu.as_ref().map(|g| g.ms).cmp(&b.gpu.as_ref().map(|g| g.ms)),
        Col::GpuMem => a.gpu.as_ref().map(|g| g.memory).cmp(&b.gpu.as_ref().map(|g| g.memory)),
    };
    o.then_with(|| a.name.cmp(&b.name)).then(a.pid.cmp(&b.pid))
}

/// One row as the list draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub pid: u32,
    pub depth: usize,
    /// Its share of time on Performance cores (the On P column's bar).
    pub p_share: Option<f32>,
    /// The name, then each column's words.
    pub cells: Vec<String>,
}

/// What the list shows of the processes.
pub struct Shown<'a> {
    pub cols: &'a [Col],
    /// The column and whether smallest first.
    pub sort: (Col, bool),
    pub search: &'a str,
    pub kernel: bool,
    pub tree: bool,
}

fn matches(p: &Process, words: &str) -> bool {
    if words.is_empty() {
        return true;
    }
    let w = words.to_lowercase();
    p.name.to_lowercase().contains(&w)
        || p.command.to_lowercase().contains(&w)
        || p.user.to_lowercase().contains(&w)
        || p.pid.to_string() == w
}

/// The rows, in order: sorted, or as a tree (each process under its
/// parent, brothers sorted) unless a search is on (matches alone, flat).
pub fn rows(list: &[Process], s: &Shown) -> Vec<Row> {
    let mut keep: Vec<&Process> = list.iter().filter(|p| (s.kernel || !p.kernel) && matches(p, s.search)).collect();
    let order = |a: &&Process, b: &&Process| {
        let o = compare(a, b, s.sort.0);
        if s.sort.1 { o } else { o.reverse() }
    };
    let make = |p: &Process, depth| Row {
        pid: p.pid,
        depth,
        p_share: p.performance_share(),
        cells: std::iter::once(name_text(p)).chain(s.cols.iter().map(|&c| cell(p, c))).collect(),
    };
    if !s.tree || !s.search.is_empty() {
        keep.sort_by(order);
        return keep.into_iter().map(|p| make(p, 0)).collect();
    }
    let here: std::collections::HashSet<u32> = keep.iter().map(|p| p.pid).collect();
    let mut children: HashMap<u32, Vec<&Process>> = HashMap::new();
    let mut roots = Vec::new();
    for p in &keep {
        if p.ppid != p.pid && here.contains(&p.ppid) {
            children.entry(p.ppid).or_default().push(p);
        } else {
            roots.push(*p);
        }
    }
    roots.sort_by(order);
    for c in children.values_mut() {
        c.sort_by(order);
    }
    let mut out = Vec::with_capacity(keep.len());
    let mut stack: Vec<(&Process, usize)> = roots.into_iter().rev().map(|p| (p, 0)).collect();
    while let Some((p, d)) = stack.pop() {
        out.push(make(p, d));
        if let Some(c) = children.get(&p.pid) {
            stack.extend(c.iter().rev().map(|q| (*q, d + 1)));
        }
    }
    out
}

const GAP: f32 = 10.0;
const PAD: f32 = 8.0;
const ROW_H: f32 = 22.0;
const INDENT: f32 = 14.0;
const ICON: f32 = 16.0;

/// The headings: each pressed sorts by its column (pressed again, the
/// other way).
pub fn head<M: Clone + 'static>(cols: &[Col], sort: (Col, bool), by: impl Fn(Col) -> M) -> Element<M> {
    let heading = |c: Col, w: Length| -> Element<M> {
        let mark = if sort.0 == c { if sort.1 { " ▲" } else { " ▼" } } else { "" };
        button(
            label(format!("{}{mark}", c.heading()))
                .size(11.0)
                .dim()
                .align(if c.numeric() { Align::End } else { Align::Start })
                .width(Length::FILL),
        )
        .look(ButtonLook::Plain)
        .padding(Padding::hv(2.0, 0.0))
        .on_press(by(c))
        .width(w)
        .name(format!("Sort by {}", c.words()))
    };
    let mut items = vec![space().width(Length::Fixed(ICON + 6.0)), heading(Col::Name, Length::FILL)];
    for &c in cols {
        items.push(space().width(Length::Fixed(GAP)));
        items.push(heading(c, Length::Fixed(c.width())));
    }
    panel(row(items).align(Align::Center).width(Length::FILL)).padding(Padding::hv(2.0, PAD)).width(Length::FILL)
}

/// The rows, built only as far as they show (a grid in a scrolling place).
pub fn body<M: Clone + 'static>(
    rows: Rc<Vec<Row>>,
    cols: Rc<Vec<Col>>,
    icons: Rc<HashMap<u32, Arc<Image>>>,
    t: &Theme,
    selected: Option<u32>,
    select: impl Fn(u32) -> M + 'static,
    menu: impl Fn(u32) -> M + 'static,
) -> Element<M> {
    // A gray that darkens a light ground and lightens a dark one alike.
    const STRIPE: Color = Color { r: 128, g: 128, b: 128, a: 18 };
    let n = rows.len();
    let (pc, ec) =
        (kind_color(vergence_sysinfo::CoreKind::Performance, t), kind_color(vergence_sysinfo::CoreKind::Efficiency, t));
    let build = move |i: usize, _w: f32| -> Element<M> {
        let r = &rows[i];
        let mut cells: Vec<Element<M>> = Vec::with_capacity(cols.len() * 2 + 2);
        if r.depth > 0 {
            cells.push(space().width(Length::Fixed(INDENT * r.depth as f32)));
        }
        // An app's icon before its name; the same room left empty for the
        // rest, so the names line up.
        cells.push(match icons.get(&r.pid) {
            Some(i) => picture(i.clone()).width(Length::Fixed(ICON)).height(Length::Fixed(ICON)),
            None => space().width(Length::Fixed(ICON)),
        });
        cells.push(space().width(Length::Fixed(6.0)));
        cells.push(label(r.cells[0].clone()).size(12.0).elide().width(Length::FILL));
        for (k, &c) in cols.iter().enumerate() {
            cells.push(space().width(Length::Fixed(GAP)));
            let words = r.cells[k + 1].clone();
            let w = Length::Fixed(c.width());
            cells.push(match c {
                // P in green, E in orange; P+E each in its own.
                Col::Cores => {
                    let letter = |s: &str, col: Option<Color>| match col {
                        Some(col) => label(s.to_string()).size(12.0).weight(600).color(col),
                        None => label(s.to_string()).size(12.0),
                    };
                    match words.as_str() {
                        "P" => letter("P", pc).width(w),
                        "E" => letter("E", ec).width(w),
                        "P+E" => row(vec![letter("P", pc), label("+").size(12.0).dim(), letter("E", ec)]).width(w),
                        _ => label(words).size(12.0).width(w),
                    }
                }
                // A bar of the split, green then orange, beside the share.
                Col::PShare => match r.p_share {
                    Some(share) => {
                        let (pc, ec) = (pc, ec);
                        row(vec![
                            drawing(move |scene, _, b: Rect, _| {
                                let (y, h) = (b.y + b.h / 2.0 - 2.5, 5.0);
                                let pw = (b.w * share).round();
                                if let Some(c) = pc {
                                    scene.fill_rounded(Rect::new(b.x, y, pw, h), 1.5, c);
                                }
                                if let Some(c) = ec {
                                    scene.fill_rounded(Rect::new(b.x + pw, y, b.w - pw, h), 1.5, c);
                                }
                            })
                            .width(Length::Fixed(16.0))
                            .height(Length::Fixed(ROW_H)),
                            label(words).size(12.0).align(Align::End).width(Length::FILL),
                        ])
                        .spacing(4.0)
                        .align(Align::Center)
                        .width(w)
                    }
                    None => label(words).size(12.0).width(w),
                },
                c if c.numeric() => label(words).size(12.0).elide().width(w).align(Align::End),
                _ => label(words).size(12.0).elide().width(w),
            });
        }
        let look = if selected == Some(r.pid) {
            ButtonLook::Chosen
        } else if i % 2 == 1 {
            ButtonLook::Custom { fill: Some(STRIPE), edge: None, radius: 4.0 }
        } else {
            ButtonLook::Plain
        };
        button(row(cells).align(Align::Center).width(Length::FILL))
            .look(look)
            .padding(Padding::hv(0.0, PAD))
            .on_press(select(r.pid))
            .on_menu(menu(r.pid))
            .width(Length::FILL)
            .height(Length::Fixed(ROW_H))
            .name(r.cells[0].clone())
    };
    scroll(grid(n, |w| (1, w, ROW_H), 0.0, 0.0, build)).name("Processes")
}

/// The line between the graphs and the list, pulled up or down.
pub fn divider<M: 'static>(
    at: Rc<std::cell::Cell<Rect>>,
    touch: impl Fn(vergence_widgets::Touch) -> Option<M> + 'static,
) -> Element<M> {
    drawing(move |scene, _, r: Rect, t: &Theme| {
        at.set(r);
        scene.fill(Rect::new(r.x, r.y + r.h / 2.0 - 0.5, r.w, 1.0), t.line);
        // A grip in the middle, so the line reads as something to pull.
        let gx = r.x + r.w / 2.0 - 12.0;
        scene.fill(Rect::new(gx, r.y + r.h / 2.0 - 1.5, 24.0, 3.0), Color { a: 70, ..t.text });
    })
    .on_touch(touch)
    .cursor(vergence_ui::Cursor::Resize(vergence_ui::Edges { top: true, bottom: true, ..Default::default() }))
    .width(Length::FILL)
    .height(Length::Fixed(9.0))
    .name("Height of the graphs")
}

/// Under the list: how many there are, and what is left out.
pub fn status<M: 'static>(list: &[Process], shown: usize, kernel_shown: bool, searching: bool) -> Element<M> {
    let threads: u32 = list.iter().map(|p| p.threads).sum();
    let kernel = list.iter().filter(|p| p.kernel).count();
    let mut words = format!("{} processes, {} threads", list.len() - if kernel_shown { 0 } else { kernel }, threads);
    if !kernel_shown && kernel > 0 {
        words.push_str(&format!(" · {kernel} kernel threads hidden"));
    }
    if searching {
        words.push_str(&format!(" · {shown} found"));
    }
    panel(label(words).size(11.0).dim()).padding(Padding::hv(4.0, PAD)).width(Length::FILL)
}

/// A whole list section: headings, rows, the count.
pub fn section<M: Clone + 'static>(head: Element<M>, body: Element<M>, status: Element<M>, t: &Theme) -> Element<M> {
    column(vec![head, vergence_widgets::rule().color(t.line), body.height(Length::FILL), status])
        .width(Length::FILL)
        .height(Length::FILL)
}

/// "Dec 1, 2026, 5:42 PM" (local time).
pub fn date_text(secs: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let Some(l) = vergence_widgets::files::local(secs as i64) else { return String::new() };
    let (h, ampm) = match l.hour {
        0 => (12, "AM"),
        1..=11 => (l.hour, "AM"),
        12 => (12, "PM"),
        h => (h - 12, "PM"),
    };
    format!("{} {}, {}, {}:{:02} {}", MONTHS[l.month.clamp(0, 11) as usize], l.mday, l.year, h, l.min, ampm)
}

/// How many threads and environment lines the pane lists before saying
/// how many more there are.
const PANE_LINES: usize = 64;

/// The details pane's width.
pub const PANE_W: f32 = 320.0;

fn fact<M: 'static>(name: &str, value: String) -> Element<M> {
    row(vec![
        label(name).size(11.0).dim().width(Length::Fixed(92.0)),
        label(value).size(11.0).wrap().width(Length::FILL),
    ])
    .spacing(6.0)
    .width(Length::FILL)
}

fn heading<M: 'static>(words: &str) -> Element<M> {
    panel(label(words).size(11.0).weight(600).dim()).padding(Padding { top: 10.0, bottom: 2.0, left: 0.0, right: 0.0 })
}

/// What can be done to a process from the pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Signal(vergence_dm::elevate::Signal),
    Nice(i32),
}

impl Act {
    /// Asked about first (it ends the process, or may).
    pub fn ends(self) -> bool {
        use vergence_dm::elevate::Signal;
        matches!(self, Act::Signal(Signal::Quit | Signal::ForceQuit | Signal::HangUp | Signal::Interrupt))
    }
}

/// The nice values the priority menu offers (the process's own is added
/// where it is another).
pub const NICES: [i32; 7] = [-20, -10, -5, 0, 5, 10, 19];

pub fn nice_words(n: i32) -> String {
    match n {
        -20 => "-20 (first)".into(),
        0 => "0 (normal)".into(),
        19 => "19 (last)".into(),
        n => n.to_string(),
    }
}

/// The pane's controls and messages, from the window.
pub struct PaneControls<'a, M> {
    pub select: &'a dyn Fn(u32) -> M,
    pub act: &'a dyn Fn(Act) -> M,
    /// The action waiting for a yes, and the messages for yes and no.
    pub asking: Option<Act>,
    pub yes: M,
    pub no: M,
    /// What the last action did, or why not.
    pub said: &'a str,
}

/// The actions under a process's name: Quit and Force Quit, the other
/// signals and the priority in menus; or the question before an ending.
fn actions<M: Clone + 'static>(p: &Process, c: &PaneControls<M>) -> Vec<Element<M>> {
    use vergence_dm::elevate::Signal;
    let mut out = Vec::new();
    if let Some(a) = c.asking {
        let what = match a {
            Act::Signal(Signal::ForceQuit) => {
                format!("Force quit \u{201c}{}\u{201d}? What it has not saved is lost.", p.name)
            }
            Act::Signal(s) => format!("{} \u{201c}{}\u{201d}?", s.label(), p.name),
            Act::Nice(n) => format!("Set the priority of \u{201c}{}\u{201d} to {n}?", p.name),
        };
        let word = match a {
            Act::Signal(s) => s.label(),
            Act::Nice(_) => "Set",
        };
        out.push(
            panel(
                column(vec![
                    label(what).size(12.0).wrap().width(Length::FILL),
                    row(vec![
                        space().width(Length::FILL),
                        button(label("Cancel").size(12.0))
                            .padding(Padding::hv(3.0, 12.0))
                            .on_press(c.no.clone())
                            .name("Cancel"),
                        button(label(word).size(12.0))
                            .look(ButtonLook::Accent)
                            .padding(Padding::hv(3.0, 12.0))
                            .on_press(c.yes.clone())
                            .name(word),
                    ])
                    .spacing(6.0)
                    .width(Length::FILL),
                ])
                .spacing(8.0)
                .width(Length::FILL),
            )
            .padding(8.0)
            .radius(6.0)
            .edge(Color { r: 128, g: 128, b: 128, a: 90 }, 1.0)
            .width(Length::FILL),
        );
        return out;
    }
    let more: Vec<Signal> = vec![Signal::HangUp, Signal::Interrupt, Signal::Pause, Signal::Resume];
    let mut more_words = vec!["More…".to_string()];
    more_words.extend(more.iter().map(|s| s.label().to_string()));
    let act = c.act;
    let pick = {
        let m: Vec<M> = more.iter().map(|s| act(Act::Signal(*s))).collect();
        // The menu's own word ("More…") does nothing.
        let first = c.no.clone();
        move |i: usize| if i == 0 { first.clone() } else { m[i - 1].clone() }
    };
    out.push(
        row(vec![
            button(label("Quit").size(12.0))
                .padding(Padding::hv(3.0, 10.0))
                .on_press(act(Act::Signal(Signal::Quit)))
                .name("Quit process"),
            button(label("Force Quit").size(12.0))
                .padding(Padding::hv(3.0, 10.0))
                .on_press(act(Act::Signal(Signal::ForceQuit)))
                .name("Force quit process"),
            vergence_widgets::choice(more_words, Some(0), pick).name("More signals"),
        ])
        .spacing(6.0)
        .align(Align::Center),
    );
    let mut nices: Vec<i32> = NICES.to_vec();
    if !nices.contains(&p.nice) {
        nices.push(p.nice);
        nices.sort_unstable();
    }
    let at = nices.iter().position(|n| *n == p.nice);
    let words: Vec<String> = nices.iter().map(|n| nice_words(*n)).collect();
    let msgs: Vec<M> = nices.iter().map(|n| act(Act::Nice(*n))).collect();
    out.push(
        row(vec![
            label("Priority").size(11.0).dim().width(Length::Fixed(92.0)),
            vergence_widgets::choice(words, at, move |i| msgs[i].clone()).name("Priority"),
        ])
        .spacing(6.0)
        .align(Align::Center),
    );
    if !c.said.is_empty() {
        out.push(label(c.said.to_string()).size(11.0).dim().wrap().width(Length::FILL));
    }
    out
}

/// The selected process's details beside the list: what it is, what it
/// uses, its threads and the core each last ran on, its environment; and
/// what can be done to it.
pub fn pane<M: Clone + 'static>(
    p: Option<&Process>,
    d: Option<&Details>,
    parent: Option<&Process>,
    kinds_named: bool,
    c: &PaneControls<M>,
    t: &Theme,
) -> Element<M> {
    let select = c.select;
    let mut parts: Vec<Element<M>> = Vec::new();
    match p {
        None => parts.push(label("Choose a process in the list to see its details.").size(12.0).dim().wrap()),
        Some(p) => {
            parts.push(label(name_text(p)).size(14.0).weight(700).wrap());
            parts.push(label(format!("PID {} · {}", p.pid, p.user)).size(11.0).dim());
            parts.push(space().height(Length::Fixed(4.0)));
            parts.extend(actions(p, c));
            parts.push(space().height(Length::Fixed(4.0)));
            parts.push(fact("State", p.state.word().into()));
            match parent {
                Some(q) => parts.push(
                    row(vec![
                        label("Parent").size(11.0).dim().width(Length::Fixed(92.0)),
                        button(label(format!("{} ({})", name_text(q), q.pid)).size(11.0))
                            .look(ButtonLook::Plain)
                            .padding(Padding::hv(0.0, 0.0))
                            .on_press(select(q.pid))
                            .name(format!("Parent: {}", q.name)),
                    ])
                    .spacing(6.0)
                    .width(Length::FILL),
                ),
                None if p.ppid != 0 => parts.push(fact("Parent", p.ppid.to_string())),
                None => {}
            }
            if p.started > 0 {
                parts.push(fact("Started", date_text(p.started)));
            }
            parts.push(fact("Priority", format!("{} (nice {})", p.priority, p.nice)));
            parts.push(fact("CPU", format!("{:.1}% now, {} in all", p.cpu_percent, time_text(p.cpu_ms))));
            if kinds_named && let Some(share) = p.performance_share() {
                parts.push(fact("Cores", format!("{:.0}% of its time on Performance cores", share * 100.0)));
            }
            let mut mem = format!("{} in use, {} address space", bytes_text(p.resident), bytes_text(p.virtual_size));
            if let Some(sh) = p.shared {
                mem.push_str(&format!(", {} shared", bytes_text(sh)));
            }
            parts.push(fact("Memory", mem));
            if p.disk_read_rate.is_some() {
                parts.push(fact(
                    "Disk",
                    format!("{} read, {} written", rate_text(p.disk_read_rate), rate_text(p.disk_write_rate)),
                ));
            }
            if let Some(g) = &p.gpu {
                parts.push(heading(&format!("GPU ({})", g.driver)));
                parts.push(fact("Use", format!("{:.1}% now, {} in all", g.percent, time_text(g.ms))));
                parts.push(fact("Memory", bytes_text(g.memory)));
                for e in &g.engines {
                    parts.push(fact(&e.word, format!("{:.1}%, {}", e.percent, time_text(e.ms))));
                }
            }
            if let Some(d) = d {
                if !d.args.is_empty() {
                    parts.push(heading("Command"));
                    parts.push(label(break_long(&d.args.join(" "), 44)).size(11.0).wrap().width(Length::FILL));
                }
                if !d.path.is_empty() {
                    parts.push(fact("Program", break_long(&d.path, 34)));
                }
                if !d.threads.is_empty() {
                    parts.push(heading(&format!("Threads ({})", d.threads.len())));
                    let mut th: Vec<&vergence_sysinfo::procs::Thread> = d.threads.iter().collect();
                    th.sort_by(|a, b| b.cpu_ms.cmp(&a.cpu_ms).then(a.tid.cmp(&b.tid)));
                    for x in th.iter().take(PANE_LINES) {
                        let core = match (x.last_cpu, kinds_named) {
                            (Some(c), true) => format!("CPU {c} ({})", kind_letter(x.kind)),
                            (Some(c), false) => format!("CPU {c}"),
                            (None, _) => String::new(),
                        };
                        let core_label = match kind_color(x.kind, t) {
                            Some(col) if kinds_named => label(core).size(11.0).color(col),
                            _ => label(core).size(11.0).dim(),
                        };
                        parts.push(
                            row(vec![
                                label(format!("{} {}", x.tid, x.name)).size(11.0).elide().width(Length::FILL),
                                core_label.width(Length::Fixed(76.0)),
                                label(time_text(x.cpu_ms))
                                    .size(11.0)
                                    .dim()
                                    .align(Align::End)
                                    .width(Length::Fixed(64.0)),
                            ])
                            .spacing(6.0)
                            .width(Length::FILL),
                        );
                    }
                    if th.len() > PANE_LINES {
                        parts.push(label(format!("and {} more", th.len() - PANE_LINES)).size(11.0).dim());
                    }
                }
                parts.push(heading(&format!("Environment ({})", d.env.len())));
                if d.env.is_empty() {
                    parts.push(label("Not readable: another user's process.").size(11.0).dim().wrap());
                }
                for e in d.env.iter().take(PANE_LINES) {
                    parts.push(label(break_long(e, 48)).size(10.0).dim().wrap().width(Length::FILL));
                }
                if d.env.len() > PANE_LINES {
                    parts.push(label(format!("and {} more", d.env.len() - PANE_LINES)).size(11.0).dim());
                }
            }
        }
    }
    panel(scroll(column(parts).spacing(3.0).width(Length::FILL)).name("Process details"))
        .color(t.card)
        .radius(8.0)
        .padding(10.0)
        .width(Length::Fixed(PANE_W))
        .height(Length::FILL)
}

fn kind_letter(k: vergence_sysinfo::CoreKind) -> &'static str {
    match k {
        vergence_sysinfo::CoreKind::Performance => "P",
        vergence_sysinfo::CoreKind::Efficiency => "E",
        vergence_sysinfo::CoreKind::Plain => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_sysinfo::procs::State;

    fn p(pid: u32, ppid: u32, name: &str, cpu: f32) -> Process {
        Process {
            pid,
            ppid,
            uid: 1000,
            user: "alice".into(),
            name: name.into(),
            command: format!("/usr/bin/{name} --flag"),
            state: State::Sleeping,
            priority: 20,
            nice: 0,
            threads: 1,
            cpu_percent: cpu,
            cpu_ms: 0,
            resident: 0,
            virtual_size: 0,
            shared: None,
            disk_read_rate: None,
            disk_write_rate: None,
            started: 0,
            kernel: false,
            now_performance_ms: 0,
            now_efficiency_ms: 0,
            performance_ms: 0,
            efficiency_ms: 0,
            plain_ms: 0,
            gpu: None,
        }
    }

    fn list() -> Vec<Process> {
        let mut k = p(2, 0, "kthreadd", 0.0);
        k.kernel = true;
        vec![p(1, 0, "init", 0.1), k, p(10, 1, "shell", 1.0), p(11, 10, "editor", 9.0), p(12, 1, "server", 30.0)]
    }

    #[test]
    fn sorted_flat_without_kernel() {
        let cols = columns(List::Cpu, false);
        let s = Shown { cols: &cols, sort: (Col::Cpu, false), search: "", kernel: false, tree: false };
        let r = rows(&list(), &s);
        let pids: Vec<u32> = r.iter().map(|r| r.pid).collect();
        assert_eq!(pids, [12, 11, 10, 1]);
        assert_eq!(r[0].cells[0], "server");
        assert_eq!(r[0].cells[1], "30.0");
        assert!(!cols.contains(&Col::Cores), "one kind of core: no Cores column");
    }

    #[test]
    fn tree_and_search() {
        let cols = columns(List::All, true);
        let s = Shown { cols: &cols, sort: (Col::Cpu, false), search: "", kernel: true, tree: true };
        let r = rows(&list(), &s);
        let got: Vec<(u32, usize)> = r.iter().map(|r| (r.pid, r.depth)).collect();
        // Roots by CPU (init before kthreadd), children under their parent
        // by CPU (server before shell), editor under shell.
        assert_eq!(got, [(1, 0), (12, 1), (10, 1), (11, 2), (2, 0)]);
        assert_eq!(r[4].cells[0], "[kthreadd]");
        // A search shows the matches flat: by name, command line, or pid.
        let s = Shown { search: "EDIT", ..s };
        assert_eq!(rows(&list(), &s).iter().map(|r| r.pid).collect::<Vec<_>>(), [11]);
        // (kthreadd included: kernel threads are shown here.)
        let s = Shown { search: "--flag", ..s };
        assert_eq!(rows(&list(), &s).len(), 5);
        let s = Shown { search: "12", ..s };
        assert_eq!(rows(&list(), &s).iter().map(|r| r.pid).collect::<Vec<_>>(), [12]);
    }

    #[test]
    fn words() {
        assert_eq!(time_text(135_420), "2:15.42");
        assert_eq!(time_text(3_723_000), "1:02:03");
        assert_eq!(rate_text(None), "—");
        assert_eq!(rate_text(Some(0)), "0");
        assert_eq!(first_sort(List::Memory), (Col::Resident, false));
        assert_eq!(first_sort(List::All), (Col::Cpu, false));
        assert_eq!(break_long("/usr/lib/a-very-long-name x", 10), "/usr/lib/\na-very-\nlong-name x");
        assert_eq!(break_long("short words stay", 10), "short words stay");
        // Narrow: Nice and Priority go first, the first column stays.
        let all = columns(List::All, true);
        let f = fit(all.clone(), 700.0);
        assert!(!f.contains(&Col::Nice) && !f.contains(&Col::Priority), "{f:?}");
        assert_eq!(f[0], Col::Pid);
        assert_eq!(fit(all.clone(), 5000.0), all);
        assert_eq!(fit(vec![Col::Cpu, Col::Pid], 10.0), [Col::Cpu]);
        // A date in American form, 12-hour (whatever the zone, its shape).
        let d = date_text(1_764_600_000);
        assert!(d.ends_with(" AM") || d.ends_with(" PM"), "{d}");
        assert!(d.contains(", 2025, "), "{d}");
    }
}
