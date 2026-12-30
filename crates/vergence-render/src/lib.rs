//! A scene into pixels: the CPU renderer (the reference) and the GPU renderer, which must agree.
//!
//! Whitepaper §6.10; toolkit milestone 1. Used by vergence-ui (every toolkit window), the server
//! (windows drawn from their scenes, its own drawing), vergence-bar and the apps that draw on
//! their own. Uses vergence-scene (what to draw) and vergence-text (glyphs).
//!
//! - **the CPU renderer** ([`Cpu`], cpu.rs), the reference: plain software, in horizontal bands
//!   across the cores. It is what tests compare against, what draws on a machine without a GPU,
//!   and what draws a window that changes once;
//! - **the GPU renderer** ([`Gpu`], gpu.rs; the system's graphics interfaces in gl.rs), for
//!   everything else: the same prepared shapes, with the same coverage arithmetic.
//!
//! A scene is in reference units; a renderer is told the scale (pixels per unit) of the monitor
//! it draws for, so the same scene comes out sharp at any density. Glyphs come from
//! `vergence_text`'s cache, rasterized at the exact pixel size and tinted here, so color costs
//! nothing.
//!
//! The result is a [`Pixmap`]: 8-bit RGBA with alpha multiplied in, rows from the top. Colors
//! are blended as they are stored (sRGB values, no linearization), which is what toolkits and
//! terminals do and what the GPU renderer matches.
//!
//! Start reading: [`Pixmap`], then cpu.rs (the reference), then gpu.rs; blur.rs and round.rs
//! for the frost and rounded corners.
//!
//! Rules: a renderer takes a scene from anyone: it validates before it draws, and refuses sizes
//! that would need an absurd buffer. A change to one renderer's output is made in the other too.

pub mod blur;
pub mod cpu;
mod gl;
pub mod gpu;
pub mod layers;
pub mod round;
pub mod textlook;
pub mod transport;

use std::fmt;

pub use cpu::{Cpu, Order, Target};
pub use gl::preload as preload_gpu_libraries;
pub use gpu::{Gpu, GpuBuffer, GpuError, GpuTimes};
use vergence_scene::{Color, Glyph, Point, Scene, SceneError};
use vergence_text::{FaceId, Fonts};

/// The largest side of a picture, in pixels, and the most pixels in one.
pub const MAX_SIDE: u32 = 32_768;
pub const MAX_PIXELS: u64 = 256 << 20;
/// The largest scale (pixels per reference unit).
pub const MAX_SCALE: f32 = 64.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// The scene is not valid.
    Scene(SceneError),
    /// The scale is not a positive, finite, bounded number.
    Scale,
    /// The picture would be larger than a renderer will make.
    TooLarge,
    /// The pixmap given to draw into is not this scene's size at this scale.
    Size,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::Scene(e) => write!(f, "invalid scene: {e}"),
            RenderError::Scale => write!(f, "bad scale"),
            RenderError::TooLarge => write!(f, "the picture would be too large"),
            RenderError::Size => write!(f, "the pixmap is not the scene's size"),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<SceneError> for RenderError {
    fn from(e: SceneError) -> Self {
        RenderError::Scene(e)
    }
}

/// How far over a whole pixel a side may be and still be that pixel: the
/// scale comes as f32 (420 points at 1.2 were 504.00003 pixels, drawn as
/// 505 where the server shows 504, cropping the last row, as the geometry
/// tests found). The server's points_of rounds the same way.
pub const PIXEL_SLACK: f64 = 1e-3;

