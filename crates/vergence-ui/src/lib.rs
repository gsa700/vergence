//! A window and its input: the toolkit's lowest layer, which opens a window, draws a scene into
//! it and delivers input.
//!
//! Whitepaper §6.10; toolkit milestone 1, step 2. Used by vergence-widgets (the widgets are
//! built on it) and so by every Vergence app; the terminal also uses it directly. Uses
//! vergence-scene, vergence-render and vergence-text (drawing), vergence-protocol (the native
//! road), vergence-bar and vergence-look (its own bar where the server draws none).
//!
//! A program says what its window looks like at a size ([`App::scene`]) and what it does with
//! input ([`App::input`]); this crate asks the server for the window, learns its size and the
//! exact scale of the monitor it is on, draws the scene at that scale and hands the server the
//! pixels, once for each frame the server asks for and only when something changed.
//!
//! **Input arrives in order and at the place it happened.** Every pointer and key event is given
//! to the program as it is read, a button press with the position the pointer had at that press,
//! never at a later one, and none waits for a frame to be drawn. A program that wants a new
//! picture says so ([`Window::redraw`]); however many events ask, one frame is drawn.
//!
//! **Frames are drawn on the GPU** where there is one and the server takes its buffers
//! (linux-dmabuf): the scene is drawn into memory on the card and the server shows that memory
//! as it is. Otherwise, and for any frame the GPU renderer cannot draw yet, the CPU renderer
//! draws into memory shared with the server (`wl_shm`). `VERGENCE_RENDER=cpu` in the environment
//! keeps to the CPU. Widgets are vergence-widgets', on top of this.
//!
//! **The clipboard** is text for now. [`Window::copy`] puts text on it; the text is written to
//! whoever asks on a thread of its own, so a slow reader never holds the window up.
//! [`Window::paste`] asks for what is there; it arrives as [`Input::Paste`] when the other
//! program has written it, read in pieces between other events, with a limit on its size and on
//! the wait.
//!
//! Sizes and positions a program sees are in reference units (whitepaper Contract 1). It is
//! never told to scale anything: the same scene is drawn sharper on a denser monitor, and drawn
//! again when the window moves to another.
//!
//! **One road**: the window opens on the project's own protocol (native.rs), in a Vergence
//! session found by `VERGENCE_BUS`. Our programs never speak Wayland: outside a session, or
//! when the server will not open the window, [`run`] says why and the program ends.
//!
//! Start reading: [`App`] and [`run`], then [`Window`] and [`Input`], then native.rs.

/// The bar, in its own crate since bar milestone 1 so the server draws the same one.
pub use vergence_bar as bar;
pub mod barrow;
mod framelog;
pub mod keyboard;
mod native;
mod seen;
mod times;
pub use seen::Seen;
pub mod touch;
pub mod watch;

use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use vergence_scene::{Color, Scene};
use vergence_text::Fonts;

pub use keyboard::{Modifiers, sym};
/// Where a window asks to be (Contract 2): the server decides. Asked for by
/// [`App::place`] when the window opens and [`Window::ask_place`] later; the
/// native road only (Wayland lets no client place its window).
pub use vergence_protocol::window::Place;

/// One widget of a window's meaning (Contract 3), for the server: its stable
/// id and its nearest ancestor's with a meaning (0: the window), what it is,
/// its name, its value (never a secret's), its states, and its bounds in the
/// window in reference units.
#[derive(Debug, Clone, PartialEq)]
pub struct MeaningNode {
    pub id: u64,
    pub parent: u64,
    pub role: String,
    pub name: String,
    pub value: Option<String>,
    pub states: Vec<String>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// What it offers to choose from, by name (a choice's items).
    pub items: Vec<String>,
}

/// A window's whole meaning: its widgets, the focused one's id (0: none) and
/// the text caret, if a field has one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MeaningTree {
    pub focus: u64,
    pub caret: Option<(f32, f32, f32, f32)>,
    pub nodes: Vec<MeaningNode>,
}

/// The largest keymap accepted from the server.
const MAX_KEYMAP: usize = 4 << 20;
/// The most text taken from the clipboard, and how long a paste may take to
/// begin, or to go on once it has.
const MAX_PASTE: usize = 16 << 20;
const PASTE_TIMEOUT: Duration = Duration::from_secs(5);
/// The most kinds of data remembered for one offer, and the longest name of one.
const MAX_KINDS: usize = 64;
const MAX_KIND_NAME: usize = 256;
/// The kinds of text put on the clipboard and looked for on it, best first.
/// Selection writes on their way (send_selection).
static SENDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The most at once: a paster that never reads holds one each.
const MAX_SENDING: usize = 4;

