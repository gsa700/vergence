//! What a program builds: a tree of elements, from its state.

use std::sync::Arc;

use vergence_scene::{Color, Image, Rect, Scene};
use vergence_text::Fonts;

use crate::theme::Theme;

/// How much room an element takes along one axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    /// As much as its content needs.
    Shrink,
    /// Exactly this many reference units.
    Fixed(f32),
    /// A share of what is left, by weight, after the others have theirs.
    Fill(u16),
}

impl Length {
    pub const FILL: Length = Length::Fill(1);
}

/// Where something smaller than its place sits in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// Space inside an element's edges.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Padding {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Padding {
    pub const fn all(p: f32) -> Padding {
        Padding { top: p, right: p, bottom: p, left: p }
    }

    /// `v` above and below, `h` left and right.
    pub const fn hv(v: f32, h: f32) -> Padding {
        Padding { top: v, right: h, bottom: v, left: h }
    }

    pub(crate) fn width(&self) -> f32 {
        self.left + self.right
    }

    pub(crate) fn height(&self) -> f32 {
        self.top + self.bottom
    }
}

impl From<f32> for Padding {
    fn from(p: f32) -> Padding {
        Padding::all(p)
    }
}

/// A button's looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ButtonLook {
    /// An edge, the page's ground; the hover tint under the pointer.
    Normal,
    /// The accent's ground and white text: the one thing to press.
    Accent,
    /// Nothing until the pointer is on it: a list's item.
    Plain,
    /// Chosen among others (a selected page, a selected side): the accent's
    /// ground and white text, as [`ButtonLook::Accent`], without its edge.
    Chosen,
    /// The selected row of a list (a library's album, a sidebar's place):
    /// a bar of the accent at its leading edge over a faint tint of it, the
    /// words in their own color, so a list of many reads quietly.
    Selected,
    /// Nothing drawn, under the pointer or pressed: what is pressed is what
    /// shows there already (a video's picture, pressed to play or pause).
    Clear,
    /// The program's own: a ground, an edge (color, width), a radius.
    Custom { fill: Option<Color>, edge: Option<(Color, f32)>, radius: f32 },
    /// A check box, ticked or not, its words beside it ([`checkbox`]).
    Check(bool),
    /// One of a group of which one is chosen ([`radio`]).
    Radio(bool),
}

/// A slider's own colors: the track up to its value, the rest of it, the
/// thumb and the thumb's edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderColors {
    pub filled: Color,
    pub track: Color,
    pub thumb: Color,
    pub edge: Color,
}

/// A text's weight: 400 regular, 600 semibold, 700 bold.
pub type Weight = u16;

/// Set in a label's weight: its text is in the theme's monospace family
/// ([`Element::mono`]). Carried with the weight so measuring and drawing
/// pick the face from the one value they already pass.
pub(crate) const MONO: Weight = 0x8000;

/// Set in a weight: its text is italic (a [rich] text's span).
pub(crate) const ITALIC: Weight = 0x4000;

/// Set in a weight: its digits are the font's own proportional ones, for
/// text read as prose ([rich] text, [`Element::proportional`]). Without it
/// they are its tabular figures, each as wide as the others, as all the
/// desktop's interface text is (Fonts::layout).
pub(crate) const PROSE: Weight = 0x2000;

/// A run of [rich] text and how it looks: the words of a paragraph in one
/// style (bold, italic, code, a link's).
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    /// 400 regular, 700 bold.
    pub weight: Weight,
    pub italic: bool,
    /// In the theme's monospace family.
    pub mono: bool,
    /// Its color, else the link color for a link, else the ink of what it is in.
    pub color: Option<Color>,
    /// In the theme's color for text that explains.
    pub dim: bool,
    /// A line through it.
    pub strike: bool,
    /// On a tinted ground with rounded ends (a code span).
    pub boxed: bool,
    /// The link it is part of, by the number [`Element::on_link`] is sent
    /// with: drawn in the accent and underlined, the pointer a hand over it.
    pub link: Option<usize>,
    /// Colored as this kind of code is in the style's syntax palette (a
    /// code block's keywords, strings, comments).
    pub syntax: Option<vergence_syntax::Kind>,
}

impl Span {
    /// Plain text.
    pub fn new(text: impl Into<String>) -> Span {
        Span {
            text: text.into(),
            weight: 400,
            italic: false,
            mono: false,
            color: None,
            dim: false,
            strike: false,
            boxed: false,
            link: None,
            syntax: None,
        }
    }

    /// Its weight with the face marks measuring and drawing read.
    pub(crate) fn face(&self) -> Weight {
        // Rich text is prose (a document's paragraphs): proportional digits.
        (self.weight & !(MONO | ITALIC | PROSE))
            | PROSE
            | if self.mono { MONO } else { 0 }
            | if self.italic { ITALIC } else { 0 }
    }
}

/// [rich] text's spans and size.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rich {
    pub spans: Vec<Span>,
    pub size: Option<f32>,
    /// Broken into lines at its width (else only at its line breaks).
    pub wrap: bool,
    /// A heading of this level (1 to 6), for the meaning tree.
    pub heading: Option<u8>,
    /// Where its lines sit in its width (a table's cells).
    pub align: Align,
}

/// What a [rich] text sends: a link pressed, or the pointer coming over a
/// link (or leaving one: None).
pub(crate) type OnLink<M> = Box<dyn Fn(usize) -> M>;
pub(crate) type OnLinkHover<M> = Box<dyn Fn(Option<usize>) -> M>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Label {
    pub text: String,
    pub size: Option<f32>,
    pub weight: Weight,
    pub color: Option<Color>,
    pub dim: bool,
    pub align: Align,
    pub wrap: bool,
    /// One line, cut with "…" where its place ends (a long file name).
    pub elide: bool,
    /// Cut in its middle instead, its end kept ([`Element::elide_middle`]).
    pub middle: bool,
    /// Cut, it shows its whole text while the pointer rests on it.
    pub tip: bool,
    /// Shown, and told to nobody ([`Element::untold`]).
    pub untold: bool,
}

/// What a [drawing] is told of the pointer or a finger, in its own
/// coordinates. A press holds the drawing's attention until it is let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Touch {
    Press {
        x: f32,
        y: f32,
    },
    Move {
        x: f32,
        y: f32,
        pressed: bool,
    },
    Release {
        x: f32,
        y: f32,
    },
    /// The pointer left, or the system took a finger back.
    Leave,
}

/// An element's part in choosing by a box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct BoxPart {
    pub item: Option<usize>,
    pub touch_handles: bool,
    pub pull_handles: bool,
    pub handle: bool,
}

/// What a box pulled over a scrolling place's items is doing
/// ([`Element::on_box`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Boxing {
    /// The box begins: what was chosen before it is worth keeping, for
    /// `Canceled`.
    Begin,
    /// It now touches these items (their numbers in [`Element::boxed`]).
    Over(Vec<usize>),
    /// Let go; the item it touches that is nearest the pointer.
    Done(Option<usize>),
    /// Escape: the choice is as it was at `Begin`.
    Canceled,
    /// No box: a plain click on the bare ground.
    Ground,
}

