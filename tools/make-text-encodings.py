#!/usr/bin/env python3
"""Writes crates/vergence-edit/src/encoding/tables.rs: the single-byte
encodings' upper halves (bytes 0x80 to 0xFF; below them each is ASCII),
from the WHATWG Encoding Standard's index files in data/encodings/
(editor milestone 2), so 256 entries are not typed:

    python3 tools/make-text-encodings.py > crates/vergence-edit/src/encoding/tables.rs

ISO-8859-1 needs no table: its bytes are U+0000 to U+00FF.
"""
import os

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
