//! Widgets: the toolkit's layer that apps are written in, a tree of elements built from the
//! program's state.
//!
//! Whitepaper §6.10; toolkit milestone 2. Used by every Vergence app (the settings app, File
//! Viewer, the editor, Reader, Close-Up, the terminal's settings window, the tools). Built on
//! vergence-ui; uses vergence-scene, vergence-text, vergence-render and vergence-look (drawing),
//! vergence-spell (the text area), vergence-markdown (the document view), vergence-types, vergence-shell, vergence-media and
//! vergence-decode (the Open and Save dialog and the file list), vergence-protocol. Its program
//! (src/bin): `vergence-choose`, the Open and Save dialog for apps that are not ours.
//!
//! A program says what its window holds as a tree of [`Element`]s built from its state
//! ([`Program::view`]), and what to do with the messages its widgets send
//! ([`Program::update`]). The tree is built again only when something changed, laid out at the
//! window's size, drawn into the scene `vergence-ui` shows, and kept until the next build:
//! input is judged against the tree that was on the screen when it happened.
//!
//! What a widget remembers between builds (the pointer over it, a press on it, the focus) is
//! kept under its **id**: its place in the tree, or the [key](Element::key) the program gave it.
//!
//! **Meaning is built in** (Contract 3): as the tree is laid out every widget has a role, a
//! name, a value, its states and its bounds ([`Ui::meaning`]). `VERGENCE_UI_TREE=1` in the
//! environment prints it each time the tree is laid out; `VERGENCE_UI_FRAMES=1` prints how long
//! each frame took to draw, and with what.
//!
//! Larger pieces: the text area ([`textarea`]), the Open and Save dialog ([`filedialog`],
//! [`files`]), an app's settings window ([`prefs`]), the toolbar ([`toolbar`]), charts
//! ([`chart`]), the About window ([`about`]), a Markdown document drawn ([`markdown`], on
//! [`rich`] text: runs of styles broken into lines as one, with links).
//!
//! Start reading: [`Program`] and [`run`], then element.rs (what a program builds), layout.rs
//! (rectangles), ui.rs (input against the laid-out tree); vergence-quit is a small app to read
//! beside it.
//!
//! Rule: timers: a program's own ids for [`Window::wake_at`] are below 2^63; the toolkit keeps
//! those above for its widgets.

pub mod about;
pub mod ask;
pub mod chart;
pub mod divider;
pub mod edit;
mod element;
pub mod filedialog;
pub mod files;
mod layout;
pub mod markdown;
pub mod marks;
pub mod motion;
pub mod prefs;
pub mod region;
pub mod scrollbar;
pub mod session;
pub mod shortcuts;
pub mod textarea;
mod theme;
pub mod toolbar;
pub mod transfers;
pub mod transport;
mod ui;
pub mod waveform;
pub mod web;
pub mod words;

use std::io;
use std::time::Instant;

pub use divider::{Axis, Divide, Pull, Pulled, divider};
pub use element::{
    Align, Boxing, ButtonLook, DropOn, Edge, Element, Fit, Length, Over, Padding, SliderColors, Span, Tips, Touch,
    Weight, button, checkbox, choice, column, drawing, field, grid, label, panel, picture, progress, radio,
    region_view, rich, row, rule, scroll, slider, space, stack, switch, vrule, web_view,
};
pub use layout::{Id, Line, Measure};
pub use marks::{Chip, chip, key_cap};
pub use region::Region;
pub use textarea::{AreaOptions, CODE_SPACING, Case, LineCommand, PROSE_SPACING, TextDoc, WeakDoc, Words, text_area};
pub use theme::{Theme, parse_hex, tint_amount};
pub use ui::{BAR_W, BAR_W_WIDE, Meaning, Response, Ui, scrolled};
pub use ui::{ScrollSpan, draw_box};
pub use vergence_ui::BarRow;
pub use vergence_ui::{Frame, Input, Waker, Window};
pub use web::{
    BlockedReport, Bookmarks, Facts, FrameChoice, History, Imported, PageCert, PageChoice, PageColor, Protection,
    SiteData, WebView, removed,
};

use vergence_scene::{Color, Scene};
use vergence_text::{FaceId, Fonts};

/// A program with one window of widgets.
pub trait Program {
    type Message: Clone;

    fn title(&self) -> String;

    /// The program's name to the desktop (window memory, the shelf).
    fn app_id(&self) -> String;

    /// The oldest bus version the program can work with: its package needs a
    /// core at least this new ([`vergence_ui::App::bus_needs`]).
    fn bus_needs(&self) -> u32 {
        vergence_protocol::bus::OLDEST_SERVER
    }

    /// The look to draw with. Asked each time the tree is built. By default
    /// the desktop's (light or dark, accent, contrast), with the app's own
    /// choices in its section `[<app_id>]`: an app overrides it only to add
    /// to that, never to start from a look of its own.
    fn theme(&self) -> Theme {
        Theme::from_desktop(&desktop_text(), false, &format!("[{}]", self.app_id()))
    }

    /// What the window holds, from the program's state.
    fn view(&self, theme: &Theme) -> Element<Self::Message>;

    /// A widget sent a message. The tree is built again afterwards.
    fn update(&mut self, message: Self::Message, window: &mut Window);

    /// Input no widget used (a key with no field focused, a press on the
    /// ground). True if the state changed.
    fn input(&mut self, _input: &Input, _window: &mut Window) -> bool {
        false
    }

    /// Every input, seen before the widgets get it, for what a widget's
    /// message does not carry (the Open dialog's Ctrl+click: the modifiers
    /// of the press that clicked a row). Nothing is taken.
    fn saw(&mut self, _input: &Input) {}

    /// After an input is handled: whether what `saw` saw changed what the
    /// view shows (a popover closed by a click elsewhere, a click that is
    /// otherwise a field's), so the view is made again. Asked once an input.
    fn saw_changed(&mut self) -> bool {
        false
    }

