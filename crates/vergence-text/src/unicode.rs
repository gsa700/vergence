//! What text needs to know of a character beyond its glyph: how many of a terminal's cells it
//! takes, where one user-perceived character (a grapheme cluster: a letter and its accents, an
//! emoji with its skin tone, a family joined by zero-width joiners, a flag's two letters) ends
//! and the next begins (UAX #29), and how emoji want to be shown.
//!
//! The tables are generated from the Unicode Character Database by
//! tools/make-unicode-tables.py (unicode/tables.rs); this file reads them. Unicode's own
//! grapheme break tests (unicode/break_tests.rs) check the rules.

// Generated: kept as the generator writes them.
#[rustfmt::skip]
mod tables;

#[cfg(test)]
#[rustfmt::skip]
mod break_tests;

/// The Unicode version the tables were made from.
pub const UNICODE_VERSION: &str = tables::VERSION;

const VS15: char = '\u{FE0E}';
const VS16: char = '\u{FE0F}';

/// The packed properties of a code point (see the generator).
fn props(c: char) -> u16 {
    let u = c as u32;
    let i = tables::RUNS.partition_point(|r| r.0 <= u);
    tables::RUNS[i - 1].1
}

/// The cells a character takes on its own in a terminal: 2 for wide East Asian characters and
/// emoji shown as emoji, 0 for marks, joiners, variation selectors and other characters drawn
/// on the one before, else 1.
pub fn width(c: char) -> usize {
    if (' '..='~').contains(&c) {
        return 1;
    }
    (props(c) & 3) as usize
}

/// A character's Grapheme_Cluster_Break property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gcb {
    Other,
    Cr,
    Lf,
    Control,
    Extend,
    Zwj,
    RegionalIndicator,
    Prepend,
    SpacingMark,
    L,
    V,
    T,
    Lv,
    Lvt,
}

const GCBS: [Gcb; 14] = [
    Gcb::Other,
    Gcb::Cr,
    Gcb::Lf,
    Gcb::Control,
    Gcb::Extend,
    Gcb::Zwj,
    Gcb::RegionalIndicator,
    Gcb::Prepend,
    Gcb::SpacingMark,
    Gcb::L,
    Gcb::V,
    Gcb::T,
    Gcb::Lv,
    Gcb::Lvt,
];

pub fn gcb(c: char) -> Gcb {
    GCBS.get((props(c) >> 2 & 15) as usize).copied().unwrap_or(Gcb::Other)
}

/// Extended_Pictographic: emoji and the pictographs that may become emoji.
pub fn pictographic(c: char) -> bool {
    props(c) & 1 << 6 != 0
}

/// Indic_Conjunct_Break: 0 none, 1 Consonant, 2 Extend, 3 Linker.
fn conjunct(c: char) -> u16 {
    props(c) >> 7 & 3
}

/// Emoji_Presentation: shown as an emoji (in color, two cells) unless asked otherwise.
pub fn emoji_presentation(c: char) -> bool {
    props(c) & 1 << 9 != 0
}

/// The character has both a text and an emoji form, chosen by a variation selector after it.
pub fn has_variation(c: char) -> bool {
    props(c) & 1 << 10 != 0
}

/// A skin tone, which makes the emoji before it a person of that tone.
pub fn emoji_modifier(c: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&c)
}

/// A character drawn on the one before it in a cluster (an accent, a vowel sign), as opposed to
/// one that chooses how an emoji is drawn (a joiner, a variation selector, a skin tone, a tag).
pub fn mark(c: char) -> bool {
    matches!(gcb(c), Gcb::Extend | Gcb::SpacingMark)
        && !emoji_modifier(c)
        && !matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0000}'..='\u{E0FFF}')
}

