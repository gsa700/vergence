//! Things in the terminal's text: what is under the pointer at a right
//! click, read as a thing with actions (vergence-actions): an address, a
//! file or folder that is there, a number that is a running process where
//! the output says it is one. Looked for only at the click, at the one
//! place: nothing scans the screen while output streams, and nothing is
//! marked that might not be what it looks like.

use std::path::{Path, PathBuf};

use vergence_actions::{Proc, Thing};

use crate::grid::Grid;
use crate::links;
use crate::select::Pos;

/// What the last right click was on: the thing, the process as it was then
/// (for a process), and the pane it was in.
#[derive(Debug, Clone)]
pub struct Target {
    pub thing: Thing,
    pub proc: Option<Proc>,
    pub pane: u64,
}

/// The shell is reading a command and nothing is typed yet: text sent now
/// is a command of its own, not the end of a half-typed one.
pub fn at_empty_prompt(grid: &Grid) -> bool {
    grid.prompt_end.is_some_and(|end| match &grid.typed {
        Some((typed, _)) => typed.is_empty(),
        None => (grid.pushed + grid.cy, grid.cx) == end,
    })
}

/// How far above a number a `PID` heading is looked for, where no prompt
/// mark says where the command's output starts.
const MOST_LINES: usize = 500;

/// The thing at `pos` (column, line's absolute number). `folder` is the
/// shell's, for names that are not whole paths; `me` this machine's name
/// (a `file://` link names its host).
pub fn thing_at(grid: &Grid, pos: Pos, folder: Option<&Path>, me: &str) -> Option<Thing> {
    if let Some(link) = links::link_at(grid, pos) {
        if let Some(path) = file_of(&link.url, me) {
            return path.exists().then_some(Thing::Path(path));
        }
        return links::openable(&link.url, me).then_some(Thing::Url(link.url));
    }
    let (col, row) = pos;
    let line = row_text(grid, row)?;
    let at = line.iter().position(|(_, first, last)| (*first..=*last).contains(&col))?;
    let (start, end) = word_at(&line, at)?;
    let word: String = line[start..end].iter().map(|c| c.0).collect();
    if let Some(pid) = pid_of(&word) {
        let first = grid.prompts.iter().rev().find(|p| **p <= row).copied();
        let above =
            (first.unwrap_or(0).max(row.saturating_sub(MOST_LINES))..row).rev().filter_map(|r| row_text(grid, r));
        let said = word.contains("pid=")
            || pid_context(&line, start, end, above, first.and_then(|r| row_text(grid, r)).as_deref());
        if said && let Some(p) = vergence_actions::Proc::read(pid) {
            return Some(Thing::Process { pid, started: p.started });
        }
    }
    // A long path the terminal wrapped is one word across its rows.
    let word = wrapped_word(grid, pos).unwrap_or(word);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    path_of(&word, folder, home.as_deref(), &|p| p.exists()).map(Thing::Path)
}

/// How many rows one wrapped word may take, each way from the pointer's.
const MOST_ROWS: usize = 8;

/// The word at `pos` read across the rows it was wrapped onto: rows are
/// read as one while a row ends in a character at its last column and the
/// next begins with one (as an address is, links.rs).
fn wrapped_word(grid: &Grid, (col, row): Pos) -> Option<String> {
    let blank = |c: Option<&crate::grid::Cell>| c.is_none_or(|c| c.c == ' ' && c.width == 1);
    let runs_on = |r: usize| {
        let (Some(a), Some(b)) = (grid.abs_line(r), grid.abs_line(r + 1)) else { return false };
        !blank(a.last()) && !blank(b.first())
    };
    let (mut first, mut last) = (row, row);
    while first > 0 && row - first < MOST_ROWS && runs_on(first - 1) {
        first -= 1;
    }
    while last - row < MOST_ROWS && runs_on(last) {
        last += 1;
    }
    let mut line: Vec<Char> = Vec::new();
    let mut at = None;
    for r in first..=last {
        for c in row_text(grid, r)? {
            if r == row && (c.1..=c.2).contains(&col) {
                at = Some(line.len());
            }
            line.push(c);
        }
    }
    word_at(&line, at?).map(|w| text(&line, w))
}

