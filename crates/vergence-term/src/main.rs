//! Vergence's terminal, on the project's own toolkit: tabs, panes, scrollback, selection and
//! xterm's sequences.
//!
//! Toolkit milestone 1. The screen, the escape-sequence parser and the pty (grid.rs, vt.rs,
//! pty.rs) are the ones written for the first terminal, whose interface was built on a borrowed
//! toolkit and retired once this one passed the stress test that one failed. This interface was
//! written beside it under the name `vterm`, which the plan's Progress and the stress test's
//! scripts still use. What it does differently:
//!
//! - **The program's output is parsed on a thread of its own**, into the screen behind a lock.
//!   The window's thread never parses and is never held up by a flood: when the screen has
//!   changed it is woken, asks for a frame, and the frame shows whatever the screen holds when
//!   the monitor is ready for it. However fast the output, at most one frame is drawn for each
//!   the monitor shows.
//! - **The picture is a scene** (vergence-scene), drawn on the GPU or, where that is not to be
//!   had, in software: a terminal's screen is one grid of cells, each with its ground, its ink
//!   and its glyph, found in the font or in the nearest font that has it.
//! - **Keys arrive in order** through the toolkit and go to the program as xterm's sequences.
//!
//! What it has: tabs under a bar of the window's own (vergence-bar, through `vergence_ui::bar`)
//! and panes in a tab (panes.rs: Ctrl+Shift+R side by side, Ctrl+Shift+D one above the other);
//! typing, paste, the scrollback, resizing, titles, the program's own copies (OSC 52); text
//! selected with the mouse (select.rs), the mouse for programs that ask (mouse.rs, Shift keeps it
//! for selecting), a scrollbar (scrollbar.rs), a right-click menu (menu.rs); the fonts, colors
//! and button side from the desktop's settings, followed while it runs (settings.rs). Ctrl+C
//! copies when text is selected and is the interrupt key when none is; Ctrl+V pastes.
//!
//! Uses vergence-ui and vergence-widgets (window, settings window), vergence-scene,
//! vergence-text and vergence-render (drawing), vergence-look, vergence-sysinfo.
//!
//! Start reading: this file (the app and its loop), session.rs (one terminal: the parsing thread
//! and its screen), grid.rs and vt.rs (the screen and the parser), draw.rs (a frame), then
//! input.rs.
//!
//! Rules: the window's thread never parses the program's output. Random escape sequences must
//! never panic the parser (fuzz.rs runs with `cargo test`).

mod actions;
mod agent;
mod ask;
mod commands;
mod confirm;
#[cfg(test)]
mod conformance;
mod draw;
#[cfg(test)]
mod fuzz;
#[allow(dead_code)]
mod grid;
mod input;
mod keys;
mod links;
mod meaning;
mod menu;
mod mouse;
mod notify;
mod palette;
mod panes;
mod pointer;
mod prefs;
#[allow(dead_code)]
mod program;
mod pty;
mod scrollbar;
mod select;
mod session;
mod settings;
mod suggest;
mod tabs;
mod things;
#[allow(dead_code)]
mod vt;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use draw::Metrics;
use menu::{Item, Menu};
use palette::{Palette, palette};
use panes::Axis;
use select::Pos;
use session::{NEWS_DRAW, NEWS_STATE, Tab, lock};
use settings::{CursorShape, Settings, config, scrollback_of, set_scroll_on_output, term_flag, watch_settings};
use vergence_scene::{Color, Scene};
use vergence_text::Fonts;
use vergence_ui::bar::{BAR_H, Part};
use vergence_ui::{App, Button, Frame, Input, Waker, Window};

/// Space around the cells, in reference units.
const PAD: f32 = 4.0;
/// The room at the right edge kept for the scrollbar: its width and its
/// margin from the edge, and a little air before the text (kept at what it
/// was, so the columns that fit a window stay as they were).
const RIGHT_GUTTER: f32 = 11.0;
/// Two presses on the bar within this are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// While a selection is held past the top or bottom edge, the view moves a line this often.
const EDGE_TICK: Duration = Duration::from_millis(40);
/// Lines the view moves for one notch of the wheel.
const WHEEL_LINES: isize = 3;
/// The terminal's timers (`Window::wake_after`).
const TIMER_LONG_PRESS: u64 = 1;
const TIMER_FLICK: u64 = 2;
/// A second after output: has a tab's program become the superuser, or
/// stopped being (look milestone 1)? A frame, and the bar told, only if one
/// has. After output, not on a clock: a program that becomes the superuser
/// (sudo, su) or stops being prints something on the way (a password's
/// question, the shell's next prompt), and a terminal left alone wakes for
/// nothing.
const TIMER_ROOT: u64 = 3;
const ROOT_TICK: Duration = Duration::from_secs(1);
/// The terminals' sizes are kept this long after they change.
const TIMER_SIZES: u64 = 0x517E;
const SIZES_AFTER: Duration = Duration::from_millis(500);
/// At most one notification a terminal this often (a program's output
/// can ask for many: notify.rs).
const NOTE_EVERY: Duration = Duration::from_secs(5);
/// A command that ran at least this long makes a "command finished"
/// notification, when that setting is on.
const FINISHED_AFTER: Duration = Duration::from_secs(10);

/// A command's running time in words: "12 seconds", "3 minutes", "1 hour 5 minutes".
fn took_words(d: Duration) -> String {
    let s = d.as_secs();
    let unit = |n: u64, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    match s {
        0..60 => unit(s, "second"),
        60..3600 => unit(s / 60, "minute"),
        _ if s % 3600 / 60 == 0 => unit(s / 3600, "hour"),
        _ => format!("{} {}", unit(s / 3600, "hour"), unit(s % 3600 / 60, "minute")),
    }
}
/// A flick: the least speed that throws the text (units a second), the
/// most, how fast it slows (a fraction of its speed lost a second, as an
/// exponent), where it stops, and how often it moves the text.
const FLICK_MIN: f32 = 300.0;
const FLICK_MAX: f32 = 8000.0;
const FLICK_FRICTION: f32 = 3.0;
const FLICK_STOP: f32 = 40.0;
const FLICK_TICK: std::time::Duration = std::time::Duration::from_millis(16);