    /// A key before any widget sees it (a calculator's keys, which must not
    /// press the button last clicked): Some(changed) if the program took it.
    fn key_first(&mut self, _input: &Input, _window: &mut Window) -> Option<bool> {
        None
    }

    /// Called once, before the window opens, with the means for other
    /// threads to wake it.
    fn waker(&mut self, _waker: Waker) {}

    /// The window's kind and size limits (window styles milestone 1); a
    /// normal window with none by default.
    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style::default()
    }

    /// True if the window draws under the server's frosted bar: the strip's
    /// height is `Theme::top` when the view is built.
    fn under_bar(&self) -> bool {
        false
    }

    /// The bar the server draws: its own buttons and where the title starts
    /// (`Bar::Tools`), say. None: a plain bar with the title.
    fn bar(&self) -> Option<vergence_ui::Bar> {
        None
    }

    /// The bar as one row (title bar milestone 1): its own buttons before
    /// and after its title, name or tabs, which the server lays out with
    /// room to take hold of the window. Takes the place of [`Program::bar`].
    fn bar_row(&self) -> Option<BarRow> {
        None
    }

    /// One of its own bar buttons was pressed (the id it gave it).
    fn bar_button(&mut self, _id: u32, _window: &mut Window) {}

    /// Something was done with a tab the server drew ([`Program::bar`]
    /// gave `Bar::Tabs`): chosen, closed, moved, torn off, joined.
    fn tab(&mut self, _event: vergence_ui::TabEvent, _window: &mut Window) {}

    /// The user asked to close the window. True closes it; false keeps it
    /// (the program may ask first and close it later with `Window::close`).
    fn close_asked(&mut self, _window: &mut Window) -> bool {
        true
    }

    /// The window has closed while the program runs on.
    fn closed(&mut self) {}

    /// The session is ending: the close that follows is the session's, not
    /// the user's, so what the program keeps of the window stays for the
    /// next session (session milestone 1).
    fn session_ending(&mut self) {}

    /// Whether the window can be seen (bus v42, Mind the battery): `false`
    /// while it is minimized or the session is locked, `true` again after (the
    /// window is drawn again then). A program that keeps time of its own (a
    /// clock, meters, graphs) stops its timers while it cannot be seen; the
    /// toolkit already draws no motion then. Native road only.
    fn seen(&mut self, _seen: bool, _window: &mut Window) {}

    /// The server took the window into the whole screen or out of it (bus
    /// v68: the bar's Leave whole screen), not the program: what it keeps of
    /// it (a toggle, its controls) follows.
    fn fullscreen(&mut self, _on: bool, _window: &mut Window) {}

    /// The settings files (desktop.toml, settings.toml) were written (bus
    /// v64). The toolkit reads the theme again and builds the view; this is
    /// for what else the program takes from them. Where
    /// `vergence_ui::desktop_told()` is false nothing tells, and a program
    /// that follows the settings looks at them itself.
    fn desktop_changed(&mut self, _window: &mut Window) {}

    /// The toolkit's number for this window, as tab events name another
    /// window of the program (`TabEvent::Join`'s `into`).
    fn opened(&mut self, _id: u32) {}

    /// What this window is among the program's, for window memory: each
    /// role keeps places of its own ("main" unless said; a Properties
    /// window's "properties").
    fn role(&self) -> String {
        "main".into()
    }

    /// The persistence token this window had on an earlier run, so window
    /// memory puts it back where it was; "new" asks for one; empty: the
    /// program keeps none.
    fn token(&self) -> String {
        String::new()
    }

    /// The server's token for this window, once it exists.
    fn token_given(&mut self, _token: &str) {}

    /// The size to open at, in points, if the program has one in mind (a
    /// settings window's last size). None: the toolkit's choice.
    fn opening_size(&self) -> Option<(u32, u32)> {
        None
    }

    /// The window is now this size, in points (it opened, or was resized);
    /// told before the view at that size is asked for.
    fn resized(&mut self, _width: f32, _height: f32) {}

    /// Its app menu's commands (app settings milestone 1): whether it is a
    /// terminal, and the commands. Asked after each frame; sent when changed.
    /// A command's keys work by being listed here: a key no control used
    /// that matches one arrives at `command`, so a program checks no keys
    /// for its commands itself.
    fn commands(&self) -> Option<(bool, Vec<vergence_ui::AppCommand>)> {
        None
    }

    /// A command of its app menu was chosen (its id).
    fn command(&mut self, _id: u32, _window: &mut Window) {}

    /// Drag and drop (files milestone 1, step 8; vergence_ui::App's):
    /// what a drop at (x, y) would do, the drag leaving, the drop with its
    /// data, and the end of a drag this window started.
    fn drag_over(&mut self, _x: f32, _y: f32, _kinds: &[String], _keys: vergence_ui::DragKeys) -> u8 {
        vergence_ui::DROP_NONE
    }
    fn drag_left(&mut self) {}
    fn dropped(&mut self, _x: f32, _y: f32, _action: u8, _items: &[(String, Vec<u8>)], _window: &mut Window) {}
    /// As [`Program::drag_over`], told also what is under the point: the
    /// element's [`crate::Element::on_drop`] or menu message, and where on it
    /// (the row a drop would go into, or the two it would go between). The
    /// window is drawn again as that changes, so `view` may light the row or
    /// give it a [`crate::Element::drop_line`]. By default, drag_over.
    fn drag_over_on(
        &mut self,
        x: f32,
        y: f32,
        kinds: &[String],
        keys: vergence_ui::DragKeys,
        _on: Option<DropOn<Self::Message>>,
    ) -> u8 {
        self.drag_over(x, y, kinds, keys)
    }
    /// As [`Program::dropped`], told also what is under the point. By
    /// default, dropped.
    fn dropped_on(
        &mut self,
        x: f32,
        y: f32,
        action: u8,
        items: &[(String, Vec<u8>)],
        _on: Option<DropOn<Self::Message>>,
        window: &mut Window,
    ) {
        self.dropped(x, y, action, items, window)
    }
    fn drag_ended(&mut self, _action: u8, _window: &mut Window) {}

    /// The style its bar is to be drawn in (app settings milestone 1).
    /// Asked after each frame; sent when changed.
    fn bar_style(&self) -> Option<vergence_ui::BarStyle> {
        None
    }

    /// The window's height follows its content when it opens: the toolkit
    /// measures what its outermost scrolling place holds and asks for that
    /// (the server keeps it on the screen). False by default.
    fn fit_content(&self) -> bool {
        false
    }

    /// Places to scroll to, by the scroll's name ([`Element::name`]), asked
    /// each time the tree is built: a page kept from the last run, say
    /// (session milestone 1). Each is taken at the next layout where its
    /// scroll appears, and kept to its content.
    fn scroll_to(&mut self) -> Vec<(String, f32)> {
        Vec::new()
    }

    /// Where the keyboard should go, asked each time the tree is built:
    /// Some(Some(name)) to the element so named (a field's text chosen, so
    /// typing replaces it: AlbumWall's Ctrl+F), Some(None) to nothing.
    fn focus_to(&mut self) -> Option<Option<String>> {
        None
    }

    /// The keyboard moved: to the element named so (an empty name: one
    /// without a name), or to nothing. A program whose own keys mean one
    /// thing on its page and another while a field is typed in (Space) can
    /// tell which.
    fn focus_moved(&mut self, _name: Option<String>) {}

    /// A named scroll moved: how far down it is, in points. Told after the
    /// frame is laid out, once for each change.
    fn scrolled(&mut self, _name: &str, _offset: f32) {}

    /// A named scroll's size ([`ScrollSpan`]). Told after the frame is laid
    /// out, once for each change and before `scrolled`: with the offset, a
    /// program knows which part of its content is on screen (FileView
    /// makes the thumbnails there first), and from its width how its content
    /// is laid out (FileView's icons to a row, for Up and Down).
    fn scroll_span(&mut self, _name: &str, _span: ScrollSpan) {}

    /// True while the program's own picture moves by itself (an album
    /// unfolding, a cover turning over, a fade): a frame is wanted every
    /// time the monitor can show one, and the tree is built again for each
    /// (the program works out where things are from the clock in `view`).
    /// See [`motion`] for timing and easing that honors reduced motion.
    fn animating(&self) -> bool {
        false
    }

    /// Before each frame while [`Program::animating`]: for motion that moves
    /// the program's own state on (a [`motion::Glide`]), not only its picture.
    fn tick(&mut self, _now: Instant) {}

    /// When the program's picture next changes by itself, if that is slower
    /// than frame after frame (a color fading over seconds): the tree is
    /// built again and drawn then, once. Worked out from what was drawn
    /// last, so a time already past means now.
    fn changes_at(&self) -> Option<Instant> {
        None
    }

    /// What is on the clipboard changed ([`vergence_ui::App::clipboard`]).
    fn clipboard(&mut self, _kinds: &[String]) {}

    /// What the program asked for with [`Window::paste_as`]
    /// ([`vergence_ui::App::clipboard_data`]). True if the state changed.
    fn clipboard_data(&mut self, _kind: &str, _pipe: Option<std::os::fd::OwnedFd>) -> bool {
        false
    }

    /// Another thread used the [`Waker`]. True if the state changed.
    fn woken(&mut self, _window: &mut Window) -> bool {
        false
    }

    /// A timer the program set went off. True if the state changed.
    fn timer(&mut self, _id: u64, _window: &mut Window) -> bool {
        false
    }

    /// The window is now drawn at `scale` pixels to the reference unit (it
    /// opened, or moved to another monitor), for a program that prepares
    /// pictures at their exact pixel size. True if the state changed.
    fn scale(&mut self, _scale: f32) -> bool {
        false
    }
}

