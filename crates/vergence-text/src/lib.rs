//! Text for the toolkit and the server: which font, which glyph, where it goes, and what it looks
//! like.
//!
//! Whitepaper §6.10; toolkit milestone 1, step 1; text milestone 1. Used by vergence-render (the
//! glyph cache), vergence-ui and vergence-widgets (measuring and laying out text), the server's
//! own drawing, vergence-bar, vergence-pdf (fonts) and the apps that draw on their own.
//!
//! [`Fonts`] is the whole of it:
//!
//! - [`Fonts::face`] finds a face by family (or "monospace", "sans-serif", "serif"), weight and
//!   slant among the fonts on this machine (db.rs). A variable font is set to the weight asked
//!   for.
//! - [`Fonts::glyph`] turns a character into a glyph of that face, or of the nearest face that
//!   has the character (fallback), remembered per character.
//! - A family or character not found sends a look at the font directories (at most every
//!   [`REFRESH_EVERY`]): fonts installed while a program runs are used without restarting it,
//!   the server above all, which draws every program's text by the family names in its scene.
//! - [`Fonts::layout`] places a line of text: runs of glyphs, one run per face, with kerning
//!   (the font's `GPOS` kerning, read by kern.rs, else its legacy `kern` table). Sizes and
//!   positions are in whatever unit the size was given in (reference units for a scene).
//! - [`Fonts::raster`] is the glyph cache: a glyph's coverage as a bitmap for one size in pixels
//!   and one of four sub-pixel positions. **Color is not part of the key**, so a glyph is
//!   rasterized once however many colors it is drawn in; the renderer tints the coverage.
//!
//! Plain text only: left to right, one character one glyph, combining marks as their fonts place
//! them (zero advance, drawn over the glyph before). Shaping for scripts that need it,
//! right-to-left text and input methods are open (whitepaper §10, question 8). Outlines are not
//! hinted; small text has its x-height put on a whole pixel and its strokes darkened instead
//! (hint.rs, text milestone 1).
//!
//! Uses ab_glyph (borrowed, whitepaper §8) to read and rasterize glyph outlines; no other
//! vergence crate.
//!
//! Start reading: [`Fonts`], then db.rs (finding faces), sfnt.rs (a font file's own
//! description), kern.rs and hint.rs.
//!
//! Rule: every font file is untrusted; sfnt.rs, which is ours, bounds-checks every read, and
//! the fuzz tests (fuzz.rs) feed it damage.

pub mod db;
pub mod gsub;
pub mod hint;
pub mod kern;
pub mod sfnt;
pub mod unicode;
pub mod weight;

#[cfg(test)]
mod fuzz;

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use ab_glyph::{Font, FontVec, GlyphId, GlyphImageFormat, PxScale, VariableFont, point};

use crate::db::FontDb;

/// The largest font file loaded, the largest em in pixels a glyph is
/// rasterized at, the largest bitmap, and when the cache is emptied.
const MAX_FONT_FILE: u64 = 64 << 20;
const MAX_EM_PX: f32 = 8192.0;
const MAX_BITMAP: usize = 16 << 20;
const MAX_CACHE_BYTES: usize = 64 << 20;

/// How often, at most, a miss looks for newly installed fonts. A scene that
/// names a family this machine lacks asks again every frame; the look itself
/// reads only the font directories' times (db.rs, `FontDb::refresh`).
pub const REFRESH_EVERY: Duration = Duration::from_secs(3);

/// A face in use: an index into this [`Fonts`]' loaded faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FaceId(pub u32);

/// A face's name, as a scene carries it (`vergence_scene::FontRef`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontName {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

/// A face's vertical measures at one size, in the size's unit: how far the
/// tallest glyphs rise above the baseline, how far the deepest fall below it,
/// and the extra space the font asks for between lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
}

/// A glyph and where its origin sits on the line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub glyph: u32,
    pub x: f32,
    pub y: f32,
}

/// Glyphs of one face, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub face: FaceId,
    pub glyphs: Vec<Placed>,
}

/// As a scene's runs: they say which letters a secret has.
impl Drop for Run {
    fn drop(&mut self) {
        self.glyphs.fill(Placed { glyph: 0, x: 0.0, y: 0.0 });
        std::hint::black_box(self.glyphs.as_ptr());
    }
}

/// A glyph's coverage: `width` x `height` values, 0 (nothing) to 255
/// (covered), rows from the top. Its top-left pixel goes at `left`, `top`
/// from the glyph's origin on the baseline (`top` is negative above it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub alpha: Vec<u8>,
    /// A color glyph (an emoji's picture): its own colors, red, green,
    /// blue and alpha a pixel (alpha not multiplied in), drawn as they are
    /// rather than in the text's color. `alpha` is its alpha.
    pub color: Option<Vec<u8>>,
}