pub(crate) type OnBox<M> = Box<dyn Fn(Boxing) -> M>;

/// What a point of a [drawing] is over, for a part of it being chosen (a
/// crop): the toolkit gives the pointer's shape from it
/// ([`Element::part_chooser`]), the same in every app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// Nothing that is there: a press marks out a new part (the crosshair).
    Outside,
    /// The part itself: a press takes hold of it to move it (the open hand,
    /// closed while it is moved).
    Inside,
    /// The part's edges here, one or two (a corner): a press takes hold of
    /// them to pull them (their arrows).
    Edge(vergence_ui::Edges),
    /// Nothing to choose here (the arrow).
    Nothing,
}

impl Over {
    /// The pointer's shape over it, and while it is held (pressed and moved).
    pub fn cursor(self, held: bool) -> vergence_ui::Cursor {
        use vergence_ui::Cursor;
        match self {
            Over::Outside => Cursor::Crosshair,
            Over::Inside if held => Cursor::Grabbing,
            Over::Inside => Cursor::Grab,
            Over::Edge(e) if e == vergence_ui::Edges::default() => Cursor::Default,
            Over::Edge(e) => Cursor::Resize(e),
            Over::Nothing => Cursor::Default,
        }
    }
}

/// How a picture fills its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// All of it, as large as fits; the rest of the place is left.
    #[default]
    Contain,
    /// The whole place, the picture's edges cut off as needed.
    Cover,
    /// Stretched to the place.
    Stretch,
}

pub(crate) type Draw = Box<dyn Fn(&mut Scene, &mut Fonts, Rect, &Theme)>;
pub(crate) type OnTouch<M> = Box<dyn Fn(Touch) -> Option<M>>;
pub(crate) type Chooser = Box<dyn Fn(f32, f32) -> Over>;
/// The places of a [drawing] that have a tip, and its words: filled by the
/// drawing as it draws (in the window's coordinates, as it is given them) and
/// read by the toolkit as the pointer rests, so the program hears nothing of a
/// pointer passing over ([`Element::tips`]).
pub type Tips = std::rc::Rc<std::cell::RefCell<Vec<(Rect, String)>>>;
/// How a [grid] fills its width: for a width, its columns and each cell's
/// width and height.
pub(crate) type GridFit = Box<dyn Fn(f32) -> (usize, f32, f32)>;
/// A [grid]'s cell: built for its number and its width, only when in view.
pub(crate) type GridBuild<M> = std::rc::Rc<dyn Fn(usize, f32) -> Element<M>>;

/// An element's edge ([`Element::drop_line`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// What is under a drag: the place's message ([`Element::on_drop`]), and how
/// far across and down it the pointer is (0 to 1), for a drop between two
/// items or into one.
#[derive(Debug, Clone, PartialEq)]
pub struct DropOn<M> {
    pub message: M,
    pub across: f32,
    pub down: f32,
}

pub(crate) enum Kind<M> {
    Space,
    Rule {
        color: Option<Color>,
        thickness: f32,
    },
    Label(Label),
    Panel {
        child: Box<Element<M>>,
        padding: Padding,
        fill: Option<Color>,
        edge: Option<(Color, f32)>,
        radius: f32,
        align_x: Align,
        align_y: Align,
        /// What its child draws outside it is cut off ([`Element::clip`]).
        clip: bool,
    },
    Button {
        child: Box<Element<M>>,
        padding: Padding,
        on_press: Option<M>,
        look: ButtonLook,
        on_drag: Option<M>,
    },
    Row {
        children: Vec<Element<M>>,
        spacing: f32,
        align: Align,
        wrap: bool,
        padding: Padding,
    },
    Column {
        children: Vec<Element<M>>,
        spacing: f32,
        align: Align,
        padding: Padding,
    },
    Stack {
        children: Vec<Element<M>>,
    },
    Switch {
        on: bool,
        on_toggle: Option<Box<dyn Fn(bool) -> M>>,
    },
    Slider {
        min: f32,
        max: f32,
        step: f32,
        value: f32,
        marks: Vec<f32>,
        stops: bool,
        colors: Option<SliderColors>,
        on_change: Option<Box<dyn Fn(f32) -> M>>,
        on_release: Option<M>,
    },
    Field {
        value: String,
        placeholder: String,
        secret: bool,
        /// A secret all the same, but shown ([`Element::untold`]).
        seen: bool,
        autofocus: bool,
        on_input: Option<Box<dyn Fn(String) -> M>>,
        on_submit: Option<M>,
        /// No ground, shade or border of its own ([`Element::bare`]).
        bare: bool,
        /// A place to search ([`Element::search`]).
        search: bool,
    },
    Choice {
        options: Vec<String>,
        selected: Option<usize>,
        placeholder: String,
        on_select: Option<Box<dyn Fn(usize) -> M>>,
        /// The least width ([`Element::width`] with a fixed length): a
        /// choice is never narrower than its longest option, so a fixed
        /// width that would cut one short is only where it starts.
        least: f32,
    },
    Scroll {
        child: Box<Element<M>>,
        /// Side to side rather than up and down.
        across: bool,
    },
    Grid {
        count: usize,
        fit: GridFit,
        gap: (f32, f32),
        build: GridBuild<M>,
        /// A full-width element after the row holding an item: the item, its
        /// height, itself.
        after: Option<(usize, f32, Box<Element<M>>)>,
    },
    Picture {
        image: Arc<Image>,
        fit: Fit,
        radius: f32,
        opacity: f32,
    },
    Drawing {
        draw: Draw,
        on_touch: Option<OnTouch<M>>,
        cursor: Option<vergence_ui::Cursor>,
        chooser: Option<Chooser>,
        tips: Option<Tips>,
    },
    /// A web view (web milestone 2): a region of the window vergence-web fills.
    Web {
        view: crate::web::WebView,
    },
    /// A region of the window a program of the app's choosing fills (region.rs).
    Region {
        region: crate::region::Region,
    },
    Area {
        doc: crate::textarea::TextDoc,
        on_change: Option<M>,
        autofocus: bool,
    },
    Rich {
        rich: Rich,
        on_link: Option<OnLink<M>>,
        on_hover: Option<OnLinkHover<M>>,
        on_double: Option<M>,
    },
}

