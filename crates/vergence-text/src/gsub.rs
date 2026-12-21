//! Ligatures from a font's `GSUB` table, read by us: the one glyph an emoji font draws for a
//! sequence of characters (a person with a skin tone, a family joined by zero-width joiners, a
//! flag's two letters). Only ligature substitution (lookup type 4, through extension lookups
//! too) of the `ccmp`, `liga`, `clig` and `rlig` features is read, for the default script and
//! any other the font lists: what emoji fonts use. Text is not shaped with it (whitepaper §10,
//! question 8); a terminal asks for one cluster's glyph.
//!
//! Single substitutions (lookup type 1) are read for one feature at a time: `tnum`, the
//! tabular figures, every digit as wide as the others, so numbers in a column line up.
//!
//! **A font file is untrusted input**, as in kern.rs: every offset and count is checked against
//! the bytes there, counts are bounded, and nothing here can panic.

use crate::kern::{covered, table, u16_at, u32_at};

/// The most lookups, subtables, ligatures in a set and components in a ligature taken.
const MAX_LOOKUPS: usize = 256;
const MAX_SUBTABLES: usize = 4096;
const MAX_SET: usize = 4096;
const MAX_COMPONENTS: usize = 32;

const FEATURES: [&[u8; 4]; 4] = [b"ccmp", b"liga", b"clig", b"rlig"];

/// A face's ligatures: per lookup, in lookup order, its ligature subtables' offsets.
pub struct Ligatures {
    gsub: Vec<u8>,
    lookups: Vec<Vec<usize>>,
}

impl Ligatures {
    /// The ligatures of face `index`; None if it has none.
    pub fn read(file: &[u8], index: u32) -> Option<Ligatures> {
        let gsub = table(file, index, b"GSUB")?;
        let lookups = ligature_lookups(gsub)?;
        (!lookups.is_empty()).then(|| Ligatures { gsub: gsub.to_vec(), lookups })
    }

    /// The glyphs with each lookup's ligatures made, lookup by lookup, as a shaper would.
    pub fn apply(&self, glyphs: &mut Vec<u16>) {
        for lookup in &self.lookups {
            let mut i = 0;
            while i < glyphs.len() {
                if let Some((glyph, n)) = lookup.iter().find_map(|st| self.ligature(*st, &glyphs[i..])) {
                    glyphs.splice(i..i + n, [glyph]);
                }
                i += 1;
            }
        }
    }

    /// The ligature a subtable makes of the glyphs' start, and how many it takes.
    fn ligature(&self, st: usize, glyphs: &[u16]) -> Option<(u16, usize)> {
        let g = &self.gsub;
        if u16_at(g, st)? != 1 {
            return None;
        }
        let index = covered(g, st + u16_at(g, st + 2)? as usize, *glyphs.first()?)?;
        if index >= u16_at(g, st + 4)? as usize {
            return None;
        }
        let set = st + u16_at(g, st + 6 + 2 * index)? as usize;
        // The set lists its ligatures longest first, so the first that matches is the one.
        for k in 0..(u16_at(g, set)? as usize).min(MAX_SET) {
            let lig = set + u16_at(g, set + 2 + 2 * k)? as usize;
            let (glyph, n) = (u16_at(g, lig)?, u16_at(g, lig + 2)? as usize);
            if n == 0 || n > MAX_COMPONENTS || n > glyphs.len() {
                continue;
            }
            if (1..n).all(|j| u16_at(g, lig + 2 + 2 * j) == Some(glyphs[j])) {
                return Some((glyph, n));
            }
        }
        None
    }

    /// How many ligature subtables were found (tests).
    pub fn subtables(&self) -> usize {
        self.lookups.iter().map(Vec::len).sum()
    }
}

/// A feature's single substitutions: one glyph for another (lookup type 1), the subtables'
/// offsets in lookup order.
pub struct Singles {
    gsub: Vec<u8>,
    subtables: Vec<usize>,
}

impl Singles {
    /// The single substitutions of `feature` in face `index`; None if it has none.
    pub fn read(file: &[u8], index: u32, feature: &[u8; 4]) -> Option<Singles> {
        let gsub = table(file, index, b"GSUB")?;
        let subtables: Vec<usize> = lookups_of(gsub, &[feature], 1)?.into_iter().flatten().collect();
        (!subtables.is_empty()).then(|| Singles { gsub: gsub.to_vec(), subtables })
    }

