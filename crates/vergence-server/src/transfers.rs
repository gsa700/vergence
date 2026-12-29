//! The session's long jobs on files (bus v78): copies, moves, archives and
//! downloads, each done by its own program and listed here, so that one window
//! shows them all. And for each drive people pull out, whose turn it is: two
//! files written to a stick at once are laid down in small pieces by turns,
//! which takes many times as long.
//!
//! [`List`] decides, with no server and no clock of its own; the rest passes on
//! what it says. The list is told a few times a second at most, and only when
//! it changed.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use vergence_protocol::bus::{ErrorCode, ServerMsg, Topic};
use vergence_protocol::transfers::{
    Act, Ask, At, Begin, Job, Leaves, MAX_JOBS, MAX_ONTO, MAX_PATH, Say, State, clipped,
};

use crate::Server;
use crate::energy::{Hold, Holder};
use crate::wake::InsertMarked;

/// The program that shows the list, as it names itself on the bus.
pub const SHOWS: &str = "vergence-transfers";

/// How long a job runs before it is shown: most are done sooner.
const SHOWN_AFTER: Duration = Duration::from_secs(1);
/// How long one that went well stays in the list; one that left a file stays
/// until it is cleared, for that is where the person finds it.
const KEPT: Duration = Duration::from_secs(60);
/// The speed is that of the last few seconds; before the first of these there
/// is not enough to go by.
const SPAN: Duration = Duration::from_secs(8);
const ENOUGH: Duration = Duration::from_secs(3);
/// How often the list is looked at while something runs.
const TICK: Duration = Duration::from_millis(250);

struct Entry {
    id: u32,
    /// Its program's connection and number; None once it is over.
    from: Option<(u32, u32)>,
    app: String,
    begin: Begin,
    state: State,
    at: At,
    why: String,
    began: Instant,
    shown: bool,
    /// Asked to stop, and not over yet.
    stopping: bool,
    /// Its program can do it again if it fails.
    offers: bool,
    /// It failed, and is begun again by that program, under that number, if
    /// the person asks; and once they have.
    again: Option<(u32, u32)>,
    resumes: Option<(u32, u32)>,
    /// The file it leaves, and whether it can be opened from the list.
    file: Option<(String, bool)>,
    /// How much was done when, of late.
    late: VecDeque<(Instant, u64)>,
    ended: Option<(Instant, u64)>,
}

impl Entry {
    /// Whether it needs a drive the other writes to.
    fn meets(&self, other: &Entry) -> bool {
        self.begin.onto.iter().any(|d| other.begin.onto.contains(d))
    }

    /// It leaves the list: its program, which waits to be asked again, is told.
    fn unwanted(&self) -> Option<Told> {
        self.again.or(self.resumes).map(|(c, n)| (c, n, Ask::Over))
    }

    fn leaves_soon(&self) -> bool {
        self.state == State::Done && self.file.is_none()
    }

    fn speed(&self) -> u64 {
        let (Some(a), Some(b)) = (self.late.front(), self.late.back()) else { return 0 };
        let span = b.0.duration_since(a.0);
        if span < ENOUGH { 0 } else { (b.1.saturating_sub(a.1) as f64 / span.as_secs_f64()) as u64 }
    }

    fn told(&self) -> Job {
        let speed = if self.state == State::Running { self.speed() } else { 0 };
        let rest = self.at.total.saturating_sub(self.at.done);
        Job {
            id: self.id,
            title: self.begin.title.clone(),
            way: self.begin.way.clone(),
            drive: self.begin.drive.clone(),
            pauses: self.begin.pauses && !self.stopping && !self.at.finishing,
            state: self.state,
            at: self.at.clone(),
            speed,
            left: rest.checked_div(speed).map_or(0, |s| s.clamp(1, u32::MAX as u64) as u32),
            why: self.why.clone(),
            ended: self.ended.map_or(0, |e| e.1),
        }
    }
}

/// What a program is told of its job: its connection, its number, and what.
type Told = (u32, u32, Ask);

#[derive(Default)]
pub struct List {
    /// In the order of their turns.
    jobs: Vec<Entry>,
    next: u32,
}

