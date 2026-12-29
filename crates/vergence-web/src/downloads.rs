//! The downloads' list: one for the session, kept by the service that
//! does the downloading, so every program shows the same list and any of
//! them can stop a download or take one out of it.
//!
//! The list is history: the last [`KEPT`] are kept between starts, the
//! person's alone, and Clear History takes what began in the time cleared.
//! Nothing here ever touches the files.

use vergence_protocol::web::{DownloadInfo, DownloadState};

/// Ended downloads kept in the list at most: past it, the oldest go.
pub const KEPT: usize = 50;

/// Why a download did not come when the last program that could show it went,
/// where the desktop has no list of its own that shows it: nothing is fetched
/// that nobody can see or stop.
pub const CLOSED: &str = "Navigate was closed before it finished";

/// Why one that was coming when the service ended did not.
pub const CUT_OFF: &str = "It was cut off before it finished";

/// The downloads, newest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct List {
    pub entries: Vec<DownloadInfo>,
}

impl List {
    /// The highest number in the list: a new download's is above it.
    pub fn top(&self) -> u32 {
        self.entries.iter().map(|e| e.id).max().unwrap_or(0)
    }

    /// Download `id` begins, saved to `path`.
    pub fn begin(&mut self, id: u32, path: &str, uri: &str, now: u64) {
        self.entries.retain(|e| e.id != id);
        self.entries.insert(
            0,
            DownloadInfo {
                id,
                path: path.into(),
                uri: uri.into(),
                began: now,
                ended: 0,
                state: DownloadState::Running,
                fraction: 0.0,
                received: 0,
                total: 0,
                why: String::new(),
                seen: false,
            },
        );
        self.trim();
    }

    fn running_mut(&mut self, id: u32) -> Option<&mut DownloadInfo> {
        self.entries.iter_mut().find(|e| e.id == id && e.state == DownloadState::Running)
    }

    pub fn running(&self) -> bool {
        self.entries.iter().any(|e| e.state == DownloadState::Running)
    }

    /// How far download `id` is, and its bytes so far and in all where
    /// known. True if that changed what a list shows.
    pub fn progress(&mut self, id: u32, to: f64, bytes: Option<(u64, u64)>) -> bool {
        let Some(e) = self.running_mut(id) else { return false };
        let to = if to.is_finite() { to.clamp(0.0, 1.0) } else { 0.0 };
        let mut changed = (to - e.fraction).abs() >= 0.002;
        if changed {
            e.fraction = to;
        }
        if let Some((received, total)) = bytes
            && (e.received, e.total) != (received, total)
        {
            (e.received, e.total) = (received, total);
            changed = true;
        }
        changed
    }

    /// Download `id` has come, and goes on to its drive: `words` say what is
    /// done with it now, in the place of why it failed.
    pub fn stage(&mut self, id: u32, words: &str) {
        if let Some(e) = self.running_mut(id)
            && e.why != words
        {
            e.why = words.into();
        }
    }

    /// Download `id` ended: saved at `path` (`size` bytes), or not
    /// (`error` says why; neither: canceled). False if it was not in
    /// the list, or had ended already.
    pub fn ended(&mut self, id: u32, path: &str, error: &str, size: u64, now: u64) -> bool {
        let Some(e) = self.running_mut(id) else { return false };
        e.ended = now;
        e.why.clear();
        if !path.is_empty() {
            e.path = path.into();
            e.state = DownloadState::Done;
            (e.fraction, e.received, e.total) = (1.0, size, size);
        } else if error.is_empty() {
            e.state = DownloadState::Canceled;
            // Stopped by the person: there is nothing new to look at.
            e.seen = true;
        } else {
            e.state = DownloadState::Failed;
            e.why = error.into();
        }
        self.trim();
        true
    }

    /// The list was looked at: what has ended is seen. True if that
    /// changed anything.
    pub fn look(&mut self) -> bool {
        let mut changed = false;
        for e in &mut self.entries {
            if e.state != DownloadState::Running && !e.seen {
                e.seen = true;
                changed = true;
            }
        }
        changed
    }