/// Text measured by the window's fonts, in the theme's family.
pub struct FontsMeasure<'a> {
    pub fonts: &'a mut Fonts,
    pub family: &'a str,
    /// For labels marked monospace ([`Element::mono`]).
    pub mono: &'a str,
}

impl FontsMeasure<'_> {
    fn face(&mut self, weight: Weight) -> Option<FaceId> {
        face_for(self.fonts, self.family, self.mono, weight)
    }
}

/// The face for a label's weight, in the theme's family or, with the
/// monospace mark in the weight, its monospace family.
pub(crate) fn face_for(fonts: &mut Fonts, family: &str, mono: &str, weight: Weight) -> Option<FaceId> {
    let italic = weight & element::ITALIC != 0;
    let w = weight & !(element::MONO | element::ITALIC | element::PROSE);
    if weight & element::MONO != 0 {
        return fonts.face(mono, w, italic).or_else(|| fonts.face("monospace", w, italic));
    }
    fonts.face(family, w, italic).or_else(|| fonts.face("sans-serif", w, italic))
}

impl Measure for FontsMeasure<'_> {
    fn width(&mut self, size: f32, weight: Weight, text: &str) -> f32 {
        match self.face(weight) {
            Some(f) if weight & element::PROSE != 0 => self.fonts.layout_proportional(f, size, text).1,
            Some(f) => self.fonts.layout(f, size, text).1,
            None => text.chars().count() as f32 * size * 0.55,
        }
    }

    fn line(&mut self, size: f32, weight: Weight) -> (f32, f32) {
        match self.face(weight) {
            Some(f) => {
                let m = self.fonts.metrics(f, size);
                (m.ascent, m.ascent + m.descent + m.line_gap)
            }
            None => (size * 0.8, size * 1.2),
        }
    }
}

/// A [`Program`] as `vergence-ui` sees it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum FitToContent {
    Wanted,
    Ask(u32, u32),
    Done,
}

/// The id of the toolkit's own command in every app's menu, Keyboard
/// Shortcuts: just under the ids of the menus the server draws for fields.
const SHORTCUTS_ID: u32 = ui::MENU_ID_BASE - 1;