/// One piece of a window: built from the program's state each time it
/// changes, laid out and drawn by [`crate::Ui`].
pub struct Element<M> {
    pub(crate) kind: Kind<M>,
    pub(crate) width: Length,
    pub(crate) height: Length,
    pub(crate) max_width: Option<f32>,
    pub(crate) key: Option<u64>,
    pub(crate) name: Option<String>,
    /// What it shows now, for the meaning tree, where it is a drawing
    /// ([`Element::value`]): "Page 3 of 253".
    pub(crate) value: Option<String>,
    pub(crate) reveal: bool,
    /// Drawn and taking the pointer only while the pointer is on the button
    /// it sits in ([`Element::shown_on_hover`]).
    pub(crate) hover_only: bool,
    /// The button Enter presses in a dialog ([`Element::takes_enter`]).
    pub(crate) takes_enter: bool,
    /// The pointer over it, if not the usual (a button that is a link: the hand).
    pub(crate) pointer: Option<vergence_ui::Cursor>,
    /// Sent on a right click (or a touch held) on it or on anything inside it
    /// that has none of its own: a list row's menu, the ground's menu.
    pub(crate) on_menu: Option<M>,
    /// The same menu by holding the button down ([`Element::menu_on_hold`]).
    pub(crate) menu_on_hold: bool,
    /// What a drag over it is told ([`Element::on_drop`]).
    pub(crate) on_drop: Option<M>,
    /// The edge a drop would land at ([`Element::drop_line`]).
    pub(crate) drop_line: Option<Edge>,
    /// What a box pulled over its items sends ([`Element::on_box`]).
    pub(crate) on_box: Option<OnBox<M>>,
    /// Its part in a box and in being pulled ([`Element::boxed`]).
    pub(crate) boxed: BoxPart,
    /// How opaque it is with everything in it ([`Element::opacity`]).
    pub(crate) fade: f32,
    /// The colors it and everything in it are drawn in ([`Element::themed`]).
    pub(crate) theme: Option<Arc<Theme>>,
    /// What it draws, blurred by this many points ([`Element::blur`]).
    pub(crate) blur: f32,
    /// Stands over the window's web views ([`Element::over_pages`]).
    pub(crate) over: bool,
}

impl<M: 'static> Element<M> {
    /// The same element, its messages turned into another window's by `f`:
    /// parts built for one program shown in another's (an app's own rows in
    /// its settings window, `prefs`).
    pub fn map<N: 'static>(self, f: impl Fn(M) -> N + 'static) -> Element<N> {
        let f: std::rc::Rc<dyn Fn(M) -> N> = std::rc::Rc::new(f);
        self.map_rc(&f)
    }

    fn map_rc<N: 'static>(self, f: &std::rc::Rc<dyn Fn(M) -> N>) -> Element<N> {
        let one = |m: Option<M>| m.map(|m| f(m));
        let boxed = |e: Box<Element<M>>| Box::new(e.map_rc(f));
        let all = |v: Vec<Element<M>>| v.into_iter().map(|e| e.map_rc(f)).collect::<Vec<_>>();
        let kind = match self.kind {
            Kind::Space => Kind::Space,
            Kind::Rule { color, thickness } => Kind::Rule { color, thickness },
            Kind::Label(l) => Kind::Label(l),
            Kind::Panel { child, padding, fill, edge, radius, align_x, align_y, clip } => {
                Kind::Panel { child: boxed(child), padding, fill, edge, radius, align_x, align_y, clip }
            }
            Kind::Button { child, padding, on_press, look, on_drag } => {
                Kind::Button { child: boxed(child), padding, on_press: one(on_press), look, on_drag: one(on_drag) }
            }
            Kind::Row { children, spacing, align, wrap, padding } => {
                Kind::Row { children: all(children), spacing, align, wrap, padding }
            }
            Kind::Column { children, spacing, align, padding } => {
                Kind::Column { children: all(children), spacing, align, padding }
            }
            Kind::Stack { children } => Kind::Stack { children: all(children) },
            Kind::Switch { on, on_toggle } => Kind::Switch {
                on,
                on_toggle: on_toggle.map(|g| {
                    let f = f.clone();
                    Box::new(move |b| f(g(b))) as Box<dyn Fn(bool) -> N>
                }),
            },
            Kind::Slider { min, max, step, value, marks, stops, colors, on_change, on_release } => Kind::Slider {
                min,
                max,
                step,
                value,
                marks,
                stops,
                colors,
                on_change: on_change.map(|g| {
                    let f = f.clone();
                    Box::new(move |v| f(g(v))) as Box<dyn Fn(f32) -> N>
                }),
                on_release: one(on_release),
            },
            Kind::Field { value, placeholder, secret, seen, autofocus, on_input, on_submit, bare, search } => {
                Kind::Field {
                    value,
                    placeholder,
                    secret,
                    seen,
                    autofocus,
                    on_input: on_input.map(|g| {
                        let f = f.clone();
                        Box::new(move |t| f(g(t))) as Box<dyn Fn(String) -> N>
                    }),
                    on_submit: one(on_submit),
                    bare,
                    search,
                }
            }
            Kind::Choice { options, selected, placeholder, on_select, least } => Kind::Choice {
                options,
                selected,
                placeholder,
                least,
                on_select: on_select.map(|g| {
                    let f = f.clone();
                    Box::new(move |i| f(g(i))) as Box<dyn Fn(usize) -> N>
                }),
            },
            Kind::Scroll { child, across } => Kind::Scroll { child: boxed(child), across },
            Kind::Grid { count, fit, gap, build, after } => {
                let f2 = f.clone();
                Kind::Grid {
                    count,
                    fit,
                    gap,
                    build: std::rc::Rc::new(move |i, w| build(i, w).map_rc(&f2)),
                    after: after.map(|(i, h, e)| (i, h, boxed(e))),
                }
            }
            Kind::Picture { image, fit, radius, opacity } => Kind::Picture { image, fit, radius, opacity },
            Kind::Drawing { draw, on_touch, cursor, chooser, tips } => Kind::Drawing {
                draw,
                on_touch: on_touch.map(|g| {
                    let f = f.clone();
                    Box::new(move |t| g(t).map(|m| f(m))) as OnTouch<N>
                }),
                cursor,
                chooser,
                tips,
            },
            Kind::Web { view } => Kind::Web { view },
            Kind::Region { region } => Kind::Region { region },
            Kind::Area { doc, on_change, autofocus } => Kind::Area { doc, on_change: one(on_change), autofocus },
            Kind::Rich { rich, on_link, on_hover, on_double } => Kind::Rich {
                rich,
                on_double: one(on_double),
                on_link: on_link.map(|g| {
                    let f = f.clone();
                    Box::new(move |k| f(g(k))) as OnLink<N>
                }),
                on_hover: on_hover.map(|g| {
                    let f = f.clone();
                    Box::new(move |k| f(g(k))) as OnLinkHover<N>
                }),
            },
        };
        Element {
            kind,
            width: self.width,
            height: self.height,
            max_width: self.max_width,
            key: self.key,
            name: self.name,
            value: self.value,
            reveal: self.reveal,
            hover_only: self.hover_only,
            takes_enter: self.takes_enter,
            pointer: self.pointer,
            on_menu: one(self.on_menu),
            menu_on_hold: self.menu_on_hold,
            on_drop: one(self.on_drop),
            drop_line: self.drop_line,
            on_box: self.on_box.map(|g| {
                let f = f.clone();
                Box::new(move |b| f(g(b))) as OnBox<N>
            }),
            boxed: self.boxed,
            fade: self.fade,
            theme: self.theme,
            blur: self.blur,
            over: self.over,
        }
    }
}

