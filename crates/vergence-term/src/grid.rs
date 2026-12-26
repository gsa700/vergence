// The terminal's screen: a grid of cells, the cursor, scrollback, the
// alternate screen, scrolling regions, and the subset of xterm a shell, vim,
// less and htop need (TERM=xterm-256color). Driven by the parser (vt.rs).

use std::collections::{HashMap, VecDeque};

use vergence_text::unicode::{self, Breaker};

use crate::vt::Perform;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// How a cell is underlined (SGR 4, 4:n, 21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: Underline,
    /// The underline's own color (SGR 58); Default: the text's.
    pub underline_color: Color,
    pub inverse: bool,
    pub strike: bool,
    pub overline: bool,
    /// Hidden (SGR 8): drawn as blank, still there to copy.
    pub conceal: bool,
    pub blink: bool,
}

/// A cursor shape a program may ask for (DECSCUSR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorStyle {
    Block,
    Underline,
    Bar,
}

/// The colors a program may ask for (OSC 10, 11, 12 and 4): the theme's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    pub fg: (u8, u8, u8),
    pub bg: (u8, u8, u8),
    pub cursor: (u8, u8, u8),
    pub ansi: [(u8, u8, u8); 16],
}

impl Default for Colors {
    /// xterm's own, until the window gives its palette.
    fn default() -> Self {
        let hex = |v: u32| ((v >> 16) as u8, (v >> 8) as u8, v as u8);
        let ansi = [
            0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5, 0x7f7f7f, 0xff0000,
            0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff,
        ]
        .map(hex);
        Colors { fg: (0xe5, 0xe5, 0xe5), bg: (0, 0, 0), cursor: (0xe5, 0xe5, 0xe5), ansi }
    }
}

impl Colors {
    /// Color `i` of the 256: the 16 named, the 6x6x6 cube, the grays.
    pub fn indexed(&self, i: u8) -> (u8, u8, u8) {
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                let i = i - 16;
                (level(i / 36), level(i / 6 % 6), level(i % 6))
            }
            _ => {
                let v = 8 + (i - 232) * 10;
                (v, v, v)
            }
        }
    }
}

/// The theme's colors, the same for every tab of the process: the window
/// sets them as its palette changes.
static COLORS: std::sync::Mutex<Option<Colors>> = std::sync::Mutex::new(None);

pub fn set_colors(c: Colors) {
    *COLORS.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
}

fn colors() -> Colors {
    COLORS.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
}

/// How long a program may hold the screen with synchronized output (mode
/// 2026) before what it has drawn is shown anyway.
pub const SYNC_MAX: std::time::Duration = std::time::Duration::from_millis(150);

/// What was on the screen when a program began a synchronized update: shown
/// instead of the screen until it ends (or SYNC_MAX passes).
struct Frozen {
    lines: Vec<Vec<Cell>>,
    pushed: usize,
    cursor: (usize, usize, bool),
    since: std::time::Instant,
}

/// Which mouse events the program asked for (xterm's DEC private modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseMode {
    /// None: the mouse selects text.
    #[default]
    Off,
    /// 9 (X10): presses only, no modifiers.
    Press,
    /// 1000: presses and releases (and the wheel).
    Click,
    /// 1002: also motion while a button is held.
    Drag,
    /// 1003: all motion.
    Motion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
    pub style: Style,
    /// 2: the left half of a double-width character; 0: its right half.
    pub width: u8,
    /// What joins the character to make one a reader sees (a grapheme
    /// cluster: the accent of an `e` sent as two characters, a skin tone, the
    /// rest of an emoji joined by zero-width joiners, a variation selector):
    /// an index into the grid's clusters plus one, 0 for nothing.
    pub more: u16,
    /// The link a program marked it with (OSC 8): an index into the grid's
    /// links, 0 for none.
    pub link: u16,
}

/// The most different clusters a grid keeps (Cell::more is a u16); past
/// it, what would join a character is dropped.
const MOST_CLUSTERS: usize = u16::MAX as usize;

/// The most bytes that join one character; what would go past it is dropped.
/// Each longer cluster is kept as text of its own, so marks without end on one
/// letter would cost the square of their number. Room for 32 of the longest
/// characters: more than any script or emoji joins, or than text normalized
/// for streams stacks (30 marks).
const MOST_JOINED: usize = 128;

impl Default for Cell {
    fn default() -> Self {
        Cell { c: ' ', style: Style::default(), width: 1, more: 0, link: 0 }
    }
}

const SCROLLBACK: usize = 10_000;

/// Lines each screen keeps above the rows: the terminal's setting, the same
/// for every tab of the process (app settings milestone 1).
static KEEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(SCROLLBACK);

pub fn set_scrollback(lines: usize) {
    KEEP.store(lines.max(1), std::sync::atomic::Ordering::Relaxed);
}

pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    lines: Vec<Vec<Cell>>,
    /// The other screen (primary while the alternate one is shown).
    other: Vec<Vec<Cell>>,
    pub alt: bool,
    pub scrollback: VecDeque<Vec<Cell>>,
    /// Lines ever sent to the scrollback: a line's absolute number (the
    /// selection's rows, while the view is scrolled back) stays put as output
    /// comes. The scrollback's first line is `pushed - scrollback.len()`;
    /// screen row r is `pushed + r`.
    pub pushed: usize,
    pub cx: usize,
    pub cy: usize,
    /// The cursor is past the last column: the next character wraps first.
    wrap_next: bool,
    saved: (usize, usize, Style),
    /// Character sets (VT100): G0 and G1, each ASCII or DEC Special Graphics
    /// (true), and whether G1 is the one in use (Shift Out). ncurses draws
    /// boxes this way (mc, htop, dialog): ESC ( 0, then letters (without it,
    /// mc draws "lqqqk" for a frame). Saved with the cursor.
    charsets: [bool; 2],
    shift_out: bool,
    saved_charsets: ([bool; 2], bool),
    pen: Style,
    top: usize,
    bottom: usize,
    pub autowrap: bool,
    pub origin: bool,
    pub cursor_visible: bool,
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    /// Focus reporting (1004): CSI I and CSI O as the pane gains and loses the keys.
    pub focus_events: bool,
    /// Alternate scroll (1007, on unless a program turns it off): the wheel
    /// on the alternate screen sends arrow keys.
    pub alt_scroll: bool,
    /// Synchronized output (2026): the screen as it was when it began.
    frozen: Option<Box<Frozen>>,
    /// The last character printed, for REP.
    last_printed: Option<char>,
    /// What joins characters (Cell::more), each once, and where each is.
    /// Kept while the screen and its scrollback may hold them (a reset lets
    /// them go), as links are.
    clusters: Vec<Box<str>>,
    cluster_index: HashMap<Box<str>, u16>,
    /// Grapheme clusters (mode 2027, on unless a program turns it off): an
    /// emoji with its skin tone, a family joined by zero-width joiners, a
    /// flag, a heart with VS16 each take one character's cells, as wide as
    /// the cluster is (vergence_text::unicode). Off, every character takes
    /// its own width, and only what takes no cell joins the one before.
    pub graphemes: bool,
    breaker: Breaker,
    /// The cell the last character printed went to, while what comes next
    /// may join it (anything but printing ends that).
    cluster_at: Option<(usize, usize)>,
    /// The links programs marked text with (OSC 8), each once; a cell's
    /// `link` is its place here plus one. Kept while the screen and its
    /// scrollback may hold them (a reset lets them go).
    links: Vec<String>,
    /// The link text being printed now is marked with (0: none).
    pen_link: u16,
    /// A bell (BEL) since the window last looked.
    pub bell: bool,
    /// The cursor's shape a program asked for (DECSCUSR): None for the
    /// terminal's setting; else block, underline or bar, and whether it
    /// blinks (a steady one never does; a blinking one blinks where the
    /// setting lets the cursor blink).
    pub cursor_style: Option<(CursorStyle, bool)>,
    /// Titles saved by CSI 22 t, put back by CSI 23 t (at most 10).
    titles: Vec<String>,
    /// A cell's size in pixels, as the window draws it (size reports, the
    /// pixel mouse mode, TIOCGWINSZ).
    pub cell_px: (u16, u16),
    /// Mouse reports in pixels (1016, with SGR's form) rather than cells.
    pub mouse_pixels: bool,
    /// The kitty keyboard protocol's flags each screen's programs pushed
    /// (keys.rs), the main screen's and the alternate's: the top is in use.
    kitty: [Vec<u8>; 2],
    /// Mouse reporting (modes 9/1000/1002/1003) and its encoding (1006 = SGR).
    pub mouse: MouseMode,
    pub mouse_sgr: bool,
    pub title: String,
    /// Text a program copied with OSC 52 (Claude Code, tmux, vim...), for
    /// the clipboard. Writes only: programs can never read the clipboard.
    pub clipboard: Option<String>,
    /// Notifications programs asked for (OSC 9, 777, 99): (title, body),
    /// plain text, a few at most until the window takes them (notify.rs).
    pub notes: Vec<(String, String)>,
    /// A kitty notification (OSC 99) arriving in parts: its id, and its
    /// (title, body) so far.
    note_parts: Option<(String, String, String)>,
    /// When the command the shell is running started (OSC 133;C), and, once
    /// it ended (133;D), how long it took and its exit status: for the
    /// "command finished" notification (a setting).
    command_started: Option<std::time::Instant>,
    pub finished: Option<(std::time::Duration, Option<i32>)>,
    /// The shell's folder as it last said (OSC 7, `file://host/path`): the
    /// host as written and the path decoded. New tabs and splits open there
    /// when the host is this machine (tabs.rs).
    pub folder: Option<(String, String)>,
    /// Where each prompt starts (OSC 133;A), as absolute line numbers
    /// (`pushed` counts them), oldest first; let go with their lines.
    pub prompts: VecDeque<usize>,
    /// The shell is reading a command: where its prompt ended (OSC 133;B),
    /// as (absolute line, column), until the command runs (133;C) or a new
    /// prompt starts. The suggestion popup only ever looks at a prompt.
    pub prompt_end: Option<(usize, usize)>,
    /// The command line as the shell reported it ([`LINE_REPORT`]) and the
    /// cursor's place in it, in characters; only taken while at a prompt.
    pub typed: Option<(String, usize)>,
    /// Suggestion plugins the shell said it runs ([`LINE_REPORT`] `P`), so
    /// Terminal's own suggestions stay out of their way.
    pub shell_plugins: Option<Vec<String>>,
    /// Replies to the program (device status, attributes).
    pub out: Vec<u8>,
    /// Something changed since the last look.
    pub dirty: bool,
}

