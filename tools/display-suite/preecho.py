#!/usr/bin/env python3
"""Pre-echo in a window's pictures (perception milestone 1, step 7; principle
9): the toolkit's frame log (VERGENCE_FRAME_LOG, vergence-ui framelog.rs)
read for the two things a person sees as the app being unsure of itself:

- a flash: a picture with far less drawn than the pictures on both sides of
  it (a blank or half-drawn frame between two whole ones: under half their
  images' area, or under half their text);
- a shift: the same text or picture (by its key) at another place in the
  next picture, which answers no input and is not a motion's frame (a
  layout moving after it first appeared).

    preecho.py LOG [--win N] [--after MS]   prints what it found; exit 1 if any
    preecho.py --self-test

--win: one window's pictures (default: the window with the most); --after:
pictures from that time (ms since 1970, the log's "ms") on.
"""
import json
import sys

HALF = 0.5
# Below these, a picture is too small to have a flash in it (a dialog's).
MIN_AREA_SHARE = 0.02
MIN_GLYPHS = 20
MOVED = 1.0


def read(lines, win=None, after=0):
    pics = []
    for line in lines:
        line = line.strip()
        if not line:
            continue
        try:
            pics.append(json.loads(line))
        except ValueError:
            continue
    if win is None and pics:
        counts = {}
        for p in pics:
            counts[p["win"]] = counts.get(p["win"], 0) + 1
        win = max(counts, key=counts.get)
    return [p for p in pics if p["win"] == win and p["ms"] >= after]


def flashes(pics):
    out = []
    for a, b, c in zip(pics, pics[1:], pics[2:]):
        if (a["w"], a["h"]) != (b["w"], b["h"]) or (b["w"], b["h"]) != (c["w"], c["h"]):
            continue
        area = a["w"] * a["h"]
        why = []
        least = min(a["imgarea"], c["imgarea"])
        if least >= MIN_AREA_SHARE * area and b["imgarea"] < HALF * least:
            why.append(f"{b['imgarea']:.0f} of images between {a['imgarea']:.0f} and {c['imgarea']:.0f}")
        few = min(a["glyphs"], c["glyphs"])
        if few >= MIN_GLYPHS and b["glyphs"] < HALF * few:
            why.append(f"{b['glyphs']} glyphs between {a['glyphs']} and {c['glyphs']}")
        # One flash a picture, whatever it lacks.
        if why:
            out.append(f"flash: picture {b['n']} draws " + "; ".join(why))
    return out


def places(p):
    """Each key drawn once in a picture, and where (a key drawn more than once
    is left out: which moved where cannot be told)."""
    seen, twice = {}, set()
    for kind, items in (("text", p["txt"]), ("image", p["img"])):
        for it in items:
            key = (kind, it[0])
            if key in seen:
                twice.add(key)
            seen[key] = tuple(it[1:])
    return {k: v for k, v in seen.items() if k not in twice}


def shifts(pics):
    out = []
    for a, b in zip(pics, pics[1:]):
        if b["moving"] or b["input"] or (a["w"], a["h"]) != (b["w"], b["h"]):
            continue
        pa, pb = places(a), places(b)
        for key in pa.keys() & pb.keys():
            (x0, y0), (x1, y1) = pa[key][:2], pb[key][:2]
            if abs(x1 - x0) > MOVED or abs(y1 - y0) > MOVED:
                out.append(f"shift: picture {b['n']} moved a {key[0]} ({key[1][:6]}) from {x0:.0f},{y0:.0f} to {x1:.0f},{y1:.0f}")
    return out


def check(pics):
    found = flashes(pics) + shifts(pics)
    return found, f"{len(pics)} pictures, {len(flashes(pics))} flashes, {len(shifts(pics))} shifts"


def self_test():
    def pic(n, imgarea, glyphs=0, txt=(), img=(), moving=False, inp=False):
        return {"win": 1, "n": n, "ms": n * 16, "moving": moving, "input": inp, "w": 400.0, "h": 300.0,
                "glyphs": glyphs, "imgarea": imgarea, "txt": [list(t) for t in txt], "img": [list(i) for i in img]}
    whole = 400 * 300 * 0.8
    # Next picture straight from one whole picture to the next: nothing.
    clean = [pic(1, whole), pic(2, whole, inp=True), pic(3, whole)]
    assert check(clean)[0] == [], check(clean)
    # A blank picture between two whole ones: a flash.
    blank = [pic(1, whole), pic(2, 0, inp=True), pic(3, whole)]
    assert len(flashes(blank)) == 1, flashes(blank)
    # Blank of both images and text: still one flash.
    both = [pic(1, whole, 300), pic(2, 0, 0, inp=True), pic(3, whole, 300)]
    assert len(flashes(both)) == 1, flashes(both)
    # Half-drawn text: a flash; a small window's few glyphs: not judged.
    text = [pic(1, 0, 300), pic(2, 0, 90), pic(3, 0, 320)]
    assert len(flashes(text)) == 1
    assert flashes([pic(1, 0, 10), pic(2, 0, 0), pic(3, 0, 12)]) == []
    # The same title moved with nothing to answer: a shift; answering a
    # key, or in a motion: none.
    a = pic(1, 0, 40, txt=[("t1", 10, 20), ("t2", 10, 40)])
    b = pic(2, 0, 40, txt=[("t1", 10, 20), ("t2", 10, 64)])
    assert len(shifts([a, b])) == 1, shifts([a, b])
    assert shifts([a, dict(b, input=True)]) == [] and shifts([a, dict(b, moving=True)]) == []
    # A key drawn twice in a picture is not judged.
    c = pic(2, 0, 40, txt=[("t2", 10, 64), ("t2", 10, 90)])
    assert shifts([a, c]) == []
    # The window resized: everything may move.
    assert shifts([a, dict(b, w=500.0)]) == []
    print("preecho self-test ok")


def main():
    args = sys.argv[1:]
    if args == ["--self-test"]:
        return self_test()
    if not args:
        sys.exit(__doc__)
    path, win, after = args[0], None, 0
    rest = args[1:]
    while rest:
        flag, value, rest = rest[0], rest[1], rest[2:]
        if flag == "--win":
            win = int(value)
        elif flag == "--after":
            after = int(value)
    with open(path) as f:
        pics = read(f, win, after)
    found, summary = check(pics)
    for line in found:
        print(line)
    print(summary)
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