impl<M> Element<M> {
    pub(crate) fn new(kind: Kind<M>, width: Length, height: Length) -> Element<M> {
        Element {
            kind,
            width,
            height,
            max_width: None,
            key: None,
            name: None,
            value: None,
            reveal: false,
            hover_only: false,
            takes_enter: false,
            pointer: None,
            on_menu: None,
            menu_on_hold: false,
            on_drop: None,
            drop_line: None,
            on_box: None,
            boxed: BoxPart::default(),
            fade: 1.0,
            theme: None,
            blur: 0.0,
            over: false,
        }
    }

    /// Drawn in the colors of `theme`, with everything in it, instead of the
    /// window's: a part on a ground of the other style (a dark frame around
    /// a light page). Its sizes and fonts stay the window's.
    pub fn themed(mut self, theme: &Theme) -> Self {
        self.theme = Some(Arc::new(theme.clone()));
        self
    }

    /// What it draws, and everything in it, blurred by `radius` points and
    /// cut to its place (a Gaussian, the radius as Skia's and so the Avalonia
    /// apps': AlbumWall's tracks behind the lyrics). Bus v43.
    pub fn blur(mut self, radius: f32) -> Self {
        self.blur = if radius.is_finite() { radius.clamp(0.0, vergence_scene::MAX_BLUR) } else { 0.0 };
        self
    }

    /// A choice given a fixed width keeps it as its least and sizes itself
    /// to its longest option past that (within the room it has): a choice
    /// never shows one of its options cut short.
    pub fn width(mut self, width: Length) -> Self {
        if let (Kind::Choice { least, .. }, Length::Fixed(w)) = (&mut self.kind, width) {
            *least = w;
            self.width = Length::Shrink;
            return self;
        }
        self.width = width;
        self
    }

    pub fn height(mut self, height: Length) -> Self {
        self.height = height;
        self
    }

    /// Scrolled into view in the scrolling place it is in when it first
    /// appears, or when the mark moves to it from another (a list's chosen
    /// row moved with the keys, the thumbnail of the picture shown).
    pub fn keep_in_view(mut self) -> Self {
        self.reveal = true;
        self
    }

    /// Drawn, and clicked, only while the pointer is on the button it sits
    /// in: a list row's own buttons (the Trash's Put Back and Delete
    /// Forever), so a long list does not read as a column of buttons. It
    /// keeps its room either way, so nothing moves when it shows. A touch
    /// screen has no hover: show it always on the row that is chosen.
    pub fn shown_on_hover(mut self) -> Self {
        self.hover_only = true;
        self
    }

    /// The button Enter presses in a dialog when no control has the
    /// keyboard: the safe answer (Cancel, Keep editing, Close) or Save,
    /// never the one that loses work or ends something; that one takes a
    /// press of its own. It is the accented button.
    pub fn takes_enter(mut self) -> Self {
        self.takes_enter = true;
        self
    }

    /// Laid over a web view (a panel opened from a browser's toolbar over
    /// the page): the server sends the pointer over it to the window, not to
    /// the page beneath it, as it would for anything else drawn there. The
    /// native road only.
    pub fn over_pages(mut self) -> Self {
        self.over = true;
        self
    }

    /// Never wider than this, however much room there is.
    pub fn max_width(mut self, w: f32) -> Self {
        self.max_width = Some(w);
        self
    }

    /// Tells this element from its neighbors when a list of them changes,
    /// so what it remembers (focus, hover) stays with it, not with its place.
    pub fn key(mut self, key: u64) -> Self {
        self.key = Some(key);
        self
    }

    /// The message a right click on it sends (or a touch held on it): the
    /// innermost element under the pointer that has one sends it, so a row
    /// gets its own menu and the ground around the rows the ground's. The
    /// program places its menu where the press was ([`crate::Program::saw`]).
    pub fn on_menu(mut self, message: M) -> Self {
        self.on_menu = Some(message);
        self
    }

    /// A button whose menu ([`Element::on_menu`]) also opens when it is held
    /// down with the pointer for half a second (letting go then presses
    /// nothing), and from the keyboard by Down or the Menu key while it has
    /// the focus: a browser's Back. `Window::from` says where the button is.
    pub fn menu_on_hold(mut self) -> Self {
        self.menu_on_hold = true;
        self
    }

    /// A place things are dropped: `message` says which place, to
    /// [`crate::Program::drag_over_on`] and `dropped_on` (nothing sends it).
    /// Without one, an element's menu message says it. On a list's or a bar's
    /// ground, it is the ground's own place; a point just beside an item in
    /// it (the gap between two) is still the item's.
    pub fn on_drop(mut self, message: M) -> Self {
        self.on_drop = Some(message);
        self
    }

    /// On a scrolling place: its items ([`Element::boxed`]) are chosen by
    /// pulling a box over them, begun on the bare ground between them (or on
    /// a part of one that does not pull it: [`Element::pulled_by_handles`]).
    /// The toolkit draws the box, scrolls at the edges and takes Escape; the
    /// pointer only, since a finger scrolls.
    pub fn on_box(mut self, f: impl Fn(Boxing) -> M + 'static) -> Self {
        self.on_box = Some(Box::new(f));
        self
    }

    /// Item `k` of the scrolling place's box: chosen when the box touches it
    /// anywhere (a list's row).
    pub fn boxed(mut self, k: usize) -> Self {
        self.boxed.item = Some(k);
        self
    }

    /// The same, but only when the box touches one of its handles
    /// ([`Element::handle`]): an icon's cell is mostly ground.
    pub fn boxed_by_handles(mut self, k: usize) -> Self {
        self.boxed.item = Some(k);
        self.boxed.touch_handles = true;
        self
    }

    /// A button pulled away ([`Element::on_drag`]) only by its handles: pulled
    /// by the rest of it, a box begins. A full list has no other ground.
    pub fn pulled_by_handles(mut self) -> Self {
        self.boxed.pull_handles = true;
        self
    }

    /// A handle of the button around it: its mark, or its name (a label's
    /// words only, not the empty room after them).
    pub fn handle(mut self) -> Self {
        self.boxed.handle = true;
        self
    }

    /// A line along this edge, in front of everything: what is being dragged
    /// would land there, between this element and the next.
    pub fn drop_line(mut self, edge: Option<Edge>) -> Self {
        self.drop_line = edge;
        self
    }

    /// Its name to a screen reader, voice and automation, where its text
    /// does not say it (a color swatch, a button that shows a symbol).
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// What a drawing shows now, to a screen reader, an agent and the
    /// magnifier ("Page 3 of 253"); its name says what it is.
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    fn label_mut(&mut self) -> Option<&mut Label> {
        match &mut self.kind {
            Kind::Label(l) => Some(l),
            _ => None,
        }
    }