/// What the pointer has hold of, from a press to its release.
enum Held {
    /// The text: the selection follows the pointer.
    Text,
    /// The scrollbar's thumb, and where in it it was taken hold of.
    Thumb(f32),
    /// The line between two panes (the split it belongs to).
    Divider(Vec<bool>),
    /// A button the program in the active pane was told is down.
    Reported(Button),
}

struct Terminal {
    /// The program's windows and what it keeps of them (program.rs), shared
    /// by every window of this process; this window's key there.
    program: Rc<RefCell<program::Program>>,
    key: u64,
    /// The token to present when the window is created (one kept from an
    /// earlier run), and the one the server gave.
    present: String,
    token: String,
    /// Requests from later starts of vergence-term (program.rs), for whichever window hears of them first.
    inbox: Arc<Mutex<Vec<program::OpenRequest>>>,
    /// The first window of the process: it listens for later starts.
    primary: bool,
    /// The window is on the native road (it was given a token).
    native: bool,
    /// When the server said the session is ending: the close that follows
    /// is the session's, not the user's (vergence_widgets::session::ending).
    session_told: Option<std::time::Instant>,
    /// Closed for the session: what it keeps is written, and stays as it was
    /// then (its shells ending after it, with the session, change nothing).
    kept_for_session: bool,
    /// Where the first tabs' programs start (restored tabs), and where the
    /// rest do (a window opened from a request); none: where we stand.
    start_dirs: Vec<String>,
    /// The keeper's shell for each of those tabs, if it held one (attached again).
    start_keeps: Vec<Option<u64>>,
    /// And the size each had (program.rs).
    start_sizes: Vec<Option<(u16, u16)>>,
    /// Which of them share a tab, split.
    start_splits: Vec<program::Split>,
    /// The terminals' sizes changed since they were last kept, and a timer
    /// is set to keep them (once, not at every step of a drag).
    resized: bool,
    resized_timer: bool,
    start_cwd: Option<String>,
    /// The folder the next new tab or split starts in: the front terminal's
    /// (tabs.rs front_folder), taken by the start.
    next_cwd: Option<String>,
    /// The toolkit's number for this window (App::opened): the server's tab
    /// events name other windows by it.
    wid: u32,
    /// Tabs this window opens with, brought from another window (a tab torn
    /// off, a section moved to a window of its own), and where it asks to be.
    moved: Vec<Tab>,
    ask: Option<vergence_ui::BarPlace>,
    /// The size a window opened for a tab or section asks for: the one it left's.
    ask_size: Option<(u32, u32)>,
    /// Tabs on their way between windows of this process (a tab joined to
    /// another window): the window's key, the tab, its place there. Shared.
    moves: Rc<RefCell<Vec<(u64, Tab, usize)>>>,
    /// Each window's toolkit number and key, shared.
    wids: Rc<RefCell<Vec<(u32, u64)>>>,
    tabs: Vec<Tab>,
    /// The tab in front.
    shown: usize,