/// Writes what we copied or selected to someone pasting it, on a thread of
/// its own (the reader may be slow, or never read). At most MAX_SENDING at
/// once (security pass, Dec 2026, finding 6): past that the pipe is closed
/// unwritten, and that paste gets nothing.
pub(crate) fn send_selection(text: Arc<str>, pipe: std::os::fd::OwnedFd) {
    use std::sync::atomic::Ordering;
    if SENDING.fetch_add(1, Ordering::SeqCst) >= MAX_SENDING {
        SENDING.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    let spawned = std::thread::Builder::new().name("selection".into()).spawn(move || {
        let _ = std::fs::File::from(pipe).write_all(text.as_bytes());
        SENDING.fetch_sub(1, Ordering::SeqCst);
    });
    if spawned.is_err() {
        SENDING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The kinds of plain text a clipboard may hold, the best first.
pub const TEXT_KINDS: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];

/// What a frame is being drawn for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// The window's size, in reference units.
    pub width: f32,
    pub height: f32,
    /// Pixels to the reference unit on the monitor the window is on. For
    /// information only: a scene is the same at every scale.
    pub scale: f32,
    /// Seconds since the window opened, for things that move.
    pub time: f64,
    /// How many frames have been shown before this one.
    pub number: u64,
    /// What drew the frame before this one: "GPU", "CPU", or "" for the first.
    pub drawn_by: &'static str,
    /// The server draws the bar this window would draw ([`App::own_frame`],
    /// on the native road, with its tabs if [`App::tabs_by_server`]): the
    /// scene leaves it out and starts at the top.
    pub bar_by_server: bool,
    /// The strip at the top of the scene that lies under the server's bar,
    /// for a window that draws under it ([`App::under_bar`]; 0 otherwise):
    /// `height` includes it, the content goes below it, and nothing there
    /// takes input (the bar's presses are the server's). Input positions are
    /// in the scene's own points, the strip included.
    pub top: f32,
    /// The wallpaper's color behind the window, for a little of it in its
    /// grounds (window styles milestone 1: the server sends it in dark style
    /// only); None: no tint.
    pub tint: Option<Color>,
    /// The wallpaper's color behind the window in either style, for a
    /// program that colors something of its own with it (bus v63); None:
    /// not told (an older server, or the tint's switch off).
    pub wallpaper: Option<Color>,
    /// Text on this screen is drawn this much larger than its sizes say
    /// (the server's text factor, bus v21): sizes are
    /// as on a screen at its calculated scale, so they look the same on
    /// every screen. `vergence_look::text_size` applies it.
    pub text: f32,
    /// The server draws what the desktop draws for every window (its bar,
    /// its right-click menus): always so for a window [`run`] opened; false
    /// only in a frame made by hand (tests, a picture drawn offscreen), where
    /// the program draws them itself.
    pub native: bool,
}

/// One bar row, built up ([`barrow`]).
pub use barrow::BarRow;
/// What the bar's description is made of ([`App::bar`]): the native
/// protocol's own types.
pub use vergence_protocol::window::{
    Bar, BarButton, BarIcon, BarWord, BrandLook, DROP_COPY, DROP_MOVE, DROP_NONE, GesturePhase,
    MenuEntry as BarMenuEntry, Middle as BarMiddle, Place as BarPlace, Tab as BarTab,
};

/// What the user did with the tabs the server drew ([`App::tab`]); each
/// tab named by the id the program gave it in [`App::bar`].
#[derive(Debug, Clone, PartialEq)]
pub enum TabEvent {
    Chosen(u32),
    Close(u32),
    CloseOthers(u32),
    /// The speaker on a tab playing sound was clicked: mute it, or unmute.
    Mute(u32),
    /// The + was pressed.
    New,
    /// Dragged to another place in the row (counted with it taken out first).
    Moved {
        tab: u32,
        to: u32,
    },
    /// Dragged out of the window, or "Move to a new window": a window for it, there.
    Out {
        tab: u32,
        place: BarPlace,
    },
    /// Dropped on another window of this program, at `to`.
    Join {
        tab: u32,
        into: u32,
        to: u32,
    },
    /// One of the program's own tab-menu entries.
    Menu {
        tab: u32,
        entry: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    /// Another button, by its Linux input code.
    Other(u32),
}

/// Something the user did. Positions are in the window, in reference units.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    PointerMoved {
        x: f32,
        y: f32,
    },
    /// The pointer left the window.
    PointerLeft,
    /// A button went down or up, at the place the pointer was then.
    Button {
        button: Button,
        pressed: bool,
        x: f32,
        y: f32,
        modifiers: Modifiers,
    },
    /// The wheel or a touchpad: positive `dy` scrolls down, positive `dx` right.
    /// `wheel`: a mouse's wheel, which comes in notches; a touchpad's
    /// scrolling follows the fingers, and is never to be smoothed.
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        wheel: bool,
    },
    /// A key: its symbol ([`sym`], or a character's code), the text it
    /// types if it types any, and whether this is a held key repeating.
    /// `composing`: the key went into a dead-key or compose sequence that is
    /// not finished; it types nothing and should not be taken as a command.
    /// `code`: the physical key, as Linux's input code (evdev), whatever the
    /// layout (Vergence Remote sends it so the host applies its own layout).
    Key {
        sym: u32,
        code: u32,
        text: Option<String>,
        pressed: bool,
        repeat: bool,
        composing: bool,
        modifiers: Modifiers,
    },
    /// A finger on the window ([`touch`]): `id` tells it from the others
    /// while it is down. Where it lifted is where it last was.
    Touch {
        id: i32,
        phase: touch::Phase,
        x: f32,
        y: f32,
    },
    /// The Hand key held with the pointer over the window, or no longer (bus
    /// v74): while it is, a drag moves what the window shows.
    Hand {
        held: bool,
    },
    /// A trackpad's pinch (bus v69, gestures milestone 1), told to the window
    /// the pointer was on when it began, till it ends. `x`, `y`: its center,
    /// the pointer's place at the start moved as the fingers' middle slides;
    /// `scale`: the fingers' spread against the start (1 at the start, 2
    /// twice as far apart); `turn`: this step's turn, in degrees clockwise.
    /// A program zooms about the center by the scale's change from the last
    /// step. Nothing takes it unless a program does ([`Program`]'s input).
    Pinch {
        x: f32,
        y: f32,
        scale: f32,
        turn: f32,
        phase: GesturePhase,
    },
    /// The window gained or lost the keyboard.
    Focus(bool),
    /// The clipboard's text, asked for with [`Window::paste`].
    Paste(String),
}

/// A choice of light or dark as an app's table holds it (app settings
/// milestone 1): absent or "default" is the desktop's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Desktop,
    Dark,
    Light,
}

/// A value of desktop.toml's text: `key` in table `section` (as
/// "`[terminal]`"), quotes and a trailing comment taken off.
pub fn table_value(text: &str, section: &str, key: &str) -> Option<String> {
    // A table's line and a value are read as vergence-config reads them: the line may be
    // spaced or carry a comment, a string may hold a quote.
    let mut within = false;
    let mut found = None;
    for line in text.lines().map(str::trim) {
        if vergence_config::header(line).is_some() {
            within = vergence_config::header_is(line, section);
            continue;
        }
        if !within || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if k.trim() == key {
            found = Some(vergence_config::value(v));
        }
    }
    found
}

/// The desktop's fonts (text milestone 1, step 5): the interface's and the
/// monospace one's family and size, from settings.toml's "Gtk/FontName" and
/// "Gtk/MonospaceFontName" ("Inter Variable 9.75"). The number is **points
/// at 96 to the inch**, as GTK reads it, so our apps and GTK apps agree
/// (text milestone 1); a size here
/// is points * 96 / 72 in reference units: 9.75 is 13, 12 is 16.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopFonts {
    pub family: String,
    pub size: f32,
    pub mono: String,
    pub mono_size: f32,
}

/// What a setup with no font settings shows: 13 for the interface, 16
/// (JetBrains Mono 12) for monospace, the server's defaults.
pub const DEFAULT_TEXT: f32 = 13.0;
pub const DEFAULT_MONO_TEXT: f32 = 16.0;

/// A font name's family and its size in reference units (points * 96/72);
/// no number or a size out of reason: `units` for the size.
pub fn font_name(value: &str, family: &str, units: f32) -> (String, f32) {
    let value = value.trim();
    match value.rsplit_once(' ') {
        Some((name, size)) if size.parse::<f32>().is_ok_and(|s| (4.0..=96.0).contains(&s)) => {
            (name.trim().to_string(), size.parse::<f32>().unwrap_or(0.0) * 96.0 / 72.0)
        }
        _ if !value.is_empty() => (value.to_string(), units),
        _ => (family.to_string(), units),
    }
}