struct Loaded {
    /// The face's place in the database.
    entry: usize,
    /// The weight it is drawn at (a variable font's setting, else its own).
    weight: u16,
    font: FontVec,
    units: f32,
    /// Its `GPOS` kerning at its own weight (None: the legacy `kern` table, if any).
    kerning: Option<kern::Kerning>,
    /// Its x-height in font units (OS/2 sxHeight; 0 if unknown), for
    /// hint.rs.
    x_height: f32,
    /// Its optical size axis (`opsz`: least, default, most), if it has
    /// one, and the setting this instance is drawn at (0 for the default).
    opsz_axis: Option<(f32, f32, f32)>,
    opsz: u16,
    /// Its glyphs are color pictures (an emoji font), and the ligatures that
    /// make one glyph of a sequence (read for those fonts only).
    color: bool,
    ligatures: Option<gsub::Ligatures>,
    /// Its tabular figures (`tnum`): digits all of one width, which
    /// [`Fonts::layout`] sets.
    figures: Option<gsub::Singles>,
}

impl Loaded {
    /// The kerning between two glyphs, in font units.
    fn kern(&self, a: u32, b: u32) -> f32 {
        match &self.kerning {
            Some(k) => k.pair(glyph_id(a).0, glyph_id(b).0),
            None => self.font.kern_unscaled(glyph_id(a), glyph_id(b)),
        }
    }
}

/// How many glyphs the cache's quick front holds (a power of two).
const FRONT: usize = 2048;

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
struct GlyphKey {
    face: FaceId,
    glyph: u32,
    /// The em in 1/64 pixel.
    size: u32,
    /// The screen's scale in 1/64 (the darkening follows it, hint.rs).
    scale: u16,
    sub_x: u8,
}

pub struct Fonts {
    db: FontDb,
    loaded: Vec<Loaded>,
    /// Database entry, weight and optical size (0: the default) -> the
    /// loaded face (None: it would not load).
    by_entry: HashMap<(usize, u16, u16), Option<FaceId>>,
    /// The face and glyph that stand in for a character a face lacks.
    fallbacks: HashMap<(FaceId, char), (FaceId, u32)>,
    /// The emoji font that draws a character, for text in a face (None: none has it).
    color_faces: HashMap<(FaceId, char), Option<FaceId>>,
    /// The glyph each cluster asked for as an emoji was found to be.
    clusters: HashMap<(FaceId, Box<str>), (FaceId, u32)>,
    cache: HashMap<GlyphKey, Option<Arc<Bitmap>>>,
    /// The glyphs asked for most lately, each at the one place its key
    /// maps to: a frame of text asks for the same few hundred again and
    /// again, and finds them here without the cache's own, slower, hash
    /// (which stays as it is: its keys come from scenes, which may come
    /// from a program that means harm, and it does not degrade under
    /// chosen keys). A miss here costs nothing but that lookup.
    front: Vec<Option<(GlyphKey, Option<Arc<Bitmap>>)>>,
    cache_bytes: usize,
    /// When a miss last looked for new fonts, and how often it may.
    looked: Option<Instant>,
    refresh_every: Duration,
    /// The text weight the faces and glyphs were made at: another, and they
    /// are made again ([`Fonts::follow_weight`]).
    weight: crate::weight::Weight,
}

impl Fonts {
    /// With the fonts installed on this machine.
    pub fn system() -> Fonts {
        Fonts::new(FontDb::system())
    }

    pub fn new(db: FontDb) -> Fonts {
        Fonts {
            db,
            loaded: Vec::new(),
            by_entry: HashMap::new(),
            fallbacks: HashMap::new(),
            color_faces: HashMap::new(),
            clusters: HashMap::new(),
            cache: HashMap::new(),
            front: vec![None; FRONT],
            cache_bytes: 0,
            looked: None,
            refresh_every: REFRESH_EVERY,
            weight: crate::weight::now(),
        }
    }

    pub fn db(&self) -> &FontDb {
        &self.db
    }

    /// The desktop's text weight changed (weight.rs): faces are looked up
    /// and loaded again at the new weight, and glyphs drawn again. Faces
    /// already loaded stay, so a FaceId held anywhere still names a face;
    /// what asks again gets the new one.
    fn follow_weight(&mut self) {
        let now = crate::weight::now();
        if now != self.weight {
            self.weight = now;
            self.by_entry.clear();
            self.fallbacks.clear();
            self.color_faces.clear();
            self.clusters.clear();
            self.cache.clear();
            self.front.fill(None);
            self.cache_bytes = 0;
        }
    }

    /// The face for a family (or a generic name) at a weight and slant, the
    /// nearest the machine has. None if there is no such family, or no font
    /// at all.
    pub fn face(&mut self, family: &str, weight: u16, italic: bool) -> Option<FaceId> {
        self.follow_weight();
        let entry = match self.db.find(family, weight, italic) {
            Some(entry) => entry,
            None if self.look_for_new_fonts() => self.db.find(family, weight, italic)?,
            None => return None,
        };
        self.load(entry, weight)
    }

    /// After a miss: add any fonts installed since the last look (not more
    /// often than `refresh_every`), forgetting the characters no face had
    /// so they are searched for again. True if faces were added.
    fn look_for_new_fonts(&mut self) -> bool {
        if self.looked.is_some_and(|t| t.elapsed() < self.refresh_every) {
            return false;
        }
        self.looked = Some(Instant::now());
        if !self.db.refresh() {
            return false;
        }
        self.fallbacks.retain(|_, (_, glyph)| *glyph != 0);
        self.color_faces.retain(|_, face| face.is_some());
        self.clusters.clear();
        true
    }