    /// Where the rows start: below our own bar (BAR_H) when we draw it;
    /// below the strip under the server's bar when it draws it and we draw
    /// under it (look milestone 1: only old lines show there); else 0.
    bar_h: f32,
    /// We draw our own bar (other desktops); else the server draws it.
    own_bar: bool,
    /// The superuser check is due (armed by a wake, mostly output).
    root_timer: bool,
    /// The bar as last described to the server: each tab's id and title, the front one.
    bar_told: Option<(Vec<(u32, String, bool, bool)>, u32, u32)>,
    /// The app menu's commands as last sent (app settings milestone 1).
    commands_told: Option<Vec<vergence_ui::AppCommand>>,
    /// The settings window, if open (app settings milestone 1).
    prefs_open: Rc<std::cell::Cell<bool>>,
    /// Its settings: the cursor's shape, whether it blinks, the close question.
    cursor_shape: CursorShape,
    blink: bool,
    ask_close: bool,
    /// The blinking cursor shows now; since when the keys last moved it.
    blink_on: bool,
    /// Blinking text shows now; the last frame drew some (so the timer is
    /// set again); a timer for it is set.
    text_blink_on: bool,
    text_blink_seen: bool,
    text_blink_set: bool,
    /// A bell is heard as well as marked (the terminal's Bell sound).
    bell_sound: bool,
    /// A notification when a command that ran a while ends in a tab you aren't
    /// looking at (desktop.toml [terminal] notify-finished, off by default).
    notify_finished: bool,
    /// Suggestions as you type (suggest.rs): the setting as written, None
    /// when it isn't (then on, unless the shell runs a suggestion plugin).
    suggest_setting: Option<bool>,
    suggest: suggest::Suggest,
    /// The desktop's Reduce motion: blinking text stays on.
    reduced_motion: bool,
    /// Text size for a while (app settings milestone 1): the font's size
    /// times this, from the app menu's Text size row or Ctrl+= / Ctrl+- /
    /// Ctrl+0; not kept (the lasting size is the terminal's settings').
    zoom: f32,
    /// The screen's text factor (vergence_ui::Frame::text).
    text: f32,
    /// The bar style it asks for, and the one last told the server.
    bar_style: vergence_ui::BarStyle,
    bar_style_told: Option<vergence_ui::BarStyle>,
    waker: Option<Waker>,
    /// The close question's answer (confirm.rs): close on the next wake.
    close_now: Rc<std::cell::Cell<bool>>,
    /// The close question is showing.
    asking: Rc<std::cell::Cell<bool>>,
    palette: Palette,
    /// How opaque the ground is (vergence_ui::opacity_setting): less than 1,
    /// the desktop shows through behind the text.
    opacity: f32,
    /// Frosted glass behind a see-through window (`[terminal] frosted`, on
    /// by default; frost milestone 1): what is behind is blurred, so its
    /// text is not read through the terminal's.
    frosted: bool,
    settings: Settings,
    metrics: Option<Metrics>,
    focused: bool,
    /// The window's size at the last frame, and the grid size that fits it: for the bar's layout and new tabs.
    width: f32,
    height: f32,
    fits: (usize, usize),
    /// The window's and the cells' sizes the tabs behind were last fitted to.
    fitted: (f32, f32, f32, f32),
    /// Pixels to the point on the window's monitor at the last frame (the
    /// pixel mouse mode, 1016).
    px_scale: f32,
    hover: Option<Part>,
    /// The pane whose scroll bar the pointer is over (it is drawn wide).
    bar_near: Option<u64>,
    /// The pane whose scrollbar the pointer came on, and since when.
    bar_wait: Option<(u64, std::time::Instant)>,
    /// The pane the pointer is over, if it is over one.
    over: Option<u64>,
    maximized: bool,
    bar_press: Option<Instant>,
    /// What a press on the scroll bar's track does (desktop.toml [mouse]).
    bar_click: vergence_widgets::scrollbar::Click,
    held: Option<Held>,
    /// Taps and drags, read from the fingers on the window.
    fingers: vergence_ui::touch::Reader,
    /// How far a finger has dragged that has not yet come to a whole line,
    /// and the lines not yet come to a wheel's notch.
    dragged: f32,
    dragged_lines: isize,
    /// A finger's drag that began on the bar is the pointer's, button held:
    /// where it is now.
    finger_pointer: Option<(f32, f32)>,
    /// Where the finger now dragging came down.
    drag_from: Option<(f32, f32)>,
    /// A flick going on by itself: its speed (units a second), where it
    /// began, and when it last moved the text.
    flick: Option<(f32, (f32, f32), Instant)>,
    /// The last press on the text: when, on which cell, and which in a row it was (1 to 3).
    presses: Option<(Instant, Pos, usize)>,
    /// The selection is held past the top (true) or bottom edge, at this column: the view scrolls.
    edge: Option<(bool, usize)>,
    edge_tick: Instant,
    /// Shift is down: the mouse selects even where a program has asked for it.
    shift: bool,
    /// Ctrl is down: addresses in the text under the pointer show as links.
    ctrl: bool,
    /// Keys whose press went to the program in the kitty keyboard protocol's
    /// form: their release goes too, if it asked for releases.
    kitty_down: std::collections::HashSet<u32>,
    /// Where the pointer last was over the window, and the link under it
    /// (with its pane), if there is one to show.
    pointer_at: Option<(f32, f32)>,
    link: Option<(u64, links::Link)>,
    /// The pane and screen cell a program was last told the pointer is on.
    reported_cell: Option<(u64, (usize, usize))>,
    /// What the last right click was on, when it was a thing with actions
    /// (things.rs): its lines head the menu, and a chosen one acts on it.
    target: Option<things::Target>,
    /// A change to a process that waits for its question's yes; the yes;
    /// and what the elevation prompt's thread said came of one.
    change_asked: Option<(vergence_actions::Change, vergence_actions::Proc)>,
    change_yes: Rc<std::cell::Cell<bool>>,
    change_said: Arc<std::sync::Mutex<Option<String>>>,
    /// The right-click menu, while it is open, and the line of it under the pointer.
    menu: Option<Menu>,
    menu_hover: Option<Item>,
    /// A settings file was written since it was last read.
    settings_changed: Arc<AtomicBool>,
    /// How many tabs to open with (`--tabs N`; one unless asked), and how
    /// many panes in the first (`--panes N`), for trying things out.
    open_with: usize,
    open_panes: usize,
    /// `--maximized`: the window is to fill its screen as soon as it is open.
    open_maximized: bool,
    /// `-e PROGRAM ARGS...`: what the first terminal runs instead of the
    /// shell (as xterm's); the tab closes when it ends, like a shell's. The
    /// shelf starts desktop entries that want a terminal (htop) this way.
    run: Option<Vec<String>>,
    /// How many commands the last frame's scene held.
    last_commands: usize,
    /// VTERM_FRAMES is set: frames and tab changes are written to the error output.
    measuring: bool,
    /// The number of the last frame drawn, and a tab asked for and not yet drawn
    /// (which, after which frame, when); kept only while measuring.
    frame_now: u64,
    asked: Option<(usize, u64, Instant)>,
    /// Each pane's scrollback text as last made for the meaning tree.
    scrollback_cache: meaning::ScrollbackCache,
    /// The meaning tree last given to the toolkit (sent again only when it differs).
    meaning_told: Option<vergence_ui::MeaningTree>,
    /// What the tree was last made from (meaning.rs `meaning_key`): made
    /// again only when it changes, not at every frame.
    meaning_key: Option<meaning::MeaningKey>,
    /// Agents typing in this window (agent.rs; bus v38).
    agents: agent::Agents,
    /// `--for-agent NAME`: a terminal of an agent's own, in a window of its
    /// own (its tree's root says "owner:NAME"; the server grants that agent
    /// its tab).
    for_agent: Option<String>,
}

/// How much more opaque a frosted terminal's ground is when it is not the
/// window in front (frost milestone 1): as macOS's Terminal, the one being
/// typed in is the more see-through and the others settle back.
const UNFOCUSED_MORE: f32 = 0.10;

