//! Navigate's downloads, as their button and panel say them.
//!
//! One button says it all (as Firefox's does): the arrow is a vessel that
//! fills as the downloads come, stays full when one has finished and has
//! not been looked at, and opens the panel, where each download is a row
//! with the one thing to do with it now.
//!
//! The list itself is the web service's (vergence_web::downloads): one
//! for the session, so every Navigate window shows the same downloads.
//! Here is only how it reads.

use vergence_protocol::web::{DownloadInfo, DownloadState};

/// A download's file name.
pub fn name(d: &DownloadInfo) -> String {
    std::path::Path::new(&d.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The line under a download's name: how far it is, or how it ended.
/// `clock` gives a time of day for seconds since 1970.
pub fn words(d: &DownloadInfo, now: u64, clock: impl Fn(u64) -> String) -> String {
    match d.state {
        DownloadState::Running => {
            let mut w = match (d.received, d.total) {
                (r, t) if t > 0 => format!("{} of {}", size_words(r), size_words(t)),
                (r, _) if r > 0 => size_words(r),
                _ => "Starting…".to_string(),
            };
            // How long is left, once there is something to go by.
            let took = now.saturating_sub(d.began);
            if d.total > d.received && d.received > 0 && took >= 3 {
                let left = (d.total - d.received) as f64 / (d.received as f64 / took as f64);
                w.push_str(&format!(" · {}", left_words(left as u64)));
            }
            w
        }
        DownloadState::Done => format!("{} · {}", size_words(d.total), clock(d.ended)),
        DownloadState::Canceled => "Canceled".to_string(),
        DownloadState::Failed if d.why.is_empty() => "Failed".to_string(),
        DownloadState::Failed => format!("Failed: {}", d.why),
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

/// What the arrow shows for these downloads.
pub fn vessel(list: &[DownloadInfo]) -> Vessel {
    let running: Vec<&DownloadInfo> = list.iter().filter(|d| d.state == DownloadState::Running).collect();
    if !running.is_empty() {
        // By their bytes where every one says how many there are; else by
        // how far each says it is, each counted alike.
        if running.iter().all(|d| d.total > 0) {
            let (got, all) = running.iter().fold((0u64, 0u64), |a, d| (a.0 + d.received.min(d.total), a.1 + d.total));
            return Vessel::Level(got as f64 / all as f64);
        }
        return if running.iter().all(|d| d.fraction == 0.0) {
            Vessel::Coming
        } else {
            Vessel::Level(running.iter().map(|d| d.fraction).sum::<f64>() / running.len() as f64)
        };
    }
    let unseen = |d: &&DownloadInfo| !d.seen;
    if list.iter().filter(unseen).any(|d| d.state == DownloadState::Failed) {
        Vessel::Failed
    } else if list.iter().filter(unseen).any(|d| d.state == DownloadState::Done) {
        Vessel::Full
    } else {
        Vessel::Empty
    }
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

/// Whether a file by this name is a program: shown in FileView from the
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

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(t: u64) -> String {
        format!("at {t}")
    }

    fn coming(id: u32, fraction: f64, received: u64, total: u64) -> DownloadInfo {
        DownloadInfo {
            id,
            path: format!("/home/me/Downloads/file{id}.iso"),
            uri: "https://example.org/file.iso".into(),
            began: 1000,
            ended: 0,
            state: DownloadState::Running,
            fraction,
            received,
            total,
            why: String::new(),
            seen: false,
        }
    }

    fn ended(id: u32, state: DownloadState, seen: bool) -> DownloadInfo {
        DownloadInfo { state, seen, ended: 1040, fraction: 0.0, ..coming(id, 0.0, 80_000_000, 80_000_000) }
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
    fn a_row_says_how_it_stands() {
        assert_eq!(words(&coming(1, 0.0, 0, 0), 1000, clock), "Starting…");
        // 20 MB in 10 s: 60 MB left is 30 s.
        let d = coming(1, 0.25, 20_000_000, 80_000_000);
        assert_eq!(words(&d, 1010, clock), "20.0 MB of 80.0 MB · about 30 s left");
        assert_eq!(words(&d, 1001, clock), "20.0 MB of 80.0 MB", "too soon to say how long");
        assert_eq!(words(&coming(1, 0.0, 5_000, 0), 1010, clock), "5.0 KB", "the site did not say how much");
        assert_eq!(words(&ended(1, DownloadState::Done, false), 2000, clock), "80.0 MB · at 1040");
        assert_eq!(words(&ended(1, DownloadState::Canceled, true), 2000, clock), "Canceled");
        let mut f = ended(1, DownloadState::Failed, false);
        assert_eq!(words(&f, 2000, clock), "Failed");
        f.why = "The connection was lost".into();
        assert_eq!(words(&f, 2000, clock), "Failed: The connection was lost");
        assert_eq!(name(&f), "file1.iso");
    }

    #[test]
    fn the_vessel_is_all_of_them_together() {
        assert_eq!(vessel(&[]), Vessel::Empty);
        assert_eq!(vessel(&[coming(1, 0.0, 0, 0)]), Vessel::Coming, "nothing known yet");
        assert_eq!(vessel(&[coming(1, 0.1, 10, 100), coming(2, 0.5, 150, 300)]), Vessel::Level(0.4), "160 of 400");
        // One does not say how large it is: each counted alike, by how far it says.
        assert_eq!(vessel(&[coming(1, 0.1, 10, 100), coming(2, 0.5, 150, 0)]), Vessel::Level(0.3));
        // What still comes is what the arrow shows, whatever has ended.
        assert_eq!(vessel(&[coming(1, 0.5, 1, 2), ended(2, DownloadState::Done, false)]), Vessel::Level(0.5));
        assert_eq!(vessel(&[ended(1, DownloadState::Done, false)]), Vessel::Full, "finished, not looked at");
        assert_eq!(vessel(&[ended(1, DownloadState::Done, true)]), Vessel::Empty);
        let both = [ended(1, DownloadState::Done, false), ended(2, DownloadState::Failed, false)];
        assert_eq!(vessel(&both), Vessel::Failed, "the failure is what there is to look at");
        assert_eq!(vessel(&[ended(1, DownloadState::Canceled, true)]), Vessel::Empty);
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