    fn load(&mut self, entry: usize, weight: u16) -> Option<FaceId> {
        self.load_at(entry, weight, 0)
    }

    fn load_at(&mut self, entry: usize, weight: u16, opsz: u16) -> Option<FaceId> {
        let info = &self.db.faces.get(entry)?.info;
        let weight = match info.weight_axis {
            Some((min, max)) => weight.clamp(min, max),
            None => info.weight,
        };
        if let Some(known) = self.by_entry.get(&(entry, weight, opsz)) {
            return *known;
        }
        let face = self.read(entry, weight, opsz).map(|l| {
            self.loaded.push(l);
            FaceId(self.loaded.len() as u32 - 1)
        });
        self.by_entry.insert((entry, weight, opsz), face);
        face
    }

    fn read(&self, entry: usize, weight: u16, opsz: u16) -> Option<Loaded> {
        let e = &self.db.faces[entry];
        if std::fs::metadata(&e.path).ok()?.len() > MAX_FONT_FILE {
            return None;
        }
        let bytes = std::fs::read(&e.path).ok()?;
        let opsz_axis = kern::axis(&bytes, e.info.index, b"opsz");
        let mut settings: Vec<([u8; 4], f32)> = Vec::new();
        if let Some((lo, hi)) = e.info.weight_axis {
            // The desktop's text weight moves every weight asked for (weight.rs).
            let w = (weight as f32 + crate::weight::now().shift()).clamp(lo as f32, hi as f32);
            settings.push((*b"wght", w));
        }
        if opsz != 0 && opsz_axis.is_some() {
            settings.push((*b"opsz", opsz as f32));
        }
        let kerning = kern::Kerning::read(&bytes, e.info.index, &kern::coordinates(&bytes, e.info.index, &settings));
        // OS/2 version 2 and later carry sxHeight at 86.
        let x_height = kern::table(&bytes, e.info.index, b"OS/2")
            .filter(|t| t.len() >= 88 && u16::from_be_bytes([t[0], t[1]]) >= 2)
            .map_or(0.0, |t| i16::from_be_bytes([t[86], t[87]]).max(0) as f32);
        let mut font = FontVec::try_from_vec_and_index(bytes, e.info.index).ok()?;
        for (tag, value) in &settings {
            font.set_variation(tag, *value);
        }
        let units = font.units_per_em().filter(|u| *u > 0.0)?;
        let color = e.info.color;
        let ligatures = if color { gsub::Ligatures::read(font.as_slice(), e.info.index) } else { None };
        let figures = if color { None } else { gsub::Singles::read(font.as_slice(), e.info.index, b"tnum") };
        Some(Loaded {
            entry,
            weight,
            font,
            units,
            kerning,
            x_height,
            opsz_axis,
            opsz: if opsz_axis.is_some() { opsz } else { 0 },
            color,
            ligatures,
            figures,
        })
    }

    /// The instance of `face` for text `size` units tall (text milestone 1,
    /// step 4): a variable font with an optical size axis set to the size
    /// (whole units, within the axis), as browsers do
    /// (`font-optical-sizing: auto`), so Inter's headings take its display
    /// cut. The face itself when it has no such axis, or the size is its
    /// default. Layout and the renderers both ask for it, so they agree;
    /// scenes keep naming the face (Fonts::name is the same).
    pub fn sized(&mut self, face: FaceId, size: f32) -> FaceId {
        let Some(l) = self.loaded.get(face.0 as usize) else { return face };
        let Some((min, default, max)) = l.opsz_axis else { return face };
        if !size.is_finite() {
            return face;
        }
        let want = size.round().clamp(min, max);
        let opsz = if (want - default).abs() < 0.5 { 0 } else { want as u16 };
        if opsz == l.opsz {
            return face;
        }
        let (entry, weight) = (l.entry, l.weight);
        self.load_at(entry, weight, opsz).unwrap_or(face)
    }

    /// The face's name, for a scene's font table.
    pub fn name(&self, face: FaceId) -> FontName {
        let l = &self.loaded[face.0 as usize];
        let info = &self.db.faces[l.entry].info;
        FontName { family: info.family.clone(), weight: l.weight, italic: info.italic }
    }

    pub fn is_monospace(&self, face: FaceId) -> bool {
        self.db.faces[self.loaded[face.0 as usize].entry].info.monospace
    }

    pub fn metrics(&self, face: FaceId, size: f32) -> Metrics {
        let l = &self.loaded[face.0 as usize];
        let k = size / l.units;
        Metrics {
            ascent: l.font.ascent_unscaled() * k,
            descent: -l.font.descent_unscaled() * k,
            line_gap: l.font.line_gap_unscaled() * k,
        }
    }

    /// The glyph for `c` in `face`, or in the nearest face that has it. If
    /// no font on the machine has it, the face's own "missing" glyph (0).
    pub fn glyph(&mut self, face: FaceId, c: char) -> (FaceId, u32) {
        let own = self.loaded[face.0 as usize].font.glyph_id(c).0;
        if own != 0 {
            return (face, own as u32);
        }
        if let Some(known) = self.fallbacks.get(&(face, c)).copied() {
            // A character no face had: worth asking again once fonts are added.
            if known.1 != 0 || !self.look_for_new_fonts() {
                return known;
            }
        }
        let found = self.search_fallback(face, c);
        let found = if found.1 == 0 && self.look_for_new_fonts() { self.search_fallback(face, c) } else { found };
        self.fallbacks.insert((face, c), found);
        found
    }

