//! The toolbar (files milestone 1, step 7): a strip
//! right under the title bar the server draws, the same in every app. It
//! reaches up under the bar (the window draws under its bar), so the bar's
//! frost and the strip are one band of one color; the app's content starts
//! below it. Its tools are icon buttons from one set drawn here ([`Icon`]),
//! a word on hover by their names, chosen ones shaded; groups sit together;
//! a flexible space pushes what follows to the end; any element (a path, a
//! search field) can stand in it.

use vergence_scene::{Color, Point, Rect};

use crate::{Align, ButtonLook, Element, Length, Padding, Theme, button, drawing, panel, row, space};

/// The strip's height below the bar, and a tool's square.
pub const HEIGHT: f32 = 40.0;
pub const TOOL: f32 = 30.0;

/// The toolbar's icons, drawn as lines on a 16-unit square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Up,
    List,
    Grid,
    /// The preview pane (a window with a pane at its right).
    Pane,
    Search,
    NewFolder,
    ZoomIn,
    ZoomOut,
    /// Fit to the window (four corners pointing in).
    Fit,
    /// Actual size (1:1).
    Actual,
    TurnLeft,
    TurnRight,
    Previous,
    Next,
    Info,
    Trash,
    Open,
    Hidden,
    /// Put back where it was (out of the Trash): an arrow turning back.
    PutBack,
    /// Remove for good: a cross.
    Remove,
    /// Eject: a triangle over a bar (a drive or a disk image let go of).
    Eject,
    /// Fit to the width (arrows out to the sides).
    FitWidth,
    /// One page at a time.
    OnePage,
    /// Pages in a column, scrolled (continuous).
    Continuous,
    /// Two pages side by side (a book's spread).
    TwoPages,
    /// The hand: moving what is shown by dragging it.
    Hand,
    /// Selecting text: an I-beam.
    TextSelect,
    /// Cropping: two corners crossing (a picture's edges cut).
    Crop,
    /// Load again: an arrow round most of a circle.
    Reload,
    /// A shield (a browser's protection for the site shown).
    Shield,
    /// More: three dots in a row (a menu).
    More,
    /// A star's outline (a page that can be bookmarked).
    Star,
    /// A star filled in the accent color (a page that is bookmarked).
    StarFilled,
    /// A tree: a line with two lines hanging under it (a list shown as
    /// parents and children).
    Tree,
    /// Play: a triangle pointing right.
    Play,
    /// Pause: two upright bars.
    Pause,
    /// Sound: a speaker and a wave from it.
    Sound,
    /// Sound off: a speaker and a cross.
    Muted,
    /// The whole screen: four corners pointing out.
    Fullscreen,
    /// To the one before (a queue's): a bar and a triangle pointing left.
    SkipBack,
    /// To the next (a queue's): a triangle pointing right and a bar.
    SkipForward,
}