impl DesktopFonts {
    /// From settings.toml's text.
    pub fn from_text(text: &str) -> DesktopFonts {
        let value = |key: &str| {
            text.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim().trim_matches('"') == key).then(|| v.trim().trim_matches('"').to_string())
            })
        };
        let (family, size) = font_name(&value("Gtk/FontName").unwrap_or_default(), "sans-serif", DEFAULT_TEXT);
        let (mono, mono_size) =
            font_name(&value("Gtk/MonospaceFontName").unwrap_or_default(), "monospace", DEFAULT_MONO_TEXT);
        DesktopFonts { family, size, mono, mono_size }
    }

    /// The desktop's, read again only when settings.toml has changed.
    pub fn current() -> DesktopFonts {
        use std::sync::Mutex;
        static KEPT: Mutex<Option<(Option<std::time::SystemTime>, DesktopFonts)>> = Mutex::new(None);
        let path = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
            .map(|b| b.join("vergence/settings.toml"));
        let stamp = path.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, fonts)) = kept.as_ref()
            && *at == stamp
        {
            return fonts.clone();
        }
        let fonts = DesktopFonts::from_text(&path.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default());
        *kept = Some((stamp, fonts.clone()));
        fonts
    }
}

/// The app's own light or dark for `key` ("style" for its content,
/// "bar-style" for its window bar) in its table.
pub fn app_pick(text: &str, section: &str, key: &str) -> Pick {
    match table_value(text, section, key).as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("dark") => Pick::Dark,
        Some("light") => Pick::Light,
        _ => Pick::Desktop,
    }
}

/// The desktop's Style (`[appearance] color-scheme`): Some(true) light,
/// Some(false) dark, None "App default" (each app its own).
pub fn desktop_pick(text: &str) -> Option<bool> {
    match table_value(text, "[appearance]", "color-scheme").as_deref() {
        Some("light") => Some(true),
        Some("dark") => Some(false),
        _ => None,
    }
}

/// Whether an app's content is light (app settings milestone 1). The
/// desktop's Style is the master switch (app settings milestone 1): Dark or Light
/// forces every app; under "App default" each app is as it wants, its own
/// `style` if it chose one, else its built-in look.
pub fn content_light(text: &str, section: &str, builtin_light: bool) -> bool {
    if let Some(forced) = desktop_pick(text) {
        return forced;
    }
    match app_pick(text, section, "style") {
        Pick::Light => true,
        Pick::Dark => false,
        Pick::Desktop => builtin_light,
    }
}

/// The bar style an app asks the server for: the desktop's while the
/// desktop's Style forces Dark or Light; under "App default" its own
/// `bar-style` if it chose one, else its built-in one (the settings app's
/// light bar).
pub fn bar_style_setting(text: &str, section: &str, builtin: BarStyle) -> BarStyle {
    if desktop_pick(text).is_some() {
        return BarStyle::Desktop;
    }
    match app_pick(text, section, "bar-style") {
        Pick::Light => BarStyle::Light,
        Pick::Dark => BarStyle::Dark,
        Pick::Desktop => builtin,
    }
}

/// How opaque a program's window ground is to be, from desktop.toml's text:
/// `opacity` in the program's own table (`section`, as "`[terminal]`") if it
/// is there, else `window-opacity` under `[appearance]`, the desktop's word
/// for every program of ours, else 1. From 0.3 (less could not be read
/// on) to 1 (nothing shows through). A program gives its
/// [`App::background`] that much alpha and draws its ground no other way;
/// what it draws on top (text, its bar) stays as it is.
pub fn opacity_setting(text: &str, section: &str) -> f32 {
    let (mut own, mut desktop) = (None, None);
    let mut within = "";
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            within = line;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.split('#').next().unwrap_or("").trim().parse::<f32>().ok().filter(|v| v.is_finite());
        match key.trim() {
            "opacity" if within == section => own = value.or(own),
            "window-opacity" if within == "[appearance]" => desktop = value.or(desktop),
            _ => {}
        }
    }
    own.or(desktop).unwrap_or(1.0).clamp(0.3, 1.0)
}

/// The pointer's shape over the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    Default,
    /// A hand, over something that can be pressed.
    Pointer,
    Text,
    Move,
    /// An open hand: something can be moved by dragging it.
    Grab,
    /// A closed hand: it is being moved.
    Grabbing,
    /// Resizing from these edges ([`Edges`]).
    Resize(Edges),
    /// ↔ between two columns, pulled to change a column's width.
    ColResize,
    /// A new part of something is about to be marked out (a crop): the
    /// toolkit's part chooser gives it, never an app.
    Crosshair,
    /// No pointer: the window shows one of its own, or none is wanted.
    Hidden,
    /// Any other, by the cursor-shape protocol's number: another computer's
    /// pointer, say. One that is not in it is the arrow.
    Shape(u16),
}

/// Sides of the window, for resizing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Edges {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl Cursor {
    fn wire(self) -> u16 {
        use vergence_protocol::window::shape;
        match self {
            Cursor::Default => shape::DEFAULT,
            Cursor::Pointer => shape::POINTER,
            Cursor::Text => shape::TEXT,
            Cursor::Move => shape::MOVE,
            Cursor::Grab => shape::GRAB,
            Cursor::Grabbing => shape::GRABBING,
            Cursor::ColResize => shape::COL_RESIZE,
            Cursor::Crosshair => shape::CROSSHAIR,
            Cursor::Hidden => shape::NONE,
            Cursor::Shape(n) => n,
            Cursor::Resize(e) => match (e.top, e.bottom, e.left, e.right) {
                (true, _, true, _) => shape::NW_RESIZE,
                (true, _, _, true) => shape::NE_RESIZE,
                (_, true, true, _) => shape::SW_RESIZE,
                (_, true, _, true) => shape::SE_RESIZE,
                (true, ..) => shape::N_RESIZE,
                (_, true, ..) => shape::S_RESIZE,
                (_, _, true, _) => shape::W_RESIZE,
                (_, _, _, true) => shape::E_RESIZE,
                _ => shape::DEFAULT,
            },
        }
    }
}