struct Host<P: Program> {
    program: P,
    ui: Ui<P::Message>,
    theme: Theme,
    /// The tree must be built again; the size it was laid out at.
    stale: bool,
    laid_at: (f32, f32),
    scale: f32,
    print_tree: bool,
    print_frames: bool,
    /// How long the last scene took to build (laid out and described), in ms.
    scene_ms: f64,
    /// The meaning last handed to the server (Contract 3): sent again only
    /// when it differs.
    meaning_sent: Option<vergence_ui::MeaningTree>,
    /// The window can be seen (bus v42): no frames are asked for while not.
    seen: bool,
    /// The bar last handed to the server: sent again only when it differs.
    bar_sent: Option<vergence_ui::Bar>,
    /// The app menu and bar style last handed to the server.
    commands_sent: Option<(bool, Vec<vergence_ui::AppCommand>)>,
    bar_style_sent: Option<vergence_ui::BarStyle>,
    /// The tint the theme was last built with.
    tint: Option<Color>,
    /// The wallpaper's color the theme was last built with.
    wallpaper: Option<Color>,
    /// The title last given to the window (at first, the one it opens with).
    title_sent: String,
    /// A finger down and still (touch and hold, so a right-click menu such
    /// as the desktop's can be reached by touch; files milestone 1):
    /// its id and where; held HOLD it is a right click there.
    hold: Option<(i32, f32, f32)>,
    /// The finger whose hold became a right click: the rest of its touch
    /// is dropped (lifting it does not also tap).
    held: Option<i32>,
    /// What a drag was last over: the element and which quarter of it across
    /// and down, and what a drop there would do.
    drag_at: Option<(Id, u8, u8, u8)>,
    /// Fitting the window's height to its content (Program::fit_content):
    /// wanted until the first layout, then the size to ask for, then done.
    fit: FitToContent,
    /// The means to come back with the window (for the fit's request).
    waker: Option<Waker>,
    /// Each named scroll's place as last told to the program (Program::scrolled).
    scrolls_told: std::collections::HashMap<String, f32>,
    /// And its size (Program::scroll_span).
    spans_told: std::collections::HashMap<String, ScrollSpan>,
    /// Where the keyboard was as last told to the program (Program::focus_moved).
    focus_told: Option<String>,
    /// The last frame was for the native road (a Vergence session), where
    /// the server frosts a frosted window's ground (preview milestone 1,
    /// step 6b): such a window then leaves its ground clear.
    native: bool,
}

/// The toolkit's timer for touch and hold, and how long a finger is held.
const HOLD_TIMER: u64 = (1 << 63) + 1;
/// A scroll bar's settle time is up: the pointer looked at again.
const BAR_TIMER: u64 = (1 << 63) + 2;
/// A button held whose menu then opens (Element::menu_on_hold).
const MENU_TIMER: u64 = (1 << 63) + 3;
const HOLD: std::time::Duration = std::time::Duration::from_millis(500);

/// The toolkit's own timer (the caret's blink).
const TOOLKIT_TIMER: u64 = 1 << 63;

impl<P: Program> Host<P> {
    /// Ctrl+Tab (Some(false)) or Ctrl+Shift+Tab (Some(true)) while a text
    /// area has the keyboard, and no command of the app's has those keys.
    fn out_of_text_key(&self, input: &Input) -> Option<bool> {
        use vergence_ui::sym;
        let Input::Key { sym: key, pressed: true, composing: false, modifiers: m, .. } = input else { return None };
        let tab = matches!(*key, sym::TAB | sym::BACK_TAB);
        (tab && m.ctrl && !m.alt && !m.logo && self.ui.in_text_area()).then_some(m.shift || *key == sym::BACK_TAB)
    }

    /// Enter (the keypad's too), alone, in a dialog's window.
    fn dialog_enter(&self, input: &Input) -> bool {
        use vergence_ui::sym;
        let Input::Key { sym: key, pressed: true, repeat: false, modifiers: m, .. } = input else { return false };
        matches!(*key, sym::RETURN | sym::KP_ENTER)
            && !m.ctrl
            && !m.alt
            && !m.logo
            && !m.shift
            && matches!(self.program.style().kind, vergence_ui::WinKind::Dialog)
    }

    /// Escape, alone, in a dialog's window.
    fn closes_dialog(&self, input: &Input) -> bool {
        let Input::Key { sym: vergence_ui::sym::ESCAPE, pressed: true, modifiers: m, .. } = input else { return false };
        !m.ctrl && !m.alt && !m.logo && !m.shift && matches!(self.program.style().kind, vergence_ui::WinKind::Dialog)
    }

    /// The program's commands and the toolkit's own beside them: Keyboard
    /// Shortcuts (F1), in every app that has commands and no F1 of its own.
    fn all_commands(&self) -> Option<(bool, Vec<vergence_ui::AppCommand>)> {
        let (terminal, mut list) = self.program.commands()?;
        if !list.iter().any(|c| c.keys.split(", ").any(|k| k == "F1")) {
            list.push(vergence_ui::AppCommand::own(SHORTCUTS_ID, "Help", "Keyboard Shortcuts", "F1"));
        }
        Some((terminal, list))
    }

    /// The window's command a key press is, by the keys its menu shows
    /// (Cut, Copy and the like too: no control took the key).
    fn command_key(&self, input: &Input) -> Option<u32> {
        let Input::Key { sym, pressed: true, composing: false, modifiers: m, .. } = input else { return None };
        let (terminal, commands) = self.all_commands()?;
        let mods = vergence_protocol::commands::KeyMods { ctrl: m.ctrl, alt: m.alt, shift: m.shift, logo: m.logo };
        vergence_protocol::commands::command_for_key(&commands, terminal, *sym, mods, true)
    }

    fn changed(&mut self, window: &mut Window) {
        self.stale = true;
        window.redraw();
        // The title follows the program's state (a document's name, a dot for changes).
        let title = self.program.title();
        if title != self.title_sent {
            window.set_title(&title);
            self.title_sent = title;
        }
    }