    /// Entry `id` out of the list (not one still coming). True if it went.
    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id || e.state == DownloadState::Running);
        self.entries.len() != before
    }

    /// History cleared from `since` on (0: all of it), or the list
    /// emptied by the person (0): what began then and has ended goes. One
    /// still coming stays: it is happening now.
    pub fn clear_since(&mut self, since: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.state == DownloadState::Running || e.began < since);
        self.entries.len() != before
    }

    /// The oldest ended ones go past [`KEPT`].
    fn trim(&mut self) {
        let mut ended = self.entries.iter().filter(|e| e.state != DownloadState::Running).count();
        while ended > KEPT {
            match self.entries.iter().rposition(|e| e.state != DownloadState::Running) {
                Some(i) => {
                    self.entries.remove(i);
                    ended -= 1;
                }
                None => break,
            }
        }
    }

    /// As the file keeps it: a line for each download, newest first: its
    /// state (done, canceled, failed), when it began and ended, its size,
    /// whether it was looked at, and tab-separated its path, its address
    /// and why it failed. One still coming is kept as failed, cut off: if
    /// the service ends without a word, that is what happened to it.
    pub fn text(&self) -> String {
        let one = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let mut out = String::new();
        for e in &self.entries {
            let (state, why) = match e.state {
                DownloadState::Done => ("done", String::new()),
                DownloadState::Canceled => ("canceled", String::new()),
                DownloadState::Failed => ("failed", e.why.clone()),
                DownloadState::Running => ("failed", CUT_OFF.to_string()),
            };
            let size = if e.state == DownloadState::Done { e.total } else { 0 };
            out.push_str(&format!(
                "{state} {} {} {size} {}\t{}\t{}\t{}\n",
                e.began,
                if e.ended == 0 { e.began } else { e.ended },
                if e.seen { "seen" } else { "new" },
                one(&e.path),
                one(&e.uri),
                one(&why)
            ));
        }
        out
    }

    /// Read from the file's text; what makes no sense is skipped. Numbered
    /// from the oldest up, so the newest has the highest.
    pub fn parse(text: &str) -> List {
        let mut entries = Vec::new();
        for line in text.lines() {
            let mut tabs = line.split('\t');
            let (Some(head), Some(path), Some(uri)) = (tabs.next(), tabs.next(), tabs.next()) else { continue };
            let why = tabs.next().unwrap_or("");
            let f: Vec<&str> = head.split(' ').collect();
            let [state, began, ended, size, seen] = f[..] else { continue };
            let (Ok(began), Ok(ended), Ok(size)) = (began.parse::<u64>(), ended.parse::<u64>(), size.parse::<u64>())
            else {
                continue;
            };
            let state = match state {
                "done" => DownloadState::Done,
                "canceled" => DownloadState::Canceled,
                "failed" => DownloadState::Failed,
                _ => continue,
            };
            if path.is_empty() || entries.len() >= KEPT {
                continue;
            }
            let done = state == DownloadState::Done;
            entries.push(DownloadInfo {
                id: 0,
                path: path.into(),
                uri: uri.into(),
                began,
                ended,
                state,
                fraction: if done { 1.0 } else { 0.0 },
                received: if done { size } else { 0 },
                total: if done { size } else { 0 },
                why: if state == DownloadState::Failed { why.into() } else { String::new() },
                seen: seen == "seen",
            });
        }
        let n = entries.len() as u32;
        for (i, e) in entries.iter_mut().enumerate() {
            e.id = n - i as u32;
        }
        List { entries }
    }

    pub fn load(path: &std::path::Path) -> List {
        std::fs::read_to_string(path).map(|t| List::parse(&t)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(l: &List) -> Vec<&str> {
        l.entries.iter().map(|e| e.path.rsplit('/').next().unwrap_or("")).collect()
    }

    #[test]
    fn a_download_from_its_start_to_its_end() {
        let mut l = List::default();
        l.begin(1, "/home/me/Downloads/big.iso", "https://example.org/big.iso", 1000);
        assert!(l.running());
        assert!(l.progress(1, 0.25, None));
        assert!(!l.progress(1, 0.2501, None), "too little to show");
        assert!(l.progress(1, 0.2501, Some((20_000_000, 80_000_000))), "its bytes are news");
        assert!(!l.progress(1, 0.2501, Some((20_000_000, 80_000_000))));
        assert!(!l.progress(7, 0.5, None), "not in the list: a page's source read");
        assert!(l.ended(1, "/home/me/Downloads/big.iso", "", 80_000_000, 1040));
        let e = &l.entries[0];
        assert_eq!(
            (e.state, e.seen, e.ended, e.total, e.fraction),
            (DownloadState::Done, false, 1040, 80_000_000, 1.0)
        );
        assert!(!l.ended(1, "/x", "", 1, 1041), "ended once");
        assert!(!l.running());
        assert!(l.look());
        assert!(!l.look());
        assert!(l.entries[0].seen);
    }

    #[test]
    fn one_for_a_drive_says_what_is_done_with_it() {
        let mut l = List::default();
        l.begin(1, "/usb/a.iso", "https://e/a.iso", 10);
        l.stage(1, "Waiting for USB");
        assert_eq!((l.entries[0].state, l.entries[0].why.as_str()), (DownloadState::Running, "Waiting for USB"));
        assert!(l.ended(1, "/usb/a.iso", "", 5, 20));
        assert_eq!(l.entries[0].why, "", "it did not fail");
        l.stage(1, "late");
        assert_eq!(l.entries[0].why, "");
    }

    #[test]
    fn canceled_and_failed() {
        let mut l = List::default();
        l.begin(1, "/d/a", "https://e/a", 10);
        l.begin(2, "/d/b", "https://e/b", 10);
        assert!(l.ended(1, "", "The connection was lost", 0, 20));
        assert!(l.ended(2, "", "", 0, 21));
        assert_eq!(names(&l), ["b", "a"]);
        assert_eq!(
            (l.entries[1].state, l.entries[1].why.as_str(), l.entries[1].seen),
            (DownloadState::Failed, "The connection was lost", false)
        );
        assert_eq!((l.entries[0].state, l.entries[0].seen), (DownloadState::Canceled, true));
    }

    #[test]
    fn cleared_with_history_but_not_what_runs() {
        let mut l = List::default();
        l.begin(1, "/d/old", "https://e/old", 100);
        l.ended(1, "/d/old", "", 5, 110);
        l.begin(2, "/d/new", "https://e/new", 500);
        l.ended(2, "/d/new", "", 5, 510);
        l.begin(3, "/d/now", "https://e/now", 600);
        // The last while cleared: what began then goes, what still comes stays.
        assert!(l.clear_since(400));
        assert_eq!(names(&l), ["now", "old"]);
        assert!(l.clear_since(0));
        assert_eq!(names(&l), ["now"]);
        assert!(!l.remove(3), "one still coming is canceled, not removed");
        assert!(!l.clear_since(0));
    }

    #[test]
    fn kept_between_starts_the_last_fifty() {
        let mut l = List::default();
        for i in 1..=(KEPT as u32 + 5) {
            l.begin(i, &format!("/d/f{i}"), "https://e/f", 100 + i as u64);
            l.ended(i, &format!("/d/f{i}"), "", 9, 200 + i as u64);
        }
        assert_eq!(l.entries.len(), KEPT);
        assert_eq!(names(&l)[0], format!("f{}", KEPT + 5), "the newest first, the oldest gone");
        l.look();
        l.begin(900, "/d/cut off.zip", "https://e/c", 999);
        l.entries[1].state = DownloadState::Failed;
        l.entries[1].why = "The disk is full".into();
        l.entries[1].seen = false;
        l.entries[2].state = DownloadState::Canceled;
        let back = List::parse(&l.text());
        assert_eq!(back.entries.len(), KEPT);
        assert_eq!((back.entries[0].state, back.entries[0].why.as_str()), (DownloadState::Failed, CUT_OFF));
        assert_eq!(back.entries[0].path, "/d/cut off.zip");
        assert_eq!((back.entries[1].why.as_str(), back.entries[1].seen), ("The disk is full", false));
        assert_eq!(back.entries[2].state, DownloadState::Canceled);
        assert_eq!(
            (back.entries[3].state, back.entries[3].total, back.entries[3].seen),
            (DownloadState::Done, 9, true)
        );
        // Numbered from the oldest up: a new download's number is above them all.
        assert_eq!((back.entries[0].id, back.entries[KEPT - 1].id, back.top()), (KEPT as u32, 1, KEPT as u32));
        assert!(List::parse("nonsense\ndone x y z new\t/p\tu\n\n").entries.is_empty());
    }
}
