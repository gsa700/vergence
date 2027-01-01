//! A laid-out tree at work: what the pointer, a finger and the keyboard do
//! to it, how it is drawn, and what it means.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use vergence_render::{text, text_proportional};
use vergence_scene::{Color, Point, Rect, Scene};
use vergence_text::{FaceId, Fonts};
use vergence_ui::{Button as MouseButton, Cursor, Input, Modifiers, sym, touch::Phase};

use crate::element::{Boxing, ButtonLook, Element, FIELD_PAD_H, FIELD_RADIUS, Fit, Touch};
use crate::layout::{CHEVRON, Id, Layout, Measure, Node, What};
use crate::theme::Theme;

/// What a press is being made with.
#[derive(Debug, Clone, Copy, PartialEq)]
enum With {
    Pointer,
    Finger(i32),
    Key,
}

/// What input did, for the window to act on.
pub struct Response<M> {
    /// The program's messages, in order.
    pub messages: Vec<M>,
    /// The picture changed (a hover, a press, the focus).
    pub redraw: bool,
    /// The pointer's shape, when it is over the window.
    pub cursor: Option<Cursor>,
    /// The widgets used the input; otherwise the program may.
    pub used: bool,
    /// Text to put on the clipboard.
    pub copy: Option<String>,
    /// The clipboard's text is wanted (it comes back as `Input::Paste`).
    pub paste: bool,
    /// Text just selected with the mouse: the primary selection
    /// (`Window::select`), which a middle click pastes anywhere.
    pub select: Option<String>,
    /// The primary selection's text is wanted, a middle click on an editable
    /// field (it comes back as `Input::Paste`, at the caret put there).
    pub paste_primary: bool,
    /// Look at the pointer again after this (a scroll bar waiting to widen):
    /// the runner repeats its last move then.
    pub recheck: Option<std::time::Duration>,
    /// The button whose press sent the messages, where it is in the window
    /// (x, y, width, height): what a menu it opens hangs from.
    pub from: Option<(f32, f32, f32, f32)>,
}

impl<M> Default for Response<M> {
    fn default() -> Self {
        Response {
            messages: Vec::new(),
            redraw: false,
            cursor: None,
            used: false,
            copy: None,
            paste: false,
            select: None,
            paste_primary: false,
            recheck: None,
            from: None,
        }
    }
}

/// What a widget is, to a screen reader, voice or automation (Contract 3).
#[derive(Debug, Clone, PartialEq)]
pub struct Meaning {
    /// The widget's id, stable while the tree keeps its shape (child_id), and
    /// its nearest ancestor with a meaning's (0: the window itself). For the
    /// native protocol's tree (Contract 3, native milestone 1 step 6).
    pub id: u64,
    pub parent: u64,
    pub role: &'static str,
    pub name: String,
    pub value: Option<String>,
    pub states: Vec<&'static str>,
    pub bounds: Rect,
    /// How many widgets with a meaning it is inside.
    pub depth: usize,
    /// What it offers to choose from (a choice's items), by name.
    pub items: Vec<String>,
    /// How far in a view that scrolls is, in percent: sent as the state
    /// "scroll:N%" (None: it has nothing to scroll).
    pub scroll: Option<u8>,
}

/// A field's own copy of its text while it is being typed in.
#[derive(Debug, Default)]
struct FieldState {
    text: String,
    /// What the field last sent, or was last given: while the program's
    /// value is this, the field's own text stands (a key typed before the
    /// tree is built again is not lost).
    sent: String,
    /// The caret and the other end of the selection, as byte offsets.
    caret: usize,
    anchor: usize,
    /// How far the text is moved left to keep the caret in view.
    shift: f32,
    /// Where each character boundary is drawn, from the text's start.
    stops: Vec<(usize, f32)>,
    /// Undo and redo (editor milestone 1); forgotten when the program
    /// gives the field a new value.
    history: crate::edit::History<usize>,
}

#[derive(Debug, Default)]
struct ScrollState {
    offset: f32,
    /// Points a second, from a flick; 0 when still.
    velocity: f32,
}

#[derive(Debug)]
struct SwitchState {
    shown: bool,
    changed: Option<Instant>,
}

/// Something being dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Slider {
        id: Id,
        with: With,
        value: f32,
    },
    Select {
        id: Id,
    },
    Bar {
        id: Id,
        grab: f32,
    },
    /// A finger on a scrolling place: it scrolls once it has moved.
    Flick {
        id: Id,
        finger: i32,
        /// Where the finger came down and last was, along the place's way
        /// (y, or x for one that moves side to side).
        start: f32,
        last: f32,
        at: Instant,
        moved: bool,
        velocity: f32,
    },
    Drawing {
        id: Id,
        with: With,
    },
    /// Choosing text in a text area with the pointer.
    AreaSelect {
        id: Id,
    },
    /// A box pulled over a scrolling place's items (Element::on_box).
    Box {
        id: Id,
        /// Where it was pressed, in the place's content: it stays by the
        /// items there when the place scrolls.
        from: (f32, f32),
        /// Where the pointer is, in the window.
        at: (f32, f32),
        /// Pulled far enough to be a box and not a click.
        began: bool,
        /// When it last scrolled the place at its edge.
        stepped: Option<Instant>,
    },
    /// A text area's scroll bar.
    AreaBar {
        id: Id,
        grab: f32,
    },
    /// A finger on a text area: it scrolls once it has moved, else it is a tap.
    AreaTouch {
        id: Id,
        finger: i32,
        start: f32,
        last: f32,
        moved: bool,
    },
}

fn drag_id(d: &Drag) -> Id {
    match *d {
        Drag::Slider { id, .. }
        | Drag::Select { id }
        | Drag::Bar { id, .. }
        | Drag::Flick { id, .. }
        | Drag::Drawing { id, .. }
        | Drag::AreaSelect { id }
        | Drag::Box { id, .. }
        | Drag::AreaBar { id, .. }
        | Drag::AreaTouch { id, .. } => id,
    }
}

/// The first id of a right-click menu's lines drawn by the server: the
/// program's own command ids stay below it (the host sends ids from here
/// to [`Ui::menu_chosen`]).
pub const MENU_ID_BASE: u32 = 0x7f00_0000;

/// What the lines of a right-click menu drawn by the server do.
#[derive(Debug, Clone)]
enum ServerMenu {
    /// A text area's (its own list holds the lines: TextDoc::menu_chosen).
    Area(Id),
    /// A field's: each line's act, by index.
    Field(Id, Vec<Option<FieldAct>>),
    /// A web view's right click: each line's act, by index.
    Web(crate::web::WebView, Vec<Option<WebAct>>),
    /// A web view's select list: the line chosen is the page's own index.
    WebList(crate::web::WebView),
}

/// What a line of a web view's right-click menu does.
#[derive(Debug, Clone, PartialEq)]
enum WebAct {
    Back,
    Forward,
    Reload,
    /// The program opens it, as it would a page's new window.
    OpenLink(String),
    /// Onto the clipboard (a link's or an image's address).
    CopyText(String),
    Edit(vergence_protocol::web::EditCommand),
    /// The whole page watched (a program that offers it).
    WatchPage,
    /// The selected part of the page watched (a program that offers it).
    WatchPart,
    /// The program's to do (a browser's: bookmarks, Save As, the source).
    Page(crate::web::PageChoice),
}

/// What a line of a field's right-click menu does.
#[derive(Debug, Clone, PartialEq)]
enum FieldAct {
    /// A spelling suggestion: this text in place of bytes `a..b`.
    Replace(usize, usize, String),
    /// The word goes in the user's dictionary.
    Add(String),
    Cut,
    Copy,
    Paste,
    /// A line that does nothing ("No suggestions").
    Nothing,
}

/// A field's right-click menu (editor milestone 1, step 7): spelling
/// suggestions, then the clipboard's commands.
#[derive(Debug, Clone)]
struct FieldMenu {
    id: Id,
    items: Vec<(String, FieldAct)>,
    hl: usize,
    rect: Rect,
    row: f32,
}

/// An open choice list.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Open {
    id: Id,
    hl: Option<usize>,
    offset: f32,
}

/// The pointer rests this long on something cut before its tip shows, and
/// the tip's text and widest line.
const TIP_AFTER: Duration = Duration::from_millis(600);
const TIP_TEXT: f32 = 12.0;
const TIP_WIDE: f32 = 420.0;

/// A tip: the whole of a text shown cut, by the thing the pointer rests on.
#[derive(Debug, Clone, PartialEq)]
struct Tip {
    /// The thing's place in the window, and its whole text.
    place: Rect,
    text: String,
    since: Instant,
    state: TipState,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum TipState {
    Waiting,
    Shown,
    /// A press or a key put it away: none again until the pointer goes to
    /// something else.
    Away,
}

/// The room a search field's magnifying glass takes before its text.
const SEARCH_GLASS: f32 = 22.0;

/// A box pulled this near a scrolling place's edge scrolls it: points a
/// second for each point past that, and the most.
const BOX_EDGE: f32 = 24.0;
const BOX_SPEED: f32 = 45.0;
const BOX_FASTEST: f32 = 2400.0;

/// The box pulled over items to choose them, the same in every app. A light
/// line inside its edge: over chosen icons, themselves in the accent, the
/// edge alone would be lost.
pub fn draw_box(scene: &mut Scene, r: Rect, theme: &Theme) {
    scene.fill_rounded(r, 2.0, Color { a: 48, ..theme.accent });
    if r.w > 4.0 && r.h > 4.0 {
        scene.stroke(Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0), 1.0, 1.0, Color::rgba(255, 255, 255, 120));
    }
    scene.stroke(r, 2.0, 1.0, Color { a: if theme.high_contrast { 255 } else { 210 }, ..theme.accent });
}

const BLINK: Duration = Duration::from_millis(530);
const SLIDE: Duration = Duration::from_millis(120);
/// A finger moves this far before a press becomes a scroll.
const SLOP: f32 = 8.0;
/// Points scrolled for a scroll of `amount` (Input::Scroll's): the same in
/// every scroll area, and in a view an app scrolls itself (Reader's pages),
/// so one notch goes as far everywhere. A `wheel` counts 15 a notch; a
/// touchpad's amount is the fingers' own way, doubled.
pub fn scrolled(amount: f32, wheel: bool) -> f32 {
    amount * if wheel { vergence_look::WHEEL_NOTCH / 15.0 } else { 2.0 }
}
use crate::scrollbar::Press;

/// The scroll bar's widths and timing are the part's ([`crate::scrollbar`]).
pub const BAR_W: f32 = crate::scrollbar::WIDTH;
pub const BAR_W_WIDE: f32 = crate::scrollbar::WIDE;
const BAR_NEAR: f32 = crate::scrollbar::NEAR;
const BAR_SETTLE: std::time::Duration = crate::scrollbar::SETTLE;
/// The longest text a field holds, in bytes.
pub(crate) const MAX_FIELD: usize = 4096;
const ITEM_PAD: f32 = 4.0;
pub(crate) const THUMB: f32 = 16.0;

/// Widgets laid out, and what they remember between builds.
pub struct Ui<M> {
    nodes: Vec<Node<M>>,
    size: (f32, f32),
    hover: Option<Id>,
    /// Where the pointer was last (window points), while it is over the window.
    pointer_pos: Option<(f32, f32)>,
    /// The scrolling place whose bar the pointer has come for (it is drawn wide).
    bar_near: Option<Id>,
    /// What the pointer rests on that has a tip.
    tip: Option<Tip>,
    /// A bar the pointer came near, and since when (BAR_SETTLE).
    bar_wait: Option<(Id, std::time::Instant)>,
    pressed: Option<(Id, With)>,
    /// Where the pointer pressed it (a button pulled away starts a drag).
    pressed_at: (f32, f32),
    /// Where a finger is, by its id.
    fingers: Vec<(i32, f32, f32)>,
    focus: Option<Id>,
    /// The focus is shown: it was moved with the keyboard.
    ring: bool,
    fields: HashMap<Id, FieldState>,
    scrolls: HashMap<Id, ScrollState>,
    /// Scrolling places holding a grid, and the span of their content laid
    /// out (layout.rs `built`): scrolled outside it, the tree is laid out again.
    lazy: HashMap<Id, (f32, f32)>,
    /// A layout is wanted (a grid scrolled past what was built).
    relayout: bool,
    /// Places to scroll to, by the scroll's name (Element::name), taken at
    /// the next layout where it appears (session milestone 1: a page kept
    /// from the last run, or from a close a while ago).
    scroll_wanted: HashMap<String, f32>,
    /// Where a program asked the keyboard to go at the next layout.
    focus_wanted: Option<Option<String>>,
    /// The strip at the window's top under the server's bar (look milestone
    /// 1): scroll bars start below it, not under the title bar
    /// (app settings milestone 1).
    under_bar: f32,
    /// The screen's text factor (Frame::text): sizes that labels name are
    /// drawn this much larger (the size of text that names none is the
    /// theme's, already larger).
    text_factor: f32,
    /// Right-click menus are drawn by the server (the native road: every
    /// window's menu one kind); set by the host each frame.
    server_menus: bool,
    /// A right-click menu for the server to open (where, its lines), taken
    /// by the host (take_menu_request), and what its lines do.
    menu_request: Option<(f32, f32, Vec<vergence_ui::MenuLine>)>,
    server_menu: Option<ServerMenu>,
    /// The web views' regions as last told the server (by region), and
    /// what starts their connections (set by the host).
    webs: Vec<(crate::web::WebView, Rect)>,
    /// The program's own regions (region.rs) as last told the server.
    regions: Vec<(crate::region::Region, Rect)>,
    /// The parts over the web views last told the server (`over_pages`).
    covers: Vec<Rect>,
    web_waker: Option<(vergence_ui::Waker, String)>,
    switches: HashMap<Id, SwitchState>,
    drag: Option<Drag>,
    /// The items the box touches, as last told.
    box_over: Vec<usize>,
    open: Option<Open>,
    /// When the caret was last shown at once (it blinks from there).
    blink: Instant,
    /// The window has the keyboard (Input::Focus). Without it a field's
    /// caret stays, steady and gray, and nothing blinks (the terminal's way:
    /// its block goes hollow); the selection turns gray.
    keyboard: bool,
    /// Where the focused field's caret was drawn last (window points), for
    /// the window's meaning: the magnifier follows it.
    caret_at: std::cell::Cell<Option<Rect>>,
    steady: bool,
    /// The longest time between the clicks of a double-click.
    double: Duration,
    /// What a press on a scroll bar's track does.
    bar_click: crate::scrollbar::Click,
    /// The last click on a field, for double and triple clicks.
    click: Option<(Instant, Id, u8)>,
    /// The drawing the pointer is over.
    over_drawing: Option<Id>,
    /// The rich text's link the pointer is over, and the one a press began
    /// on (it is followed if the press ends on it too).
    link_over: Option<(Id, usize)>,
    link_down: Option<(Id, usize)>,
    /// The last press on a rich text that hears double-clicks, and when.
    rich_click: Option<(Instant, Id)>,
    /// A part chooser's shape while it is pressed: the one the press began
    /// with (a corner's arrows stay a corner's wherever it is pulled). The
    /// press itself may go on to the program (Close-Up takes its crop's
    /// presses in Program::input): the shape is the toolkit's either way.
    chooser_held: Option<Cursor>,
    /// When momentum was last moved on.
    last_tick: Option<Instant>,
    /// Shift was held at the last press (a click in a text area extends the selection).
    shift_press: bool,
    /// A field's right-click menu, open.
    field_menu: Option<FieldMenu>,
    /// Words spelled wrong are marked (the theme's, as last drawn).
    spell: bool,
}

impl<M> Default for Ui<M> {
    fn default() -> Self {
        Ui {
            nodes: Vec::new(),
            size: (0.0, 0.0),
            hover: None,
            pointer_pos: None,
            bar_near: None,
            tip: None,
            bar_wait: None,
            pressed: None,
            pressed_at: (0.0, 0.0),
            fingers: Vec::new(),
            focus: None,
            ring: false,
            fields: HashMap::new(),
            scrolls: HashMap::new(),
            lazy: HashMap::new(),
            relayout: false,
            scroll_wanted: HashMap::new(),
            focus_wanted: None,
            under_bar: 0.0,
            text_factor: 1.0,
            server_menus: false,
            menu_request: None,
            server_menu: None,
            webs: Vec::new(),
            covers: Vec::new(),
            web_waker: None,
            regions: Vec::new(),
            switches: HashMap::new(),
            drag: None,
            box_over: Vec::new(),
            open: None,
            blink: Instant::now(),
            keyboard: true,
            caret_at: std::cell::Cell::new(None),
            steady: false,
            double: Duration::from_millis(400),
            bar_click: crate::scrollbar::Click::Jump,
            click: None,
            over_drawing: None,
            link_over: None,
            link_down: None,
            rich_click: None,
            chooser_held: None,
            last_tick: None,
            shift_press: false,
            field_menu: None,
            spell: true,
        }
    }
}

/// A scrolling place's length along its way: its height, or its width when
/// it moves side to side.
/// A scrolling place's size, in points: all it holds along its way
/// (`content`), what shows of that (`view`), and the room its content has
/// the other way (`across`: a list's width, less the scroll bar's gutter
/// when the bar shows, as the content was laid out). Told to a program by
/// name (Program::scroll_span).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollSpan {
    pub content: f32,
    pub view: f32,
    pub across: f32,
}

fn extent(r: &Rect, across: bool) -> f32 {
    if across { r.w } else { r.h }
}

fn inside(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}

fn meet(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect::new(x, y, ((a.x + a.w).min(b.x + b.w) - x).max(0.0), ((a.y + a.h).min(b.y + b.h) - y).max(0.0))
}

/// A check box's or radio button's box, at the left of its button `r`,
/// centered on its first line: an edged square (a circle for a radio)
/// on the page's ground, the accent filled with a white tick (a white
/// dot) when on; faded when it cannot be pressed, its edge darker under
/// the pointer.
fn check_box(scene: &mut Scene, r: &Rect, look: ButtonLook, ticked: bool, usable: bool, hot: bool, theme: &Theme) {
    let s = crate::element::CHECK_BOX;
    // The words' first line (theme.text_size is the screen's already).
    let line_h = (theme.text_size * 1.3).max(s);
    let b = Rect::new(r.x, (r.y + 2.0 + (line_h - s) / 2.0).round(), s, s);
    let radio = matches!(look, ButtonLook::Radio(_));
    let rad = if radio { s / 2.0 } else { 3.5 };
    let fade = |c: Color| if usable { c } else { alpha(c, c.a / 2) };
    let white = Color::rgb(255, 255, 255);
    if ticked {
        scene.fill_rounded(b, rad, fade(theme.accent));
        if radio {
            let d = 6.0;
            scene.fill_rounded(Rect::new(b.x + (s - d) / 2.0, b.y + (s - d) / 2.0, d, d), d / 2.0, fade(white));
        } else {
            let (x, y) = (b.x, b.y);
            scene.line(Point::new(x + 4.0, y + 8.5), Point::new(x + 7.0, y + 11.5), 2.0, fade(white));
            scene.line(Point::new(x + 7.0, y + 11.5), Point::new(x + 12.5, y + 5.0), 2.0, fade(white));
        }
        if hot {
            scene.fill_rounded(b, rad, theme.hover);
        }
    } else {
        let edge = if theme.high_contrast {
            theme.text
        } else if hot {
            over(theme.line, alpha(theme.text, 110))
        } else {
            over(theme.line, alpha(theme.text, 60))
        };
        scene.fill_rounded(b, rad, fade(if theme.dark { alpha(white, 18) } else { white }));
        scene.stroke(b, rad, 1.0, fade(edge));
    }
}

fn over(base: Color, top: Color) -> Color {
    // `top` laid over `base` at its alpha; the result keeps `base`'s alpha.
    let a = top.a as u32;
    let mix = |b: u8, t: u8| ((b as u32 * (255 - a) + t as u32 * a + 127) / 255) as u8;
    Color { r: mix(base.r, top.r), g: mix(base.g, top.g), b: mix(base.b, top.b), a: base.a.max(top.a) }
}

fn alpha(c: Color, a: u8) -> Color {
    Color { a, ..c }
}

fn prev_char(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map_or(0, |(j, _)| j)
}

fn next_char(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(i, |c| i + c.len_utf8())
}

fn prev_word(s: &str, i: usize) -> usize {
    let mut j = i;
    while j > 0 && s[..j].ends_with(char::is_whitespace) {
        j = prev_char(s, j);
    }
    while j > 0 && !s[..j].ends_with(char::is_whitespace) {
        j = prev_char(s, j);
    }
    j
}

fn next_word(s: &str, i: usize) -> usize {
    let mut j = i;
    while j < s.len() && s[j..].starts_with(char::is_whitespace) {
        j = next_char(s, j);
    }
    while j < s.len() && !s[j..].starts_with(char::is_whitespace) {
        j = next_char(s, j);
    }
    j
}

/// The nearest character boundary at or before `i`.
fn boundary(s: &str, i: usize) -> usize {
    let mut i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// A slider's value at a fraction along it, kept to its step.
fn slider_value(min: f32, max: f32, step: f32, f: f32) -> f32 {
    let v = min + (max - min) * f.clamp(0.0, 1.0);
    let v = if step > 0.0 { min + ((v - min) / step).round() * step } else { v };
    v.clamp(min, max)
}

/// The mark nearest `v`, for a slider that stops only at its marks.
fn slider_stop(marks: &[f32], v: f32) -> f32 {
    marks.iter().copied().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).unwrap_or(v)
}

/// The mark `n` marks on from `v` (back where `n` is negative), held at the
/// first and last; `marks` in order.
fn slider_stop_from(marks: &[f32], v: f32, n: i32) -> f32 {
    const NEAR: f32 = 1e-4;
    let at = if n > 0 {
        marks.iter().rposition(|m| *m <= v + NEAR).map_or(-1, |i| i as i32)
    } else {
        marks.iter().position(|m| *m >= v - NEAR).map_or(marks.len() as i32, |i| i as i32)
    };
    let to = (at + n).clamp(0, marks.len() as i32 - 1);
    marks.get(to as usize).copied().unwrap_or(v)
}

