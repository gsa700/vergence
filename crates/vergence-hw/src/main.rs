//! Vergence's System Monitor: a page for each part of the machine, what it is and what it is doing
//! now.
//!
//! Tools milestone 1; details on the CPU, GPU, network, memory and
//! the rest, as listed in the apps roadmap. Each page charts the last minute. Read-only; the
//! readings are vergence-sysinfo's (processors, memory, file systems, disks, temperatures),
//! vergence-net's (interfaces and their traffic) and vergence-power's (batteries, mains, the GPUs
//! and whether they are awake), once a second. The window is on vergence-widgets and
//! vergence-ui; the charts are vergence-widgets' chart.rs.
//!
//! Start reading: this one file, from `main` to the program's state and its `view`, which
//! builds a page from the latest readings.
//!
//! Rule: read-only; the app reads what the system offers to any user and changes nothing.

mod procview;

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vergence_scene::{Color, Point, Rect};
use vergence_sysinfo::{
    CoreKind, CpuDetails, DiskIo, FileSystem, GpuDetails, Memory, Temp, Ticks, Topology, bytes_text,
};
use vergence_ui::{AppCommand as C, BarStyle, Role, Seen};
use vergence_widgets::chart::{chart, meter};
use vergence_widgets::{
    Align, Element, Length, Padding, Program, Theme, Waker, Window, column, drawing, label, panel, row, rule, scroll,
};

const APP_ID: &str = "vergence-hw";
/// Samples kept for the charts: a minute.
const SLOTS: usize = 60;
/// How long after a reading the next may be: a little under the second the
/// reading threads sleep, so a wake a little early is not missed.
const SAMPLE_EVERY: Duration = Duration::from_millis(900);
/// A thread's graph in the core grid, in points, and the gaps that show the
/// chip's shape: threads of one core close, cores of a cluster further.
const GRAPH_W: f32 = 46.0;
const GRAPH_H: f32 = 40.0;
const THREAD_GAP: f32 = 3.0;
const CORE_GAP: f32 = 9.0;
const TILE_PAD: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Processors,
    Memory,
    Storage,
    Network,
    Graphics,
    Power,
    All,
}

// The machine's summary (name, system, board, firmware) is Settings ›
// About's; these are the pages beyond it, as tabs across the top.
const PAGES: [(Page, &str); 7] = [
    (Page::Processors, "Processors"),
    (Page::Memory, "Memory"),
    (Page::Storage, "Storage"),
    (Page::Network, "Network"),
    (Page::Graphics, "Graphics"),
    (Page::Power, "Power"),
    (Page::All, "All processes"),
];

/// The process list a page shows under its graphs, if any. Network has none:
/// the system keeps no count of a process's network bytes for any user to read.
fn list_of(p: Page) -> Option<procview::List> {
    use procview::List;
    match p {
        Page::Processors => Some(List::Cpu),
        Page::Memory => Some(List::Memory),
        Page::Storage => Some(List::Disk),
        Page::Graphics => Some(List::Gpu),
        Page::All => Some(List::All),
        Page::Network | Page::Power => None,
    }
}

const CMD_TREE: u32 = 30;
const CMD_KERNEL: u32 = 31;
const CMD_DETAILS: u32 = 32;
const CMD_HTOP: u32 = 33;
const CMD_FIT: u32 = 34;
const CMD_FIND: u32 = 35;
const CMD_CLOSE: u32 = 36;
/// A process row's right-click menu (row_menu), on the process the click
/// chose: ROW + the line's id among every process menu's (vergence-actions).
const ROW: u32 = 100;
/// A listed process as every process menu knows one (a kernel thread has
/// no command line).
fn menu_proc(p: &vergence_sysinfo::procs::Process) -> vergence_actions::Proc {
    vergence_actions::Proc {
        pid: p.pid,
        started: p.started,
        name: p.name.clone(),
        uid: p.uid,
        nice: Some(p.nice),
        stopped: p.state == vergence_sysinfo::procs::State::Stopped,
        kernel: p.command.is_empty(),
    }
}

/// Where each page's line between graphs and list was pulled to:
/// ~/.local/state/vergence/hardware-splits, "Processors 0.62" a line.
fn splits_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state")))?;
    Some(base.join("vergence/hardware-splits"))
}

fn parse_splits(text: &str) -> HashMap<Page, f32> {
    text.lines()
        .filter_map(|l| {
            let (name, v) = l.rsplit_once(' ')?;
            let p = PAGES.iter().find(|(_, n)| *n == name)?.0;
            Some((p, v.parse::<f32>().ok().filter(|f| (0.0..=0.85).contains(f))?))
        })
        .collect()
}

fn splits_text(s: &HashMap<Page, f32>) -> String {
    PAGES.iter().filter_map(|(p, n)| s.get(p).map(|f| format!("{n} {f:.3}\n"))).collect()
}

/// The room the list keeps when the graphs fit themselves.
const LIST_MIN: f32 = 180.0;

/// The View menu's commands: one per page, after About's 1.
const CMD_PAGE: u32 = 10;

#[derive(Debug, Clone)]
enum Msg {
    Go(Page),
    Sort(procview::Col),
    Search(String),
    Select(u32),
    /// A row right-clicked (or held): its process chosen, its menu opened.
    Menu(u32),
    Divide(vergence_widgets::Divide),
    Tree,
    Details,
    Act(procview::Act),
    Yes,
    No,
}

fn push(h: &mut VecDeque<f64>, v: f64) {
    h.push_back(v);
    while h.len() > SLOTS {
        h.pop_front();
    }
}

/// What the bus thread has heard since the window last looked.
#[derive(Default)]
struct BusNews {
    server_gpu: Option<(u32, Vec<vergence_sysinfo::drm::Client>)>,
    apps: Option<Vec<vergence_protocol::bus::AppInfo>>,
}

