#!/usr/bin/env python3
"""Writes crates/vergence-text/src/unicode/tables.rs (the properties text needs
of every code point: its width in a terminal's cells, its grapheme cluster
break property, Extended_Pictographic, Indic_Conjunct_Break, emoji
presentation, and whether it has an emoji/text variation),
crates/vergence-text/src/unicode/break_tests.rs (Unicode's own grapheme break
test cases), and crates/vergence-deadwax/src/nfkd.rs (the decompositions a
title match uses), from the Unicode Character Database's files.

    python3 tools/make-unicode-tables.py [folder]

The folder holds the files (default ~/.cache/vergence-lab/unicode/VERSION);
those missing are fetched from unicode.org first.
"""
import os
import re
import sys
import urllib.request

VERSION = "18.0.0"
FILES = {
    "EastAsianWidth.txt": "ucd/EastAsianWidth.txt",
    "DerivedCoreProperties.txt": "ucd/DerivedCoreProperties.txt",
    "GraphemeBreakProperty.txt": "ucd/auxiliary/GraphemeBreakProperty.txt",
    "GraphemeBreakTest.txt": "ucd/auxiliary/GraphemeBreakTest.txt",
    "emoji-data.txt": "ucd/emoji/emoji-data.txt",
    "emoji-variation-sequences.txt": "ucd/emoji/emoji-variation-sequences.txt",
    "DerivedGeneralCategory.txt": "ucd/extracted/DerivedGeneralCategory.txt",
    "UnicodeData.txt": "ucd/UnicodeData.txt",
}
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "crates", "vergence-text", "src", "unicode")

# Grapheme_Cluster_Break values, in the order of unicode.rs's `Gcb`.
GCB = ["Other", "CR", "LF", "Control", "Extend", "ZWJ", "Regional_Indicator", "Prepend", "SpacingMark",
       "L", "V", "T", "LV", "LVT"]
INCB = ["None", "Consonant", "Extend", "Linker"]

folder = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser(f"~/.cache/vergence-lab/unicode/{VERSION}")
os.makedirs(folder, exist_ok=True)
for name, path in FILES.items():
    target = os.path.join(folder, name)
    if not os.path.exists(target):
        url = f"https://www.unicode.org/Public/{VERSION}/{path}"
        print(f"fetching {url}", file=sys.stderr)
        with urllib.request.urlopen(url) as r, open(target + ".part", "wb") as f:
            f.write(r.read())
        os.rename(target + ".part", target)


def rows(name):
    """(first, last, fields) for each line of a UCD file."""
    with open(os.path.join(folder, name), encoding="utf-8") as f:
        for line in f:
            line = line.split("#", 1)[0].strip()
            if not line:
                continue
            fields = [x.strip() for x in line.split(";")]
            # A sequence's line (emoji-variation-sequences.txt): its first code point.
            a, _, b = fields[0].split(" ")[0].partition("..")
            yield int(a, 16), int(b or a, 16), fields[1:]


N = 0x110000
width_class = ["N"] * N
# The defaults EastAsianWidth.txt's header gives for unassigned code points.
for a, b in [(0x3400, 0x4DBF), (0x4E00, 0x9FFF), (0xF900, 0xFAFF), (0x20000, 0x2FFFD), (0x30000, 0x3FFFD)]:
    for u in range(a, b + 1):
        width_class[u] = "W"
for a, b, f in rows("EastAsianWidth.txt"):
    for u in range(a, b + 1):
        width_class[u] = f[0]

category = ["Cn"] * N
for a, b, f in rows("DerivedGeneralCategory.txt"):
    for u in range(a, b + 1):
        category[u] = f[0]

gcb = [0] * N
for a, b, f in rows("GraphemeBreakProperty.txt"):
    for u in range(a, b + 1):
        gcb[u] = GCB.index(f[0])