/// Where a slider's thumb travels: inset by its radius.
fn slider_track(r: &Rect) -> (f32, f32) {
    (r.x + THUMB / 2.0, (r.w - THUMB).max(1.0))
}

impl<M: Clone> Ui<M> {
    pub fn new() -> Ui<M> {
        Ui::default()
    }

    /// Lays `root` out in a window `width` x `height`. What is remembered
    /// stays with the widgets whose ids are still there.
    /// The strip at the window's top under the server's bar: scroll bars start below it.
    /// Right-click menus drawn by the server (the native road) or here.
    pub fn set_server_menus(&mut self, on: bool) {
        self.server_menus = on;
    }

    /// A right-click menu the server is to open: where, and its lines.
    pub fn take_menu_request(&mut self) -> Option<(f32, f32, Vec<vergence_ui::MenuLine>)> {
        self.menu_request.take()
    }

    /// Line `k` of the last menu the server opened for us was chosen.
    pub fn menu_chosen(&mut self, k: usize) -> Response<M> {
        let mut r = Response::default();
        match self.server_menu.take() {
            Some(ServerMenu::Area(id)) => {
                if let Some(doc) = self.area_doc(id) {
                    let e = doc.borrow_mut().menu_chosen(k);
                    self.area_effect(id, e, &mut r);
                }
            }
            Some(ServerMenu::Field(id, acts)) => {
                if let Some(Some(act)) = acts.get(k).cloned() {
                    self.field_act(id, act, &mut r);
                }
            }
            Some(ServerMenu::Web(view, acts)) => match acts.get(k).cloned().flatten() {
                Some(WebAct::Back) => view.back(),
                Some(WebAct::Forward) => view.forward(),
                Some(WebAct::Reload) => view.reload(),
                Some(WebAct::OpenLink(uri)) => {
                    view.tell_program(vergence_protocol::web::WebEvent::NewViewRequested {
                        view: 1,
                        uri,
                        user: true,
                        behind: false,
                    });
                    r.redraw = true;
                }
                Some(WebAct::CopyText(t)) => r.copy = Some(t),
                Some(WebAct::Edit(c)) => view.edit(c),
                Some(WebAct::WatchPage) => view.watch(false),
                Some(WebAct::WatchPart) => view.watch(true),
                Some(WebAct::Page(c)) => {
                    view.choose_page(c);
                    r.redraw = true;
                }
                None => {}
            },
            Some(ServerMenu::WebList(view)) => view.choose(k as i32),
            None => {}
        }
        r
    }

    /// What starts web views' connections: the window's waker and the
    /// program's name (set by the host before the first frame).
    pub fn set_web_waker(&mut self, waker: vergence_ui::Waker, app_id: &str) {
        self.web_waker = Some((waker, app_id.to_string()));
    }

