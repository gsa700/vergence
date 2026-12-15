// What the person waits for (perception milestone 1, step 1; whitepaper
// principle 9, perception is the measure): for each input a native window is
// given, the time to the VBlank that showed its answer, and the frames a
// moving window missed.
//
// - The server counts a window's input events as it sends them
//   (WinEvent::input_window: motion, buttons, the wheel, keys, touch,
//   gestures), from 1, and keeps when each went.
// - A window on bus version 70 says, before a picture, which of them that
//   picture answers (WinRequest::Answers: from, through); those before
//   `from` changed nothing to be seen and are not timed. A window that does
//   not say (an older toolkit) is guessed: its key presses, button presses
//   and wheel steps answered by its next picture, marked so in the report.
// - A picture's answers wait for a frame of a screen it is on to be drawn,
//   then for that screen's VBlank (a screen in memory: drawn is shown).
// - A frame missed while moving: a window's pictures reaching the screen
//   further apart than its own last two did, in frames of its screen (a
//   60 fps scroll that skips one; a 30 fps video's steady two frames is its
//   pace, not a miss). Apart by more than MOTION_ENDS frames, it had
//   stopped: not a miss, and its pace is learned again.
//
// Kept always (lean 4 of the plan): counts and a bounded list of times per
// app and kind, never which key or where. `vctl latency` prints them,
// `vctl latency reset` starts afresh; with VERGENCE_FRAME_TIMES each answer
// is logged as it is shown.

use std::collections::{HashMap, VecDeque};
use std::time::Instant;

use vergence_protocol::window::WinEvent;

/// What kind of input an answer was to (releases are counted, not timed:
/// what a person waits on is the press).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Kind {
    Key,
    Press,
    Scroll,
    Move,
}

impl Kind {
    fn of(ev: &WinEvent) -> Option<Kind> {
        match ev {
            WinEvent::Key { pressed: true, .. } => Some(Kind::Key),
            WinEvent::PointerButton { pressed: true, .. } => Some(Kind::Press),
            WinEvent::Touch { phase: 0, .. } => Some(Kind::Press),
            WinEvent::Touch { phase: 1, .. } | WinEvent::PointerMotion { .. } | WinEvent::Gesture { .. } => {
                Some(Kind::Move)
            }
            WinEvent::PointerAxis { .. } => Some(Kind::Scroll),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Kind::Key => "key",
            Kind::Press => "press",
            Kind::Scroll => "scroll",
            Kind::Move => "move",
        }
    }

    /// Kinds a guess may time: a picture after a pointer's move is often
    /// not its answer, so a window that does not say is timed on these alone.
    fn guessable(self) -> bool {
        !matches!(self, Kind::Move)
    }
}

/// The most inputs kept unanswered for a window (a window that never draws
/// keeps no more than this).
const MOST_WAITING: usize = 512;
/// The most times kept per app and kind (the newest).
const MOST_TIMES: usize = 4096;
/// Pictures further apart than this many frames: the window had stopped
/// moving, not missed frames.
const MOTION_ENDS: f64 = 4.5;

struct Sent {
    n: u32,
    at: Instant,
    kind: Option<Kind>,
}

/// An answer on its way to the screen: its kind, when its input went, and
/// whether it was guessed.
#[derive(Clone, Copy)]
struct Answer {
    kind: Kind,
    at: Instant,
    guessed: bool,
}

#[derive(Default)]
struct Window {
    app: String,
    count: u32,
    sent: VecDeque<Sent>,
    /// It says what its pictures answer (bus 70).
    told: bool,
    /// Answered by the picture it sends next.
    ready: Vec<Answer>,
    /// In the picture it sent last, not yet drawn.
    pictured: Vec<Answer>,
    /// A picture came since its screen was last drawn.
    fresh: bool,
    /// When its last picture was shown, and how many frames apart from the
    /// one before (its pace while moving).
    last_shown: Option<Instant>,
    pace: Option<u32>,
}

#[derive(Default)]
struct Times {
    ms: VecDeque<f64>,
    count: u64,
    guessed: u64,
}

#[derive(Default)]
pub struct Latency {
    windows: HashMap<(u32, u32), Window>,
    /// Answers drawn into a screen's frame, waiting for its VBlank, and the
    /// windows with a new picture in it, by screen.
    drawn: HashMap<String, Vec<(String, Answer)>>,
    drawn_windows: HashMap<String, Vec<(u32, u32)>>,
    times: HashMap<(String, Kind), Times>,
    missed: HashMap<String, u64>,
    since: Option<Instant>,
}

impl Latency {
    /// An event sent to a client's window: counted if it is an input.
    pub fn sent(&mut self, client: u32, ev: &WinEvent, app: impl FnOnce() -> String) {
        let Some(window) = ev.input_window() else { return };
        let w = self.windows.entry((client, window)).or_default();
        if w.app.is_empty() {
            w.app = app();
        }
        w.count = w.count.wrapping_add(1);
        w.sent.push_back(Sent { n: w.count, at: Instant::now(), kind: Kind::of(ev) });
        if w.sent.len() > MOST_WAITING {
            w.sent.pop_front();
        }
    }

