//! Links in the terminal's text: addresses found in what is on the screen
//! (http, https, ftp, mailto, file), and links a program marked itself with
//! OSC 8 (Claude Code's), whose text may say something other than where
//! they go. Ctrl+click opens either with the default application; the
//! window shows them (pointer.rs, draw.rs).
//!
//! A program that wraps a long address itself (or the terminal's own
//! wrapping) leaves it across rows with no mark of where it was cut: rows
//! are read as one while a row ends in a character at its last column and
//! the next begins with one.

use crate::grid::Grid;
use crate::select::Pos;

/// A link under the pointer: where it goes, whether a program marked it
/// (OSC 8) or it was found in the text, and the cells it covers, as (line's
/// absolute number, first column, last column).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub marked: bool,
    pub spans: Vec<(usize, usize, usize)>,
}

/// How many rows one wrapped address may take, each way from the pointer's.
const MOST_ROWS: usize = 8;

const SCHEMES: [&str; 5] = ["https://", "http://", "ftp://", "file://", "mailto:"];

/// The link at `pos` (column, line's absolute number), if there is one.
pub fn link_at(grid: &Grid, pos: Pos) -> Option<Link> {
    marked_at(grid, pos).or_else(|| found_at(grid, pos))
}

/// A link a program marked (OSC 8) under `pos`: its run of cells on that
/// line, and the runs it continues into on the lines around it.
fn marked_at(grid: &Grid, (col, row): Pos) -> Option<Link> {
    let line = grid.abs_line(row)?;
    let id = line.get(col)?.link;
    let url = grid.link_url(id)?.to_string();
    let run = |line: &[crate::grid::Cell], from: usize| {
        let (mut a, mut b) = (from, from);
        while a > 0 && line[a - 1].link == id {
            a -= 1;
        }
        while b + 1 < line.len() && line[b + 1].link == id {
            b += 1;
        }
        (a, b)
    };
    let (a, b) = run(line, col);
    let mut spans = vec![(row, a, b)];
    // Up while the run starts the line and the line before ends in it.
    let (mut r, mut start) = (row, a);
    while start == 0 && r > 0 && spans.len() < 2 * MOST_ROWS {
        let Some(prev) = grid.abs_line(r - 1) else { break };
        if prev.last().is_none_or(|c| c.link != id) {
            break;
        }
        r -= 1;
        let (pa, pb) = run(prev, prev.len() - 1);
        spans.insert(0, (r, pa, pb));
        start = pa;
    }
    // Down while the run ends the line and the next begins with it.
    let (mut r, mut end, mut len) = (row, b, line.len());
    while end + 1 == len && spans.len() < 2 * MOST_ROWS {
        let Some(next) = grid.abs_line(r + 1) else { break };
        if next.first().is_none_or(|c| c.link != id) {
            break;
        }
        r += 1;
        let (na, nb) = run(next, 0);
        spans.push((r, na, nb));
        (end, len) = (nb, next.len());
    }
    Some(Link { url, marked: true, spans })
}