    /// The program told where the keyboard is, when that changed; true if it
    /// was (the program may show something else for it: Navigate's address
    /// field shows the whole address once it has the keyboard).
    fn tell_focus(&mut self) -> bool {
        let now = self.ui.focused_name();
        if now != self.focus_told {
            self.focus_told = now.clone();
            self.program.focus_moved(now);
            return true;
        }
        false
    }

    /// Asks for the toolkit's next wake, or forgets it.
    fn rearm(&self, window: &mut Window) {
        match self.ui.next_timer() {
            Some(at) => window.wake_at(TOOLKIT_TIMER, at),
            None => window.cancel_timer(TOOLKIT_TIMER),
        }
    }
}

impl<P: Program> vergence_ui::App for Host<P> {
    fn title(&self) -> String {
        self.program.title()
    }

    fn app_id(&self) -> String {
        self.program.app_id()
    }

    fn bus_needs(&self) -> u32 {
        self.program.bus_needs()
    }

    fn style(&self) -> vergence_ui::Style {
        self.program.style()
    }

    /// A dialog or palette opens at its own smallest size, not at the
    /// toolkit's 820 x 520 for another window.
    fn opening_size(&self) -> Option<(u32, u32)> {
        if let Some(s) = self.program.opening_size() {
            return Some(s);
        }
        let st = self.program.style();
        let small = matches!(st.kind, vergence_ui::WinKind::Dialog | vergence_ui::WinKind::Palette);
        (small && st.min.0 > 0.0 && st.min.1 > 0.0).then(|| (st.min.0.ceil() as u32, st.min.1.ceil() as u32))
    }

    fn under_bar(&self) -> bool {
        self.program.under_bar()
    }

    fn tabs_by_server(&self) -> bool {
        self.program.bar_row().is_some() || self.program.bar().is_some()
    }

    fn bar(&mut self) -> Option<vergence_ui::Bar> {
        let bar = self.program.bar_row().map(BarRow::into_bar).or_else(|| self.program.bar());
        if bar.is_some() && bar != self.bar_sent {
            self.bar_sent = bar.clone();
            bar
        } else {
            None
        }
    }

    fn commands(&mut self) -> Option<(bool, Vec<vergence_ui::AppCommand>)> {
        let c = self.all_commands();
        (c.is_some() && c != self.commands_sent).then(|| {
            self.commands_sent = c.clone();
            c
        })?
    }

    /// An agent's action on a widget by its meaning node (Contract 3): the
    /// widgets do it as a person's input would, and the program hears the
    /// same messages.
    fn act(&mut self, node: u64, action: &vergence_ui::Action, window: &mut Window) -> Result<(), String> {
        let r = self.ui.act(node, action)?;
        self.respond(r, window);
        Ok(())
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        // A line of a right-click menu the server drew for a text area or a field.
        if id >= ui::MENU_ID_BASE {
            let r = self.ui.menu_chosen((id - ui::MENU_ID_BASE) as usize);
            self.respond(r, window);
            return;
        }
        // The toolkit's own: the window that lists the app's commands and their keys.
        if id == SHORTCUTS_ID {
            if let Some((terminal, commands)) = self.all_commands() {
                let list = shortcuts::Shortcuts::new(&self.program.app_id(), &commands, terminal, self.program.theme());
                window.open_window(crate::window(list));
            }
            return;
        }
        self.program.command(id, window);
        self.changed(window);
    }

    fn drag_over(&mut self, x: f32, y: f32, kinds: &[String], keys: vergence_ui::DragKeys, window: &mut Window) -> u8 {
        let on = self.ui.drop_at(x, y);
        let quarter = |part: f32| (part * 4.0) as u8;
        let place = on.as_ref().map(|(id, on)| (*id, quarter(on.across), quarter(on.down)));
        let action = self.program.drag_over_on(x, y, kinds, keys, on.map(|(_, on)| on));
        // Drawn again only as the answer can have changed: the pointer moves
        // far oftener. Over what has no message, the program works the place
        // out from the point.
        let at = place.map(|(id, across, down)| (id, across, down, action));
        if at.is_none() || at != self.drag_at {
            self.drag_at = at;
            self.changed(window);
        }
        action
    }

    fn drag_left(&mut self, window: &mut Window) {
        self.drag_at = None;
        self.program.drag_left();
        self.changed(window);
    }

    fn dropped(&mut self, x: f32, y: f32, action: u8, items: &[(String, Vec<u8>)], window: &mut Window) {
        self.drag_at = None;
        let on = self.ui.drop_at(x, y).map(|(_, on)| on);
        self.program.dropped_on(x, y, action, items, on, window);
        self.changed(window);
    }

    fn drag_ended(&mut self, action: u8, window: &mut Window) {
        self.program.drag_ended(action, window);
        self.changed(window);
    }

    fn bar_style(&mut self) -> Option<vergence_ui::BarStyle> {
        let s = self.program.bar_style();
        (s.is_some() && s != self.bar_style_sent).then(|| {
            self.bar_style_sent = s;
            s
        })?
    }

    fn tab(&mut self, event: vergence_ui::TabEvent, window: &mut Window) {
        self.program.tab(event, window);
        self.changed(window);
    }

    fn close_asked(&mut self, window: &mut Window) -> bool {
        let close = self.program.close_asked(window);
        if !close {
            self.changed(window);
        }
        close
    }

    fn closed(&mut self) {
        self.program.closed();
    }

    fn session_ending(&mut self) {
        self.program.session_ending();
    }

    fn opened(&mut self, id: u32) {
        self.program.opened(id);
    }

    fn role(&self) -> String {
        self.program.role()
    }

    fn token(&self) -> String {
        self.program.token()
    }

    fn token_given(&mut self, token: &str) {
        self.program.token_given(token);
    }

    fn bar_button(&mut self, id: u32, window: &mut Window) {
        self.program.bar_button(id, window);
        self.stale = true;
        // A new frame: the page it shows, and the bar's new description after it.
        window.redraw();
    }

