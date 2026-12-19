//! Navigate's downloads: the list behind the toolbar's button and its panel.
//!
//! One button says it all (as Firefox's does): the arrow is a vessel that
//! fills as the downloads come, stays full when one has finished and has
//! not been looked at, and opens the panel, where each download is a row
//! with the one thing to do with it now.
//!
//! The list is history: kept between sessions where history is (the last
//! [`KEPT`], in Navigate's state), and taken by Clear History from the time
//! cleared on, as the tabs' kept histories are. Clearing never touches the
//! files.

/// Downloads kept in the list at most: past it, the oldest ended ones go.
pub const KEPT: usize = 50;

/// How a download stands.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Coming: how far (0 to 1), its bytes so far and in all (0: not said).
    Running {
        fraction: f64,
        received: u64,
        total: u64,
    },
    /// Saved: its size.
    Done {
        size: u64,
    },
    Canceled,
    /// Why not.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The list's own number for it.
    pub id: u64,
    /// The web service's number, while it runs.
    pub number: Option<u32>,
    /// Where it is saved (its name is the path's last part) and from where.
    pub path: String,
    pub uri: String,
    /// When it began and ended (seconds since 1970; 0: not ended).
    pub began: u64,
    pub ended: u64,
    pub state: State,
    /// Ended, and the panel opened since.
    pub seen: bool,
}

impl Entry {
    /// Its file's name.
    pub fn name(&self) -> String {
        std::path::Path::new(&self.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    /// The line under its name: how far it is, or how it ended.
    /// `clock` gives a time of day for seconds since 1970.
    pub fn words(&self, now: u64, clock: impl Fn(u64) -> String) -> String {
        match &self.state {
            State::Running { received, total, .. } => {
                let mut w = match (*received, *total) {
                    (r, t) if t > 0 => format!("{} of {}", size_words(r), size_words(t)),
                    (r, _) if r > 0 => size_words(r),
                    _ => "Starting…".to_string(),
                };
                // How long is left, once there is something to go by.
                let took = now.saturating_sub(self.began);
                if *total > *received && *received > 0 && took >= 3 {
                    let left = (*total - *received) as f64 / (*received as f64 / took as f64);
                    w.push_str(&format!(" · {}", left_words(left as u64)));
                }
                w
            }
            State::Done { size } => format!("{} · {}", size_words(*size), clock(self.ended)),
            State::Canceled => "Canceled".to_string(),
            State::Failed(why) if why.is_empty() => "Failed".to_string(),
            State::Failed(why) => format!("Failed: {why}"),
        }
    }
}

/// What the toolbar's arrow shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Vessel {
    /// Nothing to say: an outline.
    Empty,
    /// Downloading, this far in all (0 to 1).
    Level(f64),
    /// Downloading, how much there is not known: the outline in the accent.
    Coming,
    /// Finished and not looked at: full.
    Full,
    /// One failed and was not looked at.
    Failed,
}

/// A size in words: "812 bytes", "3.4 KB", "12.4 MB", "1.2 GB" (thousands,
/// as file managers count them).
pub fn size_words(bytes: u64) -> String {
    let b = bytes as f64;
    if bytes < 1000 {
        format!("{bytes} byte{}", if bytes == 1 { "" } else { "s" })
    } else if b < 999_950.0 {
        format!("{:.1} KB", b / 1e3)
    } else if b < 999_950_000.0 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.1} GB", b / 1e9)
    }
}

/// How long is left, in words, never more exact than it is known.
pub fn left_words(secs: u64) -> String {
    match secs {
        0..=4 => "a few seconds left".to_string(),
        5..=54 => format!("about {} s left", secs.div_ceil(5) * 5),
        55..=3299 => format!("about {} min left", (secs + 30) / 60),
        _ => format!("about {} h left", (secs + 1800) / 3600),
    }
}

/// A name no longer than `most` characters, cut in its middle: its start
/// and its ending both say what it is.
pub fn middle_cut(name: &str, most: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= most || most < 5 {
        return name.to_string();
    }
    let keep = most - 1;
    let head = keep.div_ceil(2);
    let tail = keep - head;
    format!(
        "{}…{}",
        chars[..head].iter().collect::<String>().trim_end(),
        chars[chars.len() - tail..].iter().collect::<String>().trim_start()
    )
}

/// Whether a file by this name is a program: shown in Files from the
/// panel, never run from it (there is no warning before running one yet).
pub fn is_program(name: &str) -> bool {
    const PROGRAMS: [&str; 20] = [
        "sh", "bash", "zsh", "run", "bin", "appimage", "exe", "msi", "bat", "cmd", "com", "desktop", "jar", "py", "pl",
        "rb", "xbps", "deb", "rpm", "ps1",
    ];
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => PROGRAMS.contains(&ext.to_ascii_lowercase().as_str()),
        // No ending at all: could be anything; a program is the careful guess.
        _ => true,
    }
}