/// Our shell setup's own OSC: `L;<cursor>;<line>` as the command line is
/// edited (the line percent-encoded: control characters, `%` and `;`), `E`
/// when it's done, `P;<names>` for the suggestion plugins the shell runs.
pub const LINE_REPORT: &str = "6973";

/// The longest command line taken from a report.
const TYPED_MAX: usize = 16 * 1024;

impl Grid {
    fn line_report(&mut self, report: &str) {
        let (kind, rest) = report.split_once(';').unwrap_or((report, ""));
        match kind {
            // A running program can't make up a command line: only at a prompt.
            "L" if self.prompt_end.is_some() && !self.alt => {
                let Some((cursor, line)) = rest.split_once(';') else { return };
                let (Ok(cursor), Some(line)) = (cursor.parse::<usize>(), percent_decode(line)) else { return };
                if line.len() <= TYPED_MAX && !line.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
                    let cursor = cursor.min(line.chars().count());
                    self.typed = Some((line, cursor));
                    self.dirty = true;
                }
            }
            "E" => {
                self.typed = None;
                self.dirty = true;
            }
            "P" => {
                let names: Vec<String> = rest
                    .split(',')
                    .map(str::trim)
                    .filter(|n| !n.is_empty() && n.len() <= 40 && n.bytes().all(|b| b.is_ascii_graphic()))
                    .take(16)
                    .map(str::to_string)
                    .collect();
                self.shell_plugins = Some(names);
            }
            _ => {}
        }
    }

    /// The command being typed and the cursor's place in it (characters), and
    /// whether the shell said so itself. Without a report it's read off the
    /// screen: from the prompt's end to the cursor, on one line; what follows
    /// the cursor is left out (a plugin's grey suggestion may be there).
    pub fn typed_line(&self) -> Option<(String, usize, bool)> {
        let (line, col) = self.prompt_end?;
        if self.alt {
            return None;
        }
        if let Some((text, cursor)) = &self.typed {
            return Some((text.clone(), *cursor, true));
        }
        if line != self.pushed + self.cy || self.cx < col {
            return None;
        }
        let row = self.lines.get(self.cy)?;
        let mut text = String::new();
        row.iter()
            .take(self.cx.min(row.len()))
            .skip(col)
            .filter(|c| c.width != 0)
            .for_each(|c| self.push_cell(c, &mut text));
        let n = text.chars().count();
        Some((text, n, false))
    }
}