enum Command {
    Redraw,
    Close,
    Cursor(Cursor),
    Title(String),
    Maximize(bool),
    Minimize,
    Copy(String),
    CopyWith(String, Vec<String>, Giver),
    CopySecret(String),
    Paste,
    Offer(Vec<String>),
    PasteAs(String),
    Select(String),
    PastePrimary,
    Timer(u64, Option<Instant>),
    Place(Place),
    /// Another window of the same program (bar milestone 1, step 4).
    Open(Box<dyn App>),
    /// A size the window would like (the server decides).
    Size(u32, u32),
    /// Start dragging (the native road; files milestone 1, step 8).
    Drag(String, Vec<(String, Vec<u8>)>),
    /// Forward with the keyboard, if the server agrees.
    Activate,
    Attention,
    /// The server's capture bar for this window (bus v55).
    CaptureBar,
    /// The server's menu with the window's commands, at this point in it.
    ContextMenu(f32, f32),
    /// The desktop's bare ground was clicked (bus v23).
    GroundClicked,
    Menu(f32, f32, Vec<MenuLine>),
    /// The person stopped an agent at this scope node (bus v38).
    RevokeAgent(u64, String),
    CaptureKeys(bool),
    Fullscreen(bool),
    /// Keep the screens on or the machine awake (bus v71).
    Hold(Hold, String),
}

/// Writes a copy as the kind asked for to the pipe ([`Window::copy_with`]):
/// on a thread, as the reader may be slow.
pub type Giver = Arc<dyn Fn(&str, std::os::fd::OwnedFd) + Send + Sync>;

/// What a window keeps from going idle while it plays ([`Window::hold`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Hold {
    /// Nothing: the idle clock counts input only.
    #[default]
    None,
    /// The machine awake (sound playing); the screens may still go off and lock.
    Machine,
    /// The screens on and unlocked, and the machine awake (a video playing
    /// where it can be seen).
    Screens,
}
/// Whether the server tells this program when the settings files are written
/// ([`App::desktop_changed`], bus v64): true once the native road is taken
/// with a server that does. False with an older server, where a program that follows the settings looks at them itself.
pub fn desktop_told() -> bool {
    DESKTOP_TOLD.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) static DESKTOP_TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the server leaves a window's bar out when its row says hidden
/// ([`BarRow::hidden`], bus v66): true once the native road is taken with a
/// server that does. A program that lays its window out differently when
/// its bar can go (a video run up under it) asks this first: with an older
/// server the bar stays, over whatever was put under it.
pub fn bar_hides() -> bool {
    BAR_HIDES.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) static BAR_HIDES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this session's server draws a toolbar's tools in a bar row
/// ([`BarRow::tool`], bus v67): true once the native road is taken with a
/// server that does. A program that moves its tools into its bar asks this
/// first: an older server draws the row without them, so the program keeps
/// them in its window there.
pub fn bar_tools() -> bool {
    BAR_TOOLS.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) static BAR_TOOLS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What a program may ask of its window while it handles input.
#[derive(Default)]
pub struct Window {
    commands: Vec<Command>,
    from: Option<(f32, f32, f32, f32)>,
}

impl Window {
    /// The button whose press the program is handling, where it is in the
    /// window (x, y, width, height), when a button's press it is: a menu it
    /// opens hangs from its edge, wherever on it the press was.
    pub fn from(&self) -> Option<(f32, f32, f32, f32)> {
        self.from
    }

    /// Where the button whose press is handled next is (the runner's).
    pub fn set_from(&mut self, from: Option<(f32, f32, f32, f32)>) {
        self.from = from;
    }

    /// The person stopped `agent` in the scope `node` (a terminal's tab; bus
    /// v38): the server ends its grant there now. The native road only.
    pub fn revoke_agent(&mut self, node: u64, agent: &str) {
        self.commands.push(Command::RevokeAgent(node, agent.to_string()));
    }

    /// Every key to this window while it has the keyboard, the server's own
    /// shortcuts included, or no longer (bus v40: Vergence Remote's viewer).
    /// [`App::keys_captured`] hears the answer, and hears `false` when the
    /// person gives the keyboard back (Ctrl+Alt). The native road only.
    pub fn capture_keys(&mut self, on: bool) {
        self.commands.push(Command::CaptureKeys(on));
    }

    /// Keeps the screens on, or only the machine awake, while this window
    /// plays something watched or listened to without touching anything;
    /// `Hold::None` lets go. `why` in words ("playing a video") for Settings >
    /// Energy. Sent only when it changes; it ends with the window. The native
    /// road with a server that has holds (bus v71) only: elsewhere nothing.
    pub fn hold(&mut self, hold: Hold, why: &str) {
        self.commands.push(Command::Hold(hold, why.to_string()));
    }

    /// The picture has changed: draw a frame.
    pub fn redraw(&mut self) {
        self.commands.push(Command::Redraw);
    }

    pub fn close(&mut self) {
        self.commands.push(Command::Close);
    }

    /// Asks for the window to be this size, in points; the server decides
    /// (within its limits and its screen). Only where the server draws the
    /// bar; elsewhere nothing happens.
    pub fn request_size(&mut self, width: u32, height: u32) {
        self.commands.push(Command::Size(width, height));
    }

    /// Starts dragging, while the pointer's button is held (a row pulled
    /// away): each kind with its data, and the words the ghost shows. On the
    /// native road; elsewhere nothing happens yet.
    pub fn start_drag(&mut self, label: &str, items: Vec<(String, Vec<u8>)>) {
        self.commands.push(Command::Drag(label.to_string(), items));
    }

    /// Asks to come forward with the keyboard: the program was just handed
    /// something to show (a file another start passed on). The server grants
    /// it only for a start the person just made, or while the program has the
    /// keyboard anyway: no stealing focus.
    pub fn activate(&mut self) {
        self.commands.push(Command::Activate);
    }

    /// Something in the window wants the person (a terminal's bell): the
    /// dock asks for attention for it until it has the keyboard. Nothing
    /// comes forward. The native road only.
    pub fn request_attention(&mut self) {
        self.commands.push(Command::Attention);
    }

    /// Take Screenshot: the server's capture bar opens (Super+Shift+5's),
    /// Window chosen and this window the one Capture takes; the person may
    /// pick another mode there. The native road only.
    pub fn capture_bar(&mut self) {
        self.commands.push(Command::CaptureBar);
    }

    /// Asks the server to open its menu here (window points) with the
    /// window's commands: a right click answered in the desktop's menu style.
    /// The commands are sent first if they changed. The native road only.
    pub fn context_menu(&mut self, x: f32, y: f32) {
        self.commands.push(Command::ContextMenu(x, y));
    }

    /// Tells the server the desktop's bare ground was clicked (bus v23):
    /// the windows move aside, or come back. Heard only from a window of
    /// the Desktop kind. The native road only.
    pub fn ground_clicked(&mut self) {
        self.commands.push(Command::GroundClicked);
    }

