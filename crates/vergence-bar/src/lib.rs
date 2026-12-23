//! The window bar, drawn alike by the server and the toolkit: the window's buttons, and tabs or
//! the title.
//!
//! The window's buttons sit where the desktop's layout puts them, beside either tabs with a +
//! (the terminal: [`Layout::new`]) or the window's title ([`Layout::plain`]). A crate of its own
//! since bar milestone 1: the server draws every bar from it (its title
//! bars, native windows' tabs), and vergence-ui draws the same bar where the server draws none
//! (re-exported there as `vergence_ui::bar`, which the terminal uses).
//!
//! Uses vergence-scene (a bar is drawn as scene commands), vergence-text, vergence-render, and
//! vergence-look for its sizes and colors, the desktop's one look.
//!
//! Where everything sits is worked out in one place ([`Layout::new`]) and used both to draw the
//! bar and to say what is under the pointer, so the two can never disagree. Tabs share the room
//! there is: each is at most [`TAB_W`] wide and they shrink together as more are opened, so + is
//! always in the window.
//!
//! Start reading: [`Layout`] (where each part sits), [`Part`] (what a point is over), then
//! [`Look`] (how it is drawn); [`TabDrag`] for tabs dragged between windows.
//!
//! Rule: drawing and hit testing both go through [`Layout`]; never place a part anywhere else.

pub mod icons;

use vergence_render::text;
use vergence_scene::{Color, Point, Rect, Scene};
use vergence_text::{FaceId, Fonts};

/// The bar's height, the tabs' (they stand on its bottom edge), and the
/// most a tab is wide.
pub const BAR_H: f32 = vergence_look::BAR_H;
pub const TAB_H: f32 = vergence_look::BAR_ITEM_H;
pub const TAB_W: f32 = 280.0;
/// The size of the bar's text (tab titles, a window's title), in points.
pub const FONT_SIZE: f32 = 13.0;
/// The least a tab shrinks to, a button's box, the + tab's width.
const TAB_MIN: f32 = 28.0;
/// The narrowest a tab gets while its title can still be read: past it the
/// tabs no longer shrink, the row scrolls (‹ ›) and a list (▾) names them all.
pub const TAB_FLOOR: f32 = 96.0;
const BUTTON_W: f32 = 32.0;
const PLUS_W: f32 = 34.0;
const SIDE: f32 = 6.0;
/// The one corner radius (vergence-look).
pub const RADIUS: f32 = vergence_look::RADIUS;
const GAP: f32 = 2.0;
/// A tab narrower than this has no room for its own close button, unless
/// it is the one shown.
const CLOSE_NEEDS: f32 = 72.0;

/// A bar's proportions at one size of controls (look milestone 1, step 8;
/// the presets of the chosen mock-up, see look milestone 1): the bar's
/// height, its tabs' and buttons' height, a button's width, the + tab's,
/// the room at the sides and between items. Text stays FONT_SIZE: text size
/// is a setting of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sizes {
    pub bar_h: f32,
    pub item_h: f32,
    pub button_w: f32,
    pub plus_w: f32,
    pub side: f32,
    pub gap: f32,
}

pub const COMPACT: Sizes = Sizes { bar_h: 32.0, item_h: 26.0, button_w: 28.0, plus_w: 30.0, side: 4.0, gap: 2.0 };
pub const STANDARD: Sizes =
    Sizes { bar_h: BAR_H, item_h: TAB_H, button_w: BUTTON_W, plus_w: PLUS_W, side: SIDE, gap: GAP };
pub const LARGE: Sizes = Sizes { bar_h: 44.0, item_h: 36.0, button_w: 38.0, plus_w: 40.0, side: 8.0, gap: 4.0 };

impl Sizes {
    /// The Size of controls setting's steps: 0 Compact, 1 Standard, 2 Large.
    pub const fn of(step: u32) -> Sizes {
        match step {
            0 => COMPACT,
            2 => LARGE,
            _ => STANDARD,
        }
    }
}

const fn color(c: vergence_look::Rgb) -> Color {
    Color::rgb(c.0, c.1, c.2)
}
const fn shape(c: vergence_look::Rgb, alpha: u8) -> Color {
    Color::rgba(c.0, c.1, c.2, alpha)
}
const CLOSE_HOVER: Color = color(vergence_look::CLOSE);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinButton {
    Close,
    Minimize,
    Maximize,
    /// In the whole screen, in Maximize's place (bus v68): back to the
    /// window's place. Never in a layout the desktop reads.
    LeaveWholeScreen,
    /// The app button (app settings milestone 1): the app's icon and a
    /// chevron; it opens the app menu. GNOME's layout calls it `appmenu`.
    AppMenu,
}

impl WinButton {
    /// Its width at a size of controls: the app button holds an icon and a chevron.
    pub fn width(self, z: &Sizes) -> f32 {
        match self {
            WinButton::AppMenu => z.button_w + 14.0,
            _ => z.button_w,
        }
    }
}

/// The layout with the app button in it (app settings milestone 1): where
/// the layout puts `appmenu`, else at the end opposite the window controls
/// (controls on the left: far right; on the right: far left, as Windows 95
/// had its system menu; on both sides or none: far right). Every window has
/// one: it is not optional, or the uniformity is gone.
pub fn with_app_menu((mut left, mut right): (Vec<WinButton>, Vec<WinButton>)) -> (Vec<WinButton>, Vec<WinButton>) {
    if !left.contains(&WinButton::AppMenu) && !right.contains(&WinButton::AppMenu) {
        if right.is_empty() || !left.is_empty() {
            right.push(WinButton::AppMenu);
        } else {
            left.insert(0, WinButton::AppMenu);
        }
    }
    (left, right)
}

/// The layout without the app button: for bars whose program has no app
/// menu to open yet (the toolkit's own bar under other desktops).
pub fn without_app_menu((mut left, mut right): (Vec<WinButton>, Vec<WinButton>)) -> (Vec<WinButton>, Vec<WinButton>) {
    left.retain(|b| *b != WinButton::AppMenu);
    right.retain(|b| *b != WinButton::AppMenu);
    (left, right)
}

/// Whether the window's own buttons (close, minimize, maximize) are on the left: where Close
/// is, or with no Close where the others are. The app button does not count: with the
/// controls on the right it stands alone on the left, and a tab's close stayed on the left
/// with it.
pub fn controls_on_left(left: &[WinButton], right: &[WinButton]) -> bool {
    let window = |b: &WinButton| *b != WinButton::AppMenu;
    if left.contains(&WinButton::Close) || right.contains(&WinButton::Close) {
        return left.contains(&WinButton::Close);
    }
    left.iter().any(window) && !right.iter().any(window)
}

/// The button layout when none has been chosen: close, minimize, maximize
/// on the left (see bar milestone 1).
pub const DEFAULT_LAYOUT: &str = "close,minimize,maximize:";

/// The desktop's button layout: under GNOME, GNOME's own ([`host_layout`]:
/// a program of ours there looks like its neighbors); else
/// Vergence's settings file (`~/.config/vergence/settings.toml`,
/// `"Gtk/DecorationLayout" = "..."`, the settings app's Windows page); else
/// [`DEFAULT_LAYOUT`]. What the terminal's bar follows, and the toolkit's own
/// bar where the server draws none (see bar milestone 1).
pub fn desktop_layout() -> (Vec<WinButton>, Vec<WinButton>) {
    let text = settings_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    // No app button where the toolkit draws its own bar: its menu is the server's.
    without_app_menu(decoration_layout(
        &host_layout().or_else(|| layout_setting(&text)).unwrap_or_else(|| DEFAULT_LAYOUT.into()),
    ))
}

/// Whether the desktop is in its light style: under GNOME, GNOME's own
/// ([`host_light`]: anything but "prefer-dark" is light there); else
/// Vergence's desktop file (`~/.config/vergence/desktop.toml`, `[appearance]`
/// `color-scheme = "light"`; "dark", "default" or nothing is dark, as the
/// server reads it). What the toolkit's own bar and border follow; the
/// server's bars follow the server's settings.
pub fn desktop_light() -> bool {
    host_light().unwrap_or_else(|| {
        let text = vergence_config::effective_text_with(desktop_path().as_deref());
        color_scheme_light(&text)
    })
}

/// `color-scheme = "light"` under `[appearance]` in desktop.toml's text.
pub fn color_scheme_light(text: &str) -> bool {
    let mut section = "";
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line;
        } else if section == "[appearance]"
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == "color-scheme"
        {
            return v.trim().trim_matches('"') == "light";
        }
    }
    false
}

/// GNOME's light or dark (org.gnome.desktop.interface color-scheme), when
/// running under GNOME outside a Vergence session; None elsewhere. Asked
/// with gsettings, as [`host_layout`] is.
pub fn host_light() -> Option<bool> {
    if std::env::var_os("VERGENCE_BUS").is_some() {
        return None;
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if !desktop.split(':').any(|d| d.eq_ignore_ascii_case("GNOME")) {
        return None;
    }
    let out = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'') != "prefer-dark")
}

/// Vergence's desktop file, which holds light or dark.
pub fn desktop_path() -> Option<std::path::PathBuf> {
    settings_path().map(|p| p.with_file_name("desktop.toml"))
}

/// GNOME's button layout ("icon:minimize,close"), when the program runs
/// under GNOME and not in a Vergence session; None elsewhere. Read with
/// GNOME's own gsettings tool (part of every GNOME install; no library of
/// GNOME's is linked), so it is asked each time: callers that follow it
/// live ask again about once a second.
pub fn host_layout() -> Option<String> {
    // The Vergence session's bus (vergence_protocol::BUS_ENV): in a Vergence
    // session our own setting holds, whatever the desktop variable says.
    if std::env::var_os("VERGENCE_BUS").is_some() {
        return None;
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if !desktop.split(':').any(|d| d.eq_ignore_ascii_case("GNOME")) {
        return None;
    }
    let out = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.wm.preferences", "button-layout"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let value = String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string();
    (!value.is_empty() && value.len() < 256).then_some(value)
}

/// Vergence's settings file, which holds the button layout.
pub fn settings_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")));
    base.map(|b| b.join("vergence/settings.toml"))
}

/// The `"Gtk/DecorationLayout"` line's value in settings.toml's text.
pub fn layout_setting(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim().trim_matches('"') == "Gtk/DecorationLayout").then(|| v.trim().trim_matches('"').to_string())
    })
}

/// GTK's decoration layout ("close,minimize:" or ":minimize,maximize,close"):
/// the buttons left of the colon and right of it.
pub fn decoration_layout(layout: &str) -> (Vec<WinButton>, Vec<WinButton>) {
    let side = |s: &str| {
        s.split(',')
            .filter_map(|b| match b.trim() {
                "close" => Some(WinButton::Close),
                "minimize" => Some(WinButton::Minimize),
                "maximize" => Some(WinButton::Maximize),
                "appmenu" => Some(WinButton::AppMenu),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    match layout.split_once(':') {
        Some((left, right)) => (side(left), side(right)),
        None => (Vec::new(), side(layout)),
    }
}

/// Something in the bar the pointer can be over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Button(WinButton),
    Tab(usize),
    /// The close button of this tab.
    CloseTab(usize),
    /// The speaker of this tab, while it plays sound: clicked, it mutes.
    TabSound(usize),
    Plus,
    /// The row's arrows and its list, while more tabs are open than fit:
    /// back toward the first, on toward the last, every tab named.
    ScrollBack,
    ScrollOn,
    TabList,
    /// One of the program's own buttons ([`Layout::tools_sized`]), by its place.
    Tool(usize),
    /// Bare bar: dragging it moves the window.
    Bar,
}

/// The icon of a program's own bar button (window styles milestone 1: the
/// settings app's back and forward).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolIcon {
    Back,
    Forward,
    /// Its name as text ([`Look::tool_names`]), at the bar's far end
    /// (preview milestone 1: "Open with Reader").
    Label,
    /// One of the toolbar's icons (title bar milestone 3: a viewer's tools),
    /// drawn as the toolbar draws it ([`icons`]).
    Tool(icons::Icon),
}

/// A tool's icon in the bar: the toolbar's size.
pub const ICON_SIZE: f32 = 16.0;

/// The room between two groups of a row's tools, beyond the usual gap: a
/// toolbar's groups stand as far apart.
pub const GROUP_GAP: f32 = 10.0;

/// A row's tabs for the layout: how many, the one in front, the first in
/// the row when it scrolls (None: so the front one is in it), and whether a
/// + follows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowTabs {
    pub count: usize,
    pub shown: usize,
    pub first: Option<usize>,
    pub plus: bool,
}

/// The width of a text button showing `name` (a measure from its letters,
/// so the layout needs no fonts; the text is drawn centered in it).
pub fn label_width(name: &str) -> f32 {
    (name.chars().count() as f32 * FONT_SIZE * 0.56 + 24.0).clamp(48.0, 320.0)
}

/// A program's name in its bar beside plain words ([`Layout::row_named`]), in points.
pub const NAME_SIZE: f32 = 15.0;
/// The quiet text at such a bar's far end.
pub const NOTE_SIZE: f32 = 12.0;
/// The room before the name, past what stands before it (the window's
/// buttons, the row's own): a name stands apart from what is pressed.
const NAME_LEAD: f32 = 8.0;
/// The room each side of a word, in what a press on it reaches.
const WORD_PAD: f32 = 12.0;
/// A note cut shorter than this says nothing: it is left out.
const NOTE_LEAST: f32 = 60.0;
/// The line under the view that is open.
const WORD_LINE: f32 = 2.0;