    /// The web views' regions where they moved since last asked (after a
    /// frame is drawn: scrolling moves them without a new layout), the
    /// regions of views no longer laid out gone. Starts a view's connection
    /// the first time it is laid out. The native road only.
    pub fn embeds(&mut self) -> Vec<vergence_ui::Embed> {
        use vergence_ui::Embed;
        if !self.server_menus {
            return Vec::new();
        }
        let mut now: Vec<(crate::web::WebView, Rect)> = Vec::new();
        for i in 0..self.nodes.len() {
            if let What::Web { view } = &self.nodes[i].what {
                let r = meet(self.shown(i), self.clip_of(i));
                now.push((view.clone(), r));
            }
        }
        let mut out = Vec::new();
        // What stands over the pages, where the pointer is the window's.
        let covers: Vec<Rect> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].over)
            .map(|i| meet(self.shown(i), self.clip_of(i)))
            .filter(|r| r.w > 0.0 && r.h > 0.0)
            .take(vergence_protocol::window::MAX_COVERS)
            .collect();
        if covers != self.covers {
            out.push(Embed::Cover(covers.iter().map(|r| [r.x, r.y, r.w, r.h]).collect()));
            self.covers = covers;
        }
        for (view, r) in &now {
            if let Some((waker, app)) = &self.web_waker {
                view.start(waker, app);
            }
            let last = self.webs.iter().find(|(v, _)| v.same(view)).map(|(_, r)| *r);
            if last != Some(*r) {
                out.push(Embed::Set { region: view.region(), x: r.x, y: r.y, width: r.w, height: r.h });
            }
        }
        for (view, _) in &self.webs {
            if !now.iter().any(|(v, _)| v.same(view)) {
                out.push(Embed::Remove(view.region()));
            }
        }
        // The program's own regions, the same way.
        let mut regions: Vec<(crate::region::Region, Rect)> = Vec::new();
        for i in 0..self.nodes.len() {
            if let What::Region { region } = &self.nodes[i].what {
                regions.push((region.clone(), meet(self.shown(i), self.clip_of(i))));
            }
        }
        for (region, r) in &regions {
            if self.regions.iter().find(|(g, _)| g.same(region)).map(|(_, r)| *r) != Some(*r) {
                out.push(Embed::Set { region: region.id(), x: r.x, y: r.y, width: r.w, height: r.h });
            }
        }
        for (region, _) in &self.regions {
            if !regions.iter().any(|(g, _)| g.same(region)) {
                region.set_filled(false);
                out.push(Embed::Remove(region.id()));
            }
        }
        self.regions = regions;
        // The keyboard to a page, or back to the window, as a view asked.
        for (view, _) in &now {
            match view.keys_wanted() {
                Some(true) => out.push(Embed::Focus(view.region())),
                Some(false) => out.push(Embed::Focus(0)),
                None => {}
            }
        }
        self.webs = now;
        out
    }

    /// The server's token for a region: a web view's, or one of the
    /// program's own (true: the program has a token to take).
    pub fn embed_token(&mut self, region: u32, token: &str) -> bool {
        if let Some((v, _)) = self.webs.iter().find(|(v, _)| v.region() == region) {
            v.token(token);
        }
        match self.regions.iter().find(|(g, _)| g.id() == region) {
            Some((g, _)) => {
                g.set_token(token);
                true
            }
            None => false,
        }
    }

    /// Whether a program fills a region now (vergence-web a web view's);
    /// true: one of the program's own changed.
    pub fn embed_state(&mut self, region: u32, joined: bool) -> bool {
        if let Some((v, _)) = self.webs.iter().find(|(v, _)| v.region() == region) {
            v.joined(joined);
        }
        match self.regions.iter().find(|(g, _)| g.id() == region) {
            Some((g, _)) => {
                g.set_filled(joined);
                true
            }
            None => false,
        }
    }

    /// After a wake: each web view takes what its page said; a right click
    /// or a select list becomes the server's menu (the last one asked).
    /// True if anything came that the picture may show.
    pub fn web_woken(&mut self) -> bool {
        use vergence_protocol::web::{EditCommand, WebEvent};
        use vergence_ui::MenuLine;
        let mut any = false;
        for (view, r) in self.webs.clone() {
            let pumped = view.pump();
            // Its page took the keyboard (a click in it): no field of the
            // window's keeps it, steady and gray, as it would for another
            // window; an address field shows its short form again.
            if view.took_keys() && self.focus.is_some() {
                self.focus = None;
                self.pressed = None;
                any = true;
            }
            let Some(e) = pumped else { continue };
            any = true;
            match e {
                WebEvent::ContextMenu {
                    x, y, link, image, editable, selection, frame, frame_title, selected, ..
                } => {
                    use crate::web::{FrameChoice, PageChoice};
                    let facts = view.facts();
                    // A browser's own lines (bookmarks, Save As, the source, a
                    // screenshot, a frame's): only where the program offers them.
                    let more = view.offers_page_choices();
                    let mut lines = Vec::new();
                    let mut acts = Vec::new();
                    let mut item = |label: &str, on: bool, act: WebAct, lines: &mut Vec<MenuLine>| {
                        lines.push(MenuLine::Item {
                            id: MENU_ID_BASE + acts.len() as u32,
                            label: label.into(),
                            keys: String::new(),
                            enabled: on,
                            checked: None,
                        });
                        acts.push(Some(act));
                    };
                    let page = |c: PageChoice| WebAct::Page(c);
                    if !link.is_empty() {
                        item("Open Link in New Tab", true, WebAct::OpenLink(link.clone()), &mut lines);
                        if more {
                            item(
                                "Open Link in New Window",
                                true,
                                page(PageChoice::OpenLinkWindow(link.clone())),
                                &mut lines,
                            );
                        }
                        item("Copy Link", true, WebAct::CopyText(link.clone()), &mut lines);
                        if more {
                            item("Bookmark Link…", true, page(PageChoice::BookmarkLink(link.clone())), &mut lines);
                            item("Save Link As…", true, page(PageChoice::SaveLink(link.clone())), &mut lines);
                        }
                        lines.push(MenuLine::Separator);
                    }
                    if !image.is_empty() {
                        if more {
                            item("Open Image in New Tab", true, WebAct::OpenLink(image.clone()), &mut lines);
                        }
                        item("Copy Image Address", true, WebAct::CopyText(image.clone()), &mut lines);
                        if more {
                            item("Save Image As…", true, page(PageChoice::SaveImage(image.clone())), &mut lines);
                        }
                        lines.push(MenuLine::Separator);
                    }
                    if editable {
                        item("Cut", selection, WebAct::Edit(EditCommand::Cut), &mut lines);
                        item("Copy", selection, WebAct::Edit(EditCommand::Copy), &mut lines);
                        item("Paste", true, WebAct::Edit(EditCommand::Paste), &mut lines);
                        lines.push(MenuLine::Separator);
                    } else if selection {
                        item("Copy", true, WebAct::Edit(EditCommand::Copy), &mut lines);
                        // After the lines that were there before (where hands know them),
                        // the text selected searched for, or the address it
                        // names gone to (a browser's: where it offers them).
                        let words = selected.split_whitespace().collect::<Vec<_>>().join(" ");
                        if let Some(engine) = view.offers_search().filter(|_| more && !words.is_empty()) {
                            if let Some(a) = crate::web::selected_address(&words) {
                                let shown = a.trim_start_matches("https://").trim_start_matches("http://");
                                item(
                                    &format!("Go to {}", short(shown, 26)),
                                    true,
                                    page(PageChoice::GoTo(a.clone())),
                                    &mut lines,
                                );
                            }
                            // The engine's name alone: the words would not fit the menu.
                            item(
                                &format!("Search {engine}"),
                                true,
                                page(PageChoice::Search(words.clone())),
                                &mut lines,
                            );
                        }
                        lines.push(MenuLine::Separator);
                    } else if link.is_empty() && image.is_empty() {
                        item("Back", facts.back, WebAct::Back, &mut lines);
                        item("Forward", facts.forward, WebAct::Forward, &mut lines);
                        item("Reload", true, WebAct::Reload, &mut lines);
                        lines.push(MenuLine::Separator);
                        if more {
                            item("Bookmark This Page…", true, page(PageChoice::BookmarkPage), &mut lines);
                            item("Save Page As…", true, page(PageChoice::SavePage), &mut lines);
                        }
                    }
                    item("Select All", true, WebAct::Edit(EditCommand::SelectAll), &mut lines);
                    // Whatever was clicked: the page, or a part of it (the
                    // text selected, else an area the program lets be dragged out).
                    if view.offers_watch() {
                        lines.push(MenuLine::Separator);
                        item("Watch This Page", true, WebAct::WatchPage, &mut lines);
                        let part = if selection && !editable { WebAct::WatchPart } else { page(PageChoice::WatchArea) };
                        item("Watch Part of This Page…", true, part, &mut lines);
                    }
                    if more {
                        lines.push(MenuLine::Separator);
                        item("Take Screenshot", true, page(PageChoice::Screenshot), &mut lines);
                        if !frame.is_empty() {
                            let f = |c: FrameChoice| page(PageChoice::Frame(c, frame.clone(), frame_title.clone()));
                            let mut sub = Vec::new();
                            item("Show Only This Frame", true, f(FrameChoice::ShowOnly), &mut sub);
                            item("Open Frame in New Tab", true, f(FrameChoice::NewTab), &mut sub);
                            item("Open Frame in New Window", true, f(FrameChoice::NewWindow), &mut sub);
                            sub.push(MenuLine::Separator);
                            item("Reload Frame", true, f(FrameChoice::Reload), &mut sub);
                            sub.push(MenuLine::Separator);
                            item("Bookmark Frame…", true, f(FrameChoice::Bookmark), &mut sub);
                            item("Save Frame As…", true, f(FrameChoice::SaveAs), &mut sub);
                            sub.push(MenuLine::Separator);
                            item("View Frame Source", true, f(FrameChoice::ViewSource), &mut sub);
                            lines.push(MenuLine::Sub { label: "This Frame".into(), lines: sub });
                        }
                        lines.push(MenuLine::Separator);
                        item("View Page Source", true, page(PageChoice::ViewSource), &mut lines);
                    }
                    self.menu_request = Some((r.x + x as f32, r.y + y as f32, lines));
                    self.server_menu = Some(ServerMenu::Web(view.clone(), acts));
                }
                WebEvent::SelectList { x, y, height, items, .. } => {
                    let lines = crate::web::list_lines(&items, MENU_ID_BASE);
                    // Below the select, as a choice's list opens.
                    self.menu_request = Some((r.x + x as f32, r.y + (y + height) as f32, lines));
                    self.server_menu = Some(ServerMenu::WebList(view.clone()));
                }
                _ => {}
            }
        }
        any
    }

    pub fn set_text_factor(&mut self, factor: f32) {
        self.text_factor = if factor.is_finite() && factor > 0.0 { factor } else { 1.0 };
    }

    pub fn set_under_bar(&mut self, top: f32) {
        self.under_bar = top.max(0.0);
    }

    pub fn layout(&mut self, root: Element<M>, width: f32, height: f32, measure: &mut dyn Measure, text_size: f32) {
        let mut nodes = Vec::new();
        // Where each scroll will be: a place the program asked for already
        // counts, or a grid jumped more than a screen would have only the
        // rows around where it was, and show none.
        let mut offsets: HashMap<Id, f32> = self.scrolls.iter().map(|(id, s)| (*id, s.offset)).collect();
        for n in self.nodes.iter().filter(|n| matches!(n.what, What::Scroll { .. })) {
            if let Some(&wanted) = n.name.as_ref().and_then(|name| self.scroll_wanted.get(name)) {
                offsets.insert(n.id, wanted);
            }
        }
        let mut l = Layout {
            measure,
            text_size,
            factor: self.text_factor,
            lines_seen: Default::default(),
            rich_seen: Default::default(),
            widest_seen: Default::default(),
            offsets,
            window: None,
            grid_seen: false,
            built: Vec::new(),
        };
        l.run(root, Rect::new(0.0, 0.0, width, height), &mut nodes);
        self.lazy = l.built.into_iter().map(|(id, lo, hi)| (id, (lo, hi))).collect();
        // The fields alone: a field in the place of a label that was there is new.
        let before: HashSet<Id> = self
            .nodes
            .iter()
            .filter(|n| matches!(n.what, What::Field { .. } | What::Area { .. }))
            .map(|n| n.id)
            .collect();
        let marked: HashSet<Id> = self.nodes.iter().filter(|n| n.reveal).map(|n| n.id).collect();
        self.nodes = nodes;
        self.size = (width, height);
        let alive = |id: Option<Id>, nodes: &[Node<M>]| id.filter(|id| nodes.iter().any(|n| n.id == *id && n.active()));
        self.hover = alive(self.hover, &self.nodes);
        self.focus =
            alive(self.focus, &self.nodes).filter(|id| self.nodes.iter().any(|n| n.id == *id && n.focusable()));
        // A field that asks for the keyboard gets it when it first appears.
        // A field's text is chosen then, so typing replaces it (a name offered).
        let mut choose_all = None;
        if let Some(n) = self.nodes.iter().find(|n| {
            matches!(n.what, What::Field { autofocus: true, .. } | What::Area { autofocus: true, .. })
                && !before.contains(&n.id)
        }) {
            self.focus = Some(n.id);
            if matches!(n.what, What::Field { .. }) {
                choose_all = Some(n.id);
            }
        }
        // Where the program asked the keyboard to go (Program::focus_to).
        match self.focus_wanted.take() {
            Some(Some(name)) => {
                if let Some(n) = self.nodes.iter().find(|n| n.name.as_deref() == Some(&name) && n.focusable()) {
                    self.focus = Some(n.id);
                    if matches!(n.what, What::Field { .. }) {
                        choose_all = Some(n.id);
                        self.caret_moved();
                    }
                }
            }
            Some(None) => self.focus = None,
            None => {}
        }
        if self.pressed.is_some_and(|(id, _)| alive(Some(id), &self.nodes).is_none()) {
            self.pressed = None;
        }
        if self.open.is_some_and(|o| alive(Some(o.id), &self.nodes).is_none()) {
            self.open = None;
        }
        let ids: HashSet<Id> = self.nodes.iter().map(|n| n.id).collect();
        if self.drag.is_some_and(|d| !ids.contains(&drag_id(&d))) {
            self.drag = None;
        }
        self.fields.retain(|id, _| ids.contains(id));
        self.scrolls.retain(|id, _| ids.contains(id));
        self.switches.retain(|id, _| ids.contains(id));
        let now = Instant::now();
        for n in &self.nodes {
            match &n.what {
                What::Field { value, .. } => {
                    let f = self.fields.entry(n.id).or_default();
                    if *value != f.sent {
                        // Everything was chosen (the keyboard just came, or
                        // Select All): the program's new text is chosen whole
                        // too. A field that shows less until it has the
                        // keyboard (Navigate's address: the site, then the
                        // whole address) otherwise keeps only the short
                        // text's length chosen.
                        let all =
                            !f.text.is_empty() && f.anchor.min(f.caret) == 0 && f.anchor.max(f.caret) == f.text.len();
                        f.text = value.clone();
                        f.sent = value.clone();
                        f.history.clear();
                        if all {
                            (f.anchor, f.caret) = (0, f.text.len());
                        }
                    }
                    f.caret = boundary(&f.text, f.caret);
                    f.anchor = boundary(&f.text, f.anchor);
                    if choose_all == Some(n.id) {
                        (f.anchor, f.caret) = (0, f.text.len());
                    }
                }
                What::Scroll { content, across } => {
                    let s = self.scrolls.entry(n.id).or_default();
                    if let Some(wanted) = n.name.as_ref().and_then(|name| self.scroll_wanted.remove(name)) {
                        s.offset = wanted;
                        s.velocity = 0.0;
                    }
                    s.offset = s.offset.clamp(0.0, (content - extent(&n.rect, *across)).max(0.0));
                }
                What::Switch { on, .. } => {
                    let s = self.switches.entry(n.id).or_insert(SwitchState { shown: *on, changed: None });
                    if s.shown != *on {
                        s.shown = *on;
                        s.changed = Some(now);
                    }
                }
                _ => {}
            }
        }
        // A node marked to be kept in view, new since the last layout or the
        // mark moved to it, is scrolled to.
        if let Some(i) = self.nodes.iter().position(|n| n.reveal && !marked.contains(&n.id)) {
            self.reveal(i);
        }
    }

    /// The caret is steady rather than blinking, and switches do not slide
    /// (the desktop's reduced motion).
    pub fn set_reduced_motion(&mut self, steady: bool) {
        self.steady = steady;
    }

    /// The longest time between two clicks of a double-click (the desktop's).
    pub fn set_double_click(&mut self, ms: u32) {
        self.double = Duration::from_millis(ms.clamp(100, 2000) as u64);
    }

    /// What a press on a scroll bar's track does (the desktop's choice).
    pub fn set_bar_click(&mut self, click: crate::scrollbar::Click) {
        self.bar_click = click;
    }

    fn index(&self, id: Id) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    fn node(&self, id: Id) -> Option<&Node<M>> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// How far node `i` is moved left and up by the scrolling places it is in.
    fn offset_of(&self, i: usize) -> (f32, f32) {
        let (mut dx, mut dy) = (0.0, 0.0);
        let mut p = self.nodes[i].parent;
        while let Some(q) = p {
            if let What::Scroll { across, .. } = self.nodes[q].what {
                let o = self.scrolls.get(&self.nodes[q].id).map_or(0.0, |s| s.offset);
                if across {
                    dx += o;
                } else {
                    dy += o;
                }
            }
            p = self.nodes[q].parent;
        }
        (dx, dy)
    }

    /// Node `i`'s rectangle as it is on the screen.
    fn shown(&self, i: usize) -> Rect {
        let r = self.nodes[i].rect;
        let (dx, dy) = self.offset_of(i);
        Rect::new(r.x - dx, r.y - dy, r.w, r.h)
    }

    /// Whether scrolling place `i` moves side to side.
    fn across(&self, i: usize) -> bool {
        matches!(self.nodes[i].what, What::Scroll { across: true, .. })
    }

    /// The part of the window node `i` can be seen in: inside every
    /// scrolling place around it.
    fn clip_of(&self, i: usize) -> Rect {
        let mut c = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        let mut p = self.nodes[i].parent;
        while let Some(q) = p {
            if let What::Scroll { .. } | What::Panel { clip: true, .. } = self.nodes[q].what {
                c = meet(c, self.shown(q));
            }
            p = self.nodes[q].parent;
        }
        c
    }

    fn hit(&self, i: usize, x: f32, y: f32) -> bool {
        inside(&self.shown(i), x, y) && inside(&self.clip_of(i), x, y)
    }

    /// The topmost widget that takes input at `x`, `y`.
    fn target(&self, x: f32, y: f32) -> Option<Id> {
        let hidden = self.hidden();
        (0..self.nodes.len())
            .rev()
            .find(|&i| !hidden[i] && self.nodes[i].active() && self.hit(i, x, y))
            .map(|i| self.nodes[i].id)
    }

    /// Whether the element named `name` is in sight (not hidden for want of hover).
    #[cfg(test)]
    pub(crate) fn shown_named(&self, name: &str) -> bool {
        let hidden = self.hidden();
        self.nodes.iter().position(|n| n.name.as_deref() == Some(name)).is_some_and(|i| !hidden[i])
    }

    /// For each node, whether it is out of sight now: shown only on hover
    /// ([`crate::Element::shown_on_hover`]) while the pointer is not on the
    /// button around it and the focus is not on it, or inside one that is.
    fn hidden(&self) -> Vec<bool> {
        let mut out = vec![false; self.nodes.len()];
        if !self.nodes.iter().any(|n| n.hover_only) {
            return out;
        }
        // The node under the pointer and everything around it.
        let mut hot = Vec::new();
        let mut at = self.hover.and_then(|h| self.nodes.iter().position(|n| n.id == h));
        while let Some(i) = at {
            hot.push(i);
            at = self.nodes[i].parent;
        }
        for i in 0..self.nodes.len() {
            // Parents come before their children, so theirs is known.
            if self.nodes[i].parent.is_some_and(|p| out[p]) {
                out[i] = true;
                continue;
            }
            if self.nodes[i].hover_only {
                let mut p = self.nodes[i].parent;
                while let Some(q) = p {
                    if matches!(self.nodes[q].what, What::Button { .. }) {
                        break;
                    }
                    p = self.nodes[q].parent;
                }
                // The keyboard's focus on it shows it too.
                out[i] = !p.is_some_and(|q| hot.contains(&q)) && self.focus != Some(self.nodes[i].id);
            }
        }
        out
    }

    /// The innermost element at `x`, `y` that has a menu message.
    fn menu_node(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.nodes.len()).rev().find(|&i| self.nodes[i].on_menu.is_some() && self.hit(i, x, y))
    }

    /// What a drag at `x`, `y` is over, and which element that is.
    pub(crate) fn drop_at(&self, x: f32, y: f32) -> Option<(Id, crate::DropOn<M>)> {
        // How far from an item a point on the ground around it is still its.
        const NEAR: f32 = 8.0;
        let takes = |i: usize| self.nodes[i].on_drop.is_some() || self.nodes[i].on_menu.is_some();
        let mut i = (0..self.nodes.len()).rev().find(|&i| takes(i) && self.hit(i, x, y))?;
        if self.nodes[i].on_drop.is_some() {
            let inside = |mut k: usize| {
                while let Some(p) = self.nodes[k].parent {
                    if p == i {
                        return true;
                    }
                    k = p;
                }
                false
            };
            let away = |k: usize| {
                let r = meet(self.shown(k), self.clip_of(k));
                let (dx, dy) = ((r.x - x).max(x - r.x - r.w).max(0.0), (r.y - y).max(y - r.y - r.h).max(0.0));
                (r.w > 0.0 && r.h > 0.0).then_some(dx.max(dy))
            };
            let near = (i + 1..self.nodes.len())
                .filter(|&k| takes(k) && inside(k))
                .filter_map(|k| away(k).filter(|d| *d <= NEAR).map(|d| (k, d)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            i = near.map_or(i, |(k, _)| k);
        }
        let n = &self.nodes[i];
        let r = self.shown(i);
        let part = |at: f32, of: f32| if of > 0.0 { (at / of).clamp(0.0, 1.0) } else { 0.0 };
        let message = n.on_drop.clone().or_else(|| n.on_menu.clone())?;
        Some((n.id, crate::DropOn { message, across: part(x - r.x, r.w), down: part(y - r.y, r.h) }))
    }

    /// The line where a drop would land, in front of everything, whole
    /// inside what its element can be seen in.
    fn draw_drop_line(&self, scene: &mut Scene, theme: &Theme) {
        use crate::Edge;
        const THICK: f32 = 2.0;
        for (i, n) in self.nodes.iter().enumerate() {
            let Some(edge) = n.drop_line else { continue };
            let (r, c) = (self.shown(i), self.clip_of(i));
            let seen = meet(r, c);
            if seen.w <= 0.0 || seen.h <= 0.0 {
                continue;
            }
            let (x, y) = match edge {
                Edge::Left | Edge::Top => (r.x - THICK / 2.0, r.y - THICK / 2.0),
                Edge::Right => (r.x + r.w - THICK / 2.0, r.y),
                Edge::Bottom => (r.x, r.y + r.h - THICK / 2.0),
            };
            let line = match edge {
                Edge::Left | Edge::Right => Rect::new(x.min(c.x + c.w - THICK).max(c.x), seen.y, THICK, seen.h),
                Edge::Top | Edge::Bottom => Rect::new(seen.x, y.min(c.y + c.h - THICK).max(c.y), seen.w, THICK),
            };
            scene.fill_rounded(line, THICK / 2.0, theme.accent);
        }
    }

    /// Element `i`'s menu message sent, with where it is.
    fn send_menu(&self, i: usize, r: &mut Response<M>) {
        if let Some(m) = self.nodes[i].on_menu.clone() {
            r.messages.push(m);
            let b = self.nodes[i].rect;
            r.from = Some((b.x, b.y, b.w, b.h));
            r.used = true;
        }
    }

    /// A button whose menu opens when it is held is held down now.
    pub(crate) fn menu_waits(&self) -> bool {
        self.pressed.is_some_and(|(id, with)| {
            with == With::Pointer && self.node(id).is_some_and(|n| n.menu_on_hold && n.on_menu.is_some())
        })
    }

    /// It was held long enough: its menu's message, and its press is over
    /// (letting go does nothing). Not once the pointer has left it.
    pub(crate) fn hold_menu(&mut self) -> Response<M> {
        let mut r = Response::default();
        if self.menu_waits()
            && let Some((id, _)) = self.pressed
            && let Some(i) = self.index(id)
            && self.held(id, &self.nodes[i].rect)
        {
            self.pressed = None;
            self.send_menu(i, &mut r);
            r.redraw = true;
        }
        r
    }

    /// The innermost scrolling place at `x`, `y` that has more than it shows.
    fn scroller_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.nodes.len()).rev().find(|&i| {
            matches!(self.nodes[i].what, What::Scroll { content, across } if content > extent(&self.nodes[i].rect, across) + 0.5)
                && self.hit(i, x, y)
        })
    }

    /// The nearest scrolling place around node `i`.
    fn scroller_of(&self, i: usize) -> Option<usize> {
        let mut p = self.nodes[i].parent;
        while let Some(q) = p {
            if let What::Scroll { .. } = self.nodes[q].what {
                return Some(q);
            }
            p = self.nodes[q].parent;
        }
        None
    }

    /// Scrolls the place named `name` to `offset` points from its top at the
    /// next layout where it appears (kept to its content).
    pub fn set_scroll_place(&mut self, name: &str, offset: f32) {
        if offset.is_finite() {
            self.scroll_wanted.insert(name.to_string(), offset.max(0.0));
        }
    }

    /// The keyboard to the element named `name` at the next layout, or to
    /// nothing.
    pub fn set_focus_place(&mut self, name: Option<&str>) {
        self.focus_wanted = Some(name.map(str::to_string));
    }

    /// The name of the element with the keyboard ("" if it has none), if any.
    pub fn focused_name(&self) -> Option<String> {
        self.focus.and_then(|f| self.node(f)).map(|n| n.name.clone().unwrap_or_default())
    }

    /// Each named scrolling place and how far it is scrolled, in points.
    pub fn scroll_places(&self) -> Vec<(String, f32)> {
        self.nodes
            .iter()
            .filter(|n| matches!(n.what, What::Scroll { .. }))
            .filter_map(|n| Some((n.name.clone()?, self.scrolls.get(&n.id).map_or(0.0, |s| s.offset))))
            .collect()
    }

    /// Each named scrolling place's size ([`ScrollSpan`]).
    pub fn scroll_spans(&self) -> Vec<(String, ScrollSpan)> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| match n.what {
                What::Scroll { content, across } => {
                    // The child's own width: the scroll's less the bar's gutter
                    // when the bar shows (layout.rs, SCROLL_GUTTER).
                    let child = self.nodes[i + 1..].iter().find(|c| c.parent == Some(i)).map_or(n.rect, |c| c.rect);
                    let room = extent(&child, !across).min(extent(&n.rect, !across));
                    Some((n.name.clone()?, ScrollSpan { content, view: extent(&n.rect, across), across: room }))
                }
                _ => None,
            })
            .collect()
    }

    /// Moves scrolling place `i` by `dy` along its way (down, or across);
    /// true if it moved.
    fn scroll_by(&mut self, i: usize, dy: f32) -> bool {
        let What::Scroll { content, across } = self.nodes[i].what else { return false };
        let h = extent(&self.nodes[i].rect, across);
        let max = (content - h).max(0.0);
        let id = self.nodes[i].id;
        let s = self.scrolls.entry(id).or_default();
        let before = s.offset;
        s.offset = (s.offset + dy).clamp(0.0, max);
        let moved = s.offset != before;
        // A grid inside, scrolled past the rows laid out: laid out again.
        if let Some((lo, hi)) = self.lazy.get(&id)
            && (s.offset < *lo || s.offset + h > *hi)
        {
            self.relayout = true;
        }
        moved
    }

    /// Whether the tree must be laid out again: a grid was scrolled past the
    /// rows built for it (taken once).
    pub fn take_relayout(&mut self) -> bool {
        std::mem::take(&mut self.relayout)
    }

    /// How much taller the outermost scrolling place's content is than the
    /// place itself (negative: shorter), as last laid out; None without one.
    pub fn overflow(&self) -> Option<f32> {
        self.nodes.iter().find_map(|n| match n.what {
            What::Scroll { content, across: false } => Some(content - n.rect.h),
            _ => None,
        })
    }

    /// The scroll bar of scrolling place `i` ([`crate::scrollbar`]), if it
    /// has one, and how it is drawn now.
    fn bar(&self, i: usize) -> Option<(crate::scrollbar::Bar, crate::scrollbar::State)> {
        use crate::scrollbar::{Axis, Bar, State};
        let What::Scroll { content, across } = self.nodes[i].what else { return None };
        let r = self.shown(i);
        let offset = self.scrolls.get(&self.nodes[i].id).map_or(0.0, |s| s.offset);
        let bar = if across {
            // Along the foot, in the gutter the layout left under the child.
            Bar::new(r, Axis::Across, content, r.w, offset)?
        } else {
            // The track: the place, less any of it under the window's bar.
            let top = r.y.max(self.under_bar.min(r.y + r.h - 24.0));
            Bar::new(Rect::new(r.x, top, r.w, r.y + r.h - top), Axis::Down, content, r.h, offset)?
        };
        let held = matches!(self.drag, Some(Drag::Bar { id, .. }) if id == self.nodes[i].id);
        let state = if held {
            State::Held
        } else if self.bar_near == Some(self.nodes[i].id) {
            State::Near
        } else {
            State::Rest
        };
        Some((bar, state))
    }

    /// The scroll bar's thumb of scrolling place `i`, if it has one.
    fn thumb(&self, i: usize) -> Option<Rect> {
        self.bar(i).map(|(b, state)| b.thumb(state))
    }

    /// The scrolling place whose bar a pointer at (x, y) has come for: over
    /// the strip along its right edge, when it has a bar.
    /// Whether a scroll bar shows wide now (tests).
    #[cfg(test)]
    pub(crate) fn bar_wide(&self) -> bool {
        self.bar_near.is_some()
    }

    /// Where the pointer last was over the window, if it is.
    pub fn pointer_at(&self) -> Option<(f32, f32)> {
        self.pointer_pos
    }

    /// The bar to show wide now for one the pointer is near: one already
    /// wide stays; another waits BAR_SETTLE (a recheck asked for then).
    fn settled_bar(&mut self, want: Option<Id>, r: &mut Response<M>) -> Option<Id> {
        let Some(id) = want else {
            self.bar_wait = None;
            return None;
        };
        let wide = self.bar_near == Some(id)
            || self
                .nodes
                .iter()
                .any(|n| n.id == id && matches!(&n.what, What::Area { doc, .. } if doc.borrow().bar_near));
        if wide {
            self.bar_wait = None;
            return Some(id);
        }
        let now = std::time::Instant::now();
        match self.bar_wait {
            Some((w, since)) if w == id => {
                let held = now.duration_since(since);
                if held >= BAR_SETTLE {
                    self.bar_wait = None;
                    return Some(id);
                }
                r.recheck = Some(BAR_SETTLE - held);
            }
            _ => {
                self.bar_wait = Some((id, now));
                r.recheck = Some(BAR_SETTLE);
            }
        }
        None
    }

    fn bar_near_at(&self, x: f32, y: f32) -> Option<Id> {
        let s = self.scroller_at(x, y)?;
        let r = self.shown(s);
        let near = if self.across(s) { y >= r.y + r.h - BAR_NEAR } else { x >= r.x + r.w - BAR_NEAR };
        (near && self.thumb(s).is_some()).then_some(self.nodes[s].id)
    }

    /// Scrolls the places around node `i` so that it can be seen.
    fn reveal(&mut self, i: usize) {
        let mut child = i;
        while let Some(s) = self.scroller_of(child) {
            let (r, area) = (self.shown(i), self.shown(s));
            // Along the place's way: y and height down, x and width across.
            let ((at, len), (from, room)) =
                if self.across(s) { ((r.x, r.w), (area.x, area.w)) } else { ((r.y, r.h), (area.y, area.h)) };
            let dy = if at < from {
                at - from - 8.0
            } else if at + len > from + room {
                (at + len - (from + room) + 8.0).min(at - from)
            } else {
                0.0
            };
            if dy != 0.0 {
                self.scroll_by(s, dy);
            }
            child = s;
        }
    }

    fn focusables(&self) -> Vec<Id> {
        self.nodes.iter().filter(|n| n.focusable()).map(|n| n.id).collect()
    }

    pub fn focused(&self) -> Option<Id> {
        self.focus
    }

    #[cfg(test)]
    pub(crate) fn ids(&self) -> Vec<Id> {
        self.nodes.iter().map(|n| n.id).collect()
    }

    /// Every scroll bar's thumb, where it is drawn now (tests).
    #[cfg(test)]
    pub(crate) fn thumbs(&self) -> Vec<Rect> {
        (0..self.nodes.len()).filter_map(|i| self.thumb(i)).collect()
    }

    #[cfg(test)]
    pub(crate) fn scroll_offset(&self) -> f32 {
        self.scrolls.values().map(|s| s.offset).sum()
    }

    /// The open field menu's lines (for tests).
    #[cfg(test)]
    pub(crate) fn field_menu_labels(&self) -> Option<Vec<String>> {
        self.field_menu.as_ref().map(|m| m.items.iter().map(|(l, _)| l.clone()).collect())
    }

    #[cfg(test)]
    pub(crate) fn field_text(&self) -> Option<(String, usize, usize)> {
        let f = self.fields.get(&self.focus?)?;
        Some((f.text.clone(), f.anchor, f.caret))
    }

    /// True while something moves by itself (a flick's momentum, a switch's
    /// slide): a frame is wanted every time the monitor can show one.
    pub fn animating(&self) -> bool {
        let now = Instant::now();
        self.scrolls.values().any(|s| s.velocity != 0.0)
            || (!self.steady
                && self.switches.values().any(|s| s.changed.is_some_and(|t| now.duration_since(t) < SLIDE)))
    }

    /// Moves momentum on to `now`. Called before each frame.
    pub fn advance(&mut self, now: Instant) {
        self.tip_due(now);
        let dt = self.last_tick.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32()).min(0.1);
        self.last_tick = Some(now);
        if dt == 0.0 {
            return;
        }
        let moving: Vec<(usize, f32)> = (0..self.nodes.len())
            .filter_map(|i| self.scrolls.get(&self.nodes[i].id).filter(|s| s.velocity != 0.0).map(|s| (i, s.velocity)))
            .collect();
        for (i, v) in moving {
            let moved = self.scroll_by(i, v * dt);
            if let Some(s) = self.scrolls.get_mut(&self.nodes[i].id) {
                s.velocity *= (-4.0 * dt).exp();
                if !moved || s.velocity.abs() < 20.0 {
                    s.velocity = 0.0;
                }
            }
        }
    }

    /// When the toolkit wants to be woken next: the caret's blink, or a tip's time.
    pub fn next_timer(&self) -> Option<Instant> {
        let tip = self
            .tip
            .as_ref()
            .filter(|t| t.state == TipState::Waiting)
            .map(|t| t.since + TIP_AFTER)
            // Past: the frame already asked for shows it.
            .filter(|at| *at > Instant::now());
        match (self.next_blink(), tip) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The tip for what is at `x`, `y`: its place and its words.
    fn tip_at(&self, x: f32, y: f32) -> Option<(Rect, String)> {
        let hidden = self.hidden();
        (0..self.nodes.len()).rev().filter(|&i| !hidden[i]).find_map(|i| match &self.nodes[i].what {
            What::Label { whole: Some(text), .. } if self.hit(i, x, y) => Some((self.shown(i), text.clone())),
            What::Drawing { tips: Some(tips), .. } if self.hit(i, x, y) => {
                tips.borrow().iter().rev().find(|(r, _)| inside(r, x, y)).cloned()
            }
            _ => None,
        })
    }

    /// The pointer's place against the tip: a new thing under it starts the wait.
    fn tip_input(&mut self, input: &Input, r: &mut Response<M>) {
        let was = self.tip.as_ref().is_some_and(|t| t.state == TipState::Shown);
        match *input {
            Input::PointerMoved { x, y } => {
                let busy =
                    self.pressed.is_some() || self.drag.is_some() || self.open.is_some() || self.field_menu.is_some();
                let at = if busy { None } else { self.tip_at(x, y) };
                match (at, &self.tip) {
                    (Some((place, text)), Some(t)) if t.place == place && t.text == text => {}
                    (Some((place, text)), _) => {
                        self.tip = Some(Tip { place, text, since: Instant::now(), state: TipState::Waiting })
                    }
                    (None, _) => self.tip = None,
                }
            }
            Input::PointerLeft | Input::Focus(false) => self.tip = None,
            Input::Button { .. } | Input::Key { pressed: true, .. } | Input::Scroll { .. } | Input::Touch { .. } => {
                if let Some(t) = &mut self.tip {
                    t.state = TipState::Away;
                }
            }
            _ => {}
        }
        if was && !self.tip.as_ref().is_some_and(|t| t.state == TipState::Shown) {
            r.redraw = true;
        }
    }

    /// Before a frame: the tip shows once its time has come, and goes with
    /// the thing it was for (a folder read again, a list scrolled).
    fn tip_due(&mut self, now: Instant) {
        let Some(t) = &self.tip else { return };
        let there = self.pointer_pos.and_then(|(x, y)| self.tip_at(x, y));
        if there.is_none_or(|(place, text)| place != t.place || text != t.text) {
            self.tip = None;
        } else if t.state == TipState::Waiting
            && now >= t.since + TIP_AFTER
            && let Some(t) = &mut self.tip
        {
            t.state = TipState::Shown;
        }
    }

    /// The tip, in front of everything and inside the window: under what it
    /// is for, or over it where there is no room under.
    fn draw_tip(&self, scene: &mut Scene, fonts: &mut Fonts, theme: &Theme) {
        let Some(t) = self.tip.as_ref().filter(|t| t.state == TipState::Shown) else { return };
        let Some(f) = crate::face_for(fonts, &theme.font, &theme.mono, 400) else { return };
        let size = vergence_look::text_size(TIP_TEXT, self.text_factor);
        let (pad_x, pad_y, edge) = (8.0, 5.0, 4.0);
        let room = (self.size.0 - 2.0 * (edge + pad_x)).clamp(40.0, TIP_WIDE);
        let (lines, _) = crate::words::fit_lines(&t.text, room, 12, &mut |s| fonts.layout(f, size, s).1);
        let step = (size * 1.35).round();
        let wide = lines.iter().map(|l| fonts.layout(f, size, l).1).fold(0.0, f32::max).ceil();
        let (w, h) = (wide + 2.0 * pad_x, lines.len() as f32 * step + 2.0 * pad_y);
        let x = (t.place.x + (t.place.w - w) / 2.0).min(self.size.0 - w - edge).max(edge).round();
        let under = t.place.y + t.place.h + 4.0;
        let y = if under + h + edge <= self.size.1 { under } else { (t.place.y - h - 4.0).max(edge) }.round();
        let look = menu_ground(scene, Rect::new(x, y, w, h), theme);
        let ascent = fonts.metrics(f, size).ascent;
        for (k, l) in lines.iter().enumerate() {
            let base = (y + pad_y + k as f32 * step + (step - size * 1.2) / 2.0 + ascent).round();
            text_proportional(scene, fonts, f, size, look.ink, Point::new(x + pad_x, base), l);
        }
    }

    /// The tip showing now, if one is.
    pub fn tip_shown(&self) -> Option<&str> {
        self.tip.as_ref().filter(|t| t.state == TipState::Shown).map(|t| t.text.as_str())
    }

    /// The caret's next blink.
    fn next_blink(&self) -> Option<Instant> {
        // Steady, or the window without the keyboard: nothing blinks, and a
        // window in the background is not woken twice a second.
        if self.steady || !self.keyboard {
            return None;
        }
        let focused_field = self
            .focus
            .and_then(|id| self.node(id))
            .is_some_and(|n| matches!(n.what, What::Field { .. } | What::Area { .. }));
        if !focused_field {
            return None;
        }
        let since = Instant::now().saturating_duration_since(self.blink);
        let n = since.as_millis() / BLINK.as_millis() + 1;
        Some(self.blink + BLINK * n as u32)
    }

    /// The caret is drawn now.
    fn caret_on(&self) -> bool {
        self.steady
            || !self.keyboard
            || (Instant::now().saturating_duration_since(self.blink).as_millis() / BLINK.as_millis()).is_multiple_of(2)
    }

    /// Whether the window has the keyboard, as last told.
    pub fn has_keyboard(&self) -> bool {
        self.keyboard
    }

    fn caret_moved(&mut self) {
        self.blink = Instant::now();
    }

    /// The text area `id`'s document, if it is one.
    fn area_doc(&self, id: Id) -> Option<crate::textarea::TextDoc> {
        match self.node(id).map(|n| &n.what) {
            Some(What::Area { doc, .. }) => Some(doc.clone()),
            _ => None,
        }
    }

    /// Tells the program a text area's text or caret changed.
    fn area_changed(&self, id: Id, r: &mut Response<M>) {
        if let Some(What::Area { on_change: Some(m), .. }) = self.node(id).map(|n| &n.what) {
            r.messages.push(m.clone());
        }
    }

    /// What a key or a paste did in text area `id`, for the program and the window.
    fn area_effect(&mut self, id: Id, e: crate::textarea::Effect, r: &mut Response<M>) {
        if e.copy.is_some() {
            r.copy = e.copy;
        }
        r.paste |= e.paste;
        if e.text || e.moved {
            self.caret_moved();
            self.area_changed(id, r);
        }
        r.redraw = true;
        r.used = e.used;
    }

    /// What pressing `id` does (a button, a switch, a choice's opening).
    fn activate(&mut self, id: Id, r: &mut Response<M>) {
        let Some(i) = self.index(id) else { return };
        match &self.nodes[i].what {
            // A radio button already chosen stays chosen: nothing to send.
            What::Button { look: ButtonLook::Radio(true), .. } => {}
            What::Button { on_press: Some(m), .. } => {
                r.messages.push(m.clone());
                let b = self.nodes[i].rect;
                r.from = Some((b.x, b.y, b.w, b.h));
            }
            What::Switch { on, on_toggle: Some(f) } => r.messages.push(f(!*on)),
            What::Choice { selected, on_select: Some(_), .. } => {
                self.open = Some(Open { id, hl: *selected, offset: 0.0 });
                self.reveal_open();
            }
            _ => {}
        }
        r.redraw = true;
    }

    /// Does `action` to the widget with meaning node `id` (Contract 3,
    /// meaning milestone 1) through the same paths a person's input takes:
    /// a press is the keyboard's activation, a field's new text is typed
    /// over its whole text (one step to undo), a choice's item is picked.
    /// An action never moves the focus but Focus itself, and never touches
    /// a secret field's text. Err says why not, in a few words.
    pub fn act(&mut self, id: Id, action: &vergence_ui::Action) -> Result<Response<M>, String> {
        use vergence_ui::Action;
        let i = self.index(id).ok_or("no such node")?;
        let mut r = Response::default();
        let usable = self.nodes[i].active();
        match action {
            Action::Press => match &self.nodes[i].what {
                What::Button { on_press: Some(_), .. }
                | What::Switch { on_toggle: Some(_), .. }
                | What::Choice { on_select: Some(_), .. }
                    if usable =>
                {
                    self.reveal(i);
                    self.activate(id, &mut r);
                }
                What::Button { .. } | What::Switch { .. } | What::Choice { .. } => return Err("it is off".into()),
                // A field pressed: Enter in it (what it does with its text: a
                // search, a page to go to). Reader milestone 1, step 6.
                What::Field { on_submit: Some(m), .. } if usable => {
                    r.messages.push(m.clone());
                    r.redraw = true;
                }
                What::Field { .. } => return Err("it does nothing with Enter".into()),
                _ => return Err("it cannot be pressed".into()),
            },
            Action::Focus => {
                if !self.nodes[i].focusable() {
                    return Err("it cannot take the keyboard".into());
                }
                self.focus = Some(id);
                self.ring = true;
                self.reveal(i);
                r.redraw = true;
            }
            Action::Set(value) => match &self.nodes[i].what {
                What::Field { secret: true, .. } => return Err("a secret field is not set by actions".into()),
                What::Field { value: current, on_input: Some(_), .. } if usable => {
                    let current = current.clone();
                    let f = self.fields.entry(id).or_insert_with(|| FieldState {
                        text: current.clone(),
                        sent: current,
                        ..Default::default()
                    });
                    f.anchor = 0;
                    f.caret = f.text.len();
                    self.field_insert(id, value, crate::edit::Kind::Other, &mut r);
                    if self.fields.get(&id).is_some_and(|f| f.text != *value) && !value.is_empty() {
                        return Err("the field took only part of it (one line, at most its room)".into());
                    }
                }
                What::Switch { on, on_toggle: Some(f) } if usable => {
                    let want = match value.to_ascii_lowercase().as_str() {
                        "on" | "true" | "yes" | "1" => true,
                        "off" | "false" | "no" | "0" => false,
                        _ => return Err("a switch is on or off".into()),
                    };
                    if want != *on {
                        r.messages.push(f(want));
                    }
                    r.redraw = true;
                }
                What::Slider { min, max, marks, stops, on_change: Some(f), on_release, .. } if usable => {
                    let v: f32 = value.trim().parse().map_err(|_| "a slider's value is a number")?;
                    if !v.is_finite() {
                        return Err("a slider's value is a number".into());
                    }
                    let v = v.clamp(min.min(*max), max.max(*min));
                    r.messages.push(f(if *stops { slider_stop(marks, v) } else { v }));
                    r.messages.extend(on_release.clone());
                    r.redraw = true;
                }
                What::Choice { .. } => return self.act(id, &Action::Choose(value.clone())),
                What::Area { doc, .. } if usable && doc.borrow().options().editable => {
                    let doc = doc.clone();
                    {
                        let mut d = doc.borrow_mut();
                        d.select_all();
                        d.insert(value);
                    }
                    self.caret_moved();
                    self.area_changed(id, &mut r);
                    r.redraw = true;
                }
                What::Field { .. } | What::Switch { .. } | What::Slider { .. } | What::Area { .. } => {
                    return Err("it is off".into());
                }
                _ => return Err("it has no value to set".into()),
            },
            Action::Choose(name) => match &self.nodes[i].what {
                What::Choice { options, on_select: Some(f), .. } if usable => {
                    let k = options
                        .iter()
                        .position(|o| o == name)
                        .or_else(|| options.iter().position(|o| o.eq_ignore_ascii_case(name)))
                        .ok_or_else(|| format!("no item named {name:?} (its items: {})", options.join(", ")))?;
                    r.messages.push(f(k));
                    if self.open.is_some_and(|o| o.id == id) {
                        self.open = None;
                    }
                    r.redraw = true;
                }
                What::Choice { .. } => return Err("it is off".into()),
                // A rich text's link, by its words: followed.
                What::Rich { spans, on_link: Some(f), .. } => {
                    let links = link_names(spans);
                    let (k, _) = links
                        .iter()
                        .find(|(_, n)| n == name)
                        .or_else(|| links.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)))
                        .ok_or_else(|| format!("no link named {name:?}"))?;
                    r.messages.push(f(*k));
                    r.redraw = true;
                }
                _ => return Err("it has no items to choose from".into()),
            },
            Action::Reveal => {
                self.reveal(i);
                r.redraw = true;
            }
            // Typing and keys are a terminal's (bus v38); a widget's text is Set.
            Action::Type(_) | Action::Key(_) => return Err("this widget takes Set, not typing".into()),
        }
        r.used = true;
        Ok(r)
    }

    /// The open list's place, the height of an item, and how many there are.
    fn list_rect(&self) -> Option<(Rect, f32, usize)> {
        let o = self.open?;
        let i = self.index(o.id)?;
        let What::Choice { options, step, .. } = &self.nodes[i].what else { return None };
        let at = self.shown(i);
        let item = (step + 2.0 * ITEM_PAD).ceil();
        let (w, h) = self.size;
        let full = options.len() as f32 * item + 2.0 * vergence_look::MENU_PAD;
        let below = h - (at.y + at.h) - 8.0;
        let above = at.y - 8.0;
        let (y, lh) = if full <= below || below >= above {
            (at.y + at.h + 2.0, full.min(below.max(item + 8.0)))
        } else {
            let lh = full.min(above);
            (at.y - 2.0 - lh, lh)
        };
        let lw = at.w.max(120.0).min(w - 16.0);
        let x = at.x.min(w - 8.0 - lw).max(8.0);
        Some((Rect::new(x, y.max(4.0), lw, lh), item, options.len()))
    }

    /// The item of the open list at `x`, `y`.
    fn item_at(&self, x: f32, y: f32) -> Option<usize> {
        let (r, item, n) = self.list_rect()?;
        if !inside(&r, x, y) {
            return None;
        }
        let k = ((y - r.y - vergence_look::MENU_PAD + self.open?.offset) / item).floor();
        (k >= 0.0 && (k as usize) < n).then_some(k as usize)
    }

    fn reveal_open(&mut self) {
        let Some((r, item, n)) = self.list_rect() else { return };
        let Some(o) = self.open.as_mut() else { return };
        let max = (n as f32 * item + 8.0 - r.h).max(0.0);
        if let Some(h) = o.hl {
            let top = h as f32 * item;
            if top < o.offset {
                o.offset = top;
            } else if top + item > o.offset + r.h - 8.0 {
                o.offset = top + item - (r.h - 8.0);
            }
        }
        o.offset = o.offset.clamp(0.0, max);
    }

    fn choose(&mut self, k: usize, r: &mut Response<M>) {
        if let Some(o) = self.open.take()
            && let Some(Node { what: What::Choice { on_select: Some(f), .. }, .. }) = self.node(o.id)
        {
            r.messages.push(f(k));
        }
        r.redraw = true;
        r.used = true;
    }

    /// A slider's value at `x`.
    fn slider_at(&self, i: usize, x: f32) -> Option<f32> {
        let What::Slider { min, max, step, ref marks, stops, .. } = self.nodes[i].what else { return None };
        let (x0, w) = slider_track(&self.shown(i));
        let v = slider_value(min, max, step, (x - x0) / w);
        Some(if stops { slider_stop(marks, v) } else { v })
    }

    fn slider_send(&mut self, id: Id, value: f32, r: &mut Response<M>) {
        let before = match self.drag {
            Some(Drag::Slider { id: d, value, .. }) if d == id => Some(value),
            _ => None,
        };
        if let Some(Drag::Slider { value: v, .. }) = self.drag.as_mut() {
            *v = value;
        }
        let was = before.or_else(|| match self.node(id).map(|n| &n.what) {
            Some(What::Slider { value, .. }) => Some(*value),
            _ => None,
        });
        if let Some(Node { what: What::Slider { on_change: Some(f), .. }, .. }) = self.node(id)
            && was.is_none_or(|w| (value - w).abs() > f32::EPSILON)
        {
            r.messages.push(f(value));
        }
        r.redraw = true;
        r.used = true;
    }

    fn slider_release(&mut self, id: Id, r: &mut Response<M>) {
        if let Some(Node { what: What::Slider { on_release: Some(m), .. }, .. }) = self.node(id) {
            r.messages.push(m.clone());
        }
        r.redraw = true;
        r.used = true;
    }

    /// Tells a drawing of `t`, in its own coordinates.
    fn tell_drawing(&self, id: Id, t: Touch, r: &mut Response<M>) {
        let Some(i) = self.index(id) else { return };
        let What::Drawing { on_touch: Some(f), .. } = &self.nodes[i].what else { return };
        let o = self.shown(i);
        let local = match t {
            Touch::Press { x, y } => Touch::Press { x: x - o.x, y: y - o.y },
            Touch::Move { x, y, pressed } => Touch::Move { x: x - o.x, y: y - o.y, pressed },
            Touch::Release { x, y } => Touch::Release { x: x - o.x, y: y - o.y },
            Touch::Leave => Touch::Leave,
        };
        r.messages.extend(f(local));
        r.used = true;
    }

    /// The byte offset in field `i`'s text nearest to `x` on the screen.
    /// The selected text of field or text area `id`, for the primary
    /// selection: none when nothing is selected, and never a secret's.
    fn primary_text(&self, id: Id) -> Option<String> {
        if let Some(doc) = self.area_doc(id) {
            let doc = doc.borrow();
            let text = if doc.options().untold { String::new() } else { doc.selected_text() };
            return (!text.is_empty()).then_some(text);
        }
        let i = self.index(id)?;
        if !matches!(self.nodes[i].what, What::Field { secret: false, .. }) {
            return None;
        }
        let f = self.fields.get(&id)?;
        let (a, b) = (f.caret.min(f.anchor), f.caret.max(f.anchor));
        (a < b && b <= f.text.len()).then(|| f.text[a..b].to_string())
    }

    /// A middle click: on an editable field or a text area, the caret goes
    /// under the pointer and the primary selection is asked for.
    fn middle_paste(&mut self, x: f32, y: f32, r: &mut Response<M>) {
        let Some(id) = self.target(x, y) else { return };
        let Some(i) = self.index(id) else { return };
        match &self.nodes[i].what {
            What::Field { on_input: Some(_), .. } => {
                let at = self.field_offset(i, x);
                if let Some(f) = self.fields.get_mut(&id) {
                    f.caret = at;
                    f.anchor = at;
                }
            }
            What::Area { doc, .. } => {
                let doc = doc.clone();
                let e = doc.borrow_mut().press(x, y, 1, false);
                if e.used {
                    return;
                }
            }
            _ => return,
        }
        self.focus = Some(id);
        self.caret_moved();
        r.paste_primary = true;
        r.redraw = true;
        r.used = true;
    }

    fn field_offset(&self, i: usize, x: f32) -> usize {
        let Some(f) = self.fields.get(&self.nodes[i].id) else { return 0 };
        let glass = if matches!(self.nodes[i].what, What::Field { search: true, .. }) { SEARCH_GLASS } else { 0.0 };
        let local = x - (self.shown(i).x + FIELD_PAD_H + glass) + f.shift;
        f.stops.iter().min_by(|a, b| (a.1 - local).abs().total_cmp(&(b.1 - local).abs())).map_or(f.text.len(), |s| s.0)
    }

    /// A right click on field `id` at `x`, `y`: suggestions for the word
    /// there if it is spelled wrong, then Cut, Copy and Paste.
    fn open_field_menu(&mut self, id: Id, x: f32, y: f32) {
        let Some(i) = self.index(id) else { return };
        let (secret, search, editable) = match &self.nodes[i].what {
            What::Field { secret, search, on_input, .. } => (*secret, *search, on_input.is_some()),
            _ => return,
        };
        let at = self.field_offset(i, x);
        let Some(f) = self.fields.get_mut(&id) else { return };
        let (a, b) = (f.caret.min(f.anchor), f.caret.max(f.anchor));
        if !(a != b && at >= a && at <= b) {
            f.caret = at;
            f.anchor = at;
        }
        let mut items: Vec<(String, FieldAct)> = Vec::new();
        if self.spell
            && !secret
            && !search
            && let Some(sp) = vergence_spell::speller()
            && let Some((wa, wb)) =
                vergence_spell::words_to_check(&f.text).into_iter().find(|(wa, wb)| *wa <= at && at <= *wb)
        {
            let w = f.text[wa..wb].to_string();
            if !sp.check(&w) {
                let sug = sp.suggest(&w, 5);
                if sug.is_empty() {
                    items.push(("No suggestions".into(), FieldAct::Nothing));
                }
                for s in sug {
                    items.push((s.clone(), FieldAct::Replace(wa, wb, s)));
                }
                items.push((format!("Add “{w}” to the dictionary"), FieldAct::Add(w)));
            }
        }
        let selected = f.caret != f.anchor;
        // Drawn by the server: the standard menu, every line there, faint
        // when it cannot be done now, the keys at the right (as a text area's).
        if self.server_menus {
            use vergence_ui::MenuLine;
            let mut lines = Vec::new();
            let mut acts = Vec::new();
            for (label, act) in &items {
                let real = *act != FieldAct::Nothing;
                lines.push(MenuLine::Item {
                    id: MENU_ID_BASE + acts.len() as u32,
                    label: label.clone(),
                    keys: String::new(),
                    enabled: real,
                    checked: None,
                });
                acts.push(real.then(|| act.clone()));
            }
            if !items.is_empty() {
                lines.push(MenuLine::Separator);
                acts.push(None);
            }
            for (label, act, on, keys) in [
                ("Cut", FieldAct::Cut, selected && editable && !secret, "Ctrl+X"),
                ("Copy", FieldAct::Copy, selected && !secret, "Ctrl+C"),
                ("Paste", FieldAct::Paste, editable, "Ctrl+V"),
            ] {
                lines.push(MenuLine::Item {
                    id: MENU_ID_BASE + acts.len() as u32,
                    label: label.into(),
                    keys: keys.into(),
                    enabled: on,
                    checked: None,
                });
                acts.push(on.then_some(act));
            }
            self.focus = Some(id);
            self.field_menu = None;
            self.menu_request = Some((x, y, lines));
            self.server_menu = Some(ServerMenu::Field(id, acts));
            return;
        }
        if selected && editable && !secret {
            items.push(("Cut".into(), FieldAct::Cut));
        }
        if selected && !secret {
            items.push(("Copy".into(), FieldAct::Copy));
        }
        if editable {
            items.push(("Paste".into(), FieldAct::Paste));
        }
        if items.is_empty() {
            return;
        }
        self.focus = Some(id);
        // Its size from its words (measured again when drawn), kept on the window.
        let row = vergence_look::MENU_ROW;
        let w = (items.iter().map(|(l, _)| l.chars().count()).max().unwrap_or(4) as f32 * 7.5 + 40.0).max(160.0);
        let h = items.len() as f32 * row + 2.0 * vergence_look::MENU_PAD;
        let rx = x.min(self.size.0 - w - 4.0).max(4.0);
        let ry = if y + h <= self.size.1 - 4.0 { y } else { (y - h).max(4.0) };
        self.field_menu = Some(FieldMenu { id, items, hl: 0, rect: Rect::new(rx, ry, w, h), row });
    }

    /// Does line `k` of the field's menu.
    fn field_menu_choose(&mut self, k: usize, r: &mut Response<M>) {
        let Some(menu) = self.field_menu.take() else { return };
        let Some((_, act)) = menu.items.get(k).cloned() else { return };
        self.field_act(menu.id, act, r);
    }

    /// Does what a line of field `id`'s menu says (drawn here or by the server).
    fn field_act(&mut self, id: Id, act: FieldAct, r: &mut Response<M>) {
        let Some(f) = self.fields.get_mut(&id) else { return };
        let (a, b) = (f.caret.min(f.anchor), f.caret.max(f.anchor));
        match act {
            FieldAct::Replace(wa, wb, with) => {
                let sel = (f.caret, f.anchor);
                if wb <= f.text.len() {
                    f.caret = f.history.edit(&mut f.text, wa, wb, &with, sel, crate::edit::Kind::Other, Instant::now());
                    f.anchor = f.caret;
                    self.field_changed(id, r);
                }
            }
            FieldAct::Add(w) => {
                if let Some(sp) = vergence_spell::speller() {
                    let _ = sp.add(&w);
                }
            }
            FieldAct::Cut | FieldAct::Copy => {
                r.copy = Some(f.text[a..b].to_string());
                if act == FieldAct::Cut {
                    let sel = (f.caret, f.anchor);
                    f.history.edit(&mut f.text, a, b, "", sel, crate::edit::Kind::Other, Instant::now());
                    f.caret = a;
                    f.anchor = a;
                    self.field_changed(id, r);
                }
            }
            FieldAct::Paste => r.paste = true,
            FieldAct::Nothing => {}
        }
        r.redraw = true;
        r.used = true;
    }

    /// Sends field `id`'s text if it changed.
    fn field_changed(&mut self, id: Id, r: &mut Response<M>) {
        let Some(i) = self.index(id) else { return };
        let What::Field { on_input: Some(f), .. } = &self.nodes[i].what else { return };
        let Some(state) = self.fields.get_mut(&id) else { return };
        if state.text != state.sent {
            state.sent = state.text.clone();
            r.messages.push(f(state.text.clone()));
        }
    }

    /// Types `text` into field `id` over its selection: its first line,
    /// without control characters, as much as the field has room for.
    fn field_insert(&mut self, id: Id, text: &str, kind: crate::edit::Kind, r: &mut Response<M>) {
        let editable = self.node(id).is_some_and(|n| matches!(n.what, What::Field { on_input: Some(_), .. }));
        let Some(f) = self.fields.get_mut(&id).filter(|_| editable) else { return };
        let clean: String = text.chars().take_while(|c| *c != '\n' && *c != '\r').filter(|c| !c.is_control()).collect();
        let (a, b) = (f.caret.min(f.anchor), f.caret.max(f.anchor));
        let room = MAX_FIELD.saturating_sub(f.text.len() - (b - a));
        let cut = boundary(&clean, room);
        let sel = (f.caret, f.anchor);
        f.caret = f.history.edit(&mut f.text, a, b, &clean[..cut], sel, kind, Instant::now());
        f.anchor = f.caret;
        self.caret_moved();
        self.field_changed(id, r);
        r.redraw = true;
        r.used = true;
    }

    /// A key in the focused field. True if the field used it.
    fn field_key(&mut self, id: Id, key: u32, text: Option<&str>, m: Modifiers, r: &mut Response<M>) -> bool {
        let Some(i) = self.index(id) else { return false };
        let (secret, editable, submit) = match &self.nodes[i].what {
            What::Field { secret, on_input, on_submit, .. } => (*secret, on_input.is_some(), on_submit.clone()),
            _ => return false,
        };
        let command = m.ctrl || m.logo;
        let letter = char::from_u32(key).map(|c| c.to_ascii_lowercase());
        let Some(f) = self.fields.get_mut(&id) else { return false };
        let (a, b) = (f.caret.min(f.anchor), f.caret.max(f.anchor));
        let selected = a != b;
        let mut edited = false;
        let mut moved = true;
        match key {
            sym::LEFT | sym::RIGHT | sym::HOME | sym::END => {
                let to = match key {
                    sym::LEFT if selected && !m.shift => a,
                    sym::RIGHT if selected && !m.shift => b,
                    sym::LEFT if command || m.alt => prev_word(&f.text, f.caret),
                    sym::RIGHT if command || m.alt => next_word(&f.text, f.caret),
                    sym::LEFT => prev_char(&f.text, f.caret),
                    sym::RIGHT => next_char(&f.text, f.caret),
                    sym::HOME => 0,
                    _ => f.text.len(),
                };
                f.caret = to;
                if !m.shift {
                    f.anchor = to;
                }
                f.history.break_group();
            }
            sym::BACKSPACE | sym::DELETE if editable => {
                let (from, to) = if selected {
                    (a, b)
                } else if key == sym::BACKSPACE {
                    (if command || m.alt { prev_word(&f.text, f.caret) } else { prev_char(&f.text, f.caret) }, f.caret)
                } else {
                    (f.caret, if command || m.alt { next_word(&f.text, f.caret) } else { next_char(&f.text, f.caret) })
                };
                let kind = if selected { crate::edit::Kind::Other } else { crate::edit::Kind::Deleting };
                let sel = (f.caret, f.anchor);
                f.history.edit(&mut f.text, from, to, "", sel, kind, Instant::now());
                f.caret = from;
                f.anchor = from;
                edited = from != to;
            }
            sym::RETURN | sym::KP_ENTER => {
                // A field with nothing to submit leaves Enter to the window
                // (a dialog's button that takes it).
                let Some(m) = submit else { return false };
                r.messages.push(m);
                moved = false;
            }
            _ if command && !m.alt => match letter {
                Some('a') => {
                    f.anchor = 0;
                    f.caret = f.text.len();
                }
                Some(c @ ('c' | 'x')) => {
                    // A secret is never copied.
                    if selected && !secret {
                        r.copy = Some(f.text[a..b].to_string());
                        if c == 'x' && editable {
                            let sel = (f.caret, f.anchor);
                            f.history.edit(&mut f.text, a, b, "", sel, crate::edit::Kind::Other, Instant::now());
                            f.caret = a;
                            f.anchor = a;
                            edited = true;
                        }
                    }
                }
                Some('v') => {
                    r.paste = editable;
                    moved = false;
                }
                // Undo, redo (Ctrl+Shift+Z or Ctrl+Y).
                Some(c @ ('z' | 'y')) if editable => {
                    let back =
                        if c == 'z' && !m.shift { f.history.undo(&mut f.text) } else { f.history.redo(&mut f.text) };
                    let Some((caret, anchor)) = back else { return true };
                    f.caret = caret;
                    f.anchor = anchor;
                    edited = true;
                }
                _ => return false,
            },
            _ => match text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control) && !m.alt) {
                Some(t) => {
                    let t = t.to_string();
                    self.field_insert(id, &t, crate::edit::Kind::Typing, r);
                    return true;
                }
                None => return false,
            },
        }
        if edited {
            self.field_changed(id, r);
        }
        if moved {
            self.caret_moved();
        }
        r.redraw = true;
        r.used = true;
        true
    }

    /// Selects the word around `at` in field `id`.
    fn select_word(&mut self, id: Id, at: usize) {
        let Some(f) = self.fields.get_mut(&id) else { return };
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut a = at;
        while a > 0 && f.text[..a].chars().next_back().is_some_and(word) {
            a = prev_char(&f.text, a);
        }
        let mut b = at;
        while b < f.text.len() && f.text[b..].chars().next().is_some_and(word) {
            b = next_char(&f.text, b);
        }
        f.anchor = a;
        f.caret = b;
    }

    /// Node `i`'s handles (Element::handle), where they are on the screen.
    fn handles(&self, i: usize) -> Vec<Rect> {
        let mut out = Vec::new();
        for j in i + 1..self.nodes.len() {
            // What is inside a node follows it.
            if self.nodes[j].parent.is_none_or(|p| p < i) {
                break;
            }
            if !self.nodes[j].boxed.handle {
                continue;
            }
            let r = self.shown(j);
            out.push(match &self.nodes[j].what {
                What::Label { lines, .. } => {
                    let from = lines.iter().map(|l| l.x).fold(r.w, f32::min);
                    let to = lines.iter().map(|l| l.x + l.width).fold(from, f32::max);
                    Rect::new(r.x + from, r.y, (to - from).min(r.w), r.h)
                }
                _ => r,
            });
        }
        out
    }

    /// The scrolling place around node `i` whose items a box chooses.
    fn box_place(&self, i: usize) -> Option<usize> {
        let mut p = self.nodes[i].parent;
        while let Some(q) = p {
            if self.nodes[q].on_box.is_some() {
                return Some(q);
            }
            p = self.nodes[q].parent;
        }
        None
    }

    /// How far scrolling place `s` is scrolled, across and down.
    fn scrolled_by(&self, s: usize) -> (f32, f32) {
        let o = self.scrolls.get(&self.nodes[s].id).map_or(0.0, |s| s.offset);
        if self.across(s) { (o, 0.0) } else { (0.0, o) }
    }

    /// A press in `s` that is a box once it is pulled.
    fn box_press(&mut self, s: usize, x: f32, y: f32) {
        let (dx, dy) = self.scrolled_by(s);
        let id = self.nodes[s].id;
        self.drag = Some(Drag::Box { id, from: (x + dx, y + dy), at: (x, y), began: false, stepped: None });
    }

    /// Where the box is on the screen, inside its place, once it is one.
    fn box_rect(&self) -> Option<(usize, Rect)> {
        let Some(Drag::Box { id, from, at, began: true, .. }) = self.drag else { return None };
        let s = self.index(id)?;
        let (dx, dy) = self.scrolled_by(s);
        let area = self.shown(s);
        // The pointer can be past the place: what is out of sight there is not taken.
        let (x, y) = (at.0.clamp(area.x, area.x + area.w), at.1.clamp(area.y, area.y + area.h));
        let (fx, fy) = (from.0 - dx, from.1 - dy);
        Some((s, Rect::new(fx.min(x), fy.min(y), (fx - x).abs(), (fy - y).abs())))
    }

    /// The pointer moved, or stayed at an edge, with a box's button held.
    fn box_moved(&mut self, x: f32, y: f32, r: &mut Response<M>) {
        let Some(Drag::Box { id, from, began, stepped, .. }) = self.drag else { return };
        let Some(s) = self.index(id) else { return };
        r.used = true;
        r.cursor = Some(Cursor::Default);
        let (dx, dy) = self.scrolled_by(s);
        let (fx, fy) = (from.0 - dx, from.1 - dy);
        if !began {
            if (x - fx).powi(2) + (y - fy).powi(2) <= 36.0 {
                return;
            }
            self.hover = None;
            self.box_over.clear();
            if let Some(f) = &self.nodes[s].on_box {
                r.messages.push(f(Boxing::Begin));
            }
        }
        // Near an edge, and pulled toward it: the place scrolls, faster the
        // further past; a move is repeated until it is at its end.
        let area = self.shown(s);
        let (at, start, lo, hi) =
            if self.across(s) { (x, fx, area.x, area.x + area.w) } else { (y, fy, area.y, area.y + area.h) };
        let past = if at < start { (at - (lo + BOX_EDGE)).min(0.0) } else { (at - (hi - BOX_EDGE)).max(0.0) };
        let mut step = None;
        if past != 0.0 {
            let now = Instant::now();
            let dt = stepped.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32()).min(0.05);
            let moved = self.scroll_by(s, (past * BOX_SPEED).clamp(-BOX_FASTEST, BOX_FASTEST) * dt);
            if moved || dt == 0.0 {
                r.recheck = Some(Duration::from_millis(15));
            }
            step = Some(now);
        }
        self.drag = Some(Drag::Box { id, from, at: (x, y), began: true, stepped: step });
        self.box_tell(r);
        r.redraw = true;
    }

    /// What the box touches now, told when it is not what was last told.
    fn box_tell(&mut self, r: &mut Response<M>) {
        let Some((s, area)) = self.box_rect() else { return };
        let touches =
            |q: &Rect| q.x <= area.x + area.w && area.x <= q.x + q.w && q.y <= area.y + area.h && area.y <= q.y + q.h;
        let over: Vec<usize> = (s + 1..self.nodes.len())
            .filter_map(|i| {
                let part = self.nodes[i].boxed;
                let k = part.item?;
                let hit = self.box_place(i) == Some(s)
                    && touches(&self.shown(i))
                    && (!part.touch_handles || self.handles(i).iter().any(touches));
                hit.then_some(k)
            })
            .collect();
        if over != self.box_over {
            self.box_over = over.clone();
            if let Some(f) = &self.nodes[s].on_box {
                r.messages.push(f(Boxing::Over(over)));
            }
        }
    }

    /// The box is let go, or the press that was none.
    fn box_done(&mut self, r: &mut Response<M>) {
        let Some(Drag::Box { id, at, began, .. }) = self.drag.take() else { return };
        let Some(s) = self.index(id) else { return };
        let far = |i: usize| {
            let q = self.shown(i);
            let (x, y) = (at.0.clamp(q.x, q.x + q.w), at.1.clamp(q.y, q.y + q.h));
            (at.0 - x).powi(2) + (at.1 - y).powi(2)
        };
        let nearest = (s + 1..self.nodes.len())
            .filter_map(|i| Some((self.nodes[i].boxed.item.filter(|k| self.box_over.contains(k))?, far(i))))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k);
        if let Some(f) = &self.nodes[s].on_box {
            r.messages.push(f(if began { Boxing::Done(nearest) } else { Boxing::Ground }));
        }
        r.redraw = true;
        r.used = true;
    }

    /// Whether a box is being pulled: the keys and the other buttons then
    /// do nothing else.
    pub(crate) fn boxing(&self) -> bool {
        matches!(self.drag, Some(Drag::Box { began: true, .. }))
    }

    /// Escape while a box is pulled: it goes, and what is still held is no press.
    pub(crate) fn box_cancel(&mut self) -> Response<M> {
        let mut r = Response { redraw: true, used: true, ..Response::default() };
        if let Some(Drag::Box { id, .. }) = self.drag.take()
            && let Some(f) = self.index(id).and_then(|s| self.nodes[s].on_box.as_ref())
        {
            r.messages.push(f(Boxing::Canceled));
        }
        r
    }

    /// Where the last move is repeated ([`Response::recheck`]): a box's
    /// pointer can be out of the window.
    pub(crate) fn recheck_at(&self) -> Option<(f32, f32)> {
        match self.drag {
            Some(Drag::Box { at, began: true, .. }) => Some(at),
            _ => self.pointer_pos,
        }
    }

    /// A press of the pointer or a finger at `x`, `y` on whatever is there.
    fn press_at(&mut self, x: f32, y: f32, with: With, r: &mut Response<M>) {
        let Some(id) = self.target(x, y) else {
            // The bare ground: a field being typed in there loses the keys.
            if self.focus.and_then(|f| self.node(f)).is_some_and(|n| matches!(n.what, What::Field { .. })) {
                self.focus = None;
                r.redraw = true;
            }
            // Ground whose items a box chooses.
            if with == With::Pointer
                && let Some(s) =
                    (0..self.nodes.len()).rev().find(|&i| self.nodes[i].on_box.is_some() && self.hit(i, x, y))
            {
                self.box_press(s, x, y);
                r.used = true;
            }
            return;
        };
        let i = self.index(id).expect("a target is in the tree");
        self.ring = false;
        r.redraw = true;
        r.used = true;
        match &self.nodes[i].what {
            What::Slider { value, .. } => {
                let start = *value;
                self.focus = Some(id);
                self.drag = Some(Drag::Slider { id, with, value: start });
                if let Some(v) = self.slider_at(i, x) {
                    self.slider_send(id, v, r);
                }
            }
            What::Field { .. } => {
                self.focus = Some(id);
                let at = self.field_offset(i, x);
                let now = Instant::now();
                let count = match self.click {
                    Some((t, cid, n)) if cid == id && now.duration_since(t) < self.double && with == With::Pointer => {
                        n % 3 + 1
                    }
                    _ => 1,
                };
                self.click = Some((now, id, count));
                match count {
                    2 => self.select_word(id, at),
                    3 => {
                        if let Some(f) = self.fields.get_mut(&id) {
                            f.anchor = 0;
                            f.caret = f.text.len();
                        }
                    }
                    _ => {
                        if let Some(f) = self.fields.get_mut(&id) {
                            f.caret = at;
                            f.anchor = at;
                        }
                        if with == With::Pointer {
                            self.drag = Some(Drag::Select { id });
                        }
                    }
                }
                self.caret_moved();
            }
            What::Drawing { .. } => {
                self.drag = Some(Drag::Drawing { id, with });
                self.tell_drawing(id, Touch::Press { x, y }, r);
            }
            What::Area { doc, .. } => {
                let doc = doc.clone();
                self.focus = Some(id);
                let press = doc.borrow().bar_press(x, y, self.bar_click);
                match press {
                    Some(Press::Grab(grab)) => {
                        doc.borrow_mut().bar_to(y, grab);
                        self.drag = Some(Drag::AreaBar { id, grab });
                        return;
                    }
                    Some(Press::Page(to)) => {
                        doc.borrow_mut().bar_offset(to);
                        r.redraw = true;
                        return;
                    }
                    None => {}
                }
                let now = Instant::now();
                let count = match self.click {
                    Some((t, cid, n)) if cid == id && now.duration_since(t) < self.double && with == With::Pointer => {
                        n % 3 + 1
                    }
                    _ => 1,
                };
                self.click = Some((now, id, count));
                let e = doc.borrow_mut().press(x, y, count, self.shift_press && with == With::Pointer);
                // A line of its popup chosen: done, no dragging.
                if e.used {
                    self.area_effect(id, e, r);
                    r.used = true;
                    return;
                }
                if with == With::Pointer {
                    self.drag = Some(Drag::AreaSelect { id });
                }
                self.caret_moved();
                self.area_changed(id, r);
            }
            // Buttons, switches and choices act when they are let go.
            _ => {
                self.pressed = Some((id, with));
                self.pressed_at = (x, y);
            }
        }
    }

    pub fn input(&mut self, input: &Input) -> Response<M> {
        // A part chooser's press: its held shape at once, and gone when let go.
        let chooser_change = match *input {
            Input::Button { button: MouseButton::Left, pressed: true, x, y, .. } if self.open.is_none() => {
                let t = self.target(x, y);
                self.chooser_held = self
                    .chooser_under(x, y)
                    .filter(|c| t.is_none_or(|t| t == *c))
                    .and_then(|id| self.chooser_cursor(id, x, y, true));
                self.chooser_held.map(|_| (x, y))
            }
            Input::Button { button: MouseButton::Left, pressed: false, x, y, .. } if self.chooser_held.is_some() => {
                self.chooser_held = None;
                Some((x, y))
            }
            _ => None,
        };
        let mut r = self.input_widgets(input);
        self.tip_input(input, &mut r);
        if let Some((x, y)) = chooser_change {
            r.cursor = Some(self.cursor_at(x, y));
        }
        r
    }

    fn input_widgets(&mut self, input: &Input) -> Response<M> {
        let mut r = Response::default();
        // A field's menu, open, has the pointer and the keys it uses.
        if let Some(menu) = self.field_menu.clone() {
            let row_at = |x: f32, y: f32| -> Option<usize> {
                let m = &menu;
                (inside(&m.rect, x, y) && y >= m.rect.y + vergence_look::MENU_PAD)
                    .then(|| (((y - m.rect.y - vergence_look::MENU_PAD) / m.row) as usize).min(m.items.len() - 1))
            };
            match *input {
                Input::PointerMoved { x, y } => {
                    if let Some(k) = row_at(x, y)
                        && let Some(m) = self.field_menu.as_mut()
                    {
                        m.hl = k;
                    }
                    r.cursor = Some(Cursor::Default);
                    r.redraw = true;
                    r.used = true;
                    return r;
                }
                Input::Button { pressed: true, x, y, .. } => {
                    match row_at(x, y) {
                        Some(k) => self.field_menu_choose(k, &mut r),
                        None => self.field_menu = None,
                    }
                    r.redraw = true;
                    r.used = true;
                    return r;
                }
                Input::Key { sym: key, pressed: true, .. } => {
                    let n = menu.items.len();
                    match key {
                        sym::UP => self.field_menu.as_mut().map_or((), |m| m.hl = m.hl.saturating_sub(1)),
                        sym::DOWN => self.field_menu.as_mut().map_or((), |m| m.hl = (m.hl + 1).min(n - 1)),
                        sym::RETURN | sym::KP_ENTER => self.field_menu_choose(menu.hl, &mut r),
                        _ => self.field_menu = None,
                    }
                    if self.field_menu.is_some() || key == sym::RETURN || key == sym::KP_ENTER {
                        r.redraw = true;
                        r.used = true;
                        return r;
                    }
                }
                Input::Focus(false) => self.field_menu = None,
                _ => {}
            }
        }
        match *input {
            Input::PointerMoved { x, y } => self.pointer_moved(x, y, &mut r),
            Input::PointerLeft => {
                self.pointer_pos = None;
                self.bar_wait = None;
                if self.bar_near.take().is_some() {
                    r.redraw = true;
                }
                // A text area's own bar narrows too (it stayed wide when the
                // pointer left over it), unless its thumb is being dragged.
                let area_drag = match self.drag {
                    Some(Drag::AreaBar { id, .. }) => Some(id),
                    _ => None,
                };
                for n in &self.nodes {
                    if let What::Area { doc, .. } = &n.what
                        && area_drag != Some(n.id)
                    {
                        let mut d = doc.borrow_mut();
                        if d.bar_near {
                            d.bar_near = false;
                            r.redraw = true;
                        }
                    }
                }
                if self.hover.take().is_some() {
                    r.redraw = true;
                }
                if let Some(d) = self.over_drawing.take() {
                    self.tell_drawing(d, Touch::Leave, &mut r);
                }
                self.link_hover(None, &mut r);
            }
            Input::Button { button: MouseButton::Left, pressed: true, x, y, modifiers } => {
                self.link_down = if self.open.is_none() { self.link_at(x, y) } else { None };
                // A double-click on a rich text that hears them (off its links).
                if self.open.is_none() && self.link_down.is_none() {
                    let now = Instant::now();
                    match self.double_text_at(x, y) {
                        Some((id, m)) => {
                            if let Some((t, last)) = self.rich_click
                                && last == id
                                && now.duration_since(t) < self.double
                            {
                                r.messages.push(m);
                                r.redraw = true;
                                self.rich_click = None;
                            } else {
                                self.rich_click = Some((now, id));
                            }
                        }
                        None => self.rich_click = None,
                    }
                }
                self.shift_press = modifiers.shift;
                // Judged where the pointer was at this press, not where it is now.
                if self.open.is_some() {
                    self.press_with_list_open(x, y, &mut r);
                } else if let Some(s) = self.scroller_at(x, y)
                    && let Some((bar, state)) = self.bar(s)
                    && let Some(press) = bar.press_as(x, y, state, self.bar_click)
                {
                    match press {
                        Press::Grab(grab) => {
                            self.drag = Some(Drag::Bar { id: self.nodes[s].id, grab });
                            self.bar_to(s, x, y, grab);
                        }
                        Press::Page(to) => {
                            self.scroll_by(s, to - bar.offset);
                        }
                    }
                    r.redraw = true;
                    r.used = true;
                } else {
                    self.press_at(x, y, With::Pointer, &mut r);
                }
            }
            // A right click on a field: its menu (spelling, the clipboard).
            Input::Button { button: MouseButton::Right, pressed: true, x, y, .. }
                if self.open.is_none()
                    && self
                        .target(x, y)
                        .and_then(|id| self.node(id))
                        .is_some_and(|n| matches!(n.what, What::Field { .. })) =>
            {
                if let Some(id) = self.target(x, y) {
                    self.open_field_menu(id, x, y);
                    self.caret_moved();
                    r.redraw = true;
                    r.used = true;
                }
            }
            // A right click on a text area: its menu (spelling, the clipboard).
            Input::Button { button: MouseButton::Right, pressed: true, x, y, .. }
                if self.open.is_none() && self.target(x, y).and_then(|id| self.area_doc(id)).is_some() =>
            {
                if let Some(id) = self.target(x, y)
                    && let Some(doc) = self.area_doc(id)
                {
                    self.focus = Some(id);
                    self.ring = false;
                    doc.borrow_mut().context(x, y);
                    if self.server_menus
                        && let Some(((mx, my), lines)) = doc.borrow_mut().menu_for_server(MENU_ID_BASE)
                    {
                        self.menu_request = Some((mx, my, lines));
                        self.server_menu = Some(ServerMenu::Area(id));
                    }
                    self.caret_moved();
                    self.area_changed(id, &mut r);
                    r.redraw = true;
                    r.used = true;
                }
            }
            // A right click on something with a menu message (Element::on_menu):
            // the innermost one under the pointer sends it.
            Input::Button { button: MouseButton::Right, pressed: true, x, y, .. }
                if self.open.is_none() && self.menu_node(x, y).is_some() =>
            {
                if let Some(i) = self.menu_node(x, y) {
                    self.send_menu(i, &mut r);
                }
            }
            // A middle click on an editable field or text area: the caret goes
            // there and the primary selection is pasted at it.
            Input::Button { button: MouseButton::Middle, pressed: true, x, y, .. } if self.open.is_none() => {
                self.middle_paste(x, y, &mut r);
            }
            Input::Button { button: MouseButton::Left, pressed: false, x, y, .. } => {
                // A link pressed and let go on: followed.
                if let Some((id, k)) = self.link_down.take()
                    && self.link_at(x, y) == Some((id, k))
                    && let Some(Node { what: What::Rich { on_link: Some(f), .. }, .. }) = self.node(id)
                {
                    r.messages.push(f(k));
                    r.used = true;
                    r.redraw = true;
                }
                // A drag that selected, or a double or triple click on a field:
                // what is selected becomes the primary selection.
                let selecting = matches!(self.drag, Some(Drag::Select { .. } | Drag::AreaSelect { .. }))
                    || self.click.is_some_and(|(_, id, n)| n >= 2 && Some(id) == self.focus);
                if selecting && let Some(text) = self.focus.and_then(|id| self.primary_text(id)) {
                    r.select = Some(text);
                }
                if let Some(Drag::Box { .. }) = self.drag {
                    self.box_moved(x, y, &mut r);
                    self.box_done(&mut r);
                    // What the pointer is over now.
                    self.pointer_moved(x, y, &mut r);
                }
                match self.drag.take() {
                    Some(Drag::Slider { id, with: With::Pointer, .. }) => self.slider_release(id, &mut r),
                    Some(Drag::Drawing { id, with: With::Pointer }) => {
                        self.tell_drawing(id, Touch::Release { x, y }, &mut r)
                    }
                    Some(Drag::Bar { .. } | Drag::AreaBar { .. }) => {
                        r.used = true;
                        r.redraw = true;
                        // A thumb let go away from its bar (or outside the
                        // window): the bars as the pointer now finds them, so
                        // one held wide for the drag narrows.
                        self.pointer_moved(x, y, &mut r);
                    }
                    Some(Drag::Select { .. } | Drag::AreaSelect { .. }) => {
                        r.used = true;
                        r.redraw = true;
                    }
                    other => self.drag = other,
                }
                if let Some((id, With::Pointer)) = self.pressed {
                    self.pressed = None;
                    if self.target(x, y) == Some(id) {
                        self.activate(id, &mut r);
                    }
                    r.redraw = true;
                    r.used = true;
                }
            }
            Input::Scroll { x, y, dx, dy, wheel } => {
                let area = self.target(x, y).and_then(|id| self.area_doc(id));
                if self.open.is_none()
                    && let Some(doc) = area
                {
                    doc.borrow_mut().wheel(scrolled(dx, wheel), scrolled(dy, wheel));
                    r.redraw = true;
                    r.used = true;
                } else if self.open.is_some() {
                    if let Some((lr, item, n)) = self.list_rect()
                        && let Some(o) = self.open.as_mut()
                    {
                        let max = (n as f32 * item + 8.0 - lr.h).max(0.0);
                        o.offset = (o.offset + scrolled(dy, wheel)).clamp(0.0, max);
                    }
                    r.redraw = true;
                    r.used = true;
                } else if let Some(s) = self.scroller_at(x, y) {
                    if let Some(st) = self.scrolls.get_mut(&self.nodes[s].id) {
                        st.velocity = 0.0;
                    }
                    // Sideways, a plain wheel's turn moves it too: it has no other way to go.
                    let d = if self.across(s) && dx != 0.0 { dx } else { dy };
                    r.redraw = self.scroll_by(s, scrolled(d, wheel));
                    r.used = true;
                    if self.boxing() {
                        self.box_tell(&mut r);
                        return r;
                    }
                    // What is now under the pointer, which did not move.
                    let t = self.target(x, y);
                    if t != self.hover {
                        self.hover = t;
                        r.redraw = true;
                    }
                }
            }
            Input::Touch { id: finger, phase, x, y } => self.touch(finger, phase, x, y, &mut r),
            Input::Key { sym: key, ref text, pressed: true, repeat, composing: false, modifiers, .. } => {
                self.key(key, text.as_deref(), repeat, modifiers, &mut r)
            }
            Input::Key { sym: key, pressed: false, .. }
                if key == sym::RETURN || key == sym::KP_ENTER || key == ' ' as u32 =>
            {
                if let Some((_, With::Key)) = self.pressed {
                    self.pressed = None;
                    r.redraw = true;
                    r.used = true;
                }
            }
            Input::Paste(ref text) => {
                if let Some(id) = self.focus {
                    if let Some(doc) = self.area_doc(id) {
                        let changed = doc.borrow_mut().insert(text);
                        self.area_effect(
                            id,
                            crate::textarea::Effect { used: true, text: changed, moved: changed, ..Default::default() },
                            &mut r,
                        );
                    } else {
                        self.field_insert(id, text, crate::edit::Kind::Other, &mut r);
                    }
                }
            }
            Input::Focus(true) => {
                // The keyboard back: the caret solid at once, blinking from here.
                self.keyboard = true;
                self.caret_moved();
                r.redraw = true;
            }
            Input::Focus(false) => {
                self.keyboard = false;
                self.pressed = None;
                self.fingers.clear();
                if self.boxing() {
                    self.box_done(&mut r);
                }
                match self.drag.take() {
                    Some(Drag::Slider { id, .. }) => self.slider_release(id, &mut r),
                    Some(Drag::Drawing { id, .. }) => self.tell_drawing(id, Touch::Leave, &mut r),
                    _ => {}
                }
                r.redraw = true;
            }
            _ => {}
        }
        r
    }

    fn bar_to(&mut self, s: usize, x: f32, y: f32, grab: f32) {
        let Some((bar, _)) = self.bar(s) else { return };
        let at = if self.across(s) { x } else { y };
        self.scroll_by(s, bar.offset_at(at, grab) - bar.offset);
    }

    /// The link of a rich text at (x, y): the text's id and the link's number.
    fn link_at(&self, x: f32, y: f32) -> Option<(Id, usize)> {
        let hidden = self.hidden();
        for i in (0..self.nodes.len()).rev() {
            let What::Rich { lines, spans, ascent, step, on_link: Some(_), .. } = &self.nodes[i].what else { continue };
            if hidden[i] || !self.hit(i, x, y) {
                continue;
            }
            let o = self.shown(i);
            let (lx, ly) = (x - o.x, y - o.y);
            for l in lines {
                let top = l.baseline - ascent;
                if ly < top || ly >= top + step {
                    continue;
                }
                return l
                    .pieces
                    .iter()
                    .find(|p| lx >= p.x && lx < p.x + p.w)
                    .and_then(|p| spans[p.span].link)
                    .map(|k| (self.nodes[i].id, k));
            }
            return None;
        }
        None
    }

    /// The rich text at (x, y) that hears double-clicks, and what it sends.
    fn double_text_at(&self, x: f32, y: f32) -> Option<(Id, M)> {
        let hidden = self.hidden();
        (0..self.nodes.len()).rev().find_map(|i| match &self.nodes[i].what {
            What::Rich { on_double: Some(m), .. } if !hidden[i] && self.hit(i, x, y) => {
                Some((self.nodes[i].id, m.clone()))
            }
            _ => None,
        })
    }

    /// The pointer now over `link` (None: over none): the texts told that
    /// asked to hear it, the old one's link drawn plain again.
    fn link_hover(&mut self, link: Option<(Id, usize)>, r: &mut Response<M>) {
        if link == self.link_over {
            return;
        }
        let old = std::mem::replace(&mut self.link_over, link);
        r.redraw = true;
        if let Some((id, _)) = old
            && link.is_none_or(|(n, _)| n != id)
            && let Some(Node { what: What::Rich { on_hover: Some(f), .. }, .. }) = self.node(id)
        {
            r.messages.push(f(None));
        }
        if let Some((id, k)) = link
            && let Some(Node { what: What::Rich { on_hover: Some(f), .. }, .. }) = self.node(id)
        {
            r.messages.push(f(Some(k)));
        }
    }

    /// The pointer's shape at (x, y) as the widgets are now.
    fn cursor_at(&self, x: f32, y: f32) -> Cursor {
        if self.open.is_some() {
            return Cursor::Default;
        }
        if self.drag.is_none() && self.link_at(x, y).is_some() {
            return Cursor::Pointer;
        }
        let t = self.target(x, y);
        let what = t.and_then(|id| self.node(id)).map(|n| &n.what);
        let on_bar = matches!(what, Some(What::Area { doc, .. }) if doc.borrow().bar_hit(x, y).is_some());
        // A drawing pulled keeps its shape wherever the pointer goes.
        let pulled = match self.drag {
            Some(Drag::Drawing { id, .. }) => self.chooser_held.or_else(|| {
                self.node(id).and_then(|n| match n.what {
                    What::Drawing { cursor, .. } => cursor,
                    _ => None,
                })
            }),
            _ => None,
        };
        // A part chooser under the pointer, unless something that takes the
        // pointer is in front of it.
        let chosen = match self.chooser_under(x, y) {
            Some(c) if t.is_none_or(|t| t == c) => self.chooser_cursor(c, x, y, false),
            _ => None,
        };
        // Pressed on one, the press gone on to the program: the shape it began with.
        if self.drag.is_none()
            && let Some(held) = self.chooser_held
        {
            return held;
        }
        let asked = t.and_then(|id| self.node(id)).and_then(|n| n.pointer);
        match (what, self.drag) {
            _ if pulled.is_some() => pulled.unwrap_or(Cursor::Default),
            (_, None) if asked.is_some() => asked.unwrap_or(Cursor::Default),
            (_, Some(Drag::AreaBar { .. })) => Cursor::Default,
            (Some(What::Area { .. }), None) if on_bar => Cursor::Default,
            (_, Some(Drag::Select { .. } | Drag::AreaSelect { .. }))
            | (Some(What::Field { .. } | What::Area { .. }), _) => Cursor::Text,
            (Some(What::Drawing { .. }) | None, _) if chosen.is_some() => chosen.unwrap_or(Cursor::Default),
            (Some(What::Drawing { cursor, .. }), _) => cursor.unwrap_or(Cursor::Default),
            // Buttons, switches, sliders: the arrow, as on the Mac and
            // Windows; the hand only where asked (a link).
            (None, _) | (Some(_), _) => Cursor::Default,
        }
    }

    /// The drawing with a part chooser at (x, y), the frontmost: whether or
    /// not it takes the pointer itself (its program may).
    fn chooser_under(&self, x: f32, y: f32) -> Option<Id> {
        let hidden = self.hidden();
        (0..self.nodes.len())
            .rev()
            .find(|&i| {
                !hidden[i] && matches!(self.nodes[i].what, What::Drawing { chooser: Some(_), .. }) && self.hit(i, x, y)
            })
            .map(|i| self.nodes[i].id)
    }

    /// The shape a drawing's part chooser gives at (x, y), in the window's
    /// coordinates; None for a drawing without one, or for anything else.
    fn chooser_cursor(&self, id: Id, x: f32, y: f32, held: bool) -> Option<Cursor> {
        let i = self.index(id)?;
        let What::Drawing { chooser: Some(over), .. } = &self.nodes[i].what else { return None };
        let o = self.shown(i);
        Some(over(x - o.x, y - o.y).cursor(held))
    }

    /// The pointer's shape now, if it is over the window: after a new
    /// layout, a shape that changed under a pointer at rest (a drawing's
    /// cursor changed by a press or a release) is shown without a move.
    pub fn cursor_now(&self) -> Option<Cursor> {
        self.pointer_pos.map(|(x, y)| self.cursor_at(x, y))
    }

    fn pointer_moved(&mut self, x: f32, y: f32, r: &mut Response<M>) {
        self.pointer_pos = Some((x, y));
        // Pulled by a part of it that is ground: a box begins where it was pressed.
        let (px, py) = self.pressed_at;
        if let Some((id, With::Pointer)) = self.pressed
            && (x - px).powi(2) + (y - py).powi(2) > 36.0
            && let Some(i) = self.index(id)
            && self.nodes[i].boxed.pull_handles
            && let Some(s) = self.box_place(i)
            && !self.handles(i).iter().any(|h| inside(h, px, py))
        {
            self.pressed = None;
            self.box_press(s, px, py);
        }
        if let Some(Drag::Box { .. }) = self.drag {
            return self.box_moved(x, y, r);
        }
        // A scroll bar widens as the pointer comes for it, and narrows as it leaves;
        // a text area's own bar too (Edit), held wide while it is dragged.
        let area_drag = match self.drag {
            Some(Drag::AreaBar { id, .. }) => Some(id),
            _ => None,
        };
        // The bar the pointer is near: a scroller's, or a text area's own.
        // It widens once the pointer has stayed BAR_SETTLE, and narrows at once.
        let scroller = self.bar_near_at(x, y);
        let area = self.nodes.iter().enumerate().find_map(|(i, n)| match &n.what {
            What::Area { .. } => {
                let shown = self.shown(i);
                (inside(&shown, x, y) && x >= shown.x + shown.w - BAR_NEAR).then_some(n.id)
            }
            _ => None,
        });
        let wide_now = self.settled_bar(scroller.or(area), r);
        let near = scroller.filter(|s| wide_now == Some(*s));
        if near != self.bar_near {
            self.bar_near = near;
            r.redraw = true;
        }
        for n in &self.nodes {
            if let What::Area { doc, .. } = &n.what {
                let wide = area_drag == Some(n.id) || (area == Some(n.id) && wide_now == Some(n.id));
                let mut d = doc.borrow_mut();
                if d.bar_near != wide {
                    d.bar_near = wide;
                    r.redraw = true;
                }
            }
        }
        // A button held and pulled away: its drag message, and no press.
        if let Some((id, With::Pointer)) = self.pressed
            && ((x - self.pressed_at.0).powi(2) + (y - self.pressed_at.1).powi(2)) > 36.0
            && let Some(m) = self.node(id).and_then(|n| match &n.what {
                What::Button { on_drag: Some(m), .. } => Some(m.clone()),
                _ => None,
            })
        {
            self.pressed = None;
            r.messages.push(m);
            r.used = true;
            r.redraw = true;
            return;
        }
        match self.drag {
            Some(Drag::Slider { id, with: With::Pointer, .. }) => {
                if let Some(v) = self.index(id).and_then(|i| self.slider_at(i, x)) {
                    self.slider_send(id, v, r);
                }
            }
            Some(Drag::Select { id }) => {
                if let Some(i) = self.index(id) {
                    let at = self.field_offset(i, x);
                    if let Some(f) = self.fields.get_mut(&id) {
                        f.caret = at;
                    }
                    self.caret_moved();
                    r.redraw = true;
                }
            }
            Some(Drag::Bar { id, grab }) => {
                if let Some(s) = self.index(id) {
                    self.bar_to(s, x, y, grab);
                    r.redraw = true;
                }
            }
            Some(Drag::Drawing { id, with: With::Pointer }) => {
                self.tell_drawing(id, Touch::Move { x, y, pressed: true }, r)
            }
            Some(Drag::AreaSelect { id }) => {
                if let Some(doc) = self.area_doc(id) {
                    doc.borrow_mut().drag_to(x, y);
                    self.caret_moved();
                    self.area_changed(id, r);
                    r.redraw = true;
                }
            }
            Some(Drag::AreaBar { id, grab }) => {
                if let Some(doc) = self.area_doc(id) {
                    doc.borrow_mut().bar_to(y, grab);
                    r.redraw = true;
                }
            }
            _ => {}
        }
        if self.open.is_some() {
            let hl = self.item_at(x, y);
            if let Some(o) = self.open.as_mut()
                && hl.is_some()
                && o.hl != hl
            {
                o.hl = hl;
                r.redraw = true;
            }
            r.cursor = Some(Cursor::Default);
            r.used = true;
            return;
        }
        let t = self.target(x, y);
        if t != self.hover {
            self.hover = t;
            r.redraw = true;
        }
        let link = if self.drag.is_none() { self.link_at(x, y) } else { None };
        self.link_hover(link, r);
        r.cursor = Some(self.cursor_at(x, y));
        // A drawing hears the pointer pass over it.
        let drawing = t.filter(|id| self.node(*id).is_some_and(|n| matches!(n.what, What::Drawing { .. })));
        if self.drag.is_none() {
            if self.over_drawing != drawing
                && let Some(d) = self.over_drawing
            {
                self.tell_drawing(d, Touch::Leave, r);
            }
            self.over_drawing = drawing;
            if let Some(d) = drawing {
                self.tell_drawing(d, Touch::Move { x, y, pressed: false }, r);
            }
        }
        r.used |= t.is_some() || self.pressed.is_some() || self.drag.is_some();
    }

    fn press_with_list_open(&mut self, x: f32, y: f32, r: &mut Response<M>) {
        if let Some(k) = self.item_at(x, y) {
            self.choose(k, r);
        } else if self.list_rect().is_some_and(|(lr, _, _)| inside(&lr, x, y)) {
            r.used = true;
        } else {
            // Anywhere else closes the list, and does nothing more.
            self.open = None;
            r.redraw = true;
            r.used = true;
        }
    }

    fn touch(&mut self, finger: i32, phase: Phase, x: f32, y: f32, r: &mut Response<M>) {
        let now = Instant::now();
        match phase {
            Phase::Down => {
                self.fingers.retain(|f| f.0 != finger);
                self.fingers.push((finger, x, y));
                if self.drag.is_some() || self.pressed.is_some() {
                    return;
                }
                if self.open.is_some() {
                    self.press_with_list_open(x, y, r);
                    return;
                }
                // A finger on a text area scrolls it, or taps the caret there.
                if let Some(id) = self.target(x, y).filter(|id| self.area_doc(*id).is_some()) {
                    self.drag = Some(Drag::AreaTouch { id, finger, start: y, last: y, moved: false });
                    r.used = true;
                    return;
                }
                let grabs = self
                    .target(x, y)
                    .and_then(|id| self.node(id))
                    .map(|n| matches!(n.what, What::Slider { .. } | What::Drawing { .. } | What::Field { .. }));
                match grabs {
                    // These take a finger at once: it drags them, not the page.
                    Some(true) => self.press_at(x, y, With::Finger(finger), r),
                    _ => {
                        if let Some(s) = self.scroller_at(x, y) {
                            if let Some(st) = self.scrolls.get_mut(&self.nodes[s].id) {
                                st.velocity = 0.0;
                            }
                            let along = if self.across(s) { x } else { y };
                            self.drag = Some(Drag::Flick {
                                id: self.nodes[s].id,
                                finger,
                                start: along,
                                last: along,
                                at: now,
                                moved: false,
                                velocity: 0.0,
                            });
                            r.used = true;
                        }
                        if grabs.is_some() {
                            self.press_at(x, y, With::Finger(finger), r);
                        }
                    }
                }
            }
            Phase::Moved => {
                if let Some(f) = self.fingers.iter_mut().find(|f| f.0 == finger) {
                    (f.1, f.2) = (x, y);
                }
                match self.drag {
                    Some(Drag::Flick { id, finger: f, start, last, at, moved, velocity }) if f == finger => {
                        let y = self.index(id).map_or(y, |s| if self.across(s) { x } else { y });
                        let moved = moved || (y - start).abs() > SLOP;
                        let mut v = velocity;
                        if moved {
                            // The press it began as is not a press.
                            if self.pressed.is_some_and(|p| p.1 == With::Finger(finger)) {
                                self.pressed = None;
                            }
                            if let Some(s) = self.index(id) {
                                self.scroll_by(s, last - y);
                            }
                            let dt = now.saturating_duration_since(at).as_secs_f32().max(0.004);
                            v = 0.6 * ((last - y) / dt) + 0.4 * velocity;
                        }
                        self.drag = Some(Drag::Flick {
                            id,
                            finger,
                            start,
                            last: if moved { y } else { last },
                            at: now,
                            moved,
                            velocity: v,
                        });
                        r.redraw = true;
                        r.used = true;
                    }
                    Some(Drag::Slider { id, with: With::Finger(f), .. }) if f == finger => {
                        if let Some(v) = self.index(id).and_then(|i| self.slider_at(i, x)) {
                            self.slider_send(id, v, r);
                        }
                    }
                    Some(Drag::Drawing { id, with: With::Finger(f) }) if f == finger => {
                        self.tell_drawing(id, Touch::Move { x, y, pressed: true }, r)
                    }
                    Some(Drag::AreaTouch { id, finger: f, start, last, moved }) if f == finger => {
                        let moved = moved || (y - start).abs() > SLOP;
                        if moved && let Some(doc) = self.area_doc(id) {
                            doc.borrow_mut().wheel(0.0, last - y);
                        }
                        self.drag =
                            Some(Drag::AreaTouch { id, finger, start, last: if moved { y } else { last }, moved });
                        r.redraw = true;
                        r.used = true;
                    }
                    _ => {
                        r.used = self.pressed.is_some_and(|p| p.1 == With::Finger(finger));
                        r.redraw = r.used;
                    }
                }
            }
            Phase::Up | Phase::Cancelled => {
                self.fingers.retain(|f| f.0 != finger);
                let up = phase == Phase::Up;
                match self.drag {
                    Some(Drag::Flick { id, finger: f, moved, velocity, at, .. }) if f == finger => {
                        self.drag = None;
                        // A flick goes on by itself; a finger that stopped before lifting does not.
                        if up
                            && moved
                            && now.saturating_duration_since(at) < Duration::from_millis(80)
                            && velocity.abs() > 100.0
                        {
                            if let Some(st) = self.scrolls.get_mut(&id) {
                                st.velocity = velocity.clamp(-6000.0, 6000.0);
                            }
                            self.last_tick = Some(now);
                        }
                        r.used = true;
                        r.redraw = true;
                    }
                    Some(Drag::Slider { id, with: With::Finger(f), .. }) if f == finger => {
                        self.drag = None;
                        self.slider_release(id, r);
                    }
                    Some(Drag::Drawing { id, with: With::Finger(f) }) if f == finger => {
                        self.drag = None;
                        self.tell_drawing(id, if up { Touch::Release { x, y } } else { Touch::Leave }, r);
                    }
                    Some(Drag::AreaTouch { id, finger: f, moved, .. }) if f == finger => {
                        self.drag = None;
                        if up
                            && !moved
                            && let Some(doc) = self.area_doc(id)
                        {
                            self.focus = Some(id);
                            self.ring = false;
                            doc.borrow_mut().press(x, y, 1, false);
                            self.caret_moved();
                            self.area_changed(id, r);
                        }
                        r.used = true;
                        r.redraw = true;
                    }
                    _ => {}
                }
                if let Some((id, With::Finger(f))) = self.pressed
                    && f == finger
                {
                    self.pressed = None;
                    if up && self.target(x, y) == Some(id) {
                        self.activate(id, r);
                    }
                    r.redraw = true;
                    r.used = true;
                }
            }
        }
    }

    /// The keyboard to the next control (or the one before): Tab's, and
    /// Ctrl+Tab's out of a text area, where Tab is the text's own.
    pub(crate) fn focus_step(&mut self, back: bool, r: &mut Response<M>) {
        let list = self.focusables();
        if !list.is_empty() {
            let at = self.focus.and_then(|f| list.iter().position(|i| *i == f));
            let next = match (at, back) {
                (None, false) => 0,
                (None, true) => list.len() - 1,
                (Some(i), false) => (i + 1) % list.len(),
                (Some(i), true) => (i + list.len() - 1) % list.len(),
            };
            self.focus = Some(list[next]);
            self.ring = true;
            if let Some(i) = self.index(list[next]) {
                self.reveal(i);
            }
            if let Some(f) = self.fields.get_mut(&list[next]) {
                // A field reached with Tab has all its text chosen.
                f.anchor = 0;
                f.caret = f.text.len();
            }
            self.caret_moved();
            r.redraw = true;
            r.used = true;
        }
    }

    /// Enter in a dialog with no control using it: the press of the button
    /// that takes Enter ([`crate::Element::takes_enter`]), if there is one.
    pub(crate) fn press_enter(&mut self) -> Option<Response<M>> {
        let id = self
            .nodes
            .iter()
            .find(|n| n.takes_enter && matches!(n.what, What::Button { on_press: Some(_), .. }))
            .map(|n| n.id)?;
        let mut r = Response::default();
        self.activate(id, &mut r);
        r.used = true;
        Some(r)
    }

    /// Whether a text area has the keyboard (Tab is its own there).
    pub(crate) fn in_text_area(&self) -> bool {
        self.focus.and_then(|f| self.node(f)).is_some_and(|n| matches!(n.what, What::Area { .. }))
    }

    fn key(&mut self, key: u32, text: Option<&str>, repeat: bool, m: Modifiers, r: &mut Response<M>) {
        // Shift+Tab comes as a symbol of its own: Tab with Shift, to every control.
        let (key, m) = if key == sym::BACK_TAB { (sym::TAB, Modifiers { shift: true, ..m }) } else { (key, m) };
        // The keypad's arrows, Home, End, Page keys and Delete are the main block's.
        let key = sym::keypad_twin(key);
        let plain = !m.ctrl && !m.alt && !m.logo;
        let press = (key == sym::RETURN || key == sym::KP_ENTER || key == ' ' as u32) && plain && !m.shift && !repeat;
        // An open list has the keys.
        if let Some(o) = self.open {
            let n = match self.node(o.id).map(|n| &n.what) {
                Some(What::Choice { options, .. }) => options.len(),
                _ => 0,
            };
            match key {
                sym::UP | sym::DOWN | sym::HOME | sym::END | sym::PAGE_UP | sym::PAGE_DOWN if n > 0 => {
                    let cur = o.hl.map_or(-1, |h| h as isize);
                    let to = match key {
                        sym::UP => cur - 1,
                        sym::DOWN => cur + 1,
                        sym::PAGE_UP => cur - 8,
                        sym::PAGE_DOWN => cur + 8,
                        sym::HOME => 0,
                        _ => n as isize - 1,
                    };
                    if let Some(op) = self.open.as_mut() {
                        op.hl = Some(to.clamp(0, n as isize - 1) as usize);
                    }
                    self.reveal_open();
                }
                _ if press => match o.hl {
                    Some(k) => self.choose(k, r),
                    None => self.open = None,
                },
                sym::ESCAPE | sym::TAB => self.open = None,
                _ => {}
            }
            r.redraw = true;
            r.used = true;
            return;
        }
        // A focused text area next: every key it uses, Tab too.
        if let Some(id) = self.focus
            && let Some(doc) = self.area_doc(id)
        {
            let e = doc.borrow_mut().key(key, text, m);
            if e.used {
                self.area_effect(id, e, r);
                return;
            }
        }
        // The focused field next: everything but Tab.
        if let Some(id) = self.focus
            && key != sym::TAB
            && self.node(id).is_some_and(|n| matches!(n.what, What::Field { .. }))
            && self.field_key(id, key, text, m, r)
        {
            return;
        }
        if key == sym::TAB && plain {
            self.focus_step(m.shift, r);
            return;
        }
        let focused = self.focus.and_then(|id| self.index(id));
        if let Some(i) = focused {
            let id = self.nodes[i].id;
            if self.nodes[i].menu_on_hold
                && self.nodes[i].on_menu.is_some()
                && (key == sym::DOWN || key == sym::MENU)
                && plain
                && !repeat
            {
                self.send_menu(i, r);
                return;
            }
            match &self.nodes[i].what {
                What::Button { .. } | What::Switch { .. } if press => {
                    self.pressed = Some((id, With::Key));
                    self.activate(id, r);
                    r.used = true;
                    return;
                }
                // Up opens the list as Down does.
                What::Choice { .. } if press || (key == sym::DOWN || key == sym::UP) && plain => {
                    self.activate(id, r);
                    r.used = true;
                    return;
                }
                What::Slider { min, max, marks, stops: true, value, .. } if plain && !marks.is_empty() => {
                    let (min, max, value) = (*min, *max, *value);
                    let to = match key {
                        sym::LEFT | sym::DOWN => Some(slider_stop_from(marks, value, -1)),
                        sym::RIGHT | sym::UP => Some(slider_stop_from(marks, value, 1)),
                        sym::PAGE_DOWN => Some(slider_stop_from(marks, value, -3)),
                        sym::PAGE_UP => Some(slider_stop_from(marks, value, 3)),
                        sym::HOME => marks.first().copied(),
                        sym::END => marks.last().copied(),
                        _ => None,
                    };
                    if let Some(v) = to {
                        self.slider_send(id, v.clamp(min, max), r);
                        self.slider_release(id, r);
                        return;
                    }
                }
                What::Slider { min, max, step, value, .. } if plain => {
                    let (min, max, value) = (*min, *max, *value);
                    let unit = if *step > 0.0 { *step } else { (max - min) / 100.0 };
                    let to = match key {
                        sym::LEFT | sym::DOWN => Some(value - unit),
                        sym::RIGHT | sym::UP => Some(value + unit),
                        sym::PAGE_DOWN => Some(value - unit * 10.0),
                        sym::PAGE_UP => Some(value + unit * 10.0),
                        sym::HOME => Some(min),
                        sym::END => Some(max),
                        _ => None,
                    };
                    if let Some(v) = to {
                        self.slider_send(id, v.clamp(min, max), r);
                        self.slider_release(id, r);
                        return;
                    }
                }
                _ => {}
            }
        }
        // Page keys move the page the focus is on, or the first that scrolls.
        // Home and End only the one the focus is on: unfocused, they are the
        // program's (a viewer's first and last picture, past a strip that scrolls).
        if matches!(key, sym::PAGE_UP | sym::PAGE_DOWN | sym::HOME | sym::END) && plain {
            let ends = matches!(key, sym::HOME | sym::END);
            let s = focused.and_then(|i| self.scroller_of(i)).or_else(|| {
                (0..self.nodes.len()).find(|&i| !ends && matches!(self.nodes[i].what, What::Scroll { .. }))
            });
            if let Some(s) = s {
                let page = (extent(&self.nodes[s].rect, self.across(s)) - 40.0).max(20.0);
                let dy = match key {
                    sym::PAGE_UP => -page,
                    sym::PAGE_DOWN => page,
                    sym::HOME => -1e9,
                    _ => 1e9,
                };
                r.redraw = self.scroll_by(s, dy);
                r.used = true;
            }
            return;
        }
        if key == sym::ESCAPE && self.ring {
            self.ring = false;
            r.redraw = true;
        }
    }

    /// Is `id` held down, with what holds it still on it?
    fn held(&self, id: Id, rect: &Rect) -> bool {
        match self.pressed {
            Some((p, With::Pointer)) if p == id => self.hover == Some(id),
            Some((p, With::Finger(f))) if p == id => self.fingers.iter().any(|g| g.0 == f && inside(rect, g.1, g.2)),
            Some((p, With::Key)) => p == id,
            _ => false,
        }
    }

    /// Draws the widgets into `scene`.
    pub fn draw(&mut self, scene: &mut Scene, fonts: &mut Fonts, theme: &Theme) {
        let now = Instant::now();
        self.caret_at.set(None);
        self.spell = theme.spell;
        let face = |fonts: &mut Fonts, weight: u16| crate::face_for(fonts, &theme.font, &theme.mono, weight);
        let mut ink: Vec<Color> = Vec::with_capacity(self.nodes.len());
        // The node whose colors each is drawn in, itself or one around it;
        // none: the window's.
        let mut colors: Vec<Option<usize>> = Vec::with_capacity(self.nodes.len());
        let hidden = self.hidden();
        // The scrolling places being drawn into, the innermost last.
        // What is open, innermost last: a clip (its node), or a node's fade
        // and blur (where its drawing began). Closed in that order, so a
        // blurred group never holds half of a clip.
        let mut open: Vec<usize> = Vec::new();
        let mut effects: Vec<Effect> = Vec::new();
        let mut field_stops: Vec<(Id, Vec<(usize, f32)>, f32)> = Vec::new();
        let ancestor = |nodes: &[Node<M>], a: usize, mut i: usize| {
            while let Some(p) = nodes[i].parent {
                if p == a {
                    return true;
                }
                i = p;
            }
            false
        };
        let ring = |scene: &mut Scene, r: Rect, radius: f32| {
            let g = 2.0;
            scene.stroke(Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g), radius + g, 2.0, theme.accent);
        };
        let white = Color::rgb(255, 255, 255);
        for i in 0..self.nodes.len() {
            // Close what is open around nodes this one is not inside, the
            // innermost first, clips and effects in the order they opened.
            loop {
                let clip = open.last().copied().filter(|&t| !ancestor(&self.nodes, t, i));
                let effect = effects.last().filter(|e| !ancestor(&self.nodes, e.node, i)).map(|e| e.node);
                match (clip, effect) {
                    // The one opened later closes first: a node's clip is opened after its effect.
                    (Some(c), Some(e)) if c >= e => {
                        open.pop();
                        scene.pop_clip();
                        self.draw_bar(scene, c, theme);
                    }
                    (Some(_), Some(_)) | (None, Some(_)) => close_effect(scene, effects.pop()),
                    (Some(c), None) => {
                        open.pop();
                        scene.pop_clip();
                        self.draw_bar(scene, c, theme);
                    }
                    (None, None) => break,
                }
            }
            let n = &self.nodes[i];
            if n.fade < 1.0 || n.blur > 0.0 {
                let r = self.shown(i);
                if n.blur > 0.0 {
                    scene.push_blur(r, n.blur);
                }
                effects.push(Effect { node: i, from: scene.commands.len(), fade: n.fade, blur: n.blur > 0.0 });
            }
            let n = &self.nodes[i];
            let own = if n.theme.is_some() { Some(i) } else { n.parent.and_then(|p| colors[p]) };
            colors.push(own);
            let theme = own.and_then(|k| self.nodes[k].theme.as_deref()).unwrap_or(theme);
            let edge_c = if theme.high_contrast { theme.text } else { theme.line };
            let inherited = n.parent.filter(|_| n.theme.is_none()).map_or(theme.text, |p| ink[p]);
            let mut mine = inherited;
            let r = self.shown(i);
            let seen = !hidden[i] && {
                let v = meet(r, self.clip_of(i));
                v.w > 0.0 && v.h > 0.0
            };
            let ringed = self.ring && self.focus == Some(n.id);
            match &n.what {
                What::Space | What::Group => {}
                What::Scroll { .. } => {
                    scene.push_clip(r, 0.0);
                    open.push(i);
                }
                // A panel that clips: its clip even when it cannot be seen (a
                // bar growing from nothing must not draw its child whole).
                What::Panel { fill, edge, radius, clip: true } => {
                    if seen {
                        if let Some(f) = fill {
                            scene.fill_rounded(r, *radius, *f);
                        }
                        if let Some((c, w)) = edge {
                            scene.stroke(r, *radius, *w, *c);
                        }
                    }
                    scene.push_clip(r, *radius);
                    open.push(i);
                }
                // Out of sight in a scrolling place: not drawn.
                _ if !seen => {}
                What::Rule { color } => {
                    scene.fill(r, color.unwrap_or(theme.line));
                }
                What::Rich { lines, spans, size, ascent, step, .. } => {
                    let hot = self.link_over.filter(|(id, _)| *id == n.id).map(|(_, k)| k);
                    let code_ground = Color { a: if theme.dark { 40 } else { 22 }, ..theme.text };
                    for l in lines {
                        for p in &l.pieces {
                            let s = &spans[p.span];
                            let x = r.x + p.x;
                            let base = r.y + l.baseline;
                            if s.boxed {
                                let pad = 3.0;
                                let g =
                                    Rect::new(x - pad, base - ascent - 1.0, p.w + 2.0 * pad, step.min(ascent * 1.45));
                                scene.fill_rounded(g, 4.0, code_ground);
                            }
                            let col = s.color.unwrap_or(if let Some(k) = s.syntax {
                                crate::textarea::syntax_color(k, vergence_look::syntax_palette(theme.dark), inherited)
                            } else if s.link.is_some() {
                                theme.accent
                            } else if s.dim {
                                theme.dim
                            } else {
                                inherited
                            });
                            // Rich text is prose: the font's own digits (Span::face marks it).
                            if let Some(f) = face(fonts, s.face()) {
                                text_proportional(scene, fonts, f, *size, col, Point::new(x, base), &p.text);
                            }
                            let thin = (*size / 14.0).max(1.0);
                            if let Some(k) = s.link {
                                // Underlined: faint at rest, full under the pointer.
                                let c = if hot == Some(k) { col } else { Color { a: col.a / 3, ..col } };
                                scene.fill(Rect::new(x, base + 2.0, p.w, thin), c);
                            }
                            if s.strike {
                                scene.fill(Rect::new(x, base - (ascent * 0.32).round(), p.w, thin), col);
                            }
                        }
                    }
                }
                What::Label { lines, size, weight, color, dim, .. } => {
                    let col = color.unwrap_or(if *dim { theme.dim } else { inherited });
                    if let Some(f) = face(fonts, *weight) {
                        let put = if *weight & crate::element::PROSE != 0 { text_proportional } else { text };
                        for l in lines {
                            put(scene, fonts, f, *size, col, Point::new(r.x + l.x, r.y + l.baseline), &l.text);
                        }
                    }
                }
                What::Panel { fill, edge, radius, .. } => {
                    if let Some(f) = fill {
                        scene.fill_rounded(r, *radius, *f);
                    }
                    if let Some((c, w)) = edge {
                        scene.stroke(r, *radius, *w, *c);
                    }
                }
                What::Button { on_press, look, .. } => {
                    let on = on_press.is_some();
                    let hot = on && self.hover == Some(n.id);
                    let down = on && self.held(n.id, &r);
                    let tint = |base: Option<Color>| -> Option<Color> {
                        let h = theme.hover;
                        let t = if down { Color { a: h.a.saturating_mul(2), ..h } } else { h };
                        match (hot || down, base) {
                            (false, b) => b,
                            (true, Some(b)) => Some(over(b, t)),
                            (true, None) => Some(t),
                        }
                    };
                    let radius = vergence_look::RADIUS;
                    let (fill, edge, rad, i_c) = match *look {
                        ButtonLook::Normal => (tint(Some(theme.page)), Some((edge_c, 1.0)), radius, theme.text),
                        ButtonLook::Plain => (tint(None), None, radius, inherited),
                        ButtonLook::Clear => (None, None, 0.0, inherited),
                        ButtonLook::Accent => (tint(Some(theme.accent)), Some((theme.accent, 1.0)), radius, white),
                        ButtonLook::Chosen => (Some(theme.accent), None, radius, white),
                        ButtonLook::Selected => (tint(Some(alpha(theme.accent, 34))), None, 0.0, inherited),
                        ButtonLook::Custom { fill, edge, radius } => (tint(fill), edge, radius, inherited),
                        // The box is the control; the words beside it take no ground.
                        ButtonLook::Check(_) | ButtonLook::Radio(_) => (None, None, radius, inherited),
                    };
                    // One that cannot be pressed is faded, its own color kept.
                    let fade = |c: Color| if on { c } else { Color { a: c.a / 2, ..c } };
                    if let Some(f) = fill {
                        scene.fill_rounded(r, rad, fade(f));
                    }
                    if let Some((c, w)) = edge {
                        scene.stroke(r, rad, w, fade(c));
                    }
                    if let ButtonLook::Check(ticked) | ButtonLook::Radio(ticked) = *look {
                        check_box(scene, &r, *look, ticked, on, hot || down, theme);
                    }
                    if *look == ButtonLook::Selected {
                        scene.fill(Rect::new(r.x, r.y, 3.0, r.h), fade(theme.accent));
                    }
                    let strong = matches!(look, ButtonLook::Accent | ButtonLook::Chosen);
                    mine = if on {
                        i_c
                    } else if strong {
                        alpha(i_c, 170)
                    } else {
                        theme.dim
                    };
                    if ringed {
                        ring(scene, r, rad);
                    }
                }
                What::Switch { on, on_toggle } => {
                    let usable = on_toggle.is_some();
                    let t = match self.switches.get(&n.id).and_then(|s| s.changed) {
                        Some(at) if !self.steady => {
                            (now.saturating_duration_since(at).as_secs_f32() / SLIDE.as_secs_f32()).min(1.0)
                        }
                        _ => 1.0,
                    };
                    let pos = if *on { t } else { 1.0 - t };
                    let off_c = if theme.high_contrast { theme.dim } else { over(theme.line, alpha(theme.text, 40)) };
                    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * pos).round() as u8;
                    let mut track =
                        Color::rgb(l(off_c.r, theme.accent.r), l(off_c.g, theme.accent.g), l(off_c.b, theme.accent.b));
                    if !usable {
                        track = alpha(track, 110);
                    }
                    scene.fill_rounded(r, r.h / 2.0, track);
                    let d = r.h - 4.0;
                    let kx = r.x + 2.0 + (r.w - 4.0 - d) * pos;
                    scene.fill_rounded(
                        Rect::new(kx, r.y + 2.0, d, d),
                        d / 2.0,
                        if usable { white } else { alpha(white, 160) },
                    );
                    if usable && self.hover == Some(n.id) {
                        scene.fill_rounded(r, r.h / 2.0, theme.hover);
                    }
                    if ringed {
                        ring(scene, r, r.h / 2.0);
                    }
                }
                What::Slider { min, max, value, marks, colors, on_change, .. } => {
                    let usable = on_change.is_some();
                    let v = match self.drag {
                        Some(Drag::Slider { id, value, .. }) if id == n.id => value,
                        _ => *value,
                    };
                    let (x0, w) = slider_track(&r);
                    let f = ((v - min) / (max - min)).clamp(0.0, 1.0);
                    let cy = r.y + (r.h / 2.0).round() - if marks.is_empty() { 0.0 } else { 2.0 };
                    // The program's own colors yield to high contrast.
                    let own = colors.filter(|_| !theme.high_contrast);
                    let line = match own {
                        Some(c) => c.track,
                        None if theme.high_contrast => theme.dim,
                        None => over(theme.line, alpha(theme.text, 30)),
                    };
                    scene.fill_rounded(Rect::new(x0, cy - 2.0, w, 4.0), 2.0, line);
                    let filled = match own {
                        Some(c) if usable => c.filled,
                        _ if usable => theme.accent,
                        _ => theme.dim,
                    };
                    scene.fill_rounded(Rect::new(x0, cy - 2.0, w * f, 4.0), 2.0, filled);
                    for m in marks {
                        let mf = ((m - min) / (max - min)).clamp(0.0, 1.0);
                        scene.fill(Rect::new((x0 + w * mf - 0.5).round(), cy + 5.0, 1.0, 5.0), theme.dim);
                    }
                    let thumb = Rect::new(x0 + w * f - THUMB / 2.0, cy - THUMB / 2.0, THUMB, THUMB);
                    let held = matches!(self.drag, Some(Drag::Slider { id, .. }) if id == n.id);
                    let mut tc = own.map_or(white, |c| c.thumb);
                    if held || self.hover == Some(n.id) {
                        let shade = if own.is_some() { alpha(white, 30) } else { alpha(Color::rgb(0, 0, 0), 25) };
                        tc = over(tc, shade);
                    }
                    scene.fill_rounded(thumb, THUMB / 2.0, tc);
                    let edge = match own {
                        Some(c) => c.edge,
                        None if theme.high_contrast => theme.text,
                        None => alpha(Color::rgb(0, 0, 0), 60),
                    };
                    scene.stroke(thumb, THUMB / 2.0, 1.0, edge);
                    if ringed {
                        ring(scene, thumb, THUMB / 2.0);
                    }
                }
                What::Field { placeholder, secret, seen, on_input, size, baseline, bare, search, .. } => {
                    let focused = self.focus == Some(n.id);
                    let usable = on_input.is_some();
                    // A place to type, as it reads at a glance: roomy, a little
                    // rounder than a button, and set into the surface (a shade
                    // darker than what it sits on). A bare one is framed by its
                    // program.
                    let radius = FIELD_RADIUS;
                    if !*bare {
                        scene.fill_rounded(r, radius, if usable { theme.page } else { theme.card });
                        if usable {
                            let well = if theme.dark { Color::rgba(0, 0, 0, 70) } else { alpha(theme.text, 10) };
                            scene.fill_rounded(r, radius, well);
                        }
                        if focused {
                            scene.stroke(r, radius, 2.0, theme.accent);
                        } else {
                            scene.stroke(r, radius, 1.0, edge_c);
                        }
                    }
                    // A search field's glass, before its text.
                    let glass = if *search { SEARCH_GLASS } else { 0.0 };
                    if *search {
                        let ink = if focused { theme.text } else { theme.dim };
                        let (cx, cy, rad) = (r.x + FIELD_PAD_H + 5.5, r.y + r.h / 2.0 - 1.0, 5.0);
                        scene.stroke(Rect::new(cx - rad, cy - rad, 2.0 * rad, 2.0 * rad), rad, 1.6, ink);
                        scene.line(Point::new(cx + 3.6, cy + 3.6), Point::new(cx + 8.0, cy + 8.0), 1.8, ink);
                    }
                    let inner = Rect::new(
                        r.x + FIELD_PAD_H + glass,
                        r.y + 1.0,
                        (r.w - 2.0 * FIELD_PAD_H - glass).max(0.0),
                        (r.h - 2.0).max(0.0),
                    );
                    if let Some(f) = face(fonts, 400) {
                        let state = self.fields.get(&n.id);
                        let now_text = state.map_or("", |s| s.text.as_str());
                        let shown_text: String = if *secret && !*seen {
                            "\u{2022}".repeat(now_text.chars().count())
                        } else {
                            now_text.to_string()
                        };
                        // Where each character boundary falls: a glyph for each character.
                        let (runs, total) = fonts.layout(f, *size, &shown_text);
                        let xs: Vec<f32> = runs.iter().flat_map(|run| run.glyphs.iter().map(|g| g.x)).collect();
                        let mut stops: Vec<(usize, f32)> = now_text
                            .char_indices()
                            .filter(|(_, c)| !c.is_control())
                            .map(|(b, _)| b)
                            .zip(xs.iter().copied())
                            .collect();
                        stops.push((now_text.len(), total));
                        let (caret, anchor) = state.map_or((0, 0), |s| (s.caret, s.anchor));
                        let at = |b: usize| stops.iter().find(|s| s.0 == b).map_or(total, |s| s.1);
                        let mut shift = state.map_or(0.0, |s| s.shift);
                        let cx = at(caret);
                        if cx - shift > inner.w - 2.0 {
                            shift = cx - inner.w + 2.0;
                        }
                        if cx < shift {
                            shift = cx;
                        }
                        shift = shift.clamp(0.0, (total - inner.w + 2.0).max(0.0));
                        if focused {
                            self.caret_at.set(Some(Rect::new(
                                (inner.x + cx - shift).clamp(inner.x, inner.x + inner.w),
                                r.y + 4.0,
                                1.5,
                                (r.h - 8.0).max(1.0),
                            )));
                        }
                        scene.push_clip(inner, 0.0);
                        if focused && caret != anchor {
                            let (a, b) = (at(caret.min(anchor)), at(caret.max(anchor)));
                            let sel = if self.keyboard { alpha(theme.accent, 90) } else { alpha(theme.dim, 70) };
                            scene.fill(Rect::new(inner.x + a - shift, r.y + 4.0, b - a, r.h - 8.0), sel);
                        }
                        if now_text.is_empty() {
                            text(scene, fonts, f, *size, theme.dim, Point::new(inner.x, r.y + baseline), placeholder);
                        } else {
                            text(
                                scene,
                                fonts,
                                f,
                                *size,
                                if usable { theme.text } else { theme.dim },
                                Point::new(inner.x - shift, r.y + baseline),
                                &shown_text,
                            );
                        }
                        // Words spelled wrong, a red wave under each (not the one being typed).
                        // Never in a search: names and parts of words are what is looked for.
                        if theme.spell
                            && !*secret
                            && !*search
                            && usable
                            && let Some(sp) = vergence_spell::speller()
                        {
                            let wave = if theme.dark { Color::rgb(255, 99, 92) } else { Color::rgb(214, 40, 40) };
                            let wy = (r.y + baseline + 3.0).min(r.y + r.h - 3.0);
                            for (wa, wb) in vergence_spell::words_to_check(now_text) {
                                let typing = focused && caret == anchor && caret == wb;
                                if typing || sp.check(&now_text[wa..wb]) {
                                    continue;
                                }
                                let (x1, x2) = (inner.x + at(wa) - shift, inner.x + at(wb) - shift);
                                let mut x = x1;
                                let mut up = true;
                                while x < x2 {
                                    let nx = (x + 2.0).min(x2);
                                    let (a, b) = if up { (wy + 1.0, wy - 1.0) } else { (wy - 1.0, wy + 1.0) };
                                    scene.line(Point::new(x, a), Point::new(nx, b), 1.0, wave);
                                    x = nx;
                                    up = !up;
                                }
                            }
                        }
                        if focused && caret == anchor && self.caret_on() {
                            scene.fill(
                                Rect::new((inner.x + cx - shift).round() - 0.5, r.y + 4.0, 1.5, r.h - 8.0),
                                if self.keyboard { theme.text } else { theme.dim },
                            );
                        }
                        scene.pop_clip();
                        field_stops.push((n.id, stops, shift));
                    }
                }
                What::Choice { options, selected, placeholder, on_select, size, baseline, .. } => {
                    let usable = on_select.is_some();
                    let hot = usable && (self.hover == Some(n.id) || self.open.is_some_and(|o| o.id == n.id));
                    let radius = vergence_look::RADIUS;
                    let fill = if hot { over(theme.page, theme.hover) } else { theme.page };
                    scene.fill_rounded(r, radius, fill);
                    scene.stroke(r, radius, 1.0, edge_c);
                    let col = if usable { theme.text } else { theme.dim };
                    let inner = Rect::new(r.x + FIELD_PAD_H, r.y, (r.w - 2.0 * FIELD_PAD_H - CHEVRON).max(0.0), r.h);
                    if let Some(f) = face(fonts, 400) {
                        let (shown_text, c) = match *selected {
                            Some(k) => (options[k].as_str(), col),
                            None => (placeholder.as_str(), theme.dim),
                        };
                        scene.push_clip(inner, 0.0);
                        text(scene, fonts, f, *size, c, Point::new(inner.x, r.y + baseline), shown_text);
                        scene.pop_clip();
                    }
                    // The arrow: a small V.
                    let (ax, ay) = (r.x + r.w - FIELD_PAD_H - 5.0, r.y + r.h / 2.0);
                    scene.line(Point::new(ax - 4.0, ay - 2.0), Point::new(ax, ay + 2.0), 1.5, theme.dim);
                    scene.line(Point::new(ax, ay + 2.0), Point::new(ax + 4.0, ay - 2.0), 1.5, theme.dim);
                    if ringed {
                        ring(scene, r, radius);
                    }
                }
                What::Picture { image, fit, radius, opacity } => {
                    let (iw, ih) = (image.width.max(1) as f32, image.height.max(1) as f32);
                    let dest = match fit {
                        Fit::Stretch => r,
                        Fit::Contain | Fit::Cover => {
                            let k =
                                if *fit == Fit::Contain { (r.w / iw).min(r.h / ih) } else { (r.w / iw).max(r.h / ih) };
                            let (w, h) = (iw * k, ih * k);
                            Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h)
                        }
                    };
                    let id = scene.image(image.clone());
                    scene.push_clip(r, *radius);
                    scene.draw_image(id, dest, *opacity);
                    scene.pop_clip();
                }
                What::Drawing { draw, .. } => {
                    scene.push_clip(r, 0.0);
                    draw(scene, fonts, r, theme);
                    scene.pop_clip();
                }
                What::Web { view } => {
                    // The page is vergence-web's, in front of the window's
                    // picture; under it, why there is none when there is none.
                    let why = if !self.server_menus {
                        Some("Web pages show in a Vergence session.".to_string())
                    } else {
                        view.failed()
                    };
                    if let (Some(why), Some(f)) = (why, face(fonts, 400)) {
                        scene.push_clip(r, 0.0);
                        let size = theme.text_size;
                        text(scene, fonts, f, size, theme.dim, Point::new(r.x + 16.0, r.y + 16.0 + size), &why);
                        scene.pop_clip();
                    }
                }
                What::Region { .. } => {
                    // Its pictures are another program's, in front of the
                    // window's; on another road there is nobody to show them.
                    if !self.server_menus
                        && let Some(f) = face(fonts, 400)
                    {
                        scene.push_clip(r, 0.0);
                        let size = theme.text_size;
                        let why = "This shows in a Vergence session.";
                        text(scene, fonts, f, size, theme.dim, Point::new(r.x + 16.0, r.y + 16.0 + size), why);
                        scene.pop_clip();
                    }
                }
                What::Area { doc, .. } => {
                    let focused = self.focus == Some(n.id);
                    // The part of it under the window's bar (look milestone 1).
                    let inset = (self.under_bar - r.y).max(0.0);
                    doc.borrow_mut().draw(scene, fonts, r, inset, theme, focused, self.caret_on(), self.keyboard);
                    if focused {
                        self.caret_at.set(doc.borrow().caret_drawn);
                    }
                    if ringed {
                        ring(scene, r, 0.0);
                    }
                }
            }
            ink.push(mine);
        }
        loop {
            match (open.last().copied(), effects.last().map(|e| e.node)) {
                (Some(c), Some(e)) if c >= e => {
                    open.pop();
                    scene.pop_clip();
                    self.draw_bar(scene, c, theme);
                }
                (_, Some(_)) => close_effect(scene, effects.pop()),
                (Some(c), None) => {
                    open.pop();
                    scene.pop_clip();
                    self.draw_bar(scene, c, theme);
                }
                (None, None) => break,
            }
        }
        for (id, stops, shift) in field_stops {
            if let Some(f) = self.fields.get_mut(&id) {
                f.stops = stops;
                f.shift = shift;
            }
        }
        self.draw_drop_line(scene, theme);
        self.draw_list(scene, fonts, theme);
        self.draw_field_menu(scene, fonts, theme);
        self.draw_tip(scene, fonts, theme);
    }

    /// A field's right-click menu, in front of everything.
    fn draw_field_menu(&self, scene: &mut Scene, fonts: &mut Fonts, theme: &Theme) {
        let Some(m) = &self.field_menu else { return };
        let r = m.rect;
        let look = menu_ground(scene, r, theme);
        let Some(face) = fonts.face(&theme.font, 400, false).or_else(|| fonts.face("sans-serif", 400, false)) else {
            return;
        };
        let size = theme.text_size;
        let ascent = fonts.metrics(face, size).ascent;
        let pad = vergence_look::MENU_PAD;
        for (k, (label, act)) in m.items.iter().enumerate() {
            let row = Rect::new(r.x + pad, r.y + pad + k as f32 * m.row, r.w - 2.0 * pad, m.row);
            let hl = k == m.hl && *act != FieldAct::Nothing;
            if hl {
                scene.fill_rounded(row, vergence_look::MENU_ROW_RADIUS, look.hover);
            }
            let col = if *act == FieldAct::Nothing { look.ink_off } else { look.ink };
            text(
                scene,
                fonts,
                face,
                size,
                col,
                Point::new(row.x + 8.0, (row.y + (m.row - size * 1.2) / 2.0 + ascent).round()),
                label,
            );
        }
    }

    fn draw_bar(&self, scene: &mut Scene, i: usize, theme: &Theme) {
        if let Some((s, r)) = self.box_rect()
            && s == i
        {
            draw_box(scene, meet(r, self.shown(s)), theme);
        }
        if let Some((bar, state)) = self.bar(i) {
            bar.draw(scene, theme.text, state);
        }
    }

    /// The open choice's list, in front of everything.
    fn draw_list(&self, scene: &mut Scene, fonts: &mut Fonts, theme: &Theme) {
        let Some(o) = self.open else { return };
        let Some((r, item, _)) = self.list_rect() else { return };
        let Some(Node { what: What::Choice { options, selected, size, step, .. }, .. }) = self.node(o.id) else {
            return;
        };
        let look = menu_ground(scene, r, theme);
        let face: Option<FaceId> = fonts.face(&theme.font, 400, false).or_else(|| fonts.face("sans-serif", 400, false));
        let bold: Option<FaceId> = fonts.face(&theme.font, 600, false).or(face);
        let ascent = face.map_or(size * 0.8, |f| fonts.metrics(f, *size).ascent);
        let pad = vergence_look::MENU_PAD;
        let inner = Rect::new(r.x + pad, r.y + pad, r.w - 2.0 * pad, r.h - 2.0 * pad);
        scene.push_clip(inner, 0.0);
        for (k, opt) in options.iter().enumerate() {
            let y = inner.y + k as f32 * item - o.offset;
            if y + item < inner.y || y > inner.y + inner.h {
                continue;
            }
            let row = Rect::new(inner.x, y, inner.w, item);
            let hl = o.hl == Some(k);
            if hl {
                scene.fill_rounded(row, vergence_look::MENU_ROW_RADIUS, look.hover);
            }
            let col = look.ink;
            // The chosen one in semibold.
            if let Some(f) = if *selected == Some(k) { bold } else { face } {
                text(
                    scene,
                    fonts,
                    f,
                    *size,
                    col,
                    Point::new(row.x + FIELD_PAD_H, (y + (item - step) / 2.0 + ascent).round()),
                    opt,
                );
            }
        }
        scene.pop_clip();
    }

    /// Where the focused field's or text area's caret was drawn last
    /// (window points), if one was.
    pub fn caret(&self) -> Option<Rect> {
        self.caret_at.get()
    }

    /// Every widget's meaning, in reading order.
    pub fn meaning(&self) -> Vec<Meaning> {
        let mut out = Vec::new();
        // For each node: its place in `out` if it has a meaning, and
        // whether it is inside a button (whose text is the button's name).
        let mut slot: Vec<Option<usize>> = Vec::with_capacity(self.nodes.len());
        let mut in_button: Vec<bool> = Vec::with_capacity(self.nodes.len());
        for (i, n) in self.nodes.iter().enumerate() {
            let parent_in_button =
                n.parent.is_some_and(|p| in_button[p] || matches!(self.nodes[p].what, What::Button { .. }));
            let (depth, parent) = {
                let (mut d, mut first) = (0, None);
                let mut p = n.parent;
                while let Some(q) = p {
                    if slot[q].is_some() {
                        d += 1;
                        first.get_or_insert(self.nodes[q].id);
                    }
                    p = self.nodes[q].parent;
                }
                (d, first.unwrap_or(0))
            };
            let id = n.id;
            let mut states = Vec::new();
            if self.focus == Some(n.id) {
                states.push("focused");
            }
            let named = |fallback: String| n.name.clone().unwrap_or(fallback);
            let bounds = self.shown(i);
            let items = match &n.what {
                What::Choice { options, .. } => options.clone(),
                What::Rich { spans, on_link: Some(_), .. } => link_names(spans).into_iter().map(|(_, n)| n).collect(),
                _ => Vec::new(),
            };
            let mk = |role, name, value: Option<String>, states| {
                Some(Meaning {
                    id,
                    parent,
                    role,
                    name,
                    value,
                    states,
                    bounds,
                    depth,
                    items: items.clone(),
                    scroll: None,
                })
            };
            let off = |usable: bool, states: &mut Vec<&'static str>| {
                if !usable {
                    states.insert(0, "off");
                }
            };
            let m = match &n.what {
                What::Label { lines, untold, .. } if !parent_in_button => {
                    let text = if *untold {
                        states.insert(0, "secret");
                        String::new()
                    } else {
                        lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ")
                    };
                    mk("label", named(text), None, states)
                }
                What::Button { on_press, look, .. } => {
                    off(on_press.is_some(), &mut states);
                    // The chosen one of several (a page, a side).
                    if matches!(*look, ButtonLook::Chosen | ButtonLook::Selected) {
                        states.push("selected");
                    }
                    match *look {
                        ButtonLook::Check(t) => {
                            mk("checkbox", named(self.text_under(i)), Some(if t { "on" } else { "off" }.into()), states)
                        }
                        ButtonLook::Radio(t) => {
                            if t {
                                states.push("selected");
                            }
                            mk("radio", named(self.text_under(i)), Some(if t { "on" } else { "off" }.into()), states)
                        }
                        // Its value, where it has one (a shield's count).
                        _ => mk("button", named(self.text_under(i)), n.value.clone(), states),
                    }
                }
                What::Rule { .. } => mk("separator", String::new(), None, states),
                What::Switch { on, on_toggle } => {
                    off(on_toggle.is_some(), &mut states);
                    mk("switch", named(String::new()), Some(if *on { "on" } else { "off" }.into()), states)
                }
                What::Slider { value, on_change, .. } => {
                    off(on_change.is_some(), &mut states);
                    mk("slider", named(String::new()), Some(format!("{value}")), states)
                }
                What::Field { value, secret, on_input, .. } => {
                    off(on_input.is_some(), &mut states);
                    if *secret {
                        // Contract 3: a secret's text never leaves the program.
                        states.insert(0, "secret");
                    }
                    mk("text field", named(String::new()), (!*secret).then(|| value.clone()), states)
                }
                What::Choice { options, selected, on_select, .. } => {
                    off(on_select.is_some(), &mut states);
                    if self.open.is_some_and(|o| o.id == n.id) {
                        states.push("open");
                    }
                    mk("choice", named(String::new()), selected.map(|k| options[k].clone()), states)
                }
                What::Scroll { .. } => mk("scroll area", named(String::new()), None, states)
                    .map(|m| Meaning { scroll: self.bar(i).map(|(b, _)| b.percent()), ..m }),
                What::Picture { .. } => mk("picture", named(String::new()), None, states),
                // An icon in a button is the button's (its name says it).
                What::Drawing { .. } if parent_in_button && n.name.is_none() => None,
                What::Drawing { .. } => mk("drawing", named(String::new()), n.value.clone(), states),
                // A heading or a paragraph: its words; its links are its items
                // (Choose follows one).
                What::Rich { spans, heading, .. } => {
                    let text: String = spans.iter().map(|s| s.text.as_str()).collect::<String>().replace('\n', " ");
                    match heading {
                        Some(level) => mk("heading", named(text), Some(format!("level {level}")), states),
                        None => mk("text", named(text), None, states),
                    }
                }
                What::Web { view } => {
                    let f = view.facts();
                    if f.progress.1 {
                        states.push("busy");
                    }
                    mk("web view", named(f.title), Some(f.uri), states)
                }
                What::Region { region } => {
                    if region.filled() {
                        states.push("filled");
                    }
                    mk("region", named(String::new()), n.value.clone(), states)
                }
                What::Area { doc, .. } => {
                    let d = doc.borrow();
                    if !d.options().editable {
                        states.insert(0, "read-only");
                    }
                    if d.options().untold {
                        states.insert(0, "secret");
                    }
                    let value = (!d.options().untold).then(|| d.meaning_value());
                    mk("text area", named(String::new()), value, states)
                        .map(|m| Meaning { scroll: d.scroll_bar().map(|b| b.percent()), ..m })
                }
                _ => None,
            };
            slot.push(m.as_ref().map(|_| out.len()));
            in_button.push(parent_in_button);
            out.extend(m);
        }
        out
    }

    /// The text of every label under node `i`, joined. A node's
    /// descendants follow it in the list, before anything that is not one.
    fn text_under(&self, i: usize) -> String {
        let under = |mut p: Option<usize>| {
            while let Some(q) = p {
                if q == i {
                    return true;
                }
                p = self.nodes[q].parent;
            }
            false
        };
        let mut words = Vec::new();
        for n in self.nodes[i + 1..].iter().take_while(|n| under(n.parent)) {
            if let What::Label { lines, untold: false, .. } = &n.what {
                words.extend(lines.iter().map(|l| l.text.clone()));
            }
        }
        words.join(" ")
    }

    /// The meaning as text, one widget a line, indented by depth.
    pub fn meaning_text(&self) -> String {
        let mut s = String::new();
        for m in self.meaning() {
            let states = if m.states.is_empty() { String::new() } else { format!(" [{}]", m.states.join(", ")) };
            let value = m.value.as_ref().map(|v| format!(" = {v:?}")).unwrap_or_default();
            s += &format!(
                "{}{} {:?}{}{} at {},{} {}x{}\n",
                "  ".repeat(m.depth),
                m.role,
                m.name,
                value,
                states,
                m.bounds.x,
                m.bounds.y,
                m.bounds.w,
                m.bounds.h
            );
        }
        s
    }
}

