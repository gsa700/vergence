#!/usr/bin/env python3
"""Checks the apps' code against docs/app-spec.md, without running them.

    python3 tools/app-check-source.py [--cells FILE] [--all] [app...]
    python3 tools/app-check-source.py --self-test

Reads each app's crates/<app>/src (tests left out) for what a rule forbids
and a person would otherwise have to notice in review:

  APP-13  a scroll bar of the app's own: scroll bar code in an app that
          never uses the toolkit's part (vergence_widgets::scrollbar); and a
          view the app scrolls itself: a wheel or touchpad step
          (Input::Scroll) moved by the app's code gets no fling and no glide
  APP-15  a settings window that isn't the toolkit's (prefs)
  APP-17  colors written into the app (NOTE: a count per app; most are a
          picture's own or a terminal's palette, until their own pass)
  APP-20  files written (NOTE, as APP-17)
  APP-27  a version written into the code; and "About Vergence" (a core
          app's About) in an app with a package and version of its own
  APP-28  a shared part the app styles or draws itself: a custom button
          look, its own pointer handling or cursor, a search field without
          the toolkit's search style
  APP-30  a failure perhaps said only on stderr (NOTE, as APP-17): each
          eprintln!, and each fallible save, write, rename or sync whose
          result is dropped (`let _ =`, `.ok();`), to be looked at once:
          allowed with its reason (then not counted), or "to fix:" until
          the failure is said in the window; what is left counted is new
  APP-31  Enter answered and the keypad's Enter left out: a file that names
          Return (RETURN, 0xff0d) and never KP_Enter (KP_ENTER, 0xff8d)
  APP-32  a command's keys checked in the app's code: a line that tests
          Ctrl or Alt together with a letter's key (0x6f, letter('o'),
          'o' as u32). A command's keys are its line in the command table,
          which the toolkit matches; a chord that is no command is allowed
          with its reason
  APP-33  a window titled "About ..." of the app's own: the toolkit's
          About shows the app's icon

A hit fails unless tools/app-check-allow.txt lists it with its reason; an
entry marked "to fix:" is shown as a NOTE (known, not yet fixed), and an
entry that matches nothing any more is shown too, so the list holds no
stale excuses. Prints a line a hit and a table; exits 1 if any rule failed.
--cells appends "app rule PASS|FAIL|NOTE" lines for app-check.sh's table;
--all lists each APP-17, APP-20 and APP-30 hit, not only their count.
"""

import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ALLOW = os.path.join(ROOT, "tools", "app-check-allow.txt")
APPS = (
    "vergence-term vergence-browser vergence-edit vergence-calc vergence-closeup vergence-reader vergence-disks "
    "vergence-hw vergence-albumwall vergence-files vergence-settings vergence-remote-viewer vergence-quit "
    "vergence-player vergence-marginal vergence-deadwax vergence-passwords"
).split()
RULES = ["APP-13", "APP-15", "APP-17", "APP-20", "APP-27", "APP-28", "APP-30", "APP-31", "APP-32", "APP-33"]

# Ctrl or Alt tested on the same line as a letter's key: by its number
# (0x61 to 0x7a, or the capital's), letter('x'), or 'x' as u32.
CHORD = re.compile(
    r"\b(ctrl|alt)\b[^;]*(\b0x(?:4[1-9a-fA-F]|5[0-9aA]|6[1-9a-fA-F]|7[0-9aA])\b|\bletter\('|'[A-Za-z]' as u32)"
    r"|(\b0x(?:4[1-9a-fA-F]|5[0-9aA]|6[1-9a-fA-F]|7[0-9aA])\b|\bletter\('|'[A-Za-z]' as u32)[^;]*\b(ctrl|alt)\b"
)