/// About how much work drawing a scene at `scale` is, in pixels touched:
/// each command's area on the window (clipped to it), glyphs by their size,
/// a terminal's cells by theirs, pictures by their own pixels too, and a
/// little for each command. Not exact; for a server to refuse a scene too
/// costly to draw before drawing it (display lists step 6). Never panics,
/// whatever the scene; saturates.
pub fn cost(scene: &Scene, scale: f32) -> u64 {
    let s = if scale.is_finite() && scale > 0.0 { scale.min(MAX_SCALE) as f64 } else { 1.0 };
    let (sw, sh) = (scene.width.max(0.0) as f64, scene.height.max(0.0) as f64);
    let whole = sw * sh * s * s;
    let clip = |r: &vergence_scene::Rect| -> f64 {
        let (x0, y0) = ((r.x as f64).max(0.0), (r.y as f64).max(0.0));
        let (x1, y1) = (((r.x + r.w) as f64).min(sw), ((r.y + r.h) as f64).min(sh));
        let a = (x1 - x0).max(0.0) * (y1 - y0).max(0.0) * s * s;
        if a.is_finite() { a } else { whole }
    };
    let mut total = 0.0f64;
    for c in &scene.commands {
        use vergence_scene::Command as C;
        let work = match c {
            C::Fill { rect, .. } => clip(rect),
            C::Stroke { rect, width, .. } => {
                clip(rect).min(2.0 * ((rect.w + rect.h).abs() as f64) * (*width as f64).abs().max(1.0) * s * s)
            }
            C::Line { from, to, width, .. } => {
                (((to.x - from.x) as f64).hypot((to.y - from.y) as f64) * (*width as f64).abs().max(1.0) * s * s)
                    .min(whole)
            }
            C::Glyphs { size, glyphs, .. } => glyphs.len() as f64 * ((*size as f64).abs() * s).powi(2).min(whole),
            C::Image { image, rect, .. } => {
                clip(rect) + scene.images.get(*image as usize).map_or(0.0, |i| i.width as f64 * i.height as f64 / 4.0)
            }
            C::Cells { cell_w, cell_h, cells, .. } => {
                cells.len() as f64 * ((*cell_w as f64).abs() * (*cell_h as f64).abs() * s * s).min(whole)
            }
            _ => 0.0,
        };
        // Each glyph and cell is capped at the window's area above; a whole
        // run of them is not (60,000 glyphs are 60,000 draws).
        total += 32.0 + if work.is_finite() { work } else { whole };
    }
    if total.is_finite() { total.min(u64::MAX as f64) as u64 } else { u64::MAX }
}

/// The size in pixels of a scene drawn at `scale`: every started pixel counts.
pub fn pixel_size(scene: &Scene, scale: f32) -> Result<(u32, u32), RenderError> {
    if !(scale.is_finite() && scale > 0.0 && scale <= MAX_SCALE) {
        return Err(RenderError::Scale);
    }
    let side = |points: f32| (points as f64 * scale as f64 - PIXEL_SLACK).ceil() as f32;
    let (w, h) = (side(scene.width), side(scene.height));
    if !(w >= 1.0 && h >= 1.0 && w <= MAX_SIDE as f32 && h <= MAX_SIDE as f32) || (w as u64) * (h as u64) > MAX_PIXELS {
        return Err(RenderError::TooLarge);
    }
    Ok((w as u32, h as u32))
}

/// A region of a scene (reference units) as the pixels it covers at
/// `scale` in a `width` x `height` picture: [x, y, width, height], rounded
/// outward, inside the picture. None if it covers nothing.
pub fn region_pixels(r: vergence_scene::Rect, scale: f32, width: u32, height: u32) -> Option<[i32; 4]> {
    let x0 = ((r.x * scale).floor() as i64).clamp(0, width as i64);
    let y0 = ((r.y * scale).floor() as i64).clamp(0, height as i64);
    let x1 = (((r.x + r.w) * scale).ceil() as i64).clamp(0, width as i64);
    let y1 = (((r.y + r.h) * scale).ceil() as i64).clamp(0, height as i64);
    (x1 > x0 && y1 > y0).then(|| [x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32])
}