impl Terminal {
    /// Frosted glass is on and the window is see-through.
    pub(crate) fn frosted_now(&self) -> bool {
        self.frosted && self.opacity < 1.0
    }

    /// The ground's opacity now: as set, a little more when frosted and not
    /// in front.
    pub(crate) fn ground_opacity(&self) -> f32 {
        if self.frosted_now() && !self.focused { (self.opacity + UNFOCUSED_MORE).min(1.0) } else { self.opacity }
    }
    fn new() -> Terminal {
        let program = Rc::new(RefCell::new(program::Program::default()));
        let key = program.borrow_mut().add();
        Terminal {
            program,
            key,
            present: String::new(),
            token: String::new(),
            inbox: Arc::new(Mutex::new(Vec::new())),
            primary: false,
            native: false,
            session_told: None,
            kept_for_session: false,
            start_dirs: Vec::new(),
            start_keeps: Vec::new(),
            start_sizes: Vec::new(),
            start_splits: Vec::new(),
            resized: false,
            resized_timer: false,
            start_cwd: None,
            next_cwd: None,
            wid: 0,
            moved: Vec::new(),
            ask: None,
            ask_size: None,
            moves: Rc::new(RefCell::new(Vec::new())),
            wids: Rc::new(RefCell::new(Vec::new())),
            tabs: Vec::new(),
            shown: 0,

            bar_h: BAR_H,
            own_bar: true,
            root_timer: false,
            bar_told: None,
            commands_told: None,
            zoom: 1.0,
            text: 1.0,
            prefs_open: Rc::new(std::cell::Cell::new(false)),
            cursor_shape: CursorShape::of(&config("desktop.toml")),
            blink: term_flag(&config("desktop.toml"), "blink", true),
            ask_close: term_flag(&config("desktop.toml"), "ask-close", true),
            blink_on: true,
            text_blink_on: true,
            text_blink_seen: false,
            text_blink_set: false,
            reduced_motion: reduced_motion(&config("desktop.toml")),
            bell_sound: term_flag(&config("desktop.toml"), "bell-sound", false),
            notify_finished: term_flag(&config("desktop.toml"), "notify-finished", false),
            suggest_setting: suggest_setting(&config("desktop.toml")),
            suggest: suggest::Suggest::default(),
            bar_style: vergence_ui::bar_style_setting(
                &config("desktop.toml"),
                "[terminal]",
                vergence_ui::BarStyle::Desktop,
            ),
            bar_style_told: None,

            waker: None,
            close_now: Rc::new(std::cell::Cell::new(false)),
            asking: Rc::new(std::cell::Cell::new(false)),
            target: None,
            change_asked: None,
            change_yes: Rc::new(std::cell::Cell::new(false)),
            change_said: Arc::new(std::sync::Mutex::new(None)),
            palette: palette(),
            opacity: vergence_ui::opacity_setting(&config("desktop.toml"), "[terminal]"),
            frosted: settings::term_flag(&config("desktop.toml"), "frosted", true),
            settings: Settings::load(),
            metrics: None,
            focused: false,
            width: 820.0,
            height: 520.0,
            fits: (80, 24),
            fitted: (0.0, 0.0, 0.0, 0.0),
            px_scale: 1.0,
            hover: None,
            bar_near: None,
            bar_wait: None,
            over: None,
            maximized: false,
            bar_press: None,
            bar_click: vergence_widgets::scrollbar::Click::of(&config("desktop.toml")),
            held: None,
            fingers: Default::default(),
            dragged: 0.0,
            dragged_lines: 0,
            finger_pointer: None,
            ctrl: false,
            kitty_down: std::collections::HashSet::new(),
            pointer_at: None,
            link: None,
            drag_from: None,
            flick: None,
            presses: None,
            edge: None,
            edge_tick: Instant::now(),
            shift: false,
            reported_cell: None,
            menu: None,
            menu_hover: None,
            settings_changed: Arc::new(AtomicBool::new(false)),
            open_with: 1,
            open_panes: 1,
            open_maximized: false,
            run: None,
            last_commands: 0,
            measuring: std::env::var_os("VTERM_FRAMES").is_some(),
            frame_now: 0,
            asked: None,
            scrollback_cache: Default::default(),
            meaning_told: None,
            meaning_key: None,
            agents: agent::Agents::default(),
            for_agent: None,
        }
    }
}

/// The cursor's blink: on and off this long.
const BLINK: Duration = Duration::from_millis(530);
const TIMER_BLINK: u64 = 4;
/// An agent's typing at its pace, and its mark's time (agent.rs).
pub(crate) const TIMER_AGENT: u64 = 5;
/// Blinking text (SGR 5): slower than the cursor, on and off this long;
/// never under Reduce motion.
const TEXT_BLINK: Duration = Duration::from_millis(800);
const TIMER_TEXT_BLINK: u64 = 6;
/// A scrollbar the pointer stayed on widens (pointer.rs `hover`).
const TIMER_BAR: u64 = 7;
/// How long the pointer stays on a scrollbar before it widens.
const BAR_SETTLE: Duration = vergence_widgets::scrollbar::SETTLE;

/// Text size for a while: steps of a tenth, from half to three times.
const ZOOM_STEP: f32 = 0.1;
const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 3.0;

impl App for Terminal {
    fn title(&self) -> String {
        match &self.for_agent {
            Some(name) => format!("{name}'s terminal"),
            None => "Terminal".into(),
        }
    }

    fn app_id(&self) -> String {
        "vergence-term".into()
    }

    fn own_frame(&self) -> bool {
        true
    }

    // Bar milestone 1: in a Vergence session the server draws the tabs.
    fn tabs_by_server(&self) -> bool {
        true
    }

    /// The output runs up under the frosted bar (look milestone 1); the
    /// rows start below it.
    fn under_bar(&self) -> bool {
        true
    }

