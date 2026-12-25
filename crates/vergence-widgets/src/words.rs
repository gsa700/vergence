//! What went wrong, in words a person reads: no error codes, no "os error
//! 2". One way for every app, so the same failure reads the same anywhere.

/// Why a file or folder could not be used, from the system's error.
pub fn io_problem(e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NotFound => "It is not there any more.".into(),
        K::PermissionDenied => "You may not read it.".into(),
        K::IsADirectory => "It is a folder.".into(),
        K::NotADirectory => "A part of its path is a file, not a folder.".into(),
        K::StorageFull => "The disk is full.".into(),
        K::ReadOnlyFilesystem => "The disk it is on can only be read.".into(),
        K::TimedOut => "It took too long to answer.".into(),
        K::UnexpectedEof | K::InvalidData => "It is damaged or not what its name says.".into(),
        K::Interrupted | K::WouldBlock => "It was busy; try again.".into(),
        _ => {
            // Anything else: the system's words, without the code after them.
            let s = e.to_string();
            let s = s.split(" (os error").next().unwrap_or(&s).trim().to_string();
            let mut c = s.chars();
            match c.next() {
                Some(f) => format!("{}{}.", f.to_uppercase(), c.as_str().trim_end_matches('.')),
                None => "Something went wrong.".into(),
            }
        }
    }
}

/// The words for an error met writing a file (saving, copying), in a
/// person's terms; as [`io_problem`] where reading and writing say the same.
pub fn io_write_problem(e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::PermissionDenied => "You may not change files there.".into(),
        K::StorageFull => "The disk is full.".into(),
        K::ReadOnlyFilesystem => "The disk it is on can only be read.".into(),
        K::NotFound => "The folder it goes in is not there any more.".into(),
        _ => io_problem(e),
    }
}

/// A settings file that could not be changed (vergence_config's errors:
/// "<path> could not be changed (<the system's words>)"), as a person reads
/// it: the home folder as ~, no error codes. APP-30.
pub fn not_kept(e: &str) -> String {
    let mut s = e.to_string();
    if let Some(home) = std::env::var("HOME").ok().filter(|h| h.len() > 1) {
        s = s.replace(&home, "~");
    }
    while let Some(at) = s.find(" (os error ") {
        let end = s[at..].find(')').map_or(s.len(), |k| at + k + 1);
        s.replace_range(at..end, "");
    }
    format!("Not kept: {}.", s.trim_end_matches('.'))
}

/// A program that did not start, in a person's words. APP-30.
pub fn not_started(name: &str, e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    let why = match e.kind() {
        K::NotFound => "it is not installed.".to_string(),
        K::PermissionDenied => "it may not be run.".to_string(),
        _ => {
            let w = io_problem(e);
            let mut c = w.chars();
            c.next().map_or(w.clone(), |f| format!("{}{}", f.to_lowercase(), c.as_str()))
        }
    };
    format!("{name} could not be started: {why}")
}

/// Says something to the person on the session's notification card (its
/// own words, from the app): for a failure of an action the person asked
/// for in a window with no place to say it (APP-30). Outside a Vergence
/// session, or with no bus, it is only logged.
pub fn card(app_id: &str, summary: &str, body: &str) {
    if std::env::var_os(vergence_protocol::BUS_ENV).is_some()
        && let Ok(mut bus) = vergence_protocol::Client::connect(app_id)
        && bus
            .request(|serial| vergence_protocol::bus::ClientMsg::Notify {
                serial,
                replaces: 0,
                summary: summary.into(),
                body: body.into(),
                urgency: 1,
                timeout_ms: -1,
                actions: Vec::new(),
            })
            .is_ok()
    {
        return;
    }
    eprintln!("{app_id}: {summary}: {body}");
}