/// Whether a cluster is drawn as an emoji (a color picture) rather than as
/// text: a character emoji by default (😀) unless VS15 asks for text, one
/// with both forms when VS16 asks for the emoji, a pictograph with a skin
/// tone or joined to another, and a flag.
pub fn shown_as_emoji(cluster: &str) -> bool {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else { return false };
    let second = chars.next();
    if has_variation(first) {
        match second {
            Some(VS16) => return true,
            Some(VS15) => return false,
            _ => {}
        }
    }
    if gcb(first) == Gcb::RegionalIndicator {
        return second.is_some_and(|c| gcb(c) == Gcb::RegionalIndicator);
    }
    emoji_presentation(first) || (pictographic(first) && cluster.chars().any(|c| emoji_modifier(c) || c == '\u{200D}'))
}

/// Whether a cluster ends before each character, fed one character at a time (UAX #29's
/// extended grapheme clusters).
#[derive(Debug, Default, Clone, Copy)]
pub struct Breaker {
    prev: Option<Gcb>,
    /// An odd number of regional indicators just before (GB12, GB13).
    odd_ri: bool,
    /// For GB11: 1 after a pictograph and any marks, 2 after those and a joiner.
    emoji: u8,
    /// For GB9c: after a linker and any extenders (a virama: the consonant after it joins).
    linked: bool,
}

impl Breaker {
    /// Whether `c` starts a new cluster (it always does after [`Breaker::default`]), and takes it
    /// in.
    pub fn breaks_before(&mut self, c: char) -> bool {
        let g = gcb(c);
        let incb = conjunct(c);
        use Gcb::*;
        let joins = match self.prev {
            None => false,
            Some(p) => match (p, g) {
                (Cr, Lf) => true,
                (Control | Cr | Lf, _) | (_, Control | Cr | Lf) => false,
                (L, L | V | Lv | Lvt) | (Lv | V, V | T) | (Lvt | T, T) => true,
                (_, Extend | Zwj | SpacingMark) | (Prepend, _) => true,
                _ if incb == 1 && self.linked => true,
                _ if pictographic(c) && self.emoji == 2 => true,
                (RegionalIndicator, RegionalIndicator) => self.odd_ri,
                _ => false,
            },
        };
        self.odd_ri = g == RegionalIndicator && !(self.prev == Some(RegionalIndicator) && self.odd_ri);
        self.emoji = match (pictographic(c), g, self.emoji) {
            (true, ..) => 1,
            (false, Extend, 1) => 1,
            (false, Zwj, 1) => 2,
            _ => 0,
        };
        self.linked = incb == 3 || (incb == 2 && self.linked);
        self.prev = Some(g);
        !joins
    }
}

/// The text's grapheme clusters, in order.
pub fn clusters(text: &str) -> impl Iterator<Item = &str> {
    let mut breaker = Breaker::default();
    let mut starts = text.char_indices().filter(move |(_, c)| breaker.breaks_before(*c)).map(|(i, _)| i).peekable();
    std::iter::from_fn(move || {
        let start = starts.next()?;
        let end = starts.peek().copied().unwrap_or(text.len());
        Some(&text[start..end])
    })
}

