//! How many frames may be on their way to a Remote viewer at once.
//!
//! One at a time, the next sent when the last was acknowledged, ties the
//! frame rate to the distance: at 60 ms there and back, 16 a second whatever
//! the bandwidth. More at once fills that time; too many wait in line on a
//! slow link, and the picture trails the viewer's hand. So the count follows
//! what the acknowledgements say (as TCP Vegas does): the shortest time one
//! took lately is the distance, and anything above it is waiting in line. The
//! count grows while less than a frame waits, and shrinks when more than two
//! do or the wait is long in itself. A slow link whose every frame is large
//! looks like a distant one until a second frame is tried, so a count that
//! proved too many is tried again only after a while, longer each time.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The most frames at once: 60 a second at 130 ms there and back.
const MOST: usize = 8;
/// With this much on its way (as drawn, before compression), one frame at a time.
const HEAVY: usize = 24 << 20;
/// No more frames at once when one waits this long in line, and fewer at the second.
const LONG: Duration = Duration::from_millis(60);
const TOO_LONG: Duration = Duration::from_millis(120);
/// How long until a count that was too many is tried again: at first, and at most.
const AGAIN: Duration = Duration::from_secs(5);
const AGAIN_MOST: Duration = Duration::from_secs(80);
/// The shortest time is taken over the last one to two of these.
const SPAN: Duration = Duration::from_secs(15);

pub struct Flow {
    /// Sent and not acknowledged: number, when, bytes, whether it filled the count.
    out: VecDeque<(u32, Instant, usize, bool)>,
    most: usize,
    /// The shortest time in the span before this one, and in this one.
    best: (Option<Duration>, Option<Duration>),
    span: Option<Instant>,
    /// Frames up to this one were sent under an older count: they say nothing
    /// of the present one.
    settled: Option<u32>,
    /// Letting the line empty, once a span: while something always waits in it,
    /// the shortest time holds that wait too, and would pass for distance.
    drain: bool,
    /// The count that was too many, until when it is not tried, and how long
    /// that is the next time.
    barred: Option<(usize, Instant)>,
    again: Duration,
}

impl Default for Flow {
    fn default() -> Flow {
        Flow {
            out: VecDeque::new(),
            most: 1,
            best: (None, None),
            span: None,
            settled: None,
            drain: false,
            barred: None,
            again: AGAIN,
        }
    }
}

impl Flow {
    /// Whether the viewer may be sent another frame now.
    pub fn room(&self) -> bool {
        self.out.is_empty()
            || (!self.drain && self.out.len() < self.most && self.out.iter().map(|o| o.2).sum::<usize>() < HEAVY)
    }

    pub fn sent(&mut self, seq: u32, bytes: usize, now: Instant) {
        let full = self.out.len() + 1 >= self.most;
        self.out.push_back((seq, now, bytes, full));
    }