    /// Asks the server to open the window's own right-click menu here
    /// (window points) with these lines (bus v20): a file's menu, the
    /// ground's. A chosen line arrives as the app's command with its id.
    /// The native road only; elsewhere nothing opens yet.
    /// Lines the server would refuse (and end the connection over) are made
    /// to fit first: long words cut, too many lines left out.
    pub fn menu(&mut self, x: f32, y: f32, lines: Vec<MenuLine>) {
        self.commands.push(Command::Menu(x, y, vergence_protocol::window::fit_menu(lines)));
    }

    pub fn set_cursor(&mut self, cursor: Cursor) {
        self.commands.push(Command::Cursor(cursor));
    }

    pub fn set_title(&mut self, title: &str) {
        self.commands.push(Command::Title(title.to_string()));
    }

    pub fn set_maximized(&mut self, maximized: bool) {
        self.commands.push(Command::Maximize(maximized));
    }

    pub fn minimize(&mut self) {
        self.commands.push(Command::Minimize);
    }

    /// The whole screen, with no bar and no dock, or back to the window's
    /// place (bus v41; xdg_toplevel's under other desktops).
    pub fn set_fullscreen(&mut self, on: bool) {
        self.commands.push(Command::Fullscreen(on));
    }

    /// Puts text on the clipboard, in answer to the key or button just pressed.
    pub fn copy(&mut self, text: &str) {
        self.commands.push(Command::Copy(text.to_string()));
    }

    /// [`Window::copy`], and the same thing in other kinds, which `give` writes
    /// when one is asked for. They outlive the window, as the text does.
    pub fn copy_with(&mut self, text: &str, kinds: Vec<String>, give: Giver) {
        self.commands.push(Command::CopyWith(text.to_string(), kinds, give));
    }

    /// [`Window::copy`] of a secret (a password): the server names it to no
    /// remote viewer and lets go of it after a minute, or when the session
    /// locks. [`App::clipboard`] hears what is there:
    /// [`vergence_protocol::window::COPY_SECRET`] is among the kinds while a
    /// secret is. Not copied at all with a server older than bus v81.
    pub fn copy_secret(&mut self, text: &str) {
        self.commands.push(Command::CopySecret(text.to_string()));
    }

    /// Asks for the clipboard's text; it arrives as [`Input::Paste`], if
    /// there is any.
    pub fn paste(&mut self) {
        self.commands.push(Command::Paste);
    }

    /// Puts data of these kinds on the clipboard, for a program with more than
    /// text to share: [`App::clipboard_wanted`] is called when someone pastes
    /// it. Only while the window has the keyboard. No kinds: what was offered
    /// so is there no more.
    pub fn offer(&mut self, kinds: Vec<String>) {
        self.commands.push(Command::Offer(kinds));
    }

    /// Asks for the clipboard's data in one of the kinds on it
    /// ([`App::clipboard`]); it comes to [`App::clipboard_data`].
    pub fn paste_as(&mut self, kind: &str) {
        self.commands.push(Command::PasteAs(kind.to_string()));
    }

    /// The text the user just selected (with the mouse, or Shift and the
    /// arrows) becomes the primary selection, which a middle click pastes
    /// anywhere: in a Vergence session across every program (bus v61),
    /// elsewhere within this one. Empty: what this window selected is
    /// selected no more.
    pub fn select(&mut self, text: &str) {
        self.commands.push(Command::Select(text.to_string()));
    }

    /// Asks for the primary selection's text (a middle click); it arrives as
    /// [`Input::Paste`], if there is any.
    pub fn paste_primary(&mut self) {
        self.commands.push(Command::PastePrimary);
    }

    /// Asks for [`App::timer`] to be called with `id` at `at` (at once if
    /// that has passed). Asking again for the same `id` moves the time;
    /// each request is answered once.
    pub fn wake_at(&mut self, id: u64, at: Instant) {
        self.commands.push(Command::Timer(id, Some(at)));
    }

    /// [`Window::wake_at`] `after` from now.
    pub fn wake_after(&mut self, id: u64, after: Duration) {
        self.wake_at(id, Instant::now() + after);
    }

    /// Forgets the timer `id`, if it has not gone off.
    pub fn cancel_timer(&mut self, id: u64) {
        self.commands.push(Command::Timer(id, None));
    }

    /// Asks to be somewhere else (Contract 2); the server decides. Native
    /// road only.
    pub fn ask_place(&mut self, place: Place) {
        self.commands.push(Command::Place(place));
    }

    /// Opens another window of this program, run by `app` (a tab torn off,
    /// a second terminal window). The windows of a program share its
    /// keyboard, clipboard and waker; the program ends when the last one
    /// closes.
    pub fn open_window(&mut self, app: Box<dyn App>) {
        self.commands.push(Command::Open(app));
    }
}

/// The most timers a window keeps at once; asking for more drops the
/// latest-due.
const MAX_TIMERS: usize = 256;

/// A way for another thread to get the window's attention: [`App::woken`]
/// is then called on the window's thread. However many times it is used
/// before that happens, the program is woken once.
#[derive(Clone)]
pub struct Waker {
    pipe: Arc<std::fs::File>,
    pending: Arc<AtomicBool>,
}

impl Waker {
    pub fn wake(&self) {
        if !self.pending.swap(true, Ordering::SeqCst) {
            let _ = (&*self.pipe).write(&[1]);
        }
    }
}

/// An app menu's commands and their roles (app settings milestone 1), and
/// the bar style an app asks for.
pub use vergence_protocol::commands::{Command as AppCommand, Role};
/// What an agent asks of a widget by its meaning node (Contract 3, bus v24).
pub use vergence_protocol::window::Action;
pub use vergence_protocol::window::BarStyle;
pub use vergence_protocol::window::MenuLine;