    fn background(&self) -> Color {
        // A frosted window on the native road: no ground of its own, so the
        // server's frost of what is behind it shows wherever the view leaves
        // its pixels clear, as the Mac's Quick Look looks (preview
        // milestone 1, step 6b).
        if self.native && self.program.style().frosted {
            return Color::rgba(0, 0, 0, 0);
        }
        // Glass over regions (a browser's page under its tabs and toolbar):
        // the regions are drawn behind the picture, so it keeps no ground
        // where they are to show.
        if self.native && self.program.style().glass > 0.0 {
            return Color::rgba(0, 0, 0, 0);
        }
        self.theme.ground()
    }

    fn cursor_now(&self) -> Option<vergence_ui::Cursor> {
        self.ui.cursor_now()
    }

    fn scene(&mut self, frame: &Frame, fonts: &mut Fonts) -> Scene {
        let began = Instant::now();
        let scene = self.build(frame, fonts);
        self.scene_ms = began.elapsed().as_secs_f64() * 1e3;
        scene
    }

    /// Nothing moves in a window that cannot be seen (Mind the battery).
    fn animating(&self) -> bool {
        self.seen && (self.ui.animating() || self.program.animating())
    }

    fn changes_at(&self) -> Option<Instant> {
        self.program.changes_at().filter(|_| self.seen)
    }

    fn desktop_changed(&mut self, window: &mut Window) {
        reread_desktop();
        self.program.desktop_changed(window);
        // A program that keeps its own copy of the settings (Edit, Reader,
        // Calc, Close-Up, Files) reads it again when woken: woken now, so a
        // choice made in Settings reaches it at once, not at its next wake.
        self.program.woken(window);
        // The theme read again and the view built with it.
        self.stale = true;
        window.redraw();
    }

    fn fullscreen(&mut self, on: bool, window: &mut Window) {
        self.program.fullscreen(on, window);
        self.stale = true;
        window.redraw();
    }

    fn seen(&mut self, seen: bool, window: &mut Window) {
        self.seen = seen;
        self.program.seen(seen, window);
        if seen {
            // What changed meanwhile, drawn now.
            self.stale = true;
            window.redraw();
        }
    }

    /// The tree's meaning for the server (native road), when it has changed
    /// since the last frame: layout, focus, values and states all show in it.
    fn meaning(&mut self) -> Option<vergence_ui::MeaningTree> {
        let mut tree = vergence_ui::MeaningTree::default();
        for m in self.ui.meaning() {
            if m.states.contains(&"focused") {
                tree.focus = m.id;
            }
            tree.nodes.push(vergence_ui::MeaningNode {
                id: m.id,
                parent: m.parent,
                role: m.role.to_string(),
                name: m.name,
                value: m.value,
                states: m
                    .states
                    .iter()
                    .map(|s| s.to_string())
                    .chain(m.scroll.map(|p| format!("scroll:{p}%")))
                    .collect(),
                x: m.bounds.x,
                y: m.bounds.y,
                w: m.bounds.w,
                h: m.bounds.h,
                items: m.items,
            });
        }
        tree.caret = self.ui.caret().map(|r| (r.x, r.y, r.w, r.h));
        if self.meaning_sent.as_ref() == Some(&tree) {
            return None;
        }
        self.meaning_sent = Some(tree.clone());
        Some(tree)
    }

    fn shown(&mut self, frame: &Frame, draw_ms: f64) -> bool {
        if self.print_frames {
            // `drawn_by` is the frame before's; this one's is told with the next.
            eprintln!(
                "frame {} {:.2} ms, scene {:.2} ms (before: {})",
                frame.number, draw_ms, self.scene_ms, frame.drawn_by
            );
        }
        true
    }

    fn input(&mut self, input: &Input, window: &mut Window) {
        // Touch and hold: a finger kept still for HOLD is a right click
        // (every app's context menu by touch); the finger's touch is then
        // taken back from the widgets, and the rest of it dropped.
        if let Input::Touch { id, phase, x, y } = input {
            use vergence_ui::touch::Phase;
            if self.held == Some(*id) {
                if matches!(phase, Phase::Up | Phase::Cancelled) {
                    self.held = None;
                }
                return;
            }
            match phase {
                Phase::Down => {
                    self.hold = Some((*id, *x, *y));
                    window.wake_after(HOLD_TIMER, HOLD);
                }
                Phase::Moved => {
                    if let Some((h, hx, hy)) = self.hold
                        && h == *id
                        && ((x - hx).powi(2) + (y - hy).powi(2)).sqrt() > vergence_ui::touch::SLOP
                    {
                        self.hold = None;
                        window.cancel_timer(HOLD_TIMER);
                    }
                }
                Phase::Up | Phase::Cancelled => {
                    if self.hold.is_some_and(|(h, ..)| h == *id) {
                        self.hold = None;
                        window.cancel_timer(HOLD_TIMER);
                    }
                }
            }
        }
        // A box being pulled has the keys and the other buttons: Escape gives
        // it up, and nothing else happens to the files half chosen.
        if self.ui.boxing() {
            match input {
                Input::Key { sym, pressed: true, .. } => {
                    if *sym == vergence_ui::sym::ESCAPE {
                        let r = self.ui.box_cancel();
                        self.respond(r, window);
                    }
                    return;
                }
                Input::Button { button, pressed: true, .. } if *button != vergence_ui::Button::Left => return,
                _ => {}
            }
        }
        self.program.saw(input);
        if matches!(input, Input::Key { .. })
            && let Some(changed) = self.program.key_first(input, window)
        {
            if changed {
                self.changed(window);
            }
            self.rearm(window);
            return;
        }
        let r = self.ui.input(input);
        if let Input::Button { button: vergence_ui::Button::Left, pressed, .. } = input {
            if *pressed && self.ui.menu_waits() {
                window.wake_after(MENU_TIMER, HOLD);
            } else if !*pressed {
                window.cancel_timer(MENU_TIMER);
            }
        }
        let used = r.used;
        self.respond(r, window);
        if !used {
            // A key no control used that is one of the window's commands
            // arrives as that command, as its menu line would.
            if let Some(id) = self.command_key(input) {
                vergence_ui::App::command(self, id, window);
            } else if let Some(back) = self.out_of_text_key(input) {
                // Ctrl+Tab: the keyboard out of a text area, where Tab is the text's.
                let mut r = ui::Response::default();
                self.ui.focus_step(back, &mut r);
                self.respond(r, window);
            } else if self.program.input(input, window) {
                self.changed(window);
            } else if self.closes_dialog(input) {
                // Escape that nothing took, in a dialog: its close button by key.
                window.close();
            } else if self.dialog_enter(input)
                && let Some(r) = self.ui.press_enter()
            {
                // Enter that nothing took, in a dialog: the button that takes it.
                self.respond(r, window);
            }
        }
        if self.program.saw_changed() {
            self.changed(window);
        }
        if self.tell_focus() {
            self.changed(window);
        }
        self.rearm(window);
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        self.ui.set_web_waker(waker.clone(), &self.program.app_id());
        self.program.waker(waker);
    }