/// A picture: `width` x `height` pixels, four bytes each (red, green, blue,
/// alpha, with alpha multiplied into the colors), rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixmap {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Pixmap {
    /// A transparent picture.
    pub fn new(width: u32, height: u32) -> Pixmap {
        Pixmap { width, height, data: vec![0; width as usize * height as usize * 4] }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }

    /// A number that changes if any pixel does (FNV-1a), for comparing
    /// pictures in tests and across machines.
    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.width.to_le_bytes().iter().chain(self.height.to_le_bytes().iter()).chain(self.data.iter()) {
            h = (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    /// The same picture with alpha not multiplied in, as PNG and most file
    /// formats want it.
    pub fn straight_rgba(&self) -> Vec<u8> {
        let mut out = self.data.clone();
        for p in out.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a != 0 && a != 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        out
    }
}

/// Adds one line of text to a scene: laid out by `fonts` in `face` at `size`
/// (reference units to the em), its first baseline origin at `origin`, one
/// glyph run per font the line needs. Returns the line's width.
pub fn text(
    scene: &mut Scene,
    fonts: &mut Fonts,
    face: FaceId,
    size: f32,
    color: Color,
    origin: Point,
    text: &str,
) -> f32 {
    let laid = fonts.layout(face, size, text);
    put(scene, fonts, size, color, origin, laid)
}

/// As [`text`], with the font's proportional digits (Fonts::layout_proportional):
/// long-form text, a document's paragraphs, an editor's lines.
pub fn text_proportional(
    scene: &mut Scene,
    fonts: &mut Fonts,
    face: FaceId,
    size: f32,
    color: Color,
    origin: Point,
    text: &str,
) -> f32 {
    let laid = fonts.layout_proportional(face, size, text);
    put(scene, fonts, size, color, origin, laid)
}

fn put(
    scene: &mut Scene,
    fonts: &mut Fonts,
    size: f32,
    color: Color,
    origin: Point,
    (runs, width): (Vec<vergence_text::Run>, f32),
) -> f32 {
    for run in runs {
        let name = fonts.name(run.face);
        let font = scene.font(&name.family, name.weight, name.italic);
        let glyphs = run.glyphs.iter().map(|g| Glyph { id: g.glyph, x: g.x, y: g.y }).collect();
        scene.glyphs(font, size, color, origin, glyphs);
    }
    width
}

#[cfg(test)]
mod cost_tests {
    use super::*;
    use vergence_scene::{Color, Command, Glyph, Point, Rect, Scene};

    fn scene(commands: Vec<Command>) -> Scene {
        Scene { width: 400.0, height: 300.0, fonts: Vec::new(), images: Vec::new(), commands }
    }

    #[test]
    fn a_window_costs_about_its_pixels() {
        let fill = Command::Fill {
            rect: Rect { x: 0.0, y: 0.0, w: 400.0, h: 300.0 },
            radius: 0.0,
            color: Color::rgb(1, 2, 3),
        };
        assert_eq!(cost(&scene(vec![fill.clone()]), 1.0), 120_000 + 32);
        assert_eq!(cost(&scene(vec![fill.clone()]), 2.0), 480_000 + 32);
        // Off the window costs nothing but the command.
        let off = Command::Fill {
            rect: Rect { x: 1000.0, y: 1000.0, w: 1e6, h: 1e6 },
            radius: 0.0,
            color: Color::rgb(1, 2, 3),
        };
        assert_eq!(cost(&scene(vec![off]), 1.0), 32);
        // A huge rectangle costs the window, no more.
        let huge =
            Command::Fill { rect: Rect { x: -1e6, y: -1e6, w: 2e6, h: 2e6 }, radius: 0.0, color: Color::rgb(1, 2, 3) };
        assert_eq!(cost(&scene(vec![huge]), 1.0), 120_000 + 32);
    }

    #[test]
    fn a_flood_of_large_glyphs_is_costly() {
        let glyphs: Vec<Glyph> = (0..60_000).map(|i| Glyph { id: 36, x: (i % 400) as f32, y: 100.0 }).collect();
        let run = Command::Glyphs {
            font: 0,
            size: 4000.0,
            color: Color::rgb(0, 0, 0),
            origin: Point { x: 0.0, y: 0.0 },
            glyphs: glyphs.into(),
        };
        let s = scene(vec![run; 20]);
        assert!(cost(&s, 2.0) > 400_000_000, "{}", cost(&s, 2.0));
    }

    #[test]
    fn never_panics_on_odd_numbers() {
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e30, 1e-30, 1.0] {
            let s = Scene {
                width: f32::MAX,
                height: f32::MAX,
                fonts: Vec::new(),
                images: Vec::new(),
                commands: vec![Command::Line {
                    from: Point { x: f32::MIN, y: 0.0 },
                    to: Point { x: f32::MAX, y: 0.0 },
                    width: f32::MAX,
                    color: Color::rgb(0, 0, 0),
                }],
            };
            let _ = cost(&s, scale);
        }
    }
}