/// An icon at `size` points, in the theme's text color (dim when `dim`).
pub fn icon<M: 'static>(which: Icon, size: f32, dim: bool) -> Element<M> {
    drawing(move |scene, _, r: Rect, t: &Theme| {
        let ink = if dim { Color { a: 90, ..t.text } } else { t.text };
        let k = size / 16.0;
        let (ox, oy) = (r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0);
        let p = |x: f32, y: f32| Point::new(ox + x * k, oy + y * k);
        let w = 1.4f32.max(1.25 * k);
        macro_rules! line {
            ($a:expr, $b:expr) => {{
                let (a, b): ((f32, f32), (f32, f32)) = ($a, $b);
                scene.line(p(a.0, a.1), p(b.0, b.1), w, ink);
            }};
        }
        let rect = |x: f32, y: f32, ww: f32, hh: f32| Rect::new(ox + x * k, oy + y * k, ww * k, hh * k);
        match which {
            Icon::Back | Icon::Previous => {
                line!((10.5, 3.0), (5.5, 8.0));
                line!((5.5, 8.0), (10.5, 13.0));
            }
            Icon::Forward | Icon::Next => {
                line!((5.5, 3.0), (10.5, 8.0));
                line!((10.5, 8.0), (5.5, 13.0));
            }
            Icon::Up => {
                line!((3.0, 10.5), (8.0, 5.5));
                line!((8.0, 5.5), (13.0, 10.5));
            }
            Icon::List => {
                for y in [4.0, 8.0, 12.0] {
                    line!((2.5, y), (3.5, y));
                    line!((5.5, y), (13.5, y));
                }
            }
            Icon::Tree => {
                line!((2.5, 3.5), (13.5, 3.5));
                line!((4.5, 3.5), (4.5, 12.5));
                line!((4.5, 8.0), (13.5, 8.0));
                line!((4.5, 12.5), (13.5, 12.5));
            }
            Icon::Play => {
                line!((5.0, 3.0), (13.0, 8.0));
                line!((13.0, 8.0), (5.0, 13.0));
                line!((5.0, 13.0), (5.0, 3.0));
            }
            Icon::SkipBack => {
                line!((4.0, 3.5), (4.0, 12.5));
                line!((12.5, 3.5), (6.0, 8.0));
                line!((6.0, 8.0), (12.5, 12.5));
                line!((12.5, 12.5), (12.5, 3.5));
            }
            Icon::SkipForward => {
                line!((12.0, 3.5), (12.0, 12.5));
                line!((3.5, 3.5), (10.0, 8.0));
                line!((10.0, 8.0), (3.5, 12.5));
                line!((3.5, 12.5), (3.5, 3.5));
            }
            Icon::Pause => {
                scene.stroke(rect(4.0, 3.5, 2.5, 9.0), 0.5 * k, w, ink);
                scene.stroke(rect(9.5, 3.5, 2.5, 9.0), 0.5 * k, w, ink);
            }
            Icon::Sound | Icon::Muted => {
                line!((2.5, 6.0), (5.0, 6.0));
                line!((5.0, 6.0), (8.5, 3.0));
                line!((8.5, 3.0), (8.5, 13.0));
                line!((8.5, 13.0), (5.0, 10.0));
                line!((5.0, 10.0), (2.5, 10.0));
                line!((2.5, 10.0), (2.5, 6.0));
                if which == Icon::Muted {
                    line!((10.5, 6.0), (14.0, 10.0));
                    line!((14.0, 6.0), (10.5, 10.0));
                } else {
                    line!((11.0, 5.5), (12.5, 8.0));
                    line!((12.5, 8.0), (11.0, 10.5));
                }
            }
            Icon::Fullscreen => {
                for (x, y, dx, dy) in
                    [(2.5, 2.5, 1.0, 1.0), (13.5, 2.5, -1.0, 1.0), (13.5, 13.5, -1.0, -1.0), (2.5, 13.5, 1.0, -1.0)]
                {
                    line!((x, y), (x + 3.5 * dx, y));
                    line!((x, y), (x, y + 3.5 * dy));
                }
            }
            Icon::Grid => {
                for (x, y) in [(2.5, 2.5), (9.0, 2.5), (2.5, 9.0), (9.0, 9.0)] {
                    scene.stroke(rect(x, y, 4.5, 4.5), 1.0 * k, w, ink);
                }
            }
            Icon::Pane => {
                scene.stroke(rect(2.0, 3.0, 12.0, 10.0), 1.5 * k, w, ink);
                line!((9.5, 3.0), (9.5, 13.0));
            }
            Icon::Search => {
                scene.stroke(rect(2.5, 2.5, 8.0, 8.0), 4.0 * k, w, ink);
                line!((9.3, 9.3), (13.5, 13.5));
            }
            Icon::NewFolder => {
                line!((2.0, 4.0), (6.0, 4.0));
                line!((6.0, 4.0), (7.5, 5.5));
                line!((7.5, 5.5), (14.0, 5.5));
                line!((14.0, 5.5), (14.0, 13.0));
                line!((14.0, 13.0), (2.0, 13.0));
                line!((2.0, 13.0), (2.0, 4.0));
                line!((8.0, 7.5), (8.0, 11.5));
                line!((6.0, 9.5), (10.0, 9.5));
            }
            Icon::ZoomIn | Icon::ZoomOut => {
                scene.stroke(rect(2.0, 2.0, 9.0, 9.0), 4.5 * k, w, ink);
                line!((9.8, 9.8), (14.0, 14.0));
                line!((4.5, 6.5), (8.5, 6.5));
                if which == Icon::ZoomIn {
                    line!((6.5, 4.5), (6.5, 8.5));
                }
            }
            Icon::Fit => {
                for (sx, sy) in [(1.0f32, 1.0f32), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                    let (cx, cy) = (8.0 - sx * 5.5, 8.0 - sy * 5.5);
                    line!((cx, cy), (cx + sx * 3.0, cy));
                    line!((cx, cy), (cx, cy + sy * 3.0));
                }
            }
            Icon::Actual => {
                line!((4.0, 4.5), (5.5, 3.5));
                line!((5.5, 3.5), (5.5, 12.5));
                line!((10.0, 4.5), (11.5, 3.5));
                line!((11.5, 3.5), (11.5, 12.5));
                scene.fill_rounded(rect(7.6, 6.0, 1.1, 1.1), 0.55 * k, ink);
                scene.fill_rounded(rect(7.6, 9.5, 1.1, 1.1), 0.55 * k, ink);
            }
            Icon::TurnLeft | Icon::TurnRight => {
                // A rounded arrow: three sides of a square, the head at the open end.
                let m = if which == Icon::TurnRight { -1.0 } else { 1.0 };
                let x = |v: f32| if m < 0.0 { 16.0 - v } else { v };
                line!((x(12.5), 13.0), (x(12.5), 6.0));
                line!((x(12.5), 6.0), (x(10.5), 4.0));
                line!((x(10.5), 4.0), (x(5.0), 4.0));
                line!((x(5.0), 4.0), (x(7.5), 1.5));
                line!((x(5.0), 4.0), (x(7.5), 6.5));
                line!((x(3.5), 9.0), (x(3.5), 13.0));
                line!((x(3.5), 13.0), (x(9.5), 13.0));
                line!((x(9.5), 13.0), (x(9.5), 9.0));
                line!((x(9.5), 9.0), (x(3.5), 9.0));
            }
            Icon::Reload => {
                // From the top right round to the right, three quarters of a circle.
                let (cx, cy, rr) = (8.0f32, 8.5f32, 5.0f32);
                let pt = |deg: f32| (cx + rr * deg.to_radians().cos(), cy - rr * deg.to_radians().sin());
                let steps = 14;
                for i in 0..steps {
                    let a = 60.0 + 280.0 * i as f32 / steps as f32;
                    let b = 60.0 + 280.0 * (i + 1) as f32 / steps as f32;
                    line!(pt(a), pt(b));
                }
                // The arrowhead at the start, pointing on round.
                let tip = pt(60.0);
                line!(tip, (tip.0 - 3.2, tip.1 - 0.6));
                line!(tip, (tip.0 + 0.4, tip.1 + 3.1));
            }
            Icon::Shield => {
                line!((8.0, 1.5), (13.5, 3.5));
                line!((13.5, 3.5), (13.0, 8.5));
                line!((13.0, 8.5), (8.0, 14.5));
                line!((8.0, 14.5), (3.0, 8.5));
                line!((3.0, 8.5), (2.5, 3.5));
                line!((2.5, 3.5), (8.0, 1.5));
            }
            Icon::Star | Icon::StarFilled => {
                // Five points round (8, 8.4), the inner corners between them.
                let corner = |i: usize| {
                    let a = (-90.0 + 36.0 * i as f32).to_radians();
                    let r = if i.is_multiple_of(2) { 6.8 } else { 2.9 };
                    (8.0 + r * a.cos(), 8.4 + r * a.sin())
                };
                let ink = if which == Icon::StarFilled && !dim { t.accent } else { ink };
                if which == Icon::StarFilled {
                    // Filled by strokes from the middle to every edge, close
                    // enough together to leave no gap at any size.
                    for i in 0..10 {
                        let (a, b) = (corner(i), corner(i + 1));
                        for s in 0..=6 {
                            let f = s as f32 / 6.0;
                            let q = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
                            scene.line(p(8.0, 8.4), p(q.0, q.1), w, ink);
                        }
                    }
                }
                for i in 0..10 {
                    let (a, b) = (corner(i), corner(i + 1));
                    scene.line(p(a.0, a.1), p(b.0, b.1), w, ink);
                }
            }
            Icon::More => {
                for x in [3.0, 8.0, 13.0] {
                    scene.fill_rounded(rect(x - 1.1, 6.9, 2.2, 2.2), 1.1 * k, ink);
                }
            }
            Icon::Crop => {
                line!((4.5, 1.5), (4.5, 11.5));
                line!((4.5, 11.5), (14.5, 11.5));
                line!((1.5, 4.5), (11.5, 4.5));
                line!((11.5, 4.5), (11.5, 14.5));
            }
            Icon::Info => {
                scene.stroke(rect(1.5, 1.5, 13.0, 13.0), 6.5 * k, w, ink);
                line!((8.0, 7.0), (8.0, 11.5));
                scene.fill_rounded(rect(7.4, 4.0, 1.2, 1.2), 0.6 * k, ink);
            }
            Icon::Trash => {
                line!((2.5, 4.0), (13.5, 4.0));
                line!((6.0, 4.0), (6.5, 2.0));
                line!((6.5, 2.0), (9.5, 2.0));
                line!((9.5, 2.0), (10.0, 4.0));
                line!((4.0, 4.0), (5.0, 14.0));
                line!((5.0, 14.0), (11.0, 14.0));
                line!((11.0, 14.0), (12.0, 4.0));
            }
            Icon::Open => {
                line!((2.0, 4.0), (6.0, 4.0));
                line!((6.0, 4.0), (7.5, 5.5));
                line!((7.5, 5.5), (12.0, 5.5));
                line!((12.0, 5.5), (12.0, 7.0));
                line!((2.0, 4.0), (2.0, 13.0));
                line!((2.0, 13.0), (12.5, 13.0));
                line!((12.5, 13.0), (14.5, 7.0));
                line!((14.5, 7.0), (4.5, 7.0));
                line!((4.5, 7.0), (2.0, 13.0));
            }
            Icon::Hidden => {
                // An eye.
                line!((1.5, 8.0), (5.0, 4.5));
                line!((5.0, 4.5), (11.0, 4.5));
                line!((11.0, 4.5), (14.5, 8.0));
                line!((14.5, 8.0), (11.0, 11.5));
                line!((11.0, 11.5), (5.0, 11.5));
                line!((5.0, 11.5), (1.5, 8.0));
                scene.stroke(rect(6.0, 6.0, 4.0, 4.0), 2.0 * k, w, ink);
            }
            Icon::PutBack => {
                // The head pointing left at the top, the shaft round and down.
                line!((2.5, 6.0), (5.5, 3.0));
                line!((2.5, 6.0), (5.5, 9.0));
                line!((2.5, 6.0), (10.0, 6.0));
                line!((10.0, 6.0), (12.5, 7.5));
                line!((12.5, 7.5), (13.5, 10.0));
                line!((13.5, 10.0), (12.5, 12.5));
                line!((12.5, 12.5), (10.0, 13.5));
                line!((10.0, 13.5), (6.0, 13.5));
            }
            Icon::Remove => {
                line!((4.0, 4.0), (12.0, 12.0));
                line!((12.0, 4.0), (4.0, 12.0));
            }
            Icon::Eject => {
                line!((3.0, 10.0), (8.0, 4.0));
                line!((8.0, 4.0), (13.0, 10.0));
                line!((13.0, 10.0), (3.0, 10.0));
                line!((3.0, 13.0), (13.0, 13.0));
            }
            Icon::FitWidth => {
                line!((1.5, 8.0), (14.5, 8.0));
                line!((1.5, 8.0), (4.0, 5.5));
                line!((1.5, 8.0), (4.0, 10.5));
                line!((14.5, 8.0), (12.0, 5.5));
                line!((14.5, 8.0), (12.0, 10.5));
                line!((1.5, 3.0), (1.5, 13.0));
                line!((14.5, 3.0), (14.5, 13.0));
            }
            Icon::OnePage => {
                scene.stroke(rect(4.0, 2.0, 8.0, 12.0), 1.0 * k, w, ink);
            }
            Icon::Continuous => {
                scene.stroke(rect(4.0, 1.0, 8.0, 6.0), 1.0 * k, w, ink);
                scene.stroke(rect(4.0, 9.0, 8.0, 6.0), 1.0 * k, w, ink);
            }
            Icon::TwoPages => {
                scene.stroke(rect(1.5, 3.0, 6.0, 10.0), 1.0 * k, w, ink);
                scene.stroke(rect(8.5, 3.0, 6.0, 10.0), 1.0 * k, w, ink);
            }
            Icon::Hand => {
                // Four fingers up, the thumb out to the left, the palm below.
                for (x, top) in [(5.5, 4.0), (7.5, 2.5), (9.5, 3.0), (11.5, 4.5)] {
                    line!((x, top), (x, 9.0));
                }
                line!((5.5, 9.0), (3.0, 7.5));
                line!((3.0, 7.5), (5.0, 12.0));
                line!((5.0, 12.0), (7.0, 14.0));
                line!((7.0, 14.0), (11.0, 14.0));
                line!((11.0, 14.0), (12.5, 11.5));
                line!((12.5, 11.5), (11.5, 9.0));
                line!((11.5, 4.5), (12.5, 11.5));
            }
            Icon::TextSelect => {
                line!((8.0, 3.0), (8.0, 13.0));
                line!((5.5, 2.5), (7.0, 3.0));
                line!((7.0, 3.0), (9.0, 3.0));
                line!((9.0, 3.0), (10.5, 2.5));
                line!((5.5, 13.5), (7.0, 13.0));
                line!((7.0, 13.0), (9.0, 13.0));
                line!((9.0, 13.0), (10.5, 13.5));
            }
        }
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
}

/// The mark over a picture that plays when pressed (a video; a cover): a
/// faint wash over it, a dark disc in its middle, and on the disc a triangle
/// (press to play) or, with `pause`, two bars (press to pause). As wide and
/// tall as it may be; put in the button that plays, shown under the pointer
/// ([`Element::shown_on_hover`]). Its colors are its own: it stands on a
/// picture, not on the theme's ground.
pub fn play_mark<M: 'static>(pause: bool) -> Element<M> {
    drawing(move |scene, _, r: Rect, _t: &Theme| {
        let shade = |a: u8| Color { r: 0, g: 0, b: 0, a };
        let ink = Color { r: 255, g: 255, b: 255, a: 232 };
        scene.fill(r, shade(46));
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        scene.fill_rounded(Rect::new(cx - 44.0, cy - 44.0, 88.0, 88.0), 44.0, shade(89));
        if pause {
            scene.fill_rounded(Rect::new(cx - 14.0, cy - 16.0, 10.0, 32.0), 2.0, ink);
            scene.fill_rounded(Rect::new(cx + 4.0, cy - 16.0, 10.0, 32.0), 2.0, ink);
        } else {
            // The triangle, 27 wide and 32 tall, nudged right as the eye expects.
            for k in 0..32 {
                let t = 1.0 - ((k as f32 + 0.5) - 16.0).abs() / 16.0;
                scene.fill(Rect::new(cx - 13.5 + 3.5, cy - 16.0 + k as f32, 27.0 * t, 1.05), ink);
            }
        }
    })
    .width(Length::FILL)
    .height(Length::FILL)
}