/// About how wide `text` is at `size`, from its letters: the layout needs no
/// fonts, and what is drawn is centered in (or cut to) the room this gives.
/// By kinds of letter, since words standing beside each other show uneven
/// gaps where a button's box would hide them.
fn text_width(text: &str, size: f32) -> f32 {
    let em = |c: char| match c {
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | ' ' | '\u{b7}' => 0.29,
        'f' | 'r' | 't' | '(' | ')' | '-' | '/' => 0.39,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.90,
        c if c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '&' | '+') => 0.68,
        // Han, kana and Hangul fill a square.
        c if c as u32 >= 0x1100 => 1.0,
        _ => 0.58,
    };
    (text.chars().map(em).sum::<f32>() * size).ceil()
}

/// A name with words for the layout: what is written, and whether the words
/// are views to press or steps only shown.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NamedParts<'a> {
    pub name: &'a str,
    pub words: &'a [String],
    pub views: bool,
    pub note: &'a str,
}

/// Where a name, its words and its note stand (of no width: left out).
#[derive(Debug, Clone, PartialEq)]
pub struct NamedRow {
    pub name: Rect,
    pub words: Vec<Rect>,
    pub views: bool,
    pub note: Rect,
}

fn inside(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

pub struct Layout {
    pub buttons: Vec<(WinButton, Rect)>,
    pub tabs: Vec<Rect>,
    /// Each tab's close button, where the tab has room for one.
    pub closes: Vec<Option<Rect>>,
    /// Each tab's speaker, while it plays sound and has room for one
    /// ([`Layout::mark_sounds`]): before its title.
    pub sounds: Vec<Option<Rect>>,
    /// The + after the tabs; no wider than nothing in a bar without tabs.
    pub plus: Rect,
    /// While more tabs are open than fit at [`TAB_FLOOR`]: the arrows before
    /// and after the row and the list button, and which tabs are in the row
    /// (from `first`, `visible` of them; the rest are laid out of no width).
    pub scroll_back: Option<Rect>,
    pub scroll_on: Option<Rect>,
    pub list: Option<Rect>,
    pub first: usize,
    pub visible: usize,
    /// Where the window's title is written, in a bar without tabs.
    pub title: Option<Rect>,
    /// The program's own buttons ([`Layout::tools_sized`]), left to right.
    pub tools: Vec<Rect>,
    /// A name with words beside it ([`Layout::row_named`]); its views are
    /// `tabs` too, so what a press on one does is a tab's.
    pub named: Option<NamedRow>,
    /// True if the window's buttons are on the left ([`controls_on_left`]): tabs then close on
    /// their left too.
    pub controls_left: bool,
    /// The proportions it was laid out at.
    pub sizes: Sizes,
}

impl Layout {
    /// The bar of a window `width` wide with `count` tabs, the tab `shown`
    /// being the one in front, at the Standard size of controls.
    pub fn new(width: f32, count: usize, shown: usize, left: &[WinButton], right: &[WinButton]) -> Layout {
        Layout::sized(width, count, shown, left, right, STANDARD)
    }

    /// [`Layout::new`] at a size of controls (look milestone 1, step 8).
    pub fn sized(width: f32, count: usize, shown: usize, left: &[WinButton], right: &[WinButton], z: Sizes) -> Layout {
        Layout::scrolled(width, count, shown, None, left, right, z)
    }

    /// How many tabs a row `width` wide holds at once ([`Layout::scrolled`]):
    /// `count` while they fit at [`TAB_FLOOR`], fewer past it.
    pub fn tabs_fit(width: f32, count: usize, left: &[WinButton], right: &[WinButton], z: Sizes) -> usize {
        Layout::scrolled(width, count, 0, Some(0), left, right, z).visible
    }

    /// [`Layout::sized`] with the row scrolled to start at tab `first` when
    /// more tabs are open than fit (None: so the tab `shown` is in it).
    pub fn scrolled(
        width: f32,
        count: usize,
        shown: usize,
        first: Option<usize>,
        left: &[WinButton],
        right: &[WinButton],
        z: Sizes,
    ) -> Layout {
        // The tabs stand at the bar's bottom edge, joined to the page; the
        // window's buttons in the bar's middle, as in a plain bar: at the tabs'
        // height they had 9 points above and 3 below and looked low in the bar
        // (see look milestone 1).
        Layout::scrolled_with(width, count, shown, first, true, left, right, z)
    }

    /// [`Layout::scrolled`], with the + after the tabs or not (`plus`: a row
    /// of fixed views has none).
    #[allow(clippy::too_many_arguments)]
    pub fn scrolled_with(
        width: f32,
        count: usize,
        shown: usize,
        first: Option<usize>,
        plus: bool,
        left: &[WinButton],
        right: &[WinButton],
        z: Sizes,
    ) -> Layout {
        let (buttons, start, end) = Layout::buttons(width, left, right, &z, ((z.bar_h - z.item_h) / 2.0).round());
        let shape = RowTabs { count, shown, first, plus };
        Layout::tab_row(buttons, start, end, shape, controls_on_left(left, right), z)
    }

    /// A row of `count` tabs between `start` and `end` (after the window's
    /// buttons and the program's own), with the room to take hold of the
    /// window at both its ends: [`Layout::scrolled`]'s, and a row's
    /// ([`Layout::row_sized`]).
    #[allow(clippy::too_many_arguments)]
    fn tab_row(
        buttons: Vec<(WinButton, Rect)>,
        start: f32,
        end: f32,
        RowTabs { count, shown, first, plus }: RowTabs,
        controls_left: bool,
        z: Sizes,
    ) -> Layout {
        // The + and the gap before it, when the row has one.
        let plus_room = if plus { z.plus_w + z.gap } else { 0.0 };
        // Room to take hold of the window at each end of the row, half a
        // window button wide, that tabs never take: with many tabs open, the bar
        // between them was all that was left to move the window by.
        // In a window too narrow for it, less: the least row (one tab at
        // its least width, the arrows and list past one tab, and the +) comes
        // first, or the + runs under the buttons at the far end.
        let least = plus_room + TAB_MIN + z.gap + if count > 1 { 3.0 * (z.plus_w + z.gap) } else { 0.0 };
        // (Measured with the arrows: the grab space gives way before they do.)
        let grab = Layout::grab_width(&z).min(((end - start - least) / 2.0).max(0.0));
        let (start, end) = (start + grab, end - grab);
        // The tabs share what is left after +, down to a least width.
        let room = (end - start - plus_room).max(0.0);
        let n = count.max(1) as f32;
        let natural = (room - z.gap * n) / n;
        // Too many to read at TAB_FLOOR: as many as fit at it, between the
        // arrows, with the list button after; the rest scrolled out of the row.
        let overflow = count > 1 && natural < TAB_FLOOR;
        // Narrower still (the window at its least width): the arrows go
        // first, the list still reaching every tab; then the one tab narrows
        // below its least width rather than the row run under the buttons.
        let arrows = overflow && room - 3.0 * (z.plus_w + z.gap) >= TAB_MIN + z.gap;
        let (tab_w, visible, first) = if overflow {
            let strip = if arrows { 3.0 } else { 1.0 } * (z.plus_w + z.gap);
            let room = (room - strip).max(0.0);
            let visible = (((room + z.gap) / (TAB_FLOOR + z.gap)).floor() as usize).clamp(1, count);
            let share = ((room - z.gap * visible as f32) / visible as f32).max(0.0);
            let tab_w = share.clamp(TAB_MIN.min(share), TAB_W);
            let most = count - visible;
            let first = first.unwrap_or_else(|| shown.saturating_sub(visible - 1)).min(most);
            (tab_w, visible, first)
        } else {
            let share = (room - z.gap).max(0.0);
            (natural.clamp(TAB_MIN.min(share), TAB_W), count, 0)
        };
        // The tabs a touch taller than the buttons, reaching up from the
        // bottom edge, so they stand apart from the centered controls: 3 points
        // at Standard and Large, 2 at Compact.
        let tab_h = z.item_h + ((z.bar_h - z.item_h) * 0.4).round();
        let top = z.bar_h - tab_h;
        let (mut tabs, mut closes) = (Vec::new(), Vec::new());
        let mut x = start;
        let scroll_back = arrows.then(|| {
            let r = Rect::new(x, top, z.plus_w, tab_h);
            x += z.plus_w + z.gap;
            r
        });
        let row = x;
        for i in 0..count {
            // Out of the row: no width, at its start (never drawn or hit).
            if i < first || i >= first + visible {
                tabs.push(Rect::new(row, top, 0.0, tab_h));
                closes.push(None);
                continue;
            }
            let tab = Rect::new(x, top, tab_w, tab_h);
            let close = (tab_w >= CLOSE_NEEDS || (i == shown && tab_w >= 44.0)).then(|| {
                let cx = if controls_left { tab.x + 4.0 } else { tab.x + tab_w - 24.0 };
                Rect::new(cx, top + (tab_h - 20.0) / 2.0, 20.0, 20.0)
            });
            tabs.push(tab);
            closes.push(close);
            x += tab_w + z.gap;
        }
        let (scroll_on, list) = if arrows {
            let on = Rect::new(x, top, z.plus_w, tab_h);
            let list = Rect::new(x + z.plus_w + z.gap, top, z.plus_w, tab_h);
            x += 2.0 * (z.plus_w + z.gap);
            (Some(on), Some(list))
        } else if overflow {
            let list = Rect::new(x, top, z.plus_w, tab_h);
            x += z.plus_w + z.gap;
            (None, Some(list))
        } else {
            (None, None)
        };
        let sounds = vec![None; tabs.len()];
        Layout {
            buttons,
            tabs,
            closes,
            sounds,
            scroll_back,
            scroll_on,
            list,
            first,
            visible,
            plus: Rect::new(x, top, if plus { z.plus_w } else { 0.0 }, tab_h),
            title: None,
            tools: Vec::new(),
            controls_left,
            named: None,
            sizes: z,
        }
    }

    /// The tabs drawn in the row, by place: all of them, or while it
    /// scrolls those from `first` (the rest have no width, at its start).
    pub fn in_row(&self) -> std::ops::Range<usize> {
        let end = (self.first + self.visible).min(self.tabs.len());
        self.first.min(end)..end
    }

    /// Where a tab dropped at `x` in this bar joins its row: after the tabs
    /// scrolled out before it, and the ones in it whose middle is before `x`.
    pub fn joins_at(&self, x: f32) -> usize {
        let row = self.in_row();
        row.start + self.tabs[row.clone()].iter().filter(|r| r.x + r.w / 2.0 < x).count()
    }

    /// The width kept free at each end of a row of tabs ([`Layout::scrolled`]):
    /// half a window button's, so it follows the size of controls with them,
    /// enough to take hold of without reading as an empty place in the row.
    pub fn grab_width(z: &Sizes) -> f32 {
        z.button_w / 2.0
    }

    /// The bar of a window without tabs: its buttons, and between them the
    /// room its title is written in. The whole of it moves the window.
    pub fn plain(width: f32, left: &[WinButton], right: &[WinButton]) -> Layout {
        Layout::plain_sized(width, left, right, STANDARD)
    }

    /// [`Layout::plain`] at a size of controls.
    pub fn plain_sized(width: f32, left: &[WinButton], right: &[WinButton], z: Sizes) -> Layout {
        // No tabs to stand with: everything in the bar's middle (see
        // settings milestone 2).
        let top = ((z.bar_h - z.item_h) / 2.0).round();
        let (buttons, start, end) = Layout::buttons(width, left, right, &z, top);
        let title = Rect::new(start + 6.0, top, (end - start - 12.0).max(0.0), z.item_h);
        Layout {
            buttons,
            tabs: Vec::new(),
            closes: Vec::new(),
            sounds: Vec::new(),
            scroll_back: None,
            scroll_on: None,
            list: None,
            first: 0,
            visible: 0,
            plus: Rect::new(end, top, 0.0, z.item_h),
            title: Some(title),
            tools: Vec::new(),
            controls_left: controls_on_left(left, right),
            named: None,
            sizes: z,
        }
    }

    /// The bar of a window with `count` buttons of its own (back and forward,
    /// say) and the title after them, both starting `from` points in (the
    /// width of a sidebar the content has on the left), or after the window's
    /// buttons if they reach further.
    pub fn tools_sized(
        width: f32,
        left: &[WinButton],
        right: &[WinButton],
        z: Sizes,
        from: f32,
        tools: &[Option<f32>],
    ) -> Layout {
        // Centered, as in a plain bar. Icon buttons from `from` on, after
        // the window's buttons on the left; text buttons (their widths given)
        // at the far end, before the window's buttons on the right.
        let top = ((z.bar_h - z.item_h) / 2.0).round();
        let (buttons, start, mut end) = Layout::buttons(width, left, right, &z, top);
        let mut rects = vec![Rect::new(0.0, top, 0.0, z.item_h); tools.len()];
        for (i, t) in tools.iter().enumerate().rev() {
            if let Some(w) = *t
                && end - w > start
            {
                end -= w;
                rects[i] = Rect::new(end, top, w, z.item_h);
                end -= z.gap;
            }
        }
        let mut x = start.max(from + z.side);
        for (i, t) in tools.iter().enumerate() {
            if t.is_none() && x + z.button_w <= end {
                rects[i] = Rect::new(x, top, z.button_w, z.item_h);
                x += z.button_w + z.gap;
            }
        }
        let title = Rect::new(x + 6.0, top, (end - x - 12.0).max(0.0), z.item_h);
        Layout {
            buttons,
            tabs: Vec::new(),
            closes: Vec::new(),
            sounds: Vec::new(),
            scroll_back: None,
            scroll_on: None,
            list: None,
            first: 0,
            visible: 0,
            plus: Rect::new(end, top, 0.0, z.item_h),
            title: Some(title),
            tools: rects,
            controls_left: controls_on_left(left, right),
            named: None,
            sizes: z,
        }
    }

    /// One row a program describes (`Bar::Row`, title bar milestone 1): the
    /// window's buttons, its `lead` buttons from `from` in (or after the
    /// window's buttons, if they reach further), the middle (its tabs, or
    /// its title), and its `trail` buttons
    /// before the window's buttons at the far end. Each button's width:
    /// None an icon's, else a text button's ([`label_width`]). The tools
    /// are `lead` then `trail`, [`Part::Tool`] counting them so. Tabs keep
    /// the room to take hold of the window at both ends of their row.
    #[allow(clippy::too_many_arguments)]
    pub fn row_sized(
        width: f32,
        left: &[WinButton],
        right: &[WinButton],
        z: Sizes,
        from: f32,
        lead: &[Option<f32>],
        trail: &[Option<f32>],
        tabs: Option<RowTabs>,
    ) -> Layout {
        Layout::row_spaced(width, left, right, z, from, lead, trail, &[], tabs)
    }

    /// As [`Layout::row_sized`], with `gaps` (lead then trail; missing: none)
    /// saying where a group of tools starts: set [`GROUP_GAP`] further from
    /// the one before it (title bar milestone 3).
    #[allow(clippy::too_many_arguments)]
    pub fn row_spaced(
        width: f32,
        left: &[WinButton],
        right: &[WinButton],
        z: Sizes,
        from: f32,
        lead: &[Option<f32>],
        trail: &[Option<f32>],
        gaps: &[bool],
        tabs: Option<RowTabs>,
    ) -> Layout {
        let apart = |i: usize| if gaps.get(i).copied().unwrap_or(false) { GROUP_GAP } else { 0.0 };
        let top = ((z.bar_h - z.item_h) / 2.0).round();
        let (buttons, start, mut end) = Layout::buttons(width, left, right, &z, top);
        let none = Rect::new(0.0, top, 0.0, z.item_h);
        let mut x = start.max(from + z.side);
        let mut leads = Vec::with_capacity(lead.len());
        for (i, w) in lead.iter().map(|w| w.unwrap_or(z.button_w)).enumerate() {
            if i > 0 {
                x += apart(i);
            }
            if x + w <= end {
                leads.push(Rect::new(x, top, w, z.item_h));
                x += w + z.gap;
            } else {
                leads.push(none);
            }
        }
        let mut trails = vec![none; trail.len()];
        for (i, w) in trail.iter().map(|w| w.unwrap_or(z.button_w)).enumerate().rev() {
            if end - w >= x {
                end -= w;
                trails[i] = Rect::new(end, top, w, z.item_h);
                end -= z.gap;
                if i > 0 {
                    end -= apart(lead.len() + i);
                }
            }
        }
        let tools: Vec<Rect> = leads.into_iter().chain(trails).collect();
        let controls_left = controls_on_left(left, right);
        match tabs {
            Some(shape) => {
                let mut l = Layout::tab_row(buttons, x, end, shape, controls_left, z);
                l.tools = tools;
                l
            }
            None => Layout {
                buttons,
                tabs: Vec::new(),
                closes: Vec::new(),
                sounds: Vec::new(),
                scroll_back: None,
                scroll_on: None,
                list: None,
                first: 0,
                visible: 0,
                plus: Rect::new(end, top, 0.0, z.item_h),
                title: Some(Rect::new(x + 6.0, top, (end - x - 12.0).max(0.0), z.item_h)),
                tools,
                controls_left,
                named: None,
                sizes: z,
            },
        }
    }

    /// As [`Layout::row_spaced`] with no title: `middle`'s tools as one
    /// group centered on the window (bus v68, a viewer's). Where the room
    /// between the lead and the trail is too narrow to center them the group
    /// moves toward the lead, and then the tools at its end that do not fit
    /// are left out. The tools are `lead`, `middle` then `trail`, and so are
    /// `gaps`. The room either side of the group still takes hold of the window.
    #[allow(clippy::too_many_arguments)]
    pub fn row_centered(
        width: f32,
        left: &[WinButton],
        right: &[WinButton],
        z: Sizes,
        from: f32,
        lead: &[Option<f32>],
        middle: &[Option<f32>],
        trail: &[Option<f32>],
        gaps: &[bool],
    ) -> Layout {
        // The lead and the trail as a row lays them out, their gaps where a
        // row's are (lead then trail).
        let outer: Vec<bool> = gaps[..lead.len().min(gaps.len())]
            .iter()
            .chain(gaps.get(lead.len() + middle.len()..).unwrap_or(&[]))
            .copied()
            .collect();
        let mut l = Layout::row_spaced(width, left, right, z, from, lead, trail, &outer, None);
        let room = l.title.take().unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
        // The room between them, without the title's margins.
        let (start, end) = (room.x - 6.0, room.x + room.w + 6.0);
        let apart = |i: usize| {
            if i > 0 && gaps.get(lead.len() + i).copied().unwrap_or(false) { GROUP_GAP } else { 0.0 }
        };
        let widths: Vec<f32> = middle.iter().map(|w| w.unwrap_or(z.button_w)).collect();
        let total: f32 = widths.iter().enumerate().map(|(i, w)| w + apart(i)).sum::<f32>()
            + z.gap * widths.len().saturating_sub(1) as f32;
        let gap_before = if lead.is_empty() { 0.0 } else { z.gap + apart(0).max(GROUP_GAP) };
        let gap_after = if trail.is_empty() { 0.0 } else { z.gap };
        let x0 = ((width - total) / 2.0).round().min(end - gap_after - total).max(start + gap_before);
        let top = ((z.bar_h - z.item_h) / 2.0).round();
        let none = Rect::new(0.0, top, 0.0, z.item_h);
        let mut x = x0;
        let mut centered = Vec::with_capacity(widths.len());
        let mut fits = true;
        for (i, w) in widths.iter().enumerate() {
            x += apart(i);
            fits = fits && x + w <= end - gap_after;
            centered.push(if fits { Rect::new(x, top, *w, z.item_h) } else { none });
            x += w + z.gap;
        }
        let trail_rects = l.tools.split_off(lead.len());
        l.tools.extend(centered);
        l.tools.extend(trail_rects);
        l
    }

    /// As [`Layout::row_spaced`], the middle the program's name with words
    /// beside it and a note at the far end. The room to take hold of the
    /// window is kept after the words; too narrow for the rest, the note is
    /// cut and then left out, then the name, then the words at the end. Only
    /// views are anything to press: a name, a step and a note are bare bar.
    #[allow(clippy::too_many_arguments)]
    pub fn row_named(
        width: f32,
        left: &[WinButton],
        right: &[WinButton],
        z: Sizes,
        from: f32,
        lead: &[Option<f32>],
        trail: &[Option<f32>],
        gaps: &[bool],
        parts: NamedParts,
    ) -> Layout {
        let mut l = Layout::row_spaced(width, left, right, z, from, lead, trail, gaps, None);
        let mut room = l.title.take().unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
        room.x += NAME_LEAD;
        room.w = (room.w - NAME_LEAD).max(0.0);
        let (y, h) = (room.y, z.item_h);
        let none = Rect::new(room.x, y, 0.0, h);
        let widths: Vec<f32> = parts.words.iter().map(|w| text_width(w, FONT_SIZE) + 2.0 * WORD_PAD).collect();
        let words_w = widths.iter().map(|w| w + z.gap).sum::<f32>();
        let grab = Layout::grab_width(&z);
        let end = room.x + room.w;
        let name_w = if parts.name.is_empty() { 0.0 } else { text_width(parts.name, NAME_SIZE) + WORD_PAD };
        // The name alone is cut where its room ends, as a title is.
        let keep_name = words_w == 0.0 || room.x + name_w + words_w + grab <= end;
        let name = if keep_name { Rect::new(room.x, y, name_w.min(room.w), h) } else { none };
        let mut x = room.x + name.w;
        let mut fits = true;
        let mut words = Vec::with_capacity(widths.len());
        for w in widths {
            fits = fits && x + w + grab <= end;
            words.push(if fits { Rect::new(x, y, w, h) } else { none });
            if fits {
                x += w + z.gap;
            }
        }
        // More than it is thought to need: the guess can be a little short, which
        // cut a whole note's end off. It is drawn against its far end, so the
        // rest is bare bar.
        let note_w = if parts.note.is_empty() { 0.0 } else { (text_width(parts.note, NOTE_SIZE) * 1.2).ceil() };
        let note_room = (end - x - grab).max(0.0).min(note_w);
        let note = if note_room >= NOTE_LEAST.min(note_w) && note_room > 0.0 {
            Rect::new(end - note_room, y, note_room, h)
        } else {
            none
        };
        if parts.views {
            l.closes = vec![None; words.len()];
            l.sounds = vec![None; words.len()];
            l.visible = words.len();
            l.tabs = words.clone();
        }
        l.title = Some(name);
        l.named = Some(NamedRow { name, words, views: parts.views, note });
        l
    }

    /// The window's buttons on their sides, and where the room between them
    /// starts and ends.
    fn buttons(
        width: f32,
        left: &[WinButton],
        right: &[WinButton],
        z: &Sizes,
        button_y: f32,
    ) -> (Vec<(WinButton, Rect)>, f32, f32) {
        let mut buttons = Vec::new();
        let mut x = z.side;
        for b in left {
            let w = b.width(z);
            buttons.push((*b, Rect::new(x, button_y, w, z.item_h)));
            x += w + z.gap;
        }
        let mut end = width - z.side;
        for b in right.iter().rev() {
            end -= b.width(z);
            buttons.push((*b, Rect::new(end, button_y, b.width(z), z.item_h)));
            end -= z.gap;
        }
        (buttons, x + if left.is_empty() { 0.0 } else { z.gap }, end)
    }

    /// No close button on the tabs that cannot be closed (`closable`, by
    /// place: a row of fixed views).
    pub fn mark_closable(&mut self, closable: &[bool]) {
        for (c, ok) in self.closes.iter_mut().zip(closable) {
            if !ok {
                *c = None;
            }
        }
    }

    /// A speaker for each tab that plays sound (`sounding`, by place), before
    /// its title, where the tab has room for it and a title beside it.
    pub fn mark_sounds(&mut self, sounding: &[bool]) {
        for (i, tab) in self.tabs.iter().enumerate() {
            let on = sounding.get(i).copied().unwrap_or(false);
            let from = match self.closes[i] {
                Some(c) if self.controls_left => c.x + c.w + 4.0,
                _ => tab.x + 8.0,
            };
            let end = match self.closes[i] {
                Some(c) if !self.controls_left => c.x - 4.0,
                _ => tab.x + tab.w - 8.0,
            };
            self.sounds[i] = (on && end - from >= SOUND_W + 24.0)
                .then(|| Rect::new(from, tab.y + (tab.h - SOUND_W) / 2.0, SOUND_W, SOUND_W));
        }
    }

    /// What is at a point of the window, if the point is in the bar.
    pub fn at(&self, x: f32, y: f32) -> Option<Part> {
        if !(0.0..self.sizes.bar_h).contains(&y) {
            return None;
        }
        if let Some((b, _)) = self.buttons.iter().find(|(_, r)| inside(r, x, y)) {
            return Some(Part::Button(*b));
        }
        for (r, part) in
            [(self.scroll_back, Part::ScrollBack), (self.scroll_on, Part::ScrollOn), (self.list, Part::TabList)]
        {
            if r.is_some_and(|r| inside(&r, x, y)) {
                return Some(part);
            }
        }
        for (i, tab) in self.tabs.iter().enumerate() {
            if self.closes[i].is_some_and(|c| inside(&c, x, y)) {
                return Some(Part::CloseTab(i));
            }
            if self.sounds.get(i).copied().flatten().is_some_and(|s| inside(&s, x, y)) {
                return Some(Part::TabSound(i));
            }
            if inside(tab, x, y) {
                return Some(Part::Tab(i));
            }
        }
        if inside(&self.plus, x, y) {
            return Some(Part::Plus);
        }
        if let Some(i) = self.tools.iter().position(|r| inside(r, x, y)) {
            return Some(Part::Tool(i));
        }
        Some(Part::Bar)
    }
}

/// A program button's icon, centered in its box: a chevron.
fn tool_icon(scene: &mut Scene, r: &Rect, what: ToolIcon, size: f32, ink: Color) {
    let (cx, cy, h) = (r.x + r.w / 2.0, r.y + r.h / 2.0, size / 2.0);
    let s = match what {
        ToolIcon::Back => 1.0,
        ToolIcon::Forward => -1.0,
        ToolIcon::Label | ToolIcon::Tool(_) => return,
    };
    let w = h * 0.6;
    scene.line(Point::new(cx + s * w, cy - h), Point::new(cx - s * w, cy), 1.5, ink);
    scene.line(Point::new(cx - s * w, cy), Point::new(cx + s * w, cy + h), 1.5, ink);
}

/// The app button's face: the app's icon on the left, a chevron on the right.
fn app_button(scene: &mut Scene, r: &Rect, picture: Option<&std::sync::Arc<vergence_scene::Image>>, ink: Color) {
    let side = (r.h - 4.0).clamp(12.0, 24.0);
    let at = Rect::new(r.x + 4.0, r.y + (r.h - side) / 2.0, side, side);
    match picture {
        Some(p) => {
            let id = scene.image(p.clone());
            scene.draw_image(id, at, 1.0);
        }
        None => {
            scene.stroke(Rect::new(at.x + 1.0, at.y + 1.0, at.w - 2.0, at.h - 2.0), RADIUS, 1.25, ink);
        }
    }
    let (cx, cy, h) = (r.x + r.w - 9.0, r.y + r.h / 2.0, 2.5);
    scene.line(Point::new(cx - h * 1.4, cy - h * 0.6), Point::new(cx, cy + h * 0.8), 1.25, ink);
    scene.line(Point::new(cx, cy + h * 0.8), Point::new(cx + h * 1.4, cy - h * 0.6), 1.25, ink);
}

/// An icon's lines, centered in a box.
fn icon(scene: &mut Scene, r: &Rect, what: Part, size: f32, ink: Color) {
    let (cx, cy, h) = (r.x + r.w / 2.0, r.y + r.h / 2.0, size / 2.0);
    let mut line = |a: (f32, f32), b: (f32, f32)| {
        scene.line(Point::new(cx + a.0, cy + a.1), Point::new(cx + b.0, cy + b.1), 1.25, ink);
    };
    match what {
        Part::Button(WinButton::Close) | Part::CloseTab(_) => {
            line((-h, -h), (h, h));
            line((h, -h), (-h, h));
        }
        // On the box's bottom edge, as GNOME and Windows draw it.
        Part::Button(WinButton::Minimize) => line((-h, h), (h, h)),
        Part::Button(WinButton::Maximize) => {
            line((-h, -h), (h, -h));
            line((h, -h), (h, h));
            line((h, h), (-h, h));
            line((-h, h), (-h, -h));
        }
        // Four corners turned in: the box made smaller, as the tools' Leave
        // whole screen draws it.
        Part::Button(WinButton::LeaveWholeScreen) => {
            let k = h * 0.45;
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let corner = (sx * k, sy * k);
                line((sx * h, corner.1), corner);
                line((corner.0, sy * h), corner);
            }
        }
        Part::Plus => {
            line((0.0, -h), (0.0, h));
            line((-h, 0.0), (h, 0.0));
        }
        _ => {}
    }
}

