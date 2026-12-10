# Marginal on a library longer than the window: 80 albums of one track each
# (Hymie's tone16.flac, tags written in), a check on each long enough to cut.
# The list stays within the sidebar (above the status line) and scrolls: the
# last album comes into the list by the keys. Only the scenario's own files.
scenario() {
    music=$OUT/music
    rm -rf "$music"
    python3 - "$ROOT/crates/vergence-hymie/fixtures/tone16.flac" "$music" <<'PY' || { check 0 "the test library"; return; }
import os, struct, sys
src, out = sys.argv[1], sys.argv[2]
raw = open(src, "rb").read()
assert raw[:4] == b"fLaC"
blocks, i = [], 4
while True:
    h = raw[i]; n = int.from_bytes(raw[i + 1:i + 4], "big")
    blocks.append((h & 0x7f, raw[i + 4:i + 4 + n])); i += 4 + n
    if h & 0x80: break
audio = raw[i:]
def flac(tags):
    v = b"t"; c = struct.pack("<I", len(v)) + v + struct.pack("<I", len(tags))
    for k, val in tags:
        e = f"{k}={val}".encode(); c += struct.pack("<I", len(e)) + e
    keep = [(t, b) for t, b in blocks if t not in (1, 4, 6)] + [(4, c)]
    o = b"fLaC"
    for j, (t, b) in enumerate(keep):
        o += bytes([t | (0x80 if j == len(keep) - 1 else 0)]) + len(b).to_bytes(3, "big") + b
    return o + audio
for n in range(80):
    artist = f"Artist {n:02d}"; album = f"Album Number {n:02d}"
    folder = os.path.join(out, artist, f"2001 - {album}")
    os.makedirs(folder)
    tags = [("ARTIST", artist), ("ALBUM", album), ("TITLE", "One"), ("TRACKNUMBER", 1), ("DATE", 2001)]
    open(os.path.join(folder, "01 One.flac"), "wb").write(flac(tags))
PY
    headless "1280x800 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/state/vergence/marginal"
    vctl spawn "$TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    w=$(vctl windows | grep '"vergence-marginal"' | head -1 | cut -d' ' -f1)
    pid=$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    tree() { vctl tree "$w"; }
    i=0; while ! tree | grep -q '80 albums'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    tree > "$OUT/tree-open.txt"
    check "$(yes_if "grep -q '80 albums' '$OUT/tree-open.txt'")" "the library read: 80 albums"
    check "$(yes_if "grep -q 'Album Number 00, ' '$OUT/tree-open.txt'")" "the first album in the list"
    check "$(yes_if "! grep -q 'Album Number 79, ' '$OUT/tree-open.txt'")" "the last album beyond the window, not drawn"
    picture "Album Number 00 — Marginal" top >/dev/null
    # Into the list, then to its end.
    vctl focus "$w" >/dev/null
    vctl key ctrl+f >/dev/null; sleep 0.3
    n=0; while [ $n -lt 3 ]; do vctl key Tab >/dev/null; sleep 0.2; n=$((n + 1)); done
    vctl key End >/dev/null; sleep 0.5
    n=0; while [ $n -lt 30 ] && ! tree | grep -q 'Album Number 79, '; do vctl key Page_Down >/dev/null; sleep 0.25; n=$((n + 1)); done
    tree > "$OUT/tree-end.txt"
    check "$(yes_if "grep -q 'Album Number 79, ' '$OUT/tree-end.txt'")" "scrolled: the last album comes into the list"
    picture "Album Number 00 — Marginal" end >/dev/null
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