/// `%XX` escapes decoded; None for a bad escape or text that isn't UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// OSC 7's `file://host/path` (path percent-encoded) as (host, path); None for
/// anything else, or a path with control characters in it.
pub fn parse_folder_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    let (host, enc) = rest.split_at(slash);
    let b = enc.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = enc.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    let path = String::from_utf8(out).ok()?;
    if path.chars().any(char::is_control) {
        return None;
    }
    Some((host.to_string(), path))
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Grid {
        let (cols, rows) = (cols.max(2), rows.max(1));
        Grid {
            cols,
            rows,
            lines: vec![vec![Cell::default(); cols]; rows],
            other: vec![vec![Cell::default(); cols]; rows],
            alt: false,
            scrollback: VecDeque::new(),
            pushed: 0,
            cx: 0,
            cy: 0,
            wrap_next: false,
            saved: (0, 0, Style::default()),
            charsets: [false; 2],
            shift_out: false,
            saved_charsets: ([false; 2], false),
            pen: Style::default(),
            top: 0,
            bottom: rows - 1,
            autowrap: true,
            origin: false,
            cursor_visible: true,
            app_cursor: false,
            bracketed_paste: false,
            focus_events: false,
            alt_scroll: true,
            frozen: None,
            last_printed: None,
            clusters: Vec::new(),
            cluster_index: HashMap::new(),
            graphemes: true,
            breaker: Breaker::default(),
            cluster_at: None,
            links: Vec::new(),
            pen_link: 0,
            bell: false,
            kitty: [Vec::new(), Vec::new()],
            cursor_style: None,
            titles: Vec::new(),
            cell_px: (0, 0),
            mouse_pixels: false,
            mouse: MouseMode::Off,
            mouse_sgr: false,
            title: String::new(),
            clipboard: None,
            notes: Vec::new(),
            note_parts: None,
            command_started: None,
            finished: None,
            folder: None,
            prompts: VecDeque::new(),
            prompt_end: None,
            typed: None,
            shell_plugins: None,
            out: Vec::new(),
            dirty: true,
        }
    }

    /// A screen row (tests; drawing goes through abs_line for the scrollback).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn line(&self, y: usize) -> &[Cell] {
        &self.lines[y]
    }

    /// A line by absolute number (scrollback, then the screen); None if it
    /// has left the scrollback or is below the screen.
    pub fn abs_line(&self, n: usize) -> Option<&[Cell]> {
        let first = self.pushed - self.scrollback.len();
        if n < first {
            None
        } else if n < self.pushed {
            self.scrollback.get(n - first).map(|l| l.as_slice())
        } else {
            self.lines.get(n - self.pushed).map(|l| l.as_slice())
        }
    }

    /// The screen as it is to be shown: while a synchronized update is
    /// under way (for at most SYNC_MAX), as it was when the update began.
    fn shown_frozen(&self) -> Option<&Frozen> {
        self.frozen.as_deref().filter(|f| f.since.elapsed() < SYNC_MAX)
    }

    /// A line by absolute number as it is to be shown (abs_line, or the
    /// screen as it was while a synchronized update is under way).
    pub fn view_line(&self, n: usize) -> Option<&[Cell]> {
        let Some(f) = self.shown_frozen() else { return self.abs_line(n) };
        if n >= f.pushed {
            return f.lines.get(n - f.pushed).map(|l| l.as_slice());
        }
        // Lines above the frozen screen were in the scrollback then, and still are.
        let first = self.pushed - self.scrollback.len();
        n.checked_sub(first).and_then(|i| self.scrollback.get(i)).map(|l| l.as_slice())
    }

    /// The first screen line's absolute number as shown.
    pub fn view_pushed(&self) -> usize {
        self.shown_frozen().map_or(self.pushed, |f| f.pushed)
    }

    /// The cursor as shown: column, row, and whether it shows.
    pub fn view_cursor(&self) -> (usize, usize, bool) {
        self.shown_frozen().map_or((self.cx, self.cy, self.cursor_visible), |f| f.cursor)
    }

    /// How long until a synchronized update under way is shown anyway, if
    /// one is (the window wakes then).
    pub fn sync_left(&self) -> Option<std::time::Duration> {
        self.shown_frozen().map(|f| SYNC_MAX.saturating_sub(f.since.elapsed()))
    }

    fn set_sync(&mut self, on: bool) {
        if on && self.frozen.is_none() {
            self.frozen = Some(Box::new(Frozen {
                lines: self.lines.clone(),
                pushed: self.pushed,
                cursor: (self.cx, self.cy, self.cursor_visible),
                since: std::time::Instant::now(),
            }));
        } else if !on {
            self.frozen = None;
        }
    }

    /// The address of a cell's link (OSC 8), if it has one.
    pub fn link_url(&self, link: u16) -> Option<&str> {
        link.checked_sub(1).and_then(|i| self.links.get(i as usize)).map(String::as_str)
    }

    /// OSC 8 ; params ; address: what is printed from here is marked with
    /// the address, or with none if it is empty. An address too long, or
    /// with a control character in it, marks nothing; past the most links
    /// a grid keeps, new ones mark nothing either.
    fn osc_link(&mut self, address: &str) {
        const MOST_LINKS: usize = 4096;
        const LONGEST: usize = 2048;
        if address.is_empty() || address.len() > LONGEST || address.chars().any(char::is_control) {
            self.pen_link = 0;
            return;
        }
        let at = match self.links.iter().rposition(|l| l == address) {
            Some(i) => i,
            None if self.links.len() < MOST_LINKS => {
                self.links.push(address.to_string());
                self.links.len() - 1
            }
            None => {
                self.pen_link = 0;
                return;
            }
        };
        self.pen_link = at as u16 + 1;
    }

    /// The kitty keyboard flags in use on the screen shown (0: keys as xterm sends them).
    pub fn kitty_flags(&self) -> u8 {
        self.kitty[self.alt as usize].last().copied().unwrap_or(0)
    }

    /// CSI > flags u, CSI < n u, CSI = flags ; mode u, CSI ? u: the kitty
    /// keyboard protocol's push, pop, set and query (a stack of at most 16,
    /// the oldest let go past that, as the protocol has it).
    fn kitty_keys(&mut self, marker: u8, params: &[u16]) {
        const MOST: usize = 16;
        let first = params.first().copied().unwrap_or(0);
        let stack = &mut self.kitty[self.alt as usize];
        match marker {
            b'>' => {
                if stack.len() == MOST {
                    stack.remove(0);
                }
                stack.push(first as u8 & crate::keys::KNOWN);
            }
            b'<' => {
                let n = (first.max(1) as usize).min(stack.len());
                stack.truncate(stack.len() - n);
            }
            b'=' => {
                let flags = first as u8 & crate::keys::KNOWN;
                let now = stack.last().copied().unwrap_or(0);
                let new = match params.get(1).copied().unwrap_or(1) {
                    2 => now | flags,
                    3 => now & !flags,
                    _ => flags,
                };
                match stack.last_mut() {
                    Some(top) => *top = new,
                    None => stack.push(new),
                }
            }
            b'?' => {
                let flags = self.kitty_flags();
                self.out.extend_from_slice(format!("\x1b[?{flags}u").as_bytes());
            }
            _ => {}
        }
    }

    /// A mode's state for DECRQM: 1 set, 2 reset, 0 not one the terminal has.
    fn mode_state(&self, private: bool, mode: u16) -> u8 {
        let on = |b: bool| if b { 1 } else { 2 };
        if !private {
            return 0;
        }
        match mode {
            1 => on(self.app_cursor),
            6 => on(self.origin),
            7 => on(self.autowrap),
            25 => on(self.cursor_visible),
            47 | 1047 | 1049 => on(self.alt),
            9 => on(self.mouse == MouseMode::Press),
            1000 => on(self.mouse == MouseMode::Click),
            1002 => on(self.mouse == MouseMode::Drag),
            1003 => on(self.mouse == MouseMode::Motion),
            1004 => on(self.focus_events),
            1006 => on(self.mouse_sgr),
            1016 => on(self.mouse_pixels),
            1007 => on(self.alt_scroll),
            2004 => on(self.bracketed_paste),
            2026 => on(self.frozen.is_some()),
            2027 => on(self.graphemes),
            _ => 0,
        }
    }

    /// The reply to a color query: OSC `code` ; rgb:rrrr/gggg/bbbb, ended
    /// with ST.
    fn color_reply(&mut self, code: &str, (r, g, b): (u8, u8, u8)) {
        self.out.extend_from_slice(
            format!("\x1b]{code};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}\x1b\\").as_bytes(),
        );
    }

    /// A blank cell in the current background (erasing uses the pen's background).
    /// A character that takes no cell and starts no cluster of its own (a
    /// mark after a cursor move): it goes on the character before the
    /// cursor, or under it when the line is full; with nothing there, nowhere.
    fn mark(&mut self, c: char) {
        let y = self.cy;
        let mut x = if self.wrap_next {
            self.cx
        } else if self.cx > 0 {
            self.cx - 1
        } else {
            return;
        };
        if self.lines[y][x].width == 0 && x > 0 {
            // The right half of a double-width character: the mark is on the character.
            x -= 1;
        }
        if self.lines[y][x].c != ' ' {
            self.join(x, y, c);
        }
    }

    /// The cell's text: its character and what joins it.
    pub fn push_cell(&self, cell: &Cell, out: &mut String) {
        out.push(cell.c);
        out.push_str(self.more(cell));
    }

    /// What joins the cell's character ("" for nothing).
    pub fn more(&self, cell: &Cell) -> &str {
        cell.more.checked_sub(1).and_then(|i| self.clusters.get(i as usize)).map_or("", |m| m)
    }

    /// The index (plus one) of `more` in the clusters; None once they are full.
    fn intern(&mut self, more: &str) -> Option<u16> {
        if let Some(i) = self.cluster_index.get(more) {
            return Some(*i);
        }
        if self.clusters.len() >= MOST_CLUSTERS {
            return None;
        }
        self.clusters.push(more.into());
        let i = self.clusters.len() as u16;
        self.cluster_index.insert(more.into(), i);
        Some(i)
    }

    /// `c` joins the character at (x, y). With grapheme clusters on, the
    /// cell grows to two columns (VS16, a skin tone, a flag's second letter)
    /// or shrinks to one (VS15) as the cluster's width says, and the cursor
    /// with it; a cluster grown at the last column moves to the next line,
    /// as a wide character printed there would.
    fn join(&mut self, x: usize, y: usize, c: char) {
        let Some(&cell) = self.lines.get(y).and_then(|l| l.get(x)) else { return };
        if self.more(&cell).len() + c.len_utf8() > MOST_JOINED {
            return;
        }
        let mut text = String::new();
        self.push_cell(&cell, &mut text);
        text.push(c);
        let Some(more) = self.intern(&text[cell.c.len_utf8()..]) else { return };
        self.lines[y][x].more = more;
        self.dirty = true;
        if !self.graphemes {
            return;
        }
        let was = cell.width.max(1) as usize;
        let now = unicode::cluster_width(&text).clamp(1, 2);
        // Whether the cursor sits just after the cell (it does unless a mark came by mark()).
        let after = if self.wrap_next { self.cx == x + was - 1 } else { self.cx == x + was } && self.cy == y;
        if now == 2 && was == 1 {
            if x + 1 < self.cols {
                let joined = self.lines[y][x];
                self.lines[y][x + 1] = Cell { c: ' ', width: 0, more: 0, ..joined };
                self.lines[y][x].width = 2;
                if after {
                    self.advance(x, 2);
                }
            } else if after && self.autowrap {
                // No room for its second column: the cluster goes on the next line.
                let mut moved = self.lines[y][x];
                self.lines[y][x] = self.blank();
                self.cx = 0;
                self.linefeed();
                moved.width = 2;
                let y = self.cy;
                self.lines[y][0] = moved;
                self.lines[y][1] = Cell { c: ' ', width: 0, more: 0, ..moved };
                self.advance(0, 2);
                self.cluster_at = Some((0, y));
            }
        } else if now == 1 && was == 2 {
            self.lines[y][x].width = 1;
            self.lines[y][x + 1] = self.blank();
            if after {
                self.advance(x, 1);
            }
        }
    }

    /// The cursor after a character of `w` columns at column `x`.
    fn advance(&mut self, x: usize, w: usize) {
        if x + w >= self.cols {
            self.cx = self.cols - 1;
            self.wrap_next = true;
        } else {
            self.cx = x + w;
            self.wrap_next = false;
        }
    }

    /// Anything but printing: what comes next starts a new cluster.
    fn end_cluster(&mut self) {
        self.cluster_at = None;
        self.breaker = Breaker::default();
    }

    fn blank(&self) -> Cell {
        Cell { c: ' ', style: Style { bg: self.pen.bg, ..Style::default() }, width: 1, more: 0, link: 0 }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.end_cluster();
        let (cols, rows) = (cols.max(2), rows.max(1));
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        for screen in [&mut self.lines, &mut self.other] {
            for l in screen.iter_mut() {
                l.resize(cols, Cell::default());
            }
        }
        // Fewer rows: lines below the cursor go first, then the top lines go to
        // the scrollback (primary screen), so the cursor's line stays visible.
        while self.lines.len() > rows {
            if self.lines.len() - 1 > self.cy {
                self.lines.pop();
            } else {
                let l = self.lines.remove(0);
                if !self.alt {
                    self.push_scrollback(l);
                }
                self.cy = self.cy.saturating_sub(1);
            }
        }
        while self.lines.len() < rows {
            self.lines.push(vec![Cell::default(); cols]);
        }
        self.other.resize(rows, vec![Cell::default(); cols]);
        self.cols = cols;
        self.rows = rows;
        self.top = 0;
        self.bottom = rows - 1;
        self.cx = self.cx.min(cols - 1);
        self.cy = self.cy.min(rows - 1);
        self.wrap_next = false;
        // A held update was drawn for the old size.
        self.frozen = None;
        self.dirty = true;
    }

    fn push_scrollback(&mut self, l: Vec<Cell>) {
        self.scrollback.push_back(l);
        self.pushed += 1;
        let keep = KEEP.load(std::sync::atomic::Ordering::Relaxed);
        while self.scrollback.len() > keep {
            self.scrollback.pop_front();
        }
        let first = self.pushed - self.scrollback.len();
        while self.prompts.front().is_some_and(|p| *p < first) {
            self.prompts.pop_front();
        }
    }

    /// The prompt before line `line` (Ctrl+Shift+Up), or after it (Down).
    pub fn prompt_near(&self, line: usize, up: bool) -> Option<usize> {
        if up {
            self.prompts.iter().rev().find(|p| **p < line).copied()
        } else {
            self.prompts.iter().find(|p| **p > line).copied()
        }
    }

    /// Scroll the region up by n (new blank lines at the bottom).
    fn scroll_up(&mut self, n: usize) {
        for _ in 0..n.min(self.bottom + 1 - self.top) {
            let l = self.lines.remove(self.top);
            if self.top == 0 && !self.alt {
                self.push_scrollback(l);
            }
            let b = self.blank();
            self.lines.insert(self.bottom, vec![b; self.cols]);
        }
        self.dirty = true;
    }

    /// Scroll the region down by n (new blank lines at the top).
    fn scroll_down(&mut self, n: usize) {
        for _ in 0..n.min(self.bottom + 1 - self.top) {
            self.lines.remove(self.bottom);
            let b = self.blank();
            self.lines.insert(self.top, vec![b; self.cols]);
        }
        self.dirty = true;
    }

    fn linefeed(&mut self) {
        if self.cy == self.bottom {
            self.scroll_up(1);
        } else if self.cy + 1 < self.rows {
            self.cy += 1;
        }
    }

    fn goto(&mut self, x: usize, y: usize) {
        let (y0, y1) = if self.origin { (self.top, self.bottom) } else { (0, self.rows - 1) };
        self.cx = x.min(self.cols - 1);
        self.cy = (y0 + y).min(y1);
        self.wrap_next = false;
    }

    fn set_alt(&mut self, on: bool) {
        if on == self.alt {
            return;
        }
        std::mem::swap(&mut self.lines, &mut self.other);
        self.alt = on;
        if on {
            for l in self.lines.iter_mut() {
                l.fill(Cell::default());
            }
        }
        self.dirty = true;
    }

    fn erase_line_part(&mut self, y: usize, from: usize, to: usize) {
        let b = self.blank();
        for x in from..to.min(self.cols) {
            self.lines[y][x] = b;
        }
    }

    fn sgr(&mut self, params: &[u16], subs: u32) {
        if params.is_empty() {
            self.pen = Style::default();
            return;
        }
        let is_sub = |i: usize| i < 32 && subs & (1 << i) != 0;
        let mut i = 0;
        while i < params.len() {
            let p = params[i];
            // The sub-parameters after this one (4:3, 38:2::r:g:b).
            let mut end = i + 1;
            while end < params.len() && is_sub(end) {
                end += 1;
            }
            let sub = &params[i + 1..end];
            match p {
                0 => self.pen = Style::default(),
                1 => self.pen.bold = true,
                2 => self.pen.dim = true,
                3 => self.pen.italic = true,
                4 => {
                    self.pen.underline = match sub.first() {
                        None | Some(1) => Underline::Single,
                        Some(0) => Underline::None,
                        Some(2) => Underline::Double,
                        Some(3) => Underline::Curly,
                        Some(4) => Underline::Dotted,
                        Some(5) => Underline::Dashed,
                        Some(_) => Underline::Single,
                    }
                }
                5 | 6 => self.pen.blink = true,
                7 => self.pen.inverse = true,
                8 => self.pen.conceal = true,
                9 => self.pen.strike = true,
                // 21 is a double underline (ECMA-48), as xterm and others take it.
                21 => self.pen.underline = Underline::Double,
                22 => {
                    self.pen.bold = false;
                    self.pen.dim = false;
                }
                23 => self.pen.italic = false,
                24 => self.pen.underline = Underline::None,
                25 => self.pen.blink = false,
                27 => self.pen.inverse = false,
                28 => self.pen.conceal = false,
                29 => self.pen.strike = false,
                30..=37 => self.pen.fg = Color::Indexed((p - 30) as u8),
                39 => self.pen.fg = Color::Default,
                40..=47 => self.pen.bg = Color::Indexed((p - 40) as u8),
                49 => self.pen.bg = Color::Default,
                53 => self.pen.overline = true,
                55 => self.pen.overline = false,
                59 => self.pen.underline_color = Color::Default,
                90..=97 => self.pen.fg = Color::Indexed((p - 90 + 8) as u8),
                100..=107 => self.pen.bg = Color::Indexed((p - 100 + 8) as u8),
                38 | 48 | 58 => {
                    let c = if !sub.is_empty() {
                        // Colons: 5:n, or 2:r:g:b with or without the color space
                        // before them (2::r:g:b, 2:cs:r:g:b).
                        match sub {
                            [5, n, ..] => Some(Color::Indexed(*n as u8)),
                            [2, _, r, g, b, ..] | [2, r, g, b] => Some(Color::Rgb(*r as u8, *g as u8, *b as u8)),
                            _ => None,
                        }
                    } else {
                        match params.get(i + 1) {
                            Some(5) => {
                                let c = params.get(i + 2).map(|n| Color::Indexed(*n as u8));
                                end = (i + 3).min(params.len());
                                c
                            }
                            Some(2) => {
                                let c = (params.get(i + 2), params.get(i + 3), params.get(i + 4));
                                end = (i + 5).min(params.len());
                                match c {
                                    (Some(r), Some(g), Some(b)) => Some(Color::Rgb(*r as u8, *g as u8, *b as u8)),
                                    _ => None,
                                }
                            }
                            _ => None,
                        }
                    };
                    if let Some(c) = c {
                        match p {
                            38 => self.pen.fg = c,
                            48 => self.pen.bg = c,
                            _ => self.pen.underline_color = c,
                        }
                    }
                }
                _ => {}
            }
            i = end;
        }
    }

    fn mode(&mut self, private: bool, params: &[u16], on: bool) {
        for &p in params {
            match (private, p) {
                (true, 1) => self.app_cursor = on,
                (true, 6) => {
                    self.origin = on;
                    self.goto(0, 0);
                }
                (true, 7) => self.autowrap = on,
                (true, 25) => self.cursor_visible = on,
                (true, 47) | (true, 1047) => self.set_alt(on),
                (true, 1049) => {
                    if on {
                        self.save_cursor();
                        self.set_alt(true);
                    } else {
                        self.set_alt(false);
                        self.restore_cursor();
                    }
                }
                (true, 2004) => self.bracketed_paste = on,
                (true, 1004) => self.focus_events = on,
                (true, 1007) => self.alt_scroll = on,
                (true, 2026) => self.set_sync(on),
                (true, 2027) => self.graphemes = on,
                (true, 9 | 1000 | 1002 | 1003) => {
                    let m = match p {
                        9 => MouseMode::Press,
                        1000 => MouseMode::Click,
                        1002 => MouseMode::Drag,
                        _ => MouseMode::Motion,
                    };
                    // Turning a mode off ends reporting only if it is the one on (xterm).
                    if on {
                        self.mouse = m;
                    } else if self.mouse == m {
                        self.mouse = MouseMode::Off;
                    }
                }
                (true, 1006) => self.mouse_sgr = on,
                (true, 1016) => self.mouse_pixels = on,
                _ => {}
            }
        }
        self.dirty = true;
    }
}