# Line checks: rule, pattern, what it is. Each hit fails unless allowed.
LINE_CHECKS = [
    ("APP-13", re.compile(r"\b(scroll_bar|over_bar|Scrollbar)\b"), "a scroll bar of its own"),
    ("APP-27", re.compile(r'"v?\d+\.\d+\.\d+"'), "a version in a string"),
    ("APP-28", re.compile(r"ButtonLook::Custom\b"), "a button look of its own"),
    ("APP-28", re.compile(r"\.on_touch\(|\.cursor\(|(?<!io::)\bCursor::"), "pointer handling or a cursor of its own"),
    ("APP-32", CHORD, "a chord checked in the app's code (a command's keys go in its table)"),
]
# Counted, not failed (until their own pass).
NOTE_CHECKS = [
    ("APP-17", re.compile(r"\bColor::rgba?\(|\bColor \{ r\b"), "a color written into the app"),
    ("APP-20", re.compile(r"\bfs::write\(|\bFile::create\(|\bOpenOptions::new\("), "a file written"),
    ("APP-30", re.compile(r"\beprintln!\("), "a failure perhaps said only on stderr"),
    (
        "APP-30",
        re.compile(
            r"let _ = .*\b(save|write|write_all|rename|sync_all|sync_data|copy|remove_file|create_dir_all)\b"
            r"|\b(save|write|write_all|rename|sync_all|sync_data|copy|remove_file|create_dir_all)\b.*\)\.ok\(\);"
        ),
        "a save, write or rename whose result is dropped",
    ),
]
# A scroll step the app reads the distance of: it moves a view itself.
# (An arm that only notes that a scroll came, `Input::Scroll { .. }`, is not.)
OWN_SCROLL = re.compile(r"\bInput::Scroll\s*\{[^}]*\bd[xy]\b")
# A core app's About; wrong in an app packaged with a version of its own.
ABOUT_VERGENCE = re.compile(r'\.labeled\("About Vergence"\)')
PACKAGES = os.path.join(ROOT, "packaging", "void", "srcpkgs")
# An app that draws its bars through the toolkit's part names them too.
USES_SCROLLBAR = re.compile(r"\bvergence_widgets::scrollbar\b")
VERSION = re.compile(r'env!\("CARGO_PKG_VERSION"\)')
# Where an app's own version belongs: its About and --version.
VERSION_PLACES = re.compile(r"About::new\(|--version|\"-V\"")
# The two Enter keys, by name or by number.
RETURN_KEY = re.compile(r"\bRETURN\b|\b0[xX][fF]{2}0[dD]\b")
KP_ENTER_KEY = re.compile(r"\bKP_ENTER\b|\b0[xX][fF]{2}8[dD]\b")
SEARCHY = re.compile(r'\.(placeholder|name)\("(Search|Find|Filter|Narrow)')
SETTINGS_TITLE = re.compile(r'fn title\(&self\) -> String \{\s*(format!\("[^"]*|")[^"]*Settings"')
ABOUT_TITLE = re.compile(r'fn title\(&self\) -> String \{\s*(format!\()?"About\b')


def strip_comment(line):
    """The line without a // comment (one outside a string, roughly)."""
    out, in_str, i = [], False, 0
    while i < len(line):
        c = line[i]
        if c == '"' and (i == 0 or line[i - 1] != "\\"):
            in_str = not in_str
        if not in_str and line.startswith("//", i):
            break
        out.append(c)
        i += 1
    return "".join(out)


def code_lines(text):
    """(line number, code) for each line, test modules and comments left out."""
    lines = text.split("\n")
    out, i = [], 0
    while i < len(lines):
        if lines[i].strip() == "#[cfg(test)]":
            # Skip the item after it: to its closing brace, or its `;`.
            j, depth, opened = i + 1, 0, False
            while j < len(lines):
                code = strip_comment(lines[j])
                depth += code.count("{") - code.count("}")
                opened = opened or "{" in code
                if (opened and depth <= 0) or (not opened and code.rstrip().endswith(";")):
                    break
                j += 1
            i = j + 1
            continue
        out.append((i + 1, strip_comment(lines[i])))
        i += 1
    return out


def chains(code, start_word):
    """Each `start_word(...)` with the method calls chained after it, as
    (line number, its text): a builder written over several lines read as one."""
    text = "\n".join(c for _, c in code)
    numbers = [n for n, _ in code]
    starts = [m.start() for m in re.finditer(r"\b" + re.escape(start_word) + r"\(", text)]
    for s in starts:
        i = text.index("(", s)
        depth, j = 0, i
        while j < len(text):
            if text[j] == "(":
                depth += 1
            elif text[j] == ")":
                depth -= 1
                if depth == 0:
                    # A chained call follows (on this line or the next)?
                    m = re.match(r"\s*\.\w+(::<[^>]*>)?\(", text[j + 1 :])
                    if not m:
                        break
                    j += m.end() - 1
                    continue
            j += 1
        yield numbers[text.count("\n", 0, s)], text[s : j + 1]


