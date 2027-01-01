//! How far the copying is, which is most of an install: by what the copies
//! have written so far, as the kernel counts it for each process. The disk
//! itself would not say: it is compressed, and written to later.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The step's part that is the copying; the rest is for what is in memory still.
const COPIED: u64 = 90;
/// The speed is that of so long a while: of a shorter one, the time left jumps
/// about on a slow disk, which takes what it is given in bursts.
const WHILE: Duration = Duration::from_secs(45);
/// No time is said before there was so much of it to go by.
const ENOUGH: Duration = Duration::from_secs(10);

pub struct Copying {
    /// Bytes; 0 where it is not known.
    all: u64,
    /// What this process and those before had written at the start.
    before: u64,
    done: u64,
    lately: VecDeque<(Instant, u64)>,
}

impl Copying {
    /// `size`: what `df --output=used,iused` says of the system to be copied.
    pub fn new(size: &str) -> Copying {
        let before = written("self").unwrap_or_default();
        Copying { all: all(size), before, done: 0, lately: VecDeque::new() }
    }

    /// The part of the step that is done, and what is said of it.
    pub fn look(&mut self, copies: &[u32]) -> Option<(u8, String)> {
        // Of one that has ended this process has the count, from then on. Read
        // first: one that ends in between is missed once, never counted twice.
        let ended = written("self")?.saturating_sub(self.before);
        let going: u64 = copies.iter().filter_map(|n| written(&n.to_string())).sum();
        self.at(ended + going, Instant::now())
    }

    fn at(&mut self, done: u64, now: Instant) -> Option<(u8, String)> {
        if self.all == 0 {
            return None;
        }
        self.done = self.done.max(done).min(self.all);
        self.lately.push_back((now, self.done));
        while self.lately.len() > 2 && now - self.lately[1].0 >= WHILE {
            self.lately.pop_front();
        }
        let (since, had) = self.lately[0];
        let (gone, came) = ((now - since).as_secs_f64(), (self.done - had) as f64);
        let left = (self.all - self.done) as f64;
        let left = (gone >= ENOUGH.as_secs_f64() && came > 0.0).then(|| left * gone / came);
        let gb = |bytes: u64| format!("{:.1}", bytes as f64 / 1e9);
        let words = format!(
            "Copying the system ({} of {} GB){}",
            gb(self.done),
            gb(self.all),
            left.map(|s| format!(", {}", time_left(s))).unwrap_or_default()
        );
        Some(((self.done * COPIED / self.all) as u8, words))
    }

    /// For the log.
    pub fn said(&self) -> String {
        format!("copied {} of {} bytes", self.done, self.all)
    }
}

/// What is in memory still and goes to the disks.
pub struct Writing {
    begun: u64,
}

impl Writing {
    pub fn new() -> Writing {
        Writing { begun: waiting() }
    }

    pub fn look(&self) -> (u8, String) {
        self.at(waiting())
    }

    fn at(&self, left: u64) -> (u8, String) {
        let done = self.begun.saturating_sub(left);
        let part = COPIED + done * (100 - COPIED) / self.begun.max(1);
        let words = "Finishing writing to the disk";
        // Of little, the number would only flicker.
        let left = left / 1_000_000;
        (part as u8, if left < 50 { words.into() } else { format!("{words} ({left} MB left)") })
    }
}

/// In the system to be copied: what its blocks hold, without the half block
/// that is empty at the end of each file, as files go.
fn all(df: &str) -> u64 {
    let mut n = df.lines().nth(1).unwrap_or_default().split_whitespace().map_while(|n| n.parse::<u64>().ok());
    match (n.next(), n.next()) {
        (Some(used), Some(files)) => used.saturating_sub(files * 2048),
        _ => 0,
    }
}

/// By a process and those it has waited for.
fn written(process: &str) -> Option<u64> {
    number(&std::fs::read_to_string(format!("/proc/{process}/io")).ok()?, "wchar:")
}

fn waiting() -> u64 {
    let now = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    ["Dirty:", "Writeback:"].iter().filter_map(|n| number(&now, n)).sum::<u64>() * 1024
}

fn number(text: &str, name: &str) -> Option<u64> {
    text.lines().find_map(|l| l.strip_prefix(name))?.split_whitespace().next()?.parse().ok()
}

fn time_left(seconds: f64) -> String {
    match (seconds / 60.0).ceil() as u64 {
        0 | 1 => "less than a minute left".into(),
        n => format!("about {n} minutes left"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_far_the_copying_is() {
        let begin = Instant::now();
        let mut c = Copying::new("     Used  IUsed\n5004096000 2000\n");
        let mut at = |s: u64, gb: f64| c.at((gb * 1e9) as u64, begin + Duration::from_secs(s)).unwrap();
        assert_eq!(at(0, 0.0), (0, "Copying the system (0.0 of 5.0 GB)".into()));
        // No time is said before there is a speed.
        assert_eq!(at(5, 0.5), (9, "Copying the system (0.5 of 5.0 GB)".into()));
        assert_eq!(at(10, 1.0), (18, "Copying the system (1.0 of 5.0 GB), less than a minute left".into()));
        // It became slow: by what it was lately, and never back.
        assert_eq!(at(55, 1.2).1, "Copying the system (1.2 of 5.0 GB), about 15 minutes left");
        assert_eq!(at(56, 1.1).0, 21);
        assert_eq!(at(90, 9.0).0, 90);
    }

    #[test]
    fn nothing_is_said_of_what_is_not_known() {
        for df in ["", "Used IUsed\n", "Used IUsed\n- -\n"] {
            assert_eq!(Copying::new(df).at(5, Instant::now()), None, "{df}");
        }
    }

    #[test]
    fn what_is_in_memory_still() {
        let w = Writing { begun: 2_000_000_000 };
        assert_eq!(w.at(2_000_000_000), (90, "Finishing writing to the disk (2000 MB left)".into()));
        assert_eq!(w.at(1_000_000_000).0, 95);
        // Others write too.
        assert_eq!(w.at(3_000_000_000).0, 90);
        assert_eq!(w.at(1_000_000), (99, "Finishing writing to the disk".into()));
        assert_eq!(Writing { begun: 0 }.at(0).0, 90);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn what_another_process_wrote() {
        let before = written("self").unwrap();
        let mut c = std::process::Command::new("sh")
            .args(["-c", "head -c 3000000 /dev/zero; read x"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::copy(&mut std::io::Read::take(c.stdout.as_mut().unwrap(), 3_000_000), &mut std::io::sink()).unwrap();
        drop(c.stdin.take());
        c.wait().unwrap();
        assert!(written("self").unwrap() - before >= 3_000_000, "the count of one that has ended");
    }
}
