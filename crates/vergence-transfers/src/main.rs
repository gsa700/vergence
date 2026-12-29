//! Transfers: every copy, move, archive and download of the session in one
//! window, whichever program does it.
//!
//! The list is the server's (its transfers.rs) and the work each program's own:
//! this shows the one and passes on Pause and Cancel to the other. Closed, or
//! gone, it stops nothing.
//!
//! `--by-itself`: the server opened it for a copy that takes a while, and it
//! closes when all went well. `--leaving`: opened to ask about work going on
//! as the session ends. `--list`: asked for. With none of these, one that is
//! open already comes forward instead.
//!
//! Start reading: `main`, then `Transfers` and its `view`.

mod words;

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use vergence_protocol::Client;
use vergence_protocol::bus::{ClientMsg, ServerMsg, Topic};
use vergence_protocol::transfers::{Act, Job, Leaves, State, TRANSFERS};
use vergence_scene::Rect;
use vergence_widgets::ask::{Ask, Front, Said};
use vergence_widgets::chart::chart;
use vergence_widgets::files::{clock_24h, local_stamp, size_words};
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Program, Theme, Waker, Window, button, column, drawing, label, panel,
    row, rule, scroll, space,
};

const APP_ID: &str = "vergence-transfers";

/// Speeds kept of each job for its chart: one a second.
const KEPT: usize = 60;
/// How long the window stays when all it opened for went well.
const STAYS: Duration = Duration::from_millis(1500);
const CLOSE: u64 = 1;

#[derive(Debug, Clone)]
enum Msg {
    Do(u32, Act),
    Details(u32),
}

/// The list as it last came; None before that, and an error if it cannot.
type Came = Arc<Mutex<Option<Result<(Vec<Job>, Vec<Leaves>, Vec<u32>), String>>>>;

struct Transfers {
    jobs: Vec<Job>,
    /// Those that left a file to open, or to see where it is.
    files: Vec<Leaves>,
    /// Those that failed and can be tried again.
    again: Vec<u32>,
    failed: Option<String>,
    came: Came,
    waker: Option<Waker>,
    start: Option<Receiver<(u32, Act)>>,
    acts: Sender<(u32, Act)>,
    /// Those with their details open, and the speeds of each.
    open: HashSet<u32>,
    speeds: HashMap<u32, VecDeque<f64>>,
    sampled: Option<Instant>,
    /// It closes by itself when all went well.
    by_itself: bool,
    /// The session is ending: since when it asked, and what was answered.
    leaving: bool,
    asked: Option<Front>,
    said: Rc<Cell<Option<Said>>>,
    stopping: bool,
}

impl Transfers {
    fn new(how: &str) -> Transfers {
        let (acts, start) = channel();
        Transfers {
            jobs: Vec::new(),
            files: Vec::new(),
            again: Vec::new(),
            failed: None,
            came: Arc::default(),
            waker: None,
            start: Some(start),
            acts,
            open: HashSet::new(),
            speeds: HashMap::new(),
            sampled: None,
            by_itself: how == "--by-itself",
            leaving: how == "--leaving",
            asked: None,
            said: Rc::default(),
            stopping: false,
        }
    }

    fn going(&self) -> impl Iterator<Item = &Job> {
        self.jobs.iter().filter(|j| !j.state.over())
    }

    fn took(&mut self, jobs: Vec<Job>) {
        self.jobs = jobs;
        let ids: HashSet<u32> = self.jobs.iter().map(|j| j.id).collect();
        self.open.retain(|id| ids.contains(id));
        self.speeds.retain(|id, _| ids.contains(id));
        if self.sampled.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.sampled = Some(Instant::now());
        for j in self.jobs.iter().filter(|j| j.speed > 0) {
            let s = self.speeds.entry(j.id).or_default();
            s.push_back(j.speed as f64);
            if s.len() > KEPT {
                s.pop_front();
            }
        }
    }

    /// What is going on is asked about: it would end with the session.
    fn ask_to_stop(&mut self, window: &mut Window) {
        if let Some(f) = self.asked.as_ref().filter(|f| f.open()) {
            return f.bring();
        }
        let n = self.going().count();
        let title = if n == 1 { "Stop it and log out?".into() } else { format!("Stop {n} jobs and log out?") };
        let first = self.going().next().map(|j| format!("“{}” ({}) is", j.title, j.way)).unwrap_or_default();
        let detail = if n == 1 { first } else { format!("{first} one of {n} jobs") };
        let detail = format!("{detail} not done yet. What is done stays done, and the rest stays as it was.");
        let ask = Ask::new(APP_ID, &title, &detail, "Stop and Log Out", "Keep Going");
        self.asked = Some(ask.front());
        let (said, waker) = (self.said.clone(), self.waker.clone());
        window.open_window(vergence_widgets::window(ask.answer(move |s| {
            said.set(Some(s));
            if let Some(w) = &waker {
                w.wake();
            }
        })));
    }