    /// The glyph for a grapheme cluster (an emoji with its skin tone, a
    /// family joined by zero-width joiners, a flag) set in `face`, drawn as
    /// an emoji: the emoji font's one glyph for the whole sequence (its
    /// ligature), else its glyph for the first character. Without an emoji
    /// font that has it, the first character's glyph as [`Fonts::glyph`]
    /// finds it.
    pub fn emoji(&mut self, face: FaceId, cluster: &str) -> (FaceId, u32) {
        let Some(first) = cluster.chars().next() else { return (face, 0) };
        if let Some(known) = self.clusters.get(&(face, cluster.into())) {
            return *known;
        }
        let found = match self.color_face(face, first) {
            Some(color) => {
                let l = &self.loaded[color.0 as usize];
                // Characters the font has no glyph for (a variation selector, often) are left out.
                let mut glyphs: Vec<u16> =
                    cluster.chars().map(|c| l.font.glyph_id(c).0).filter(|g| *g != 0).take(64).collect();
                if let Some(lig) = &l.ligatures {
                    lig.apply(&mut glyphs);
                }
                match glyphs.first() {
                    Some(g) => (color, *g as u32),
                    None => self.glyph(face, first),
                }
            }
            None => self.glyph(face, first),
        };
        if self.clusters.len() >= 4096 {
            self.clusters.clear();
        }
        self.clusters.insert((face, cluster.into()), found);
        found
    }

    /// The emoji font that has `c`, for text in `face`.
    fn color_face(&mut self, face: FaceId, c: char) -> Option<FaceId> {
        if self.loaded[face.0 as usize].color {
            return Some(face);
        }
        if let Some(known) = self.color_faces.get(&(face, c)) {
            return *known;
        }
        let (entry, weight) = (self.loaded[face.0 as usize].entry, self.loaded[face.0 as usize].weight);
        let found = self.db.fallback_color(c, entry).and_then(|other| self.load(other, weight));
        self.color_faces.insert((face, c), found);
        found
    }

    fn search_fallback(&mut self, face: FaceId, c: char) -> (FaceId, u32) {
        let (entry, weight) = (self.loaded[face.0 as usize].entry, self.loaded[face.0 as usize].weight);
        self.db
            .fallback(c, entry)
            .and_then(|other| self.load(other, weight))
            .map(|f| (f, self.loaded[f.0 as usize].font.glyph_id(c).0 as u32))
            // A face may list a character and still have no glyph for it.
            .filter(|(_, g)| *g != 0)
            .unwrap_or((face, 0))
    }

    /// How far the line moves on after this glyph, at `size`.
    pub fn advance(&mut self, face: FaceId, glyph: u32, size: f32) -> f32 {
        let face = self.sized(face, size);
        let l = &self.loaded[face.0 as usize];
        l.font.h_advance_unscaled(glyph_id(glyph)) * size / l.units
    }

    /// One line of text set in `face` at `size`: its runs, and its width.
    /// Control characters are left out. The digits are the face's tabular
    /// figures where it has them (`tnum`): each as wide as the others, so
    /// numbers set one under another line up (a column of times, a counting
    /// clock): the desktop's interface text. Long-form text (a document, a
    /// page) is set with [`Fonts::layout_proportional`].
    pub fn layout(&mut self, face: FaceId, size: f32, text: &str) -> (Vec<Run>, f32) {
        self.layout_with(face, size, text, true)
    }

    /// As [`Fonts::layout`], with the font's own proportional digits: for
    /// text read as prose (an editor's text, a document's paragraphs), where
    /// a number sits among words.
    pub fn layout_proportional(&mut self, face: FaceId, size: f32, text: &str) -> (Vec<Run>, f32) {
        self.layout_with(face, size, text, false)
    }

    fn layout_with(&mut self, face: FaceId, size: f32, text: &str, figures: bool) -> (Vec<Run>, f32) {
        let mut runs: Vec<Run> = Vec::new();
        let mut pen = 0.0f32;
        let mut prev: Option<(FaceId, u32)> = None;
        let mut prev_digit = false;
        for c in text.chars().filter(|c| !c.is_control()) {
            let (f, mut g) = self.glyph(face, c);
            let tabular = figures && c.is_ascii_digit();
            if tabular && let Some(t) = self.loaded[f.0 as usize].figures.as_ref().and_then(|s| s.get(g as u16)) {
                g = t as u32;
            }
            // Measured in the instance drawn for this size (optical sizes);
            // the run names the face itself.
            let at = self.sized(f, size);
            let l = &self.loaded[at.0 as usize];
            // No kerning beside a tabular figure: its width is the point.
            if let Some((pf, pg)) = prev
                && pf == f
                && !tabular
                && !prev_digit
            {
                pen += l.kern(pg, g) * size / l.units;
            }
            match runs.last_mut() {
                Some(run) if run.face == f => run.glyphs.push(Placed { glyph: g, x: pen, y: 0.0 }),
                _ => {
                    // Room for a line at once: what grows leaves copies behind.
                    // Less for those after it, of which there can be many.
                    let mut glyphs = Vec::with_capacity(text.len().min(if runs.is_empty() { 1024 } else { 32 }));
                    glyphs.push(Placed { glyph: g, x: pen, y: 0.0 });
                    runs.push(Run { face: f, glyphs });
                }
            }
            pen += l.font.h_advance_unscaled(glyph_id(g)) * size / l.units;
            prev = Some((f, g));
            prev_digit = tabular;
        }
        (runs, pen)
    }