/// A tool: its icon in a square button, named for the screen reader and the
/// hover word; None for a tool that cannot be used now (drawn faint).
pub fn tool<M: Clone + 'static>(which: Icon, name: &str, on: Option<M>) -> Element<M> {
    let enabled = on.is_some();
    let b = button(icon(which, 16.0, !enabled))
        .look(ButtonLook::Plain)
        .padding(Padding::all(0.0))
        .width(Length::Fixed(TOOL))
        .height(Length::Fixed(TOOL))
        .name(name);
    match on {
        Some(m) => b.on_press(m),
        None => b,
    }
}

/// A tool half again as large, for a bar that is the window's main controls
/// (a player's transport) rather than a strip of tools over a document.
pub fn tool_large<M: Clone + 'static>(which: Icon, name: &str, on: Option<M>) -> Element<M> {
    let enabled = on.is_some();
    let b = button(icon(which, 20.0, !enabled))
        .look(ButtonLook::Plain)
        .padding(Padding::all(0.0))
        .width(Length::Fixed(38.0))
        .height(Length::Fixed(38.0))
        .name(name);
    match on {
        Some(m) => b.on_press(m),
        None => b,
    }
}

/// A tool that is on or off (the list or icon view, the preview pane): shaded while on.
pub fn toggle<M: Clone + 'static>(which: Icon, name: &str, on: bool, press: M) -> Element<M> {
    button(icon(which, 16.0, false))
        .look(if on { ButtonLook::Chosen } else { ButtonLook::Plain })
        .padding(Padding::all(0.0))
        .width(Length::Fixed(TOOL))
        .height(Length::Fixed(TOOL))
        .on_press(press)
        .name(name)
}