impl Perform for Grid {
    fn print(&mut self, c: char) {
        self.last_printed = Some(c);
        let c = if self.charsets[self.shift_out as usize] { special_graphics(c) } else { c };
        let w = unicode::width(c);
        let joins = self.graphemes && !self.breaker.breaks_before(c);
        if let (true, Some((x, y))) = (joins, self.cluster_at) {
            self.join(x, y, c);
            return;
        }
        if w == 0 {
            self.mark(c);
            return;
        }
        if self.wrap_next {
            if self.autowrap {
                self.cx = 0;
                self.linefeed();
            }
            self.wrap_next = false;
        }
        if w == 2 && self.cx + 1 >= self.cols {
            // A wide character doesn't fit at the end: it goes on the next line.
            if self.autowrap {
                let b = self.blank();
                self.lines[self.cy][self.cx] = b;
                self.cx = 0;
                self.linefeed();
            } else {
                self.cluster_at = None;
                return;
            }
        }
        let (x, y) = (self.cx, self.cy);
        self.lines[y][x] = Cell { c, style: self.pen, width: w as u8, more: 0, link: self.pen_link };
        if w == 2 {
            self.lines[y][x + 1] = Cell { c: ' ', style: self.pen, width: 0, more: 0, link: self.pen_link };
        }
        self.advance(x, w);
        self.cluster_at = Some((x, y));
        self.dirty = true;
    }

    fn execute(&mut self, b: u8) {
        self.end_cluster();
        match b {
            0x07 => self.bell = true,
            0x08 => {
                self.cx = self.cx.saturating_sub(1);
                self.wrap_next = false;
            }
            0x09 => {
                self.cx = ((self.cx / 8 + 1) * 8).min(self.cols - 1);
                self.wrap_next = false;
            }
            0x0a..=0x0c => {
                self.linefeed();
                self.wrap_next = false;
            }
            0x0d => {
                self.cx = 0;
                self.wrap_next = false;
            }
            // Shift Out and Shift In: G1, then G0 again.
            0x0e => self.shift_out = true,
            0x0f => self.shift_out = false,
            _ => {}
        }
        self.dirty = true;
    }