    fn job(&self, j: &Job) -> Element<Msg> {
        let mut lines = vec![
            label(&j.title).weight(600).elide_middle().width(Length::FILL),
            label(words::way(j)).dim().elide_middle().width(Length::FILL),
        ];
        let still = j.state != State::Running;
        lines.extend(words::full(j).map(|part| bar(part, still)));
        let stands = label(words::stands(j, clock)).wrap().width(Length::FILL);
        let stands = match j.state {
            State::Failed => stands.color(self.theme().red),
            State::Running => stands,
            _ => stands.dim(),
        };
        let press = |words: &str, on: bool, act| button(label(words)).name(words).on_press_if(on, Msg::Do(j.id, act));
        let mut does = Vec::new();
        match j.state {
            State::Running => does.push(press("Pause", j.pauses, Act::Pause)),
            State::Paused => does.push(press("Go On", true, Act::GoOn)),
            _ => {}
        }
        if !j.state.over() {
            does.push(press("Cancel", true, Act::Cancel));
        } else {
            if self.again.contains(&j.id) {
                does.push(press("Try Again", true, Act::Again));
            }
            if let Some(f) = self.files.iter().find(|f| f.id == j.id) {
                if f.opens && j.state == State::Done {
                    does.push(press("Open", true, Act::Open));
                }
                does.push(press("Show in FileView", true, Act::Reveal));
            }
            does.push(press("Clear", true, Act::Clear));
        }
        lines.push(row(vec![stands, row(does).spacing(8.0)]).spacing(10.0).align(Align::Center).width(Length::FILL));
        if matches!(j.state, State::Running | State::Paused) {
            let open = self.open.contains(&j.id);
            let words = if open { "Fewer Details" } else { "More Details" };
            lines.push(
                button(label(words).dim())
                    .name(words)
                    .look(ButtonLook::Plain)
                    .padding(Padding::hv(2.0, 0.0))
                    .on_press(Msg::Details(j.id)),
            );
            if open {
                lines.extend(self.details(j));
            }
        }
        column(lines).spacing(4.0).width(Length::FILL)
    }

    fn details(&self, j: &Job) -> Vec<Element<Msg>> {
        let mut out = Vec::new();
        if let Some(s) = self.speeds.get(&j.id).filter(|s| s.len() > 1) {
            let most = s.iter().copied().fold(0.0, f64::max);
            out.push(chart(vec![s.iter().copied().collect()], Some(most * 1.1), KEPT, 56.0).width(Length::FILL));
            out.push(label(format!("The last minute, {}/s at most", size_words(most as u64))).size(11.0).dim());
        }
        if !j.at.now.is_empty() && !j.at.finishing {
            out.push(label(format!("Now: {}", j.at.now)).dim().elide_middle().width(Length::FILL));
        }
        if j.at.left > 0 {
            let s = if j.at.left == 1 { "" } else { "s" };
            out.push(label(format!("{} item{s} after it", j.at.left)).dim());
        }
        out
    }
}

/// A job's bar; gray while nothing moves.
fn bar(part: f32, still: bool) -> Element<Msg> {
    drawing(move |scene, _, r: Rect, t: &Theme| {
        let r = Rect::new(r.x, r.y + (r.h - 6.0) / 2.0, r.w, 6.0);
        scene.fill_rounded(r, 3.0, t.line);
        scene.fill_rounded(Rect::new(r.x, r.y, r.w * part, r.h), 3.0, if still { t.dim } else { t.accent });
    })
    .height(Length::Fixed(14.0))
    .width(Length::FILL)
}

/// "8:14 PM", or "20:14" where the clock has 24 hours.
fn clock(at: u64) -> String {
    let stamp = local_stamp(SystemTime::UNIX_EPOCH + Duration::from_secs(at));
    let time = stamp.split(['T', ' ']).nth(1).unwrap_or_default();
    let mut parts = time.split(':').map(|n| n.parse::<u32>().unwrap_or(0));
    let (h, m) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    if clock_24h() {
        return format!("{h}:{m:02}");
    }
    format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" })
}

/// The list followed, on a thread of its own.
fn follow(came: Came, waker: Waker) {
    std::thread::spawn(move || {
        let tell = |what| {
            *came.lock().unwrap_or_else(|e| e.into_inner()) = Some(what);
            waker.wake();
        };
        let mut bus = match Client::connect("vergence-transfers-list") {
            Ok(bus) if bus.speaks(TRANSFERS) => bus,
            Ok(_) => return tell(Err("Log out and in again to see copies here: the desktop was updated.".into())),
            Err(e) => return tell(Err(format!("The desktop could not be asked: {e}"))),
        };
        if let Err(e) = bus.request(|serial| ClientMsg::Subscribe { serial, topic: Topic::Transfers }) {
            return tell(Err(format!("The desktop could not be asked: {e}")));
        }
        while let Ok(m) = bus.next_event() {
            if let ServerMsg::Transfers { jobs, files, again, .. } = m {
                tell(Ok((jobs, files, again)));
            }
        }
    });
}