/// An address in the text under `pos`.
fn found_at(grid: &Grid, (col, row): Pos) -> Option<Link> {
    let blank = |c: Option<&crate::grid::Cell>| c.is_none_or(|c| c.c == ' ' && c.width == 1);
    // The rows read as one: up and down while one runs into the next.
    let runs_on = |r: usize| {
        let (Some(a), Some(b)) = (grid.abs_line(r), grid.abs_line(r + 1)) else { return false };
        !blank(a.last()) && !blank(b.first())
    };
    let mut first = row;
    while first > 0 && row - first < MOST_ROWS && runs_on(first - 1) {
        first -= 1;
    }
    let mut last = row;
    while last - row < MOST_ROWS && runs_on(last) {
        last += 1;
    }
    // The characters, each with its cell (a wide one's right half left out).
    let mut text: Vec<char> = Vec::new();
    let mut cells: Vec<(usize, usize)> = Vec::new();
    let mut at = None;
    for r in first..=last {
        let line = grid.abs_line(r)?;
        for (c, cell) in line.iter().enumerate() {
            if cell.width == 0 {
                if r == row && c == col {
                    at = Some(text.len().saturating_sub(1));
                }
                continue;
            }
            if r == row && c == col {
                at = Some(text.len());
            }
            text.push(cell.c);
            cells.push((r, c));
        }
    }
    let (start, end) = address_at(&text, at?)?;
    let url: String = text[start..end].iter().collect();
    // The spans: one per row the address is on.
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();
    for &(r, c) in &cells[start..end] {
        let right = c + grid.abs_line(r).and_then(|l| l.get(c)).map_or(1, |cell| cell.width.max(1) as usize) - 1;
        match spans.last_mut() {
            Some(s) if s.0 == r => s.2 = right,
            _ => spans.push((r, c, right)),
        }
    }
    Some(Link { url, marked: false, spans })
}

/// The address in `text` that the character at `at` is part of: its first
/// character and the one after its last.
pub fn address_at(text: &[char], at: usize) -> Option<(usize, usize)> {
    let lower: Vec<char> = text.iter().map(|c| c.to_ascii_lowercase()).collect();
    let starts_here = |i: usize| {
        SCHEMES.iter().find(|s| {
            let s: Vec<char> = s.chars().collect();
            lower.get(i..i + s.len()) == Some(&s[..])
        })
    };
    // The last scheme that starts at or before `at`, at the start of a word.
    let mut i = at.min(text.len().saturating_sub(1)) + 1;
    while i > 0 {
        i -= 1;
        let Some(scheme) = starts_here(i) else { continue };
        if i > 0 && text[i - 1].is_alphanumeric() {
            continue;
        }
        let mut end = i + scheme.len();
        while end < text.len() && in_address(text[end]) {
            end += 1;
        }
        // Punctuation that ends a sentence, and closing brackets with no
        // opening one inside the address, are the text's, not the address's.
        while let Some(&last) = text[..end].last() {
            let unopened = |open: char, close: char| {
                last == close
                    && text[i..end].iter().filter(|c| **c == open).count()
                        < text[i..end].iter().filter(|c| **c == close).count()
            };
            if ".,;:!?'\"*".contains(last) || unopened('(', ')') || unopened('[', ']') || unopened('{', '}') {
                end -= 1;
            } else {
                break;
            }
        }
        return (end > i + scheme.len() && at < end).then_some((i, end));
    }
    None
}

/// A character an address may hold (as the address's own, not the text's
/// around it: no spaces, quotes, angle brackets or backquotes).
fn in_address(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !"<>\"`\\^|".contains(c)
}

