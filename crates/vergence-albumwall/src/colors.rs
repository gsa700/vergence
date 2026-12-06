//! AlbumWall's colors, taken from the covers (ported from the Avalonia app's
//! Contrast.cs, Palette.cs and Ground.cs; albumwall milestone 1,
//! step 3).
//!
//! - **The contrast floor**: text never under 4.5:1 (WCAG 2) against what
//!   is behind it. Every color stays as designed where it already reads;
//!   one that falls short is moved in lightness, away from its ground,
//!   keeping its hue, just far enough (measured: only the
//!   weakest cases change, the look stays).
//! - **The wall's ground** takes its HUE from the whole library's covers (a
//!   circular mean weighted by saturation: hue wraps, and a near-black
//!   pixel's hue means nothing), at a low saturation (Tint, 2%) and a
//!   lightness the person sets (Light, 10 to 40, 21 by default: the ceiling
//!   is where the body text stops clearing 4.5:1). Library-wide, never per
//!   album: a ground that changed as tiles scrolled past would become what
//!   you watch. The bars are a different material (Chrome: recede, lift,
//!   ink, warm; ink by default).
//! - **An album's palette**, for its panel and the play bar, from one
//!   cover: its hue and saturation (the mean pixel of a cover is mud), a
//!   light tone from the cover's brightest quarter for the play bar; the
//!   lightnesses are assigned, not taken, so every album's text reads.
//!
//! The colors themselves (contrast, the cover's analysis, an album's
//! palette) are vergence-look's [`palette`](vergence_look::palette) since
//! navigate look milestone 1, step 6 (Navigate shades its toolbar from a page
//! with the same palette); they are re-exported here, so AlbumWall reads them
//! from `colors` as before. What is AlbumWall's own stays here: the wall's
//! ground, the bars' materials, the library's hue.

pub use vergence_look::Rgb;
pub use vergence_look::palette::*;

/// The wall's ground when the library gives no hue (no covers, or gray ones): warm amber.
pub const FALLBACK_HUE: f64 = 30.0;
pub const MIN_LIGHT: u32 = 10;
pub const MAX_LIGHT: u32 = 40;
/// What reads well on two very different screens.
pub const DEFAULT_LIGHT: u32 = vergence_look::palette::REFERENCE_LIGHT;
pub const DEFAULT_TINT: u32 = 2;
/// Tint's top, in percent saturation (the Avalonia slider's Maximum).
pub const MAX_TINT: u32 = 14;
/// The body text of every dark window, and the dim text as designed.
pub const BODY_TEXT: Rgb = Rgb(0xF3, 0xEE, 0xE6);
pub const DIM_TEXT: Rgb = Rgb(0xA2, 0x97, 0x8A);

/// How the bars set themselves apart from the wall: lightness relative to
/// the ground (points), their saturation, their edge's lightness.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chrome {
    pub name: &'static str,
    pub bar_delta: f64,
    pub bar_sat: f64,
    pub edge_delta: f64,
}

pub const CHROMES: [Chrome; 4] = [
    // The bars sink below the wall and drain of color.
    Chrome { name: "recede", bar_delta: -5.0, bar_sat: 0.05, edge_delta: 11.0 },
    // A neutral panel laid over the wall.
    Chrome { name: "lift", bar_delta: 9.0, bar_sat: 0.05, edge_delta: 20.0 },
    // Near black, fully neutral: the wall floats (the default: Light 21, Tint 2, ink).
    Chrome { name: "ink", bar_delta: -14.0, bar_sat: 0.03, edge_delta: 9.0 },
    // The library's warmth kept in the bars, further apart in lightness.
    Chrome { name: "warm", bar_delta: 11.0, bar_sat: 0.16, edge_delta: 22.0 },
];
pub const DEFAULT_CHROME: usize = 2;

/// The wall's colors from the library's hue and the person's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ground {
    pub hue: f64,
    pub ground: Rgb,
    pub bar: Rgb,
    pub edge: Rgb,
    /// Fields and buttons on the bars (they separate from the bar, not the wall).
    pub field: Rgb,
    pub field_edge: Rgb,
    /// The α in the wordmark: the library's hue at a strength nothing else uses.
    pub wordmark: Rgb,
    /// The body and dim text, held to the floor against the wall.
    pub text: Rgb,
    pub text_dim: Rgb,
}