ignorable = [False] * N
incb = [0] * N
for a, b, f in rows("DerivedCoreProperties.txt"):
    if f[0] == "Default_Ignorable_Code_Point":
        for u in range(a, b + 1):
            ignorable[u] = True
    elif f[0] == "InCB":
        for u in range(a, b + 1):
            incb[u] = INCB.index(f[1])

pictographic = [False] * N
presentation = [False] * N
for a, b, f in rows("emoji-data.txt"):
    for u in range(a, b + 1):
        if f[0] == "Extended_Pictographic":
            pictographic[u] = True
        elif f[0] == "Emoji_Presentation":
            presentation[u] = True

variation = [False] * N
for a, _, f in rows("emoji-variation-sequences.txt"):
    variation[a] = True


def width(u):
    """Cells the code point takes on its own."""
    g = GCB[gcb[u]]
    if g in ("V", "T"):
        # Hangul medial vowels and final consonants join the syllable before.
        return 0
    if g == "L":
        return 2 if width_class[u] in "WF" else 1
    if u == 0xAD:
        # The soft hyphen: drawn as a hyphen, as other terminals do.
        return 1
    if category[u] in ("Mn", "Me") or ignorable[u]:
        return 0
    if category[u] == "Cf":
        # The prepended concatenation marks (Arabic number sign...) are seen.
        return 1 if g == "Prepend" else 0
    if category[u] == "Cc":
        return 0
    return 2 if width_class[u] in ("W", "F") else 1


def props(u):
    return (width(u) | gcb[u] << 2 | pictographic[u] << 6 | incb[u] << 7 | presentation[u] << 9
            | variation[u] << 10)


runs = []
last = None
for u in range(N):
    p = props(u)
    if p != last:
        runs.append((u, p))
        last = p

header = f"""// Generated by tools/make-unicode-tables.py from the Unicode Character
// Database {VERSION} (Unicode License v3); not edited by hand.
"""
with open(os.path.join(OUT, "tables.rs"), "w") as out:
    out.write(header)
    out.write(f'\npub(super) const VERSION: &str = "{VERSION}";\n\n')
    out.write("/// From each first code point to the next one's, the properties packed as\n")
    out.write("/// unicode.rs reads them.\n")
    out.write(f"pub(super) static RUNS: [(u32, u16); {len(runs)}] = [\n")
    for i in range(0, len(runs), 6):
        out.write("    " + " ".join(f"(0x{u:x}, {p})," for u, p in runs[i:i + 6]) + "\n")
    out.write("];\n")

cases = []
with open(os.path.join(folder, "GraphemeBreakTest.txt"), encoding="utf-8") as f:
    for line in f:
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        clusters = [[]]
        for tok in line.split()[1:]:
            if tok == "÷":
                clusters.append([])
            elif tok != "×":
                clusters[-1].append(int(tok, 16))
        clusters = [c for c in clusters if c]
        cases.append(clusters)

with open(os.path.join(OUT, "break_tests.rs"), "w") as out:
    out.write(header)
    out.write("\n/// Each case: its clusters, each the code points in it.\n")
    out.write(f"pub(super) static CASES: [&[&[u32]]; {len(cases)}] = [\n")
    for c in cases:
        out.write("    &[" + ", ".join("&[" + ", ".join(f"0x{u:x}" for u in cl) + "]" for cl in c) + "],\n")
    out.write("];\n")