    /// The glyph's coverage with the em `em_px` pixels tall, its origin
    /// `sub_x` quarter-pixels right of a whole pixel (0 to 3). None for a
    /// glyph with nothing to draw (a space), or a size that makes no sense.
    /// Rasterized once and kept; the bitmap is shared, not copied, so a
    /// renderer can hold on to it across threads.
    pub fn raster(&mut self, face: FaceId, glyph: u32, em_px: f32, sub_x: u8) -> Option<Arc<Bitmap>> {
        self.raster_at(face, glyph, em_px, 1.0, sub_x)
    }

    /// As [`Fonts::raster`], on a screen at `scale`: the strokes widened for
    /// the size in points, so text has the same weight at every scale.
    pub fn raster_at(&mut self, face: FaceId, glyph: u32, em_px: f32, scale: f32, sub_x: u8) -> Option<Arc<Bitmap>> {
        self.follow_weight();
        if !(em_px.is_finite() && em_px > 0.0 && em_px <= MAX_EM_PX) {
            return None;
        }
        let scale = if scale.is_finite() && scale > 0.0 { scale.min(16.0) } else { 1.0 };
        let key = GlyphKey {
            face,
            glyph,
            size: (em_px * 64.0).round() as u32,
            scale: (scale * 64.0).round() as u16,
            sub_x: sub_x & 3,
        };
        let slot = (glyph.wrapping_mul(0x9e37_79b1)
            ^ key.size.wrapping_mul(0x85eb_ca6b)
            ^ (face.0 << 7)
            ^ ((key.scale as u32) << 17)
            ^ key.sub_x as u32) as usize
            >> 3
            & (FRONT - 1);
        if let Some((k, bitmap)) = &self.front[slot]
            && *k == key
        {
            return bitmap.clone();
        }
        let bitmap = match self.cache.get(&key) {
            Some(known) => known.clone(),
            None => {
                let bitmap = self
                    .rasterize(face, glyph, key.size as f32 / 64.0, key.scale as f32 / 64.0, key.sub_x)
                    .map(Arc::new);
                if self.cache_bytes > MAX_CACHE_BYTES {
                    self.cache.clear();
                    self.front.fill(None);
                    self.cache_bytes = 0;
                }
                self.cache_bytes +=
                    bitmap.as_ref().map_or(0, |b| b.alpha.len() + b.color.as_ref().map_or(0, Vec::len)) + 64;
                self.cache.insert(key, bitmap.clone());
                bitmap
            }
        };
        self.front[slot] = Some((key, bitmap.clone()));
        bitmap
    }

