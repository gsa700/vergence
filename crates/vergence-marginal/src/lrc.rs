//! Synced lyrics in the LRC form: "[01:12.40] a line", one time per line (or
//! several, for a line sung more than once), with header tags like
//! `[ar:Artist]` and `[offset:+250]`. Spindle's Lrc, which Marginal and
//! Deadwax share: read leniently, written plainly.
//!
//! The timing functions work on the editor's text line by line: a line keeps
//! its words and gets (or loses, or moves) the one time at its start. Header
//! tags and blank lines are never timed. No pattern engine: everything here
//! looks at each line once, so a 600 KB lyric with no times stays quick
//! (Spindle's review found 10 s for one with a backtracking pattern).

use crate::fields::tidy_lyrics;
use crate::read::{Lyrics, lyrics_kind};

/// The most minutes a stamp may say (999:59.999), so nothing overflows.
const MAX_MINUTES: u64 = 999;

/// One stamp at the start of `s` ("[mm:ss]", "[mm:ss.xx]", "[mm:ss:xxx]"):
/// its time in milliseconds and its length in bytes.
fn stamp(s: &str) -> Option<(u64, usize)> {
    let b = s.as_bytes();
    if b.first() != Some(&b'[') {
        return None;
    }
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let m = digits(1);
    if !(1..=3).contains(&m) || b.get(1 + m) != Some(&b':') {
        return None;
    }
    let s0 = 2 + m;
    if digits(s0) != 2 {
        return None;
    }
    let minutes: u64 = s[1..1 + m].parse().ok()?;
    let seconds: u64 = s[s0..s0 + 2].parse().ok()?;
    let mut at = s0 + 2;
    let mut ms = 0u64;
    if matches!(b.get(at), Some(b'.' | b':')) {
        let f = digits(at + 1);
        if !(1..=3).contains(&f) {
            return None;
        }
        let frac = &s[at + 1..at + 1 + f];
        ms = format!("{frac:0<3}").parse().ok()?;
        at += 1 + f;
    }
    if b.get(at) != Some(&b']') || minutes > MAX_MINUTES {
        return None;
    }
    Some(((minutes * 60 + seconds) * 1000 + ms, at + 1))
}

/// The stamps at a line's start (spaces between them allowed) and where its
/// words begin.
fn start_stamps(line: &str) -> (Vec<u64>, usize) {
    let mut at = line.len() - line.trim_start().len();
    let mut found = Vec::new();
    while let Some((t, n)) = stamp(&line[at..]) {
        found.push(t);
        at += n;
        at += line[at..].len() - line[at..].trim_start().len();
    }
    if found.is_empty() { (found, 0) } else { (found, at) }
}

/// A header tag on a line of its own: `[ar:…]`, `[offset:…]` and the rest.
fn is_header(line: &str) -> bool {
    let t = line.trim();
    let Some(inner) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) else { return false };
    let Some((name, _)) = inner.split_once(':') else { return false };
    if inner[name.len() + 1..].contains(']') {
        return false;
    }
    matches!(
        name.to_ascii_lowercase().as_str(),
        "ar" | "ti" | "al" | "by" | "au" | "length" | "offset" | "re" | "ve" | "#"
    )
}

/// None, words only, or synced.
pub fn kind_of(text: &str) -> Lyrics {
    lyrics_kind(Some(text))
}

/// What lyrics are compared and kept as.
pub fn tidy(text: &str) -> String {
    tidy_lyrics(text)
}

/// The `[offset:]` in milliseconds as written (positive: the lyrics come
/// sooner), or 0. More than seven digits is no offset (one of eleven took
/// Spindle down on Play).
pub fn offset(text: &str) -> i64 {
    for line in text.lines() {
        let t = line.trim_start_matches([' ', '\t']);
        if t.len() < 8 || !t[..8].eq_ignore_ascii_case("[offset:") {
            continue;
        }
        let Some(end) = t.find(']') else { continue };
        let n = t[8..end].trim_matches([' ', '\t']);
        let digits = n.trim_start_matches(['+', '-']);
        if (1..=7).contains(&digits.len())
            && digits.bytes().all(|c| c.is_ascii_digit())
            && n.len() - digits.len() <= 1
            && let Ok(v) = n.trim_start_matches('+').parse::<i64>()
        {
            return v;
        }
    }
    0
}

/// "[mm:ss.xx] words", hundredths as most players write them.
pub fn format(ms: u64, words: &str) -> String {
    let line = format!("[{:02}:{:02}.{:02}] {words}", ms / 60_000, ms / 1000 % 60, ms % 1000 / 10);
    line.trim_end().to_string()
}

