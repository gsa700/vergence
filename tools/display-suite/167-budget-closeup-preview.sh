# Perception milestone 1, step 5: a large photo shows at once. Close-Up
# shows a JPEG's own smaller picture (its EXIF thumbnail, or a camera's
# larger preview) where the whole picture will be, at its size, while the
# whole is decoded (a 34-megapixel one: about half a second), unless the
# whole comes within 100 ms. Then the whole, sharper, in the same place.
# The photo is made here: noise (slow to decode, as a real one is) by the
# decoder's own JPEG encoder, a 3:2 thumbnail put in its EXIF data.
# Pictures: preview.png, whole.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    d=$OUT/f; rm -rf "$d"; mkdir -p "$d"
    python3 -I - "$TARGET/vergence-decode" "$d/photo.jpg" <<'PY'
import os, struct, subprocess, sys
helper, out = sys.argv[1], sys.argv[2]
def jpeg(w, h):
    row = os.urandom(w * 4)
    rows = b"".join(row[(y * 4 * 37) % len(row):] + row[:(y * 4 * 37) % len(row)] for y in range(h))
    raw = b"VDEC1" + struct.pack("<III", w, h, 1) + struct.pack("<I", 0) + rows
    return subprocess.run([helper, "--jpeg=85"], input=raw, capture_output=True, check=True).stdout
main, thumb = jpeg(7200, 4800), jpeg(150, 100)
# EXIF: no entries in the first directory; the second names the thumbnail.
tiff = b"MM\0\x2a\0\0\0\x08" + b"\0\0\0\0\0\x0e" + b"\0\x02"
tiff += b"\x02\x01\0\x04\0\0\0\x01" + struct.pack(">I", 44)
tiff += b"\x02\x02\0\x04\0\0\0\x01" + struct.pack(">I", len(thumb)) + b"\0\0\0\0" + thumb
seg = b"Exif\0\0" + tiff
open(out, "wb").write(main[:2] + b"\xff\xe1" + struct.pack(">H", len(seg) + 2) + seg + main[2:])
PY
    [ -s "$d/photo.jpg" ] || { check 0 "the test photo made"; return; }
    t0=$(date +%s%3N)
    vctl spawn "$TARGET/vergence-closeup $d/photo.jpg" >/dev/null
    preview="" whole=""
    while [ $(($(date +%s%3N) - t0)) -lt 10000 ]; do
        tree=$(app_tree vergence-closeup)
        if echo "$tree" | grep -q "7200 × 4800"; then whole=$(($(date +%s%3N) - t0)); break; fi
        if [ -z "$preview" ] && echo "$tree" | grep -q "drawing"; then
            preview=$(($(date +%s%3N) - t0))
            shot MEM-1 preview >/dev/null
        fi
        sleep 0.005
    done
    check "$(yes_if "[ -n '$preview' ] && [ -n '$whole' ] && [ '$preview' -lt '$whole' ]")" \
        "the photo's preview shown before the whole picture (preview at ${preview:-never} ms, whole at ${whole:-never} ms)"
    check "$(yes_if "[ -n '$preview' ] && [ '$preview' -le 400 ]")" "the preview within 400 ms of the start"
    sleep 0.5; shot MEM-1 whole >/dev/null
    # Where each was drawn: the photo's top and bottom edges down the
    # window's middle (noise, bright; the window's ground, dark), the same.
    set -- $(app_geo vergence-closeup) 0 0 0 0
    edges() {
        python3 -I - "$ROOT/tools/display-suite" "$1" "$2" "$3" "$4" <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
import region
pic = region.read(sys.argv[2])
x, top, h = int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5])
lit = [y for y in range(top, top + h) if sum(region.region(pic, x - 20, y, 40, 1)[i][c] for i in range(40) for c in range(3)) / 120 > 50]
print(f"{lit[0]}-{lit[-1]}" if lit else "none")
PY
    }
    a=$(edges "$OUT/preview.png" $(($1 + $3 / 2)) "$2" "$4") b=$(edges "$OUT/whole.png" $(($1 + $3 / 2)) "$2" "$4")
    check "$(yes_if "[ '$a' != none ] && [ '$a' = '$b' ]")" "the preview in the whole picture's place (rows $a, then $b)"
}