    /// Frame `seq` was acknowledged, and any sent before it.
    pub fn acked(&mut self, seq: u32, now: Instant) {
        let Some(i) = self.out.iter().position(|o| o.0 == seq) else { return };
        let (_, at, _, full) = self.out[i];
        self.out.drain(..=i);
        let took = now.saturating_duration_since(at);
        if self.span.is_none_or(|s| now.saturating_duration_since(s) >= SPAN) {
            self.best = (self.best.1, None);
            self.drain = self.span.is_some();
            self.span = Some(now);
        }
        // Empty: the next one's time is the distance.
        self.drain &= !self.out.is_empty();
        self.best.1 = Some(self.best.1.map_or(took, |b| b.min(took)));
        if let Some(s) = self.settled {
            // Numbers wrap: behind by less than half of them is before.
            if s.wrapping_sub(seq) < u32::MAX / 2 {
                return;
            }
            self.settled = None;
        }
        let far = self.best.0.map_or(took, |b| b.min(took)).min(self.best.1.unwrap_or(took));
        let line = took - far;
        // Of the frames at once, how many were in line rather than under way.
        let waiting = self.most as f64 * line.as_secs_f64() / took.as_secs_f64().max(1e-6);
        let most = if (waiting > 2.0 || line > TOO_LONG) && self.most > 1 {
            // Too many still after a try: longer until the next.
            if self.barred.is_some_and(|(n, _)| n == self.most) {
                self.again = (self.again * 2).min(AGAIN_MOST);
            } else {
                self.again = AGAIN;
            }
            self.barred = Some((self.most, now + self.again));
            self.most - 1
        } else if self.barred.is_some_and(|(n, until)| n == self.most + 1 && now < until) {
            self.most
        } else if full && waiting < 1.0 && line < LONG {
            (self.most + 1).min(MOST)
        } else {
            self.most
        };
        if most != self.most {
            self.most = most;
            self.settled = Some(self.out.back().map_or(seq, |o| o.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Long enough for a line that grows a little at a time to show.
    const MINUTES: u64 = 10;

    /// A link: `rtt` ms there and back, `each` ms for a frame to go out, a
    /// change to show every 16 ms. Frames a second over the last 30 s of ten minutes,
    /// and how long nine in ten of them took to be acknowledged at the most.
    fn run(flow: &mut Flow, start: Instant, rtt: u64, each: u64) -> (f64, u64) {
        let at = |ms| start + Duration::from_millis(ms);
        let (mut seq, mut free, mut acks) = (0u32, 0u64, VecDeque::<(u64, u32, u64)>::new());
        let mut took = Vec::new();
        for t in 0..MINUTES * 60_000 {
            while acks.front().is_some_and(|a| a.0 <= t) {
                let (_, s, sent) = acks.pop_front().unwrap();
                flow.acked(s, at(t));
                if t >= (MINUTES * 60_000 - 30_000) {
                    took.push(t - sent);
                }
            }
            if t % 16 == 0 && flow.room() {
                seq += 1;
                flow.sent(seq, 100_000, at(t));
                free = free.max(t) + each;
                acks.push_back((free + rtt, seq, t));
            }
        }
        took.sort();
        (took.len() as f64 / 30.0, took[took.len() * 9 / 10])
    }

    #[test]
    fn distance_does_not_set_the_rate() {
        for rtt in [1, 30, 60, 100] {
            let (fps, longest) = run(&mut Flow::default(), Instant::now(), rtt, 2);
            assert!(fps > 55.0, "{rtt} ms: {fps} a second");
            assert!(longest <= rtt + 20, "{rtt} ms: one took {longest}");
        }
    }

    #[test]
    fn a_slow_link_is_filled_and_no_long_line_forms() {
        // 46 ms a frame: 21 a second at the most.
        let (fps, longest) = run(&mut Flow::default(), Instant::now(), 60, 46);
        assert!(fps > 17.0, "{fps} a second");
        assert!(longest <= 60 + 46 + 90, "one took {longest}");
        // Half a second a frame: one at a time.
        let (_, longest) = run(&mut Flow::default(), Instant::now(), 60, 500);
        assert!(longest <= 560 + 16, "one took {longest}");
    }

    #[test]
    fn a_link_that_slows_down_gets_fewer_at_once() {
        let (mut f, now) = (Flow::default(), Instant::now());
        run(&mut f, now, 100, 2);
        assert!(f.most >= 5, "{}", f.most);
        let (_, longest) = run(&mut f, now + Duration::from_secs(MINUTES * 60 + 1), 100, 400);
        assert_eq!(f.most, 1);
        assert!(longest <= 520, "one took {longest}");
    }

    #[test]
    fn a_heavy_picture_goes_alone_and_strange_numbers_do_nothing() {
        let now = Instant::now();
        let mut f = Flow { most: 4, ..Flow::default() };
        f.sent(1, HEAVY, now);
        assert!(!f.room());
        f.acked(9, now);
        assert!(!f.room());
        f.acked(1, now);
        assert!(f.room());
        // One acknowledged stands for those before it.
        f.sent(u32::MAX, 1, now);
        f.sent(0, 1, now);
        f.acked(0, now);
        assert!(f.out.is_empty());
        f.acked(u32::MAX, now);
    }
}