    /// Small enough for a corner, never smaller than a few lines (window
    /// styles milestone 1); no largest size, so it can be maximized.
    fn style(&self) -> vergence_ui::Style {
        // Frosted while see-through (frost milestone 1): the server blurs what
        // is behind the window, its bar and body as one glass, and the ground
        // is drawn over that at its opacity.
        vergence_ui::Style { min: (320.0, 160.0), frosted: self.frosted_now(), ..Default::default() }
    }

    // Step 6: the terminal keeps its windows' tokens (program.rs).
    fn token(&self) -> String {
        if self.present.is_empty() { "new".into() } else { self.present.clone() }
    }

    fn token_given(&mut self, token: &str) {
        self.token = token.to_string();
        self.native = true;
        self.keep();
    }

    /// Several tabs, or a program running in one: ask first (confirm.rs).
    /// At a logout only a program that would end asks: the window comes back
    /// with its tabs, and a shell the user's keeper holds runs on.
    fn close_asked(&mut self, window: &mut Window) -> bool {
        if !self.ask_close {
            return true;
        }
        let question = if vergence_widgets::session::ending(self.session_told) {
            let ending: Vec<String> = self
                .tabs
                .iter()
                .flat_map(|t| t.panes.iter())
                .filter(|(_, s)| !s.pty.outlives_session())
                .filter_map(|(_, s)| s.running())
                .collect();
            confirm::at_logout(&ending)
        } else {
            let running: Vec<String> = self.tabs.iter().flat_map(Tab::running).collect();
            confirm::question(self.tabs.len(), &running)
        };
        let Some((heading, detail)) = question else { return true };
        if !self.asking.get() {
            self.asking.set(true);
            let theme = vergence_widgets::Theme::from_desktop(&config("desktop.toml"), true, "[terminal]");
            window.open_window(vergence_widgets::window(confirm::CloseDialog {
                heading,
                detail,
                close: self.close_now.clone(),
                open: self.asking.clone(),
                waker: self.waker.clone(),
                theme,
            }));
        }
        false
    }

    /// The settings files were written (bus v64): read at the next wake, as
    /// when the watching thread finds it (settings.rs), which now only rests.
    fn desktop_changed(&mut self, window: &mut Window) {
        self.settings_changed.store(true, Ordering::SeqCst);
        self.woken(window);
    }

    fn session_ending(&mut self) {
        self.session_told = Some(std::time::Instant::now());
    }

    fn closed(&mut self) {
        self.wids.borrow_mut().retain(|(_, k)| *k != self.key);
        // Closed for a logout, restart or shut down: the window is kept, to
        // come back where it was by its token, its tabs in their folders. Its
        // shells are left to the keeper, which ends them with the session or,
        // with "Keep shells running after logging out", keeps them; only
        // those it keeps are attached to again (the rest open anew there,
        // with no note that a shell ended).
        if vergence_widgets::session::ending(self.session_told) {
            self.keep();
            let staying: Vec<u64> = self
                .tabs
                .iter()
                .flat_map(|t| t.panes.iter())
                .filter(|(_, s)| s.pty.outlives_session())
                .filter_map(|(_, s)| s.pty.kept_id())
                .collect();
            self.program.borrow_mut().forget_shells(self.key, |id| staying.contains(&id));
            self.kept_for_session = true;
            for (_, s) in self.tabs.iter().flat_map(|t| t.panes.iter()) {
                s.pty.leave_to_keeper();
            }
            return;
        }
        // Closed by the user or the program (never by the server going away:
        // the toolkit doesn't call this then): its shells end now.
        for (_, s) in self.tabs.iter().flat_map(|t| t.panes.iter()) {
            s.pty.close();
        }
        self.program.borrow_mut().remove(self.key);
    }

    fn opened(&mut self, id: u32) {
        self.wid = id;
        self.wids.borrow_mut().push((id, self.key));
    }

    fn place(&self) -> vergence_ui::BarPlace {
        self.ask.clone().unwrap_or(vergence_ui::BarPlace::Anywhere)
    }

    fn opening_size(&self) -> Option<(u32, u32)> {
        self.ask_size
    }

    /// The window's tabs and terminals (meaning.rs), when they changed since
    /// last asked. Nothing is acted on yet (step 4).
    fn meaning(&mut self) -> Option<vergence_ui::MeaningTree> {
        // Made again only when what it is made from changed (no scrollback
        // copied and compared at every frame).
        let key = self.meaning_key();
        if self.meaning_key.as_ref() == Some(&key) {
            return None;
        }
        self.meaning_key = Some(key);
        let now = self.meaning_now();
        if self.meaning_told.as_ref() == Some(&now) {
            return None;
        }
        self.meaning_told = Some(now.clone());
        Some(now)
    }

    fn act(&mut self, node: u64, action: &vergence_ui::Action, window: &mut Window) -> Result<(), String> {
        self.on_act(node, action, window)
    }

    fn agent_acting(&mut self, node: u64, agent: &str, _window: &mut Window) {
        self.on_agent_acting(node, agent);
    }

    fn agent_tabs(&mut self, tabs: &[(u64, String, bool)], window: &mut Window) {
        self.on_agent_tabs(tabs, window);
    }

