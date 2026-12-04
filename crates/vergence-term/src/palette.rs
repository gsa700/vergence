//! The terminal's colors: the palettes (Tango, Catppuccin, their light
//! ones), the desktop's choice of them, and text kept readable on the light
//! ones. The window itself is in main.rs.

use vergence_scene::Color;

use crate::grid::Color as CellColor;
use crate::settings::config;

/// The terminal's colors: its ground and text, the cursor, and the 16 named ones.
pub(crate) struct Palette {
    pub(crate) bg: Color,
    pub(crate) fg: Color,
    pub(crate) accent: Color,
    pub(crate) ansi: [u32; 16],
    /// The least contrast text keeps against what is behind it (WCAG ratio;
    /// 0: colors as they are). The light palettes' 16 colors were tuned on
    /// black, and Tango's whites and brights all but vanish on white, leaving
    /// light text hard to see: a color under the floor is darkened, its hue
    /// kept, until it reads.
    pub(crate) floor: f32,
}

/// The floor of the light palettes: WCAG's for body text.
pub(crate) const LIGHT_FLOOR: f32 = 4.5;

/// `ink` made to keep `floor` against `ground`: as it is if it does, else
/// mixed toward black on a light ground (white on a dark one), the least
/// that reaches it.
pub(crate) fn readable(ink: Color, ground: Color, floor: f32) -> Color {
    let rgb = |c: Color| vergence_look::Rgb(c.r, c.g, c.b);
    let g = rgb(ground);
    if floor <= 0.0 || ink == ground || vergence_look::contrast(rgb(ink), g) >= floor {
        return ink;
    }
    let to = if vergence_look::luminance(g) > 0.18 { 0.0 } else { 255.0 };
    let mix = |v: u8, t: f32| (v as f32 + (to - v as f32) * t).round() as u8;
    for step in 1..=20 {
        let t = step as f32 / 20.0;
        let c = Color::rgba(mix(ink.r, t), mix(ink.g, t), mix(ink.b, t), ink.a);
        if vergence_look::contrast(rgb(c), g) >= floor {
            return c;
        }
    }
    Color::rgba(to as u8, to as u8, to as u8, ink.a)
}

/// `readable`, remembered: every pair of colors a screen has worked out once
/// (with only the last pair kept, a busy light screen such as btop's
/// alternates between pairs and redoes the up to 20 contrast steps cell
/// after cell; a tab click went from 1.85 ms to 3.5 ms on average, 18 ms at
/// worst). Kept per thread, a few thousand pairs at most.
pub(crate) fn readable_cached(ink: Color, ground: Color, floor: f32, floor_bits: u32) -> Color {
    use std::{cell::RefCell, collections::HashMap};
    thread_local! {
        static PAIRS: RefCell<HashMap<(u32, u32, u32), Color>> = RefCell::new(HashMap::new());
    }
    let pack = |c: Color| u32::from_be_bytes([c.r, c.g, c.b, c.a]);
    let key = (pack(ink), pack(ground), floor_bits);
    PAIRS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(c) = m.get(&key) {
            return *c;
        }
        if m.len() >= 4096 {
            m.clear();
        }
        let c = readable(ink, ground, floor);
        m.insert(key, c);
        c
    })
}

pub(crate) const fn rgb(v: u32) -> Color {
    Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The shared terminal colors (vergence-look, read by Settings' prompt
/// preview too) as the terminal draws with them. The named ones are the
/// tests'; the terminal itself goes by palette_from.
const fn from_look(c: vergence_look::TermColors) -> Palette {
    Palette {
        bg: rgb(c.bg),
        fg: rgb(c.fg),
        accent: rgb(c.accent),
        ansi: c.ansi,
        floor: if c.light { LIGHT_FLOOR } else { 0.0 },
    }
}

/// Tango: GNOME Terminal's palette, the look 16-color programs were tuned against.
#[cfg(test)]
pub(crate) const TANGO: Palette = from_look(vergence_look::TERM_TANGO);
/// Catppuccin Mocha, the first terminal's default (Tango since).
#[cfg(test)]
pub(crate) const CATPPUCCIN: Palette = from_look(vergence_look::TERM_CATPPUCCIN);
/// Tango on white, for the light desktop.
#[cfg(test)]
pub(crate) const TANGO_LIGHT: Palette = from_look(vergence_look::TERM_TANGO_LIGHT);
/// Catppuccin Latte, the light one.
#[cfg(test)]
pub(crate) const LATTE: Palette = from_look(vergence_look::TERM_LATTE);

/// The colors desktop.toml asks for (vergence_look::term_colors), with the
/// terminal's own style if it chose one, else the desktop's (dark under
/// App default).
pub(crate) fn palette_from(text: &str) -> Palette {
    from_look(vergence_look::term_colors(text, vergence_ui::content_light(text, "[terminal]", false)))
}

pub(crate) fn palette() -> Palette {
    let p = palette_from(&config("desktop.toml"));
    // For programs that ask (OSC 10, 11, 12, 4): light or dark themes of their own.
    let three = |c: Color| (c.r, c.g, c.b);
    crate::grid::set_colors(crate::grid::Colors {
        fg: three(p.fg),
        bg: three(p.bg),
        cursor: three(p.accent),
        ansi: p.ansi.map(|v| ((v >> 16) as u8, (v >> 8) as u8, v as u8)),
    });
    p
}

impl Palette {
    pub(crate) fn indexed(&self, i: u8) -> Color {
        match i {
            0..=15 => rgb(self.ansi[i as usize]),
            16..=231 => {
                let n = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Color::rgb(level(n / 36), level((n / 6) % 6), level(n % 6))
            }
            _ => {
                let g = 8 + (i - 232) * 10;
                Color::rgb(g, g, g)
            }
        }
    }

    pub(crate) fn resolve(&self, c: CellColor, default: Color, bold: bool) -> Color {
        match c {
            CellColor::Default => default,
            // Bold makes the first 8 colors bright, as xterm does.
            CellColor::Indexed(i) if bold && i < 8 => self.indexed(i + 8),
            CellColor::Indexed(i) => self.indexed(i),
            CellColor::Rgb(r, g, b) => Color::rgb(r, g, b),
        }
    }
}