/// A region of a window another program fills (bus v49: a web view, filled
/// by vergence-web): where it is in the scene's points (the picture's), or gone. A region of
/// no size is hidden. The native road only.
#[derive(Debug, Clone, PartialEq)]
pub enum Embed {
    Set {
        region: u32,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    Remove(u32),
    /// The window's keyboard to this region (bus v51), or back to the window
    /// itself (0).
    Focus(u32),
    /// The parts of the picture standing over its regions, x, y, width and
    /// height (bus v52): the pointer there is the window's.
    Cover(Vec<[f32; 4]>),
}
/// A program with one window.
/// A window's kind, for [`Style`].
pub use vergence_protocol::window::WinKind;

/// What kind of window an app's is, and its size limits in points (0: none):
/// told to the server on the native road (window styles milestone 1).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Style {
    pub kind: vergence_protocol::window::WinKind,
    pub modal: bool,
    pub min: (f64, f64),
    pub max: (f64, f64),
    /// A window another window opened that is not that window's (a
    /// Properties window, files milestone 2): opened with no parent, so it
    /// goes nowhere with its opener. A dialog so opened is a lone one to the
    /// server: a window of its own with the slim close-only bar, no app button.
    pub alone: bool,
    /// No ground of its own (bus v36; preview milestone 1, step 6b): on the
    /// native road the server frosts what is behind the window under its
    /// whole body, joined with its bar, as macOS's Quick Look window; the
    /// window paints only what stands on the frost (an inset card).
    pub frosted: bool,
    /// The top this many points of the picture are glass (bus v50, web
    /// milestone 2: a browser's tabs and toolbar over its page): the server
    /// frosts whatever shows there, the window's regions included, and draws
    /// the regions behind the picture; the window keeps no ground of its own
    /// on the native road, so its regions show where it draws nothing. For
    /// a window drawing under its bar; 0: none.
    pub glass: f64,
    /// The window shows secrets (bus v81): a plain ground stands in its place
    /// in screenshots, recordings and small pictures of windows, and agents
    /// cannot read it. With an older server the window does not open: its
    /// program names that version with [`App::bus_needs`], to say why.
    pub private: bool,
}

pub trait App {
    fn title(&self) -> String;

    /// The program's name to the desktop (window memory, the shelf).
    fn app_id(&self) -> String;

    /// The oldest bus version the program can work with (app packages
    /// milestone 1's one number: its package needs a core at least this new).
    /// Raise it only for a message the program can't do without; one used
    /// where [`vergence_protocol::Client::speaks`] says so needs no more.
    fn bus_needs(&self) -> u32 {
        vergence_protocol::bus::OLDEST_SERVER
    }

    /// True if the window draws its own bar; false asks the server for one.
    /// On the native road the server draws every bar: the window is told so
    /// by [`Frame::bar_by_server`] and leaves its own out.
    fn own_frame(&self) -> bool {
        false
    }

    /// What is behind the scene. Not opaque: the desktop shows through.
    fn background(&self) -> Color {
        Color::rgb(0, 0, 0)
    }

    /// The window's picture for this frame.
    fn scene(&mut self, frame: &Frame, fonts: &mut Fonts) -> Scene;

    /// Something the user did.
    fn input(&mut self, _input: &Input, _window: &mut Window) {}

    /// What is on the clipboard changed: the kinds of data on it now (this
    /// window's own [`Window::offer`] too), with the copy's mark among them
    /// ([`vergence_protocol::window::COPY_MARK`]). Told again, unchanged, when
    /// a window of the program opens.
    fn clipboard(&mut self, _kinds: &[String], _window: &mut Window) {}

    /// Someone pastes what this window offered ([`Window::offer`]): to be
    /// written to `pipe` as `kind`, on a thread, as the reader may be slow.
    fn clipboard_wanted(&mut self, _kind: &str, _pipe: std::os::fd::OwnedFd, _window: &mut Window) {}

    /// What [`Window::paste_as`] asked for: a pipe to read it from, on a
    /// thread, as the writer may be slow; None if it is not to be had.
    fn clipboard_data(&mut self, _kind: &str, _pipe: Option<std::os::fd::OwnedFd>, _window: &mut Window) {}

    /// Called once, before the window opens, with the means for other
    /// threads to wake it.
    fn waker(&mut self, _waker: Waker) {}

    /// Another thread used the [`Waker`].
    fn woken(&mut self, _window: &mut Window) {}

    /// The time asked for with [`Window::wake_at`] has come.
    fn timer(&mut self, _id: u64, _window: &mut Window) {}

    /// True while the picture changes by itself: a new frame is then drawn
    /// every time the monitor is ready for one.
    fn animating(&self) -> bool {
        false
    }

    /// When the picture next changes by itself, if that is slower than frame
    /// after frame (a color fading over seconds, a step of it now and then):
    /// asked after each picture, and one is drawn then. A picture drawn every
    /// frame in between would be the same one, sent and compared for nothing.
    /// None: not by itself.
    fn changes_at(&self) -> Option<Instant> {
        None
    }

    /// The pointer's shape now, if the window is under it: asked after each
    /// frame, so a shape that changed under a pointer at rest (a hand let
    /// go) is shown without waiting for it to move. None: no opinion.
    fn cursor_now(&self) -> Option<Cursor> {
        None
    }

    /// Called after a frame has been handed to the server, with how long
    /// drawing it took. Return false to close the window.
    fn shown(&mut self, _frame: &Frame, _draw_ms: f64) -> bool {
        true
    }

    /// What this window is among its program's (Contract 2): window memory
    /// keeps a place for each role apart, so a program's Properties window
    /// does not take its main window's place. "main" unless said.
    fn role(&self) -> String {
        "main".into()
    }

    /// The persistence token this window had on an earlier run, if the
    /// program kept one (Contract 2): presented when the window is created,
    /// so window memory puts it back where it was. Empty: a new window.
    fn token(&self) -> String {
        String::new()
    }

    /// The server's token for this window, once it exists: kept by a
    /// program that wants the window back in its place on the next run.
    fn token_given(&mut self, _token: &str) {}

    /// The toolkit's number for this window, as the server's tab events name
    /// another window of the program ([`TabEvent::Join`]'s `into`). Native
    /// road only: called before the window's first frame.
    fn opened(&mut self, _id: u32) {}

    /// The window's regions for other programs ([`Embed`]), as they changed
    /// since last asked; asked after each frame is drawn. The native road only.
    fn embeds(&mut self) -> Vec<Embed> {
        Vec::new()
    }

    /// The server's one-time token for region `region`: whoever presents it
    /// fills the region (bus v49).
    fn embed_token(&mut self, _region: u32, _token: &str, _window: &mut Window) {}

    /// Whether a program fills region `region` now.
    fn embed_state(&mut self, _region: u32, _joined: bool, _window: &mut Window) {}

    /// The user asked to close the window (its bar's close button, the
    /// server's close). True closes it; false keeps it, and the program may
    /// ask first and close it later with [`Window::close`] (the terminal with
    /// several tabs, settings milestone 2). A close the program makes itself
    /// does not come here.
    fn close_asked(&mut self, _window: &mut Window) -> bool {
        true
    }

    /// The window has closed (the user closed it, or the program did) while
    /// the program runs on. Not called when the program is ended from outside
    /// (a crash, a power cut): what it keeps of its windows then stays for
    /// next time. An exit (Exit Vergence, Restart, Shut Down) closes windows
    /// as the user would, but tells each first ([`App::session_ending`]).
    fn closed(&mut self) {}