def write_nfkd():
    """The decompositions a title match uses, fully expanded.

    A mapping whose expansion holds an ASCII letter or digit goes in NORM:
    that is all `norm` can keep. Every other mapping goes in COMPAT, so two
    titles with no letter or digit still compare equal after FormKC when
    their compatibility decompositions agree. Hangul syllables are absent
    from UnicodeData.txt. `decompose` leaves a syllable whole, because a
    title match keeps only ASCII letters and digits. `compatible` expands
    one with the standard arithmetic, so a composed syllable matches the
    same title written as separate letters.
    """
    mapping = {}
    ccc = {}
    with open(os.path.join(folder, "UnicodeData.txt"), encoding="utf-8") as f:
        for line in f:
            fields = line.rstrip("\n").split(";")
            cp = int(fields[0], 16)
            cc = int(fields[3])
            if cc:
                ccc[cp] = cc
            parts = fields[5].split()
            if parts and parts[0].startswith("<"):
                parts = parts[1:]
            if parts:
                mapping[cp] = tuple(int(part, 16) for part in parts)

    memo = {}

    def expand(cp):
        hit = memo.get(cp)
        if hit is not None:
            return hit
        parts = mapping.get(cp)
        if not parts:
            memo[cp] = (cp,)
            return (cp,)
        memo[cp] = (cp,)
        out = []
        for part in parts:
            out.extend(expand(part))
        memo[cp] = tuple(out)
        return memo[cp]

    def ascii_alnum(cps):
        return any(0x30 <= c <= 0x39 or 0x41 <= c <= 0x5A or 0x61 <= c <= 0x7A for c in cps)

    norm = []
    compat = []
    for cp in sorted(mapping):
        full = expand(cp)
        if full == (cp,):
            continue
        (norm if ascii_alnum(full) else compat).append((cp, full))

    # Locked so a later Unicode that moves these is seen when the tool runs.
    assert expand(0x00F6) == (0x006F, 0x0308)
    assert expand(0xFB01) == (0x0066, 0x0069)
    assert expand(0xF900) == (0x8C48,)
    a7f1 = expand(0xA7F1)
    assert ascii_alnum(a7f1) and a7f1 != (0xA7F1,), a7f1

    def rust_string(cps):
        out = ['"']
        for cp in cps:
            if cp == 0x22:
                out.append('\\"')
            elif cp == 0x5C:
                out.append("\\\\")
            elif 0x20 <= cp <= 0x7E:
                out.append(chr(cp))
            else:
                out.append(f"\\u{{{cp:X}}}")
        out.append('"')
        return "".join(out)

    lines = [
        "//! Compatibility decomposition, fully expanded.\n",
        "//!\n",
        "//! A title match uses `decompose`: the mappings whose expansion holds an\n",
        "//! ASCII letter or digit. `compatible` applies every mapping, then canonical\n",
        "//! order, when a title has no letter or digit left to compare. A Hangul\n",
        "//! syllable is expanded there, by the standard arithmetic, so a composed\n",
        "//! Korean title matches the same title written as separate letters.\n",
        "\n",
        header,
        "\n",
    ]

    def emit_table(name, ty, rows, fmt):
        lines.append("#[rustfmt::skip]\n")
        lines.append(f"const {name}: &[(u32, {ty})] = &[\n")
        for cp, val in rows:
            lines.append(f"    (0x{cp:04X}, {fmt(val)}),\n")
        lines.append("];\n\n")

    emit_table("NORM", "&str", norm, rust_string)
    emit_table("COMPAT", "&str", compat, rust_string)
    lines.append("/// Combining classes other than zero. A missing code point's class is zero,\n")
    lines.append("/// and a zero class starts a new run for canonical order.\n")
    emit_table("CCC", "u8", sorted(ccc.items()), str)
    lines.append(r"""/// The compatibility decomposition of `text`, for a title that keeps only
/// ASCII letters and digits. A character with none of those is kept.
pub(crate) fn decompose(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if let Some(repl) = mapped(NORM, c) {
            out.push_str(repl);
        } else {
            out.push(c);
        }
    }
    out
}

/// The compatibility decomposition of `text`, in canonical order. A Hangul
/// syllable is expanded to its letters.
pub(crate) fn compatible(text: &str) -> String {
    let mut chars = Vec::new();
    for c in text.chars() {
        if let Some(repl) = mapped(NORM, c).or_else(|| mapped(COMPAT, c)) {
            chars.extend(repl.chars());
        } else if !push_hangul(&mut chars, c) {
            chars.push(c);
        }
    }
    let mut i = 0;
    while i < chars.len() {
        if ccc_of(chars[i]) == 0 {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && ccc_of(chars[i]) != 0 {
            i += 1;
        }
        chars[start..i].sort_by_key(|c| ccc_of(*c));
    }
    chars.into_iter().collect()
}

fn mapped(rows: &[(u32, &'static str)], c: char) -> Option<&'static str> {
    let cp = u32::from(c);
    rows.binary_search_by_key(&cp, |row| row.0).ok().map(|i| rows[i].1)
}

fn ccc_of(c: char) -> u8 {
    let cp = u32::from(c);
    CCC.binary_search_by_key(&cp, |row| row.0).map_or(0, |i| CCC[i].1)
}

/// A Hangul syllable, expanded to its lead, vowel, and tail. The block is
/// arithmetic in the Unicode standard, so it has no rows in the tables.
fn push_hangul(out: &mut Vec<char>, c: char) -> bool {
    const S_BASE: u32 = 0xAC00;
    const L_BASE: u32 = 0x1100;
    const V_BASE: u32 = 0x1161;
    const T_BASE: u32 = 0x11A7;
    const L_COUNT: u32 = 19;
    const V_COUNT: u32 = 21;
    const T_COUNT: u32 = 28;
    const N_COUNT: u32 = V_COUNT * T_COUNT;
    const S_COUNT: u32 = L_COUNT * N_COUNT;
    let cp = u32::from(c);
    if !(S_BASE..S_BASE + S_COUNT).contains(&cp) {
        return false;
    }
    let s = cp - S_BASE;
    let l = L_BASE + s / N_COUNT;
    let v = V_BASE + (s % N_COUNT) / T_COUNT;
    let t = T_BASE + s % T_COUNT;
    let Some(lead) = char::from_u32(l) else { return false };
    let Some(vowel) = char::from_u32(v) else { return false };
    out.push(lead);
    out.push(vowel);
    if t != T_BASE
        && let Some(tail) = char::from_u32(t)
    {
        out.push(tail);
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_tables_are_sorted_and_known_mappings_hold() {
        for pair in super::NORM.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{:X} then {:X}", pair[0].0, pair[1].0);
        }
        for pair in super::COMPAT.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{:X} then {:X}", pair[0].0, pair[1].0);
        }
        for pair in super::CCC.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{:X} then {:X}", pair[0].0, pair[1].0);
        }
        assert_eq!(super::decompose("ö"), "o\u{308}");
        assert_eq!(super::decompose("A"), "A");
        assert_eq!(super::decompose("\u{A7F1}"), @@A7F1@@);
        assert_eq!(super::decompose("\u{AC00}"), "\u{AC00}");
        assert_eq!(super::compatible("\u{AC00}"), "\u{1100}\u{1161}");
        assert_eq!(super::compatible("\u{F900}"), "\u{8C48}");
        // Cedilla is class 202 and grave is class 230, so grave then cedilla
        // sorts into cedilla then grave.
        assert_eq!(super::compatible("\u{0300}\u{0327}"), "\u{0327}\u{0300}");
    }
}
""")
    target = os.path.join(HERE, "..", "crates", "vergence-deadwax", "src", "nfkd.rs")
    part = target + ".part"
    with open(part, "w", encoding="utf-8") as out:
        out.write("".join(lines).replace("@@A7F1@@", rust_string(a7f1)))
    os.rename(part, target)
    print(
        f"{len(norm)} norm rows, {len(compat)} compat rows, {len(ccc)} combining classes; U+A7F1 -> "
        + " ".join(f"{cp:04X}" for cp in a7f1),
        file=sys.stderr,
    )


write_nfkd()
print(f"{len(runs)} runs, {len(cases)} break test cases", file=sys.stderr)