/// Tools that belong together, close side by side.
pub fn group<M: 'static>(items: Vec<Element<M>>) -> Element<M> {
    row(items).spacing(2.0).align(Align::Center)
}

/// The rest of the strip's width: what follows goes to the end.
pub fn flexible<M: 'static>() -> Element<M> {
    space().width(Length::FILL)
}

/// Tabs: the window's sections as words side by side, joined in one
/// rounded frame, the chosen one in the accent (a window's pages, where a
/// sidebar would take too much room). Each is named by its word for the
/// screen reader; the chosen one is said to be marked.
pub fn tabs<M: Clone + 'static>(items: Vec<(&str, M)>, chosen: usize, t: &Theme) -> Element<M> {
    let n = items.len();
    let cells: Vec<Element<M>> = items
        .into_iter()
        .enumerate()
        .map(|(i, (word, m))| {
            let b = button(crate::label(word).size(13.0))
                .look(if i == chosen { ButtonLook::Chosen } else { ButtonLook::Plain })
                .padding(Padding::hv(4.0, 14.0))
                .height(Length::Fixed(TOOL - 4.0))
                .on_press(m)
                .name(word);
            if i == chosen { b.value("marked") } else { b }
        })
        .collect();
    let mut joined = Vec::with_capacity(n * 2);
    for (i, c) in cells.into_iter().enumerate() {
        joined.push(c);
        if i + 1 < n {
            joined.push(space().width(Length::Fixed(2.0)));
        }
    }
    panel(row(joined).align(Align::Center))
        .edge(Color { a: if t.dark { 60 } else { 40 }, ..t.text }, 1.0)
        .radius(8.0)
        .padding(Padding::all(2.0))
}

/// The strip itself, the first thing in a window that draws under its bar
/// (`Program::under_bar`): reaching up under the bar by `t.top`, so its
/// color and the bar's frost are one band, then `HEIGHT` of tools.
pub fn toolbar<M: 'static>(items: Vec<Element<M>>, t: &Theme) -> Element<M> {
    let shade = Color { a: if t.dark { 26 } else { 16 }, ..t.text };
    panel(row(items).spacing(10.0).align(Align::Center).width(Length::FILL).height(Length::Fixed(HEIGHT)))
        .color(shade)
        .radius(0.0)
        .padding(Padding { top: t.top, bottom: 0.0, left: 10.0, right: 10.0 })
        .width(Length::FILL)
}