    /// The session is ending: the close that follows is the session's, so
    /// what the program keeps of the window stays for the next session
    /// (session milestone 1). On the native road only.
    fn session_ending(&mut self) {}

    /// Where the window asks to be when it opens (Contract 2).
    fn place(&self) -> Place {
        Place::Anywhere
    }

    /// The content size, in reference units, a window opened with
    /// [`Window::open_window`] asks for. None: for a tab torn off, the size
    /// of the window it left; else the toolkit's own. Window memory still wins.
    fn opening_size(&self) -> Option<(u32, u32)> {
        None
    }

    /// True if the window's bar has tabs the server may draw (bar milestone
    /// 1): on the native road the window then leaves its frame to the server,
    /// describes its tabs with [`App::bar`], hears what was done with them in
    /// [`App::tab`], and draws no bar of its own ([`Frame::bar_by_server`]).
    /// Elsewhere it draws its own bar as before.
    fn tabs_by_server(&self) -> bool {
        false
    }

    /// True if the window draws under its bar (look milestone 1): on the
    /// native road, where the server draws the bar, its scene is taller by
    /// [`Frame::top`] and what it draws in that strip is shown under the bar,
    /// frosted. Elsewhere nothing changes.
    fn under_bar(&self) -> bool {
        false
    }

    /// The window's kind and size limits ([`Style`]); the default is a normal
    /// window with none.
    fn style(&self) -> Style {
        Style::default()
    }

    /// The bar's description, when it has changed since it was last asked:
    /// asked after each frame when the server draws the bar. None: as before.
    fn bar(&mut self) -> Option<Bar> {
        None
    }

    /// Something was done with a tab the server drew.
    fn tab(&mut self, _event: TabEvent, _window: &mut Window) {}

    /// One of the window's own bar buttons ([`Bar::Tools`], the server draws
    /// them) was pressed: the id the window gave it.
    fn bar_button(&mut self, _id: u32, _window: &mut Window) {}

    /// The window's app menu (app settings milestone 1), when it has changed
    /// since it was last asked: whether the app is a terminal (its
    /// Ctrl+letter keys are its programs', so roles' keys take Shift), and
    /// its commands. Asked after each frame on the native road; the server
    /// draws the menu from its app button.
    fn commands(&mut self) -> Option<(bool, Vec<AppCommand>)> {
        None
    }

    /// One of the window's commands was chosen in its app menu: its id.
    fn command(&mut self, _id: u32, _window: &mut Window) {}

    /// Do `action` to the widget whose meaning node is `node` (Contract 3,
    /// meaning milestone 1): as if the person had used it. Err says why not.
    /// The native road only; a window that publishes no meaning takes none.
    fn act(&mut self, _node: u64, _action: &Action, _window: &mut Window) -> Result<(), String> {
        Err("this window takes no actions".into())
    }

    /// An agent, by the name the person knows it by, is about to type or
    /// press a key at `node` (bus v38): a window may show who (a terminal's
    /// tab mark) and let the person stop it ([`Window::revoke_agent`]).
    fn agent_acting(&mut self, _node: u64, _agent: &str, _window: &mut Window) {}

    /// The tabs agents hold a grant for in this window now (bus v39): each
    /// tab's meaning node, the agent's name, and whether it may type there.
    /// Sent whenever that changes; the stop keys are for these tabs.
    fn agent_tabs(&mut self, _tabs: &[(u64, String, bool)], _window: &mut Window) {}

    /// Whether the window now has every key (bus v40): the answer to
    /// [`Window::capture_keys`], or `false` when Ctrl+Alt gave it back.
    fn keys_captured(&mut self, _on: bool, _window: &mut Window) {}

    /// Whether the window can be seen (bus v42, Mind the battery): `false`
    /// while it is minimized or the session is locked, `true` again after.
    /// A window starts seen. On the native road only.
    fn seen(&mut self, _seen: bool, _window: &mut Window) {}

    /// The server took the window into the whole screen or out of it (bus
    /// v68: the bar's Leave whole screen), not the program: what the program
    /// keeps of it (a toggle, its controls) follows. On the native road only.
    fn fullscreen(&mut self, _on: bool, _window: &mut Window) {}

    /// The settings files (desktop.toml, settings.toml) were written (bus
    /// v64): what the program takes from them is read again. Told to each
    /// of its windows; where [`desktop_told`] is false nothing tells, and a
    /// program looks for itself as before.
    fn desktop_changed(&mut self, _window: &mut Window) {}

    /// A drag is over the window at (x, y) with these kinds: what a drop
    /// would do ([`DROP_NONE`], [`DROP_COPY`], [`DROP_MOVE`]).
    fn drag_over(&mut self, _x: f32, _y: f32, _kinds: &[String], _keys: DragKeys, _window: &mut Window) -> u8 {
        DROP_NONE
    }

    /// The drag left the window.
    fn drag_left(&mut self, _window: &mut Window) {}

    /// Dropped here, as this window said it would take it: the data.
    fn dropped(&mut self, _x: f32, _y: f32, _action: u8, _items: &[(String, Vec<u8>)], _window: &mut Window) {}

    /// A drag this window started ended: with what action ([`DROP_NONE`]: nowhere took it).
    fn drag_ended(&mut self, _action: u8, _window: &mut Window) {}

    /// The style the window's bar is to be drawn in, when it has changed
    /// since it was last asked (app settings milestone 1).
    fn bar_style(&mut self) -> Option<BarStyle> {
        None
    }

    /// The window's meaning (Contract 3), when it has changed since it was
    /// last asked: asked after each frame on the native road. None: as before.
    fn meaning(&mut self) -> Option<MeaningTree> {
        None
    }
}

/// The keys held during a drag that say what a drop is to do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragKeys {
    /// Copy.
    pub ctrl: bool,
    /// Move.
    pub shift: bool,
}