/// `title` as it fits in `room` points: whole, or cut at a character and ended in "…".
fn fit<'a>(fonts: &mut Fonts, face: FaceId, size: f32, title: &'a str, room: f32) -> std::borrow::Cow<'a, str> {
    if fonts.layout(face, size, title).1 <= room {
        return std::borrow::Cow::Borrowed(title);
    }
    let ends: Vec<usize> = title.char_indices().map(|(i, _)| i).skip(1).collect();
    // The longest start that fits with its "…": the widths grow with the length.
    let (mut lo, mut hi) = (0, ends.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut = format!("{}…", title[..ends[mid - 1]].trim_end());
        if fonts.layout(face, size, &cut).1 <= room { lo = mid } else { hi = mid - 1 }
    }
    if lo == 0 {
        return std::borrow::Cow::Owned("…".into());
    }
    std::borrow::Cow::Owned(format!("{}…", title[..ends[lo - 1]].trim_end()))
}

/// A tab's speaker box: square, beside the title.
const SOUND_W: f32 = 18.0;

/// A speaker, centered in `r`, with two waves, or struck through (muted).
fn speaker(scene: &mut Scene, r: &Rect, muted: bool, ink: Color) {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let p = |x: f32, y: f32| Point::new(cx + x, cy + y);
    // The box and the cone, filled.
    scene.fill_rounded(Rect::new(cx - 6.0, cy - 2.5, 3.5, 5.0), 0.75, ink);
    for k in 0..6 {
        // The cone as a stack of short strokes widening to the right.
        let x = -2.5 + k as f32 * 0.8;
        let h = 2.5 + k as f32 * 0.9;
        scene.line(p(x, -h), p(x, h), 1.0, ink);
    }
    if muted {
        scene.line(p(-7.0, 6.5), p(7.0, -6.5), 1.5, ink);
    } else {
        // Two waves, each three strokes along an arc.
        for (radius, reach) in [(4.0f32, 0.9f32), (7.0, 1.0)] {
            let pts: Vec<Point> = (0..=4)
                .map(|j| {
                    let a = (-0.75 + j as f32 * 0.375) * reach;
                    p(2.0 + radius * a.cos(), radius * a.sin())
                })
                .collect();
            for w in pts.windows(2) {
                scene.line(w[0], w[1], 1.25, ink);
            }
        }
    }
}