impl List {
    fn begin(&mut self, client: u32, job: u32, app: &str, b: Begin, now: Instant) -> Result<Vec<Told>, &'static str> {
        if self.jobs.iter().any(|j| j.from == Some((client, job))) {
            return Err("that job has begun already");
        }
        if b.onto.len() > MAX_ONTO {
            return Err("a job writes to four drives at most");
        }
        let mut told = Vec::new();
        // One tried again keeps its place in the list.
        let before = self.jobs.iter().position(|j| j.resumes == Some((client, job))).map(|i| self.jobs.remove(i).id);
        if self.jobs.len() >= MAX_JOBS {
            // What is over makes room, the oldest first.
            let Some(i) = self.jobs.iter().position(|j| j.state.over()) else { return Err("there are too many jobs") };
            told.extend(self.jobs.remove(i).unwanted());
        }
        let id = before.unwrap_or_else(|| {
            self.next = self.next.wrapping_add(1).max(1);
            self.next
        });
        self.jobs.push(Entry {
            id,
            from: Some((client, job)),
            app: clipped(app),
            begin: Begin {
                title: clipped(&b.title),
                way: clipped(&b.way),
                onto: b.onto.iter().map(|d| clipped(d)).collect(),
                drive: clipped(&b.drive),
                ..b
            },
            state: State::Waiting,
            at: At::default(),
            why: String::new(),
            began: now,
            shown: before.is_some(),
            stopping: false,
            offers: false,
            again: None,
            resumes: None,
            file: None,
            late: VecDeque::new(),
            ended: None,
        });
        told.extend(self.turn_of(client, job));
        Ok(told)
    }

    /// Whose turn it is now, one that just came in line among them: it is told
    /// to wait if it is not its own.
    fn turn_of(&mut self, client: u32, job: u32) -> Vec<Told> {
        let mut told = self.turns();
        if !told.iter().any(|t| (t.0, t.1) == (client, job)) {
            told.push((client, job, Ask::Wait));
        }
        told
    }

    /// A job's second stage, which writes to these drives: behind whoever is
    /// in line for them.
    fn stage(&mut self, client: u32, job: u32, way: &str, onto: &[String], drive: &str) -> Option<Vec<Told>> {
        let i = self.jobs.iter().position(|j| j.from == Some((client, job)))?;
        let mut j = self.jobs.remove(i);
        (j.begin.way, j.begin.drive) = (clipped(way), clipped(drive));
        j.begin.onto = onto.iter().map(|d| clipped(d)).collect();
        (j.state, j.at) = (State::Waiting, At::default());
        self.jobs.push(j);
        Some(self.turn_of(client, job))
    }

    fn leaves(&mut self, client: u32, job: u32, path: String, opens: bool) {
        if let Some(j) = self.jobs.iter_mut().find(|j| j.from == Some((client, job))) {
            j.file = Some((path, opens));
        }
    }

    fn offers(&mut self, client: u32, job: u32) {
        if let Some(j) = self.jobs.iter_mut().find(|j| j.from == Some((client, job))) {
            j.offers = true;
        }
    }

    /// The file a job that is over left, if it may be opened (or only shown).
    fn file_of(&self, id: u32, act: Act) -> Option<&str> {
        let j = self.jobs.iter().find(|j| j.id == id && j.state.over())?;
        let (path, opens) = j.file.as_ref()?;
        (*opens || act == Act::Reveal).then_some(path)
    }

    /// Whoever waits and may write now does: nobody writes to its drives, and
    /// nobody before it waits for one of them.
    fn turns(&mut self) -> Vec<Told> {
        let mut told = Vec::new();
        for i in 0..self.jobs.len() {
            let j = &self.jobs[i];
            let blocked = |(k, o): (usize, &Entry)| {
                k != i && o.meets(j) && (o.state == State::Running || (o.state == State::Waiting && k < i))
            };
            if j.state != State::Waiting || self.jobs.iter().enumerate().any(blocked) {
                continue;
            }
            let j = &mut self.jobs[i];
            j.state = State::Running;
            j.late.clear();
            told.extend(j.from.map(|(c, n)| (c, n, Ask::Go)));
        }
        told
    }

    fn at(&mut self, client: u32, job: u32, at: At) {
        if let Some(j) = self.jobs.iter_mut().find(|j| j.from == Some((client, job))) {
            j.at = At { now: clipped(&at.now), ..at };
        }
    }

    /// A job is over. One that never was shown leaves no trace, but a failure
    /// its program wants told, or a file.
    fn end(&mut self, client: u32, job: u32, how: State, why: &str, keep: bool, now: (Instant, u64)) -> Vec<Told> {
        let Some(i) = self.jobs.iter().position(|j| j.from == Some((client, job))) else {
            // Its program takes the offer to do it again back, and it with that.
            self.jobs.retain(|j| how != State::Canceled || j.again != Some((client, job)));
            return Vec::new();
        };
        let j = &mut self.jobs[i];
        if how == State::Failed && j.offers {
            j.again = j.from;
        }
        (j.from, j.state, j.why, j.ended) = (None, how, clipped(why), Some(now));
        if how == State::Done && j.at.total > 0 {
            j.at.done = j.at.total;
        }
        j.shown |= keep || j.file.is_some() || j.again.is_some();
        // Stopped by the person, who knows.
        if !j.shown || how == State::Canceled {
            self.jobs.remove(i);
        }
        self.turns()
    }

    /// A program is gone, and its jobs with it.
    fn gone(&mut self, client: u32, now: (Instant, u64)) -> Vec<Told> {
        let mine: Vec<(u32, String)> =
            self.jobs.iter().filter_map(|j| j.from.filter(|f| f.0 == client).map(|f| (f.1, j.app.clone()))).collect();
        let mut told = Vec::new();
        for (job, app) in mine {
            let why = format!("{app} ended before it was done.");
            // However soon: nobody is left to say it.
            told.extend(self.end(client, job, State::Failed, &why, true, now));
        }
        for j in &mut self.jobs {
            j.again = j.again.filter(|a| a.0 != client);
            j.resumes = j.resumes.filter(|a| a.0 != client);
        }
        told.retain(|t| t.0 != client);
        told
    }

    /// Something the person asks. False: there is no such job, or it cannot.
    fn act(&mut self, id: u32, act: Act) -> Option<Vec<Told>> {
        if act == Act::Clear && id == 0 {
            let (over, going) = std::mem::take(&mut self.jobs).into_iter().partition(|j| j.state.over());
            self.jobs = going;
            let over: Vec<Entry> = over;
            return Some(over.iter().filter_map(Entry::unwanted).collect());
        }
        let i = self.jobs.iter().position(|j| j.id == id)?;
        let j = &mut self.jobs[i];
        let ask = |j: &Entry, ask| j.from.map(|(c, n)| (c, n, ask)).into_iter().collect::<Vec<Told>>();
        match act {
            Act::Clear if j.state.over() => Some(self.jobs.remove(i).unwanted().into_iter().collect()),
            // Asked once: its program begins it anew.
            Act::Again if j.again.is_some() => {
                j.resumes = j.again.take();
                Some(j.resumes.map(|(c, n)| (c, n, Ask::Again)).into_iter().collect())
            }
            Act::Cancel if !j.state.over() => {
                j.stopping = true;
                Some(ask(j, Ask::Cancel))
            }
            Act::Pause if j.told().pauses && j.state == State::Running => {
                j.state = State::Paused;
                let mut told = ask(j, Ask::Pause);
                told.extend(self.turns());
                Some(told)
            }
            // Behind whoever waits already.
            Act::GoOn if j.state == State::Paused => {
                let mut j = self.jobs.remove(i);
                j.state = State::Waiting;
                self.jobs.push(j);
                Some(self.turns())
            }
            _ => None,
        }
    }

    /// Time went by. True if a job is shown now that asks for the window.
    fn tick(&mut self, now: Instant) -> bool {
        let mut open = false;
        self.jobs.retain(|j| !j.leaves_soon() || j.ended.is_none_or(|e| now.duration_since(e.0) < KEPT));
        for j in self.jobs.iter_mut().filter(|j| !j.state.over()) {
            if !j.shown && now.duration_since(j.began) >= SHOWN_AFTER {
                j.shown = true;
                open |= j.begin.opens;
            }
            if j.state == State::Running {
                j.late.push_back((now, j.at.done));
                while j.late.len() > 2 && now.duration_since(j.late[1].0) >= SPAN {
                    j.late.pop_front();
                }
            }
        }
        open
    }

    fn told(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = self.jobs.iter().filter(|j| j.shown).map(Entry::told).collect();
        jobs.sort_by_key(|j| j.id);
        jobs
    }

    fn files(&self) -> Vec<Leaves> {
        let over = self.jobs.iter().filter(|j| j.shown && j.state.over());
        over.filter_map(|j| j.file.as_ref().map(|f| Leaves { id: j.id, opens: f.1 })).collect()
    }

    fn again(&self) -> Vec<u32> {
        self.jobs.iter().filter(|j| j.shown && j.again.is_some()).map(|j| j.id).collect()
    }

    /// Something is not over, shown or not.
    pub fn busy(&self) -> bool {
        self.jobs.iter().any(|j| !j.state.over())
    }

    fn working(&self) -> Option<&Entry> {
        self.jobs.iter().find(|j| j.shown && j.state == State::Running)
    }

    /// When it is to be looked at again.
    fn next_look(&self) -> Option<Duration> {
        if self.jobs.iter().any(|j| matches!(j.state, State::Running | State::Waiting)) {
            return Some(TICK);
        }
        self.jobs.iter().any(Entry::leaves_soon).then_some(Duration::from_secs(5))
    }
}