    fn bar(&mut self) -> Option<vergence_ui::Bar> {
        // The tab in front of a window with the keyboard has been seen: its bell mark goes.
        if self.focused
            && let Some(t) = self.tabs.get_mut(self.shown)
        {
            t.bell = false;
        }
        let tabs: Vec<(u32, String, bool, bool)> =
            self.tabs.iter().map(|t| (t.id, self.agent_title(t.id, t.label()), t.as_root(), t.bell)).collect();
        let front = self.tabs.get(self.shown).map_or(0, |t| t.id);
        // The tab in front is the page's color (look milestone 1): our ground.
        let bg = self.palette.bg;
        let page = (bg.r as u32) << 16 | (bg.g as u32) << 8 | bg.b as u32;
        if self.bar_told.as_ref().is_some_and(|(told, f, a)| *told == tabs && *f == front && *a == page) {
            return None;
        }
        let bar = vergence_ui::Bar::Tabs {
            tabs: tabs
                .iter()
                .map(|(id, title, root, bell)| vergence_ui::BarTab {
                    id: *id,
                    title: title.chars().take(200).collect(),
                    closable: true,
                    alert: *root,
                    edited: false,
                    sound: None,
                    attention: *bell,
                })
                .collect(),
            front,
            plus: true,
            accent: Some(page),
            menu: Vec::new(),
        };
        self.bar_told = Some((tabs, front, page));
        Some(bar)
    }

    /// The app menu (app settings milestone 1): Edit's Copy and Paste, File's
    /// New tab and Close tab, Tab's next and previous, and the terminal's own
    /// splitting and moving in Tab; Copy, Paste, New tab and the two splits
    /// on the first panel. A terminal: roles' Ctrl+letter keys take
    /// Shift (Ctrl+Shift+T), as its shortcuts always have.
    fn commands(&mut self) -> Option<(bool, Vec<vergence_ui::AppCommand>)> {
        self.on_commands()
    }

    fn bar_style(&mut self) -> Option<vergence_ui::BarStyle> {
        // Frosted, the bar is the window's own glass (its ground under it):
        // its title and buttons in the terminal's colors, light ink on a dark
        // scheme and dark on a light one, whatever the Title bar setting.
        let style = if self.frosted_now() {
            let bg = self.palette.bg;
            let luma = 0.2126 * bg.r as f32 + 0.7152 * bg.g as f32 + 0.0722 * bg.b as f32;
            if luma < 128.0 { vergence_ui::BarStyle::Dark } else { vergence_ui::BarStyle::Light }
        } else {
            self.bar_style
        };
        (self.bar_style_told != Some(style)).then(|| {
            self.bar_style_told = Some(style);
            style
        })
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        self.on_command(id, window)
    }

    fn tab(&mut self, event: vergence_ui::TabEvent, window: &mut Window) {
        self.on_tab(event, window)
    }

    fn background(&self) -> Color {
        let bg = self.palette.bg;
        Color::rgba(bg.r, bg.g, bg.b, (self.ground_opacity() * 255.0).round() as u8)
    }

    fn animating(&self) -> bool {
        // A selection held past the edge scrolls the view frame after frame.
        self.edge.is_some()
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        notify::set_waker(waker.clone());
        // The first window: later starts hand over to it (program.rs), and on
        // the native road windows kept from the last run are opened.
        if self.primary {
            let w = waker.clone();
            if !program::listen(self.inbox.clone(), move || w.wake()) {
                eprintln!("vergence-term: no socket for later starts; they open windows of their own");
            }
            if !self.program.borrow().restore.is_empty() {
                waker.wake();
            }
        }
        watch_settings(self.settings_changed.clone(), waker);
        // A window opened for tabs from another window starts with them, no new shell.
        if !self.moved.is_empty() {
            self.tabs = std::mem::take(&mut self.moved);
            self.open_with = 0;
        }
        let mut opened = Vec::new();
        for _ in 0..self.open_with {
            match self.start(self.fits.0, self.fits.1) {
                Some(terminal) => opened.push(terminal),
                None => std::process::exit(1),
            }
        }
        let splits = std::mem::take(&mut self.start_splits);
        self.tabs.extend(Terminal::tabs_of(opened, splits));
        // The first tab divided: side by side, then each new pane the other way.
        for n in 1..self.open_panes {
            self.split_active(if n % 2 == 1 { Axis::Side } else { Axis::Stack });
        }
        // Its tabs are there now (the first window's token came before them).
        if !self.token.is_empty() {
            self.keep();
        }
    }

    fn timer(&mut self, id: u64, window: &mut Window) {
        self.on_timer(id, window)
    }

