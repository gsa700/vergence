//! Small marks that say something about a row or a control, drawn the same
//! in every app: a chip for a state or a kind ("clean", "2 warnings",
//! "FLAC"), and a key cap naming the key that does a thing ("Space").

use vergence_scene::Color;

use crate::element::{Element, Padding, label, panel};
use crate::theme::Theme;

/// What a chip says, and so its color. A chip always has words: the color
/// only repeats them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    /// Fine or done: the theme's green.
    Good,
    /// Wants attention, can be fixed: the theme's orange.
    Warn,
    /// Missing, failed: the theme's red.
    Bad,
    /// Worth knowing, no more: dim words on a faint ground.
    Note,
    /// A kind, not a state (a format, a type): dim words in an outline.
    Kind,
}

/// A chip: short words in the monospace family, on a tint of their color.
pub fn chip<M>(t: &Theme, words: impl Into<String>, kind: Chip) -> Element<M> {
    let tint = |c: Color, a: u8| Color { a, ..c };
    let (ink, ground, edge) = match kind {
        Chip::Good => (t.green, Some(tint(t.green, 34)), None),
        Chip::Warn => (t.orange, Some(tint(t.orange, 34)), None),
        Chip::Bad => (t.red, Some(tint(t.red, 34)), None),
        Chip::Note => (t.dim, Some(tint(t.dim, 28)), None),
        Chip::Kind => (t.dim, None, Some(t.line)),
    };
    // High contrast: the words in the text's own color, the chip outlined.
    let (ink, edge) = if t.high_contrast { (t.text, Some(ink)) } else { (ink, edge) };
    let mut p = panel(label(words.into()).mono().size(11.0).color(ink)).padding(Padding::hv(1.0, 6.0)).radius(4.0);
    if let Some(g) = ground {
        p = p.color(g);
    }
    if let Some(e) = edge {
        p = p.edge(e, 1.0);
    }
    p
}

/// A key cap: the name of a key, beside the words of what it does
/// ("Tap to time" [Space]).
pub fn key_cap<M>(t: &Theme, key: impl Into<String>) -> Element<M> {
    panel(label(key.into()).size(10.0).color(t.dim))
        .padding(Padding::hv(0.0, 5.0))
        .radius(3.0)
        .edge(if t.high_contrast { t.text } else { t.line }, 1.0)
}