/// Sets, moves or (with no time) forgets the timer `id`.
fn set_timer(timers: &mut Vec<(u64, Instant)>, id: u64, at: Option<Instant>) {
    timers.retain(|t| t.0 != id);
    if let Some(at) = at {
        timers.push((id, at));
        if timers.len() > MAX_TIMERS {
            timers.sort_by_key(|t| t.1);
            timers.truncate(MAX_TIMERS);
        }
    }
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// GPU buffers kept for a window: one showing, one being drawn, one to spare.
const GPU_BUFFERS: usize = 3;

/// Clipboard text on its way in: the pipe the other program writes to.
struct Paste {
    pipe: std::fs::File,
    data: Vec<u8>,
    /// When something last came of it.
    heard: Instant,
}

/// A held key that repeats, and when it does next.
struct Repeat {
    key: u32,
    next: Instant,
}

/// The desktop's text weight (`[appearance] text-weight`) set for this
/// process from desktop.toml; true if it changed. A face's advances move a
/// little with its weight, so a program measures at the weight the server
/// draws at: read at the start and when the settings files change.
pub(crate) fn read_text_weight() -> bool {
    let path = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .map(|b| b.join("vergence/desktop.toml"));
    vergence_text::weight::set_from_desktop(&path.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default())
}

/// Opens the window and runs until the program's last window is closed.
/// `size` is the size asked for, in reference units; the server may give
/// another. Outside a Vergence session, or when the server will not open
/// it, an error that says which (and nothing else is tried). Windows the program opens later ([`Window::open_window`]) run
/// on the same connection.
pub fn run(app: &mut dyn App, size: (u32, u32)) -> io::Result<()> {
    times::begin();
    // Text measured at the weight the server draws it (vergence_text::weight).
    read_text_weight();
    native::run(app, size)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_setting_is_found_however_its_table_and_value_are_written() {
        use super::table_value;
        // As a person writes the file: a comment on the table's line, spaces, a quote in a string.
        let text = "[ terminal ]  # the one I live in\nfont = \"JetBrains \\\"Mono\\\"\" # mine\nsize = 12 # big\n# bell = true\n\n[terminal.keys]\nsize = 99\n[files] # too\nhidden = 'yes # really'\n";
        assert_eq!(table_value(text, "[terminal]", "font").as_deref(), Some("JetBrains \"Mono\""));
        assert_eq!(table_value(text, "[terminal]", "size").as_deref(), Some("12"));
        assert_eq!(table_value(text, "[terminal]", "bell"), None, "a line commented out is not a setting");
        assert_eq!(table_value(text, "[terminal.keys]", "size").as_deref(), Some("99"));
        assert_eq!(table_value(text, "[files]", "hidden").as_deref(), Some("yes # really"));
        assert_eq!(table_value(text, "[reader]", "size"), None);
    }

    #[test]
    fn the_desktops_dark_or_light_forces_every_app_and_app_default_lets_each_choose() {
        use super::{BarStyle, Pick, app_pick, bar_style_setting, content_light, table_value};
        let forced =
            "[appearance]\ncolor-scheme = \"dark\"\n[terminal]\nstyle = \"light\" # mine\nbar-style = \"light\"\n";
        assert!(!content_light(forced, "[terminal]", true), "the desktop's Dark wins over the app's light");
        assert_eq!(bar_style_setting(forced, "[terminal]", BarStyle::Light), BarStyle::Desktop);
        let free = "[appearance]\ncolor-scheme = \"default\"\n[terminal]\nstyle = \"light\"\nbar-style = \"dark\"\n";
        assert!(content_light(free, "[terminal]", false), "App default: the app's own choice");
        assert_eq!(bar_style_setting(free, "[terminal]", BarStyle::Desktop), BarStyle::Dark);
        assert!(content_light(free, "[settings]", true), "no choice of its own: its built-in look");
        assert!(!content_light(free, "[other]", false));
        assert_eq!(bar_style_setting(free, "[settings]", BarStyle::Light), BarStyle::Light);
        assert_eq!(bar_style_setting("", "[terminal]", BarStyle::Desktop), BarStyle::Desktop);
        assert_eq!(app_pick("[terminal]\nstyle = default\n", "[terminal]", "style"), Pick::Desktop);
        assert_eq!(table_value("[a]\nk = \"x # y\"\n", "[a]", "k").as_deref(), Some("x # y"));
    }

    #[test]
    fn a_program_s_opacity_is_its_own_word_or_the_desktop_s() {
        use super::opacity_setting as o;
        assert_eq!(o("", "[terminal]"), 1.0);
        assert_eq!(o("[appearance]\nwindow-opacity = 0.9\n", "[terminal]"), 0.9);
        assert_eq!(o("[appearance]\nwindow-opacity = 0.9\n[terminal]\nopacity = 0.8 # mine\n", "[terminal]"), 0.8);
        assert_eq!(o("[terminal]\nopacity = 0.8\n", "[settings]"), 1.0, "another program's word");
        // Kept readable, and nonsense is no word at all.
        assert_eq!(o("[terminal]\nopacity = 0.05\n", "[terminal]"), 0.3);
        assert_eq!(o("[terminal]\nopacity = 7\n", "[terminal]"), 1.0);
        assert_eq!(o("[terminal]\nopacity = glass\n[appearance]\nwindow-opacity = 0.7\n", "[terminal]"), 0.7);
        assert_eq!(o("[shelf]\nopacity = 0.5\n", "[shelf]"), 0.5);
    }

    #[test]
    fn timers_are_set_moved_forgotten_and_bounded() {
        use super::set_timer;
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut timers = Vec::new();
        set_timer(&mut timers, 1, Some(t0 + Duration::from_millis(500)));
        set_timer(&mut timers, 2, Some(t0 + Duration::from_millis(100)));
        set_timer(&mut timers, 1, Some(t0 + Duration::from_millis(50)));
        assert_eq!(timers.len(), 2, "asking again moves the timer");
        assert!(timers.contains(&(1, t0 + Duration::from_millis(50))));
        set_timer(&mut timers, 2, None);
        assert_eq!(timers, vec![(1, t0 + Duration::from_millis(50))]);
        for id in 0..(super::MAX_TIMERS as u64 + 10) {
            set_timer(&mut timers, 1000 + id, Some(t0 + Duration::from_millis(id)));
        }
        assert_eq!(timers.len(), super::MAX_TIMERS);
        assert!(!timers.iter().any(|t| t.0 == 1000 + super::MAX_TIMERS as u64 + 9), "the latest-due goes");
    }
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn desktop_fonts_are_points() {
        let f = DesktopFonts::from_text(
            "\"Gtk/FontName\" = \"Inter Variable 9.75\"\n\"Gtk/MonospaceFontName\" = \"JetBrains Mono 12\"\n",
        );
        assert_eq!((f.family.as_str(), f.size), ("Inter Variable", 13.0));
        assert_eq!((f.mono.as_str(), f.mono_size), ("JetBrains Mono", 16.0));
        let none = DesktopFonts::from_text("");
        assert_eq!(
            (none.family.as_str(), none.size, none.mono.as_str(), none.mono_size),
            ("sans-serif", DEFAULT_TEXT, "monospace", DEFAULT_MONO_TEXT)
        );
        assert_eq!(font_name("Noto Sans", "x", 13.0), ("Noto Sans".to_string(), 13.0), "no number: the default size");
    }
}