    /// A label's size, or a rich text's, in reference units to the em (the
    /// theme's otherwise).
    pub fn size(mut self, size: f32) -> Self {
        match &mut self.kind {
            Kind::Label(l) => l.size = Some(size),
            Kind::Rich { rich, .. } => rich.size = Some(size),
            _ => {}
        }
        self
    }

    /// A rich text broken into lines only where it has line breaks (a code
    /// block, scrolled sideways rather than wrapped).
    pub fn unwrapped(mut self) -> Self {
        if let Kind::Rich { rich, .. } = &mut self.kind {
            rich.wrap = false;
        }
        self
    }

    /// A rich text that is a heading of `level` (1 to 6), for the meaning
    /// tree: its size and weight are its spans' and [`Element::size`]'s.
    pub fn heading(mut self, level: u8) -> Self {
        if let Kind::Rich { rich, .. } = &mut self.kind {
            rich.heading = Some(level.clamp(1, 6));
        }
        self
    }

    /// What a rich text's links send when one is pressed: the number in
    /// its spans' `link`.
    pub fn on_link(mut self, f: impl Fn(usize) -> M + 'static) -> Self {
        if let Kind::Rich { on_link, .. } = &mut self.kind {
            *on_link = Some(Box::new(f));
        }
        self
    }

    /// What a rich text sends when it is double-clicked (not on a link): a
    /// preview's paragraph showing where it is in the source.
    pub fn on_double_click(mut self, message: M) -> Self {
        if let Kind::Rich { on_double, .. } = &mut self.kind {
            *on_double = Some(message);
        }
        self
    }

    /// What a rich text sends when the pointer comes over one of its links
    /// (Some) or leaves it (None): a status line showing where it goes.
    pub fn on_link_hover(mut self, f: impl Fn(Option<usize>) -> M + 'static) -> Self {
        if let Kind::Rich { on_hover, .. } = &mut self.kind {
            *on_hover = Some(Box::new(f));
        }
        self
    }

    pub fn weight(mut self, weight: Weight) -> Self {
        if let Some(l) = self.label_mut() {
            // Monospace stays monospace, and prose prose, whatever its weight.
            l.weight = (l.weight & (MONO | PROSE)) | (weight & !(MONO | PROSE));
        }
        self
    }

    /// A label's color (else the ink of what it is in), a rule's, a panel's ground.
    pub fn color(mut self, color: Color) -> Self {
        match &mut self.kind {
            Kind::Label(l) => l.color = Some(color),
            Kind::Rule { color: c, .. } => *c = Some(color),
            Kind::Panel { fill, .. } => *fill = Some(color),
            _ => {}
        }
        self
    }

    /// A field to search with: a magnifying glass at its start, so it reads
    /// as a place to type what to look for before it has the keyboard (a
    /// plain field with gray words in it read as a label).
    pub fn search(mut self) -> Self {
        if let Kind::Field { search, .. } = &mut self.kind {
            *search = true;
        }
        self
    }

    /// A field with no ground, shade or border of its own: the program frames
    /// it, with what belongs inside (Navigate's address field, the zoom and
    /// the star in the same frame). Its text, caret and selection as any.
    pub fn bare(mut self) -> Self {
        if let Kind::Field { bare, .. } = &mut self.kind {
            *bare = true;
        }
        self
    }

    /// A label in the theme's color for text that explains.
    /// A label in the theme's monospace family, for data read as data: a
    /// path, a time code, a count, a tag's stored name.
    pub fn mono(mut self) -> Self {
        if let Some(l) = self.label_mut() {
            l.weight |= MONO;
        }
        self
    }

    /// A label read as prose: its digits the font's own proportional ones,
    /// where a number sits among words in a paragraph. Every other label's
    /// are tabular, so numbers one under another line up and a counting
    /// clock keeps still.
    pub fn proportional(mut self) -> Self {
        if let Some(l) = self.label_mut() {
            l.weight |= PROSE;
        }
        self
    }

    pub fn dim(mut self) -> Self {
        if let Some(l) = self.label_mut() {
            l.dim = true;
        }
        self
    }

    /// A label broken into lines at its width; a row's children carried
    /// on to a new line where they do not fit (a grid of tiles).
    /// A label kept to one line, cut with "…" where its place ends.
    pub fn elide(mut self) -> Self {
        if let Kind::Label(l) = &mut self.kind {
            l.elide = true;
        }
        self
    }

    /// As [`Element::elide`], cut in its middle: for a file's name, whose
    /// end tells it from others and holds its extension.
    pub fn elide_middle(mut self) -> Self {
        if let Kind::Label(l) = &mut self.kind {
            l.elide = true;
            l.middle = true;
        }
        self
    }

    pub fn wrap(mut self) -> Self {
        match &mut self.kind {
            Kind::Label(l) => l.wrap = true,
            Kind::Row { wrap, .. } => *wrap = true,
            _ => {}
        }
        self
    }

    /// A label's lines within its width; a row's children across its
    /// height; a column's across its width; a panel's child both ways.
    pub fn align(mut self, align: Align) -> Self {
        match &mut self.kind {
            Kind::Label(l) => l.align = align,
            Kind::Rich { rich, .. } => rich.align = align,
            Kind::Row { align: a, .. } | Kind::Column { align: a, .. } => *a = align,
            Kind::Panel { align_x, align_y, .. } => (*align_x, *align_y) = (align, align),
            _ => {}
        }
        self
    }

    /// A panel cuts off what its child draws outside it, and nothing there
    /// can be pressed: a bar that slides in from behind another (AlbumWall's
    /// play bar), a panel shown growing from nothing.
    pub fn clip(mut self) -> Self {
        if let Kind::Panel { clip, .. } = &mut self.kind {
            *clip = true;
        }
        self
    }

    /// A panel's child across, leaving it as it was up and down.
    pub fn align_x(mut self, align: Align) -> Self {
        if let Kind::Panel { align_x, .. } = &mut self.kind {
            *align_x = align;
        }
        self
    }

    pub fn align_y(mut self, align: Align) -> Self {
        if let Kind::Panel { align_y, .. } = &mut self.kind {
            *align_y = align;
        }
        self
    }