/// The server's GPU statistics once a second and the apps every five, while
/// the window lives and is seen; nothing outside a Vergence session.
fn bus_thread(news: Arc<Mutex<BusNews>>, waker: Waker, seen: Arc<Seen>) {
    use vergence_protocol::bus::{ClientMsg, ServerMsg};
    use vergence_sysinfo::drm::{Client, Counter};
    std::thread::spawn(move || {
        let Ok(mut bus) = vergence_protocol::Client::connect(APP_ID) else { return };
        let mut n = 0u64;
        loop {
            seen.wait();
            match bus.request(|serial| ClientMsg::ServerGpu { serial }) {
                Ok(ServerMsg::ServerGpu { pid, clients, .. }) => {
                    let clients = clients
                        .into_iter()
                        .map(|c| Client {
                            driver: c.driver,
                            id: c.id,
                            pdev: c.pdev,
                            resident: c.resident,
                            engines: c
                                .engines
                                .into_iter()
                                .map(|e| {
                                    let counter = if e.cycles {
                                        Counter::Cycles { busy: e.busy, total: e.total }
                                    } else {
                                        Counter::Ns(e.busy)
                                    };
                                    (e.name, counter, e.capacity)
                                })
                                .collect(),
                        })
                        .collect();
                    if let Ok(mut o) = news.lock() {
                        o.server_gpu = Some((pid, clients));
                    }
                }
                Ok(_) => {}
                Err(_) => return,
            }
            if n.is_multiple_of(5) {
                match bus.request(|serial| ClientMsg::ListApps { serial }) {
                    Ok(ServerMsg::Apps { apps, .. }) => {
                        if let Ok(mut o) = news.lock() {
                            o.apps = Some(apps);
                        }
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
            n += 1;
            waker.wake();
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

struct Hardware {
    page: Page,
    model: String,
    mhz: Option<u32>,
    ticks: Vec<Ticks>,
    loads: Vec<f32>,
    cpu_hist: VecDeque<f64>,
    /// Each logical processor's last minute, by its number.
    thread_hist: Vec<VecDeque<f64>>,
    /// The chip's shape (read once: cores do not move).
    topo: Topology,
    /// What the processor is (read once) and each GPU's
    /// details (read only while the Graphics page shows: mind the battery).
    details: CpuDetails,
    gpu_info: Vec<GpuDetails>,
    temps: Vec<Temp>,
    mem: Memory,
    mem_hist: VecDeque<f64>,
    fs: Vec<FileSystem>,
    /// `df`'s answers, asked on a thread of their own (APP-29: a mount that
    /// never answers holds `df`), and whether one is being asked.
    fs_fresh: std::sync::Arc<std::sync::Mutex<Option<Vec<FileSystem>>>>,
    fs_asking: std::sync::Arc<std::sync::atomic::AtomicBool>,
    io: Vec<DiskIo>,
    io_hist: (VecDeque<f64>, VecDeque<f64>),
    /// Interfaces: name, kind word, addresses, speed; their rates' history.
    ifaces: Vec<vergence_net::ifaces::Iface>,
    net_prev: HashMap<String, (u64, u64)>,
    net_hist: HashMap<String, (VecDeque<f64>, VecDeque<f64>)>,
    gpus: Vec<vergence_power::Gpu>,
    power: vergence_power::Power,
    tick: u64,
    /// When the last reading was made ([`SAMPLE_EVERY`]).
    sampled: std::cell::Cell<Option<std::time::Instant>>,
    desktop: String,
    /// The processes, read once a second on a thread of their own.
    procs_in: Arc<Mutex<Option<Vec<vergence_sysinfo::procs::Process>>>>,
    procs: Vec<vergence_sysinfo::procs::Process>,
    /// From the display server over the bus: its own GPU statistics (its
    /// /proc entries are closed to others) and the apps with their icons.
    bus_in: Arc<Mutex<BusNews>>,
    /// Whether the window is seen: the reading threads wait on it.
    seen: Arc<Seen>,
    server_gpu: Option<(u32, vergence_sysinfo::drm::Meter, Option<vergence_sysinfo::drm::GpuUse>)>,
    icons: Rc<HashMap<u32, Arc<vergence_scene::Image>>>,
    sorts: HashMap<procview::List, (procview::Col, bool)>,
    search: String,
    selected: Option<u32>,
    tree: bool,
    /// Find (Ctrl+F) was asked for: the search field takes the keyboard.
    focus_search: bool,
    kernel: bool,
    /// The details pane, and the selected process's details (read when
    /// chosen and every few seconds while shown, by a reader that only
    /// knows the chip's kinds of core).
    show_details: bool,
    proc_details: Option<(u32, vergence_sysinfo::procs::Details)>,
    kinds: vergence_sysinfo::procs::Processes,
    /// An action on the chosen process waiting for a yes; what the last one
    /// did (an elevated one's answer comes from a thread, the window woken).
    asking: Option<procview::Act>,
    said: String,
    said_in: Arc<Mutex<Option<String>>>,
    waker: Option<Waker>,
    my_uid: u32,
    /// Whether htop is installed (the View menu offers it).
    htop: bool,
    /// Where the last right click was, for the row's menu (window points).
    menu_at: (f32, f32),
    /// The graphs' share of the height above a list, the window's height,
    /// and where a pull of the line between them started.
    splits: HashMap<Page, f32>,
    win_h: f32,
    win_w: f32,
    pull: vergence_widgets::Pull,
    /// Where, in the window, what the graphs must show ends (Processors:
    /// the core grid; other pages: all of it), measured as it is drawn,
    /// and how far the graphs are scrolled: the line between graphs and
    /// list starts just below it, however many cores there are.
    fit_at: Rc<Cell<Option<f32>>>,
    graphs_scrolled: f32,
    /// The graphs' fitted height, once measured unscrolled: kept until the
    /// page, the width or Fit Graphs changes it (measuring while scrolling
    /// read the mark's last place against the new offset, and the list
    /// jumped).
    fitted: Cell<Option<f32>>,
    /// The room above the list and the graphs' height, as last laid out.
    room: Cell<f32>,
    graphs_h: Cell<f32>,
}

impl Hardware {
    fn new() -> Hardware {
        let desktop = vergence_config::effective_text_with(vergence_widgets::prefs::desktop_path().as_deref());
        let mut h = Hardware {
            page: Page::Processors,
            model: String::new(),
            mhz: None,
            ticks: Vec::new(),
            loads: Vec::new(),
            cpu_hist: VecDeque::new(),
            thread_hist: Vec::new(),
            topo: vergence_sysinfo::topology(),
            details: CpuDetails::default(),
            gpu_info: Vec::new(),
            temps: Vec::new(),
            mem: Memory::default(),
            mem_hist: VecDeque::new(),
            fs: Vec::new(),
            fs_fresh: Default::default(),
            fs_asking: Default::default(),
            io: Vec::new(),
            io_hist: (VecDeque::new(), VecDeque::new()),
            ifaces: Vec::new(),
            net_prev: HashMap::new(),
            net_hist: HashMap::new(),
            gpus: Vec::new(),
            power: Default::default(),
            tick: 0,
            sampled: std::cell::Cell::new(None),
            desktop,
            procs_in: Arc::new(Mutex::new(None)),
            procs: Vec::new(),
            bus_in: Arc::new(Mutex::new(BusNews::default())),
            seen: Arc::new(Seen::default()),
            server_gpu: None,
            icons: Rc::new(HashMap::new()),
            sorts: HashMap::new(),
            search: String::new(),
            selected: None,
            tree: false,
            focus_search: false,
            kernel: false,
            show_details: false,
            asking: None,
            said: String::new(),
            said_in: Arc::new(Mutex::new(None)),
            waker: None,
            my_uid: vergence_sysinfo::euid_of(std::process::id()).unwrap_or(u32::MAX),
            menu_at: (0.0, 0.0),
            htop: std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("htop").is_file())),
            proc_details: None,
            kinds: vergence_sysinfo::procs::Processes::new(&vergence_sysinfo::Topology::default()),
            splits: splits_path()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map_or_else(HashMap::new, |t| parse_splits(&t)),
            win_h: 720.0,
            win_w: 1048.0,
            pull: vergence_widgets::Pull::default(),
            fit_at: Rc::new(Cell::new(None)),
            graphs_scrolled: 0.0,
            fitted: Cell::new(None),
            room: Cell::new(400.0),
            graphs_h: Cell::new(160.0),
        };
        h.details = vergence_sysinfo::cpu_details(&h.topo);
        h.kinds = vergence_sysinfo::procs::Processes::new(&h.topo);
        h.sample();
        h
    }

    /// One second's readings.
    fn sample(&mut self) {
        let cpu = vergence_sysinfo::cpu();
        if !self.ticks.is_empty() && self.ticks.len() == cpu.ticks.len() {
            self.loads = vergence_sysinfo::load(&self.ticks, &cpu.ticks);
            let avg = self.loads.iter().sum::<f32>() / self.loads.len().max(1) as f32;
            push(&mut self.cpu_hist, avg as f64 * 100.0);
            self.thread_hist.resize_with(self.loads.len(), VecDeque::new);
            for (h, l) in self.thread_hist.iter_mut().zip(&self.loads) {
                push(h, *l as f64 * 100.0);
            }
        }
        (self.model, self.mhz, self.ticks) = (cpu.model, cpu.mhz, cpu.ticks);
        self.temps = vergence_sysinfo::temps();
        self.mem = vergence_sysinfo::memory();
        if self.mem.total > 0 {
            push(&mut self.mem_hist, self.mem.used() as f64 / self.mem.total as f64 * 100.0);
        }
        let io = vergence_sysinfo::disk_io();
        if !self.io.is_empty() {
            let sum = |v: &[DiskIo]| v.iter().fold((0u64, 0u64), |a, d| (a.0 + d.read, a.1 + d.written));
            let (a, b) = (sum(&self.io), sum(&io));
            push(&mut self.io_hist.0, b.0.saturating_sub(a.0) as f64);
            push(&mut self.io_hist.1, b.1.saturating_sub(a.1) as f64);
        }
        self.io = io;
        if let Ok(list) = vergence_net::ifaces::list() {
            for f in &list {
                let (rx, tx) = (f.rx_bytes.unwrap_or(0), f.tx_bytes.unwrap_or(0));
                if let Some((prx, ptx)) = self.net_prev.insert(f.name.clone(), (rx, tx)) {
                    let h = self.net_hist.entry(f.name.clone()).or_default();
                    push(&mut h.0, vergence_net::ifaces::delta(prx, rx) as f64 * 8.0);
                    push(&mut h.1, vergence_net::ifaces::delta(ptx, tx) as f64 * 8.0);
                }
            }
            self.ifaces = list
                .into_iter()
                .filter(|f| {
                    f.kind != vergence_net::ifaces::Kind::Loopback && !vergence_net::ifaces::is_virtual(&f.name)
                })
                .collect();
        }
        if self.page == Page::Graphics {
            self.gpu_info = self.gpus.iter().map(|g| vergence_sysinfo::gpu_details(&g.slot)).collect();
        }
        // The slower ones every five seconds; `df` on a thread of its own,
        // one at a time, its answer taken at the next sample (a mount not
        // answering: the last list kept). The first is waited for a moment,
        // so the window opens with the disks' figures in it.
        if self.tick.is_multiple_of(5) && !self.fs_asking.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let (fresh, asking) = (self.fs_fresh.clone(), self.fs_asking.clone());
            std::thread::spawn(move || {
                if let Some(fs) = vergence_sysinfo::file_systems() {
                    *fresh.lock().unwrap_or_else(|e| e.into_inner()) = Some(fs);
                }
                asking.store(false, std::sync::atomic::Ordering::SeqCst);
            });
            if self.tick == 0 {
                let until = std::time::Instant::now() + std::time::Duration::from_millis(300);
                while self.fs_asking.load(std::sync::atomic::Ordering::SeqCst) && std::time::Instant::now() < until {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
        }
        if let Some(fs) = self.fs_fresh.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.fs = fs;
        }
        if self.tick.is_multiple_of(5) {
            self.gpus = vergence_power::gpus();
            self.power = vergence_power::power();
        }
        self.tick += 1;
    }

    fn group(&self, t: &Theme, title: Option<&str>, rows: Vec<Element<Msg>>) -> Element<Msg> {
        let mut inner = Vec::new();
        for (i, r) in rows.into_iter().enumerate() {
            if i > 0 {
                inner.push(panel(rule()).padding(Padding::hv(0.0, 12.0)).width(Length::FILL));
            }
            inner.push(r);
        }
        let card = panel(column(inner).width(Length::FILL)).color(t.card).radius(10.0).padding(2.0).width(Length::FILL);
        match title {
            Some(h) => column(vec![label(h).size(12.0).dim().weight(600), card]).spacing(6.0).width(Length::FILL),
            None => card,
        }
    }

    fn line(name: &str, value: String) -> Element<Msg> {
        panel(
            row(vec![label(name).width(Length::FILL), label(value).dim().align(Align::End)])
                .spacing(16.0)
                .align(Align::Center)
                .width(Length::FILL),
        )
        .padding(Padding::hv(8.0, 12.0))
        .width(Length::FILL)
    }

    fn wide(child: Element<Msg>) -> Element<Msg> {
        panel(child).padding(Padding::hv(10.0, 12.0)).width(Length::FILL)
    }

    /// The shape to draw: the system's, or, where it says nothing or its
    /// count disagrees with the processors read (one taken offline), each
    /// processor on its own.
    fn shape(&self) -> Topology {
        if self.topo.threads() == self.loads.len().max(self.ticks.len()) && self.topo.threads() > 0 {
            return self.topo.clone();
        }
        let n = self.ticks.len();
        let clusters = (0..n)
            .map(|i| vergence_sysinfo::Cluster { cores: vec![vergence_sysinfo::Core { threads: vec![i], id: None }] })
            .collect();
        Topology { sections: vec![vergence_sysinfo::Section { kind: CoreKind::Plain, clusters }] }
    }

    fn save_splits(&self) {
        if let Some(p) = splits_path() {
            let _ = vergence_config::write_private(&p, splits_text(&self.splits).as_bytes());
        }
    }

    /// A point that says where it is drawn: the end of what the graphs
    /// must show.
    fn fit_mark(&self) -> Element<Msg> {
        let at = self.fit_at.clone();
        drawing(move |_, _, r: Rect, _| at.set(Some(r.y))).width(Length::FILL).height(Length::Fixed(1.0))
    }

    /// The graphs' height above the list: as pulled; else just enough for
    /// what they must show (measured as last drawn), the list keeping
    /// LIST_MIN; when it is not in sight, as much as that allows.
    fn graphs_height(&self, room: f32, t: &Theme) -> f32 {
        if let Some(s) = self.splits.get(&self.page) {
            return room * s;
        }
        let top = vergence_widgets::toolbar::HEIGHT + t.top;
        let most = (room - LIST_MIN).max(60.0);
        if let Some(h) = self.fitted.get() {
            return h.clamp(60.0, most);
        }
        // Until measured (a new page, a new width), all they may: the mark
        // is then drawn where it is and the graphs fit to it, once, from an
        // unscrolled place (its place in the graphs' content, plus the
        // page's bottom padding).
        match self.fit_at.get() {
            Some(y) if self.graphs_scrolled == 0.0 => {
                let h = y - top + 16.0;
                self.fitted.set(Some(h));
                h.clamp(60.0, most)
            }
            _ => most,
        }
    }

    fn sort_of(&self, l: procview::List) -> (procview::Col, bool) {
        self.sorts.get(&l).copied().unwrap_or_else(|| procview::first_sort(l))
    }

    /// Whether the chip has two kinds of core (the Cores columns' worth).
    fn hybrid(&self) -> bool {
        self.topo.sections.iter().any(|s| s.kind == CoreKind::Efficiency)
    }

    fn list_view(&self, l: procview::List, t: &Theme) -> Element<Msg> {
        // The list's width: the window's, less its margins, the scroll
        // bar's room and the details pane.
        let pane = if self.show_details { procview::PANE_W + 8.0 } else { 0.0 };
        let cols = procview::fit(procview::columns(l, self.hybrid()), self.win_w - 16.0 - 14.0 - pane);
        let sort = self.sort_of(l);
        let shown = procview::Shown { cols: &cols, sort, search: &self.search, kernel: self.kernel, tree: self.tree };
        let rows = procview::rows(&self.procs, &shown);
        let n = rows.len();
        let head = procview::head(&cols, sort, Msg::Sort);
        let body =
            procview::body(Rc::new(rows), Rc::new(cols), self.icons.clone(), t, self.selected, Msg::Select, Msg::Menu);
        let list =
            procview::section(head, body, procview::status(&self.procs, n, self.kernel, !self.search.is_empty()), t);
        if !self.show_details {
            return list;
        }
        let p = self.selected.and_then(|pid| self.procs.iter().find(|p| p.pid == pid));
        let parent = p.and_then(|p| self.procs.iter().find(|q| q.pid == p.ppid));
        let d = self.proc_details.as_ref().filter(|(pid, _)| Some(*pid) == self.selected).map(|(_, d)| d);
        let controls = procview::PaneControls {
            select: &Msg::Select,
            act: &Msg::Act,
            asking: self.asking,
            yes: Msg::Yes,
            no: Msg::No,
            said: &self.said,
        };
        let pane = procview::pane(p, d, parent, self.hybrid(), &controls, t);
        row(vec![list, pane]).spacing(8.0).width(Length::FILL).height(Length::FILL)
    }

    /// What the bus thread heard: the server's GPU use (metered here, as the
    /// reader meters the others') put on its row, and the apps' icons by
    /// their processes.
    fn hear_bus(&mut self) {
        let (gpu, apps) = match self.bus_in.lock() {
            Ok(mut o) => (o.server_gpu.take(), o.apps.take()),
            Err(_) => return,
        };
        if let Some((pid, clients)) = gpu {
            let mut meter = match self.server_gpu.take() {
                Some((p, m, _)) if p == pid => Some(m),
                _ => None,
            };
            let secs = meter.is_some().then_some(1.0);
            let m = meter.get_or_insert_with(Default::default);
            let used = m.update(&clients, secs);
            self.server_gpu = meter.map(|m| (pid, m, used));
        }
        if let Some((pid, _, Some(used))) = &self.server_gpu
            && let Some(p) = self.procs.iter_mut().find(|p| p.pid == *pid && p.gpu.is_none())
        {
            p.gpu = Some(used.clone());
        }
        if let Some(apps) = apps {
            let mut icons = HashMap::new();
            for a in apps.iter().filter(|a| a.icon_side > 0) {
                let side = a.icon_side as u32;
                let img = Arc::new(vergence_scene::Image { width: side, height: side, rgba: a.icon.clone() });
                for p in &a.pids {
                    icons.insert(*p, img.clone());
                }
            }
            self.icons = Rc::new(icons);
        }
    }

    /// A process row's right-click menu: what the details pane offers (the
    /// signals, the priority) without finding the pane first, and what a
    /// process list's menu has elsewhere (copy, its program's folder).
    /// A kernel thread can only be looked at and copied.
    fn row_menu(&self, pid: u32) -> Vec<vergence_protocol::window::MenuLine> {
        let Some(p) = self.procs.iter().find(|p| p.pid == pid) else { return Vec::new() };
        let place = vergence_actions::Place { monitor: true, htop: self.htop, ..Default::default() };
        vergence_actions::menu_lines(vergence_actions::process_lines(&menu_proc(p), place), ROW)
    }

    /// A line of the row's menu, on the chosen process. What ends a process
    /// asks first, in the details pane, which opens for it.
    fn row_command(&mut self, id: u32, window: &mut Window) {
        use vergence_actions::Act;
        let Some(p) = self.selected.and_then(|pid| self.procs.iter().find(|p| p.pid == pid)).cloned() else { return };
        match id.checked_sub(ROW).and_then(Act::from_id) {
            Some(Act::Change(a)) => {
                if a.ends() {
                    // The question shows in the pane: open it.
                    if !self.show_details {
                        self.show_details = true;
                        self.read_details();
                    }
                    self.asking = Some(a);
                } else {
                    self.act(a);
                }
            }
            Some(Act::Details) => {
                self.show_details = true;
                self.read_details();
            }
            Some(Act::CopyPid) => window.copy(&p.pid.to_string()),
            Some(Act::CopyName) => window.copy(&p.name),
            Some(Act::CopyCommand) => window.copy(&p.command),
            Some(Act::ShowProgram) => {
                if let Some(path) = vergence_dm::elevate::program_path(p.pid)
                    && let Err(e) = std::process::Command::new("vergence-files").arg(&path).spawn()
                {
                    self.said = format!("Could not open Files: {e}.");
                }
            }
            Some(Act::Htop) => {
                if let Err(e) =
                    std::process::Command::new("vergence-term").args(["-e", "htop", "-p", &p.pid.to_string()]).spawn()
                {
                    self.said = format!("Could not open Terminal: {e}.");
                }
            }
            // The other kinds' lines, and a process's elsewhere: never in this menu.
            _ => {}
        }
    }

    /// Does `a` to the chosen process: the person's own at once, anyone
    /// else's (or a priority above the one it has) through the elevation
    /// prompt, whose answer comes later from a thread.
    fn act(&mut self, a: procview::Act) {
        use vergence_actions::Outcome;
        let Some(p) = self.selected.and_then(|pid| self.procs.iter().find(|p| p.pid == pid)) else { return };
        let words = match vergence_actions::change(&menu_proc(p), a, self.my_uid) {
            Outcome::Done(said) | Outcome::Failed(said) => {
                self.said = said;
                return;
            }
            Outcome::Ask(words) => words,
        };
        self.said = "Waiting for your answer at the prompt…".into();
        let (out, waker) = (self.said_in.clone(), self.waker.clone());
        let _ = std::thread::Builder::new().name("elevate".into()).spawn(move || {
            let said = vergence_actions::elevated(&words);
            if let Ok(mut o) = out.lock() {
                *o = Some(said);
            }
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    /// The selected process's details, while the pane shows.
    fn read_details(&mut self) {
        self.proc_details = match (self.show_details, self.selected) {
            (true, Some(pid)) => Some((pid, self.kinds.details(pid))),
            _ => None,
        };
    }

    /// The pages this machine has: Power only with a battery or a mains
    /// reading.
    fn pages(&self) -> Vec<(Page, &'static str)> {
        PAGES
            .into_iter()
            .filter(|&(p, _)| p != Page::Power || !self.power.batteries.is_empty() || self.power.on_mains.is_some())
            .collect()
    }

    /// CPU-Z's first page, as far as any user may read it.
    fn cpu_detail_rows(&self) -> Vec<Element<Msg>> {
        let d = &self.details;
        let none = || "not available on this system".to_string();
        let mut rows = Vec::new();
        if let (Some(f), Some(m)) = (d.family, d.model) {
            let st = d.stepping.unwrap_or(0);
            if let Some(name) = vergence_sysinfo::codename(&d.vendor, f, m, st) {
                rows.push(Hardware::line("Design", name.to_string()));
            }
            rows.push(Hardware::line(
                "Family, model, stepping",
                format!("{f}, {m} ({m:X}h), {}", d.stepping.map_or("—".into(), |s| s.to_string())),
            ));
        } else {
            rows.push(Hardware::line("Family, model, stepping", none()));
        }
        if !d.microcode.is_empty() {
            rows.push(Hardware::line("Microcode", d.microcode.clone()));
        }
        let shape = self.shape();
        let many = d.kinds.len() > 1;
        for k in &d.kinds {
            let who = match k.kind {
                CoreKind::Performance => "Performance cores",
                CoreKind::Efficiency => "Efficiency cores",
                CoreKind::Plain => "",
            };
            let ghz = |mhz: u32| format!("{:.1} GHz", mhz as f64 / 1000.0);
            let clock = match (k.base_mhz, k.max_mhz) {
                (Some(b), Some(m)) => format!("{} base, up to {}", ghz(b), ghz(m)),
                (None, Some(m)) => format!("up to {}", ghz(m)),
                (Some(b), None) => format!("{} base", ghz(b)),
                _ => none(),
            };
            rows.push(Hardware::line(&if many { format!("Clock, {who}") } else { "Clock".into() }, clock));
            if !k.caches.is_empty() {
                let per_core = shape
                    .sections
                    .iter()
                    .find(|s| s.kind == k.kind)
                    .and_then(|s| s.clusters.first()?.cores.first())
                    .map_or(1, |c| c.threads.len().max(1));
                let all = shape.threads();
                let caches = cache_text(&k.caches, per_core, all);
                rows.push(Hardware::line(&if many { format!("Caches, {who}") } else { "Caches".into() }, caches));
            }
        }
        let sets = vergence_sysinfo::instruction_sets(&d.flags);
        rows.push(Hardware::wide(
            column(vec![
                label("Instruction sets"),
                label(if sets.is_empty() { none() } else { sets.join(", ") }).dim().wrap().width(Length::FILL),
            ])
            .spacing(4.0)
            .width(Length::FILL),
        ));
        if !d.driver.is_empty() {
            let how = if d.governor.is_empty() { d.driver.clone() } else { format!("{}, {}", d.driver, d.governor) };
            rows.push(Hardware::line("Clock control", how));
        }
        rows
    }

    fn ht_word(&self) -> &'static str {
        vergence_sysinfo::ht_word(&self.model)
    }

    /// The Cores line, in the words About uses too (vergence-sysinfo).
    fn cores_text(&self) -> String {
        vergence_sysinfo::cores_text(&self.shape(), &self.model)
    }

    /// A core's own temperature and the sensor's name: Linux's coretemp
    /// names each by the core's number ("coretemp Core 32"); FreeBSD gives
    /// one per processor ("CPU 3"), so a core is its hottest thread. None
    /// where the chip reports only the whole package (AMD's Tctl).
    fn core_temp(&self, c: &vergence_sysinfo::Core) -> Option<(f32, Vec<String>)> {
        let names: Vec<String> = match c.id {
            Some(id) => vec![format!("coretemp Core {id}")],
            None => c.threads.iter().map(|i| format!("CPU {i}")).collect(),
        };
        let hottest = self
            .temps
            .iter()
            .filter(|tp| names.contains(&tp.what))
            .map(|tp| tp.celsius)
            .fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))))?;
        Some((hottest, names))
    }

    /// The sensors the core tiles show, left out of the Temperatures list.
    fn tiled_temps(&self) -> Vec<String> {
        self.shape()
            .sections
            .iter()
            .flat_map(|s| &s.clusters)
            .flat_map(|c| &c.cores)
            .filter_map(|c| self.core_temp(c).map(|(_, n)| n))
            .flatten()
            .collect()
    }

    /// Each kind of core a card; in it a tile per cluster (a Performance
    /// core alone, Efficiency cores in their fours), in a tile a graph per
    /// thread, the threads of one core close together.
    fn core_grid(&self, t: &Theme) -> Vec<Element<Msg>> {
        let shape = self.shape();
        let mut out = Vec::new();
        for sec in &shape.sections {
            let (title, prefix) = match sec.kind {
                CoreKind::Performance => ("Performance cores", "P"),
                CoreKind::Efficiency => ("Efficiency cores", "E"),
                CoreKind::Plain => ("Each core", ""),
            };
            let mut n = 0usize;
            let mut tiles: Vec<Element<Msg>> = Vec::new();
            for cl in &sec.clusters {
                let first = n + 1;
                n += cl.cores.len();
                let name = match (prefix, cl.cores.len()) {
                    ("", 1) => format!("Core {first}"),
                    ("", _) => format!("Cores {first}–{n}"),
                    (p, 1) => format!("{p}{first}"),
                    (p, _) => format!("{p}{first}–{p}{n}"),
                };
                tiles.push(self.tile(t, &name, cl, sec.kind));
            }
            let threads: usize = sec.clusters.iter().flat_map(|c| &c.cores).map(|c| c.threads.len()).sum();
            // Like the Cores line: "Performance cores: 8 (Hyper-Threading), 16 Threads".
            let heading = if threads == n {
                format!("{title}: {n}")
            } else {
                format!("{title}: {n} ({}), {threads} Threads", self.ht_word())
            };
            out.push(self.group(
                t,
                Some(&heading),
                vec![Hardware::wide(row(tiles).spacing(10.0).wrap().width(Length::FILL))],
            ));
        }
        out
    }

    fn tile(&self, t: &Theme, name: &str, cl: &vergence_sysinfo::Cluster, kind: CoreKind) -> Element<Msg> {
        let load = |i: usize| self.loads.get(i).copied().unwrap_or(0.0) as f64 * 100.0;
        let all: Vec<usize> = cl.cores.iter().flat_map(|c| c.threads.iter().copied()).collect();
        let avg = all.iter().map(|&i| load(i)).sum::<f64>() / all.len().max(1) as f64;
        let any_temps = self
            .shape()
            .sections
            .iter()
            .flat_map(|s| &s.clusters)
            .flat_map(|c| &c.cores)
            .any(|c| self.core_temp(c).is_some());
        let cores: Vec<Element<Msg>> = cl
            .cores
            .iter()
            .map(|c| {
                let n = c.threads.len() as f32;
                let core_w = n * GRAPH_W + (n - 1.0).max(0.0) * THREAD_GAP;
                let graphs = row(c
                    .threads
                    .iter()
                    .map(|&i| {
                        let hist: Vec<f64> =
                            self.thread_hist.get(i).map(|h| h.iter().copied().collect()).unwrap_or_default();
                        column(vec![
                            thread_graph(hist).width(Length::Fixed(GRAPH_W)),
                            label(format!("{:.0}%", load(i)))
                                .size(10.0)
                                .dim()
                                .align(Align::Center)
                                .width(Length::Fixed(GRAPH_W)),
                        ])
                        .spacing(2.0)
                        .name(format!("Processor {}", i + 1))
                    })
                    .collect())
                .spacing(THREAD_GAP);
                if !any_temps {
                    return graphs;
                }
                let temp = self.core_temp(c).map_or("—".to_string(), |(v, _)| format!("{v:.0} °C"));
                column(vec![graphs, label(temp).size(10.0).align(Align::Center).width(Length::Fixed(core_w))])
                    .spacing(1.0)
            })
            .collect();
        let graphs = all.len() as f32;
        let w = graphs * GRAPH_W
            + (graphs - cl.cores.len() as f32) * THREAD_GAP
            + (cl.cores.len() as f32 - 1.0).max(0.0) * CORE_GAP
            + 2.0 * TILE_PAD;
        panel(
            column(vec![
                // One graph wide (a core of one thread): the name alone, its
                // load already under the graph (the two did not fit).
                row(vec![
                    // The kind's color: the grid is the list's legend.
                    match procview::kind_color(kind, t) {
                        Some(c) => label(name.to_string()).size(11.0).weight(700).color(c).width(Length::FILL),
                        None => label(name.to_string()).size(11.0).weight(600).width(Length::FILL),
                    },
                    if all.len() > 1 {
                        label(format!("{avg:.0}%")).size(11.0).dim()
                    } else {
                        vergence_widgets::space()
                    },
                ])
                .width(Length::FILL),
                row(cores).spacing(CORE_GAP),
            ])
            .spacing(5.0)
            .width(Length::FILL),
        )
        .color(t.page)
        .radius(8.0)
        .padding(TILE_PAD)
        .width(Length::Fixed(w))
        .name(name)
    }

    fn page_view(&self, t: &Theme) -> Vec<Element<Msg>> {
        let cpu_now = self.cpu_hist.back().copied().unwrap_or(0.0);
        match self.page {
            Page::Processors => {
                // The cores first: on a chip with many, what the list must
                // not cover; then the processor's box, the graphs' height
                // fitting to just under it (view()); the details below.
                let mut v = self.core_grid(t);
                v.push(self.group(
                    t,
                    None,
                    vec![
                            Hardware::line("Processor", self.model.clone()),
                            Hardware::line("Cores", self.cores_text()),
                            Hardware::line("Busy now", format!("{cpu_now:.0}%")),
                            Hardware::line(
                                "Clock",
                                self.mhz.map_or("—".into(), |m| format!("{:.2} GHz", m as f64 / 1000.0)),
                            ),
                            Hardware::wide(
                                column(vec![
                                    label("The last minute").size(11.0).dim(),
                                    chart(vec![self.cpu_hist.iter().copied().collect()], Some(100.0), SLOTS, 70.0),
                                ])
                                .spacing(4.0)
                                .width(Length::FILL),
                            ),
                        ],
                ));
                v.push(self.fit_mark());
                v.push(self.group(t, Some("Details"), self.cpu_detail_rows()));
                let tiled = self.tiled_temps();
                let mut left: Vec<&Temp> = self.temps.iter().filter(|tp| !tiled.contains(&tp.what)).collect();
                // The processor's own first: the number most people look for.
                left.sort_by_key(|tp| !tp.what.starts_with("coretemp Package"));
                let names = plain_names(&left.iter().map(|tp| tp.what.as_str()).collect::<Vec<_>>());
                let rest: Vec<Element<Msg>> =
                    left.iter().zip(&names).map(|(tp, n)| Hardware::line(n, format!("{:.0} °C", tp.celsius))).collect();
                if !rest.is_empty() {
                    v.push(self.group(
                        t,
                        Some(if tiled.is_empty() { "Temperatures" } else { "Other temperatures" }),
                        rest,
                    ));
                }
                v
            }
            Page::Memory => {
                let m = &self.mem;
                let mut rows = vec![
                    Hardware::wide(
                        column(vec![
                            row(vec![
                                label(format!("{} used of {}", bytes_text(m.used()), bytes_text(m.total)))
                                    .width(Length::FILL),
                            ])
                            .width(Length::FILL),
                            meter(if m.total > 0 { m.used() as f64 / m.total as f64 } else { 0.0 }, 10.0)
                                .width(Length::FILL),
                        ])
                        .spacing(6.0)
                        .width(Length::FILL),
                    ),
                    Hardware::line("Free for programs", bytes_text(m.available)),
                    Hardware::line("Cache", bytes_text(m.cached)),
                ];
                if m.swap_total > 0 {
                    rows.push(Hardware::line(
                        "Swap used",
                        format!("{} of {}", bytes_text(m.swap_total - m.swap_free), bytes_text(m.swap_total)),
                    ));
                }
                rows.push(Hardware::wide(
                    column(vec![
                        label("Used, the last minute").size(11.0).dim(),
                        chart(vec![self.mem_hist.iter().copied().collect()], Some(100.0), SLOTS, 70.0),
                    ])
                    .spacing(4.0)
                    .width(Length::FILL),
                ));
                vec![self.group(t, None, rows)]
            }
            Page::Storage => {
                let mut v: Vec<Element<Msg>> = self
                    .fs
                    .iter()
                    .map(|f| {
                        let used = f.total.saturating_sub(f.free);
                        self.group(
                            t,
                            Some(&f.mount),
                            vec![Hardware::wide(
                                column(vec![
                                    row(vec![
                                        label(format!("{} free of {}", bytes_text(f.free), bytes_text(f.total)))
                                            .width(Length::FILL),
                                        label(f.source.clone()).size(11.0).dim(),
                                    ])
                                    .spacing(8.0)
                                    .width(Length::FILL),
                                    meter(used as f64 / f.total.max(1) as f64, 10.0).width(Length::FILL),
                                ])
                                .spacing(6.0)
                                .width(Length::FILL),
                            )],
                        )
                    })
                    .collect();
                if !self.io.is_empty() {
                    let (r, w) =
                        (self.io_hist.0.back().copied().unwrap_or(0.0), self.io_hist.1.back().copied().unwrap_or(0.0));
                    v.push(self.group(
                        t,
                        Some("Disks, all together"),
                        vec![
                            Hardware::line("Reading", format!("{}/s", bytes_text(r as u64))),
                            Hardware::line("Writing", format!("{}/s", bytes_text(w as u64))),
                            Hardware::wide(chart(
                                vec![
                                    self.io_hist.0.iter().copied().collect(),
                                    self.io_hist.1.iter().copied().collect(),
                                ],
                                None,
                                SLOTS,
                                60.0,
                            )),
                        ],
                    ));
                }
                v
            }
            Page::Network => self
                .ifaces
                .iter()
                .map(|f| {
                    let h = self.net_hist.get(&f.name);
                    let rate = |v: Option<&VecDeque<f64>>| rate_text(v.and_then(|q| q.back().copied()).unwrap_or(0.0));
                    let mut rows =
                        vec![Hardware::line("Connected", if f.carrier { "Yes".into() } else { "No".into() })];
                    for (a, p) in &f.addrs {
                        rows.push(Hardware::line(
                            if a.is_ipv4() { "Address" } else { "IPv6 address" },
                            format!("{a}/{p}"),
                        ));
                    }
                    if let Some(s) = f.speed_mbps {
                        rows.push(Hardware::line(
                            "Link",
                            if s >= 1000 { format!("{} Gb/s", s as f64 / 1000.0) } else { format!("{s} Mb/s") },
                        ));
                    }
                    rows.push(Hardware::line("In", rate(h.map(|h| &h.0))));
                    rows.push(Hardware::line("Out", rate(h.map(|h| &h.1))));
                    if let Some(h) = h {
                        rows.push(Hardware::wide(chart(
                            vec![h.0.iter().copied().collect(), h.1.iter().copied().collect()],
                            None,
                            SLOTS,
                            50.0,
                        )));
                    }
                    self.group(t, Some(&format!("{} ({})", f.name, kind_word(f))), rows)
                })
                .collect(),
            Page::Graphics => {
                let v: Vec<Element<Msg>> = self
                    .gpus
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        let d = self.gpu_info.get(i).cloned().unwrap_or_default();
                        let mut rows =
                            vec![Hardware::line("Driver", g.driver.clone()), Hardware::line("Slot", g.slot.clone())];
                        // sysfs's reading (Linux), else the listing's own (FreeBSD's sysctls).
                        let pci = if !d.pci_id.is_empty() && d.pci_id != ":" { &d.pci_id } else { &g.pci_id };
                        if !pci.is_empty() {
                            rows.push(Hardware::line("PCI ID", pci.clone()));
                        }
                        match (d.clock_mhz, d.max_mhz) {
                            (Some(c), Some(m)) => rows.push(Hardware::line("Clock", format!("{c} MHz, up to {m} MHz"))),
                            (Some(c), None) => rows.push(Hardware::line("Clock", format!("{c} MHz"))),
                            (None, Some(m)) => rows.push(Hardware::line("Clock", format!("up to {m} MHz"))),
                            _ => {}
                        }
                        match (d.vram, d.vram_used) {
                            (Some(b), Some(u)) => rows.push(Hardware::line(
                                "Its own memory",
                                format!("{} used of {}", bytes_text(u), bytes_text(b)),
                            )),
                            (Some(b), None) => rows.push(Hardware::line("Its own memory", bytes_text(b))),
                            _ => {}
                        }
                        if let Some(p) = d.busy_percent {
                            rows.push(Hardware::line("Busy", format!("{p} %")));
                        }
                        for (label, c) in &d.sensors.temps {
                            rows.push(Hardware::line(&gpu_temp_word(label), format!("{c:.0} °C")));
                        }
                        if let Some(w) = d.sensors.watts {
                            rows.push(Hardware::line("Power", format!("{w:.1} W")));
                        }
                        if let Some(r) = d.sensors.fan_rpm {
                            rows.push(Hardware::line(
                                "Fan",
                                if r == 0 { "Stopped".into() } else { format!("{r} RPM") },
                            ));
                        }
                        self.group(
                            t,
                            Some(&g.vendor),
                            rows.into_iter()
                                .chain([Hardware::line(
                                    "Awake",
                                    match g.awake {
                                        Some(true) => "Yes".into(),
                                        Some(false) => "Asleep".into(),
                                        None => "—".into(),
                                    },
                                )])
                                .collect(),
                        )
                    })
                    .collect();
                // Each card's temperatures are in its own group now (its
                // hwmon, read with the card), so no separate list here.
                v
            }
            // The list alone (view()).
            Page::All => Vec::new(),
            Page::Power => {
                let mut v = vec![self.group(
                    t,
                    None,
                    vec![Hardware::line(
                        "Mains power",
                        match self.power.on_mains {
                            Some(true) => "Connected".into(),
                            Some(false) => "Not connected".into(),
                            None => "—".into(),
                        },
                    )],
                )];
                for b in &self.power.batteries {
                    let mut rows = vec![Hardware::wide(
                        column(vec![
                            label(format!("{}%  {:?}", b.percent.unwrap_or(0), b.state)),
                            meter(b.percent.unwrap_or(0) as f64 / 100.0, 10.0).width(Length::FILL),
                        ])
                        .spacing(6.0)
                        .width(Length::FILL),
                    )];
                    if let Some(w) = b.watts {
                        rows.push(Hardware::line("Power", format!("{w:.1} W")));
                    }
                    if let Some(m) = b.minutes {
                        rows.push(Hardware::line("Time left", vergence_power::duration_text(m)));
                    }
                    if let Some(h) = b.health() {
                        rows.push(Hardware::line("Health", format!("{h}% of new")));
                    }
                    if let Some(c) = b.cycles {
                        rows.push(Hardware::line("Cycles", c.to_string()));
                    }
                    if !b.model.is_empty() {
                        rows.push(Hardware::line("Model", b.model.clone()));
                    }
                    v.push(self.group(t, Some(&b.name), rows));
                }
                v
            }
        }
    }
}

/// A kind of core's caches in words: "L1 48 KB data + 32 KB instruction per
/// core · L2 2 MB per core · L3 36 MB shared". A cache shared by a core's
/// threads is "per core", by all of them "shared", else "per N cores".
fn cache_text(caches: &[vergence_sysinfo::Cache], per_core: usize, all: usize) -> String {
    let size = |b: u64| {
        if b >= 1 << 20 { format!("{} MB", b >> 20) } else { format!("{} KB", b >> 10) }
    };
    let whose = |shared: usize| {
        if shared >= all && all > per_core {
            "shared".to_string()
        } else if shared <= per_core {
            "per core".to_string()
        } else {
            format!("per {} cores", shared / per_core)
        }
    };
    let mut levels: Vec<u32> = caches.iter().map(|c| c.level).collect();
    levels.dedup();
    levels
        .iter()
        .map(|&l| {
            let at: Vec<&vergence_sysinfo::Cache> = caches.iter().filter(|c| c.level == l).collect();
            let parts: Vec<String> = at
                .iter()
                .map(|c| match c.kind.as_str() {
                    "Data" => format!("{} data", size(c.bytes)),
                    "Instruction" => format!("{} instruction", size(c.bytes)),
                    _ => size(c.bytes),
                })
                .collect();
            format!("L{l} {} {}", parts.join(" + "), whose(at[0].shared_by))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A card's temperature label in words: amdgpu's "edge" is the one most
/// tools call the GPU's temperature, "junction" its hottest spot, "mem" its
/// memory; nouveau gives no label.
fn gpu_temp_word(label: &str) -> String {
    match label {
        "" | "edge" => "Temperature".into(),
        "junction" => "Hottest spot".into(),
        "mem" => "Memory temperature".into(),
        other => format!("Temperature ({other})"),
    }
}

/// A sensor's name in words, from its driver's ("spd5118" is a memory
/// module's, "acpitz" the board's ACPI thermal zone); names it does not know
/// stay as the driver gives them. Repeats are numbered: "Memory module 1",
/// "Memory module 2".
fn plain_name(what: &str) -> String {
    let (drv, rest) = what.split_once(' ').unwrap_or((what, ""));
    let word = match drv {
        "coretemp" if rest.starts_with("Package") => return "Processor package".into(),
        "k10temp" | "zenpower" => return format!("Processor {}", rest).trim().into(),
        "spd5118" | "jc42" => "Memory module",
        "acpitz" => "Motherboard",
        "nvme" => {
            return match rest {
                "Composite" | "" => "Drive (NVMe)".into(),
                r => format!("Drive (NVMe), {}", r.to_lowercase()),
            };
        }
        "iwlwifi_1" | "iwlwifi" => "Wi-Fi",
        "pch_cannonlake" | "pch_cometlake" | "pch_alderlake" | "pch_raptorlake" => "Chipset",
        _ => return what.into(),
    };
    if rest.is_empty() { word.into() } else { format!("{word} {rest}") }
}

fn plain_names(whats: &[&str]) -> Vec<String> {
    let names: Vec<String> = whats.iter().map(|w| plain_name(w)).collect();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    names
        .iter()
        .map(|n| {
            if names.iter().filter(|m| *m == n).count() < 2 {
                return n.clone();
            }
            let k = seen.entry(n.as_str()).or_insert(0);
            *k += 1;
            format!("{n} {k}")
        })
        .collect()
}

/// One thread's last minute, 0 to 100, as a filled graph on a faint ground
/// (Task Manager's small graphs, drawn sharp at any scale).
fn thread_graph(hist: Vec<f64>) -> Element<Msg> {
    drawing(move |scene, _, r, t| {
        scene.fill_rounded(r, 3.0, Color::rgba(t.dim.r, t.dim.g, t.dim.b, 28));
        if hist.is_empty() {
            return;
        }
        let step = r.w / (SLOTS - 1) as f32;
        let y_of = |v: f64| r.y + r.h - (v / 100.0).clamp(0.0, 1.0) as f32 * r.h;
        let x0 = r.x + r.w - step * (hist.len() - 1) as f32;
        let fill = Color::rgba(t.accent.r, t.accent.g, t.accent.b, 70);
        for (i, v) in hist.iter().enumerate() {
            let x = (x0 + step * i as f32 - step / 2.0).max(r.x);
            let y = y_of(*v);
            scene.fill(Rect::new(x, y, (step).min(r.x + r.w - x), r.y + r.h - y), fill);
        }
        for (i, p) in hist.windows(2).enumerate() {
            scene.line(
                Point::new(x0 + step * i as f32, y_of(p[0])),
                Point::new(x0 + step * (i + 1) as f32, y_of(p[1])),
                1.2,
                t.accent,
            );
        }
    })
    .height(Length::Fixed(GRAPH_H))
}

fn kind_word(f: &vergence_net::ifaces::Iface) -> &'static str {
    match f.kind {
        vergence_net::ifaces::Kind::WiFi => "Wi-Fi",
        vergence_net::ifaces::Kind::Wired => "cable",
        vergence_net::ifaces::Kind::Phone => "phone",
        vergence_net::ifaces::Kind::Loopback => "this computer",
    }
}

/// Bits a second in words.
fn rate_text(bits: f64) -> String {
    if bits >= 1e9 {
        format!("{:.1} Gb/s", bits / 1e9)
    } else if bits >= 1e6 {
        format!("{:.1} Mb/s", bits / 1e6)
    } else if bits >= 1e3 {
        format!("{:.0} kb/s", bits / 1e3)
    } else {
        format!("{bits:.0} b/s")
    }
}

impl Program for Hardware {
    type Message = Msg;

    fn title(&self) -> String {
        "System Monitor".into()
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    fn theme(&self) -> Theme {
        Theme::from_desktop(&self.desktop, false, "[hardware]")
    }

    fn bar_style(&self) -> Option<BarStyle> {
        Some(vergence_ui::bar_style_setting(&self.desktop, "[hardware]", BarStyle::Light))
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        use vergence_widgets::toolbar::{Icon, flexible, group, tabs, toggle, toolbar};
        let pages = self.pages();
        let chosen = pages.iter().position(|(p, _)| *p == self.page).unwrap_or(0);
        let search = vergence_widgets::field(self.search.clone(), Msg::Search)
            .placeholder("Search")
            .search()
            .width(Length::Fixed(170.0))
            .name("Search processes");
        let bar = toolbar(
            vec![
                group(vec![
                    toggle(Icon::Tree, "Tree view", self.tree, Msg::Tree),
                    toggle(Icon::Info, "Process details", self.show_details, Msg::Details),
                ]),
                flexible(),
                tabs(pages.iter().map(|&(p, n)| (n, Msg::Go(p))).collect(), chosen, t),
                flexible(),
                search,
            ],
            t,
        );
        let title = pages.get(chosen).map_or("", |&(_, n)| n);
        let graphs = || {
            let mut parts = self.page_view(t);
            if self.page != Page::Processors {
                parts.push(self.fit_mark());
            }
            scroll(
                panel(column(parts).spacing(16.0).width(Length::FILL))
                    .padding(Padding { top: 16.0, bottom: 16.0, left: 22.0, right: 22.0 })
                    .width(Length::FILL),
            )
            .name(title)
        };
        let content = match list_of(self.page) {
            None => graphs().width(Length::FILL).height(Length::FILL),
            Some(list) => {
                let list_el = self.list_view(list, t);
                if self.page == Page::All {
                    panel(list_el)
                        .padding(Padding { top: 6.0, bottom: 0.0, left: 8.0, right: 8.0 })
                        .height(Length::FILL)
                } else {
                    // The graphs above, the list below, the line between pulled.
                    let room = (self.win_h - vergence_widgets::toolbar::HEIGHT - t.top - 9.0).max(120.0);
                    let h = self.graphs_height(room, t).round().max(60.0);
                    self.room.set(room);
                    self.graphs_h.set(h);
                    column(vec![
                        graphs().width(Length::FILL).height(Length::Fixed(h)),
                        vergence_widgets::divider(vergence_widgets::Axis::Stack, "Height of the graphs", Msg::Divide),
                        panel(list_el).padding(Padding::hv(0.0, 8.0)).height(Length::FILL),
                    ])
                    .width(Length::FILL)
                    .height(Length::FILL)
                }
            }
        };
        column(vec![bar, content]).width(Length::FILL).height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Go(p) => {
                if p != self.page {
                    self.fit_at.set(None);
                    self.fitted.set(None);
                    self.graphs_scrolled = 0.0;
                }
                self.page = p;
            }
            Msg::Sort(c) => {
                if let Some(l) = list_of(self.page) {
                    let now = self.sort_of(l);
                    // Pressed again, the other way; a new column starts as
                    // its kind of column reads best (numbers largest first).
                    let next = if now.0 == c {
                        (c, !now.1)
                    } else {
                        (
                            c,
                            matches!(
                                c,
                                procview::Col::Name | procview::Col::User | procview::Col::State | procview::Col::Cores
                            ),
                        )
                    };
                    self.sorts.insert(l, next);
                }
            }
            Msg::Search(s) => self.search = s,
            Msg::Act(a) => {
                if a.ends() {
                    self.asking = Some(a);
                } else {
                    self.act(a);
                }
            }
            Msg::Yes => {
                if let Some(a) = self.asking.take() {
                    self.act(a);
                }
            }
            Msg::No => self.asking = None,
            Msg::Select(pid) => {
                if self.selected != Some(pid) {
                    self.asking = None;
                    self.said.clear();
                }
                self.selected = Some(pid);
                self.read_details();
            }
            Msg::Details => {
                self.show_details = !self.show_details;
                self.read_details();
            }
            Msg::Menu(pid) => {
                if self.selected != Some(pid) {
                    self.asking = None;
                    self.said.clear();
                }
                self.selected = Some(pid);
                self.read_details();
                let lines = self.row_menu(pid);
                if !lines.is_empty() {
                    window.menu(self.menu_at.0, self.menu_at.1, lines);
                }
            }
            Msg::Divide(e) => {
                use vergence_widgets::Pulled;
                // The graphs' share of the room, from the height they have
                // now, fitted or pulled.
                let room = self.room.get();
                match self.pull.apply(e, self.graphs_h.get(), 0.0, room * 0.85) {
                    Pulled::To(h) => {
                        self.splits.insert(self.page, h / room);
                    }
                    Pulled::Done(_) => self.save_splits(),
                    // Back to fitting what they must show.
                    Pulled::Reset => {
                        self.splits.remove(&self.page);
                        self.save_splits();
                    }
                    Pulled::Nothing => {}
                }
            }
            Msg::Tree => self.tree = !self.tree,
        }
        window.redraw();
    }

    /// A reading once a second, from a thread that only wakes the window.
    /// The processes are read there too (a busy machine's take some
    /// milliseconds), handed over, and the window woken.
    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        bus_thread(self.bus_in.clone(), waker.clone(), self.seen.clone());
        let topo = self.topo.clone();
        let out = self.procs_in.clone();
        let seen = self.seen.clone();
        std::thread::spawn(move || {
            let mut reader = vergence_sysinfo::procs::Processes::new(&topo);
            loop {
                seen.wait();
                let list = reader.sample();
                if let Ok(mut o) = out.lock() {
                    *o = Some(list);
                }
                waker.wake();
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }

    /// Not seen (minimized, or the session locked): the reading stops until it is seen
    /// again (the toolkit's [`Seen`]); then it begins at once. Nobody is looking at the
    /// graphs meanwhile, and a monitor that keeps the machine awake to draw what nobody sees
    /// is the thing it is there to find. The graphs show the time away as one step: the
    /// first reading back covers all of it.
    fn seen(&mut self, seen: bool, _window: &mut Window) {
        self.seen.set(seen);
    }

    fn woken(&mut self, _window: &mut Window) -> bool {
        // A second's readings once a second: two threads wake the window
        // each second (the processes, the server's GPU numbers), and a
        // reading for each wake read the sensors twice and gave the graphs
        // two points a second.
        if self.sampled.get().is_none_or(|t| t.elapsed() >= SAMPLE_EVERY) {
            self.sampled.set(Some(std::time::Instant::now()));
            self.sample();
        }
        if let Some(list) = self.procs_in.lock().ok().and_then(|mut o| o.take()) {
            self.procs = list;
        }
        self.hear_bus();
        if let Some(s) = self.said_in.lock().ok().and_then(|mut o| o.take()) {
            self.said = s;
        }
        if self.tick.is_multiple_of(3) {
            self.read_details();
        }
        true
    }

    /// The graphs' own scrolling, so the mark's place is read in their
    /// content.
    fn scrolled(&mut self, name: &str, offset: f32) {
        if self.pages().iter().any(|&(p, n)| p == self.page && n == name) {
            self.graphs_scrolled = offset;
        }
    }

    fn resized(&mut self, width: f32, height: f32) {
        // Another width wraps the core grid otherwise: measure again.
        if width != self.win_w {
            self.fit_at.set(None);
            self.fitted.set(None);
        }
        self.win_w = width;
        self.win_h = height;
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        let mut all =
            vec![C::role(1, Role::About), C::role(CMD_FIND, Role::Find), C::role(CMD_CLOSE, Role::CloseWindow)];
        for (i, (p, name)) in self.pages().into_iter().enumerate() {
            let keys = if i < 9 { format!("Ctrl+{}", i + 1) } else { String::new() };
            all.push(C::own(CMD_PAGE + i as u32, "View", name, &keys).checked(p == self.page));
        }
        all.push(C::own(CMD_TREE, "View", "Tree View", "Ctrl+T").checked(self.tree));
        all.push(C::own(CMD_KERNEL, "View", "Kernel Threads", "Ctrl+K").checked(self.kernel));
        all.push(C::own(CMD_DETAILS, "View", "Process Details", "Ctrl+I").checked(self.show_details));
        // The line between graphs and list back where it starts: just under
        // what the page's graphs must show (forgetting where it was pulled).
        all.push(C::own(CMD_FIT, "View", "Fit Graphs", ""));
        // htop, where it is installed: the terminal's process viewer, for
        // what this list does not do.
        if self.htop {
            all.push(C::own(CMD_HTOP, "View", "Open in htop", ""));
        }
        Some((false, all))
    }

    fn saw(&mut self, input: &vergence_widgets::Input) {
        if let vergence_widgets::Input::Button { pressed: true, button: vergence_ui::Button::Right, x, y, .. } = input {
            self.menu_at = (*x, *y);
        }
    }

    /// Escape lets go of the search.
    fn input(&mut self, input: &vergence_widgets::Input, _window: &mut Window) -> bool {
        if let vergence_widgets::Input::Key { sym: vergence_ui::sym::ESCAPE, pressed: true, modifiers: m, .. } = input
            && !m.ctrl
            && !m.alt
            && !m.logo
            && !self.search.is_empty()
        {
            self.search.clear();
            return true;
        }
        false
    }

    fn focus_to(&mut self) -> Option<Option<String>> {
        std::mem::take(&mut self.focus_search).then(|| Some("Search processes".into()))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        if id == CMD_CLOSE {
            return window.close();
        }
        if id == CMD_FIND {
            self.focus_search = true;
            return window.redraw();
        }
        if (ROW..ROW + vergence_actions::IDS).contains(&id) {
            self.row_command(id, window);
            window.redraw();
        } else if id == 1 {
            // System Monitor is packaged with a version of its own: its About says it.
            let about = vergence_widgets::about::About::new(
                APP_ID,
                "System Monitor",
                env!("CARGO_PKG_VERSION"),
                "What the computer is doing and what is running on it.",
                self.theme(),
            );
            window.open_window(vergence_widgets::window(about));
        } else if id == CMD_TREE {
            self.tree = !self.tree;
            window.redraw();
        } else if id == CMD_FIT {
            if self.splits.remove(&self.page).is_some() {
                self.save_splits();
            }
            self.fit_at.set(None);
            self.fitted.set(None);
            window.redraw();
        } else if id == CMD_HTOP {
            if let Err(e) = std::process::Command::new("vergence-term").args(["-e", "htop"]).spawn() {
                // No place in the window for it: the session's card (APP-30).
                let said = vergence_widgets::words::not_started("Terminal", &e);
                vergence_widgets::words::card(APP_ID, "System Monitor", &said);
            }
        } else if id == CMD_DETAILS {
            self.show_details = !self.show_details;
            self.read_details();
            window.redraw();
        } else if id == CMD_KERNEL {
            self.kernel = !self.kernel;
            window.redraw();
        } else if let Some((p, _)) = id.checked_sub(CMD_PAGE).and_then(|i| self.pages().get(i as usize).copied()) {
            self.page = p;
            window.redraw();
        }
    }

    fn under_bar(&self) -> bool {
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { min: (760.0, 460.0), ..Default::default() }
    }

    fn bar(&self) -> Option<vergence_ui::Bar> {
        Some(vergence_ui::Bar::Plain)
    }
}

fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("vergence-hw {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let mut hw = Hardware::new();
    // --page all (Force Quit's All Processes…), processors, memory, ...
    if let Some(name) = std::env::args().skip_while(|a| a != "--page").nth(1) {
        match PAGES.iter().find(|(_, n)| n.to_lowercase().starts_with(&name.to_lowercase())) {
            Some(&(p, _)) => hw.page = p,
            None => eprintln!("vergence-hw: no page {name:?}"),
        }
    }
    // --pid <n> (another program's Show in System Monitor): every process
    // listed, that one chosen, its details open.
    if let Some(n) = std::env::args().skip_while(|a| a != "--pid").nth(1) {
        match n.parse::<u32>().ok().filter(|pid| vergence_sysinfo::procs::identity(*pid).is_some()) {
            Some(pid) => {
                hw.page = Page::All;
                hw.selected = Some(pid);
                hw.show_details = true;
                hw.read_details();
            }
            None => eprintln!("vergence-hw: no process {n:?}"),
        }
    }
    // Wide enough for eight two-thread cores in one row of tiles (eight
    // tiles of 111 and their gaps, 958, and the page margins, 82).
    if let Err(e) = vergence_widgets::run(hw, (1048, 720)) {
        eprintln!("vergence-hw: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_kept() {
        let mut s = HashMap::new();
        s.insert(Page::Processors, 0.7);
        s.insert(Page::All, 0.1);
        let t = splits_text(&s);
        assert_eq!(t, "Processors 0.700\nAll processes 0.100\n");
        assert_eq!(parse_splits(&t), s);
        // Nonsense left out.
        assert!(parse_splits("Processors 9\nNowhere 0.5\nMemory x\n").is_empty());
    }

    #[test]
    fn caches_in_words() {
        use vergence_sysinfo::Cache;
        let c = |level, kind: &str, kb: u64, shared_by| Cache { level, kind: kind.into(), bytes: kb * 1024, shared_by };
        // A processor's Performance and Efficiency cores.
        let p = [c(1, "Data", 48, 2), c(1, "Instruction", 32, 2), c(2, "Unified", 2048, 2), c(3, "Unified", 36864, 32)];
        assert_eq!(
            cache_text(&p, 2, 32),
            "L1 48 KB data + 32 KB instruction per core · L2 2 MB per core · L3 36 MB shared"
        );
        let e = [c(1, "Data", 32, 1), c(1, "Instruction", 64, 1), c(2, "Unified", 4096, 4), c(3, "Unified", 36864, 32)];
        assert_eq!(
            cache_text(&e, 1, 32),
            "L1 32 KB data + 64 KB instruction per core · L2 4 MB per 4 cores · L3 36 MB shared"
        );
    }

    #[test]
    fn sensors_in_words_and_repeats_numbered() {
        let n = plain_names(&[
            "coretemp Package id 0",
            "nvme Composite",
            "nvme Sensor 1",
            "acpitz",
            "spd5118",
            "spd5118",
            "it8689 temp3",
        ]);
        assert_eq!(
            n,
            [
                "Processor package",
                "Drive (NVMe)",
                "Drive (NVMe), sensor 1",
                "Motherboard",
                "Memory module 1",
                "Memory module 2",
                "it8689 temp3"
            ]
        );
    }
}
