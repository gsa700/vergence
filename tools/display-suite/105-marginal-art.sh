# Marginal's art picker (marginal milestone 1, step 5): an album whose
# cover.jpg is 800 x 500 (a PNG under that name: Marginal goes by the bytes).
# Find art shows it; cropped to a square and embedded in each file, it goes to
# Pending as one cover.jpg and three embeds, nothing written; Write saves a
# square JPEG cover.jpg and puts the same bytes in each file; Undo gives back
# every byte. The picture is made in the confined decode helper. Offline:
# the archive is not asked (106 asks it). Only the scenario's own copies are
# written.
scenario() {
    music=$OUT/music
    rm -rf "$music"
    python3 - "$ROOT/crates/vergence-hymie/fixtures/tone16.flac" "$music" <<'PY' || { check 0 "the test library"; return; }
import os, struct, sys, zlib
fixture, out = sys.argv[1], sys.argv[2]
d = open(fixture, "rb").read()
blocks, at = [], 4
while True:
    h = d[at]; n = int.from_bytes(d[at+1:at+4], "big")
    blocks.append((h & 0x7F, d[at+4:at+4+n])); at += 4 + n
    if h & 0x80: break
frames = d[at:]
def flac(tags):
    v = b"suite"
    body = struct.pack("<I", len(v)) + v + struct.pack("<I", len(tags))
    for k, val in tags:
        e = f"{k}={val}".encode(); body += struct.pack("<I", len(e)) + e
    keep = [(t, b) for t, b in blocks if t not in (1, 4, 6)]
    keep.insert(1, (4, body))
    keep.append((1, bytes(4096)))
    o = b"fLaC"
    for i, (t, b) in enumerate(keep):
        o += bytes([t | (0x80 if i == len(keep) - 1 else 0)]) + len(b).to_bytes(3, "big") + b
    return o + frames
def png(path, w, h):
    # Bands of color, so a crop is seen: red at the left, blue at the right.
    row = b"\0" + b"".join(bytes((255 - x * 255 // w, 90, x * 255 // w)) for x in range(w))
    def chunk(k, b): return struct.pack(">I", len(b)) + k + b + struct.pack(">I", zlib.crc32(k + b) & 0xffffffff)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(row * h)) + chunk(b"IEND", b"")
    open(path, "wb").write(data)
folder = os.path.join(out, "Aqua Group", "1990 - Wide Cover")
os.makedirs(folder)
for n, title in enumerate(["One", "Two", "Three"], 1):
    tags = [("ARTIST", "Aqua Group"), ("ALBUMARTIST", "Aqua Group"), ("ALBUM", "Wide Cover"), ("TITLE", title),
            ("TRACKNUMBER", n), ("DATE", 1990)]
    open(os.path.join(folder, f"{n:02d} {title}.flac"), "wb").write(flac(tags))
png(os.path.join(folder, "cover.jpg"), 800, 500)
PY
    cp -a "$music" "$OUT/music-before"
    album="$music/Aqua Group/1990 - Wide Cover"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/state/vergence/marginal"
    vctl spawn "env VERGENCE_MARGINAL_NO_NETWORK=1 $TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    pid=$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    # Window indices change with focus: each found by its title when used.
    main() { vctl windows | grep '"Wide Cover — Marginal"' | head -1 | cut -d' ' -f1; }
    picker() { vctl windows | grep '"Find art — ' | head -1 | cut -d' ' -f1; }
    node_in() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { w=$($1); [ -n "$w" ] && vctl act "$w" "$(node_in "$w" "$2")" press >/dev/null; sleep "${3:-0.6}"; }
    i=0; while [ -z "$(main)" ] || ! vctl tree "$(main)" | grep -q '1 album'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    vctl tree "$(main)" > "$OUT/tree-open.txt"
    check "$(yes_if "grep -q 'art not square' '$OUT/tree-open.txt'")" "the wide cover is marked: art not square"

    press main 'button "Find art"' 1.5
    i=0; while [ -z "$(picker)" ] && [ $i -lt 20 ]; do sleep 0.3; i=$((i + 1)); done
    check "$(yes_if "[ -n '$(picker)' ]")" "Find art opens its window"
    i=0; while ! vctl tree "$(picker)" | grep -q 'The picture as it will be saved'; do sleep 0.3; i=$((i + 1)); [ $i -gt 30 ] && break; done
    vctl tree "$(picker)" > "$OUT/tree-picker.txt"
    check "$(yes_if "grep -q 'cover.jpg, in the folder' '$OUT/tree-picker.txt'")" "it offers the album's cover.jpg"
    check "$(yes_if "grep -q '800×500' '$OUT/tree-picker.txt'")" "made as it is: 800×500"
    check "$(yes_if "grep -q 'Not asking the Cover Art Archive' '$OUT/tree-picker.txt'")" "offline: the archive not asked"
    picture "Find art — Wide Cover — Aqua Group" picker-printed >/dev/null

    press picker 'Crop to square' 1.5
    press picker 'Embed in each file as the front cover' 0.8
    i=0; while ! vctl tree "$(picker)" | grep -q 'Add 4 changes to Pending'; do sleep 0.3; i=$((i + 1)); [ $i -gt 30 ] && break; done
    vctl tree "$(picker)" > "$OUT/tree-picker-crop.txt"
    check "$(yes_if "grep -q '500×500' '$OUT/tree-picker-crop.txt'")" "cropped to a square: 500×500"
    check "$(yes_if "grep -q 'Add 4 changes to Pending' '$OUT/tree-picker-crop.txt'")" "cover.jpg and an embed in each of 3 files: 4 changes"
    picture "Find art — Wide Cover — Aqua Group" picker-crop >/dev/null
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "nothing written by the picker"

    press picker 'Add 4 changes to Pending' 1.2
    check "$(yes_if "[ -z '$(picker)' ]")" "the picker closes"
    vctl tree "$(main)" > "$OUT/tree-pending.txt"
    check "$(yes_if "grep -q 'Pending: 4 changes to 4 files' '$OUT/tree-pending.txt'")" "Pending: 4 changes to 4 files"
    check "$(yes_if "grep -q 'Front cover in the files' '$OUT/tree-pending.txt'")" "the embeds said in words"
    picture "Wide Cover — Marginal" pending >/dev/null

    press main 'Write the pending changes' 0.3
    i=0; while ! vctl tree "$(main)" | grep -q 'Outcome: Written.'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "vctl tree '$(main)' | grep -q 'Outcome: Written.'")" "Write: written"
    python3 - "$album" > "$OUT/written.txt" <<'PY'
import os, sys
d = sys.argv[1]
c = open(os.path.join(d, "cover.jpg"), "rb").read()
def sof(b):
    i = 2
    while i + 9 < len(b):
        if b[i] != 0xFF: return None
        m, n = b[i + 1], int.from_bytes(b[i + 2:i + 4], "big")
        if m in (0xC0, 0xC1, 0xC2): return int.from_bytes(b[i + 7:i + 9], "big"), int.from_bytes(b[i + 5:i + 7], "big")
        i += 2 + n
print("jpeg" if c[:3] == b"\xff\xd8\xff" else "not-jpeg", "%sx%s" % (sof(c) or (0, 0)))
for n in sorted(os.listdir(d)):
    if n.endswith(".flac"): print(n, "embedded" if c in open(os.path.join(d, n), "rb").read() else "missing")
PY
    check "$(yes_if "grep -q '^jpeg 500x500' '$OUT/written.txt'")" "cover.jpg is now a square JPEG, 500×500"
    check "$(yes_if "[ \$(grep -c ' embedded' '$OUT/written.txt') = 3 ]")" "the same picture inside each of the 3 files"
    a=$(tail -c 20000 "$OUT/music-before/Aqua Group/1990 - Wide Cover/01 One.flac" | md5sum)
    b=$(tail -c 20000 "$album/01 One.flac" | md5sum)
    check "$(yes_if "[ '$a' = '$b' ]")" "the audio untouched"
    vctl tree "$(main)" > "$OUT/tree-written.txt"
    check "$(yes_if "! grep -q 'art not square' '$OUT/tree-written.txt'")" "read again: no longer marked not square"
    picture "Wide Cover — Marginal" written >/dev/null

    press main 'Undo the last write' 0.3
    i=0; while ! vctl tree "$(main)" | grep -q 'Outcome: Undone'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "vctl tree '$(main)' | grep -q 'Outcome: Undone'")" "Undo: undone"
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "every file byte for byte as before, the old cover.jpg too"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