/// An agent's grant on a tab, as its tab shows it ([`Look::grants`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabGrant {
    /// The agent's color (the one its rings use).
    pub color: (u8, u8, u8),
    /// It may type there (else only read).
    pub typing: bool,
}

/// What a bar with a name and words is drawn with ([`Layout::row_named`]).
pub struct NamedLook<'a> {
    pub name: &'a str,
    pub words: &'a [String],
    /// The view that is open, or the step it has come to.
    pub at: Option<usize>,
    pub note: &'a str,
    /// The name's face and that word's; None: the bar's own.
    pub bold: Option<FaceId>,
    pub semibold: Option<FaceId>,
}

/// What the bar is drawn with.
pub struct Look<'a> {
    /// The style's colors (vergence_look::bar_look: light or dark).
    pub bar: &'a vergence_look::BarLook,
    /// The bar's ground is a frost drawn under it (the server's, look
    /// milestone 1): leave it out, draw only what stands on it.
    pub frosted: bool,
    pub focused: bool,
    /// The terminal's own ground and text: the shown tab is drawn in them, joined to the pane.
    pub pane: Color,
    pub pane_ink: Color,
    pub font: Option<FaceId>,
    pub font_size: f32,
    pub titles: &'a [String],
    /// Which tabs' programs run as the superuser: drawn in the alarm red,
    /// and the bar's ground goes red while one of them is in front.
    pub alerts: &'a [bool],
    /// Which tabs have edits not saved: marked in the look's `edited` color.
    pub edited: &'a [bool],
    /// Which tabs play sound: Some(false) playing, Some(true) muted (their
    /// speakers are where [`Layout::mark_sounds`] put them).
    pub sounds: &'a [Option<bool>],
    /// Which tabs ask to be looked at (a terminal's bell in a tab not in
    /// front): a dot in the accent before the title.
    pub attention: &'a [bool],
    /// The desktop's accent, for those dots.
    pub accent: Color,
    /// Which tabs an agent holds a grant for (the server's, terminal agent
    /// milestone 1): the agent's own color, and whether it may type there.
    /// Reading: the tab outlined in that color. Typing: tinted as well, and a
    /// band at its top. Drawn over a root tab's red too (an agent may read a
    /// root tab, never type in it), so both show.
    pub grants: &'a [Option<TabGrant>],
    /// The window's title, for a bar without tabs ([`Layout::plain`]).
    pub title: &'a str,
    pub shown: usize,
    /// What the pointer is over.
    pub hover: Option<Part>,
    /// The tab being dragged (the server's, dispatch.rs): left in its place,
    /// faint, while its ghost follows the pointer and a line shows where it
    /// would land (see bar milestone 1).
    pub dragged: Option<usize>,
    /// The program's own buttons' icons and whether each can be pressed
    /// ([`Layout::tools`] gives where).
    pub tools: &'a [(ToolIcon, bool)],
    /// Which of them are on (a tool that is on, Fit or Crop): shown as a
    /// toolbar's chosen tool, in the accent. Missing: off.
    pub tools_on: &'a [bool],
    /// The program's own buttons' names: a [`ToolIcon::Label`] shows its own.
    pub tool_names: &'a [String],
    /// The app's icon for the app button (the one the dock shows), drawn
    /// for this scale; None: a plain square in its place.
    pub app_icon: Option<std::sync::Arc<vergence_scene::Image>>,
    /// The app menu is open from this bar: its button stays lit.
    pub menu_open: bool,
    /// The window's program runs as the superuser, marked by the server so no
    /// program chooses how alarming its own bar looks: the bar's ground goes
    /// the alarm red, as a terminal's does while a root tab is in front, and a
    /// bar without tabs shows its title as a red tab, white on red (see
    /// look milestone 1).
    pub root: bool,
    /// The window names itself (`Bar::Brand`): its title in this bold face,
    /// [`BRAND_SIZE`] points, in the bar's full ink (AlbumWall, as its
    /// Avalonia app's bar). None: the plain title.
    pub brand: Option<FaceId>,
    /// A brand title's first letter in its own color (AlbumWall's α, in the
    /// library's hue).
    pub lead: Option<Color>,
    /// A name with words beside it, where the layout has one ([`Layout::named`]).
    pub named: Option<NamedLook<'a>>,
}

/// A brand title's size in a bar of the standard height or less; a taller bar
/// (a program's own, `BrandLook::height`) has it in the Avalonia AlbumWall's
/// proportion, 21 points in its 44-point bar.
pub const BRAND_SIZE: f32 = 18.0;

/// The brand title's size in a bar this tall.
pub fn brand_size(bar_h: f32) -> f32 {
    BRAND_SIZE.max((bar_h * 21.0 / 44.0).round())
}

