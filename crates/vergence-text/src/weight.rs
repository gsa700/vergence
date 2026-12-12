//! The desktop's text weight (Settings › Appearance › Text weight,
//! `[appearance] text-weight`): how heavy every program's text is drawn.
//!
//! One choice moves three things together, as they were set by eye on the
//! text weight sheet:
//!
//! - the font's own weight, on faces with a weight axis (Inter and
//!   JetBrains Mono are variable): every weight asked for, moved by
//!   [`Weight::shift`];
//! - stem darkening at small sizes ([`crate::hint`]);
//! - how full a glyph's edges paint (vergence-render's textlook).
//!
//! The weight is the process's: the server sets it for what it draws, and a
//! program for what it measures (the font's weight moves advances a little,
//! so both read the same setting). [`crate::Fonts`] notices a change and
//! loads its faces and glyphs again.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Weight {
    Light,
    #[default]
    Standard,
    Full,
}

impl Weight {
    /// The setting's words ("light", "standard", "full"); Standard for
    /// anything else, missing included.
    pub fn parse(s: &str) -> Weight {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Weight::Light,
            "full" => Weight::Full,
            _ => Weight::Standard,
        }
    }

    /// The weight in desktop.toml's text: `[appearance] text-weight`.
    pub fn from_desktop(text: &str) -> Weight {
        let mut section = false;
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.starts_with('[') {
                section = line == "[appearance]";
            } else if section
                && let Some((key, value)) = line.split_once('=')
                && key.trim() == "text-weight"
            {
                return Weight::parse(value.trim().trim_matches('"'));
            }
        }
        Weight::Standard
    }

    pub fn word(self) -> &'static str {
        match self {
            Weight::Light => "light",
            Weight::Standard => "standard",
            Weight::Full => "full",
        }
    }

    /// How far every weight asked for is moved on a face with a weight axis.
    pub fn shift(self) -> f32 {
        match self {
            Weight::Light => -30.0,
            Weight::Standard => 0.0,
            Weight::Full => 50.0,
        }
    }

    /// Stem darkening at 12 pixels to the em or less, in pixels.
    pub fn darken(self) -> f32 {
        match self {
            Weight::Light => 0.1,
            Weight::Standard => crate::hint::DARKEN,
            Weight::Full => 0.7,
        }
    }

    /// The edges' gamma and contrast (vergence-render's textlook).
    pub fn look(self) -> (f32, f32) {
        match self {
            Weight::Light => (1.30, 0.35),
            Weight::Standard => (1.45, 0.5),
            Weight::Full => (1.70, 0.75),
        }
    }

    fn from_byte(b: u8) -> Weight {
        match b {
            1 => Weight::Light,
            2 => Weight::Full,
            _ => Weight::Standard,
        }
    }

    fn byte(self) -> u8 {
        match self {
            Weight::Standard => 0,
            Weight::Light => 1,
            Weight::Full => 2,
        }
    }
}

static NOW: AtomicU8 = AtomicU8::new(0);

/// The process's text weight.
pub fn now() -> Weight {
    Weight::from_byte(NOW.load(Ordering::Relaxed))
}

/// Set the process's text weight; true if it changed.
pub fn set(w: Weight) -> bool {
    NOW.swap(w.byte(), Ordering::Relaxed) != w.byte()
}

/// Set it from desktop.toml's text; true if it changed.
pub fn set_from_desktop(text: &str) -> bool {
    set(Weight::from_desktop(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_from_the_appearance_section_alone() {
        assert_eq!(Weight::from_desktop("[appearance]\ntext-weight = \"light\"\n"), Weight::Light);
        assert_eq!(Weight::from_desktop("[appearance]\ntext-weight = \"Full\" # heavy\n"), Weight::Full);
        assert_eq!(Weight::from_desktop("[terminal]\ntext-weight = \"light\"\n"), Weight::Standard);
        assert_eq!(Weight::from_desktop("[appearance]\ntext-weight = \"bold\"\n"), Weight::Standard);
        assert_eq!(Weight::from_desktop(""), Weight::Standard);
    }

    #[test]
    fn standard_is_today_s_text() {
        assert_eq!(Weight::Standard.shift(), 0.0);
        assert_eq!(Weight::Standard.darken(), crate::hint::DARKEN);
        assert_eq!(Weight::default(), Weight::Standard);
    }
}
