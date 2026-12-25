//! The toolbar (files milestone 1, step 7): a strip
//! right under the title bar the server draws, the same in every app. It
//! reaches up under the bar (the window draws under its bar), so the bar's
//! frost and the strip are one band of one color; the app's content starts
//! below it. Its tools are icon buttons from one set drawn here ([`Icon`]),
//! a word on hover by their names, chosen ones shaded; groups sit together;
//! a flexible space pushes what follows to the end; any element (a path, a
//! search field) can stand in it.

use vergence_scene::{Color, Rect};

use crate::{Align, ButtonLook, Element, Length, Padding, Theme, button, drawing, panel, row, space};

/// The strip's height below the bar, and a tool's square.
pub const HEIGHT: f32 = 40.0;
pub const TOOL: f32 = 30.0;

/// The toolbar's icons: the one set the server's bar draws too.
pub use vergence_bar::icons::Icon;

/// An icon at `size` points, in the theme's text color (dim when `dim`).
pub fn icon<M: 'static>(which: Icon, size: f32, dim: bool) -> Element<M> {
    drawing(move |scene, _, r: Rect, t: &Theme| {
        let ink = if dim { Color { a: 90, ..t.text } } else { t.text };
        vergence_bar::icons::draw(scene, which, r, size, ink, t.accent, dim);
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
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

/// What the strip lays over the window's ground.
fn shade(t: &Theme) -> Color {
    Color { a: if t.dark { 26 } else { 16 }, ..t.text }
}

/// The strip's color as it is seen (0xRRGGBB), for the tab in front of a
/// window whose toolbar is right under its tabs: the two are one surface.
pub fn ground(t: &Theme) -> u32 {
    let s = shade(t);
    let over = |g: u8, c: u8| (g as u32 * (255 - s.a as u32) + c as u32 * s.a as u32 + 127) / 255;
    over(t.page.r, s.r) << 16 | over(t.page.g, s.g) << 8 | over(t.page.b, s.b)
}

/// The strip itself, the first thing in a window that draws under its bar
/// (`Program::under_bar`): reaching up under the bar by `t.top`, so its
/// color and the bar's frost are one band, then `HEIGHT` of tools.
pub fn toolbar<M: 'static>(items: Vec<Element<M>>, t: &Theme) -> Element<M> {
    let shade = shade(t);
    panel(row(items).spacing(10.0).align(Align::Center).width(Length::FILL).height(Length::Fixed(HEIGHT)))
        .color(shade)
        .radius(0.0)
        .padding(Padding { top: t.top, bottom: 0.0, left: 10.0, right: 10.0 })
        .width(Length::FILL)
}