    fn woken(&mut self, window: &mut Window) {
        // A notification of this window's was clicked: its tab, in front.
        for tab in notify::clicked(self.key) {
            if let Some(index) = self.tabs.iter().position(|t| t.id == tab) {
                self.show_tab(index, window);
            }
            window.activate();
        }
        // A command's options arrived: the popup is made again.
        if self.suggest.fresh() {
            window.redraw();
        }
        // The terminals have other sizes: kept once they settle.
        if self.resized && !self.resized_timer {
            self.resized_timer = true;
            window.wake_after(TIMER_SIZES, SIZES_AFTER);
        }
        // Blinking text was drawn: its next turn.
        if std::mem::take(&mut self.text_blink_seen) && !self.text_blink_set {
            self.text_blink_set = true;
            window.wake_after(TIMER_TEXT_BLINK, TEXT_BLINK);
        }
        // The close question answered Close.
        if self.close_now.replace(false) {
            window.close();
            return;
        }
        self.change_answered(window);
        // The superuser check, a second after this wake (output, mostly),
        // unless one is already due.
        if !self.root_timer {
            self.root_timer = true;
            window.wake_after(TIMER_ROOT, ROOT_TICK);
        }
        self.open_asked(window);
        self.take_moves(window);
        // Asked once the window has shown a frame: a request made before the
        // server has placed the window is lost to the place it remembers.
        if self.open_maximized && self.last_commands > 0 {
            self.open_maximized = false;
            self.maximized = true;
            window.set_maximized(true);
        }
        if self.settings_changed.swap(false, Ordering::SeqCst) {
            // Colors, fonts and the buttons' side as they are now; the cell's size is
            // worked out again at the next frame, and the grids follow it.
            self.palette = palette();
            self.opacity = vergence_ui::opacity_setting(&config("desktop.toml"), "[terminal]");
            self.frosted = settings::term_flag(&config("desktop.toml"), "frosted", true);
            self.bar_style =
                vergence_ui::bar_style_setting(&config("desktop.toml"), "[terminal]", vergence_ui::BarStyle::Desktop);
            let desktop = config("desktop.toml");
            self.cursor_shape = CursorShape::of(&desktop);
            (self.blink, self.ask_close) = (term_flag(&desktop, "blink", true), term_flag(&desktop, "ask-close", true));
            grid::set_scrollback(scrollback_of(&desktop));
            self.reduced_motion = reduced_motion(&desktop);
            self.bar_click = vergence_widgets::scrollbar::Click::of(&desktop);
            self.bell_sound = term_flag(&desktop, "bell-sound", false);
            self.notify_finished = term_flag(&desktop, "notify-finished", false);
            vergence_term_keeper::set_outlive(term_flag(&desktop, "keep-after-logout", false));
            self.suggest_setting = suggest_setting(&desktop);
            set_scroll_on_output(&desktop);
            if self.blink && self.focused {
                window.wake_after(TIMER_BLINK, BLINK);
            }
            self.settings = Settings::load();
            self.metrics = None;
            window.redraw();
        }
        // Each terminal's news, taken without its screen's lock; only one whose
        // title, clipboard or program's life changed is looked into.
        let shown = self.shown;
        let mut ended = false;
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let active = tab.active;
            let mut rang = false;
            for (id, session) in tab.panes.iter_mut() {
                // "Draw" is left up: the frame that draws the terminal takes it down.
                let news = session.news.fetch_and(!NEWS_STATE, Ordering::SeqCst);
                // Only the tab in front is drawn: output in the others costs no frame.
                if news & NEWS_DRAW != 0 && index == shown {
                    window.redraw();
                }
                if news & NEWS_STATE == 0 {
                    continue;
                }
                let mut s = lock(&session.screen);
                ended |= s.exited;
                // A bell: the tab is marked if it is not the one being looked at,
                // and the dock asks for attention if the window is not.
                rang |= std::mem::take(&mut s.bell);
                if let Some(text) = s.copied.take() {
                    window.copy(&text);
                }
                // Notifications: only for a tab you aren't looking at (not the
                // front tab of a focused window), at most one a terminal every
                // NOTE_EVERY (notify.rs keeps the text plain and short).
                let notes = std::mem::take(&mut s.notes);
                let finished = s.finished.take();
                drop(s);
                let seen = index == shown && self.focused;
                let quiet = session.last_note.get().is_some_and(|t| t.elapsed() < NOTE_EVERY);
                let name = if session.title.is_empty() { "Terminal".to_string() } else { session.title.clone() };
                let mut said = None;
                if let Some((title, body)) = notes.into_iter().last() {
                    // Always said to be Terminal's: what a program names it can't pass
                    // for another app or the system (security pass, Dec 2026, finding 8).
                    let what = if title.is_empty() { name.clone() } else { title };
                    said = Some((format!("Terminal: {what}"), body));
                } else if let Some((took, status)) = finished
                    && self.notify_finished
                    && took >= FINISHED_AFTER
                {
                    let how = match status {
                        Some(0) | None => "finished".to_string(),
                        Some(code) => format!("failed (status {code})"),
                    };
                    said = Some((format!("Terminal: {name}"), format!("A command {how} after {}", took_words(took))));
                }
                if let Some((summary, body)) = said
                    && !seen
                    && !quiet
                {
                    session.last_note.set(Some(Instant::now()));
                    notify::send(&summary, &body, self.key, tab.id);
                }
                let s = lock(&session.screen);
                if s.grid.title != session.title {
                    session.title = s.grid.title.clone();
                    // The bar shows every tab's title (its active pane's); the window carries the front one's.
                    window.redraw();
                    if index == shown && *id == active {
                        window.set_title(if session.title.is_empty() { "Terminal" } else { &session.title });
                    }
                }
            }
            if rang {
                if index != shown || !self.focused {
                    tab.bell = true;
                    window.redraw();
                }
                if !self.focused {
                    window.request_attention();
                }
                if self.bell_sound {
                    crate::bell_sound();
                }
            }
        }
        // Panes whose program has ended go; a tab goes with its last pane, the window with its last tab.
        if ended {
            loop {
                let gone = self.tabs.iter().enumerate().find_map(|(index, tab)| {
                    tab.panes.iter().find(|(_, s)| lock(&s.screen).exited).map(|(id, _)| (index, *id))
                });
                let Some((index, id)) = gone else { break };
                self.close_pane(index, id, window);
                if self.tabs.is_empty() {
                    return;
                }
            }
        }
    }

    fn input(&mut self, input: &Input, window: &mut Window) {
        self.on_input(input, window)
    }

    fn scene(&mut self, frame: &Frame, fonts: &mut Fonts) -> Scene {
        self.on_scene(frame, fonts)
    }
}

/// The bell's sound: a short soft tone, made here (no sound file), on a
/// thread of its own; at most one every quarter second however fast a
/// program rings (a flood of bells would otherwise queue up seconds of them).
fn bell_sound() {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_millis(250)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    let _ = std::thread::Builder::new().name("bell".into()).spawn(|| {
        let Ok(mut s) = vergence_sound::named_stream(48_000, 2, "Terminal bell") else { return };
        let _ = s.write(&bell_samples(48_000));
    });
}