/// A character of a row with the columns it covers (a wide one covers two).
type Char = (char, usize, usize);

/// A row's characters, each with its columns.
fn row_text(grid: &Grid, row: usize) -> Option<Vec<Char>> {
    let line = grid.abs_line(row)?;
    Some(
        line.iter()
            .enumerate()
            .filter(|(_, cell)| cell.width != 0)
            .map(|(c, cell)| (cell.c, c, c + cell.width.max(1) as usize - 1))
            .collect(),
    )
}

/// The word the character at `at` is part of: its first character and the
/// one after its last. A space is part of none.
fn word_at(line: &[Char], at: usize) -> Option<(usize, usize)> {
    let space = |i: usize| line[i].0.is_whitespace() || line[i].0 == '\0';
    if at >= line.len() || space(at) {
        return None;
    }
    let (mut a, mut b) = (at, at + 1);
    while a > 0 && !space(a - 1) {
        a -= 1;
    }
    while b < line.len() && !space(b) {
        b += 1;
    }
    Some((a, b))
}

/// A row's words: (first character, the one after the last).
fn words(line: &[Char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < line.len() {
        match word_at(line, i) {
            Some((a, b)) => {
                out.push((a, b));
                i = b;
            }
            None => i += 1,
        }
    }
    out
}

fn text(line: &[Char], (a, b): (usize, usize)) -> String {
    line[a..b].iter().map(|c| c.0).collect()
}

/// The process number a word may be: digits alone (a comma or bracket
/// around them let go), or after `pid=` (`ss -p`'s `users:(("sshd",pid=812,fd=3))`).
fn pid_of(word: &str) -> Option<u32> {
    let digits = match word.find("pid=") {
        Some(i) => word[i + 4..].split(|c: char| !c.is_ascii_digit()).next()?,
        None => {
            let w = word.trim_matches(|c: char| ",;:()[]".contains(c));
            if w.is_empty() || !w.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            w
        }
    };
    digits.parse().ok().filter(|n| *n > 0)
}

/// Whether the output says the number at `start..end` of `line` is a
/// process: it follows `kill` or `wait` on its line; it stands under a
/// `PID` or `PPID` heading among the lines above (nearest first); or the
/// command (the prompt's line) is `pgrep` (each line's first word) or
/// `pidof` (every word). Any other number is a number.
fn pid_context(
    line: &[Char],
    start: usize,
    end: usize,
    above: impl Iterator<Item = Vec<Char>>,
    command: Option<&[Char]>,
) -> bool {
    let before = words(&line[..start]);
    if before.iter().any(|w| matches!(text(line, *w).as_str(), "kill" | "wait")) {
        return true;
    }
    if let Some(c) = command {
        let named = |name: &str| words(c).iter().any(|w| text(c, *w) == name);
        if named("pidof") || (named("pgrep") && before.is_empty()) {
            return true;
        }
    }
    let (first, last) = (line[start].1, line[end - 1].2);
    for l in above {
        let ws = words(&l);
        let mut heading = false;
        for (i, w) in ws.iter().enumerate() {
            if !matches!(text(&l, *w).as_str(), "PID" | "PPID") {
                continue;
            }
            heading = true;
            // A column's numbers end where its heading ends, and may start
            // anywhere after the heading before it (or start with it).
            let from = if i == 0 { 0 } else { l[ws[i - 1].1 - 1].2 + 1 };
            let to = l[w.1 - 1].2;
            if first <= to && last >= from && (last <= to || first == l[w.0].1) {
                return true;
            }
        }
        // The nearest headings are the ones over this number.
        if heading {
            return false;
        }
    }
    false
}

/// A `file://` link's path, when it names this machine.
fn file_of(url: &str, me: &str) -> Option<PathBuf> {
    let (host, path) = crate::grid::parse_folder_url(url)?;
    crate::program::local_folder(&host, &path, me).map(PathBuf::from)
}

/// The file or folder a word names, if it is there: a whole path, one from
/// the home folder (`~/`), or a name in `folder`; quotes and brackets around
/// it let go, and what a compiler or grep puts after it (`:12:5`, `:fn main`).
pub fn path_of(
    word: &str,
    folder: Option<&Path>,
    home: Option<&Path>,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let w = word.trim_start_matches(|c: char| "'\"`([{<".contains(c));
    let w = w.trim_end_matches(|c: char| "'\"`)]}>,;".contains(c));
    let whole = w.trim_end_matches(':');
    let cut = whole.split(':').next().unwrap_or("");
    for name in [whole, cut] {
        // A sentence's last word, where the name with its dot is not there.
        for name in [name, name.strip_suffix('.').unwrap_or(name)] {
            if name.is_empty() || name.chars().all(|c| !c.is_alphanumeric() && c != '/' && c != '.' && c != '~') {
                continue;
            }
            let path = if name == "~" {
                home?.to_path_buf()
            } else if let Some(rest) = name.strip_prefix("~/") {
                home?.join(rest)
            } else if name.starts_with('/') {
                PathBuf::from(name)
            } else {
                match folder {
                    Some(f) => f.join(name),
                    None => continue,
                }
            };
            if exists(&path) {
                return Some(path);
            }
        }
    }
    None
}

/// A folder's path as a shell takes it in one word, whatever is in it.
pub fn shell_word(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vt::Parser;

    fn chars(s: &str) -> Vec<Char> {
        s.chars().enumerate().map(|(i, c)| (c, i, i)).collect()
    }

    /// Whether the number at the character `at` of the last line counts as
    /// a process, with the lines before it above (the first as the command).
    fn process(lines: &[&str], at: usize, prompt: bool) -> bool {
        let line = chars(lines[lines.len() - 1]);
        let Some((a, b)) = word_at(&line, at) else { return false };
        if pid_of(&text(&line, (a, b))).is_none() {
            return false;
        }
        let above = lines[..lines.len() - 1].iter().rev().map(|l| chars(l));
        let command = prompt.then(|| chars(lines[0]));
        pid_context(&line, a, b, above, command.as_deref())
    }

    #[test]
    fn a_number_is_a_process_only_where_the_output_says_so() {
        // ps: right-aligned under PID.
        let ps = [
            "$ ps",
            "    PID TTY          TIME CMD",
            "   4312 pts/1    00:00:00 zsh",
            " 104312 pts/1    00:00:01 make",
        ];
        assert!(process(&ps[..3], 4, true));
        assert!(process(&ps, 2, true), "a wider number still ends under its heading");
        assert!(!process(&ps[..3], 20, true), "the time is not a process");
        // ps -ef: PID and PPID, not the C column's number.
        let ef = [
            "$ ps -ef",
            "UID          PID    PPID  C STIME TTY",
            "root           1       0  0 Dec04 ?",
            "me          4312    4001  3 10:02 pts/1",
        ];
        assert!(process(&ef, 14, true) && process(&ef, 22, true));
        assert!(!process(&ef, 26, true), "the C column");
        // top's batch mode: PID first, left of USER.
        let top = ["$ top -b -n 1", "    PID USER      PR  NI    VIRT", "   4312 me        20   0  123456"];
        assert!(process(&top, 5, true));
        assert!(!process(&top, 18, true) && !process(&top, 30, true), "priority and memory");
        // No heading: a number is a number.
        assert!(!process(&["$ wc -l notes.txt", "4312 notes.txt"], 1, true));
        assert!(!process(&["$ ls -l", "-rw-r--r-- 1 me me 4312 Dec  5 10:02 notes.txt"], 20, true));
        // After kill or wait, on the command line itself.
        assert!(process(&["~ $ kill -9 4312"], 12, false));
        assert!(process(&["$ wait 4312"], 8, false));
        assert!(!process(&["$ sleep 4312"], 9, false));
        // pgrep: each line's first word; pidof: every word.
        assert!(process(&["$ pgrep -l zsh", "4312 zsh"], 1, true));
        assert!(!process(&["$ pgrep -c zsh", "found 4312"], 7, true));
        assert!(process(&["$ pidof zsh", "4312 4001 399"], 6, true));
        // ss -p names it.
        assert_eq!(pid_of("users:((\"sshd\",pid=812,fd=3))"), Some(812));
        assert_eq!(
            (pid_of("4312,"), pid_of("(4312)"), pid_of("4312x"), pid_of("0")),
            (Some(4312), Some(4312), None, None)
        );
    }

    #[test]
    fn a_word_read_as_a_path() {
        let there = |p: &Path| {
            ["/home/me/src/main.rs", "/home/me/src", "/home/me/notes.txt", "/etc/hosts", "/home/me/a b", "/home/me"]
                .contains(&p.to_str().unwrap())
        };
        let at = |w: &str| {
            path_of(w, Some(Path::new("/home/me")), Some(Path::new("/home/me")), &there)
                .map(|p| p.to_string_lossy().into_owned())
        };
        assert_eq!(at("/etc/hosts").as_deref(), Some("/etc/hosts"));
        assert_eq!(at("src/main.rs").as_deref(), Some("/home/me/src/main.rs"));
        assert_eq!(at("~/notes.txt").as_deref(), Some("/home/me/notes.txt"));
        assert_eq!(at("~").as_deref(), Some("/home/me"));
        // A compiler's place, grep's match, quotes, a sentence's end.
        assert_eq!(at("src/main.rs:12:5").as_deref(), Some("/home/me/src/main.rs"));
        assert_eq!(at("src/main.rs:12:5:").as_deref(), Some("/home/me/src/main.rs"));
        assert_eq!(at("src/main.rs:fn").as_deref(), Some("/home/me/src/main.rs"));
        assert_eq!(at("'/etc/hosts',").as_deref(), Some("/etc/hosts"));
        assert_eq!(at("(src)").as_deref(), Some("/home/me/src"));
        assert_eq!(at("notes.txt.").as_deref(), Some("/home/me/notes.txt"));
        // Not there, or not a name: nothing.
        assert_eq!(at("src/gone.rs"), None);
        assert_eq!(at("total"), None);
        assert_eq!((at("--"), at("|"), at("")), (None, None, None));
        // No folder known: only whole paths.
        assert_eq!(path_of("src", None, None, &there), None);
        assert_eq!(path_of("/etc/hosts", None, None, &there), Some(PathBuf::from("/etc/hosts")));
        assert_eq!(shell_word(Path::new("/home/me/it's here")), "'/home/me/it'\\''s here'");
    }

    #[test]
    fn things_on_the_screen() {
        let mut g = Grid::new(60, 8);
        let mut p = Parser::new();
        let dir = std::env::temp_dir();
        let me = std::process::id();
        let text = format!(
            "\x1b]133;A\x07$ \x1b]133;B\x07ps\r\n\x1b]133;C\x07    PID TTY\r\n{me:>7} pts/1\r\nsee https://example.org/x and {} 1234567\r\n",
            dir.display()
        );
        p.advance(&mut g, text.as_bytes());
        let started = vergence_actions::Proc::read(me).unwrap().started;
        // This test's own process, under the PID heading.
        assert_eq!(thing_at(&g, (5, 2), None, "here"), Some(Thing::Process { pid: me, started }));
        assert_eq!(thing_at(&g, (10, 2), None, "here"), None, "the terminal's name is no thing");
        // An address, a folder that is there, a number that is nothing.
        assert_eq!(thing_at(&g, (8, 3), None, "here"), Some(Thing::Url("https://example.org/x".into())));
        assert_eq!(thing_at(&g, (30, 3), None, "here"), Some(Thing::Path(dir.clone())));
        let number = 30 + dir.to_string_lossy().chars().count() + 2;
        assert_eq!(thing_at(&g, (number, 3), None, "here"), None);
        assert_eq!(thing_at(&g, (3, 3), None, "here"), None, "a space");
        assert_eq!(thing_at(&g, (2, 7), None, "here"), None, "an empty line");
        // A path longer than the terminal is wide, wrapped onto more rows:
        // found from any of them.
        let exe = std::env::current_exe().unwrap();
        let long = exe.to_string_lossy().chars().count();
        assert!(long > 24, "{exe:?}");
        let mut g = Grid::new(20, 12);
        Parser::new().advance(&mut g, format!("at {} now\r\n", exe.display()).as_bytes());
        assert_eq!(thing_at(&g, (5, 0), None, "here"), Some(Thing::Path(exe.clone())));
        assert_eq!(thing_at(&g, (2, 1), None, "here"), Some(Thing::Path(exe)));
        assert_eq!(thing_at(&g, (1, 0), None, "here"), None, "the word before it");
    }
}