    pub fn spacing(mut self, spacing: f32) -> Self {
        if let Kind::Row { spacing: s, .. } | Kind::Column { spacing: s, .. } = &mut self.kind {
            *s = spacing;
        }
        self
    }

    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        if let Kind::Panel { padding: p, .. }
        | Kind::Button { padding: p, .. }
        | Kind::Row { padding: p, .. }
        | Kind::Column { padding: p, .. } = &mut self.kind
        {
            *p = padding.into();
        }
        self
    }

    /// A panel's edge: its color and width.
    pub fn edge(mut self, color: Color, width: f32) -> Self {
        if let Kind::Panel { edge, .. } = &mut self.kind {
            *edge = Some((color, width));
        }
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        if let Kind::Panel { radius: r, .. } | Kind::Picture { radius: r, .. } = &mut self.kind {
            *r = radius;
        }
        self
    }

    /// What a button sends when it is pressed. A button without one is off.
    /// What pulling it away sends (the pointer moved a few points with the
    /// button held on it): the start of a drag; it is then not pressed.
    pub fn on_drag(mut self, message: M) -> Self {
        if let Kind::Button { on_drag, .. } = &mut self.kind {
            *on_drag = Some(message);
        }
        self
    }

    pub fn on_press(mut self, message: M) -> Self {
        if let Kind::Button { on_press, .. } = &mut self.kind {
            *on_press = Some(message);
        }
        self
    }

    /// What pressing it sends, if `on` (otherwise it cannot be pressed).
    pub fn on_press_if(self, on: bool, message: M) -> Self {
        if on { self.on_press(message) } else { self }
    }

    pub fn look(mut self, look: ButtonLook) -> Self {
        if let Kind::Button { look: l, .. } = &mut self.kind {
            *l = look;
        }
        self
    }

    /// What a slider sends when it is let go (after its last change).
    pub fn on_release(mut self, message: M) -> Self {
        if let Kind::Slider { on_release, .. } = &mut self.kind {
            *on_release = Some(message);
        }
        self
    }

    /// A slider's step (0: any value).
    pub fn step(mut self, step: f32) -> Self {
        if let Kind::Slider { step: s, .. } = &mut self.kind {
            *s = step.max(0.0);
        }
        self
    }

    /// Values a slider marks under its track (and its thumb settles on
    /// when let go near one).
    pub fn marks(mut self, marks: Vec<f32>) -> Self {
        if let Kind::Slider { marks: m, .. } = &mut self.kind {
            *m = marks;
        }
        self
    }

    /// A slider that stops only at its marks: dragged it lands on the
    /// nearest, and the arrow keys go from one mark to the next.
    pub fn stops_only(mut self) -> Self {
        if let Kind::Slider { stops, .. } = &mut self.kind {
            *stops = true;
        }
        self
    }

    /// A slider in the program's own colors (AlbumWall's seek bar, dark on
    /// the light tone taken from a cover), not the theme's accent.
    pub fn slider_colors(mut self, colors: SliderColors) -> Self {
        if let Kind::Slider { colors: c, .. } = &mut self.kind {
            *c = Some(colors);
        }
        self
    }

    /// The text a field shows while it is empty, or a choice while none is chosen.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        if let Kind::Field { placeholder, .. } | Kind::Choice { placeholder, .. } = &mut self.kind {
            *placeholder = text.into();
        }
        self
    }

    /// What a field sends when Enter is pressed in it.
    pub fn on_submit(mut self, message: M) -> Self {
        if let Kind::Field { on_submit, .. } = &mut self.kind {
            *on_submit = Some(message);
        }
        self
    }

    /// A field whose text is never shown, copied or told (Contract 3):
    /// a password's.
    pub fn secret(mut self) -> Self {
        if let Kind::Field { secret, .. } = &mut self.kind {
            *secret = true;
        }
        self
    }

    /// A label or a field with a secret in plain sight: drawn as any other,
    /// and otherwise a [secret](Element::secret). Nothing of it is copied,
    /// told to an agent, or looked up in the dictionary. (A text area's:
    /// [`crate::AreaOptions::untold`].)
    pub fn untold(mut self) -> Self {
        match &mut self.kind {
            Kind::Label(l) => l.untold = true,
            Kind::Field { secret, seen, .. } => (*secret, *seen) = (true, true),
            _ => {}
        }
        self
    }

    /// A field that takes the keyboard when it first appears (a password
    /// asked for in a page): typing goes there without a click first.
    pub fn autofocus(mut self) -> Self {
        match &mut self.kind {
            Kind::Field { autofocus, .. } | Kind::Area { autofocus, .. } => *autofocus = true,
            _ => {}
        }
        self
    }

    /// How a picture fills its place.
    pub fn fit(mut self, fit: Fit) -> Self {
        if let Kind::Picture { fit: f, .. } = &mut self.kind {
            *f = fit;
        }
        self
    }

    /// How opaque it is, 0 to 1, with everything in it: a picture's own
    /// opacity, anything else's colors faded (once a picture's
    /// only: AlbumWall's panel contents never faded in as meant).
    pub fn opacity(mut self, opacity: f32) -> Self {
        let opacity = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { 1.0 };
        if let Kind::Picture { opacity: o, .. } = &mut self.kind {
            *o = opacity;
        } else {
            self.fade *= opacity;
        }
        self
    }

    /// Adds a child to a row, a column or a stack.
    pub fn push(mut self, child: Element<M>) -> Self {
        if let Kind::Row { children, .. } | Kind::Column { children, .. } | Kind::Stack { children } = &mut self.kind {
            children.push(child);
        }
        self
    }
}

/// Nothing: room, as much as it is given.
pub fn space<M>() -> Element<M> {
    Element::new(Kind::Space, Length::Shrink, Length::Shrink)
}

/// A line across a column, or down a row: the theme's line color, one unit.
pub fn rule<M>() -> Element<M> {
    Element::new(Kind::Rule { color: None, thickness: 1.0 }, Length::FILL, Length::Fixed(1.0))
}

/// A line down a row.
pub fn vrule<M>() -> Element<M> {
    Element::new(Kind::Rule { color: None, thickness: 1.0 }, Length::Fixed(1.0), Length::FILL)
}

/// Text: one line unless it [wraps](Element::wrap).
pub fn label<M>(text: impl Into<String>) -> Element<M> {
    Element::new(
        Kind::Label(Label {
            text: text.into(),
            size: None,
            weight: 400,
            color: None,
            dim: false,
            align: Align::Start,
            wrap: false,
            elide: false,
            middle: false,
            tip: false,
            untold: false,
        }),
        Length::Shrink,
        Length::Shrink,
    )
}

/// Text in runs of different styles, broken into lines at its width as
/// one: a paragraph with bold and italic words, code and links in it.
/// `"\n"` in a span breaks the line.
pub fn rich<M>(spans: Vec<Span>) -> Element<M> {
    Element::new(
        Kind::Rich {
            rich: Rich { spans, size: None, wrap: true, heading: None, align: Align::Start },
            on_link: None,
            on_hover: None,
            on_double: None,
        },
        Length::Shrink,
        Length::Shrink,
    )
}

/// A box around one child: a ground, an edge, rounded corners, padding.
pub fn panel<M>(child: Element<M>) -> Element<M> {
    Element::new(
        Kind::Panel {
            child: Box::new(child),
            padding: Padding::default(),
            fill: None,
            edge: None,
            radius: vergence_look::RADIUS,
            align_x: Align::Start,
            align_y: Align::Start,
            clip: false,
        },
        Length::Shrink,
        Length::Shrink,
    )
}