impl<M> Node<M> {
    /// Takes the pointer: something that does something.
    pub(crate) fn active(&self) -> bool {
        match &self.what {
            What::Button { on_press, .. } => on_press.is_some(),
            What::Switch { on_toggle, .. } => on_toggle.is_some(),
            What::Slider { on_change, .. } => on_change.is_some(),
            // A field that cannot be changed can still be selected and copied from.
            What::Field { .. } => true,
            What::Choice { on_select, .. } => on_select.is_some(),
            What::Drawing { on_touch, .. } => on_touch.is_some(),
            What::Area { .. } => true,
            _ => false,
        }
    }

    /// Takes the keyboard's focus.
    pub(crate) fn focusable(&self) -> bool {
        self.active() && !matches!(self.what, What::Drawing { .. })
    }
}

/// A menu's colors in a window (vergence-look's menus: the server's, so a
/// field's menu and a choice's list look as the right-click menus do).
struct MenuInk {
    hover: Color,
    ink: Color,
    ink_off: Color,
}

/// A menu's panel at `r` in a window: a soft shadow, the rounded ground and
/// its edge, light or dark as the window is; its colors.
fn menu_ground(scene: &mut Scene, r: Rect, theme: &Theme) -> MenuInk {
    let s = vergence_look::shelf_look(!theme.dark);
    let c = |k: vergence_look::Rgb| Color::rgb(k.0, k.1, k.2);
    let radius = vergence_look::MENU_RADIUS;
    scene.fill_rounded(
        Rect::new(r.x - 1.0, r.y + 1.0, r.w + 2.0, r.h + 2.0),
        radius + 1.0,
        alpha(Color::rgb(0, 0, 0), 60),
    );
    scene.fill_rounded(r, radius, c(s.menu));
    scene.stroke(r, radius, vergence_look::EDGE, if theme.high_contrast { theme.text } else { c(s.edge) });
    let lit =
        vergence_look::menu_hover(!theme.dark, vergence_look::Rgb(theme.accent.r, theme.accent.g, theme.accent.b));
    MenuInk { hover: c(lit), ink: c(s.menu_ink), ink_off: c(s.menu_ink_off) }
}

/// A node's fade and blur, open while its subtree is drawn.
struct Effect {
    node: usize,
    /// The scene's first command drawn inside it.
    from: usize,
    fade: f32,
    blur: bool,
}

fn close_effect(scene: &mut Scene, e: Option<Effect>) {
    let Some(e) = e else { return };
    if e.blur {
        scene.pop_blur();
    }
    scene.fade_from(e.from, e.fade);
}

/// Text cut to `n` characters for a menu's line, ending in "…" when cut.
fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// A rich text's links in the order they come, by number, each with its
/// words (a link split across spans or lines is one).
fn link_names(spans: &[crate::Span]) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for s in spans {
        let Some(k) = s.link else { continue };
        match out.iter_mut().find(|(n, _)| *n == k) {
            Some((_, words)) => words.push_str(&s.text),
            None => out.push((k, s.text.clone())),
        }
    }
    for (_, w) in &mut out {
        *w = w.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    out
}