/// The words alone: times taken out, header tags dropped. Plain text comes
/// back as it was, tidied.
pub fn plain(text: &str) -> String {
    if kind_of(text) != Lyrics::Synced {
        return tidy(text);
    }
    let lines: Vec<String> = lines(text).into_iter().filter(|l| !is_header(l)).map(|l| strip_all(&l)).collect();
    tidy(&lines.join("\n"))
}

/// A line with every stamp in it taken out (a stamp in the middle too, as
/// some files have for words sung again).
fn strip_all(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        match stamp(&rest[i..]) {
            Some((_, n)) => rest = &rest[i + n..],
            None => {
                out.push('[');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// The lines as the editor shows them.
pub fn lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(str::to_string).collect()
}

/// The words of a line, any times at its start taken off.
pub fn words(line: &str) -> &str {
    let (found, at) = start_stamps(line);
    if found.is_empty() { line.trim() } else { line[at..].trim() }
}

/// Whether line `i` takes a time: words, not a header or blank.
pub fn timeable(lines: &[String], i: usize) -> bool {
    lines.get(i).is_some_and(|l| !words(l).is_empty() && !is_header(l))
}

/// A line's time as written (its earliest start stamp), [offset:] not
/// applied: what the editor shows and changes.
pub fn time_of(line: &str) -> Option<u64> {
    if is_header(line) {
        return None;
    }
    start_stamps(line).0.into_iter().min()
}

/// Every line's time, read once per edit so the clock is not re-reading the
/// whole lyric 20 times a second.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    pub lines: Vec<String>,
    pub times: Vec<Option<u64>>,
    pub offset: i64,
}

impl Timeline {
    pub fn of(text: &str) -> Timeline {
        let lines = lines(text);
        let times = lines.iter().map(|l| time_of(l)).collect();
        Timeline { lines, times, offset: offset(text) }
    }

    /// The line being sung at `ms` into the track: the latest timed line at
    /// or before it, [offset:] applied.
    pub fn line_at(&self, ms: u64) -> Option<usize> {
        let mut found: Option<usize> = None;
        for (i, t) in self.times.iter().enumerate() {
            let Some(t) = *t else { continue };
            if t as i64 - self.offset <= ms as i64 && found.is_none_or(|f| t >= self.times[f].unwrap_or(0)) {
                found = Some(i);
            }
        }
        found
    }
}

/// Line `i` with `ms` at its start in place of any it had.
pub fn set_time(text: &str, i: usize, ms: i64) -> String {
    let mut ls = lines(text);
    if !timeable(&ls, i) {
        return text.to_string();
    }
    ls[i] = format(ms.max(0) as u64, words(&ls[i]));
    ls.join("\n")
}

/// Line `i` with its time taken off: the words alone again.
pub fn clear_time(text: &str, i: usize) -> String {
    let mut ls = lines(text);
    match ls.get(i) {
        Some(l) if time_of(l).is_some() => {
            ls[i] = words(&ls[i]).to_string();
            ls.join("\n")
        }
        _ => text.to_string(),
    }
}

/// Line `i`'s time moved by `delta_ms` (a line without one is left alone).
pub fn nudge(text: &str, i: usize, delta_ms: i64) -> String {
    match lines(text).get(i).and_then(|l| time_of(l)) {
        Some(t) => set_time(text, i, t as i64 + delta_ms),
        None => text.to_string(),
    }
}

/// Every timed line moved by `delta_ms`: for lyrics early or late throughout
/// (another edition's intro, a different master). One pass over the lines.
pub fn shift_all(text: &str, delta_ms: i64) -> String {
    let mut ls = lines(text);
    let mut changed = false;
    for i in 0..ls.len() {
        if !timeable(&ls, i) {
            continue;
        }
        if let Some(t) = time_of(&ls[i]) {
            ls[i] = format((t as i64 + delta_ms).max(0) as u64, words(&ls[i]));
            changed = true;
        }
    }
    if changed { ls.join("\n") } else { text.to_string() }
}

/// The next line after `i` (None: from the start) that takes a time.
pub fn next_timeable(text: &str, i: Option<usize>) -> Option<usize> {
    let ls = lines(text);
    let from = i.map_or(0, |i| i + 1);
    (from..ls.len()).find(|&j| timeable(&ls, j))
}

/// "synced · 42 lines" or "plain · 31 lines", for Pending; None for none.
pub fn summary(text: Option<&str>) -> Option<String> {
    let text = text.filter(|t| !t.trim().is_empty())?;
    let kind = if kind_of(text) == Lyrics::Synced { "synced" } else { "plain" };
    let n = tidy(text).split('\n').filter(|l| !l.trim().is_empty()).count();
    Some(format!("{kind} · {n} line{}", if n == 1 { "" } else { "s" }))
}

/// A time as the player shows it: "3:07.4", "1:02:03.0".
pub fn clock(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let (h, m, s, t) = (tenths / 36_000, tenths / 600 % 60, tenths / 10 % 60, tenths % 10);
    if h > 0 { format!("{h}:{m:02}:{s:02}.{t}") } else { format!("{m}:{s:02}.{t}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_read_as_found_in_the_wild() {
        assert_eq!(stamp("[01:23.45]"), Some((83_450, 10)));
        assert_eq!(stamp("[1:23]"), Some((83_000, 6)));
        assert_eq!(stamp("[100:00.5]"), Some((6_000_500, 10)));
        assert_eq!(stamp("[01:23:456]"), Some((83_456, 11)));
        assert_eq!(stamp("[01:2]"), None);
        assert_eq!(stamp("[1000:00]"), None);
        assert_eq!(stamp("[ar:x]"), None);
        assert_eq!(time_of("[00:12.00][01:30.00] chorus"), Some(12_000));
        assert_eq!(words("[00:12.00] [01:30.00] chorus "), "chorus");
        assert_eq!(time_of("[offset:+250]"), None);
    }

    #[test]
    fn plain_drops_times_and_headers() {
        let synced = "[ar:Someone]\n[00:01.00] one\n[00:02.50]two [00:09.00]\n\n[00:03.00] three";
        assert_eq!(plain(synced), "one\ntwo\n\nthree");
        assert_eq!(plain("just words  \r\nhere\n"), "just words\nhere");
        assert_eq!(kind_of(synced), Lyrics::Synced);
    }

    #[test]
    fn offsets_within_reason() {
        assert_eq!(offset("[offset:+250]\n[00:01.00] a"), 250);
        assert_eq!(offset("[OFFSET: -1200 ]"), -1200);
        assert_eq!(offset("[offset:99999999999]"), 0);
        assert_eq!(offset("[offset:+-5]"), 0);
        assert_eq!(offset("none"), 0);
    }

    #[test]
    fn timing_by_hand() {
        let text = "[ti:Song]\nfirst\n\nsecond\nthird";
        assert_eq!(next_timeable(text, None), Some(1));
        assert_eq!(next_timeable(text, Some(1)), Some(3));
        let t = set_time(text, 1, 1234);
        assert_eq!(lines(&t)[1], "[00:01.23] first");
        assert_eq!(set_time(&t, 2, 5000), t, "a blank line takes no time");
        assert_eq!(set_time(&t, 0, 5000), t, "a header takes no time");
        let t = set_time(&t, 3, 65_000);
        assert_eq!(lines(&nudge(&t, 3, -100))[3], "[01:04.90] second");
        assert_eq!(lines(&nudge(&t, 1, -5000))[1], "[00:00.00] first", "never before the start");
        assert_eq!(clear_time(&t, 3), set_time(text, 1, 1234));
        let s = shift_all(&t, 1000);
        assert_eq!(lines(&s)[1], "[00:02.23] first");
        assert_eq!(lines(&s)[3], "[01:06.00] second");
        assert_eq!(lines(&s)[4], "third", "an untimed line stays untimed");
    }

    #[test]
    fn the_line_being_sung() {
        let tl = Timeline::of("[offset:500]\n[00:01.00] a\n[00:03.00] b\nno time\n[00:02.00] c");
        assert_eq!(tl.line_at(0), None);
        assert_eq!(tl.line_at(600), Some(1), "offset: half a second sooner");
        assert_eq!(tl.line_at(1600), Some(4), "out of order: by time, not place");
        assert_eq!(tl.line_at(9000), Some(2));
    }

    #[test]
    fn summaries_and_clocks() {
        assert_eq!(summary(Some("[00:01.00] a\n\n[00:02.00] b")).as_deref(), Some("synced · 2 lines"));
        assert_eq!(summary(Some("one")).as_deref(), Some("plain · 1 line"));
        assert_eq!(summary(Some("  ")), None);
        assert_eq!(clock(187.44), "3:07.4");
        assert_eq!(clock(3723.0), "1:02:03.0");
    }

    #[test]
    fn a_long_lyric_with_no_times_is_quick() {
        let big = "[".repeat(300_000) + &"word\n".repeat(60_000);
        let start = std::time::Instant::now();
        let _ = (plain(&big), Timeline::of(&big), offset(&big), shift_all(&big, 100));
        assert!(start.elapsed().as_secs() < 3, "{:?}", start.elapsed());
    }
}