    fn embeds(&mut self) -> Vec<vergence_ui::Embed> {
        self.ui.embeds()
    }

    fn embed_token(&mut self, region: u32, token: &str, window: &mut Window) {
        // A region of the program's own: it is told at once (`woken`), to
        // hand the token on.
        if self.ui.embed_token(region, token) && self.program.woken(window) {
            self.changed(window);
        }
    }

    fn embed_state(&mut self, region: u32, joined: bool, window: &mut Window) {
        if self.ui.embed_state(region, joined) && self.program.woken(window) {
            self.changed(window);
        }
    }

    fn clipboard(&mut self, kinds: &[String], _window: &mut Window) {
        self.program.clipboard(kinds);
    }

    fn clipboard_data(&mut self, kind: &str, pipe: Option<std::os::fd::OwnedFd>, window: &mut Window) {
        if self.program.clipboard_data(kind, pipe) {
            self.changed(window);
        }
    }

    fn woken(&mut self, window: &mut Window) {
        if let FitToContent::Ask(w, h) = self.fit {
            self.fit = FitToContent::Done;
            window.request_size(w, h);
        }
        // What web views' pages said; their menus to the server.
        if self.ui.web_woken() {
            window.redraw();
        }
        // A page that took the keyboard took it from the window's own fields.
        if self.tell_focus() {
            self.changed(window);
        }
        if let Some((x, y, lines)) = self.ui.take_menu_request() {
            window.menu(x, y, lines);
        }
        if self.program.woken(window) {
            self.changed(window);
        }
    }

    fn timer(&mut self, id: u64, window: &mut Window) {
        if id == HOLD_TIMER {
            if let Some((finger, x, y)) = self.hold.take() {
                use vergence_ui::touch::Phase;
                self.input(&Input::Touch { id: finger, phase: Phase::Cancelled, x, y }, window);
                self.held = Some(finger);
                let modifiers = vergence_ui::Modifiers::default();
                self.input(
                    &Input::Button { button: vergence_ui::Button::Right, pressed: true, x, y, modifiers },
                    window,
                );
                self.input(
                    &Input::Button { button: vergence_ui::Button::Right, pressed: false, x, y, modifiers },
                    window,
                );
            }
            return;
        }
        if id == MENU_TIMER {
            let r = self.ui.hold_menu();
            self.respond(r, window);
            self.rearm(window);
            return;
        }
        if id == BAR_TIMER {
            // A scroll bar the pointer stayed near widens now (or not, if it moved on).
            if let Some((x, y)) = self.ui.recheck_at() {
                self.input(&Input::PointerMoved { x, y }, window);
            }
            return;
        }
        if id == TOOLKIT_TIMER {
            // The caret blinks.
            window.redraw();
            self.rearm(window);
        } else if id < TOOLKIT_TIMER && self.program.timer(id, window) {
            self.changed(window);
        }
    }
}

impl<P: Program> Host<P> {
    /// What the widgets did, for the window and the program; a right-click
    /// menu they opened goes to the server to draw.
    fn respond(&mut self, r: ui::Response<P::Message>, window: &mut Window) {
        if let Some(c) = r.cursor {
            window.set_cursor(c);
        }
        if let Some(after) = r.recheck {
            window.wake_after(BAR_TIMER, after);
        }
        if r.redraw {
            window.redraw();
        }
        if let Some(text) = &r.copy {
            window.copy(text);
        }
        if r.paste {
            window.paste();
        }
        if let Some(text) = &r.select {
            window.select(text);
        }
        if r.paste_primary {
            window.paste_primary();
        }
        if let Some((x, y, lines)) = self.ui.take_menu_request() {
            window.menu(x, y, lines);
        }
        let any = !r.messages.is_empty();
        window.set_from(r.from);
        for m in r.messages {
            self.program.update(m, window);
        }
        window.set_from(None);
        if any {
            self.changed(window);
        }
    }