/// The bell's samples, stereo at `rate`: two soft partials (E6 and its
/// fifth below) under a quick rise and a falling tail, 180 ms in all.
fn bell_samples(rate: u32) -> Vec<i16> {
    let n = (rate * 180 / 1000) as usize;
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f32 / rate as f32;
        let rise = (t / 0.004).min(1.0);
        let fall = (-t / 0.05).exp();
        let tone = (std::f32::consts::TAU * 1318.5 * t).sin() * 0.7 + (std::f32::consts::TAU * 880.0 * t).sin() * 0.3;
        let v = (tone * rise * fall * 0.22 * i16::MAX as f32) as i16;
        out.push(v);
        out.push(v);
    }
    out
}

/// The desktop's Reduce motion (`[appearance] reduced-motion`).
/// The suggestions' switch as written in `[terminal]`, if it is.
fn suggest_setting(desktop: &str) -> Option<bool> {
    vergence_ui::table_value(desktop, "[terminal]", "suggest").map(|v| v == "true")
}

fn reduced_motion(desktop: &str) -> bool {
    vergence_ui::table_value(desktop, "[appearance]", "reduced-motion").is_some_and(|v| v == "true")
}

/// Numbers for terminals (panes) and tabs, unique in the process, so a tab
/// can move from one window to another (bar milestone 1, step 7).
static NEXT_PANE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static NEXT_TAB: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// The agent a terminal is for, from "--for-agent=NAME": control characters
/// left out, at most 24 characters; None without it or with an empty name.
fn for_agent_name(args: &[String]) -> Option<String> {
    let name = args.iter().find_map(|a| a.strip_prefix("--for-agent="))?;
    let name: String = name.chars().filter(|c| !c.is_control()).take(24).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("vergence-term {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    grid::set_scrollback(scrollback_of(&config("desktop.toml")));
    set_scroll_on_output(&config("desktop.toml"));
    let mut terminal = Terminal::new();
    let mut args: Vec<String> = std::env::args().collect();
    // Everything after -e is the program and its arguments, ours or not.
    if let Some(i) = args.iter().position(|a| a == "-e") {
        let run: Vec<String> = args.split_off(i).into_iter().skip(1).collect();
        if run.is_empty() {
            eprintln!("vergence-term: -e wants a program to run");
            std::process::exit(2);
        }
        terminal.run = Some(run);
    }
    if let Some(n) =
        args.iter().position(|a| a == "--tabs").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok())
    {
        terminal.open_with = n.clamp(1, 64);
    }
    if let Some(n) =
        args.iter().position(|a| a == "--panes").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<usize>().ok())
    {
        terminal.open_panes = n.clamp(1, 16);
    }
    terminal.open_maximized = args.iter().any(|a| a == "--maximized");
    // A terminal of an agent's own (bus v38): the server starts it so; its
    // window is its own, and its process too (no other start hands over to it).
    // "--for-agent=NAME", one argument (a name can never be read as another
    // option); an empty name is no agent's.
    if let Some(name) = for_agent_name(&args) {
        terminal.for_agent = Some(name);
    }
    // One process for all the terminal's windows (program.rs), on either road
    // since bar milestone 1, step 4b: a later start asks the running one for a
    // window and is done. A terminal started to be measured keeps a process of
    // its own.
    let measured = args.iter().any(|a| a == "--tabs" || a == "--panes")
        || std::env::var_os("VTERM_FRAMES").is_some()
        || terminal.for_agent.is_some();
    let native = std::env::var_os("VERGENCE_BUS").is_some();
    // Shells held by the keeper, so they outlive a restart of the display
    // server (pty.rs): in a Vergence session, and not for
    // a terminal started to be measured.
    pty::use_keeper(native && !measured && pty::keeper_possible());
    // Shells after logging out (a setting, off by default): a keeper started
    // from now on outlives the session (vergence-term-keeper's lib.rs).
    vergence_term_keeper::set_outlive(term_flag(&config("desktop.toml"), "keep-after-logout", false));
    if !measured {
        let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        if program::hand_over(&program::OpenRequest { cwd, run: terminal.run.clone().unwrap_or_default() }) {
            return;
        }
        terminal.primary = true;
        // The windows of the last run, unless this start runs a program of its
        // own; native road only: they come back by their tokens, which another
        // desktop has no use for (and its windows, having none, write nothing).
        if native && terminal.run.is_none() {
            let mut kept = program::load();
            // Shells the keeper holds that no window here will attach to (the
            // state file lost them, or Terminal last ran without restoring):
            // a window of their own, rather than running out of sight.
            if pty::keeper_in_use() {
                let claimed: Vec<u64> = kept.iter().flat_map(|w| w.keeps.iter().map(|(_, id)| *id)).collect();
                let left = pty::unclaimed(&claimed);
                if !left.is_empty() {
                    kept.push(program::WindowState {
                        token: String::new(),
                        tabs: vec![String::new(); left.len()],
                        keeps: left.into_iter().enumerate().collect(),
                        ..Default::default()
                    });
                }
            }
            if !kept.is_empty() {
                let first = kept.remove(0);
                terminal.open_with = first.tabs.len().max(1);
                terminal.start_keeps = (0..first.tabs.len()).map(|i| first.keep_of(i)).collect();
                terminal.start_sizes = (0..first.tabs.len()).map(|i| first.size_of(i)).collect();
                terminal.start_splits = first.splits;
                terminal.present = first.token;
                terminal.start_dirs = first.tabs;
                terminal.program.borrow_mut().restore = kept;
            }
        }
    }
    match vergence_ui::run(&mut terminal, (820, 520)) {
        // The display server went away (a restart): the shells stay with the
        // keeper for the terminal that comes back.
        Err(e) => {
            pty::leaving();
            eprintln!("vergence-term: {e}");
            std::process::exit(1);
        }
        // The last window closed: its shells are ended before we go.
        Ok(()) => {
            drop(terminal);
            pty::finish_hang_ups();
        }
    }
}

#[cfg(test)]
mod tests;
