//! How a job reads: how much, how fast, how long still.

use vergence_protocol::transfers::{Job, State};
use vergence_widgets::files::size_words;

/// "2.7 of 5.9 GB": the unit once where both have the same.
pub fn part(done: u64, total: u64) -> String {
    if total == 0 {
        return size_words(done);
    }
    let (a, b) = (size_words(done), size_words(total));
    match (a.rsplit_once(' '), b.rsplit_once(' ')) {
        (Some((n, x)), Some((_, y))) if x == y => format!("{n} of {b}"),
        _ => format!("{a} of {b}"),
    }
}

/// "about 2 min left": in round words, for it is a guess.
pub fn left(seconds: u32) -> String {
    match seconds {
        0..10 => "a few seconds left".into(),
        10..55 => format!("about {} s left", seconds.div_ceil(10) * 10),
        55..3570 => format!("about {} min left", (seconds + 30) / 60),
        _ => {
            let tens = (seconds + 300) / 600;
            let (h, m) = (tens / 6, tens % 6 * 10);
            if m == 0 { format!("about {h} h left") } else { format!("about {h} h {m} min left") }
        }
    }
}

/// "34 MB/s": a speed changes too much for a tenth to say anything.
fn speed(n: u64) -> String {
    let s = size_words(n);
    match s.split_once(' ').and_then(|(n, unit)| Some((n.parse::<f64>().ok()?, unit))) {
        Some((n, unit)) if n >= 10.0 => format!("{n:.0} {unit}/s"),
        _ => format!("{s}/s"),
    }
}

/// What was done, from where to where: "Copied" once it is.
pub fn way(j: &Job) -> String {
    let words = [
        ("Copying", "Copied"),
        ("Moving", "Moved"),
        ("Extracting", "Extracted"),
        ("Compressing", "Compressed"),
        ("Deleting", "Deleted"),
    ];
    if j.state != State::Done {
        return j.way.clone();
    }
    let mut said = words.iter().filter_map(|(is, was)| Some(format!("{was}{}", j.way.strip_prefix(is)?)));
    said.next().unwrap_or_else(|| j.way.clone())
}

/// The line under a job's bar. `clock` says a time of day.
pub fn stands(j: &Job, clock: impl Fn(u64) -> String) -> String {
    let much = part(j.at.done, j.at.total);
    match j.state {
        State::Waiting if j.at.done > 0 => format!("Waiting for {} · {much}", j.drive),
        State::Waiting => format!("Waiting for {}", j.drive),
        State::Paused => format!("Paused · {much}"),
        State::Running if j.at.finishing => format!("Finishing writing to {}", or(&j.drive, "the drive")),
        // Nothing to count: a deletion.
        State::Running if j.at.total == 0 && j.at.done == 0 => "Working…".into(),
        State::Running => {
            let mut s = much;
            if j.speed > 0 {
                s.push_str(&format!(" · {}", speed(j.speed)));
            }
            if j.left > 0 {
                s.push_str(&format!(" · {}", left(j.left)));
            }
            s
        }
        State::Done if j.at.total > 0 => format!("{} · {}", size_words(j.at.total), clock(j.ended)),
        State::Done => clock(j.ended),
        State::Failed => or(&j.why, "It failed").into(),
        State::Canceled => "Canceled".into(),
    }
}

fn or<'a>(s: &'a str, none: &'a str) -> &'a str {
    if s.is_empty() { none } else { s }
}

/// How full the bar is; None where there is nothing to go by.
pub fn full(j: &Job) -> Option<f32> {
    let counted = j.at.total > 0 && !j.state.over();
    counted.then(|| (j.at.done as f64 / j.at.total as f64).clamp(0.0, 1.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_protocol::transfers::At;

    #[test]
    fn a_job_reads_plainly() {
        assert_eq!(part(2_700_000_000, 5_900_000_000), "2.7 of 5.9 GB");
        assert_eq!(part(853_000_000, 1_200_000_000), "853.0 MB of 1.2 GB");
        assert_eq!(part(5_000_000, 0), "5.0 MB");
        let said: Vec<String> = [3, 12, 29, 58, 94, 3500, 3600, 5000].into_iter().map(left).collect();
        assert_eq!(
            said,
            [
                "a few seconds left",
                "about 20 s left",
                "about 30 s left",
                "about 1 min left",
                "about 2 min left",
                "about 58 min left",
                "about 1 h left",
                "about 1 h 20 min left"
            ]
        );
        let at = At { done: 2_700_000_000, total: 5_900_000_000, ..Default::default() };
        let mut j = Job {
            id: 1,
            title: "11 items".into(),
            way: "Copying from Downloads to USB".into(),
            drive: "USB".into(),
            pauses: true,
            state: State::Running,
            at,
            speed: 34_000_000,
            left: 94,
            why: String::new(),
            ended: 0,
        };
        let clock = |_| "8:14 PM".to_string();
        assert_eq!(stands(&j, clock), "2.7 of 5.9 GB · 34 MB/s · about 2 min left");
        (j.speed, j.left) = (0, 0);
        assert_eq!(stands(&j, clock), "2.7 of 5.9 GB", "too soon for a speed");
        assert_eq!(full(&j).map(|f| (f * 100.0).round()), Some(46.0));
        j.at.finishing = true;
        assert_eq!(stands(&j, clock), "Finishing writing to USB");
        assert_eq!(way(&j), "Copying from Downloads to USB");
        j.state = State::Done;
        assert_eq!(way(&j), "Copied from Downloads to USB");
        assert_eq!((stands(&j, clock).as_str(), full(&j)), ("5.9 GB · 8:14 PM", None));
        (j.state, j.at) = (State::Waiting, At::default());
        assert_eq!(stands(&j, clock), "Waiting for USB");
    }
}