def load_allow():
    entries = []
    if not os.path.exists(ALLOW):
        return entries
    for n, raw in enumerate(open(ALLOW, encoding="utf-8"), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        m = re.match(r'(APP-\d+)\s+(\S+)\s+"((?:[^"\\]|\\.)*)"\s*(?:#\s*(.*))?$', line)
        if not m:
            print(f"app-check-allow.txt:{n}: not read (rule, file, \"a piece of the line\", # why)")
            continue
        piece = m.group(3).replace('\\"', '"')
        why = (m.group(4) or "").strip()
        entries.append({"rule": m.group(1), "file": m.group(2), "piece": piece, "why": why, "line": n, "used": 0})
    return entries


def allowed(entries, rule, path, text):
    for e in entries:
        if e["rule"] == rule and e["file"] == path and e["piece"] in text:
            e["used"] += 1
            return e
    return None


def self_test():
    """The reading itself: test modules left out, comments ignored, a builder
    over several lines read as one."""
    sample = "\n".join(
        [
            "fn view() {",
            "    field(q, Msg::Q)",
            '        .placeholder("Search this folder")',
            '        .name("Search");',
            "    // ButtonLook::Custom in a comment",
            '    let s = "// not a comment"; let l = ButtonLook::Plain;',
            "}",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t() { ButtonLook::Custom { fill: None, edge: None, radius: 0.0 }; }",
            "}",
            "fn after() {}",
        ]
    )
    code = code_lines(sample)
    texts = [c for _, c in code]
    assert not any("Custom" in c for c in texts), "a comment or a test module was read"
    assert code[-1] == (12, "fn after() {}"), "lines after a test module are numbered as in the file"
    assert any('"// not a comment"' in c for c in texts), "a // inside a string was taken for a comment"
    found = list(chains(code, "field"))
    assert len(found) == 1 and found[0][0] == 2, found
    assert SEARCHY.search(found[0][1]) and ".search()" not in found[0][1], "the chain was not read whole"
    styled = code_lines("field(q, M)\n    .placeholder(\"Find\")\n    .search()\n    .width(W);")
    assert ".search()" in list(chains(styled, "field"))[0][1]
    assert not LINE_CHECKS[3][1].search("png::Decoder::new(std::io::Cursor::new(b))")
    assert LINE_CHECKS[3][1].search("_ => vergence_ui::Cursor::Text,")
    assert OWN_SCROLL.search("Input::Scroll { x, y, dx, dy } => {")
    assert not OWN_SCROLL.search("Input::Button { .. } | Input::Scroll { .. } => true,")
    assert ABOUT_VERGENCE.search('vec![C::role(1, Role::About).labeled("About Vergence")]')
    assert not VERSION_PLACES.search('format!("AlbumWall for Vergence {}", env!("CARGO_PKG_VERSION"))')
    assert RETURN_KEY.search("sym::RETURN => self.open(),") and RETURN_KEY.search("const R: u32 = 0xff0d;")
    assert not RETURN_KEY.search("return Some(true);")
    assert CHORD.search("s if m.ctrl && (s == 0x6c || s == 0x4c) => self.run(cmd::PATH, window),")
    assert CHORD.search("_ if m.ctrl && letter('f') => {") and CHORD.search("if key == 'r' as u32 && m.alt {")
    assert not CHORD.search("let key = if m.ctrl { 0x08 } else { 0x7f };")
    assert not CHORD.search("if m.ctrl || m.alt || m.logo {") and not CHORD.search("0x6f | 0x4f => self.open(),")
    assert KP_ENTER_KEY.search("RETURN | KP_ENTER => {") and KP_ENTER_KEY.search("sym::RETURN | 0xff8d => {")
    print("self test: ok")


def main(argv):
    if argv[:1] == ["--self-test"]:
        self_test()
        return 0
    cells_path, show_all, apps = None, False, []
    args = iter(argv)
    for a in args:
        if a == "--cells":
            cells_path = next(args)
        elif a == "--all":
            show_all = True
        else:
            apps.append(a)
    apps = apps or APPS
    entries = load_allow()
    cells, fails = [], 0

    for app in apps:
        src = os.path.join(ROOT, "crates", app, "src")
        if not os.path.isdir(src):
            print(f"{app}: no crates/{app}/src")
            continue
        print(f"== {app}")
        got = {r: [] for r in RULES}  # rule: [(status, words)]
        counts = {"APP-17": [], "APP-20": [], "APP-30": []}
        # Its scroll bars named in code that draws them through the part.
        uses_part = any(
            USES_SCROLLBAR.search(open(os.path.join(d, f), encoding="utf-8").read())
            for d, _, fs in os.walk(src)
            for f in fs
            if f.endswith(".rs")
        )
        # Packaged on its own (its own template, its own version)?
        own_package = os.path.exists(os.path.join(PACKAGES, app, "template"))
        for dirpath, _, files in os.walk(src):
            for f in sorted(files):
                if not f.endswith(".rs") or f == "tests.rs" or f.endswith("_tests.rs"):
                    continue
                path = os.path.relpath(os.path.join(dirpath, f), ROOT)
                code = code_lines(open(os.path.join(dirpath, f), encoding="utf-8").read())
                hits = []
                for n, c in code:
                    for rule, pat, what in LINE_CHECKS:
                        if pat.search(c) and not (rule == "APP-13" and uses_part):
                            hits.append((rule, n, c, what))
                    if OWN_SCROLL.search(c):
                        hits.append(("APP-13", n, c, "a view it scrolls itself (no fling, no glide)"))
                    if own_package and ABOUT_VERGENCE.search(c):
                        hits.append(("APP-27", n, c, "About Vergence, though it has a version of its own"))
                    for rule, pat, what in NOTE_CHECKS:
                        if pat.search(c):
                            # APP-30's are looked at once: allowed with a
                            # reason, they count no more; "to fix:" ones
                            # are said with it.
                            e = allowed(entries, rule, path, c) if rule == "APP-30" else None
                            if e is None:
                                counts[rule].append(f"{path}:{n}")
                            elif e["why"].startswith("to fix:"):
                                got[rule].append(("NOTE", f"{what}, {e['why']}: {path}:{n}"))
                # APP-27: the crate's version anywhere but About and --version.
                for k, (n, c) in enumerate(code):
                    if VERSION.search(c):
                        before = " ".join(x for _, x in code[max(0, k - 8) : k + 1])
                        if not VERSION_PLACES.search(before):
                            hits.append(("APP-27", n, c, "the build's version outside About and --version"))
                # APP-28: a search field without the search style.
                for n, chain in chains(code, "field"):
                    if SEARCHY.search(chain) and ".search()" not in chain:
                        hits.append(("APP-28", n, chain, "a search field without .search()"))
                # APP-31: Return named in the file, the keypad's Enter nowhere.
                first = next(((n, c) for n, c in code if RETURN_KEY.search(c)), None)
                if first and not any(KP_ENTER_KEY.search(c) for _, c in code):
                    hits.append(("APP-31", first[0], first[1], "Return answered, the keypad's Enter never"))
                # APP-15: a window titled "... Settings" (Settings itself is the app).
                if app != "vergence-settings":
                    text = "\n".join(c for _, c in code)
                    for m in SETTINGS_TITLE.finditer(text):
                        n = code[text.count("\n", 0, m.start())][0]
                        hits.append(("APP-15", n, m.group(0), "a settings window of its own (not prefs)"))
                # APP-33: a window titled "About ..." (the toolkit's is about::About).
                text = "\n".join(c for _, c in code)
                for m in ABOUT_TITLE.finditer(text):
                    n = code[text.count("\n", 0, m.start())][0]
                    hits.append(("APP-33", n, m.group(0), "an About window of its own (not about::About)"))
                for rule, n, c, what in hits:
                    e = allowed(entries, rule, path, c)
                    where = f"{path}:{n}"
                    if e is None:
                        got[rule].append(("FAIL", f"{what}: {where}  {c.strip()[:90]}"))
                    elif e["why"].startswith("to fix:"):
                        got[rule].append(("NOTE", f"{what}, {e['why']}: {where}"))
                    else:
                        got[rule].append(("PASS", f"allowed ({e['why']}): {where}"))
        for rule in ("APP-17", "APP-20", "APP-30"):
            if counts[rule]:
                what = {
                    "APP-17": "colors written into it",
                    "APP-20": "files written",
                    "APP-30": "failures perhaps said only on stderr or dropped",
                }[rule]
                got[rule].append(("NOTE", f"{len(counts[rule])} {what} (look at them in their own pass)"))
                if show_all:
                    got[rule] += [("NOTE", w) for w in counts[rule]]
        for rule in RULES:
            if not got[rule]:
                got[rule].append(("PASS", "nothing found"))
            for status, words in got[rule]:
                if status != "PASS" or show_all or words == "nothing found":
                    print(f"  {rule:<7} {status:<4} {words}")
            statuses = {s for s, _ in got[rule]}
            worst = "FAIL" if "FAIL" in statuses else "NOTE" if "NOTE" in statuses else "PASS"
            fails += worst == "FAIL"
            cells.append(f"{app} {rule} {worst}")
            if statuses - {worst}:
                cells.append(f"{app} {rule} {'NOTE' if worst == 'PASS' else 'PASS'}")

    stale = [e for e in entries if e["used"] == 0]
    if stale and set(apps) == set(APPS):
        print("\nIn app-check-allow.txt, matching nothing any more (take them out):")
        for e in stale:
            print(f"  line {e['line']}: {e['rule']} {e['file']} \"{e['piece']}\"")

    print()
    print(f"{'app':<24}" + "".join(f"{r:<8}" for r in RULES))
    table = {}
    for c in cells:
        a, r, s = c.split()
        table.setdefault((a, r), set()).add(s)
    for app in apps:
        row = f"{app:<24}"
        for r in RULES:
            s = table.get((app, r), set())
            row += f"{('FAIL' if 'FAIL' in s else 'pass*' if {'PASS', 'NOTE'} <= s else 'note' if 'NOTE' in s else 'pass' if s else '-'):<8}"
        print(row)
    print(f"\n{fails} failed")
    if cells_path:
        with open(cells_path, "a", encoding="utf-8") as out:
            out.write("\n".join(cells) + "\n")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