#[derive(Default)]
pub struct Transfers {
    pub list: List,
    /// The list as last told.
    told: (Vec<Job>, Vec<Leaves>, Vec<u32>),
    /// A look at it is due.
    looking: bool,
    /// The window that shows it was started from here, when, and whether the
    /// person asked for it.
    started: Option<(Instant, bool)>,
}

/// How long that window has to open.
const STARTS: Duration = Duration::from_secs(10);

impl Server {
    pub fn transfer_said(&mut self, client: u32, serial: u32, job: u32, say: Say) {
        let now = (Instant::now(), vergence_types::origin::now());
        let told = match say {
            Say::Begin(b) => {
                let app = self.transfer_app(client);
                match self.transfers.list.begin(client, job, &app, b, now.0) {
                    Ok(told) => told,
                    Err(why) => {
                        let m = ServerMsg::Error { serial, code: ErrorCode::Failed, message: why.into() };
                        return self.bus_send(client, m);
                    }
                }
            }
            // The next look tells it.
            Say::At(at) => return self.transfers.list.at(client, job, at),
            Say::Stage { way, onto, drive } => match self.transfers.list.stage(client, job, &way, &onto, &drive) {
                Some(told) => told,
                None => {
                    let message = "that job has not begun".into();
                    return self.bus_send(client, ServerMsg::Error { serial, code: ErrorCode::Failed, message });
                }
            },
            Say::File { path, opens } => {
                if path.starts_with('/') && path.len() <= MAX_PATH {
                    self.transfers.list.leaves(client, job, path, opens);
                }
                return;
            }
            Say::Again => return self.transfers.list.offers(client, job),
            Say::End { how, why, notice } => {
                if !notice.is_empty() {
                    let req = crate::notify::Request {
                        app: String::new(),
                        replaces: 0,
                        summary: clipped(&notice),
                        body: clipped(&why),
                        urgency: 1,
                        timeout_ms: 0,
                        actions: Vec::new(),
                    };
                    self.notify(crate::notify::Origin::Server, req);
                }
                let words = if notice.is_empty() { why } else { format!("{notice}. {why}") };
                self.transfers.list.end(client, job, how, &words, !notice.is_empty(), now)
            }
        };
        self.transfers_moved(told);
    }