    fn csi(&mut self, private: Option<u8>, params: &[u16], subs: u32, intermediates: &[u8], last: char) {
        self.end_cluster();
        let p = |i: usize, d: usize| params.get(i).map(|v| *v as usize).filter(|v| *v != 0).unwrap_or(d);
        let raw = |i: usize| params.get(i).map(|v| *v as usize).unwrap_or(0);
        if intermediates == b"$" && last == 'p' {
            // DECRQM: is a mode set? (Programs ask before they use 2026, 2004...)
            let private = private == Some(b'?');
            let mode = params.first().copied().unwrap_or(0);
            let state = self.mode_state(private, mode);
            let q = if private { "?" } else { "" };
            self.out.extend_from_slice(format!("\x1b[{q}{mode};{state}$y").as_bytes());
            return;
        }
        if intermediates == b" " && last == 'q' && private.is_none() {
            // DECSCUSR: 0 the terminal's own; 1-6 block, underline, bar, each
            // blinking (odd) or steady (even).
            self.cursor_style = match raw(0) {
                1 => Some((CursorStyle::Block, true)),
                2 => Some((CursorStyle::Block, false)),
                3 => Some((CursorStyle::Underline, true)),
                4 => Some((CursorStyle::Underline, false)),
                5 => Some((CursorStyle::Bar, true)),
                6 => Some((CursorStyle::Bar, false)),
                _ => None,
            };
            self.dirty = true;
            return;
        }
        if !intermediates.is_empty() {
            return;
        }
        let private_q = private == Some(b'?');
        match last {
            'A' => self.cy = self.cy.saturating_sub(p(0, 1)).max(if self.cy >= self.top { self.top } else { 0 }),
            'B' | 'e' => {
                self.cy = (self.cy + p(0, 1)).min(if self.cy <= self.bottom { self.bottom } else { self.rows - 1 })
            }
            'C' | 'a' => self.cx = (self.cx + p(0, 1)).min(self.cols - 1),
            'D' => self.cx = self.cx.saturating_sub(p(0, 1)),
            'E' => {
                self.cy = (self.cy + p(0, 1)).min(self.bottom);
                self.cx = 0;
            }
            'F' => {
                self.cy = self.cy.saturating_sub(p(0, 1)).max(self.top);
                self.cx = 0;
            }
            'G' | '`' => self.cx = (p(0, 1) - 1).min(self.cols - 1),
            'd' => {
                let x = self.cx;
                self.goto(x, p(0, 1) - 1);
            }
            'H' | 'f' => self.goto(p(1, 1) - 1, p(0, 1) - 1),
            'J' => {
                let (x, y) = (self.cx, self.cy);
                match raw(0) {
                    0 => {
                        self.erase_line_part(y, x, self.cols);
                        for yy in y + 1..self.rows {
                            self.erase_line_part(yy, 0, self.cols);
                        }
                    }
                    1 => {
                        for yy in 0..y {
                            self.erase_line_part(yy, 0, self.cols);
                        }
                        self.erase_line_part(y, 0, x + 1);
                    }
                    2 | 3 => {
                        for yy in 0..self.rows {
                            self.erase_line_part(yy, 0, self.cols);
                        }
                        if raw(0) == 3 {
                            self.scrollback.clear();
                        }
                    }
                    _ => {}
                }
            }
            'K' => {
                let (x, y) = (self.cx, self.cy);
                match raw(0) {
                    0 => self.erase_line_part(y, x, self.cols),
                    1 => self.erase_line_part(y, 0, x + 1),
                    2 => self.erase_line_part(y, 0, self.cols),
                    _ => {}
                }
            }
            'L' if (self.top..=self.bottom).contains(&self.cy) => {
                let top = self.top;
                self.top = self.cy;
                self.scroll_down(p(0, 1));
                self.top = top;
            }
            'M' if (self.top..=self.bottom).contains(&self.cy) => {
                let top = self.top;
                self.top = self.cy;
                self.scroll_up_no_scrollback(p(0, 1));
                self.top = top;
            }
            'P' => {
                let (x, y, n) = (self.cx, self.cy, p(0, 1).min(self.cols - self.cx));
                let b = self.blank();
                let l = &mut self.lines[y];
                l.drain(x..x + n);
                l.extend(std::iter::repeat_n(b, n));
            }
            '@' => {
                let (x, y, n) = (self.cx, self.cy, p(0, 1).min(self.cols - self.cx));
                let b = self.blank();
                let cols = self.cols;
                let l = &mut self.lines[y];
                for _ in 0..n {
                    l.insert(x, b);
                }
                l.truncate(cols);
            }
            'X' => {
                let (x, y) = (self.cx, self.cy);
                self.erase_line_part(y, x, x + p(0, 1));
            }
            'S' => self.scroll_up_no_scrollback(p(0, 1)),
            'T' => self.scroll_down(p(0, 1)),
            'r' if !private_q => {
                let (t, b) = (p(0, 1) - 1, p(1, self.rows) - 1);
                if t < b && b < self.rows {
                    self.top = t;
                    self.bottom = b;
                    self.goto(0, 0);
                }
            }
            'm' if private.is_none() => self.sgr(params, subs),
            // REP: the last character printed, again.
            'b' if private.is_none() => {
                if let Some(c) = self.last_printed {
                    for _ in 0..p(0, 1).min(self.cols * self.rows) {
                        self.print(c);
                    }
                }
            }
            // CHT and CBT: on to the nth tab stop, back to the nth (every 8 columns).
            'I' if private.is_none() => {
                for _ in 0..p(0, 1).min(self.cols) {
                    self.cx = ((self.cx / 8 + 1) * 8).min(self.cols - 1);
                }
            }
            'Z' if private.is_none() => {
                for _ in 0..p(0, 1).min(self.cols) {
                    self.cx = self.cx.saturating_sub(1) / 8 * 8;
                }
            }
            // Window operations: the title saved and put back (22, 23), and the
            // sizes asked for (14 the text area in pixels, 16 a cell, 18 the
            // text area in cells). Reading the title back (21) is refused, as
            // in most terminals: a title a program set could be typed back.
            't' if private.is_none() => match raw(0) {
                22 => {
                    if self.titles.len() == 10 {
                        self.titles.remove(0);
                    }
                    self.titles.push(self.title.clone());
                }
                23 => {
                    if let Some(t) = self.titles.pop() {
                        self.title = t;
                    }
                }
                14 => {
                    let (w, h) = (self.cell_px.0 as usize * self.cols, self.cell_px.1 as usize * self.rows);
                    self.out.extend_from_slice(format!("\x1b[4;{h};{w}t").as_bytes());
                }
                16 => {
                    let (w, h) = self.cell_px;
                    self.out.extend_from_slice(format!("\x1b[6;{h};{w}t").as_bytes());
                }
                18 => self.out.extend_from_slice(format!("\x1b[8;{};{}t", self.rows, self.cols).as_bytes()),
                _ => {}
            },
            // XTVERSION: the terminal's name and version.
            'q' if private == Some(b'>') => self
                .out
                .extend_from_slice(format!("\x1bP>|vergence-term {}\x1b\\", env!("CARGO_PKG_VERSION")).as_bytes()),
            'h' => self.mode(private_q, params, true),
            'l' => self.mode(private_q, params, false),
            's' if private.is_none() => self.save_cursor(),
            'u' if private.is_none() => self.restore_cursor(),
            'u' => self.kitty_keys(private.unwrap_or(0), params),
            'n' if private.is_none() => match raw(0) {
                5 => self.out.extend_from_slice(b"\x1b[0n"),
                6 => self.out.extend_from_slice(format!("\x1b[{};{}R", self.cy + 1, self.cx + 1).as_bytes()),
                _ => {}
            },
            // Dark or light (CSI ? 996 n): 1 dark, 2 light, by the theme's ground.
            'n' if private_q && raw(0) == 996 => {
                let (r, g, b) = colors().bg;
                let light = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32 > 127.0;
                self.out.extend_from_slice(if light { b"\x1b[?997;2n" } else { b"\x1b[?997;1n" });
            }
            'c' if private.is_none() => self.out.extend_from_slice(b"\x1b[?62;22c"),
            'c' if private == Some(b'>') => self.out.extend_from_slice(b"\x1b[>1;10;0c"),
            _ => {}
        }
        if !matches!(last, 'm' | 'n' | 'c' | 's' | 'b' | 'q' | 't') {
            self.wrap_next = false;
        }
        self.dirty = true;
    }

    fn esc(&mut self, intermediates: &[u8], last: u8) {
        self.end_cluster();
        // Designating a character set: ESC ( for G0, ESC ) for G1; "0" is DEC
        // Special Graphics (line drawing), anything else ("B", "A", "U") ASCII.
        // Other intermediates (ESC # 8 and the like): not yet.
        if let [i] = intermediates {
            if let Some(g) = match i {
                b'(' => Some(0),
                b')' => Some(1),
                _ => None,
            } {
                self.charsets[g] = last == b'0';
            }
            return;
        }
        if !intermediates.is_empty() {
            return;
        }
        match last {
            b'7' => self.save_cursor(),
            b'8' => self.restore_cursor(),
            b'D' => self.linefeed(),
            b'E' => {
                self.cx = 0;
                self.linefeed();
            }
            b'M' => {
                if self.cy == self.top {
                    self.scroll_down(1);
                } else {
                    self.cy = self.cy.saturating_sub(1);
                }
            }
            b'c' => {
                let (c, r) = (self.cols, self.rows);
                let (title, cell_px) = (std::mem::take(&mut self.title), self.cell_px);
                *self = Grid::new(c, r);
                (self.title, self.cell_px) = (title, cell_px);
            }
            _ => {}
        }
        self.wrap_next = false;
        self.dirty = true;
    }