    fn rasterize(&self, face: FaceId, glyph: u32, em_px: f32, screen: f32, sub_x: u8) -> Option<Bitmap> {
        let l = self.loaded.get(face.0 as usize)?;
        if l.color {
            return color_glyph(l, glyph, em_px);
        }
        // ab_glyph's scale is the height from ascent to descent, not the em.
        let s = em_px * l.font.height_unscaled() / l.units;
        // Small text: the x-height on a whole pixel, strokes a little wider (hint.rs).
        let ky = hint::x_height_scale(l.x_height * em_px / l.units, em_px);
        let scale = PxScale { x: s, y: s * ky };
        let outline =
            l.font.outline_glyph(glyph_id(glyph).with_scale_and_position(scale, point(sub_x as f32 / 4.0, 0.0)))?;
        let b = outline.px_bounds();
        let (w, h) = ((b.max.x - b.min.x).max(0.0) as usize, (b.max.y - b.min.y).max(0.0) as usize);
        if w == 0 || h == 0 || w.checked_mul(h)? > MAX_BITMAP {
            return None;
        }
        let mut alpha = vec![0u8; w * h];
        outline.draw(|x, y, cov| {
            if let Some(p) = alpha.get_mut(y as usize * w + x as usize) {
                *p = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        let (alpha, w) = hint::dilate(&alpha, w, hint::darkening_at(em_px, screen));
        Some(Bitmap {
            width: w as u32,
            height: h as u32,
            left: b.min.x as i32,
            top: b.min.y as i32,
            alpha,
            color: None,
        })
    }

    /// How many glyph bitmaps are kept (tests, and curiosity).
    pub fn cached(&self) -> usize {
        self.cache.len()
    }
}

/// A color glyph (an emoji font's PNG picture, `CBDT` or `sbix`) scaled to
/// `em_px`: from the font's nearest larger picture, made smaller by
/// averaging the pixels each new one covers (alpha multiplied in while
/// they are mixed, so a clear pixel's color does not bleed).
fn color_glyph(l: &Loaded, glyph: u32, em_px: f32) -> Option<Bitmap> {
    let image = l.font.glyph_raster_image2(glyph_id(glyph), em_px.ceil().clamp(1.0, u16::MAX as f32) as u16)?;
    if !matches!(image.format, GlyphImageFormat::Png) || image.pixels_per_em == 0 {
        return None;
    }
    let (rgba, sw, sh) = png_rgba(image.data)?;
    let scale = em_px / image.pixels_per_em as f32;
    let (w, h) = (((sw as f32 * scale).round() as usize).max(1), ((sh as f32 * scale).round() as usize).max(1));
    if w.checked_mul(h)? > MAX_BITMAP / 4 {
        return None;
    }
    let (fx, fy) = (sw as f32 / w as f32, sh as f32 / h as f32);
    let mut color = vec![0u8; w * h * 4];
    let mut alpha = vec![0u8; w * h];
    for y in 0..h {
        let (y0, y1) = (y as f32 * fy, (y + 1) as f32 * fy);
        for x in 0..w {
            let (x0, x1) = (x as f32 * fx, (x + 1) as f32 * fx);
            let mut sum = [0f32; 4];
            let mut area = 0.0;
            for sy in y0 as usize..(y1.ceil() as usize).min(sh) {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                for sx in x0 as usize..(x1.ceil() as usize).min(sw) {
                    let wgt = wy * (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let p = &rgba[(sy * sw + sx) * 4..][..4];
                    let a = p[3] as f32 * wgt;
                    sum[0] += p[0] as f32 * a;
                    sum[1] += p[1] as f32 * a;
                    sum[2] += p[2] as f32 * a;
                    sum[3] += a;
                    area += wgt;
                }
            }
            if area <= 0.0 || sum[3] <= 0.0 {
                continue;
            }
            let out = &mut color[(y * w + x) * 4..][..4];
            for i in 0..3 {
                out[i] = (sum[i] / sum[3]).round().clamp(0.0, 255.0) as u8;
            }
            out[3] = (sum[3] / area).round().clamp(0.0, 255.0) as u8;
            alpha[y * w + x] = out[3];
        }
    }
    // The picture's offset: its left edge from the origin, and its bottom
    // above the baseline (y up), in the picture's own pixels.
    let left = (image.origin.x * scale).round() as i32;
    let top = -((image.origin.y + sh as f32) * scale).round() as i32;
    Some(Bitmap { width: w as u32, height: h as u32, left, top, alpha, color: Some(color) })
}

/// A PNG's pixels as 8-bit red, green, blue and alpha (alpha not multiplied
/// in), and its size. The picture is from a font file, so untrusted: its
/// size and the memory decoding takes are bounded.
fn png_rgba(data: &[u8]) -> Option<(Vec<u8>, usize, usize)> {
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(data), png::Limits { bytes: 4 << 20 });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (w, h) = (reader.info().width as usize, reader.info().height as usize);
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    let px = &buf[..frame.buffer_size()];
    let rgba: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    (rgba.len() == w * h * 4).then_some((rgba, w, h))
}

/// A scene's glyph number as ab_glyph's (fonts have at most 65,535 glyphs;
/// anything larger is the "missing" glyph).
fn glyph_id(glyph: u32) -> GlyphId {
    GlyphId(u16::try_from(glyph).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The machine's fonts and its monospace face. The development machines
    /// all have fonts; a machine with none cannot run these.
    fn mono() -> (Fonts, FaceId) {
        let mut fonts = Fonts::system();
        assert!(!fonts.db().faces.is_empty(), "no font files found on this machine");
        let face = fonts.face("monospace", 400, false).expect("a monospace face");
        (fonts, face)
    }

    /// With tabular figures, times of the same shape are the same width: a
    /// column of them lines up. (Skipped where the sans face has none.)
    #[test]
    fn tabular_figures_line_up() {
        let mut fonts = Fonts::system();
        let Some(face) = fonts.face("sans-serif", 400, false) else { return };
        if fonts.loaded[face.0 as usize].figures.is_none() {
            eprintln!("{:?} has no tabular figures: skipped", fonts.name(face));
            return;
        }
        let w = |fonts: &mut Fonts, t: &str, tab: bool| {
            if tab { fonts.layout(face, 12.0, t).1 } else { fonts.layout_proportional(face, 12.0, t).1 }
        };
        let (a, b) = (w(&mut fonts, "7:11", true), w(&mut fonts, "6:08", true));
        assert!((a - b).abs() < 0.01, "tabular: {a} and {b}");
        assert!((w(&mut fonts, "7:11", false) - w(&mut fonts, "6:08", false)).abs() > 0.01, "proportional differ");
        assert_eq!(fonts.layout(face, 12.0, "Abc").1, fonts.layout_proportional(face, 12.0, "Abc").1, "letters alike");
    }

    #[test]
    fn the_machine_has_a_monospace_face() {
        let (mut fonts, face) = mono();
        assert!(fonts.is_monospace(face), "{:?}", fonts.name(face));
        let (f, a) = fonts.glyph(face, 'A');
        assert_eq!(f, face);
        assert_ne!(a, 0);
        let (_, i) = fonts.glyph(face, 'i');
        let (_, w) = fonts.glyph(face, 'W');
        assert_eq!(fonts.advance(face, i, 16.0), fonts.advance(face, w, 16.0));
        assert!(fonts.advance(face, a, 16.0) > 4.0 && fonts.advance(face, a, 16.0) < 16.0);
        let name = fonts.name(face);
        assert!(!name.family.is_empty() && !name.italic);
    }

    #[test]
    fn metrics_are_in_proportion() {
        let (fonts, face) = mono();
        let m = fonts.metrics(face, 20.0);
        assert!(m.ascent > 10.0 && m.ascent < 30.0, "{m:?}");
        assert!(m.descent > 1.0 && m.descent < 15.0, "{m:?}");
        assert!(m.line_gap >= 0.0);
        let half = fonts.metrics(face, 10.0);
        assert!((half.ascent * 2.0 - m.ascent).abs() < 0.001);
    }

    #[test]
    fn a_glyph_is_rasterized_once_whatever_draws_it() {
        let (mut fonts, face) = mono();
        let (_, a) = fonts.glyph(face, 'A');
        let first = fonts.raster(face, a, 48.0, 0).expect("A has an outline");
        assert!(
            first.width > 8 && first.width < 64 && first.height > 16 && first.height < 64,
            "{} x {}",
            first.width,
            first.height
        );
        assert_eq!(first.alpha.len(), (first.width * first.height) as usize);
        assert!(first.alpha.iter().any(|v| *v > 200), "some of it is solid");
        assert!(first.alpha.iter().any(|v| *v == 0), "some of it is empty");
        assert!(first.top < 0 && first.top > -64, "it stands on the baseline: top {}", first.top);
        assert_eq!(fonts.cached(), 1);
        assert!(
            fonts.raster(face, a, 48.0, 0).is_some_and(|again| Arc::ptr_eq(&again, &first)),
            "the same bitmap, not a copy"
        );
        assert_eq!(fonts.cached(), 1, "the second request was answered from the cache");
        // Another sub-pixel position and another size are other bitmaps.
        assert!(fonts.raster(face, a, 48.0, 2).is_some());
        assert!(fonts.raster(face, a, 16.0, 0).is_some_and(|b| b.height < first.height));
        assert_eq!(fonts.cached(), 3);
    }

    #[test]
    fn a_space_moves_the_line_and_draws_nothing() {
        let (mut fonts, face) = mono();
        let (f, space) = fonts.glyph(face, ' ');
        assert!(fonts.advance(f, space, 16.0) > 0.0);
        assert_eq!(fonts.raster(f, space, 16.0, 0), None);
    }

    #[test]
    fn sizes_that_make_no_sense_draw_nothing() {
        let (mut fonts, face) = mono();
        let (_, a) = fonts.glyph(face, 'A');
        for bad in [0.0, -4.0, f32::NAN, f32::INFINITY, 1.0e9] {
            assert_eq!(fonts.raster(face, a, bad, 0), None, "{bad}");
        }
        let missing = fonts.raster(face, 0, 16.0, 0);
        assert_eq!(fonts.raster(face, 1 << 20, 16.0, 0), missing, "a glyph number no font has is the missing glyph");
    }

    #[test]
    fn a_line_is_laid_out_left_to_right() {
        let (mut fonts, face) = mono();
        let (runs, width) = fonts.layout(face, 16.0, "Hello,\tworld\n");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].face, face);
        let xs: Vec<f32> = runs[0].glyphs.iter().map(|g| g.x).collect();
        assert_eq!(xs.len(), 11, "the tab and the newline are left out");
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "{xs:?}");
        let (_, h) = fonts.glyph(face, 'H');
        assert!((width - 11.0 * fonts.advance(face, h, 16.0)).abs() < 0.01, "fixed pitch: eleven cells");
        assert_eq!(fonts.layout(face, 16.0, ""), (vec![], 0.0));
    }

    #[test]
    fn a_character_the_face_lacks_comes_from_another() {
        let (mut fonts, face) = mono();
        // A character the monospace face lacks and some other font has, if this machine has one.
        let lacking = ['א', '漢', '∑', 'ج', '🙂', 'ꙮ', 'ᚠ', '☃'].into_iter().find(|c| fonts.glyph(face, *c).0 != face);
        let Some(c) = lacking else {
            eprintln!("skipped: the monospace face has every test character, or no other font has any");
            return;
        };
        let (other, g) = fonts.glyph(face, c);
        assert_ne!(other, face);
        assert_ne!(g, 0);
        assert_eq!(fonts.glyph(face, c), (other, g), "remembered");
        let (runs, _) = fonts.layout(face, 16.0, &format!("A{c}A"));
        assert_eq!(runs.iter().map(|r| r.face).collect::<Vec<_>>(), [face, other, face]);
        assert!(fonts.raster(other, g, 32.0, 0).is_some() || fonts.advance(other, g, 32.0) > 0.0);
    }

    /// The server's case: a scene names a family installed after the
    /// server started (or a character only a new font has), and the next
    /// look finds it, with no restart.
    #[test]
    fn fonts_installed_while_running_are_found() {
        let ours = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/fonts");
        let dir = std::env::temp_dir().join(format!("vergence-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("inter")).unwrap();
        std::fs::copy(ours.join("InterVariable.ttf"), dir.join("inter/InterVariable.ttf")).unwrap();
        let mut fonts = Fonts::new(FontDb::scan(std::slice::from_ref(&dir)));
        fonts.refresh_every = Duration::ZERO;
        let inter = fonts.face("Inter Variable", 400, false).expect("Inter");
        assert_eq!(fonts.face("JetBrains Mono", 400, false), None);
        // A character Inter lacks and JetBrains Mono has (box drawing, blocks, arrows).
        let lacking = ['─', '│', '█', '▒', '⎿', '⏵'].into_iter().find(|c| fonts.glyph(inter, *c).1 == 0);

        std::fs::create_dir_all(dir.join("jetbrains")).unwrap();
        std::fs::copy(ours.join("JetBrainsMono-Variable.ttf"), dir.join("jetbrains/JetBrainsMono-Variable.ttf"))
            .unwrap();
        assert!(fonts.face("JetBrains Mono", 400, false).is_some(), "the new family, by name");
        if let Some(c) = lacking {
            let (f, g) = fonts.glyph(inter, c);
            assert_ne!(f, inter, "{c} now comes from the new font");
            assert_ne!(g, 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn headings_take_the_display_cut() {
        // Inter, shipped: opsz 14 (text) to 32 (display).
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/fonts");
        let mut fonts = Fonts::new(FontDb::scan(&[dir]));
        let face = fonts.face("Inter Variable", 400, false).expect("Inter in data/fonts");
        assert_eq!(fonts.sized(face, 13.0), face, "below the axis: the default instance");
        assert_eq!(fonts.sized(face, 14.2), face, "the default size");
        let big = fonts.sized(face, 28.0);
        assert_ne!(big, face);
        assert_eq!(fonts.sized(face, 28.3), big, "kept, not loaded again");
        assert_eq!(fonts.name(big), fonts.name(face), "scenes name it the same");
        // The display cut is set tighter: per unit of size, narrower.
        let (_, text_w) = fonts.layout(face, 14.0, "Wave headline");
        let (_, head_w) = fonts.layout(face, 28.0, "Wave headline");
        assert!(head_w < text_w * 2.0 * 0.99, "28: {head_w}, 14: {text_w}");
        // Its glyphs are drawn from that instance.
        let (_, a) = fonts.glyph(face, 'a');
        assert!(fonts.raster(big, a, 28.0, 0).is_some());
    }

    #[test]
    fn a_character_nobody_has_is_the_missing_glyph() {
        let (mut fonts, face) = mono();
        // A private-use character no installed font should claim.
        assert_eq!(fonts.glyph(face, '\u{10fffd}'), (face, 0));
    }

    /// The share of the em square a line of letters inks, at 13 points on a
    /// screen at `scale`: the weight text has there.
    fn ink_share(fonts: &mut Fonts, face: FaceId, scale: f32) -> f64 {
        let em = 13.0 * scale;
        let mut ink = 0u64;
        for c in "the quick brown fox jumps over a lazy dog".chars().filter(|c| *c != ' ') {
            let (f, g) = fonts.glyph(face, c);
            if let Some(b) = fonts.raster_at(f, g, em, scale, 0) {
                ink += b.alpha.iter().map(|v| *v as u64).sum::<u64>();
            }
        }
        ink as f64 / (255.0 * (em * em) as f64)
    }

    #[test]
    fn text_has_the_same_weight_at_every_scale() {
        let (mut fonts, face) = mono();
        let one = ink_share(&mut fonts, face, 1.0);
        // By pixels alone the higher scales inked less: 8% less at 1.5, 18%
        // less at 2 and up. Following points, every scale is within 8% of
        // scale 1 (a little heavier between whole scales, where the edges'
        // shares differ).
        for scale in [1.25, 1.5, 1.75, 2.0, 3.0] {
            let at = ink_share(&mut fonts, face, scale);
            assert!((at / one - 1.0).abs() < 0.08, "scale {scale}: {at:.4} of the em against {one:.4} at 1");
        }
    }

    #[test]
    fn bold_is_bolder_when_the_family_has_it() {
        let (mut fonts, face) = mono();
        let bold = fonts.face("monospace", 700, false).expect("a face for bold");
        let (regular, heavy) = (fonts.name(face), fonts.name(bold));
        assert_eq!(regular.family, heavy.family);
        if heavy.weight > regular.weight {
            assert_ne!(bold, face);
            let (_, a) = fonts.glyph(face, 'A');
            let (_, b) = fonts.glyph(bold, 'A');
            let ink = |bm: &Bitmap| bm.alpha.iter().map(|v| *v as u64).sum::<u64>();
            let light = ink(&fonts.raster(face, a, 48.0, 0).unwrap());
            let dark = ink(&fonts.raster(bold, b, 48.0, 0).unwrap());
            assert!(dark > light, "bold has more ink: {dark} against {light}");
        } else {
            eprintln!("skipped: {} has no bolder face here", regular.family);
        }
    }
}