    /// WinRequest::Answers: inputs `from` to `through` answered by the next picture.
    pub fn answers(&mut self, client: u32, window: u32, from: u32, through: u32) {
        let w = self.windows.entry((client, window)).or_default();
        w.told = true;
        while let Some(s) = w.sent.front() {
            if s.n > through {
                break;
            }
            let Some(s) = w.sent.pop_front() else { break };
            if s.n >= from
                && let Some(kind) = s.kind
            {
                w.ready.push(Answer { kind, at: s.at, guessed: false });
            }
        }
    }

    /// A picture from the window (Attach or Scene), whose app is `app`.
    pub fn picture(&mut self, client: u32, window: u32, app: &str) {
        let w = self.windows.entry((client, window)).or_default();
        if w.app.is_empty() {
            w.app = app.to_string();
        }
        w.fresh = true;
        if w.told {
            let ready = std::mem::take(&mut w.ready);
            w.pictured.extend(ready);
        } else {
            for s in w.sent.drain(..) {
                if let Some(kind) = s.kind.filter(|k| k.guessable()) {
                    w.pictured.push(Answer { kind, at: s.at, guessed: true });
                }
            }
        }
    }

    /// A frame of `screen` drawn with these windows on it: their pictures'
    /// answers go with it.
    pub fn drawn(&mut self, screen: &str, windows: &[(u32, u32)]) {
        for key in windows {
            let Some(w) = self.windows.get_mut(key) else { continue };
            if std::mem::take(&mut w.fresh) {
                self.drawn_windows.entry(screen.to_string()).or_default().push(*key);
            }
            if w.pictured.is_empty() {
                continue;
            }
            let app = w.app.clone();
            let list = self.drawn.entry(screen.to_string()).or_default();
            list.extend(w.pictured.drain(..).map(|a| (app.clone(), a)));
        }
    }

    /// `screen`'s frame is on the screen (its VBlank; drawn, for a screen in
    /// memory); `frame` is one frame of that screen.
    pub fn shown(&mut self, screen: &str, frame: std::time::Duration) {
        let now = Instant::now();
        for key in self.drawn_windows.remove(screen).unwrap_or_default() {
            let Some(w) = self.windows.get_mut(&key) else { continue };
            let apart = w.last_shown.map(|t| now.duration_since(t).as_secs_f64() / frame.as_secs_f64().max(1e-4));
            w.last_shown = Some(now);
            match apart {
                Some(f) if f <= MOTION_ENDS => {
                    let frames = f.round().max(1.0) as u32;
                    if let Some(pace) = w.pace
                        && frames > pace
                    {
                        *self.missed.entry(w.app.clone()).or_default() += u64::from(frames - pace);
                    }
                    w.pace = Some(w.pace.map_or(frames, |p| p.min(frames)));
                }
                // Stopped, or the first: its pace is learned again.
                _ => w.pace = None,
            }
        }
        let Some(list) = self.drawn.remove(screen) else { return };
        self.since.get_or_insert(now);
        let log = std::env::var_os("VERGENCE_FRAME_TIMES").is_some();
        for (app, a) in list {
            let ms = now.duration_since(a.at).as_secs_f64() * 1000.0;
            if log {
                tracing::info!(
                    "latency: {app} {} {ms:.1} ms{}",
                    a.kind.word(),
                    if a.guessed { " (guessed)" } else { "" }
                );
            }
            let t = self.times.entry((app, a.kind)).or_default();
            t.count += 1;
            t.guessed += a.guessed as u64;
            t.ms.push_back(ms);
            if t.ms.len() > MOST_TIMES {
                t.ms.pop_front();
            }
        }
    }

    /// A client gone: its windows forgotten.
    pub fn client_gone(&mut self, client: u32) {
        self.windows.retain(|(c, _), _| *c != client);
    }

    pub fn reset(&mut self) {
        self.times.clear();
        self.missed.clear();
        self.since = None;
    }