    fn osc(&mut self, data: &[u8]) {
        self.end_cluster();
        let s = String::from_utf8_lossy(data);
        if let Some((code, text)) = s.split_once(';')
            && (code == "0" || code == "2")
        {
            self.title = text.chars().take(200).collect();
            self.dirty = true;
        } else if let Some(("8", rest)) = s.split_once(';') {
            // OSC 8 ; params ; address (the params, such as id=, are not needed).
            let address = rest.split_once(';').map_or("", |(_, a)| a);
            self.osc_link(address);
        } else if let Some(("7", url)) = s.split_once(';') {
            self.folder = parse_folder_url(url);
        } else if let Some(("133", mark)) = s.split_once(';') {
            // A: a prompt starts on the cursor's line; B: it ends, the command
            // is typed from here; C: the command runs (D: it finished).
            if mark.starts_with('A') && !self.alt {
                let line = self.pushed + self.cy;
                if self.prompts.back().is_none_or(|p| *p < line) {
                    self.prompts.push_back(line);
                }
            }
            match mark.as_bytes().first() {
                Some(b'C') => self.command_started = Some(std::time::Instant::now()),
                Some(b'D') => {
                    if let Some(t) = self.command_started.take() {
                        let status = mark.split(';').nth(1).and_then(|c| c.parse().ok());
                        self.finished = Some((t.elapsed(), status));
                    }
                }
                _ => {}
            }
            match mark.as_bytes().first() {
                Some(b'A' | b'C') => (self.prompt_end, self.typed) = (None, None),
                Some(b'B') if !self.alt => self.prompt_end = Some((self.pushed + self.cy, self.cx)),
                _ => {}
            }
            self.dirty = true;
        } else if let Some((LINE_REPORT, report)) = s.split_once(';') {
            self.line_report(report);
        } else if let Some((code @ ("10" | "11" | "12"), "?")) = s.split_once(';') {
            let theme = colors();
            let c = match code {
                "10" => theme.fg,
                "11" => theme.bg,
                _ => theme.cursor,
            };
            self.color_reply(code, c);
        } else if let Some(("4", pairs)) = s.split_once(';') {
            // OSC 4 ; n ; ? (several pairs at once): the palette's color n. Setting one: not yet.
            let (theme, parts) = (colors(), pairs.split(';').collect::<Vec<_>>());
            for pair in parts.chunks(2) {
                if let [n, "?"] = pair
                    && let Ok(n) = n.parse::<u8>()
                {
                    let c = theme.indexed(n);
                    self.color_reply(&format!("4;{n}"), c);
                }
            }
        } else if let Some(("9", text)) = s.split_once(';') {
            // iTerm2's notification. ConEmu's OSC 9;<number>;... (progress
            // bars and the like, which some tools send) are not notifications.
            let conemu = text.split(';').next().is_some_and(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()));
            if !conemu {
                self.note("", text);
            }
        } else if let Some(("777", rest)) = s.split_once(';') {
            // urxvt's (and ghostty's): notify;title;body.
            if let Some(rest) = rest.strip_prefix("notify;") {
                let (title, body) = rest.split_once(';').unwrap_or((rest, ""));
                self.note(title, body);
            }
        } else if let Some(("99", rest)) = s.split_once(';') {
            // kitty's: metadata (key=value pairs split by ':') ; payload.
            if let Some((meta, payload)) = rest.split_once(';') {
                self.kitty_note(meta, payload);
            }
        } else if let Some(("52", rest)) = s.split_once(';')
            && let Some((_targets, data)) = rest.split_once(';')
        {
            // "?" asks to read the clipboard: refused (no reply), as most terminals do.
            use base64::Engine;
            if data != "?"
                && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data.trim())
            {
                self.clipboard = Some(String::from_utf8_lossy(&bytes).into_owned());
            }
        }
    }
}

impl Grid {
    /// A notification a program asked for, kept for the window (a few at most).
    fn note(&mut self, title: &str, body: &str) {
        if self.notes.len() < 8 && !(title.trim().is_empty() && body.trim().is_empty()) {
            let cut = |t: &str, n: usize| t.chars().filter(|c| !c.is_control()).take(n).collect::<String>();
            self.notes.push((cut(title, 120), cut(body, 400)));
        }
    }

    /// kitty's OSC 99: `d=0` says more parts follow, `p=body` (or the
    /// default, `p=title`) says which part this is, `e=1` that the payload is
    /// base64, `i` which notification the part is of (a part of another
    /// drops the unfinished one). Other keys (icons, buttons) are not used.
    fn kitty_note(&mut self, meta: &str, payload: &str) {
        let mut done = true;
        let mut body = false;
        let mut base64 = false;
        let mut id = "";
        for kv in meta.split(':') {
            match kv.split_once('=') {
                Some(("i", i)) => id = i,
                Some(("d", "0")) => done = false,
                Some(("p", "body")) => body = true,
                Some(("p", p)) if p != "title" => return,
                Some(("e", "1")) => base64 = true,
                _ => {}
            }
        }
        let text = if base64 {
            use base64::Engine;
            match base64::engine::general_purpose::STANDARD.decode(payload.trim()) {
                Ok(b) => String::from_utf8_lossy(&b).into_owned(),
                Err(_) => return,
            }
        } else {
            payload.to_string()
        };
        if self.note_parts.as_ref().is_some_and(|(i, ..)| i != id) {
            self.note_parts = None;
        }
        let parts = self.note_parts.get_or_insert_with(|| (id.to_string(), String::new(), String::new()));
        let part = if body { &mut parts.2 } else { &mut parts.1 };
        part.push_str(&text);
        if part.len() > 2048 {
            let mut end = 2048;
            while !part.is_char_boundary(end) {
                end -= 1;
            }
            part.truncate(end);
        }
        if done && let Some((_, title, body)) = self.note_parts.take() {
            self.note(&title, &body);
        }
    }

    /// DECRC / CSI u: the saved cursor, kept on the screen. The screen may have
    /// shrunk since the save (an editor saves, the window is resized, it
    /// restores): an unclamped restore put the cursor past the last line and
    /// the next character crashed the terminal (found by the fuzz test).
    fn restore_cursor(&mut self) {
        let (x, y, pen) = self.saved;
        self.cx = x.min(self.cols - 1);
        self.cy = y.min(self.rows - 1);
        self.pen = pen;
        (self.charsets, self.shift_out) = self.saved_charsets;
    }

    /// DECSC / CSI s: the cursor, its pen and the character sets.
    fn save_cursor(&mut self) {
        self.saved = (self.cx, self.cy, self.pen);
        self.saved_charsets = (self.charsets, self.shift_out);
    }

    /// Delete lines / scroll up without sending lines to the scrollback.
    fn scroll_up_no_scrollback(&mut self, n: usize) {
        for _ in 0..n.min(self.bottom + 1 - self.top) {
            self.lines.remove(self.top);
            let b = self.blank();
            self.lines.insert(self.bottom, vec![b; self.cols]);
        }
        self.dirty = true;
    }

    /// The screen as text: each row's characters (a wide one's right half
    /// left out, combining marks kept), trailing spaces trimmed, the rows
    /// joined by line ends, the blank rows at the bottom left out (the meaning
    /// tree's value: terminal agent milestone 1; tests).
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|l| {
                let mut text = String::new();
                l.iter().filter(|c| c.width != 0).for_each(|c| self.push_cell(c, &mut text));
                text.trim_end().to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end()
            .to_string()
    }
}

impl Grid {
    /// The cursor's row up to the cursor, as text (a password prompt is the
    /// text just before where typing would go).
    pub fn cursor_line_text(&self) -> String {
        let Some(l) = self.lines.get(self.cy) else { return String::new() };
        let mut text = String::new();
        l.iter().take(self.cx.min(l.len())).filter(|c| c.width != 0).for_each(|c| self.push_cell(c, &mut text));
        text
    }

    /// The scrollback as text, oldest first, as [`Grid::text`] makes a row:
    /// the last `max_lines` lines, and no more than `max_bytes` (the oldest
    /// left out first), for the meaning tree's scrollback node.
    pub fn scrollback_text(&self, max_lines: usize, max_bytes: usize) -> String {
        let mut rows: Vec<String> = Vec::new();
        let mut bytes = 0;
        for l in self.scrollback.iter().rev().take(max_lines) {
            let mut text = String::new();
            l.iter().filter(|c| c.width != 0).for_each(|c| self.push_cell(c, &mut text));
            let text = text.trim_end().to_string();
            if bytes + text.len() + 1 > max_bytes {
                break;
            }
            bytes += text.len() + 1;
            rows.push(text);
        }
        rows.reverse();
        rows.join("\n")
    }
}