/// Draws the bar across the top of the scene.
pub fn draw(scene: &mut Scene, fonts: &mut Fonts, layout: &Layout, look: &Look) {
    let l = look.bar;
    let ink = color(if look.focused { l.ink } else { l.ink_off });
    let shape_rest = shape(l.shape, l.shape_rest);
    let tab_rest = shape(l.shape, l.tab_rest);
    let shape_hover = shape(l.shape, l.shape_hover);
    let front_alert = look.root || (!layout.tabs.is_empty() && look.alerts.get(look.shown).copied().unwrap_or(false));
    if !look.frosted {
        let ground = match (front_alert, look.focused) {
            (true, true) => l.alert_ground,
            (true, false) => l.alert_ground_off,
            (false, true) => l.ground,
            (false, false) => l.ground_off,
        };
        scene.fill(Rect::new(0.0, 0.0, scene.width, layout.sizes.bar_h), color(ground));
    }
    for (b, r) in &layout.buttons {
        let part = Part::Button(*b);
        // The buttons float on the tabs' line: drawn inset, pressed anywhere in
        // their box. Shaded at rest only while the window has the keyboard;
        // under the pointer lighter (darker in light), the close button red
        // with a white mark.
        let drawn = Rect::new(
            r.x + vergence_look::BUTTON_INSET_X,
            r.y + vergence_look::BUTTON_INSET_Y,
            r.w - 2.0 * vergence_look::BUTTON_INSET_X,
            r.h - 2.0 * vergence_look::BUTTON_INSET_Y,
        );
        let hovered = look.hover == Some(part) || (*b == WinButton::AppMenu && look.menu_open);
        let fill = match (hovered, *b) {
            (true, WinButton::Close) => Some(CLOSE_HOVER),
            (true, _) => Some(shape_hover),
            (false, _) => look.focused.then_some(shape_rest),
        };
        if let Some(fill) = fill {
            scene.fill_rounded(drawn, RADIUS, fill);
        }
        if *b == WinButton::AppMenu {
            app_button(scene, &drawn, look.app_icon.as_ref(), ink);
            continue;
        }
        let mark = if hovered && *b == WinButton::Close { Color::rgb(255, 255, 255) } else { ink };
        icon(scene, r, part, 10.0, mark);
    }
    // A tab is round at the top and square where it meets the pane: drawn taller than the bar and cut off.
    let tab_shape = |scene: &mut Scene, r: &Rect, fill: Color| {
        scene.push_clip(*r, 0.0);
        scene.fill_rounded(Rect::new(r.x, r.y, r.w, r.h + 12.0), RADIUS, fill);
        scene.pop_clip();
    };
    // The row's arrows (faint at its ends) and its list button.
    let strip =
        [(layout.scroll_back, Part::ScrollBack), (layout.scroll_on, Part::ScrollOn), (layout.list, Part::TabList)];
    for (r, part) in strip {
        let Some(r) = r else { continue };
        tab_shape(scene, &r, if look.hover == Some(part) { shape_hover } else { tab_rest });
        let at_end = match part {
            Part::ScrollBack => layout.first == 0,
            Part::ScrollOn => layout.first + layout.visible >= layout.tabs.len(),
            _ => false,
        };
        let mark = if at_end { Color::rgba(ink.r, ink.g, ink.b, FAINT) } else { ink };
        let (cx, cy, h) = (r.x + r.w / 2.0, r.y + r.h / 2.0, 4.0);
        match part {
            Part::ScrollBack | Part::ScrollOn => {
                let s = if part == Part::ScrollBack { 1.0 } else { -1.0 };
                let w = h * 0.6;
                scene.line(Point::new(cx + s * w, cy - h), Point::new(cx - s * w, cy), 1.5, mark);
                scene.line(Point::new(cx - s * w, cy), Point::new(cx + s * w, cy + h), 1.5, mark);
            }
            _ => {
                let w = h * 0.6;
                scene.line(Point::new(cx - h, cy - w), Point::new(cx, cy + w), 1.5, mark);
                scene.line(Point::new(cx, cy + w), Point::new(cx + h, cy - w), 1.5, mark);
            }
        }
    }
    // Views are drawn as words, below.
    let row = if layout.named.is_some() { &[][..] } else { &layout.tabs[..] };
    for (i, tab) in row.iter().enumerate() {
        // Scrolled out of the row.
        if tab.w <= 0.0 {
            continue;
        }
        if look.dragged == Some(i) {
            // Being dragged: an empty slot with its title faint, no close.
            tab_shape(scene, tab, tab_rest);
            if let (Some(face), Some(title)) = (look.font, look.titles.get(i)) {
                let (from, to) = (tab.x + 12.0, tab.x + tab.w - 8.0);
                if to - from > 10.0 {
                    scene.push_clip(Rect::new(from, tab.y, to - from, tab.h), 0.0);
                    let m = fonts.metrics(face, look.font_size);
                    let baseline = tab.y + ((tab.h - (m.ascent + m.descent)) / 2.0 + m.ascent).round() - 1.0;
                    text(
                        scene,
                        fonts,
                        face,
                        look.font_size,
                        Color::rgba(ink.r, ink.g, ink.b, FAINT),
                        Point::new(from, baseline),
                        title,
                    );
                    scene.pop_clip();
                }
            }
            continue;
        }
        let shown = i == look.shown;
        let hovered = matches!(look.hover, Some(Part::Tab(t) | Part::CloseTab(t) | Part::TabSound(t)) if t == i);
        let alert = look.alerts.get(i).copied().unwrap_or(false);
        let tab_ink = if alert {
            Color::rgb(255, 255, 255)
        } else if shown {
            look.pane_ink
        } else {
            ink
        };
        tab_shape(
            scene,
            tab,
            if alert {
                color(l.alert)
            } else if shown {
                look.pane
            } else if hovered {
                shape_hover
            } else {
                tab_rest
            },
        );
        if alert && hovered {
            tab_shape(scene, tab, shape_hover);
        }
        // An agent's grant: the tab outlined in its color (read), tinted with
        // a band on top as well (type). Over a root tab's red too.
        if let Some(Some(g)) = look.grants.get(i) {
            let (r, gr, b) = g.color;
            if g.typing {
                tab_shape(scene, tab, Color::rgba(r, gr, b, if alert { 70 } else { 64 }));
            }
            let inner = Rect::new(tab.x + 0.75, tab.y + 0.75, (tab.w - 1.5).max(0.0), tab.h + 12.0);
            scene.push_clip(Rect::new(tab.x, tab.y, tab.w, tab.h - 0.5), 0.0);
            scene.stroke(inner, RADIUS, 1.5, Color::rgb(r, gr, b));
            scene.pop_clip();
            if g.typing {
                scene.fill_rounded(
                    Rect::new(tab.x + 6.0, tab.y + 1.0, (tab.w - 12.0).max(0.0), 3.0),
                    1.5,
                    Color::rgb(r, gr, b),
                );
            }
        }
        if !alert && look.edited.get(i).copied().unwrap_or(false) && look.grants.get(i).is_none_or(|g| g.is_none()) {
            let e = l.edited;
            if !shown {
                tab_shape(scene, tab, Color::rgba(e.0, e.1, e.2, 56));
            }
            scene.fill_rounded(Rect::new(tab.x + 6.0, tab.y + 1.0, (tab.w - 12.0).max(0.0), 3.0), 1.5, color(e));
        }
        let mut text_from = tab.x + 12.0;
        let mut text_to = tab.x + tab.w - 8.0;
        if let Some(close) = &layout.closes[i] {
            if look.hover == Some(Part::CloseTab(i)) {
                scene.fill_rounded(*close, RADIUS, Color::rgba(tab_ink.r, tab_ink.g, tab_ink.b, 46));
            }
            icon(scene, close, Part::CloseTab(i), 8.0, tab_ink);
            if layout.controls_left {
                text_from = close.x + close.w + 6.0;
            } else {
                text_to = close.x - 4.0;
            }
        }
        if let Some(s) = layout.sounds.get(i).copied().flatten() {
            if look.hover == Some(Part::TabSound(i)) {
                scene.fill_rounded(s, RADIUS, Color::rgba(tab_ink.r, tab_ink.g, tab_ink.b, 46));
            }
            let muted = look.sounds.get(i).copied().flatten().unwrap_or(false);
            speaker(scene, &s, muted, tab_ink);
            text_from = text_from.max(s.x + s.w + 4.0);
        }
        // A bell in it: a dot before the title, in the accent (white on a
        // root tab's red), where the tab has room for it and some title.
        if look.attention.get(i).copied().unwrap_or(false) && text_to - text_from > 30.0 {
            let dot = if alert { Color::rgb(255, 255, 255) } else { look.accent };
            let d = 7.0;
            scene.fill_rounded(Rect::new(text_from, (tab.y + (tab.h - d) / 2.0).round(), d, d), d / 2.0, dot);
            text_from += d + 6.0;
        }
        if let (Some(face), Some(title)) = (look.font, look.titles.get(i))
            && text_to - text_from > 10.0
        {
            // A title longer than the tab's room ends in "…" (the clip keeps a stray pixel in).
            scene.push_clip(Rect::new(text_from, tab.y, text_to - text_from, tab.h), 0.0);
            let m = fonts.metrics(face, look.font_size);
            let baseline = tab.y + ((tab.h - (m.ascent + m.descent)) / 2.0 + m.ascent).round() - 1.0;
            let title = fit(fonts, face, look.font_size, title, text_to - text_from);
            text(scene, fonts, face, look.font_size, tab_ink, Point::new(text_from, baseline), &title);
            scene.pop_clip();
        }
    }
    if layout.plus.w > 0.0 {
        tab_shape(scene, &layout.plus, if look.hover == Some(Part::Plus) { shape_hover } else { tab_rest });
        icon(scene, &layout.plus, Part::Plus, 12.0, ink);
    }
    // The program's own buttons: shaded under the pointer, faint when they cannot be pressed.
    for (i, r) in layout.tools.iter().enumerate() {
        let Some(&(what, enabled)) = look.tools.get(i) else { continue };
        // Left out, the bar too narrow for it.
        if r.w <= 0.0 {
            continue;
        }
        if enabled && look.hover == Some(Part::Tool(i)) {
            let drawn = Rect::new(
                r.x + vergence_look::BUTTON_INSET_X,
                r.y + vergence_look::BUTTON_INSET_Y,
                r.w - 2.0 * vergence_look::BUTTON_INSET_X,
                r.h - 2.0 * vergence_look::BUTTON_INSET_Y,
            );
            scene.fill_rounded(drawn, RADIUS, shape_hover);
        }
        let mark = if enabled { ink } else { Color::rgba(ink.r, ink.g, ink.b, FAINT) };
        if let ToolIcon::Tool(icon) = what {
            // As the toolbar draws it, a 16-point icon; one that is on in the
            // accent with white, as a toolbar's chosen tool.
            let on = look.tools_on.get(i).copied().unwrap_or(false);
            let mark = if on {
                let drawn = Rect::new(
                    r.x + vergence_look::BUTTON_INSET_X,
                    r.y + vergence_look::BUTTON_INSET_Y,
                    r.w - 2.0 * vergence_look::BUTTON_INSET_X,
                    r.h - 2.0 * vergence_look::BUTTON_INSET_Y,
                );
                scene.fill_rounded(drawn, RADIUS, look.accent);
                if enabled { Color::rgb(255, 255, 255) } else { Color::rgba(255, 255, 255, FAINT) }
            } else {
                mark
            };
            icons::draw(scene, icon, *r, ICON_SIZE.min(r.h - 4.0), mark, look.accent, !enabled);
            continue;
        }
        if what == ToolIcon::Label {
            // A text button: shaded at rest while the window has the keyboard, its name centered.
            let drawn = Rect::new(
                r.x + vergence_look::BUTTON_INSET_X,
                r.y + vergence_look::BUTTON_INSET_Y,
                r.w - 2.0 * vergence_look::BUTTON_INSET_X,
                r.h - 2.0 * vergence_look::BUTTON_INSET_Y,
            );
            if look.focused && !(enabled && look.hover == Some(Part::Tool(i))) {
                scene.fill_rounded(drawn, RADIUS, shape_rest);
            }
            if let (Some(face), Some(name)) = (look.font, look.tool_names.get(i)) {
                let w = fonts.layout(face, look.font_size, name).1;
                let m = fonts.metrics(face, look.font_size);
                let baseline = r.y + ((r.h - (m.ascent + m.descent)) / 2.0 + m.ascent).round() - 1.0;
                scene.push_clip(drawn, 0.0);
                text(
                    scene,
                    fonts,
                    face,
                    look.font_size,
                    mark,
                    Point::new((r.x + (r.w - w) / 2.0).max(drawn.x + 4.0), baseline),
                    name,
                );
                scene.pop_clip();
            }
            continue;
        }
        tool_icon(scene, r, what, 12.0, mark);
    }
    if let (Some(row), Some(named)) = (&layout.named, &look.named) {
        draw_named(scene, fonts, row, named, look, layout.sizes.bar_h, ink);
        return;
    }
    if let (Some(room), Some(face)) = (&layout.title, look.font)
        && room.w > 10.0
    {
        // The title, on the tabs' line, cut where its room ends. A superuser's
        // window wears it as a red tab does: white on the alarm red, in a tab's
        // shape just wide enough for it.
        let mut at = room.x;
        let title_ink = if look.root {
            let width = fonts.layout(face, look.font_size, look.title).1;
            let pad = 12.0;
            tab_shape(scene, &Rect::new(room.x, room.y, (width + 2.0 * pad).min(room.w), room.h), color(l.alert));
            at += pad;
            Color::rgb(255, 255, 255)
        } else {
            ink
        };
        scene.push_clip(
            if look.root { Rect::new(at, room.y, (room.x + room.w - at - 8.0).max(0.0), room.h) } else { *room },
            0.0,
        );
        let (face, size, title_ink) = match look.brand {
            Some(b) if !look.root => (b, brand_size(layout.sizes.bar_h), color(l.ink)),
            _ => (face, look.font_size, title_ink),
        };
        let m = fonts.metrics(face, size);
        let baseline = room.y + ((room.h - (m.ascent + m.descent)) / 2.0 + m.ascent).round() - 1.0;
        let first = look.title.chars().next().map_or(0, char::len_utf8);
        match look.lead.filter(|_| look.brand.is_some() && !look.root && first > 0) {
            Some(lead) => {
                let (head, rest) = look.title.split_at(first);
                text(scene, fonts, face, size, lead, Point::new(at, baseline), head);
                let w = fonts.layout(face, size, head).1;
                text(scene, fonts, face, size, title_ink, Point::new(at + w, baseline), rest);
            }
            None => {
                let room = if look.root { room.x + room.w - at - 8.0 } else { room.w };
                let title = fit(fonts, face, size, look.title, room);
                text(scene, fonts, face, size, title_ink, Point::new(at, baseline), &title);
            }
        }
        scene.pop_clip();
    }
}

/// The alpha of a word that is not the one in front, and of the note: quieter,
/// and still read easily on either style's ground.
const QUIET: u8 = 178;

/// A name, its words and its note. Views have a line under the open one, on
/// the bar's edge, and a fainter one under the pointer; steps have a box
/// behind the current one, and never answer the pointer.
fn draw_named(
    scene: &mut Scene,
    fonts: &mut Fonts,
    row: &NamedRow,
    named: &NamedLook,
    look: &Look,
    bar_h: f32,
    ink: Color,
) {
    let Some(plain) = look.font else { return };
    let quiet = Color::rgba(ink.r, ink.g, ink.b, QUIET);
    let line = |fonts: &mut Fonts, face, size, r: &Rect| {
        let m = fonts.metrics(face, size);
        r.y + ((r.h - (m.ascent + m.descent)) / 2.0 + m.ascent).round() - 1.0
    };
    // One line for all of them, whatever their sizes: the words'.
    let baseline = line(fonts, plain, look.font_size, &row.name);
    if row.name.w > 10.0 {
        let face = named.bold.unwrap_or(plain);
        let name = fit(fonts, face, NAME_SIZE, named.name, row.name.w);
        text(scene, fonts, face, NAME_SIZE, ink, Point::new(row.name.x, baseline), &name);
    }
    for (i, (r, word)) in row.words.iter().zip(named.words).enumerate() {
        if r.w <= 0.0 {
            continue;
        }
        let here = named.at == Some(i);
        let hovered = row.views && look.hover == Some(Part::Tab(i));
        if here && !row.views {
            let drawn =
                Rect::new(r.x, r.y + vergence_look::BUTTON_INSET_Y, r.w, r.h - 2.0 * vergence_look::BUTTON_INSET_Y);
            scene.fill_rounded(drawn, RADIUS, shape(look.bar.shape, look.bar.shape_rest));
        }
        let face = if here { named.semibold.unwrap_or(plain) } else { plain };
        let word = fit(fonts, face, look.font_size, word, r.w - WORD_PAD);
        let w = fonts.layout(face, look.font_size, &word).1;
        let x = r.x + ((r.w - w) / 2.0).round();
        let word_ink = if here || hovered { ink } else { quiet };
        text(scene, fonts, face, look.font_size, word_ink, Point::new(x, baseline), &word);
        if row.views && (here || hovered) {
            let under = if here { ink } else { shape(look.bar.shape, look.bar.shape_hover) };
            scene.fill(Rect::new(x - 5.0, bar_h - WORD_LINE, w + 10.0, WORD_LINE), under);
        }
    }
    if row.note.w > 0.0 {
        let note = fit(fonts, plain, NOTE_SIZE, named.note, row.note.w);
        let w = fonts.layout(plain, NOTE_SIZE, &note).1;
        let x = row.note.x + (row.note.w - w).max(0.0);
        text(scene, fonts, plain, NOTE_SIZE, quiet, Point::new(x, baseline), &note);
    }
}