/// Text broken into at most `most` lines, each within `room` as `width`
/// measures it, for names: broken after a space or a mark (`-`, `_`)
/// when one is near the line's end, else anywhere, since a file's name may
/// have no spaces. True with it if the last line was cut, with "…".
pub fn fit_lines(text: &str, room: f32, most: usize, width: &mut dyn FnMut(&str) -> f32) -> (Vec<String>, bool) {
    let chars: Vec<char> = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let mut lines: Vec<String> = Vec::new();
    let mut from = 0;
    loop {
        let rest: String = chars[from..].iter().collect();
        if width(&rest) <= room {
            lines.push(rest);
            return (lines, false);
        }
        let last = lines.len() + 1 >= most.max(1);
        let end = if last { "…" } else { "" };
        // The most characters that fit, at least one.
        let (mut lo, mut hi) = (1, chars.len() - from);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let t: String = chars[from..from + mid].iter().collect::<String>() + end;
            if width(&t) <= room { lo = mid } else { hi = mid - 1 }
        }
        if last {
            lines.push(chars[from..from + lo].iter().collect::<String>().trim_end().to_string() + end);
            return (lines, true);
        }
        let at = (lo / 3 + 1..=lo)
            .rev()
            .find(|&n| matches!(chars[from + n - 1], ' ' | '-' | '_') || chars.get(from + n) == Some(&' '))
            .unwrap_or(lo);
        lines.push(chars[from..from + at].iter().collect::<String>().trim_end().to_string());
        from += at;
        while chars.get(from) == Some(&' ') {
            from += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_break_at_their_marks_and_the_last_line_is_cut() {
        // Every character one wide.
        let mut w = |s: &str| s.chars().count() as f32;
        let one = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(fit_lines("short.txt", 12.0, 2, &mut w), (one(&["short.txt"]), false));
        assert_eq!(fit_lines("Holiday photos 2026", 12.0, 2, &mut w), (one(&["Holiday", "photos 2026"]), false));
        assert_eq!(fit_lines("tax-return-2026.pdf", 12.0, 2, &mut w), (one(&["tax-return-", "2026.pdf"]), false));
        assert_eq!(
            fit_lines("Holiday photos from the lake", 12.0, 2, &mut w),
            (one(&["Holiday", "photos from…"]), true)
        );
        // A word goes whole to the next line even when that leaves this one short.
        assert_eq!(fit_lines("second draft.txt", 15.0, 3, &mut w).0, one(&["second", "draft.txt"]));
        // No place to break, and no room at all: still ends.
        assert_eq!(fit_lines("abcdefghij", 4.0, 9, &mut w).0, one(&["abcd", "efgh", "ij"]));
        assert_eq!(fit_lines("abc", 0.0, 2, &mut w).0.len(), 2);
        assert_eq!(fit_lines("", 4.0, 2, &mut w), (one(&[""]), false));
    }
    use std::io::{Error, ErrorKind};

    #[test]
    fn no_codes_in_the_words() {
        let missing = std::fs::read("/nonexistent/vergence-words-test").unwrap_err();
        assert_eq!(io_problem(&missing), "It is not there any more.");
        assert_eq!(io_problem(&Error::from_raw_os_error(5)), "Input/output error.");
        assert!(!io_problem(&Error::other("odd thing")).contains("os error"));
        assert_eq!(io_write_problem(&Error::from_raw_os_error(30)), "The disk it is on can only be read.");
        assert_eq!(io_write_problem(&Error::from_raw_os_error(28)), "The disk is full.");
        assert_eq!(io_write_problem(&Error::from_raw_os_error(13)), "You may not change files there.");
        assert_eq!(io_write_problem(&Error::from_raw_os_error(5)), "Input/output error.");
        let kept = not_kept("/somewhere/desktop.toml could not be changed (Read-only file system (os error 30))");
        assert_eq!(kept, "Not kept: /somewhere/desktop.toml could not be changed (Read-only file system).");
        assert_eq!(
            not_started("Terminal", &Error::from(ErrorKind::NotFound)),
            "Terminal could not be started: it is not installed."
        );
        assert!(!not_started("X", &Error::from_raw_os_error(5)).contains("os error"));
        assert_eq!(io_problem(&Error::from(ErrorKind::PermissionDenied)), "You may not read it.");
    }
}