    /// The frame's scene: the tree built again if anything changed, then drawn.
    fn build(&mut self, frame: &Frame, fonts: &mut Fonts) -> Scene {
        self.native = frame.native;
        // A grid scrolled past the rows it built: built again for where it
        // is; the program's own motion: built again for this frame's time.
        let moving = self.program.animating();
        if moving {
            self.program.tick(Instant::now());
        }
        self.stale |=
            self.ui.take_relayout() || moving || self.program.changes_at().is_some_and(|at| at <= Instant::now());
        if frame.scale != self.scale {
            self.scale = frame.scale;
            self.stale |= self.program.scale(frame.scale);
        }
        if self.stale
            || self.laid_at != (frame.width, frame.height)
            || self.theme.top != frame.top
            || self.tint != frame.tint
            || self.wallpaper != frame.wallpaper
            || self.theme.text_factor != frame.text
        {
            self.theme = self.program.theme();
            self.theme.top = frame.top;
            // Text as large on this screen as on any (Frame::text).
            self.theme.text_factor = frame.text;
            self.theme.text_size = vergence_look::text_size(self.theme.text_size, frame.text);
            self.ui.set_text_factor(frame.text);
            // The server draws right-click menus on the native road.
            self.ui.set_server_menus(frame.native);
            // The wallpaper's color behind the window (tint, window styles milestone 1).
            if let Some(c) = frame.tint {
                self.theme = self.theme.tinted(c);
            }
            self.tint = frame.tint;
            self.theme.wallpaper = frame.wallpaper;
            self.wallpaper = frame.wallpaper;
            // Before it is asked for its view: a program that works out widths
            // from its size would else draw each step of a resize at the size
            // before, and stay so after the last.
            if self.laid_at != (frame.width, frame.height) {
                self.program.resized(frame.width, frame.height);
            }
            self.laid_at = (frame.width, frame.height);
            for (name, offset) in self.program.scroll_to() {
                self.ui.set_scroll_place(&name, offset);
            }
            if let Some(to) = self.program.focus_to() {
                self.ui.set_focus_place(to.as_deref());
            }
            let root = self.program.view(&self.theme);
            {
                let mut measure = FontsMeasure { fonts: &mut *fonts, family: &self.theme.font, mono: &self.theme.mono };
                self.ui.layout(root, frame.width, frame.height, &mut measure, self.theme.text_size);
            }
            // Focus moved in that layout (a field that asked for it): the
            // program hears it and is built again at once, so what it shows
            // for it is in this frame, not the next.
            if self.tell_focus() {
                let root = self.program.view(&self.theme);
                let mut measure = FontsMeasure { fonts: &mut *fonts, family: &self.theme.font, mono: &self.theme.mono };
                self.ui.layout(root, frame.width, frame.height, &mut measure, self.theme.text_size);
            }
            self.ui.set_under_bar(self.theme.top);
            self.ui.set_reduced_motion(self.theme.reduced_motion);
            self.ui.set_double_click(self.theme.double_click);
            self.ui.set_bar_click(self.theme.bar_click);
            self.stale = false;
            // As tall as its content, once, after the first layout: sized to its
            // content first, then to the room on the screen (the server keeps
            // it on the screen, where a long one scrolls).
            if self.fit == FitToContent::Wanted {
                self.fit = FitToContent::Done;
                if self.program.fit_content()
                    && let Some(extra) = self.ui.overflow()
                    && extra.abs() >= 2.0
                {
                    let h = (frame.height + extra).max(self.program.style().min.1 as f32).ceil();
                    self.fit = FitToContent::Ask(frame.width.round() as u32, h as u32);
                    if let Some(w) = self.waker.as_ref() {
                        w.wake();
                    }
                }
            }
            if self.print_tree {
                eprint!("{}", self.ui.meaning_text());
            }
        }
        self.ui.advance(Instant::now());
        for (name, span) in self.ui.scroll_spans() {
            if self.spans_told.get(&name) != Some(&span) {
                self.program.scroll_span(&name, span);
                self.spans_told.insert(name, span);
            }
        }
        for (name, offset) in self.ui.scroll_places() {
            if self.scrolls_told.get(&name) != Some(&offset) {
                self.program.scrolled(&name, offset);
                self.scrolls_told.insert(name, offset);
            }
        }
        let mut scene = Scene::new(frame.width, frame.height);
        self.ui.draw(&mut scene, fonts, &self.theme);
        scene
    }
}

/// The program as a window another window of the same program opens with
/// `Window::open_window` (its opener is its parent: a dialog's, say).
pub fn window<P: Program + 'static>(program: P) -> Box<dyn vergence_ui::App> {
    let theme = program.theme();
    let title_sent = program.title();
    Box::new(Host {
        program,
        ui: Ui::new(),
        theme,
        stale: true,
        laid_at: (0.0, 0.0),
        scale: 0.0,
        print_tree: false,
        print_frames: false,
        scene_ms: 0.0,
        meaning_sent: None,
        seen: true,
        bar_sent: None,
        commands_sent: None,
        bar_style_sent: None,
        tint: None,
        wallpaper: None,
        title_sent,
        hold: None,
        held: None,
        drag_at: None,
        fit: FitToContent::Wanted,
        waker: None,
        scrolls_told: Default::default(),
        spans_told: Default::default(),
        focus_told: None,
        native: false,
    })
}

/// Opens the program's window and runs until it is closed. `size` is the
/// size asked for, in reference units.
pub fn run<P: Program>(program: P, size: (u32, u32)) -> io::Result<()> {
    let theme = program.theme();
    let title_sent = program.title();
    let mut host = Host {
        program,
        ui: Ui::new(),
        theme,
        stale: true,
        laid_at: (0.0, 0.0),
        scale: 0.0,
        print_tree: std::env::var_os("VERGENCE_UI_TREE").is_some_and(|v| v == "1"),
        print_frames: std::env::var_os("VERGENCE_UI_FRAMES").is_some_and(|v| v == "1"),
        scene_ms: 0.0,
        meaning_sent: None,
        seen: true,
        bar_sent: None,
        commands_sent: None,
        bar_style_sent: None,
        tint: None,
        wallpaper: None,
        title_sent,
        hold: None,
        held: None,
        drag_at: None,
        fit: FitToContent::Wanted,
        waker: None,
        scrolls_told: Default::default(),
        spans_told: Default::default(),
        focus_told: None,
        native: false,
    };
    vergence_ui::run(&mut host, size)
}

#[cfg(test)]
mod tests;

/// desktop.toml as in effect (the shipped defaults under the person's own),
/// read once and again when the desktop says the settings changed: the
/// default `Program::theme` is asked at every build of the tree.
static DESKTOP: std::sync::Mutex<Option<std::sync::Arc<str>>> = std::sync::Mutex::new(None);

/// The desktop's settings text, as the toolkit last read it.
pub fn desktop_text() -> std::sync::Arc<str> {
    let mut held = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    held.get_or_insert_with(|| vergence_config::effective_text_with(prefs::desktop_path().as_deref()).into()).clone()
}

fn reread_desktop() {
    *DESKTOP.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