    /// The program's name for people.
    fn transfer_app(&self, client: u32) -> String {
        match self.bus_app_id(client).as_str() {
            "vergence-files" | "vergence-files-work" | "vergence-desktop" => "FileView".into(),
            "vergence-browser" | "vergence-web" => "Navigate".into(),
            other => other.to_string(),
        }
    }

    pub fn transfer_act(&mut self, client: u32, serial: u32, id: u32, act: Act) {
        let refused = |message: &str| ServerMsg::Error { serial, code: ErrorCode::Failed, message: message.into() };
        if act == Act::Show {
            let window = self.natives.values().find(|w| w.native().is_some_and(|n| n.app_id == SHOWS)).cloned();
            match window {
                // From the window being worked in, it is what the person wants next.
                Some(w)
                    if self
                        .keyboard_window()
                        .and_then(|k| k.native().map(|n| n.client))
                        .is_some_and(|k| self.bus_pid(k).is_some() && self.bus_pid(k) == self.bus_pid(client)) =>
                {
                    self.shelf_to_window(&w)
                }
                Some(w) => self.window_activate(&w),
                None => {
                    if let Err(e) = self.transfers_window(true, "--list") {
                        return self.bus_send(client, refused(&e.to_string()));
                    }
                }
            }
            return self.bus_send(client, ServerMsg::Done { serial });
        }
        if let Act::Open | Act::Reveal = act {
            let program = if act == Act::Open { "vergence-open" } else { "vergence-files" };
            let started = match self.transfers.list.file_of(id, act) {
                Some(path) => {
                    crate::spawn(std::process::Command::new(program).arg(path)).map(|_| ()).map_err(|e| e.to_string())
                }
                None => Err("it left no file to open".into()),
            };
            return self.bus_send(client, started.map_or_else(|e| refused(&e), |()| ServerMsg::Done { serial }));
        }
        match self.transfers.list.act(id, act) {
            Some(told) => {
                self.bus_send(client, ServerMsg::Done { serial });
                self.transfers_moved(told);
            }
            None => self.bus_send(client, refused("that cannot be done with it now")),
        }
    }