/// Something to press, around any child (usually a label).
pub fn button<M>(child: Element<M>) -> Element<M> {
    Element::new(
        Kind::Button {
            child: Box::new(child),
            padding: Padding::hv(5.0, 14.0),
            on_press: None,
            look: ButtonLook::Normal,
            on_drag: None,
        },
        Length::Shrink,
        Length::Shrink,
    )
}

/// The box of a check box or radio button, and the room from its left
/// edge to its words.
pub(crate) const CHECK_BOX: f32 = 16.0;
pub(crate) const CHECK_GAP: f32 = 8.0;

/// A check box with its words: pressing either changes it. The program
/// gives it `on_press` (what it sends: the box's new state is `!on`).
/// Where a page has many settings the words carry them better than a
/// switch at the far side of a row (AlbumWall's preferences, laid out as
/// the Avalonia app's).
pub fn checkbox<M>(on: bool, words: impl Into<String>) -> Element<M> {
    toggle(ButtonLook::Check(on), words.into())
}

/// One choice of several, with its words; pressing it chooses it (an
/// already chosen one sends nothing). The program gives it `on_press`.
pub fn radio<M>(on: bool, words: impl Into<String>) -> Element<M> {
    toggle(ButtonLook::Radio(on), words.into())
}

fn toggle<M>(look: ButtonLook, words: String) -> Element<M> {
    Element::new(
        Kind::Button {
            child: Box::new(label(words)),
            padding: Padding { top: 2.0, right: 4.0, bottom: 2.0, left: CHECK_BOX + CHECK_GAP },
            on_press: None,
            look,
            on_drag: None,
        },
        Length::Shrink,
        Length::Shrink,
    )
}

/// Children side by side.
pub fn row<M>(children: Vec<Element<M>>) -> Element<M> {
    Element::new(
        Kind::Row { children, spacing: 0.0, align: Align::Start, wrap: false, padding: Padding::default() },
        Length::Shrink,
        Length::Shrink,
    )
}

/// Children one under another.
pub fn column<M>(children: Vec<Element<M>>) -> Element<M> {
    Element::new(
        Kind::Column { children, spacing: 0.0, align: Align::Start, padding: Padding::default() },
        Length::Shrink,
        Length::Shrink,
    )
}

/// Children over one another, the last in front, each the stack's size.
pub fn stack<M>(children: Vec<Element<M>>) -> Element<M> {
    Element::new(Kind::Stack { children }, Length::Shrink, Length::Shrink)
}

/// On or off. Without `on_toggle` it is off and cannot be changed.
pub fn switch<M>(on: bool, on_toggle: impl Fn(bool) -> M + 'static) -> Element<M> {
    Element::new(
        Kind::Switch { on, on_toggle: Some(Box::new(on_toggle)) },
        Length::Fixed(SWITCH_W),
        Length::Fixed(SWITCH_H),
    )
}

pub(crate) const SWITCH_W: f32 = 36.0;
pub(crate) const SWITCH_H: f32 = 20.0;
pub(crate) const SLIDER_H: f32 = 20.0;
/// A field's and a choice's height: text of 13 with room above and below
/// (roomy enough to read as a place to type at a glance).
pub(crate) const FIELD_PAD_V: f32 = 8.0;
pub(crate) const FIELD_PAD_H: f32 = 12.0;
/// A field's corners: a little rounder than a button's.
pub(crate) const FIELD_RADIUS: f32 = 6.0;

/// A value from `min` to `max`, dragged, clicked or moved with the keys.
pub fn slider<M>(min: f32, max: f32, value: f32, on_change: impl Fn(f32) -> M + 'static) -> Element<M> {
    let (min, max) = if max > min { (min, max) } else { (min, min + 1.0) };
    Element::new(
        Kind::Slider {
            min,
            max,
            step: 0.0,
            value: value.clamp(min, max),
            marks: Vec::new(),
            stops: false,
            colors: None,
            on_change: Some(Box::new(on_change)),
            on_release: None,
        },
        Length::Fixed(200.0),
        Length::Fixed(SLIDER_H),
    )
}

/// One line of text to type into. The field sends its whole text after
/// each change; the program keeps it and gives it back in `value`.
pub fn field<M>(value: impl Into<String>, on_input: impl Fn(String) -> M + 'static) -> Element<M> {
    Element::new(
        Kind::Field {
            value: value.into(),
            placeholder: String::new(),
            secret: false,
            seen: false,
            autofocus: false,
            on_input: Some(Box::new(on_input)),
            on_submit: None,
            bare: false,
            search: false,
        },
        Length::FILL,
        Length::Shrink,
    )
}

/// One of a list: a button showing the chosen one, opening the list.
pub fn choice<M>(
    options: Vec<String>,
    selected: Option<usize>,
    on_select: impl Fn(usize) -> M + 'static,
) -> Element<M> {
    let selected = selected.filter(|i| *i < options.len());
    Element::new(
        Kind::Choice {
            options,
            selected,
            placeholder: String::new(),
            on_select: Some(Box::new(on_select)),
            least: 0.0,
        },
        Length::Shrink,
        Length::Shrink,
    )
}

/// One child, taller than its place, moved up and down within it
/// ([`Element::across`]: wider, moved side to side).
pub fn scroll<M>(child: Element<M>) -> Element<M> {
    Element::new(Kind::Scroll { child: Box::new(child), across: false }, Length::FILL, Length::FILL)
}

/// A picture already decoded (decoding is done away from the window's
/// thread: whitepaper §6.10, isolation). Its size is its own in pixels,
/// as reference units, unless given.
pub fn picture<M>(image: Arc<Image>) -> Element<M> {
    let (w, h) = (image.width as f32, image.height as f32);
    Element::new(
        Kind::Picture { image, fit: Fit::Contain, radius: 0.0, opacity: 1.0 },
        Length::Fixed(w),
        Length::Fixed(h),
    )
}

/// Many cells in rows, of which only those in view are built (a wall of
/// covers, thousands of them): inside a [scroll], the rows within about a
/// screen of what shows are built and laid out, and scrolling further lays
/// them out again. `fit` gives, for the width it has, the columns and each
/// cell's width and height; `build` makes cell `i` at its width. As wide as
/// its place; as tall as all its rows, built or not, so the scroll bar is
/// true.
pub fn grid<M>(
    count: usize,
    fit: impl Fn(f32) -> (usize, f32, f32) + 'static,
    gap_x: f32,
    gap_y: f32,
    build: impl Fn(usize, f32) -> Element<M> + 'static,
) -> Element<M> {
    Element::new(
        Kind::Grid { count, fit: Box::new(fit), gap: (gap_x, gap_y), build: std::rc::Rc::new(build), after: None },
        Length::FILL,
        Length::Shrink,
    )
}