    /// `vctl latency`: per app and kind, how many answers were timed and the
    /// 50th and 95th percentile and worst time from input to the VBlank that
    /// showed it; frames missed while moving.
    pub fn report(&self) -> String {
        let mut keys: Vec<&(String, Kind)> = self.times.keys().collect();
        keys.sort();
        let mut out = vec![format!(
            "{:<24} {:<7} {:>6} {:>8} {:>8} {:>8}  guessed",
            "app", "kind", "count", "p50 ms", "p95 ms", "worst"
        )];
        for k in keys {
            let t = &self.times[k];
            let mut v: Vec<f64> = t.ms.iter().copied().collect();
            v.sort_by(f64::total_cmp);
            let at = |p: f64| v.get(((v.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(0.0);
            out.push(format!(
                "{:<24} {:<7} {:>6} {:>8.1} {:>8.1} {:>8.1}  {}",
                k.0,
                k.1.word(),
                t.count,
                at(0.5),
                at(0.95),
                v.last().copied().unwrap_or(0.0),
                t.guessed
            ));
        }
        let mut missed: Vec<(&String, &u64)> = self.missed.iter().collect();
        missed.sort();
        for (app, n) in missed {
            out.push(format!("frames missed while moving: {app} {n}"));
        }
        if out.len() == 1 {
            out.push("nothing timed yet".into());
        }
        out.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: std::time::Duration = std::time::Duration::from_millis(16);

    fn key(window: u32, pressed: bool) -> WinEvent {
        WinEvent::Key { window, serial: 1, time_ms: 0, key: 30, pressed }
    }

    #[test]
    fn a_told_answer_is_timed_from_its_input_to_the_screen() {
        let mut l = Latency::default();
        let app = || "vergence-edit".to_string();
        l.sent(1, &key(7, true), app); // 1: a press
        l.sent(1, &key(7, false), app); // 2: its release, counted, not timed
        l.sent(1, &WinEvent::PointerMotion { window: 7, time_ms: 0, x: 1.0, y: 1.0 }, app); // 3
        // The toolkit: 1 to 2 answered (3, the move, changed nothing).
        l.answers(1, 7, 1, 2);
        l.picture(1, 7, "vergence-edit");
        l.drawn("A", &[(1, 7)]);
        assert!(l.report().contains("nothing timed yet"), "not shown yet");
        l.shown("A", F);
        let r = l.report();
        assert!(r.contains("vergence-edit") && r.contains("key") && r.contains("     1 "), "{r}");
        assert!(!r.contains("move"), "the move was answered by nothing: {r}");
        // The move still waits; a later Answers from 4 drops it as unseen.
        l.sent(1, &key(7, true), app); // 4
        l.answers(1, 7, 4, 4);
        l.picture(1, 7, "vergence-edit");
        l.drawn("A", &[(1, 7)]);
        l.shown("A", F);
        assert!(l.report().contains("     2 "), "{}", l.report());
    }

    #[test]
    fn a_window_that_does_not_say_is_guessed_and_marked() {
        let mut l = Latency::default();
        let app = || "xterm".to_string();
        l.sent(2, &key(1, true), app);
        l.sent(2, &WinEvent::PointerMotion { window: 1, time_ms: 0, x: 0.0, y: 0.0 }, app);
        l.picture(2, 1, "xterm");
        l.drawn("B", &[(2, 1)]);
        l.shown("B", F);
        let r = l.report();
        let line = r.lines().find(|l| l.starts_with("xterm")).unwrap();
        assert!(line.contains("key") && line.trim_end().ends_with('1'), "one, guessed: {r}");
        assert!(!r.contains("move"), "a move is never guessed: {r}");
    }

    #[test]
    fn a_frame_skipped_while_moving_is_missed_and_a_steady_pace_is_not() {
        let mut l = Latency::default();
        // Frames long enough that a loaded machine's timer slop stays
        // well under half of one.
        let frame = std::time::Duration::from_millis(40);
        let draw = |l: &mut Latency, k: (u32, u32)| {
            l.picture(k.0, k.1, "x");
            l.drawn("A", &[k]);
            l.shown("A", frame);
        };
        // A window drawn every frame, then a frame skipped: one missed.
        let k = (3, 1);
        l.sent(3, &key(1, true), || "vergence-reader".into());
        for _ in 0..4 {
            draw(&mut l, k);
            std::thread::sleep(frame);
        }
        std::thread::sleep(frame);
        draw(&mut l, k);
        assert!(l.report().contains("frames missed while moving: vergence-reader 1"), "{}", l.report());
        // A window drawn every other frame all along (a video at half the
        // screen's rate) misses nothing; a long pause is not a miss either.
        let v = (5, 1);
        l.sent(5, &key(1, true), || "vergence-player".into());
        for _ in 0..4 {
            draw(&mut l, v);
            std::thread::sleep(frame * 2);
        }
        std::thread::sleep(frame * 10);
        draw(&mut l, v);
        assert!(!l.report().contains("missed while moving: vergence-player"), "{}", l.report());
        l.reset();
        assert!(l.report().contains("nothing timed yet"));
    }

    #[test]
    fn only_the_screen_drawn_shows_and_a_gone_client_is_forgotten() {
        let mut l = Latency::default();
        let app = || "a".to_string();
        l.sent(4, &key(1, true), app);
        l.answers(4, 1, 1, 1);
        l.picture(4, 1, "a");
        l.drawn("A", &[(4, 1)]);
        l.shown("B", F);
        assert!(l.report().contains("nothing timed yet"), "B's VBlank does not show A's frame");
        l.client_gone(4);
        assert!(l.windows.is_empty());
    }
}