    /// The glyph that takes `glyph`'s place, if a subtable has one.
    pub fn get(&self, glyph: u16) -> Option<u16> {
        let g = &self.gsub;
        self.subtables.iter().find_map(|&st| {
            let index = covered(g, st + u16_at(g, st + 2)? as usize, glyph)?;
            match u16_at(g, st)? {
                // A difference added to the glyph's number, modulo 65536.
                1 => Some(glyph.wrapping_add(u16_at(g, st + 4)?)),
                // A list of substitutes in the coverage's order.
                2 if index < u16_at(g, st + 4)? as usize => u16_at(g, st + 6 + 2 * index),
                _ => None,
            }
        })
    }
}

/// The ligature subtables of the features' lookups.
fn ligature_lookups(g: &[u8]) -> Option<Vec<Vec<usize>>> {
    lookups_of(g, &FEATURES, 4)
}

/// The subtables of lookup type `kind` (1 single, 4 ligature) that the `wanted_features` use,
/// per lookup, in lookup order.
fn lookups_of(g: &[u8], wanted_features: &[&[u8; 4]], kind_wanted: u16) -> Option<Vec<Vec<usize>>> {
    let (scripts, features, lookups) = (u16_at(g, 4)? as usize, u16_at(g, 6)? as usize, u16_at(g, 8)? as usize);
    let feature_count = (u16_at(g, features)? as usize).min(4096);
    let wanted = |i: usize| {
        g.get(features + 2 + 6 * i..features + 6 + 6 * i)
            .is_some_and(|t| wanted_features.iter().any(|f| f.as_slice() == t))
    };
    // The features any script's default language system uses.
    let mut chosen: Vec<usize> = Vec::new();
    for s in 0..(u16_at(g, scripts)? as usize).min(512) {
        let rec = scripts + 2 + 6 * s;
        let script = scripts + u16_at(g, rec + 4)? as usize;
        let lang = u16_at(g, script)? as usize;
        if lang == 0 {
            continue;
        }
        let lang = script + lang;
        if let Some(req) = u16_at(g, lang + 2).filter(|r| *r != 0xffff) {
            chosen.push(req as usize);
        }
        for k in 0..(u16_at(g, lang + 4)? as usize).min(4096) {
            chosen.push(u16_at(g, lang + 6 + 2 * k)? as usize);
        }
    }
    chosen.retain(|i| *i < feature_count && wanted(*i));
    if chosen.is_empty() {
        chosen = (0..feature_count).filter(|i| wanted(*i)).collect();
    }
    let mut indices: Vec<usize> = Vec::new();
    for f in chosen {
        let feature = features + u16_at(g, features + 6 + 6 * f)? as usize;
        for k in 0..(u16_at(g, feature + 2)? as usize).min(4096) {
            indices.push(u16_at(g, feature + 4 + 2 * k)? as usize);
        }
    }
    indices.sort_unstable();
    indices.dedup();
    let lookup_count = u16_at(g, lookups)? as usize;
    let mut out = Vec::new();
    let mut total = 0;
    for i in indices.into_iter().filter(|i| *i < lookup_count).take(MAX_LOOKUPS) {
        let lookup = lookups + u16_at(g, lookups + 2 + 2 * i)? as usize;
        let kind = u16_at(g, lookup)?;
        let mut subtables = Vec::new();
        for k in 0..u16_at(g, lookup + 4)? as usize {
            if total >= MAX_SUBTABLES {
                break;
            }
            let st = lookup + u16_at(g, lookup + 6 + 2 * k)? as usize;
            let st = match kind {
                k if k == kind_wanted => st,
                // An extension lookup: format 1, the real type, a 32-bit offset.
                7 if u16_at(g, st) == Some(1) && u16_at(g, st + 2) == Some(kind_wanted) => {
                    st + u32_at(g, st + 4)? as usize
                }
                _ => continue,
            };
            // Ligatures have one format; single substitutions two.
            let format = u16_at(g, st);
            if format == Some(1) || (kind_wanted == 1 && format == Some(2)) {
                subtables.push(st);
                total += 1;
            }
        }
        if !subtables.is_empty() {
            out.push(subtables);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GSUB whose `ccmp` feature has two lookups: a ligature subtable (glyphs 5 6 7 -> 50,
    /// 5 6 -> 40) and an extension lookup leading to another (8 9 -> 60).
    fn gsub() -> Vec<u8> {
        let mut b = Vec::new();
        let w = |b: &mut Vec<u8>, values: &[u16]| values.iter().for_each(|v| b.extend_from_slice(&v.to_be_bytes()));
        // Header (0): version 1.0; script list at 10, feature list at 30, lookup list at 46.
        w(&mut b, &[1, 0, 10, 30, 46]);
        // Script list (10): DFLT at +8. Its script (18): default language system at +4 (22):
        // no order, no required feature, one feature, number 0.
        w(&mut b, &[1]);
        b.extend_from_slice(b"DFLT");
        w(&mut b, &[8, 4, 0, 0, 0xffff, 1, 0]);
        // Feature list (30): ccmp at +8 (38): no parameters, lookups 0 and 1.
        w(&mut b, &[1]);
        b.extend_from_slice(b"ccmp");
        w(&mut b, &[8, 0, 2, 0, 1]);
        // Lookup list (46): lookups at +6 (52) and +14 (60), each with one subtable, at +16
        // (68) and +42 (102) from its lookup.
        assert_eq!(b.len(), 46);
        w(&mut b, &[2, 6, 14]);
        w(&mut b, &[4, 0, 1, 16]);
        w(&mut b, &[7, 0, 1, 42]);
        // Lookup 0's ligature subtable (68): format 1, coverage at +8, one set at +14.
        assert_eq!(b.len(), 68);
        w(&mut b, &[1, 8, 1, 14]);
        // Coverage (76): format 1, glyph 5. Set (82): two ligatures, longest first, at +6, +14.
        w(&mut b, &[1, 1, 5]);
        w(&mut b, &[2, 6, 14]);
        w(&mut b, &[50, 3, 6, 7]);
        w(&mut b, &[40, 2, 6]);
        // Lookup 1's extension subtable (102): format 1, type 4, the ligature subtable at +8.
        assert_eq!(b.len(), 102);
        w(&mut b, &[1, 4]);
        b.extend_from_slice(&8u32.to_be_bytes());
        // Coverage at +8 (glyph 8), one set at +14: one ligature at +4, 8 9 -> 60.
        w(&mut b, &[1, 8, 1, 14, 1, 1, 8, 1, 4, 60, 2, 9]);
        b
    }

    fn ligatures() -> Ligatures {
        let g = gsub();
        Ligatures { lookups: ligature_lookups(&g).unwrap(), gsub: g }
    }

    #[test]
    fn sequences_become_one_glyph() {
        let l = ligatures();
        assert_eq!(l.subtables(), 2);
        let run = |glyphs: &[u16]| {
            let mut v = glyphs.to_vec();
            l.apply(&mut v);
            v
        };
        assert_eq!(run(&[5, 6, 7]), [50], "the longest first");
        assert_eq!(run(&[5, 6]), [40]);
        assert_eq!(run(&[5, 7]), [5, 7], "no ligature");
        assert_eq!(run(&[8, 9]), [60], "through an extension lookup");
        assert_eq!(run(&[1, 5, 6, 8, 9]), [1, 40, 60]);
        assert_eq!(run(&[]), [] as [u16; 0]);
    }

    /// Damaged tables find nothing, or less, and never panic.
    #[test]
    fn damage_is_harmless() {
        let good = gsub();
        for cut in 0..good.len() {
            let g = &good[..cut];
            if let Some(lookups) = ligature_lookups(g) {
                let l = Ligatures { lookups, gsub: g.to_vec() };
                l.apply(&mut vec![5, 6, 7, 8, 9]);
            }
        }
        for at in 0..good.len() {
            for v in [0u8, 0x7f, 0xff] {
                let mut g = good.clone();
                g[at] = v;
                if let Some(lookups) = ligature_lookups(&g) {
                    let l = Ligatures { lookups, gsub: g };
                    l.apply(&mut vec![5, 6, 7, 8, 9]);
                }
            }
        }
    }

    /// A GSUB whose `tnum` feature has two lookups: single substitution format 1 (glyph 10
    /// -> 110 by a difference of 100), and an extension lookup leading to format 2 (20 -> 200,
    /// 21 -> 201).
    fn singles_gsub() -> Vec<u8> {
        let mut b = Vec::new();
        let w = |b: &mut Vec<u8>, values: &[u16]| values.iter().for_each(|v| b.extend_from_slice(&v.to_be_bytes()));
        // Header, script list and its default language system as in gsub() above.
        w(&mut b, &[1, 0, 10, 30, 46]);
        w(&mut b, &[1]);
        b.extend_from_slice(b"DFLT");
        w(&mut b, &[8, 4, 0, 0, 0xffff, 1, 0]);
        // Feature list (30): tnum at +8 (38), lookups 0 and 1.
        w(&mut b, &[1]);
        b.extend_from_slice(b"tnum");
        w(&mut b, &[8, 0, 2, 0, 1]);
        // Lookup list (46): lookups at 52 and 60; their subtables at 68 and 80.
        assert_eq!(b.len(), 46);
        w(&mut b, &[2, 6, 14]);
        w(&mut b, &[1, 0, 1, 16]);
        w(&mut b, &[7, 0, 1, 20]);
        // Format 1 (68): coverage at +6 (glyph 10), difference 100.
        assert_eq!(b.len(), 68);
        w(&mut b, &[1, 6, 100, 1, 1, 10]);
        // Extension (80): format 1, type 1, the subtable at +8 (88): format 2, coverage at
        // +10 (glyphs 20, 21), substitutes 200, 201.
        assert_eq!(b.len(), 80);
        w(&mut b, &[1, 1]);
        b.extend_from_slice(&8u32.to_be_bytes());
        w(&mut b, &[2, 10, 2, 200, 201, 1, 2, 20, 21]);
        b
    }

    #[test]
    fn single_substitutions_of_a_feature() {
        let g = singles_gsub();
        let s = Singles { subtables: lookups_of(&g, &[b"tnum"], 1).unwrap().into_iter().flatten().collect(), gsub: g };
        assert_eq!(s.subtables.len(), 2);
        assert_eq!(s.get(10), Some(110), "format 1: a difference");
        assert_eq!(s.get(20), Some(200), "format 2, through an extension lookup");
        assert_eq!(s.get(21), Some(201));
        assert_eq!(s.get(11), None, "not covered");
        assert!(lookups_of(&singles_gsub(), &[b"liga"], 1).unwrap().is_empty(), "another feature's lookups");
        assert!(lookups_of(&singles_gsub(), &[b"tnum"], 4).unwrap().is_empty(), "no ligatures there");
    }

    /// Damaged single substitutions find nothing, or less, and never panic.
    #[test]
    fn damaged_singles_are_harmless() {
        let good = singles_gsub();
        let try_all = |g: Vec<u8>| {
            if let Some(found) = lookups_of(&g, &[b"tnum"], 1) {
                let s = Singles { subtables: found.into_iter().flatten().collect(), gsub: g };
                for glyph in [0, 10, 20, 21, 0xffff] {
                    let _ = s.get(glyph);
                }
            }
        };
        for cut in 0..good.len() {
            try_all(good[..cut].to_vec());
        }
        for at in 0..good.len() {
            for v in [0u8, 0x7f, 0xff] {
                let mut g = good.clone();
                g[at] = v;
                try_all(g);
            }
        }
    }

    /// Inter, as shipped: its proportional digits differ in width, its tabular ones do not.
    #[test]
    fn inter_has_tabular_figures() {
        use ab_glyph::Font;
        let file =
            std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/fonts/InterVariable.ttf"))
                .expect("the shipped fonts");
        let font = ab_glyph::FontRef::try_from_slice(&file).unwrap();
        let s = Singles::read(&file, 0, b"tnum").expect("Inter's tnum");
        let digits: Vec<u16> = ('0'..='9').map(|c| font.glyph_id(c).0).collect();
        let width = |g: u16| font.h_advance_unscaled(ab_glyph::GlyphId(g));
        let own: Vec<f32> = digits.iter().map(|g| width(*g)).collect();
        assert!(own.iter().any(|w| *w != own[0]), "proportional digits differ (else this test shows nothing)");
        let tabular: Vec<f32> = digits.iter().map(|g| width(s.get(*g).unwrap_or(*g))).collect();
        assert!(tabular.iter().all(|w| *w == tabular[0]), "tabular digits are one width: {tabular:?}");
    }
}