impl Ground {
    /// `light` 10 to 40 (percent), `tint` 0 to 14 (percent saturation),
    /// `chrome` one of [`CHROMES`].
    pub fn new(hue: f64, light: u32, tint: u32, chrome: &Chrome) -> Ground {
        let l = light.clamp(MIN_LIGHT, MAX_LIGHT) as f64;
        let sat = tint.min(MAX_TINT) as f64 / 100.0;
        // No lighter than light text can be read on: the field, the lightest
        // thing on the bars, sits five points above the bar.
        let bar_l = ((l + chrome.bar_delta) / 100.0)
            .clamp(0.03, 0.95)
            .min(max_ground_lightness(BODY_TEXT, hue, chrome.bar_sat, TEXT) - 0.05);
        let edge_l = ((l + chrome.edge_delta) / 100.0).clamp(0.03, 0.95);
        let ground = from_hsl(hue, sat, l / 100.0);
        Ground {
            hue,
            ground,
            bar: from_hsl(hue, chrome.bar_sat, bar_l),
            edge: from_hsl(hue, chrome.bar_sat, edge_l),
            field: from_hsl(hue, chrome.bar_sat, (bar_l + 0.05).clamp(0.03, 0.95)),
            field_edge: from_hsl(hue, chrome.bar_sat, (bar_l + 0.11).clamp(0.03, 0.95)),
            wordmark: from_hsl(hue, 0.62, if bar_l < 0.5 { 0.64 } else { 0.36 }),
            text: floor(BODY_TEXT, ground, TEXT),
            text_dim: floor(DIM_TEXT, ground, TEXT),
        }
    }
}

/// The library's hue from its covers' samples (Ground.HueOf): their summed
/// hues, or the fallback when they agree on no color.
pub fn library_hue(sums: &[HueSum]) -> (f64, f64) {
    let mut all = HueSum::default();
    for s in sums {
        all.merge(*s);
    }
    all.hue().unwrap_or((FALLBACK_HUE, 0.0))
}

/// One cover's sample summed toward the library's hue.
pub fn hue_sum(sample: &Sample) -> HueSum {
    let mut s = HueSum::default();
    for (_, _, c) in sample.pixels() {
        s.add(c);
    }
    s
}

/// At most `most` of `n` covers, spread across the library (albums come
/// sorted by artist: a prefix would be a handful of artists).
pub fn spread(n: usize, most: usize) -> Vec<usize> {
    if n <= most {
        return (0..n).collect();
    }
    let step = n as f64 / most as f64;
    (0..most).map(|i| (i as f64 * step) as usize).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_floor_moves_only_what_falls_short_and_keeps_its_hue() {
        let ground = Rgb(60, 52, 44);
        assert_eq!(floor(BODY_TEXT, ground, TEXT), BODY_TEXT);
        let dim = floor(DIM_TEXT, from_hsl(30.0, 0.02, 0.40), TEXT);
        assert!(ratio(dim, from_hsl(30.0, 0.02, 0.40)) >= TEXT);
        assert!((to_hsl(dim).0 - to_hsl(DIM_TEXT).0).abs() < 8.0);
    }

    #[test]
    fn no_hue_is_the_fallback() {
        assert_eq!(library_hue(&[]), (FALLBACK_HUE, 0.0));
    }

    #[test]
    fn the_wall_text_and_bars_read_at_every_light() {
        for light in MIN_LIGHT..=MAX_LIGHT {
            for chrome in &CHROMES {
                let g = Ground::new(30.0, light, DEFAULT_TINT, chrome);
                assert!(ratio(g.text, g.ground) >= TEXT - 0.01);
                assert!(ratio(g.text_dim, g.ground) >= TEXT - 0.01);
                assert!(ratio(BODY_TEXT, g.bar) >= TEXT - 0.01, "{} at {light}", chrome.name);
            }
        }
        // The default: Light 21, Tint 2, ink.
        let g = Ground::new(30.0, DEFAULT_LIGHT, DEFAULT_TINT, &CHROMES[DEFAULT_CHROME]);
        assert!(luminance(g.bar) < luminance(g.ground));
    }

    #[test]
    fn covers_are_sampled_across_the_library() {
        assert_eq!(spread(3, 200), [0, 1, 2]);
        let s = spread(1000, 200);
        assert_eq!((s.len(), s[0], s[1], s[199]), (200, 0, 5, 995));
    }
}
