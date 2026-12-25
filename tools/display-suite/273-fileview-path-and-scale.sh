# FileView on a scaled screen. The path field, opened and left for another
# folder, is the new folder's path again (it kept the old one, and the
# folder's plain keys did nothing). The Space preview shows a picture a pixel
# a pixel: its window is the picture's size in the screen's pixels, not one
# point for each (1.67 times too large on a 167% screen).
scenario() {
    d=$OUT/folder; rm -rf "$d"; mkdir -p "$d/inner"
    python3 - "$d/picture.png" <<'PY' || { check 0 "the test picture"; return; }
import struct, sys, zlib
def chunk(t, b): return struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b) & 0xffffffff)
w, h = 1500, 1000
rows = (b"\x00" + b"\x30\x60\xc0" * w) * h
open(sys.argv[1], "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b""))
PY
    headless "3840x2160 600x340@60" || { check 0 "headless session"; return; }
    s=$(screen_scale MEM-1)
    check "$(yes_if "awk 'BEGIN { exit !($s > 1.2) }'")" "a scaled screen ($s)"
    vctl spawn "$TARGET/vergence-files $d" > /dev/null
    wait_for 12 win_up vergence-files || { check 0 "FileView opened"; return; }
    sleep 1.5
    w=$(app_index vergence-files)
    node() { vctl tree "$w" | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    # The path field by its box, then the sidebar's Home.
    vctl act "$w" "$(node 'button "Path"')" press > /dev/null; sleep 0.8
    vctl tree "$w" > "$OUT/typing.txt"
    check "$(yes_if "! grep -q 'button \"Path\"' '$OUT/typing.txt'")" "the path box pressed: a field to type in"
    vctl act "$w" "$(node '"Home"')" press > /dev/null; sleep 1.2
    vctl tree "$w" > "$OUT/left.txt"
    check "$(yes_if "grep -q 'button \"Path\"' '$OUT/left.txt'")" "gone to another folder: the field is the path box again"
    check "$(yes_if "! grep -qF '$d' '$OUT/left.txt'")" "and no longer says the folder before"
    vctl act "$w" "$(node 'button "Back"')" press > /dev/null; sleep 1.2
    vctl act "$w" "$(node 'picture.png')" press > /dev/null; sleep 0.4
    vctl focus "$w" > /dev/null
    vctl key space > /dev/null
    dialog() { vctl windows | grep '"vergence-files"' | grep 'kind=Dialog'; }
    wait_for 10 dialog > /dev/null; sleep 2.5
    dialog > "$OUT/preview.txt"
    shot MEM-1 preview > /dev/null
    set -- $(sed -E 's/.*width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2/' "$OUT/preview.txt" | head -1)
    want=$(awk "BEGIN { print 1500 / $s }")
    echo "  .. the preview $1 x $2 points; the picture 1500 pixels, $want points at $s"
    # The frost's margins beside the picture: up to 40 points in all.
    check "$(yes_if "awk 'BEGIN { exit !(${1:-0} >= $want - 1 && ${1:-0} <= $want + 40) }'")" "the picture is shown a pixel a pixel"
}