/// DEC Special Graphics: what the VT100 drew for ` through ~ when line
/// drawing was chosen (the table xterm and the VT100 manual give).
fn special_graphics(c: char) -> char {
    match c {
        '_' => '\u{a0}',
        '`' => '◆',
        'a' => '▒',
        'b' => '␉',
        'c' => '␌',
        'd' => '␍',
        'e' => '␊',
        'f' => '°',
        'g' => '±',
        'h' => '␤',
        'i' => '␋',
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'o' => '⎺',
        'p' => '⎻',
        'q' => '─',
        'r' => '⎼',
        's' => '⎽',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'y' => '≤',
        'z' => '≥',
        '{' => 'π',
        '|' => '≠',
        '}' => '£',
        '~' => '·',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vt::Parser;

    fn feed(g: &mut Grid, s: &str) {
        Parser::new().advance(g, s.as_bytes());
    }

    /// The meaning tree's screen: a wide character once, trailing spaces gone.
    #[test]
    fn the_screen_as_text_for_its_meaning() {
        let mut g = Grid::new(12, 3);
        feed(&mut g, "a\u{4e2d}b   \r\ne\u{301}x");
        assert_eq!(g.text(), "a\u{4e2d}b\ne\u{301}x", "the wide one's right half left out, the accent kept");
    }

    /// The scrollback, oldest first, the newest kept when it is capped.
    #[test]
    fn the_scrollback_as_text_capped() {
        let mut g = Grid::new(10, 2);
        for i in 1..=6 {
            feed(&mut g, &format!("line {i}\r\n"));
        }
        assert_eq!(g.scrollback_text(100, 1 << 20), "line 1\nline 2\nline 3\nline 4\nline 5");
        assert_eq!(g.scrollback_text(2, 1 << 20), "line 4\nline 5", "the last lines");
        assert_eq!(g.scrollback_text(100, 14), "line 4\nline 5", "no more bytes than asked, the oldest dropped");
    }

    #[test]
    fn line_drawing_as_ncurses_sends_it() {
        // mc's frame, as ncurses draws it with TERM=xterm-256color.
        let mut g = Grid::new(10, 3);
        feed(&mut g, "\x1b(0lqqk\x1b(B ok\r\n\x1b(0x  x\r\nmqqj\x1b(B");
        assert_eq!(g.text(), "┌──┐ ok\n│  │\n└──┘", "line drawing until ESC ( B, letters after it");
    }

    #[test]
    fn shift_out_uses_g1_and_shift_in_goes_back() {
        let mut g = Grid::new(10, 1);
        feed(&mut g, "\x1b)0q\x0eq\x0fq");
        assert_eq!(g.text(), "q─q", "only while G1 is shifted in, and G1 is line drawing");
    }

    #[test]
    fn character_sets_are_saved_with_the_cursor() {
        let mut g = Grid::new(10, 1);
        // Saved at column 0 with line drawing on; a letter in ASCII; restored: back
        // at column 0, line drawing again, so the second q draws a line over it.
        feed(&mut g, "\x1b(0\x1b7\x1b(Bq\x1b8q");
        assert_eq!(g.text(), "─");
    }

    #[test]
    fn printing_wrapping_and_scrolling() {
        let mut g = Grid::new(5, 3);
        feed(&mut g, "abcdefg");
        assert_eq!(g.text(), "abcde\nfg");
        feed(&mut g, "\r\n1\r\n2\r\n3");
        assert_eq!(g.text(), "1\n2\n3");
        assert_eq!(g.scrollback.len(), 2);
        assert_eq!((g.cx, g.cy), (1, 2));
    }

    #[test]
    fn restored_cursor_stays_on_a_smaller_screen() {
        let mut g = Grid::new(80, 24);
        feed(&mut g, "\x1b[24;80H\x1b7\x1b[1;1H");
        g.resize(10, 4);
        feed(&mut g, "\x1b8x");
        assert_eq!((g.cx, g.cy), (9, 3));
        feed(&mut g, "\x1b[4;10H\x1b[s");
        g.resize(5, 2);
        feed(&mut g, "\x1b[uy");
        assert_eq!(g.text().lines().count(), 2);
    }

    #[test]
    fn cursor_moves_and_erasing() {
        let mut g = Grid::new(10, 3);
        feed(&mut g, "hello\x1b[1;3HX\x1b[2;1Hworld\x1b[1;1H\x1b[K");
        assert_eq!(g.text(), "\nworld");
        feed(&mut g, "\x1b[2;3H\x1b[1K");
        assert_eq!(g.text(), "\n   ld");
        feed(&mut g, "\x1b[2J");
        assert_eq!(g.text(), "");
    }

    #[test]
    fn colors() {
        let mut g = Grid::new(10, 2);
        feed(&mut g, "\x1b[1;31ma\x1b[38;5;200mb\x1b[38;2;1;2;3mc\x1b[0md");
        let l = g.line(0);
        assert!(l[0].style.bold && l[0].style.fg == Color::Indexed(1));
        assert_eq!(l[1].style.fg, Color::Indexed(200));
        assert_eq!(l[2].style.fg, Color::Rgb(1, 2, 3));
        assert_eq!(l[3].style, Style::default());
    }

    #[test]
    fn combining_marks_stay_on_their_character() {
        let mut g = Grid::new(6, 2);
        feed(&mut g, "e\u{301}a\u{308}x");
        assert_eq!((g.line(0)[0].c, g.more(&g.line(0)[0])), ('e', "\u{301}"));
        assert_eq!(g.more(&g.line(0)[1]), "\u{308}");
        assert_eq!((g.line(0)[2].c, g.cx), ('x', 3), "a mark takes no cell");
        assert_eq!(g.text(), "e\u{301}a\u{308}x");
        // Any number of marks; a mark with nothing before it is dropped.
        let mut g = Grid::new(6, 2);
        feed(&mut g, "\u{301}e\u{323}\u{302}\u{301}");
        assert_eq!(g.more(&g.line(0)[0]), "\u{323}\u{302}\u{301}");
        assert_eq!(g.text(), "e\u{323}\u{302}\u{301}");
        // On the last column (the cursor waits there) and on a wide character.
        let mut g = Grid::new(4, 2);
        feed(&mut g, "abcd\u{301}日\u{301}");
        assert_eq!(g.more(&g.line(0)[3]), "\u{301}");
        assert_eq!((g.line(1)[0].c, g.more(&g.line(1)[0])), ('日', "\u{301}"));
        // Written over, the marks go with the character.
        feed(&mut g, "\rz");
        assert_eq!((g.line(1)[0].c, g.line(1)[0].more), ('z', 0));
        // After a cursor move a mark still goes on the character before the cursor.
        let mut g = Grid::new(6, 2);
        feed(&mut g, "ab\x1b[1D\x1b[C\u{301}");
        assert_eq!(g.text(), "ab\u{301}");
    }

    /// The probe's rows: each emoji one character of its own width, so what
    /// follows lines up (Claude Code counts them so).
    #[test]
    fn emoji_are_one_character_as_wide_as_they_say() {
        for (text, cols) in [
            ("👍🏽|", 2),
            ("👨\u{200D}👩\u{200D}👧\u{200D}👦|", 2),
            ("❤\u{FE0F}|", 2),
            ("❤|", 1),
            ("⌚\u{FE0E}|", 1),
            ("🇺🇸|", 2),
            ("漢|", 2),
        ] {
            let mut g = Grid::new(10, 2);
            feed(&mut g, text);
            let l = g.line(0);
            assert_eq!(l[cols].c, '|', "{text:?}");
            assert_eq!(g.cx, cols + 1, "{text:?}");
            assert_eq!(l[0].width as usize, cols, "{text:?}");
            assert_eq!(g.text(), text, "the text is kept whole");
        }
        // A cluster that grows at the last column moves to the next line, as a wide character would.
        let mut g = Grid::new(4, 3);
        feed(&mut g, "abc❤\u{FE0F}x");
        assert_eq!(g.text(), "abc\n❤\u{FE0F}x");
        assert_eq!((g.line(1)[0].width, g.line(1)[2].c), (2, 'x'));
        // VS15 makes an emoji text: one column, and the cursor comes back.
        let mut g = Grid::new(6, 2);
        feed(&mut g, "⌚\u{FE0E}y");
        assert_eq!((g.line(0)[0].width, g.line(0)[1].c), (1, 'y'));
        // Something between ends a cluster: a cursor move, a color.
        let mut g = Grid::new(8, 2);
        feed(&mut g, "👍\x1b[31m🏽");
        assert_eq!((g.line(0)[0].width, g.line(0)[2].c), (2, '🏽'));
        // Two flags are two characters; three letters a flag and one more.
        let mut g = Grid::new(8, 2);
        feed(&mut g, "🇺🇸🇬🇧🇫");
        assert_eq!(g.cx, 5);
    }

    /// A character with marks without end (each longer cluster is kept as text
    /// of its own): what one cell holds stops growing, in either mode, and a
    /// cluster people write is whole.
    #[test]
    fn a_cluster_stops_growing() {
        for mode in ["", "\x1b[?2027l"] {
            for mark in ["\u{301}", "\u{E0100}"] {
                let mut g = Grid::new(10, 2);
                feed(&mut g, mode);
                feed(&mut g, "a");
                feed(&mut g, &mark.repeat(2000));
                feed(&mut g, "b");
                let kept: usize = g.clusters.iter().map(|c| c.len()).sum();
                assert!(kept <= 128 * 128, "{kept} bytes of clusters for one cell");
                assert_eq!((g.line(0)[0].c, g.line(0)[1].c), ('a', 'b'));
            }
        }
        // A family with skin tones, a flag of tags, and a letter under 30 marks.
        let family = "👩🏽\u{200D}❤\u{FE0F}\u{200D}💋\u{200D}👨🏿";
        let wales = "🏴\u{E0067}\u{E0062}\u{E0077}\u{E006C}\u{E0073}\u{E007F}";
        let stacked = format!("e{}", "\u{301}".repeat(30));
        for whole in [family, wales, &stacked] {
            let mut g = Grid::new(10, 2);
            feed(&mut g, whole);
            assert_eq!(g.text(), whole);
        }
    }

    /// Mode 2027 off: each character its own width, as before clusters.
    #[test]
    fn grapheme_clusters_can_be_turned_off() {
        let mut g = Grid::new(10, 2);
        feed(&mut g, "\x1b[?2027l👍🏽❤\u{FE0F}|");
        assert_eq!(g.cx, 6, "2 + 2 + 1 + 1");
        assert_eq!(g.text(), "👍🏽❤\u{FE0F}|");
    }

    #[test]
    fn wide_characters() {
        let mut g = Grid::new(4, 2);
        feed(&mut g, "a漢b");
        assert_eq!(g.line(0)[1].width, 2);
        assert_eq!(g.line(0)[2].width, 0);
        assert_eq!(g.text(), "a漢b");
        // At the last column a wide character goes to the next line.
        let mut g = Grid::new(4, 2);
        feed(&mut g, "abc漢");
        assert_eq!(g.text(), "abc\n漢");
    }

    #[test]
    fn alternate_screen_and_regions() {
        let mut g = Grid::new(6, 4);
        feed(&mut g, "shell");
        feed(&mut g, "\x1b[?1049h\x1b[Hvim");
        assert_eq!(g.text(), "vim");
        feed(&mut g, "\x1b[?1049l");
        assert_eq!(g.text(), "shell");
        // A region of rows 2-3: scrolling stays inside it.
        let mut g = Grid::new(6, 4);
        feed(&mut g, "1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[3;1H\n");
        assert_eq!(g.text(), "1\n3\n\n4");
    }

    /// The command being typed: the shell's report, or the screen from the
    /// prompt's end to the cursor; only ever at a prompt.
    #[test]
    fn the_typed_line() {
        let mut g = Grid::new(40, 3);
        feed(&mut g, "\x1b]133;A\x07~ $ \x1b]133;B\x07ls --co");
        assert_eq!(g.typed_line(), Some(("ls --co".into(), 7, false)));
        // A plugin's grey suggestion after the cursor is left out.
        feed(&mut g, "lor\x1b[2mful\x1b[0m\x1b[3D");
        assert_eq!(g.typed_line(), Some(("ls --color".into(), 10, false)));
        // The shell's own report wins: exact, with the cursor inside the line.
        feed(&mut g, "\x1b]6973;L;3;ls%3B --color\x07");
        assert_eq!(g.typed_line(), Some(("ls; --color".into(), 3, true)));
        feed(&mut g, "\x1b]6973;E\x07");
        assert_eq!(g.typed_line().map(|t| t.2), Some(false));
        // The command runs: nothing is being typed, and a report now is refused.
        feed(&mut g, "\x1b]133;C\x07\r\n");
        assert_eq!(g.typed_line(), None);
        feed(&mut g, "\x1b]6973;L;2;rm -rf\x07");
        assert_eq!(g.typed, None, "a running program can't make up a command line");
        // Bad escapes and control characters are refused.
        feed(&mut g, "\x1b]133;A\x07$ \x1b]133;B\x07");
        feed(&mut g, "\x1b]6973;L;1;a%zz\x07");
        assert_eq!(g.typed, None);
        feed(&mut g, "\x1b]6973;L;1;a%1bb\x07");
        assert_eq!(g.typed, None);
        feed(&mut g, "\x1b]6973;L;99;h%C3%A9\x07");
        assert_eq!(g.typed, Some(("hé".into(), 2)), "the cursor kept inside the line");
        feed(&mut g, "\x1b]6973;P;zsh-autosuggestions,fzf-tab\x07");
        assert_eq!(g.shell_plugins, Some(vec!["zsh-autosuggestions".into(), "fzf-tab".into()]));
        // The alternate screen is never a prompt.
        feed(&mut g, "\x1b[?1049h");
        assert_eq!(g.typed_line(), None);
    }

    /// OSC 7, the shell's folder; OSC 133;A, prompts, kept as long as their lines.
    #[test]
    fn folder_and_prompt_marks() {
        let mut g = Grid::new(20, 3);
        feed(&mut g, "\x1b]7;file://laptop/home/d/My%20Stuff\x1b\\");
        assert_eq!(g.folder, Some(("laptop".into(), "/home/d/My Stuff".into())));
        feed(&mut g, "\x1b]7;file:///tmp\x07");
        assert_eq!(g.folder, Some((String::new(), "/tmp".into())));
        feed(&mut g, "\x1b]7;file://h/a%0ab\x07");
        assert_eq!(g.folder, None, "a path with a newline in it is refused");
        assert_eq!(parse_folder_url("http://h/x"), None);
        // Three prompts, each with a line of output after it.
        for _ in 0..3 {
            feed(&mut g, "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07");
        }
        assert_eq!(g.prompts.iter().copied().collect::<Vec<_>>(), vec![0, 2, 4]);
        assert_eq!(g.prompt_near(4, true), Some(2));
        assert_eq!(g.prompt_near(0, true), None);
        assert_eq!(g.prompt_near(2, false), Some(4));
        assert_eq!(g.prompt_near(4, false), None);
        // A second A on the same line is one prompt.
        feed(&mut g, "\x1b]133;A\x07\x1b]133;A\x07");
        assert_eq!(g.prompts.len(), 4);
        // Lines let go of the scrollback take their marks with them.
        feed(&mut g, &"\r\n".repeat(SCROLLBACK + 5));
        let first = g.pushed - g.scrollback.len();
        assert!(g.prompts.iter().all(|p| *p >= first), "{:?} from {first}", g.prompts);
        assert!(g.prompts.is_empty(), "every marked line has left the scrollback");
        // The alternate screen marks nothing.
        let mut a = Grid::new(20, 3);
        feed(&mut a, "\x1b[?1049h\x1b]133;A\x07");
        assert!(a.prompts.is_empty());
    }

    #[test]
    fn replies() {
        let mut g = Grid::new(10, 3);
        feed(&mut g, "\x1b[2;4H\x1b[6n\x1b[c");
        assert_eq!(String::from_utf8_lossy(&g.out), "\x1b[2;4R\x1b[?62;22c");
        feed(&mut g, "\x1b]0;my title\x07");
        assert_eq!(g.title, "my title");
        // OSC 52: a copy (base64 of "hello"); a read request is ignored.
        feed(&mut g, "\x1b]52;c;aGVsbG8=\x07");
        assert_eq!(g.clipboard.take().as_deref(), Some("hello"));
        feed(&mut g, "\x1b]52;c;?\x1b\\");
        assert_eq!(g.clipboard, None);
    }

    #[test]
    fn absolute_lines() {
        let mut g = Grid::new(5, 2);
        feed(&mut g, "a\r\nb\r\nc\r\nd");
        assert_eq!((g.pushed, g.scrollback.len()), (2, 2));
        let text = |n| g.abs_line(n).map(|l| l[0].c);
        assert_eq!([text(0), text(1), text(2), text(3), text(4)], [Some('a'), Some('b'), Some('c'), Some('d'), None]);
        // Clearing the scrollback (ED 3, which clears the screen too here) keeps the numbers.
        feed(&mut g, "\x1b[3J");
        assert_eq!(g.abs_line(1), None);
        assert!(g.abs_line(2).is_some());
        assert_eq!(g.pushed, 2);
    }

    #[test]
    fn mouse_modes() {
        let mut g = Grid::new(10, 3);
        feed(&mut g, "\x1b[?1000h\x1b[?1006h");
        assert_eq!((g.mouse, g.mouse_sgr), (MouseMode::Click, true));
        feed(&mut g, "\x1b[?1002h");
        assert_eq!(g.mouse, MouseMode::Drag);
        // Resetting a mode that isn't on leaves reporting alone.
        feed(&mut g, "\x1b[?1000l");
        assert_eq!(g.mouse, MouseMode::Drag);
        feed(&mut g, "\x1b[?1002l\x1b[?1006l");
        assert_eq!((g.mouse, g.mouse_sgr), (MouseMode::Off, false));
        // A full reset turns it off.
        feed(&mut g, "\x1b[?1003h\x1bc");
        assert_eq!(g.mouse, MouseMode::Off);
    }

    #[test]
    fn resize_keeps_the_cursor_line() {
        let mut g = Grid::new(10, 4);
        feed(&mut g, "1\r\n2\r\n3\r\n4");
        g.resize(10, 2);
        assert_eq!(g.text(), "3\n4");
        assert_eq!(g.cy, 1);
        g.resize(20, 3);
        assert_eq!((g.cols, g.rows), (20, 3));
    }

    /// Notifications programs ask for: OSC 9 (iTerm2), 777 (urxvt/ghostty)
    /// and 99 (kitty, in parts and base64); ConEmu's OSC 9;4 progress is not one.
    #[test]
    fn programs_ask_for_notifications() {
        let mut g = Grid::new(80, 24);
        feed(&mut g, "\x1b]9;build done\x07");
        feed(&mut g, "\x1b]9;4;1;50\x07");
        feed(&mut g, "\x1b]777;notify;Claude Code;waiting for you\x07");
        feed(&mut g, "\x1b]99;i=1:d=0;Tests\x1b\\");
        feed(&mut g, "\x1b]99;i=1:p=body;all passed\x1b\\");
        feed(&mut g, "\x1b]99;e=1;aGk=\x07");
        assert_eq!(
            g.notes,
            vec![
                (String::new(), "build done".to_string()),
                ("Claude Code".to_string(), "waiting for you".to_string()),
                ("Tests".to_string(), "all passed".to_string()),
                ("hi".to_string(), String::new()),
            ]
        );
    }

    /// A kitty notification left unfinished is dropped when a part of
    /// another comes, not glued onto it.
    #[test]
    fn kitty_parts_of_another_notification_start_afresh() {
        let mut g = Grid::new(80, 24);
        feed(&mut g, "\x1b]99;i=1:d=0;stale\x07");
        feed(&mut g, "\x1b]99;i=2;fresh\x07");
        assert_eq!(g.notes, vec![("fresh".to_string(), String::new())]);
    }

    /// A command's run is timed between OSC 133;C and 133;D, with its status.
    #[test]
    fn a_finished_command_is_timed() {
        let mut g = Grid::new(80, 24);
        feed(&mut g, "\x1b]133;A\x07$ \x1b]133;B\x07sleep\r\n\x1b]133;C\x07");
        assert!(g.finished.is_none());
        feed(&mut g, "\x1b]133;D;3\x07");
        let (took, status) = g.finished.expect("timed");
        assert!(took < std::time::Duration::from_secs(5));
        assert_eq!(status, Some(3));
    }
}
