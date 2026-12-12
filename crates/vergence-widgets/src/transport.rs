//! A player's transport buttons: previous, play, pause, next, stop, as
//! AlbumWall's play bar has them (the Avalonia app's Button.transport): the
//! glyph on a faint round disc that darkens under the pointer. The glyphs
//! are the one copy in vergence-render (drawn by AlbumWall's bar and by the
//! server on Now Playing's card too), so every player's look alike; the
//! colors here are the theme's, where AlbumWall takes its own from a cover.

use vergence_scene::{Color, Rect};

pub use vergence_render::transport::Glyph;

use crate::{ButtonLook, Element, Length, Theme, button, drawing};

/// The size of a transport button, and of the one that plays and pauses.
pub const SIZE: f32 = 32.0;
pub const PLAY_SIZE: f32 = 40.0;

/// A round transport button `size` points across, named for the screen
/// reader and the hover word; None for one that cannot be used now (drawn
/// faint).
pub fn transport<M: Clone + 'static>(glyph: Glyph, size: f32, name: &str, on: Option<M>, t: &Theme) -> Element<M> {
    let enabled = on.is_some();
    let disc = Color { a: 0x18, ..t.text };
    let face = drawing(move |scene, _, r: Rect, t: &Theme| {
        let ink = if enabled { t.text } else { Color { a: 90, ..t.text } };
        vergence_render::transport::draw(scene, glyph, r, ink);
    })
    .width(Length::Fixed(size))
    .height(Length::Fixed(size));
    let b = button(face)
        .look(ButtonLook::Custom { fill: Some(disc), edge: None, radius: size / 2.0 })
        .padding(0.0)
        .name(name);
    match on {
        Some(m) => b.on_press(m),
        None => b,
    }
}