/// The alpha of a dragged tab's title left in its slot.
pub const FAINT: u8 = 90;
/// The insertion line's width, in points.
pub const GAP_LINE: f32 = 3.0;

/// Where the line goes that shows a tab landing before tab `before` of the
/// row (`before` == the count: after the last): its middle, in the window's
/// points; None with no tabs.
pub fn gap_x(layout: &Layout, before: usize) -> Option<f32> {
    let last = layout.tabs.last()?;
    Some(match layout.tabs.get(before) {
        Some(t) if before == 0 => t.x - 2.0,
        Some(t) => {
            let prev = &layout.tabs[before - 1];
            (prev.x + prev.w + t.x) / 2.0
        }
        None => last.x + last.w + 2.0,
    })
}

/// A drag of tab `from` landing at `to` ([`Landing::At`], counted with the
/// dragged tab out of the row): before which tab of the row as it stands the
/// line goes. None: its own place, nothing moves.
pub fn gap_of(from: usize, to: usize) -> Option<usize> {
    match to.cmp(&from) {
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Less => Some(to),
        std::cmp::Ordering::Greater => Some(to + 1),
    }
}

/// The ghost of a dragged tab: the tab, `w` by `h`, in `fill` with its title
/// in `ink`, for the server to draw under the pointer.
#[allow(clippy::too_many_arguments)]
pub fn draw_ghost(
    scene: &mut Scene,
    fonts: &mut Fonts,
    w: f32,
    h: f32,
    title: &str,
    font: Option<FaceId>,
    font_size: f32,
    fill: Color,
    ink: Color,
) {
    scene.fill_rounded(Rect::new(0.0, 0.0, w, h), RADIUS, fill);
    if let Some(face) = font
        && w > 30.0
    {
        scene.push_clip(Rect::new(12.0, 0.0, w - 20.0, h), 0.0);
        let m = fonts.metrics(face, font_size);
        let baseline = ((h - (m.ascent + m.descent)) / 2.0 + m.ascent).round() - 1.0;
        text(scene, fonts, face, font_size, ink, Point::new(12.0, baseline), title);
        scene.pop_clip();
    }
}

/// How far a press on a tab moves before it is a drag, in points.
pub const DRAG_START: f32 = 6.0;
/// How far beyond the bar (above, below, or past the window's sides) a
/// dragged tab goes before it would leave the window, in points.
pub const DETACH: f32 = 30.0;

/// A tab being dragged: which one, and where along it the pointer took hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabDrag {
    pub tab: usize,
    grab: f32,
}

/// Where a dragged tab would go if let go now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// To this place in the row (counted with the dragged tab taken out
    /// first, so its own place means no change).
    At(usize),
    /// Out of the window: a window of its own, or another window's bar.
    Outside,
}

impl TabDrag {
    /// A drag of `tab` taken hold of at `x` (the window's points).
    pub fn new(layout: &Layout, tab: usize, x: f32) -> TabDrag {
        let left = layout.tabs.get(tab).map_or(x, |r| r.x);
        TabDrag { tab, grab: x - left }
    }

    /// Where the dragged tab's left edge is drawn with the pointer at `x`:
    /// with the pointer, kept within the row of tabs.
    /// Where along the tab the pointer took hold, from its left edge.
    pub fn grab(&self) -> f32 {
        self.grab
    }

    pub fn drawn_x(&self, layout: &Layout, x: f32) -> f32 {
        // The tabs in the row: those scrolled out of it have no width, at its
        // start, and would hold a dragged tab there.
        let row = layout.in_row();
        let (Some(first), Some(last)) = (layout.tabs.get(row.start), layout.tabs.get(row.end.wrapping_sub(1))) else {
            return x - self.grab;
        };
        (x - self.grab).clamp(first.x, last.x.max(first.x))
    }

    /// Where it would land if let go at (`x`, `y`) of a window `width` wide.
    pub fn landing(&self, layout: &Layout, width: f32, x: f32, y: f32) -> Landing {
        if y < -DETACH || y > layout.sizes.bar_h + DETACH || x < -DETACH || x > width + DETACH {
            return Landing::Outside;
        }
        let Some(me) = layout.tabs.get(self.tab) else { return Landing::At(0) };
        let center = self.drawn_x(layout, x) + me.w / 2.0;
        // A tab that was before the dragged one stays before it until the
        // dragged one's middle is past its middle; one that was after comes
        // before it as soon as the middles meet (at the ends of the row they do).
        // Those scrolled out of the row are where they are in the order:
        // before it all before, after it none.
        let row = layout.in_row();
        let before = layout
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, r)| {
                let mid = r.x + r.w / 2.0;
                *i != self.tab
                    && (*i < row.start
                        || (row.contains(i) && ((*i < self.tab && mid < center) || (*i > self.tab && mid <= center))))
            })
            .count();
        Landing::At(before)
    }
}