/// Whether a link may be opened: web, mail and FTP addresses, and files on
/// this machine (a `file://` naming no host, `localhost`, or this machine;
/// one from a shell over ssh names a file on another).
pub fn openable(url: &str, me: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if ["http://", "https://", "ftp://", "mailto:"].iter().any(|s| lower.starts_with(s)) {
        return url.len() > lower.find(':').unwrap_or(0) + 3 || lower.starts_with("mailto:");
    }
    let Some(rest) = url.get(7..).filter(|_| lower.starts_with("file://")) else { return false };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    crate::program::local_folder(host, path, me).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vt::Parser;

    fn found(s: &str, at: usize) -> Option<String> {
        let text: Vec<char> = s.chars().collect();
        address_at(&text, at).map(|(a, b)| text[a..b].iter().collect())
    }

    #[test]
    fn addresses_in_text() {
        let s = "see https://example.com/a_b?q=1&r=2#top for more";
        assert_eq!(found(s, 10).as_deref(), Some("https://example.com/a_b?q=1&r=2#top"));
        assert_eq!(found(s, 4), Some("https://example.com/a_b?q=1&r=2#top".into()), "on the scheme");
        assert_eq!(found(s, 2), None, "before it");
        assert_eq!(found(s, 45), None, "after it");
        // Punctuation after it is the sentence's; brackets only if opened inside.
        assert_eq!(found("go to https://x.org/page.", 8).as_deref(), Some("https://x.org/page"));
        assert_eq!(found("(https://x.org/a)", 3).as_deref(), Some("https://x.org/a"));
        assert_eq!(
            found("https://en.wikipedia.org/wiki/Tab_(GUI)", 3).as_deref(),
            Some("https://en.wikipedia.org/wiki/Tab_(GUI)")
        );
        assert_eq!(found("<https://x.org/b>", 3).as_deref(), Some("https://x.org/b"));
        assert_eq!(found("\"http://x.org\"", 3).as_deref(), Some("http://x.org"));
        assert_eq!(found("mail mailto:a@b.org now", 8).as_deref(), Some("mailto:a@b.org"));
        assert_eq!(found("file:///home/a/b.txt", 9).as_deref(), Some("file:///home/a/b.txt"));
        // A scheme alone, or inside a word, is no address.
        assert_eq!(found("https:// alone", 2), None);
        assert_eq!(found("xhttps://x.org", 3), None);
        assert_eq!(found("HTTPS://X.ORG/A", 3).as_deref(), Some("HTTPS://X.ORG/A"));
    }

    #[test]
    fn what_may_be_opened() {
        assert!(openable("https://example.com", "box"));
        assert!(openable("mailto:a@b.org", "box"));
        assert!(openable("file:///etc/hosts", "box"));
        assert!(openable("file://localhost/etc/hosts", "box"));
        assert!(openable("file://box.lan/etc/hosts", "box"));
        assert!(!openable("file://elsewhere/etc/hosts", "box"), "another machine's file");
        assert!(!openable("javascript:alert(1)", "box"));
        assert!(!openable("ssh://box", "box"));
        assert!(!openable("https://", "box"));
    }

    fn grid(cols: usize, s: &str) -> Grid {
        let mut g = Grid::new(cols, 6);
        Parser::new().advance(&mut g, s.as_bytes());
        g
    }

    #[test]
    fn an_address_across_rows() {
        // 20 columns: the address runs from the first row into the second.
        let g = grid(20, "go https://example.com/long/path ok");
        let l = link_at(&g, (5, 0)).unwrap();
        assert_eq!(l.url, "https://example.com/long/path");
        assert_eq!(l.spans, [(0, 3, 19), (1, 0, 11)]);
        assert!(!l.marked);
        // From the second row too.
        assert_eq!(link_at(&g, (2, 1)).map(|l| l.url).as_deref(), Some("https://example.com/long/path"));
        assert_eq!(link_at(&g, (15, 1)), None, "the word after it");
    }

    #[test]
    fn marked_links() {
        let g = grid(40, "a \x1b]8;;https://example.com/x\x1b\\click here\x1b]8;;\x1b\\ b");
        let l = link_at(&g, (4, 0)).unwrap();
        assert_eq!((l.url.as_str(), l.marked, l.spans.clone()), ("https://example.com/x", true, vec![(0, 2, 11)]));
        assert_eq!(link_at(&g, (13, 0)), None, "after it ends");
        // Across rows, as wrapping leaves it.
        let g = grid(10, "\x1b]8;id=1;https://e.org\x07a long label\x1b]8;;\x07");
        let l = link_at(&g, (1, 1)).unwrap();
        assert_eq!(l.spans, [(0, 0, 9), (1, 0, 1)]);
        // A marked link's text that looks like another address is still the mark's.
        let g = grid(60, "\x1b]8;;https://real.example\x1b\\https://shown.example\x1b]8;;\x1b\\");
        assert_eq!(link_at(&g, (3, 0)).unwrap().url, "https://real.example");
    }
}
