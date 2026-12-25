//! A sound's cover as the window's wallpaper: softened a little, so it is
//! known at a glance and its lettering does not compete with the words, and
//! veiled with the window's ground just enough for the words on it. Made once
//! for each cover, not at each frame.

use std::sync::Arc;

use vergence_scene::{Color, Image};

/// The softened picture's longer side at most: the window scales it up, and
/// nothing finer is left in it.
const SIDE: u32 = 600;
/// How far the softening reaches, of the longer side.
const SOFT: f32 = 0.006;
/// The brightest (dark style) and the darkest (light style) the veiled cover
/// is under the words, of 255.
const DARK_MOST: f32 = 78.0;
const LIGHT_LEAST: f32 = 200.0;

pub struct Backdrop {
    /// The cover it was made from.
    of: Arc<Image>,
    pub picture: Arc<Image>,
    /// How dark and how bright it is, but for its extremes.
    low: f32,
    high: f32,
}

impl Backdrop {
    pub fn new(cover: Arc<Image>) -> Backdrop {
        let picture = Arc::new(soften(&cover));
        let (low, high) = range(&picture);
        Backdrop { of: cover, picture, low, high }
    }

    pub fn is_of(&self, cover: &Arc<Image>) -> bool {
        Arc::ptr_eq(&self.of, cover)
    }

    /// The veil over it: the window's ground, as opaque as this cover needs.
    pub fn veil(&self, ground: Color, dark: bool) -> Color {
        let g = luma(ground.r, ground.g, ground.b);
        let need = match dark {
            true if self.high > DARK_MOST => (self.high - DARK_MOST) / (self.high - g).max(1.0),
            false if self.low < LIGHT_LEAST => (LIGHT_LEAST - self.low) / (g - self.low).max(1.0),
            _ => 0.0,
        };
        let need = need.clamp(0.45, 0.92);
        Color { a: (need * 255.0).round() as u8, ..ground }
    }
}

fn luma(r: u8, g: u8, b: u8) -> f32 {
    0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
}

/// The brightness a twentieth of the picture is under, and over.
fn range(img: &Image) -> (f32, f32) {
    let mut all: Vec<f32> = img.rgba.as_chunks::<4>().0.iter().map(|p| luma(p[0], p[1], p[2])).collect();
    if all.is_empty() {
        return (0.0, 255.0);
    }
    all.sort_by(f32::total_cmp);
    (all[all.len() / 20], all[all.len() - 1 - all.len() / 20])
}

/// The picture made small and blurred (three box blurs, near enough a Gaussian).
fn soften(img: &Image) -> Image {
    let (iw, ih) = (img.width.max(1), img.height.max(1));
    let k = (SIDE as f32 / iw.max(ih) as f32).min(1.0);
    let (w, h) = (((iw as f32 * k) as usize).max(1), ((ih as f32 * k) as usize).max(1));
    let mut px = vec![[0f32; 3]; w * h];
    for (y, line) in px.chunks_mut(w).enumerate() {
        let (y0, y1) = span(y, h, ih as usize);
        for (x, p) in line.iter_mut().enumerate() {
            let (x0, x1) = span(x, w, iw as usize);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let at = (sy * iw as usize + sx) * 4;
                    if let Some(s) = img.rgba.get(at..at + 3) {
                        (0..3).for_each(|c| p[c] += s[c] as f32);
                    }
                }
            }
            p.iter_mut().for_each(|v| *v /= ((y1 - y0) * (x1 - x0)) as f32);
        }
    }
    let r = ((w.max(h) as f32 * SOFT) as usize).max(1);
    for _ in 0..3 {
        px = blur_lines(&px, w, r);
        px = turned(&px, w);
        px = blur_lines(&px, h, r);
        px = turned(&px, h);
    }
    let rgba: Vec<u8> = px.iter().flat_map(|p| [p[0] as u8, p[1] as u8, p[2] as u8, 255]).collect();
    Image { width: w as u32, height: h as u32, rgba }
}

/// The source pixels small pixel `i` of `n` is the mean of.
fn span(i: usize, n: usize, of: usize) -> (usize, usize) {
    let a = i * of / n;
    (a, ((i + 1) * of / n).max(a + 1))
}

/// Each line's pixels the mean of those within `r`, the edges carried on.
fn blur_lines(px: &[[f32; 3]], w: usize, r: usize) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(px.len());
    for line in px.chunks(w) {
        let at = |i: isize| line[i.clamp(0, line.len() as isize - 1) as usize];
        let r = r as isize;
        let mut sum = [0f32; 3];
        for i in -r..=r {
            (0..3).for_each(|c| sum[c] += at(i)[c]);
        }
        for i in 0..line.len() as isize {
            out.push(sum.map(|v| v / (2 * r + 1) as f32));
            (0..3).for_each(|c| sum[c] += at(i + r + 1)[c] - at(i - r)[c]);
        }
    }
    out
}

/// Columns for lines, of a picture `w` wide.
fn turned(px: &[[f32; 3]], w: usize) -> Vec<[f32; 3]> {
    (0..w).flat_map(|x| px.iter().skip(x).step_by(w).copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(w: u32, h: u32, c: [u8; 3]) -> Arc<Image> {
        let rgba: Vec<u8> = (0..w * h).flat_map(|_| [c[0], c[1], c[2], 255]).collect();
        Arc::new(Image { width: w, height: h, rgba })
    }

    #[test]
    fn a_plain_cover_stays_its_color_and_shape() {
        let b = Backdrop::new(plain(640, 480, [200, 100, 50]));
        assert_eq!((b.picture.width, b.picture.height), (600, 450));
        let p = &b.picture.rgba[..4];
        assert!(p[0].abs_diff(200) <= 1 && p[1].abs_diff(100) <= 1 && p[2].abs_diff(50) <= 1 && p[3] == 255, "{p:?}");
        // A single pixel is no trouble.
        assert_eq!(Backdrop::new(plain(1, 1, [9, 9, 9])).picture.width, 1);
    }

    #[test]
    fn the_veil_is_as_thick_as_the_cover_needs() {
        let (dark, light) = (Color::rgb(30, 30, 30), Color::rgb(246, 246, 244));
        let (white, black) = (Backdrop::new(plain(8, 8, [255; 3])), Backdrop::new(plain(8, 8, [0; 3])));
        // White under a dark window: brought down to what words read on.
        let v = white.veil(dark, true).a as f32 / 255.0;
        assert!((255.0 * (1.0 - v) + 30.0 * v - DARK_MOST).abs() < 2.0, "{v}");
        // Black under a light one: brought up.
        let v = black.veil(light, false).a as f32 / 255.0;
        assert!((246.0 * v - LIGHT_LEAST).abs() < 3.0, "{v}");
        // One that is dark already keeps the most of itself.
        assert_eq!(black.veil(dark, true).a, 115);
    }
}
