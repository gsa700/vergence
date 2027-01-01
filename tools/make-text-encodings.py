#!/usr/bin/env python3
"""Writes crates/vergence-edit/src/encoding/tables.rs: the single-byte
encodings' upper halves (bytes 0x80 to 0xFF; below them each is ASCII),
from the WHATWG Encoding Standard's index files in data/encodings/
(editor milestone 2), so 256 entries are not typed:

    python3 tools/make-text-encodings.py > crates/vergence-edit/src/encoding/tables.rs

ISO-8859-1 needs no table: its bytes are U+0000 to U+00FF.

With the word "mail", crates/vergence-mime/src/charset/tables.rs instead:
every single-byte encoding the standard has, with the names it goes by
(data/encodings/encodings.json), for mail in whatever set it was written:

    python3 tools/make-text-encodings.py mail > crates/vergence-mime/src/charset/tables.rs
    cargo fmt -p vergence-mime
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "..", "data", "encodings")


def upper_half(name):
    table = [None] * 128
    with open(os.path.join(DATA, f"index-{name}.txt"), encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            pointer, code = line.split()[:2]
            table[int(pointer)] = int(code, 16)
    assert all(c is not None for c in table), name
    return table


def index(name):
    """As upper_half(), with U+FFFD where the encoding has nothing."""
    table = [0xFFFD] * 128
    with open(os.path.join(DATA, f"index-{name}.txt"), encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#"):
                pointer, code = line.split()[:2]
                table[int(pointer)] = int(code, 16)
    return table


def mail():
    with open(os.path.join(DATA, "encodings.json"), encoding="utf-8") as f:
        groups = json.load(f)
    sets = [e for g in groups if g["heading"] == "Legacy single-byte encodings" for e in g["encodings"]]
    # ISO-8859-8-I is ISO-8859-8 with its letters in another order on the
    # page: the same bytes, so the same table under both sets' names.
    logical = next(e for e in sets if e["name"] == "ISO-8859-8-I")
    sets.remove(logical)
    next(e for e in sets if e["name"] == "ISO-8859-8")["labels"] += logical["labels"]
    # Mail that says US-ASCII is read as UTF-8 (charset.rs), not as Windows-1252.
    ascii_names = {"ansi_x3.4-1968", "ascii", "us-ascii"}
    print("//! What each single-byte character set has at 0x80 to 0xFF, and the names")
    print("//! mail gives it, as the WHATWG Encoding Standard has them: that is how")
    print("//! browsers and other mail programs read them. U+FFFD stands where a set")
    print("//! has nothing. Below 0x80 every one of them is US-ASCII.")
    print("//!")
    print("//! Made by `tools/make-text-encodings.py mail` from the standard's index")
    print("//! files and encodings.json (data/encodings/); do not edit by hand.")
    print("//! Copyright WHATWG (Apple, Google, Mozilla, Microsoft), CC BY 4.0.")
    print()
    print("pub(crate) struct Table {")
    print("    /// The names mail gives it, in small letters.")
    print("    pub labels: &'static [&'static str],")
    print("    pub high: [char; 128],")
    print("}")
    print()
    print(f"pub(crate) const TABLES: [Table; {len(sets)}] = [")
    seen = set()
    for e in sets:
        labels = [name for name in e["labels"] if name not in ascii_names]
        assert all(name == name.lower() and name.isascii() for name in labels) and not seen & set(labels), e["name"]
        seen |= set(labels)
        print(f"    // {e['name']}")
        print("    Table {")
        print("        labels: &[" + ", ".join(f'"{name}"' for name in labels) + "],")
        print("        high: [" + ", ".join(f"'\\u{{{c:X}}}'" for c in index(e["name"].lower())) + "],")
        print("    },")
    print("];")


if sys.argv[1:] == ["mail"]:
    mail()
    sys.exit(0)

print("// Made by tools/make-text-encodings.py from the WHATWG Encoding Standard's")
print("// index files (data/encodings/); do not edit by hand.")
print("// Copyright WHATWG (Apple, Google, Mozilla, Microsoft), CC BY 4.0.")
print()
for name, rust in [("windows-1252", "WINDOWS_1252"), ("iso-8859-15", "ISO_8859_15")]:
    print(f"/// {name}: the characters of bytes 0x80 to 0xFF.")
    print(f"pub(super) const {rust}: [char; 128] = [")
    t = upper_half(name)
    for i in range(0, 128, 8):
        print("    " + " ".join(f"'\\u{{{c:04x}}}'," for c in t[i:i + 8]))
    print("];")
    print()