    pub fn transfers_forget(&mut self, client: u32) {
        let told = self.transfers.list.gone(client, (Instant::now(), vergence_types::origin::now()));
        self.transfers_moved(told);
    }

    /// The topic's state for a new subscriber.
    pub fn bus_transfers(&self) -> ServerMsg {
        let (jobs, files, again) = self.transfers.told.clone();
        ServerMsg::Transfers { serial: 0, jobs, files, again }
    }

    fn transfers_moved(&mut self, told: Vec<Told>) {
        for (client, job, ask) in told {
            self.bus_send(client, ServerMsg::TransferAsk { job, ask });
        }
        self.transfers_look();
    }

    /// Looks at the list now, tells it if it changed, and again when due.
    fn transfers_look(&mut self) {
        let open = self.transfers.list.tick(Instant::now());
        self.transfers_tell();
        if open
            && !self.session_locked()
            && let Err(e) = self.transfers_window(false, "--by-itself")
        {
            tracing::warn!("transfers: {SHOWS} could not be started: {e}");
        }
        let Some(after) = self.transfers.list.next_look().filter(|_| !self.transfers.looking) else { return };
        self.transfers.looking = true;
        let res = self.loop_handle.insert_marked(Timer::from_duration(after), |_, _, state| {
            state.transfers.looking = false;
            state.transfers_look();
            TimeoutAction::Drop
        });
        if let Err(e) = res {
            self.transfers.looking = false;
            tracing::warn!("transfers: {e}");
        }
    }

    fn transfers_tell(&mut self) {
        // Work keeps the machine awake while it has power to spare; the
        // screens may go off.
        let battery = self.energy.on_battery.load(std::sync::atomic::Ordering::Relaxed);
        let hold = self.transfers.list.working().filter(|_| !battery).map(|j| Hold {
            screens: false,
            app: j.app.clone(),
            why: "copying or downloading".into(),
            app_pids: Vec::new(),
        });
        if hold.is_some() || self.energy.holds.now.contains_key(&Holder::Transfers) {
            self.energy.holds.set(Holder::Transfers, hold);
            self.holds_changed();
        }
        let list = &self.transfers.list;
        let now = (list.told(), list.files(), list.again());
        if now == self.transfers.told {
            return;
        }
        self.transfers.told = now;
        let m = self.bus_transfers();
        for id in self.bus_subscribers(Topic::Transfers) {
            self.bus_send(id, m.clone());
        }
    }

    /// The session is ending with work going on: the window that shows it asks
    /// about it, opened for that if it is not there.
    pub fn transfers_ask(&mut self) {
        if let Err(e) = self.transfers_window(true, "--leaving") {
            tracing::warn!("transfers: {SHOWS} could not be started: {e}");
        }
    }

    /// The window that shows the list started, unless there is one.
    fn transfers_window(&mut self, asked: bool, how: &str) -> std::io::Result<()> {
        if self.bus_has(SHOWS) || self.transfers.started.is_some_and(|s| s.0.elapsed() < STARTS) {
            return Ok(());
        }
        crate::spawn(std::process::Command::new(SHOWS).arg(how))?;
        self.transfers.started = Some((Instant::now(), asked));
        Ok(())
    }