/// The downloads, newest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct List {
    pub entries: Vec<Entry>,
    next: u64,
}

impl List {
    /// A download begins, saved to `path`: its number in the list.
    pub fn begin(&mut self, number: u32, path: &str, uri: &str, now: u64) -> u64 {
        // The service counts from one each time it starts: an old entry by
        // that number is not this one.
        for e in &mut self.entries {
            if e.number == Some(number) {
                e.number = None;
            }
        }
        self.next += 1;
        self.entries.insert(
            0,
            Entry {
                id: self.next,
                number: Some(number),
                path: path.into(),
                uri: uri.into(),
                began: now,
                ended: 0,
                state: State::Running { fraction: 0.0, received: 0, total: 0 },
                seen: false,
            },
        );
        self.trim();
        self.next
    }

    fn running_mut(&mut self, number: u32) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.number == Some(number) && e.running())
    }

    /// How far download `number` is. True if that changed what is shown.
    pub fn progress(&mut self, number: u32, to: f64) -> bool {
        let Some(e) = self.running_mut(number) else { return false };
        let State::Running { fraction, .. } = &mut e.state else { return false };
        let to = to.clamp(0.0, 1.0);
        let changed = (to - *fraction).abs() >= 0.002;
        if changed {
            *fraction = to;
        }
        changed
    }

    /// Its bytes so far and in all. True if that changed.
    pub fn bytes(&mut self, number: u32, got: u64, all: u64) -> bool {
        let Some(e) = self.running_mut(number) else { return false };
        let State::Running { received, total, .. } = &mut e.state else { return false };
        let changed = (*received, *total) != (got, all);
        (*received, *total) = (got, all);
        changed
    }

    /// Download `number` ended: saved at `path` (`size` bytes), or not
    /// (`error` says why; neither: canceled). The entry, the first time it
    /// is told (every tab hears it).
    pub fn ended(&mut self, number: u32, path: &str, error: &str, size: u64, now: u64) -> Option<&Entry> {
        let e = self.running_mut(number)?;
        e.ended = now;
        e.number = None;
        e.state = if !path.is_empty() {
            e.path = path.into();
            State::Done { size }
        } else if error.is_empty() {
            State::Canceled
        } else {
            State::Failed(error.into())
        };
        // One the person canceled needs no looking at.
        e.seen = e.state == State::Canceled;
        let id = e.id;
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// The panel was opened: what has ended is looked at.
    pub fn look(&mut self) {
        for e in &mut self.entries {
            if !e.running() {
                e.seen = true;
            }
        }
    }

    /// What the arrow shows now.
    pub fn vessel(&self) -> Vessel {
        let running: Vec<&Entry> = self.entries.iter().filter(|e| e.running()).collect();
        if !running.is_empty() {
            // By their bytes where every one says how many there are; else
            // by how far each says it is, each counted alike.
            let sizes: Vec<(u64, u64)> = running
                .iter()
                .filter_map(|e| match e.state {
                    State::Running { received, total, .. } if total > 0 => Some((received.min(total), total)),
                    _ => None,
                })
                .collect();
            if sizes.len() == running.len() {
                let (got, all) = sizes.iter().fold((0u64, 0u64), |a, s| (a.0 + s.0, a.1 + s.1));
                return Vessel::Level(got as f64 / all as f64);
            }
            let fractions: Vec<f64> = running
                .iter()
                .filter_map(|e| match e.state {
                    State::Running { fraction, .. } => Some(fraction),
                    _ => None,
                })
                .collect();
            return if fractions.iter().all(|f| *f == 0.0) {
                Vessel::Coming
            } else {
                Vessel::Level(fractions.iter().sum::<f64>() / fractions.len() as f64)
            };
        }
        let unseen = |e: &&Entry| !e.seen;
        if self.entries.iter().filter(unseen).any(|e| matches!(e.state, State::Failed(_))) {
            Vessel::Failed
        } else if self.entries.iter().filter(unseen).any(|e| matches!(e.state, State::Done { .. })) {
            Vessel::Full
        } else {
            Vessel::Empty
        }
    }

    /// Entry `id` out of the list (not one that runs). True if it went.
    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id || e.running());
        self.entries.len() != before
    }

    /// History cleared from `since` on (0: all of it), or the list cleared
    /// by the person (0): what began then and has ended goes. What runs
    /// stays: it is happening now. The files are not touched.
    pub fn clear_since(&mut self, since: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.running() || e.began < since);
        self.entries.len() != before
    }

    /// The oldest ended ones go past [`KEPT`].
    fn trim(&mut self) {
        while self.entries.len() > KEPT {
            match self.entries.iter().rposition(|e| !e.running()) {
                Some(i) => {
                    self.entries.remove(i);
                }
                None => break,
            }
        }
    }

    /// As the state file keeps it: a line for each ended download, newest
    /// first: its state (done, canceled, failed), when it began and ended,
    /// its size, and tab-separated its path, its address and why it failed.
    /// One still running when Navigate ends is kept as failed: it was cut off.
    pub fn text(&self) -> String {
        let one = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let mut out = String::new();
        for e in &self.entries {
            let (state, size, why) = match &e.state {
                State::Done { size } => ("done", *size, String::new()),
                State::Canceled => ("canceled", 0, String::new()),
                State::Failed(why) => ("failed", 0, why.clone()),
                State::Running { .. } => ("failed", 0, "Navigate was closed before it finished".to_string()),
            };
            out.push_str(&format!(
                "{state} {} {} {size}\t{}\t{}\t{}\n",
                e.began,
                if e.ended == 0 { e.began } else { e.ended },
                one(&e.path),
                one(&e.uri),
                one(&why)
            ));
        }
        out
    }

    /// Read from the state file's text; what makes no sense is skipped.
    /// Everything read has been looked at: it is of an earlier session.
    pub fn parse(text: &str) -> List {
        let mut list = List::default();
        for line in text.lines() {
            let mut tabs = line.split('\t');
            let (Some(head), Some(path), Some(uri)) = (tabs.next(), tabs.next(), tabs.next()) else { continue };
            let why = tabs.next().unwrap_or("");
            let mut f = head.split(' ');
            let (Some(state), Some(began), Some(ended), Some(size)) = (f.next(), f.next(), f.next(), f.next()) else {
                continue;
            };
            let (Ok(began), Ok(ended), Ok(size)) = (began.parse(), ended.parse(), size.parse()) else { continue };
            let state = match state {
                "done" => State::Done { size },
                "canceled" => State::Canceled,
                "failed" => State::Failed(why.into()),
                _ => continue,
            };
            if path.is_empty() || list.entries.len() >= KEPT {
                continue;
            }
            list.next += 1;
            list.entries.push(Entry {
                id: list.next,
                number: None,
                path: path.into(),
                uri: uri.into(),
                began,
                ended,
                state,
                seen: true,
            });
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(t: u64) -> String {
        format!("at {t}")
    }

    #[test]
    fn sizes_and_times_in_words() {
        assert_eq!(size_words(1), "1 byte");
        assert_eq!(size_words(812), "812 bytes");
        assert_eq!(size_words(3_400), "3.4 KB");
        assert_eq!(size_words(12_400_000), "12.4 MB");
        assert_eq!(size_words(999_960), "1.0 MB");
        assert_eq!(size_words(1_200_000_000), "1.2 GB");
        assert_eq!(left_words(2), "a few seconds left");
        assert_eq!(left_words(27), "about 30 s left");
        assert_eq!(left_words(90), "about 2 min left");
        assert_eq!(left_words(7200), "about 2 h left");
    }

    #[test]
    fn a_download_from_its_start_to_its_end() {
        let mut l = List::default();
        let id = l.begin(1, "/home/me/Downloads/big.iso", "https://example.org/big.iso", 1000);
        assert_eq!(l.vessel(), Vessel::Coming, "nothing known yet");
        assert_eq!(l.get(id).unwrap().words(1000, clock), "Starting…");
        assert!(l.progress(1, 0.25));
        assert!(!l.progress(1, 0.2501), "too little to show");
        assert!(l.bytes(1, 20_000_000, 80_000_000));
        assert!(!l.bytes(1, 20_000_000, 80_000_000));
        assert_eq!(l.vessel(), Vessel::Level(0.25));
        // 20 MB in 10 s: 60 MB left is 30 s.
        assert_eq!(l.get(id).unwrap().words(1010, clock), "20.0 MB of 80.0 MB · about 30 s left");
        assert_eq!(l.get(id).unwrap().words(1001, clock), "20.0 MB of 80.0 MB", "too soon to say how long");
        let e = l.ended(1, "/home/me/Downloads/big.iso", "", 80_000_000, 1040).unwrap();
        assert_eq!((e.state.clone(), e.seen, e.number), (State::Done { size: 80_000_000 }, false, None));
        assert_eq!(e.words(2000, clock), "80.0 MB · at 1040");
        assert_eq!(e.name(), "big.iso");
        assert!(l.ended(1, "/x", "", 1, 1041).is_none(), "told once: every tab hears it");
        assert_eq!(l.vessel(), Vessel::Full, "finished, not looked at");
        l.look();
        assert_eq!(l.vessel(), Vessel::Empty);
    }

    #[test]
    fn the_vessel_is_all_of_them_together() {
        let mut l = List::default();
        l.begin(1, "/d/a", "https://e/a", 10);
        l.begin(2, "/d/b", "https://e/b", 10);
        l.bytes(1, 10, 100);
        l.bytes(2, 150, 300);
        assert_eq!(l.vessel(), Vessel::Level(0.4), "by their bytes: 160 of 400");
        // One does not say how large it is: each counted alike, by how far it says.
        l.bytes(2, 150, 0);
        l.progress(1, 0.1);
        l.progress(2, 0.5);
        assert_eq!(l.vessel(), Vessel::Level(0.3));
        // One failed, one canceled: the failure is what there is to look at.
        l.ended(1, "", "The connection was lost", 0, 20);
        l.ended(2, "", "", 0, 21);
        assert_eq!(l.vessel(), Vessel::Failed);
        assert_eq!(l.entries[1].words(30, clock), "Failed: The connection was lost");
        assert_eq!(l.entries[0].words(30, clock), "Canceled");
        assert!(l.entries[0].seen, "canceled by the person: nothing to look at");
        l.look();
        assert_eq!(l.vessel(), Vessel::Empty);
    }

    #[test]
    fn cleared_with_history_but_not_what_runs() {
        let mut l = List::default();
        l.begin(1, "/d/old", "https://e/old", 100);
        l.ended(1, "/d/old", "", 5, 110);
        l.begin(2, "/d/new", "https://e/new", 500);
        l.ended(2, "/d/new", "", 5, 510);
        let run = l.begin(3, "/d/now", "https://e/now", 600);
        // The last while cleared: what began then goes, what runs stays.
        assert!(l.clear_since(400));
        assert_eq!(l.entries.iter().map(|e| e.name()).collect::<Vec<_>>(), ["now", "old"]);
        // All of it.
        assert!(l.clear_since(0));
        assert_eq!(l.entries.len(), 1);
        assert!(!l.remove(run), "one that runs is canceled, not removed");
        assert!(!l.clear_since(0));
    }

    #[test]
    fn kept_between_sessions_the_last_fifty() {
        let mut l = List::default();
        for i in 0..(KEPT as u32 + 5) {
            l.begin(i, &format!("/d/f{i}"), "https://e/f", 100 + i as u64);
            l.ended(i, &format!("/d/f{i}"), "", 9, 200 + i as u64);
        }
        assert_eq!(l.entries.len(), KEPT);
        assert_eq!(l.entries[0].name(), format!("f{}", KEPT + 4), "the newest first, the oldest gone");
        l.begin(900, "/d/cut off.zip", "https://e/c", 999);
        l.entries[1].state = State::Failed("The disk is full".into());
        l.entries[2].state = State::Canceled;
        let back = List::parse(&l.text());
        assert_eq!(back.entries.len(), KEPT);
        assert_eq!(back.entries[0].state, State::Failed("Navigate was closed before it finished".into()));
        assert_eq!(back.entries[0].path, "/d/cut off.zip");
        assert_eq!(back.entries[1].state, State::Failed("The disk is full".into()));
        assert_eq!(back.entries[2].state, State::Canceled);
        assert_eq!(back.entries[3].state, State::Done { size: 9 });
        assert!(back.entries.iter().all(|e| e.seen && e.number.is_none()));
        assert_eq!(back.vessel(), Vessel::Empty, "an earlier session's: nothing new to say");
        assert!(List::parse("nonsense\ndone x y z\t/p\tu\n\n").entries.is_empty());
    }

    #[test]
    fn long_names_cut_in_the_middle() {
        assert_eq!(middle_cut("short.zip", 20), "short.zip");
        assert_eq!(middle_cut("void-live-x86_64-20250202-xfce.iso", 21), "void-live-…2-xfce.iso");
        // Counted in characters, not bytes; a space at the cut is not kept.
        assert_eq!(middle_cut("naïve résumé of everything.pdf", 12), "naïve…g.pdf");
    }

    #[test]
    fn programs_are_shown_not_run() {
        for p in ["setup.exe", "install.sh", "Tool.AppImage", "thing.desktop", "noending", "x.deb"] {
            assert!(is_program(p), "{p}");
        }
        for f in ["photo.jpg", "paper.pdf", "music.flac", "archive.tar.gz", "notes.txt"] {
            assert!(!is_program(f), "{f}");
        }
    }
}