/// The cells a grapheme cluster takes in a terminal: its first character's width, except that
/// an emoji asked for as an emoji (VS16, or a skin tone) takes 2, one asked for as text (VS15)
/// takes 1, and a flag (two regional indicators) takes 2. 0 for a cluster of marks alone.
pub fn cluster_width(cluster: &str) -> usize {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else { return 0 };
    let w = width(first);
    let Some(second) = chars.next() else { return w };
    if gcb(first) == Gcb::RegionalIndicator && gcb(second) == Gcb::RegionalIndicator {
        return 2;
    }
    if pictographic(first) && emoji_modifier(second) {
        return 2;
    }
    if has_variation(first) {
        // The selector comes straight after the character it chooses for.
        match second {
            VS16 => return 2,
            VS15 => return 1,
            _ => {}
        }
    }
    if w == 0 { cluster.chars().map(width).max().unwrap_or(0) } else { w }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_s_own_grapheme_break_tests() {
        let mut failed = Vec::new();
        for case in break_tests::CASES.iter() {
            let text: String = case.iter().flat_map(|c| c.iter()).filter_map(|u| char::from_u32(*u)).collect();
            let want: Vec<String> =
                case.iter().map(|c| c.iter().filter_map(|u| char::from_u32(*u)).collect()).collect();
            let got: Vec<String> = clusters(&text).map(str::to_string).collect();
            if got != want {
                failed.push(format!("{text:?}: want {want:?}, got {got:?}"));
            }
        }
        assert!(failed.is_empty(), "{} of {} fail:\n{}", failed.len(), break_tests::CASES.len(), failed.join("\n"));
    }

    #[test]
    fn widths_of_characters() {
        assert_eq!(width('a'), 1);
        assert_eq!(width('漢'), 2);
        assert_eq!(width('한'), 2);
        assert_eq!(width('\u{301}'), 0, "a combining accent");
        assert_eq!(width('\u{200D}'), 0, "the zero-width joiner");
        assert_eq!(width(VS16), 0);
        assert_eq!(width('\u{1160}'), 0, "a Hangul medial vowel joins the syllable before");
        assert_eq!(width('😀'), 2);
        assert_eq!(width('❤'), 1, "text by default");
        assert_eq!(width('─'), 1);
        assert_eq!(width('\u{AD}'), 1, "the soft hyphen");
        assert_eq!(width('\u{0600}'), 1, "the Arabic number sign is seen");
        assert_eq!(width('\u{4DB6}'), 2, "unassigned in a CJK block: wide");
        assert!(mark('\u{301}') && mark('\u{93E}'));
        assert!(!mark(VS16) && !mark('\u{200D}') && !mark('\u{1F3FD}') && !mark('\u{E0067}'));
    }

    #[test]
    fn widths_of_clusters() {
        let one = |s: &str| {
            let c: Vec<&str> = clusters(s).collect();
            assert_eq!(c, [s], "{s:?} is one cluster");
            cluster_width(s)
        };
        assert_eq!(one("👍🏽"), 2, "skin tone");
        assert_eq!(one("👨‍👩‍👧‍👦"), 2, "family");
        assert_eq!(one("❤\u{FE0F}"), 2, "heart as emoji");
        assert_eq!(one("❤\u{FE0E}"), 1, "heart as text");
        assert_eq!(one("⌚\u{FE0E}"), 1, "an emoji asked for as text");
        assert_eq!(one("😀\u{FE0E}"), 2, "one without a text form stays an emoji");
        assert_eq!(one("🇺🇸"), 2, "flag");
        assert_eq!(one("🏳\u{FE0F}\u{200D}🌈"), 2);
        assert_eq!(one("⛹🏽"), 2, "a text-default pictograph with a skin tone");
        assert_eq!(one("e\u{301}"), 1);
        assert_eq!(one("\u{1100}\u{1161}\u{11A8}"), 2, "a Hangul syllable from its parts");
        assert_eq!(one("\u{301}"), 0);
        assert_eq!(clusters("🇺🇸🇬").collect::<Vec<_>>(), ["🇺🇸", "🇬"]);
        assert_eq!(cluster_width("🇬"), 1);
        assert_eq!(clusters("a\u{FE0F}").count(), 1, "a selector stays with any character");
        assert_eq!(cluster_width("a\u{FE0F}"), 1, "but widens only those with an emoji form");
    }

    #[test]
    fn what_is_drawn_as_an_emoji() {
        for e in ["😀", "👍🏽", "👨\u{200D}👩\u{200D}👧", "❤\u{FE0F}", "🇺🇸", "⛹🏽", "⌚"] {
            assert!(shown_as_emoji(e), "{e:?}");
        }
        for t in ["a", "❤", "⌚\u{FE0E}", "🇺", "漢", "#", "─"] {
            assert!(!shown_as_emoji(t), "{t:?}");
        }
    }
}