    /// Whether a window just put on the screen is that one, started from here:
    /// Some(true) if the person asked for it, and it takes the keyboard; one
    /// that opened by itself is in front, and leaves the keyboard where it is.
    pub fn transfers_window_opened(&mut self, w: &crate::win::Win) -> Option<bool> {
        w.native().filter(|n| n.app_id == SHOWS)?;
        self.transfers.started.take().filter(|s| s.0.elapsed() < STARTS).map(|s| s.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn onto(drive: &str) -> Begin {
        let onto = if drive.is_empty() { Vec::new() } else { vec![drive.to_string()] };
        Begin { title: "a".into(), onto, pauses: true, opens: true, ..Default::default() }
    }

    fn state(l: &List, client: u32) -> Option<State> {
        l.jobs.iter().find(|j| j.from == Some((client, 1))).map(|j| j.state)
    }

    fn id(l: &List, client: u32) -> u32 {
        l.jobs.iter().find(|j| j.from == Some((client, 1))).unwrap().id
    }

    #[test]
    fn one_that_failed_is_tried_again_in_its_place() {
        let (mut l, t) = (List::default(), Instant::now());
        l.begin(1, 1, "a", onto(""), t).unwrap();
        l.offers(1, 1);
        l.end(1, 1, State::Failed, "no", false, (t, 0));
        let [id] = l.again()[..] else { panic!("it is offered") };
        assert_eq!(l.act(id, Act::Again), Some(vec![(1, 1, Ask::Again)]));
        assert_eq!((l.act(id, Act::Again), l.again()), (None, vec![]), "asked once");
        assert_eq!(l.begin(1, 1, "a", onto(""), t), Ok(vec![(1, 1, Ask::Go)]));
        assert_eq!(l.told().iter().map(|j| (j.id, j.state)).collect::<Vec<_>>(), [(id, State::Running)]);
        // Not offered this time, it is not to be had.
        l.end(1, 1, State::Failed, "no", true, (t, 0));
        assert_eq!((l.act(id, Act::Again), l.told().len()), (None, 1));
        // One that went well has nothing to do again.
        l.begin(1, 2, "a", onto(""), t).unwrap();
        l.offers(1, 2);
        l.end(1, 2, State::Done, "", true, (t, 0));
        assert_eq!(l.again(), vec![]);
        // Cleared, its program hears that nobody will ask; gone, it cannot be.
        for job in [3, 4, 5] {
            l.begin(2, job, "b", onto(""), t).unwrap();
            l.offers(2, job);
            l.end(2, job, State::Failed, "no", false, (t, 0));
        }
        let ids = l.again();
        assert_eq!(l.act(ids[0], Act::Clear), Some(vec![(2, 3, Ask::Over)]));
        l.end(2, 4, State::Canceled, "", false, (t, 0));
        assert_eq!(l.again(), [ids[2]], "taken back by its program");
        assert_eq!(l.gone(2, (t, 0)), vec![]);
        assert_eq!((l.again(), l.told().iter().any(|j| j.id == ids[2])), (vec![], true));
        assert_eq!(l.act(0, Act::Clear), Some(vec![]));
    }

    #[test]
    fn one_writes_to_a_drive_at_a_time_in_the_order_they_came() {
        let (mut l, t) = (List::default(), Instant::now());
        assert_eq!(l.begin(1, 1, "a", onto("sdb"), t), Ok(vec![(1, 1, Ask::Go)]));
        assert_eq!(l.begin(2, 1, "b", onto("sdb"), t), Ok(vec![(2, 1, Ask::Wait)]));
        assert_eq!(l.begin(3, 1, "c", onto("sdb"), t), Ok(vec![(3, 1, Ask::Wait)]));
        assert_eq!(l.begin(4, 1, "d", onto("sdc"), t), Ok(vec![(4, 1, Ask::Go)]), "another drive is free");
        assert_eq!(l.begin(5, 1, "e", onto(""), t), Ok(vec![(5, 1, Ask::Go)]), "and a disk inside is no one's");
        assert!(l.begin(5, 1, "e", onto(""), t).is_err(), "begun once");
        // One that needs both waits, and keeps those after it waiting for either.
        let both = Begin { onto: vec!["sdb".into(), "sdc".into()], ..onto("") };
        assert_eq!(l.begin(6, 1, "f", both, t), Ok(vec![(6, 1, Ask::Wait)]));
        assert_eq!(l.end(4, 1, State::Done, "", false, (t, 0)), vec![]);
        assert_eq!(l.end(1, 1, State::Done, "", false, (t, 0)), vec![(2, 1, Ask::Go)]);
        // The program of the next in line is gone: its turn goes on.
        assert_eq!(l.gone(3, (t, 0)), vec![]);
        assert_eq!(l.gone(2, (t, 0)), vec![(6, 1, Ask::Go)]);
    }

    #[test]
    fn a_paused_job_lets_others_write() {
        let (mut l, t) = (List::default(), Instant::now());
        l.begin(1, 1, "a", onto("sdb"), t).unwrap();
        l.begin(2, 1, "b", onto("sdb"), t).unwrap();
        let (a, b) = (id(&l, 1), id(&l, 2));
        assert_eq!(l.act(b, Act::Pause), None, "it only waits");
        assert_eq!(l.act(a, Act::Pause), Some(vec![(1, 1, Ask::Pause), (2, 1, Ask::Go)]));
        assert_eq!(l.act(a, Act::GoOn), Some(vec![]), "the other writes now");
        assert_eq!(state(&l, 1), Some(State::Waiting));
        assert_eq!(l.end(2, 1, State::Done, "", false, (t, 0)), vec![(1, 1, Ask::Go)]);
        // Paused with nobody waiting, it goes on at once.
        assert_eq!(l.act(a, Act::Pause), Some(vec![(1, 1, Ask::Pause)]));
        assert_eq!(l.act(a, Act::GoOn), Some(vec![(1, 1, Ask::Go)]));
        l.at(1, 1, At { finishing: true, ..Default::default() });
        assert_eq!(l.act(a, Act::Pause), None, "the drive is only finishing");
        assert_eq!(l.act(a, Act::Cancel), Some(vec![(1, 1, Ask::Cancel)]));
        assert_eq!(l.act(a, Act::Clear), None, "not over yet");
        assert_eq!(l.act(99, Act::Cancel), None);
    }

    /// A download for a stick: kept on the computer while it comes, which
    /// takes no turn; then in line for the stick.
    #[test]
    fn a_second_stage_waits_behind_those_in_line() {
        let (mut l, t) = (List::default(), Instant::now());
        l.begin(1, 1, "d", onto(""), t).unwrap();
        l.begin(2, 1, "a", onto("sdb"), t).unwrap();
        l.begin(3, 1, "b", onto("sdb"), t).unwrap();
        l.at(1, 1, At { done: 9, total: 9, ..Default::default() });
        let sdb = ["sdb".to_string()];
        assert_eq!(l.stage(1, 1, "Copying to USB", &sdb, "USB"), Some(vec![(1, 1, Ask::Wait)]));
        assert_eq!(state(&l, 1), Some(State::Waiting));
        assert_eq!(l.end(2, 1, State::Done, "", false, (t, 0)), vec![(3, 1, Ask::Go)]);
        assert_eq!(l.end(3, 1, State::Done, "", false, (t, 0)), vec![(1, 1, Ask::Go)]);
        l.tick(t + SHOWN_AFTER);
        let j = l.told();
        assert_eq!((j[0].way.as_str(), j[0].drive.as_str(), j[0].at.done), ("Copying to USB", "USB", 0));
        assert_eq!(l.stage(9, 1, "", &sdb, ""), None);
        // With nobody there, at once.
        l.begin(4, 1, "e", onto(""), t).unwrap();
        assert_eq!(l.stage(4, 1, "", &["sdc".to_string()], ""), Some(vec![(4, 1, Ask::Go)]));
    }

    #[test]
    fn what_left_a_file_stays_until_it_is_cleared() {
        let (mut l, t) = (List::default(), Instant::now());
        for (c, opens) in [(1, true), (2, false)] {
            l.begin(c, 1, "d", Begin { opens: false, ..onto("") }, t).unwrap();
            l.leaves(c, 1, format!("/d/{c}"), opens);
        }
        let (a, b) = (id(&l, 1), id(&l, 2));
        assert!(l.files().is_empty() && l.file_of(a, Act::Open).is_none(), "not there yet");
        // However soon it was over.
        l.end(1, 1, State::Done, "", false, (t, 0));
        l.end(2, 1, State::Done, "", false, (t, 0));
        l.tick(t + KEPT * 10);
        assert_eq!(l.files(), [Leaves { id: a, opens: true }, Leaves { id: b, opens: false }]);
        assert!(l.next_look().is_none());
        assert_eq!((l.file_of(a, Act::Open), l.file_of(a, Act::Reveal)), (Some("/d/1"), Some("/d/1")));
        assert_eq!((l.file_of(b, Act::Open), l.file_of(b, Act::Reveal)), (None, Some("/d/2")));
        assert_eq!(l.act(a, Act::Clear), Some(vec![]));
        assert!(l.file_of(a, Act::Reveal).is_none());
    }

    #[test]
    fn what_is_soon_over_is_never_shown() {
        let (mut l, t) = (List::default(), Instant::now());
        let after = |ms| t + Duration::from_millis(ms);
        l.begin(1, 1, "a", onto(""), t).unwrap();
        assert!(!l.tick(after(500)) && l.told().is_empty());
        l.end(1, 1, State::Done, "", false, (after(600), 0));
        assert!(l.jobs.is_empty());
        // One that asks for no window opens none, and a failure to be told is kept.
        l.begin(2, 1, "b", Begin { opens: false, ..onto("") }, t).unwrap();
        l.begin(3, 1, "c", onto(""), t).unwrap();
        l.end(3, 1, State::Failed, "it was pulled out", true, (t, 7));
        assert!(!l.tick(after(1000)));
        assert_eq!(l.told().iter().map(|j| j.state).collect::<Vec<_>>(), [State::Running, State::Failed]);
        l.begin(4, 1, "d", onto(""), t).unwrap();
        assert!(l.tick(after(1000)) && !l.tick(after(1100)), "asked for once");
        // Gone with its program, it failed; one that went well goes after a minute.
        l.gone(2, (after(2000), 9));
        l.end(4, 1, State::Done, "", false, (after(2000), 9));
        l.tick(after(61_000));
        assert_eq!(l.told().len(), 3);
        l.tick(after(62_000));
        let left = l.told();
        assert_eq!(
            left.iter().map(|j| (j.state, j.ended)).collect::<Vec<_>>(),
            [(State::Failed, 9), (State::Failed, 7)]
        );
        assert_eq!(left[0].why, "b ended before it was done.");
        assert!(l.next_look().is_none() && !l.busy());
        assert_eq!(l.act(0, Act::Clear), Some(vec![]));
        assert!(l.told().is_empty());
    }

    #[test]
    fn the_speed_is_that_of_late() {
        let (mut l, t) = (List::default(), Instant::now());
        l.begin(1, 1, "a", onto(""), t).unwrap();
        // 60 MB/s for ten seconds, then 10: a stick's memory filled up.
        let mut done = 0;
        for i in 0..=120u64 {
            done += if i <= 40 { 15_000_000 } else { 2_500_000 };
            l.at(1, 1, At { done, total: 2_000_000_000, ..Default::default() });
            l.tick(t + TICK * i as u32);
            let j = l.told();
            match i {
                8 => assert_eq!((j[0].speed, j[0].left), (0, 0), "too soon to say"),
                40 => assert_eq!((j[0].speed, j[0].left), (60_000_000, 23)),
                120 => assert_eq!((j[0].speed, j[0].left), (10_000_000, 118)),
                _ => {}
            }
        }
        // Nothing moves: no speed, and no time left to promise.
        for i in 121..=160 {
            l.tick(t + TICK * i);
        }
        assert_eq!((l.told()[0].speed, l.told()[0].left), (0, 0));
    }

    #[test]
    fn a_full_list_makes_room_by_what_is_over() {
        let (mut l, t) = (List::default(), Instant::now());
        for c in 1..=MAX_JOBS as u32 {
            l.begin(c, 1, "a", onto(""), t).unwrap();
        }
        assert!(l.begin(99, 1, "a", onto(""), t).is_err());
        l.end(5, 1, State::Failed, "no", true, (t, 0));
        assert!(l.begin(99, 1, "a", onto(""), t).is_ok());
        assert_eq!(l.jobs.len(), MAX_JOBS);
    }
}