/// Move one item of a list to another place (a tab's new place, as
/// [`Landing::At`] counts it).
pub fn reorder<T>(items: &mut Vec<T>, from: usize, to: usize) {
    if from < items.len() {
        let item = items.remove(from);
        items.insert(to.min(items.len()), item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A title that fits is kept whole; a longer one is cut at a character and ends in "…",
    /// within the room; with no room for a letter, "…" alone.
    #[test]
    fn a_long_title_ends_in_an_ellipsis() {
        let mut fonts = Fonts::system();
        let face = fonts.face("sans-serif", 400, false).expect("a sans-serif face");
        let size = 13.0;
        let short = "Docs";
        assert_eq!(fit(&mut fonts, face, size, short, 200.0), short);
        let long = "Phys.org - News and Articles on Science and Technology";
        let cut = fit(&mut fonts, face, size, long, 150.0);
        assert!(cut.ends_with('…') && cut.len() < long.len(), "{cut}");
        assert!(fonts.layout(face, size, &cut).1 <= 150.0);
        assert!(long.starts_with(cut.trim_end_matches('…')));
        assert!(!cut.trim_end_matches('…').ends_with(' '), "no space before the …");
        assert_eq!(fit(&mut fonts, face, size, "ééééé ünïcødé", 1.0), "…");
    }

    #[test]
    fn too_many_tabs_scroll_and_the_front_one_shows() {
        let (l, r) = (vec![WinButton::Close], vec![WinButton::AppMenu]);
        // A few: all in the row, no arrows.
        let few = Layout::sized(1100.0, 5, 0, &l, &r, STANDARD);
        assert!(few.scroll_back.is_none() && few.list.is_none());
        assert_eq!(few.visible, 5);
        // Forty: they stop at the floor, the row scrolls, the front one in it.
        let many = Layout::sized(1100.0, 40, 39, &l, &r, STANDARD);
        assert!(many.scroll_back.is_some() && many.scroll_on.is_some() && many.list.is_some());
        assert!(many.visible < 40 && many.visible > 1);
        assert!(many.tabs[39].w >= TAB_FLOOR, "the front tab is in the row and readable");
        assert_eq!(many.tabs[0].w, 0.0, "the first is scrolled out");
        assert_eq!(many.first + many.visible, 40);
        // Everything inside the bar, + included.
        assert!(many.plus.x + many.plus.w <= 1100.0);
        // Scrolled to the start: the first in, the arrows and list hit.
        let start = Layout::scrolled(1100.0, 40, 39, Some(0), &l, &r, STANDARD);
        assert!(start.tabs[0].w > 0.0 && start.tabs[39].w == 0.0);
        let b = start.scroll_back.unwrap();
        assert_eq!(start.at(b.x + 2.0, b.y + 2.0), Some(Part::ScrollBack));
        let t = start.list.unwrap();
        assert_eq!(start.at(t.x + 2.0, t.y + 2.0), Some(Part::TabList));
        assert_eq!(Layout::tabs_fit(1100.0, 40, &l, &r, STANDARD), start.visible);
    }

    /// Each size of controls lays the bar out at its own proportions, and
    /// what is under a point follows: a Large bar's tab is hit lower down.
    #[test]
    fn a_bar_is_laid_out_at_its_size_of_controls() {
        for z in [COMPACT, STANDARD, LARGE] {
            let l = Layout::sized(900.0, 3, 0, &LEFT, &[], z);
            assert_eq!(l.sizes, z);
            assert_eq!(l.tabs[0].y + l.tabs[0].h, z.bar_h, "tabs stand on the bar's bottom edge");
            assert_eq!(l.buttons[0].1.w, z.button_w);
            assert_eq!(l.buttons[0].1.x, z.side);
            assert!(l.at(450.0, z.bar_h - 1.0).is_some());
            assert_eq!(l.at(450.0, z.bar_h + 1.0), None);
        }
        let large = Layout::sized(900.0, 2, 0, &LEFT, &[], LARGE);
        assert_eq!(
            large.at(large.tabs[0].x + 50.0, STANDARD.bar_h + 2.0),
            Some(Part::Tab(0)),
            "below a Standard bar's bottom, still a Large tab"
        );
        assert_eq!(Sizes::of(0), COMPACT);
        assert_eq!(Sizes::of(1), STANDARD);
        assert_eq!(Sizes::of(2), LARGE);
        assert_eq!(Sizes::of(9), STANDARD);
    }

    #[test]
    fn light_is_read_from_the_appearance_section() {
        assert!(color_scheme_light("[wallpaper]\nmode = \"fill\"\n[appearance]\ncolor-scheme = \"light\"\n"));
        assert!(!color_scheme_light("[appearance]\ncolor-scheme = \"dark\"\n"));
        assert!(!color_scheme_light("[appearance]\ncolor-scheme = \"default\"\n"));
        assert!(!color_scheme_light("[other]\ncolor-scheme = \"light\"\n"));
        assert!(!color_scheme_light(""));
    }

    const LEFT: [WinButton; 2] = [WinButton::Close, WinButton::Minimize];

    /// Icon buttons start after the window's buttons on the left; a text
    /// button stands at the far end, before those on the right, and the
    /// title has the room between; a bar too narrow leaves the text button out.
    #[test]
    fn a_text_button_stands_at_the_far_end() {
        let w = label_width("Open with Reader");
        let l = Layout::tools_sized(800.0, &[WinButton::Close], &[], STANDARD, 0.0, &[None, Some(w)]);
        assert!(l.tools[0].x >= l.buttons[0].1.x + l.buttons[0].1.w, "the icon after Close");
        assert_eq!(l.tools[1].x + l.tools[1].w, 800.0 - STANDARD.side, "the text button at the right edge");
        let title = l.title.unwrap();
        assert!(title.x + title.w <= l.tools[1].x, "the title before it");
        assert_eq!(l.at(l.tools[1].x + 5.0, l.tools[1].y + 5.0), Some(Part::Tool(1)));
        let right = Layout::tools_sized(800.0, &[], &[WinButton::Close], STANDARD, 0.0, &[Some(w)]);
        let close = right.buttons[0].1;
        assert!(right.tools[0].x + right.tools[0].w <= close.x, "before Close on the right");
        let narrow = Layout::tools_sized(120.0, &[WinButton::Close], &[], STANDARD, 0.0, &[Some(w)]);
        assert_eq!(narrow.tools[0].w, 0.0, "no room: left out");
    }

    /// The insertion line: between two tabs' edges, before the first, after
    /// the last; a landing at its own place shows none.
    #[test]
    fn the_insertion_line_stands_between_tabs() {
        let l = Layout::new(900.0, 3, 0, &LEFT, &[]);
        let (a, b) = (l.tabs[0], l.tabs[1]);
        let mid = gap_x(&l, 1).unwrap();
        assert!(mid >= a.x + a.w && mid <= b.x, "{mid} between {} and {}", a.x + a.w, b.x);
        assert!(gap_x(&l, 0).unwrap() < a.x);
        let last = l.tabs[2];
        assert!(gap_x(&l, 3).unwrap() > last.x + last.w);
        assert_eq!(gap_x(&Layout::new(900.0, 0, 0, &LEFT, &[]), 0), None);
        assert_eq!(gap_of(1, 1), None);
        assert_eq!(gap_of(2, 0), Some(0), "to the front: before the first");
        assert_eq!(gap_of(0, 2), Some(3), "first to last of three: after the last");
        assert_eq!(gap_of(0, 1), Some(2), "one along: after the next one");
    }

    #[test]
    fn the_layout_string_says_which_side() {
        assert_eq!(decoration_layout("close,minimize:"), (vec![WinButton::Close, WinButton::Minimize], vec![]));
        assert_eq!(
            decoration_layout(":minimize,maximize,close"),
            (vec![], vec![WinButton::Minimize, WinButton::Maximize, WinButton::Close])
        );
        assert_eq!(decoration_layout("menu:close"), (vec![], vec![WinButton::Close]));
        assert_eq!(decoration_layout("close"), (vec![], vec![WinButton::Close]));
        assert_eq!(decoration_layout("appmenu:close"), (vec![WinButton::AppMenu], vec![WinButton::Close]));
    }

    #[test]
    fn the_app_button_goes_opposite_the_controls_unless_the_layout_places_it() {
        use WinButton::*;
        // Controls on the left: far right. On the right: far left (Windows 95's place).
        assert_eq!(
            with_app_menu(decoration_layout("close,minimize,maximize:")),
            (vec![Close, Minimize, Maximize], vec![AppMenu])
        );
        assert_eq!(
            with_app_menu(decoration_layout(":minimize,maximize,close")),
            (vec![AppMenu], vec![Minimize, Maximize, Close])
        );
        // Both sides, or none: far right.
        assert_eq!(with_app_menu(decoration_layout("close:minimize")), (vec![Close], vec![Minimize, AppMenu]));
        assert_eq!(with_app_menu((vec![], vec![])), (vec![], vec![AppMenu]));
        // Where the layout says, once.
        assert_eq!(with_app_menu(decoration_layout("close,appmenu:")), (vec![Close, AppMenu], vec![]));
        assert_eq!(without_app_menu(decoration_layout("appmenu:close")), (vec![], vec![Close]));
        // It is wider than a button, and the room for tabs shrinks by it.
        let (l, r) = with_app_menu(decoration_layout("close,minimize,maximize:"));
        let lay = Layout::new(800.0, 1, 0, &l, &r);
        let (_, app) = lay.buttons.iter().find(|(b, _)| *b == AppMenu).unwrap();
        assert_eq!(app.w, BUTTON_W + 14.0);
        assert_eq!(app.x + app.w, 800.0 - SIDE);
        assert_eq!(lay.at(app.x + 5.0, 20.0), Some(Part::Button(AppMenu)));
        assert_eq!(decoration_layout(""), (vec![], vec![]));
        assert_eq!(
            layout_setting("[settings]\n\"Gtk/DecorationLayout\" = \"close,minimize:\"\n").as_deref(),
            Some("close,minimize:")
        );
        assert_eq!(layout_setting("[settings]\n\"Gtk/FontName\" = \"Sans 10\"\n"), None);
    }

    #[test]
    fn plus_is_always_in_the_window() {
        for width in [1264.0, 820.0, 500.0, 320.0] {
            for count in 1..=40 {
                let l = Layout::new(width, count, 0, &LEFT, &[]);
                assert_eq!(l.tabs.len(), count);
                let shown: Vec<&Rect> = l.tabs.iter().filter(|t| t.w > 0.0).collect();
                let narrow = shown[0].w <= TAB_MIN;
                assert!(
                    narrow || l.plus.x + l.plus.w <= width - SIDE + 0.01,
                    "{count} tabs in {width}: + ends at {}",
                    l.plus.x + l.plus.w
                );
                assert!(shown.windows(2).all(|t| t[0].x + t[0].w <= t[1].x), "tabs do not overlap");
            }
        }
        // The stress test's case: seven tabs in the 4K window, all with room for a title.
        let l = Layout::new(1264.0, 7, 6, &LEFT, &[]);
        assert!(l.tabs[0].w > 150.0 && l.plus.x + l.plus.w < 1264.0, "tab width {}", l.tabs[0].w);
        // One tab is no wider than a tab should be.
        assert_eq!(Layout::new(1264.0, 1, 0, &LEFT, &[]).tabs[0].w, TAB_W);
    }

    #[test]
    fn tabs_scrolled_out_of_the_row_count_where_they_are_in_a_drag_and_a_drop() {
        let (l, r) = (vec![WinButton::Close], vec![WinButton::AppMenu]);
        // Ten tabs in a row that holds a few, scrolled to start at the third.
        let row = Layout::scrolled(700.0, 10, 2, Some(2), &l, &r, STANDARD);
        let held = row.in_row();
        assert_eq!(held.start, 2);
        assert!(held.len() < 10 && held.len() > 1, "{held:?}");
        // A tab dropped at the row's start joins after the two before it.
        let first = row.tabs[2];
        assert_eq!(row.joins_at(first.x + 1.0), 2);
        assert_eq!(row.joins_at(first.x + first.w * 0.75), 3);
        // The first in the row, pulled a little right: its own place, not the end.
        let drag = TabDrag::new(&row, 2, first.x + 10.0);
        assert_eq!(drag.landing(&row, 700.0, first.x + 20.0, 10.0), Landing::At(2));
        // Pulled left of the row's start it stays within the row.
        assert!(drag.drawn_x(&row, first.x - 200.0) >= first.x);
        // The last in the row, pulled past the next: one on.
        let last = held.end - 1;
        let t = row.tabs[last];
        let drag = TabDrag::new(&row, last, t.x + 10.0);
        let next_mid = row.tabs[last - 1].x + row.tabs[last - 1].w / 2.0;
        assert_eq!(drag.landing(&row, 700.0, next_mid - t.w / 2.0 + 10.0 - 1.0, 10.0), Landing::At(last - 1));
    }

    #[test]
    fn in_a_narrow_window_the_grab_space_gives_way_before_the_row_runs_under_the_buttons() {
        for z in [COMPACT, STANDARD, LARGE] {
            for layout in ["close,minimize,maximize:", ":minimize,maximize,close"] {
                let (left, right) = with_app_menu(decoration_layout(layout));
                // Down to Terminal's least width (320): the arrows go, then the tab
                // narrows. Narrower, at Large, the buttons and the + alone fill the bar.
                for width in [320.0, 340.0, 360.0, 400.0, 440.0, 500.0] {
                    for count in [1, 2, 5] {
                        let l = Layout::sized(width, count, 0, &left, &right, z);
                        let row_end = l.plus.x + l.plus.w;
                        let row_start = l.scroll_back.unwrap_or(l.tabs[l.first]).x;
                        for (_, b) in &l.buttons {
                            let apart = b.x >= row_end || b.x + b.w <= row_start;
                            assert!(apart, "{layout} {width} {count}: button {b:?}, row {row_start}..{row_end}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_row_lays_out_lead_middle_and_trail_between_the_window_buttons() {
        let (l, r) = (vec![WinButton::Close], vec![WinButton::Minimize, WinButton::Maximize]);
        let menu = label_width("Lyrics");
        let z = STANDARD;
        for tabs in [None, Some(RowTabs { count: 3, shown: 1, first: None, plus: true })] {
            let row = Layout::row_sized(900.0, &l, &r, z, 0.0, &[None, None], &[Some(menu), None], tabs);
            let close = row.buttons[0].1;
            let minimize = row.buttons.iter().find(|(b, _)| *b == WinButton::Minimize).unwrap().1;
            let t = &row.tools;
            assert_eq!(t.len(), 4, "lead then trail");
            assert!(t[0].x >= close.x + close.w && t[1].x > t[0].x, "the lead after Close, in order");
            assert!(t[2].x < t[3].x, "the trail in order");
            assert!(t[3].x + t[3].w <= minimize.x, "the trail before the window's buttons");
            assert_eq!(row.at(t[2].x + 4.0, t[2].y + 4.0), Some(Part::Tool(2)));
            let (from, to) = (t[1].x + t[1].w, t[2].x);
            match tabs {
                Some(_) => {
                    let grab = Layout::grab_width(&z);
                    assert!(row.tabs[0].x >= from + grab, "room to grab after the lead");
                    assert!(row.plus.x + row.plus.w + grab <= to, "and before the trail");
                    assert_eq!(row.at(row.tabs[2].x + 30.0, row.tabs[2].y + 5.0), Some(Part::Tab(2)));
                    assert_eq!(row.at(to - grab / 2.0, z.bar_h / 2.0), Some(Part::Bar), "the grab space is bar");
                }
                None => {
                    let title = row.title.unwrap();
                    assert!(title.x >= from && title.x + title.w <= to, "the title between");
                }
            }
        }
        // Controls on the right: the lead from the left edge, `from` in.
        let row = Layout::row_sized(900.0, &[], &[WinButton::Close], z, 220.0, &[None], &[], None);
        assert_eq!(row.tools[0].x, 220.0 + z.side, "from the sidebar's edge");
    }

    #[test]
    fn centered_tools_sit_on_the_window_middle_then_move_toward_the_lead_then_drop() {
        let (left, right) =
            (vec![WinButton::Close, WinButton::Minimize, WinButton::Maximize], vec![WinButton::AppMenu]);
        let z = STANDARD;
        let middle = vec![None; 5];
        let gaps = [false, false, false, true, false, false, false];
        let at = |width: f32| Layout::row_centered(width, &left, &right, z, 0.0, &[None], &middle, &[None], &gaps);
        let wide = at(1200.0);
        assert!(wide.title.is_none(), "no title with centered tools");
        assert_eq!(wide.tools.len(), 7, "lead, the five, trail");
        let group = &wide.tools[1..6];
        let (a, b) = (group[0].x, group[4].x + group[4].w);
        assert!(((a + b) / 2.0 - 600.0).abs() <= 1.0, "centered on the window: {a}..{b}");
        assert!(group[2].x - (group[1].x + group[1].w) > z.gap, "a group's gap kept");
        assert!(wide.tools[6].w > 0.0 && wide.tools[6].x > b, "the trail after them");
        // Narrower: the group against the lead, all still in.
        let narrow = at(520.0);
        let lead_end = narrow.tools[0].x + narrow.tools[0].w;
        assert!(narrow.tools[1..6].iter().all(|r| r.w > 0.0), "all five fit");
        assert!(narrow.tools[1].x >= lead_end + z.gap, "after the lead");
        assert!(narrow.tools[1].x < (520.0 - 5.0 * z.button_w) / 2.0, "moved toward the lead");
        // Narrower still: the last tools left out, never over the trail.
        let tight = at(380.0);
        assert!(tight.tools[5].w == 0.0, "the last tool left out");
        let trail = tight.tools[6];
        assert!(tight.tools[1..6].iter().filter(|r| r.w > 0.0).all(|r| r.x + r.w <= trail.x || trail.w == 0.0));
        assert_eq!(wide.at(300.0, 18.0), Some(Part::Bar), "room to take hold of it");
    }

    /// With room for it, a note is written whole: the room is a guess from its
    /// letters, and the letters drawn are the desktop's font's.
    #[test]
    fn a_note_with_room_is_not_cut() {
        let mut fonts = Fonts::system();
        let faces: Vec<_> = ["Inter", "sans-serif"].iter().filter_map(|f| fonts.face(f, 400, false)).collect();
        assert!(!faces.is_empty(), "a sans-serif face");
        for note in
            ["BD-RW BDR-209D", "BD-RW BDR-209D \u{b7} no disc", "BD-RW BDR-209D \u{b7} offset +667", "WWW MMM 100%"]
        {
            let parts = NamedParts { name: "Deadwax", words: &[], views: false, note };
            let l = Layout::row_named(1200.0, &[], &[WinButton::Close], STANDARD, 0.0, &[], &[], &[], parts);
            let room = l.named.unwrap().note.w;
            for face in &faces {
                assert_eq!(fit(&mut fonts, *face, NOTE_SIZE, note, room), note, "in {room}");
            }
        }
    }

    #[test]
    fn a_name_its_words_and_a_note_give_way_in_order() {
        let right = [WinButton::Minimize, WinButton::Maximize, WinButton::Close];
        let words: Vec<String> = ["Disc", "Rip", "Intake"].map(String::from).to_vec();
        let at = |width: f32, views| {
            let parts = NamedParts { name: "Deadwax", words: &words, views, note: "BD-RW BDR-209D \u{b7} offset +667" };
            Layout::row_named(width, &[], &right, STANDARD, 0.0, &[], &[], &[], parts)
        };
        let wide = at(900.0, true);
        let row = wide.named.clone().unwrap();
        assert!(row.name.x + row.name.w <= row.words[0].x && row.words[0].x + row.words[0].w <= row.words[1].x);
        assert!(row.words[2].x + row.words[2].w + Layout::grab_width(&STANDARD) <= row.note.x);
        let mid = |r: &Rect| r.x + r.w / 2.0;
        assert_eq!(wide.at(mid(&row.words[1]), 20.0), Some(Part::Tab(1)), "a view is pressed");
        assert_eq!(wide.at(mid(&row.name), 20.0), Some(Part::Bar), "the name moves the window");
        assert_eq!(wide.at(mid(&row.note), 20.0), Some(Part::Bar), "the note too");
        let steps = at(900.0, false);
        assert!(steps.tabs.is_empty());
        assert_eq!(steps.at(mid(&row.words[1]), 20.0), Some(Part::Bar), "a step only shows");
        assert_eq!(steps.named.unwrap().words, row.words);
        // Narrower and narrower: the note goes, then the name; nothing overlaps.
        let mut gone = Vec::new();
        for width in (120..900).rev() {
            let l = at(width as f32, true);
            let r = l.named.clone().unwrap();
            let first_button = l.buttons.iter().map(|(_, b)| b.x).fold(f32::MAX, f32::min);
            for w in r.words.iter().filter(|w| w.w > 0.0) {
                assert!(w.x + w.w + Layout::grab_width(&STANDARD) <= first_button, "room to take hold at {width}");
                assert!(r.note.w == 0.0 || w.x + w.w < r.note.x, "over the note at {width}");
            }
            for (what, there) in [("note", r.note.w > 0.0), ("name", r.name.w > 0.0), ("words", r.words[2].w > 0.0)] {
                if !there && !gone.contains(&what) {
                    gone.push(what);
                }
            }
        }
        assert_eq!(gone, ["note", "name", "words"]);
    }

    #[test]
    fn a_row_of_fixed_views_has_no_plus_and_its_tabs_no_close() {
        let z = STANDARD;
        let shape = |plus| Some(RowTabs { count: 3, shown: 0, first: None, plus });
        let with = Layout::row_sized(900.0, &[WinButton::Close], &[], z, 0.0, &[], &[], shape(true));
        let mut without = Layout::row_sized(900.0, &[WinButton::Close], &[], z, 0.0, &[], &[], shape(false));
        assert!(with.plus.w > 0.0 && without.plus.w == 0.0, "no +");
        assert!(without.tabs[2].w >= with.tabs[2].w, "its room goes to the tabs");
        assert_ne!(without.at(without.plus.x + 1.0, without.plus.y + 2.0), Some(Part::Plus));
        without.mark_closable(&[false, true, false]);
        assert!(without.closes[0].is_none() && without.closes[1].is_some() && without.closes[2].is_none());
    }

    #[test]
    fn a_narrow_row_leaves_out_what_does_not_fit_rather_than_overlap() {
        let z = STANDARD;
        let row = Layout::row_sized(
            200.0,
            &[WinButton::Close],
            &[],
            z,
            0.0,
            &[None, None, None],
            &[Some(label_width("A long label")), Some(label_width("Another one"))],
            Some(RowTabs { count: 4, shown: 0, first: None, plus: true }),
        );
        let drawn: Vec<&Rect> = row.tools.iter().filter(|r| r.w > 0.0).collect();
        for (i, a) in drawn.iter().enumerate() {
            assert!(a.x + a.w <= 200.0, "inside the bar");
            for b in &drawn[i + 1..] {
                assert!(a.x + a.w <= b.x || b.x + b.w <= a.x, "no two overlap");
            }
        }
        assert!(drawn.len() < 5, "something gave way");
        assert!(row.tools.iter().filter(|r| r.w == 0.0).all(|r| row.at(r.x, r.y + 2.0) != Some(Part::Tool(0))));
    }

    #[test]
    fn half_a_window_button_of_bar_is_kept_at_each_end_of_the_tabs() {
        for z in [COMPACT, STANDARD, LARGE] {
            for layout in ["close,minimize,maximize:", ":minimize,maximize,close"] {
                let (left, right) = with_app_menu(decoration_layout(layout));
                for count in [1, 3, 12, 40] {
                    let l = Layout::sized(900.0, count, 0, &left, &right, z);
                    let inner = |side: bool| {
                        l.buttons
                            .iter()
                            .filter(|(_, r)| (r.x < 450.0) == side)
                            .map(|(_, r)| if side { r.x + r.w } else { r.x })
                            .fold(
                                if side { 0.0f32 } else { 900.0f32 },
                                |a: f32, b: f32| if side { a.max(b) } else { a.min(b) },
                            )
                    };
                    let row_start = l.scroll_back.unwrap_or(l.tabs[l.first]).x;
                    let row_end = l.plus.x + l.plus.w;
                    assert!(
                        row_start - inner(true) >= Layout::grab_width(&z),
                        "{layout} {count}: {row_start} after {}",
                        inner(true)
                    );
                    assert!(
                        inner(false) - row_end >= Layout::grab_width(&z),
                        "{layout} {count}: {row_end} before {}",
                        inner(false)
                    );
                    // Bare bar there: it moves the window.
                    let y = l.plus.y + 2.0;
                    let half = Layout::grab_width(&z) / 2.0;
                    assert_eq!(l.at(row_start - half, y), Some(Part::Bar), "{layout} {count}");
                    assert_eq!(l.at(row_end + half, y), Some(Part::Bar), "{layout} {count}");
                }
            }
        }
    }

    #[test]
    fn a_tabs_close_is_on_the_side_the_windows_controls_are() {
        use WinButton::{AppMenu, Close, Maximize, Minimize};
        assert!(controls_on_left(&[Close, Minimize], &[AppMenu]));
        // On the right, the app button alone on the left: not the controls.
        assert!(!controls_on_left(&[AppMenu], &[Minimize, Close]));
        assert!(!controls_on_left(&[], &[Minimize, Maximize, Close]));
        // Close on one side and the others on the other: where Close is.
        assert!(controls_on_left(&[Close], &[Minimize, Maximize]));
        assert!(!controls_on_left(&[Minimize], &[Close]));
        // No Close at all: where the others are; nothing but the app button: not on the left.
        assert!(controls_on_left(&[Minimize], &[AppMenu]));
        assert!(!controls_on_left(&[AppMenu], &[]));
        assert!(!controls_on_left(&[], &[]));
        // And so the tabs: their close at the left end, or at the right.
        let l = Layout::new(820.0, 2, 0, &[Close, Minimize], &[AppMenu]);
        let (tab, close) = (l.tabs[1], l.closes[1].unwrap());
        assert!(l.controls_left && close.x < tab.x + tab.w / 2.0);
        let r = Layout::new(820.0, 2, 0, &[AppMenu], &[Minimize, Close]);
        let (tab, close) = (r.tabs[1], r.closes[1].unwrap());
        assert!(!r.controls_left && close.x > tab.x + tab.w / 2.0);
    }

    #[test]
    fn what_is_under_the_pointer() {
        let l = Layout::new(820.0, 3, 1, &LEFT, &[WinButton::Maximize]);
        assert_eq!(l.at(10.0, 20.0), Some(Part::Button(WinButton::Close)));
        assert_eq!(l.at(50.0, 20.0), Some(Part::Button(WinButton::Minimize)));
        assert_eq!(l.at(800.0, 20.0), Some(Part::Button(WinButton::Maximize)));
        let tab = l.tabs[1];
        assert_eq!(l.at(tab.x + tab.w / 2.0, 20.0), Some(Part::Tab(1)));
        // Buttons on the left: a tab's close is at its left end.
        assert!(l.controls_left);
        assert_eq!(l.at(tab.x + 10.0, 20.0), Some(Part::CloseTab(1)));
        assert_eq!(l.at(l.plus.x + 5.0, 20.0), Some(Part::Plus));
        assert_eq!(l.at(l.plus.x + l.plus.w + 16.0, 20.0), Some(Part::Bar));
        assert_eq!(l.at(tab.x + 5.0, 2.0), Some(Part::Bar), "above the tabs is bare bar");
        assert_eq!(l.at(400.0, BAR_H + 1.0), None, "below the bar is the terminal");
        // Buttons on the right: close at the tab's right end.
        let r = Layout::new(820.0, 2, 0, &[], &[WinButton::Minimize, WinButton::Maximize, WinButton::Close]);
        let tab = r.tabs[0];
        assert_eq!(r.at(tab.x + tab.w - 10.0, 20.0), Some(Part::CloseTab(0)));
        assert_eq!(r.at(815.0 - 10.0, 20.0), Some(Part::Button(WinButton::Close)));
    }

    #[test]
    fn a_narrow_window_scrolls_its_tabs_rather_than_crushing_them() {
        let l = Layout::new(500.0, 8, 3, &LEFT, &[]);
        assert!(l.list.is_some(), "more than fit: the row scrolls");
        assert!(l.tabs[3].w >= TAB_FLOOR && l.closes[3].is_some(), "the front tab readable, with its close");
        assert!(l.tabs.iter().filter(|t| t.w > 0.0).all(|t| t.w >= TAB_FLOOR));
    }

    #[test]
    fn a_bar_without_tabs_has_its_buttons_and_a_title() {
        let l = Layout::plain(640.0, &[], &[WinButton::Minimize, WinButton::Maximize, WinButton::Close]);
        assert!(l.tabs.is_empty() && l.plus.w == 0.0);
        let title = l.title.unwrap();
        let first_button = l.buttons.iter().map(|(_, r)| r.x).fold(f32::MAX, f32::min);
        assert!(
            title.x >= SIDE && title.x + title.w <= first_button,
            "the title's room ends before the buttons: {title:?}"
        );
        assert_eq!(l.at(title.x + 20.0, 20.0), Some(Part::Bar), "the title's room moves the window");
        assert_eq!(l.at(640.0 - SIDE - 5.0, 20.0), Some(Part::Button(WinButton::Close)));
        assert_eq!(l.at(300.0, BAR_H + 1.0), None);
        // Buttons on the left: the title starts after them.
        let l = Layout::plain(640.0, &LEFT, &[]);
        assert!(l.title.unwrap().x > 2.0 * BUTTON_W);
    }

    /// A superuser's window: its bar's ground is the alarm red, tabs or none,
    /// focused or not; anyone else's, the plain ground.
    #[test]
    fn a_superusers_window_has_a_red_bar() {
        let mut fonts = vergence_text::Fonts::new(vergence_text::db::FontDb::default());
        let l = vergence_look::bar_look(false);
        for focused in [true, false] {
            for root in [true, false] {
                let layout = Layout::plain(640.0, &[], &[WinButton::Close]);
                let look = Look {
                    bar: l,
                    frosted: false,
                    focused,
                    pane: Color::rgb(0, 0, 0),
                    pane_ink: Color::rgb(255, 255, 255),
                    font: None,
                    font_size: FONT_SIZE,
                    titles: &[],
                    alerts: &[],
                    edited: &[],
                    sounds: &[],
                    attention: &[],
                    accent: Color::rgb(114, 159, 207),
                    grants: &[],
                    title: "sudo",
                    shown: 0,
                    hover: None,
                    dragged: None,
                    tools: &[],
                    tool_names: &[],
                    tools_on: &[],
                    app_icon: None,
                    menu_open: false,
                    root,
                    brand: None,
                    lead: None,
                    named: None,
                };
                let mut scene = Scene::new(640.0, 60.0);
                draw(&mut scene, &mut fonts, &layout, &look);
                let want = match (root, focused) {
                    (true, true) => l.alert_ground,
                    (true, false) => l.alert_ground_off,
                    (false, true) => l.ground,
                    (false, false) => l.ground_off,
                };
                let ground = scene.commands.iter().find_map(|c| match c {
                    vergence_scene::Command::Fill { color, .. } => Some(*color),
                    _ => None,
                });
                assert_eq!(ground, Some(color(want)), "root {root}, focused {focused}");
            }
        }
    }

    fn five() -> Layout {
        Layout::new(1000.0, 5, 0, &[], &[WinButton::Close])
    }

    #[test]
    fn a_tab_dragged_past_its_neighbour_takes_its_place() {
        let l = five();
        let d = TabDrag::new(&l, 0, l.tabs[0].x + 10.0);
        // A small move: still first.
        assert_eq!(d.landing(&l, 1000.0, l.tabs[0].x + 30.0, 20.0), Landing::At(0));
        // Past the second tab's middle: second.
        let past = l.tabs[1].x + l.tabs[1].w / 2.0 + 15.0;
        assert_eq!(d.landing(&l, 1000.0, past, 20.0), Landing::At(1));
        // Far right, still in the bar: last.
        assert_eq!(d.landing(&l, 1000.0, 990.0, 20.0), Landing::At(4));
    }

    #[test]
    fn a_tab_dragged_left_goes_first_and_is_drawn_within_the_row() {
        let l = five();
        let d = TabDrag::new(&l, 3, l.tabs[3].x + 5.0);
        assert_eq!(d.landing(&l, 1000.0, 0.0, 20.0), Landing::At(0));
        assert_eq!(d.drawn_x(&l, -500.0), l.tabs[0].x);
        assert_eq!(d.drawn_x(&l, 5000.0), l.tabs[4].x);
    }

    #[test]
    fn a_tab_dragged_well_away_from_the_bar_leaves_the_window() {
        let l = five();
        let d = TabDrag::new(&l, 2, l.tabs[2].x + 5.0);
        assert_eq!(d.landing(&l, 1000.0, l.tabs[2].x, BAR_H + DETACH - 1.0), Landing::At(2));
        assert_eq!(d.landing(&l, 1000.0, l.tabs[2].x, BAR_H + DETACH + 1.0), Landing::Outside);
        assert_eq!(d.landing(&l, 1000.0, l.tabs[2].x, -DETACH - 1.0), Landing::Outside);
        assert_eq!(d.landing(&l, 1000.0, 1000.0 + DETACH + 1.0, 20.0), Landing::Outside);
    }

    #[test]
    fn reorder_moves_one_item() {
        let mut v = vec!['a', 'b', 'c', 'd'];
        reorder(&mut v, 0, 2);
        assert_eq!(v, ['b', 'c', 'a', 'd']);
        reorder(&mut v, 3, 0);
        assert_eq!(v, ['d', 'b', 'c', 'a']);
        reorder(&mut v, 1, 99);
        assert_eq!(v, ['d', 'c', 'a', 'b']);
        reorder(&mut v, 9, 0);
        assert_eq!(v, ['d', 'c', 'a', 'b']);
    }
}