/// A place the program draws itself: `draw` is given the scene, the fonts
/// (for `vergence_render::text`), the place, and the theme; `on_touch`, if
/// any, is told of the pointer and fingers in the place's own coordinates.
pub fn drawing<M>(draw: impl Fn(&mut Scene, &mut Fonts, Rect, &Theme) + 'static) -> Element<M> {
    Element::new(
        Kind::Drawing { draw: Box::new(draw), on_touch: None, cursor: None, chooser: None, tips: None },
        Length::FILL,
        Length::Fixed(100.0),
    )
}

/// How far something is, 0 to 1; gray while nothing moves.
pub fn progress<M>(part: f32, still: bool) -> Element<M> {
    drawing(move |scene, _, r: Rect, t: &Theme| {
        let r = Rect::new(r.x, r.y + (r.h - 6.0) / 2.0, r.w, 6.0);
        scene.fill_rounded(r, 3.0, t.line);
        scene.fill_rounded(
            Rect::new(r.x, r.y, r.w * part.clamp(0.0, 1.0), r.h),
            3.0,
            if still { t.dim } else { t.accent },
        );
    })
    .height(Length::Fixed(14.0))
    .width(Length::FILL)
}

/// A web page, shown by vergence-web where this is laid out (as wide and
/// tall as it may be): `view` is the program's handle on it (load, back,
/// find, what the page said). The native road only; elsewhere a line says so.
pub fn web_view<M>(view: &crate::web::WebView) -> Element<M> {
    Element::new(Kind::Web { view: view.clone() }, Length::FILL, Length::FILL)
}

/// A part of the window another program fills (a video's pictures, from the
/// helper that decodes them), as wide and tall as it may be: `region` is the
/// program's handle on it (region.rs). The native road only; elsewhere a
/// line says so.
pub fn region_view<M>(region: &crate::region::Region) -> Element<M> {
    Element::new(Kind::Region { region: region.clone() }, Length::FILL, Length::FILL)
}

impl<M> Element<M> {
    /// A scrolling place that moves side to side (a strip of thumbnails):
    /// its child as wide as it needs, the scroll bar along the foot in a
    /// gutter of its own, and a plain wheel's turn moves it sideways (it has
    /// no other way to go). As tall as its child and the gutter unless given.
    pub fn across(mut self) -> Self {
        if let Kind::Scroll { across, .. } = &mut self.kind {
            *across = true;
            self.height = Length::Shrink;
        }
        self
    }

    /// A grid with `element`, `height` tall and as wide as the grid, after
    /// the row that holds cell `item` (an album unfolding under its row:
    /// which row that is depends on the width, so the grid works it out);
    /// the rows after it move down to make room.
    pub fn after_item(mut self, item: usize, height: f32, element: Element<M>) -> Self {
        if let Kind::Grid { after, .. } = &mut self.kind {
            *after = Some((item, height.max(0.0), Box::new(element)));
        }
        self
    }

    /// The message a text area sends when its text or caret changed.
    pub fn on_change(mut self, m: M) -> Self {
        if let Kind::Area { on_change, .. } = &mut self.kind {
            *on_change = Some(m);
        }
        self
    }

    /// A label that is cut ([`Element::elide`]) shows its whole text in a tip
    /// while the pointer rests on it; one that fits shows none.
    pub fn tip(mut self) -> Self {
        if let Kind::Label(l) = &mut self.kind {
            l.tip = true;
        }
        self
    }

    /// Tips for places in a drawing (names it cut): see [`Tips`].
    pub fn tips(mut self, t: Tips) -> Self {
        if let Kind::Drawing { tips, .. } = &mut self.kind {
            *tips = Some(t);
        }
        self
    }

    /// What a drawing does with the pointer and fingers.
    pub fn on_touch(mut self, f: impl Fn(Touch) -> Option<M> + 'static) -> Self {
        if let Kind::Drawing { on_touch, .. } = &mut self.kind {
            *on_touch = Some(Box::new(f));
        }
        self
    }

    /// A drawing a part of which is chosen (a picture's crop): `over` says,
    /// for a point in the drawing's own coordinates (as [`Touch`]), what is
    /// there, and the toolkit gives the pointer's shape: the crosshair
    /// outside the part, the hand on it, arrows on its edges; while pressed,
    /// the shape the press began with. The app says what is where, never a
    /// shape (app-spec APP-28).
    pub fn part_chooser(mut self, over: impl Fn(f32, f32) -> Over + 'static) -> Self {
        if let Kind::Drawing { chooser, .. } = &mut self.kind {
            *chooser = Some(Box::new(over));
        }
        self
    }

    /// The pointer's shape over a drawing, and while it is pulled (a
    /// column's grip: [`vergence_ui::Cursor::ColResize`]). None: the arrow.
    /// The pointer over it. Buttons, switches and the like show the arrow,
    /// as on the Mac and Windows, rather than the hand everywhere; a button
    /// that is a link asks for `Cursor::Pointer`.
    pub fn cursor(mut self, c: vergence_ui::Cursor) -> Self {
        if let Kind::Drawing { cursor, .. } = &mut self.kind {
            *cursor = Some(c);
        } else {
            self.pointer = Some(c);
        }
        self
    }

    /// A switch, slider, field or choice that is shown but cannot be used.
    pub fn disabled(mut self) -> Self {
        match &mut self.kind {
            Kind::Switch { on_toggle, .. } => *on_toggle = None,
            Kind::Slider { on_change, on_release, .. } => (*on_change, *on_release) = (None, None),
            Kind::Field { on_input, on_submit, .. } => (*on_input, *on_submit) = (None, None),
            Kind::Choice { on_select, .. } => *on_select = None,
            Kind::Button { on_press, .. } => *on_press = None,
            _ => {}
        }
        self
    }
}

#[cfg(test)]
mod map_tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    enum Inner {
        Go,
        Typed(String),
        On(bool),
    }

    #[test]
    fn messages_inside_come_out_as_the_other_windows() {
        let e: Element<Inner> = column(vec![
            button(label("Go")).on_press(Inner::Go),
            panel(row(vec![field("", Inner::Typed), switch(false, Inner::On)])).into(),
        ]);
        let mapped: Element<String> = e.map(|m| format!("{m:?}"));
        let Kind::Column { children, .. } = mapped.kind else { panic!("a column still") };
        let Kind::Button { on_press, .. } = &children[0].kind else { panic!() };
        assert_eq!(on_press.as_deref(), Some("Go"));
        let Kind::Panel { child, .. } = &children[1].kind else { panic!() };
        let Kind::Row { children: inner, .. } = &child.kind else { panic!() };
        let Kind::Field { on_input: Some(f), .. } = &inner[0].kind else { panic!() };
        assert_eq!(f("abc".into()), "Typed(\"abc\")");
        let Kind::Switch { on_toggle: Some(t), .. } = &inner[1].kind else { panic!() };
        assert_eq!(t(true), "On(true)");
    }
}