/// What is pressed, passed on.
fn pass_on(acts: Receiver<(u32, Act)>) {
    std::thread::spawn(move || {
        let Ok(mut bus) = Client::connect("vergence-transfers-list") else { return };
        for (id, act) in acts {
            // Refused, it was over by then: the list shows it.
            let _ = bus.request(|serial| ClientMsg::TransferAct { serial, id, act });
        }
    });
}

impl Program for Transfers {
    type Message = Msg;

    fn title(&self) -> String {
        "Transfers".into()
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    fn waker(&mut self, waker: Waker) {
        if let Some(acts) = self.start.take() {
            follow(self.came.clone(), waker.clone());
            pass_on(acts);
        }
        self.waker = Some(waker);
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        let came = self.came.lock().unwrap_or_else(|e| e.into_inner()).take();
        match came {
            Some(Ok((jobs, files, again))) => {
                self.failed = None;
                (self.files, self.again) = (files, again);
                self.took(jobs);
            }
            Some(Err(why)) => self.failed = Some(why),
            None => {}
        }
        if self.said.take() == Some(Said::Go) {
            self.stopping = true;
            for id in self.going().map(|j| j.id).collect::<Vec<_>>() {
                let _ = self.acts.send((id, Act::Cancel));
            }
        }
        let going = self.going().count();
        if self.leaving && going > 0 {
            self.leaving = false;
            self.ask_to_stop(window);
        }
        if self.stopping && going == 0 {
            window.close();
        }
        if self.by_itself && going == 0 && !self.jobs.is_empty() && self.jobs.iter().all(|j| j.state == State::Done) {
            window.wake_after(CLOSE, STAYS);
        }
        true
    }

    fn timer(&mut self, id: u64, window: &mut Window) -> bool {
        // (Not if another began meanwhile, or one failed.)
        if id == CLOSE && self.jobs.iter().all(|j| j.state == State::Done) {
            window.close();
        }
        false
    }

    fn session_ending(&mut self) {
        self.leaving = true;
    }

    fn close_asked(&mut self, window: &mut Window) -> bool {
        // Closed by the person, it stops nothing; the session's end would.
        if std::mem::take(&mut self.leaving) && self.going().next().is_some() {
            self.ask_to_stop(window);
            return false;
        }
        true
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let head = |words: &str| label(words).dim().size(12.0).weight(600);
        let (mut over, going): (Vec<&Job>, Vec<&Job>) = self.jobs.iter().partition(|j| j.state.over());
        // What ended last is what one comes to look at.
        over.sort_by_key(|j| std::cmp::Reverse((j.ended, j.id)));
        let mut out = Vec::new();
        for (title, jobs) in [("Now", &going), ("Finished", &over)] {
            for (i, j) in jobs.iter().enumerate() {
                match i {
                    0 if !going.is_empty() && !over.is_empty() => out.push(head(title)),
                    0 => {}
                    _ => out.push(rule()),
                }
                out.push(self.job(j));
            }
        }
        if out.is_empty() {
            let words = self.failed.as_deref().unwrap_or("Nothing is being copied or downloaded.");
            out.push(label(words).dim().wrap().width(Length::FILL));
        }
        let list = scroll(column(out).spacing(12.0).padding(18.0).width(Length::FILL)).name("Transfers");
        let mut all = vec![list.width(Length::FILL).height(Length::FILL)];
        if over.len() > 1 {
            let clear = button(label("Clear Finished")).name("Clear Finished").on_press(Msg::Do(0, Act::Clear));
            all.push(rule());
            all.push(row(vec![space().width(Length::FILL), clear]).padding(12.0).width(Length::FILL));
        }
        let _ = t;
        panel(column(all).width(Length::FILL).height(Length::FILL))
            .padding(0.0)
            .width(Length::FILL)
            .height(Length::FILL)
    }

    fn update(&mut self, message: Msg, window: &mut Window) {
        match message {
            Msg::Do(id, act) => {
                let _ = self.acts.send((id, act));
            }
            Msg::Details(id) => {
                if !self.open.remove(&id) {
                    self.open.insert(id);
                }
            }
        }
        window.redraw();
    }
}

fn main() {
    let how = std::env::args().nth(1).unwrap_or_default();
    if how == "--version" || how == "-V" {
        println!("{APP_ID} {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // Started by hand: the server has the one window come forward, or starts it.
    if how.is_empty()
        && let Ok(mut bus) = Client::connect("vergence-transfers-start")
        && bus.speaks(TRANSFERS)
        && bus.request(|serial| ClientMsg::TransferAct { serial, id: 0, act: Act::Show }).is_ok()
    {
        return;
    }
    if let Err(e) = vergence_widgets::run(Transfers::new(&how), (500, 360)) {
        eprintln!("{APP_ID}: {e}");
        std::process::exit(1);
    }
}
