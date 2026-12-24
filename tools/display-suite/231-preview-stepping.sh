# FileView's Space preview, stepped through pictures with the arrow keys:
# each picture shows, however the files' decoding ends. A large picture
# stepped past is still being decoded when the small one after it is done;
# done later, it took the small one's place, and the small one stayed three
# dots. Told by the preview's meaning tree: the picture is a drawing named
# for its file (the one before stays up, under its own name, until the next
# is ready), where the three dots are a label. The window goes from one
# picture's size to the next's, not by way of a waiting size, and a picture
# that will not decode says so instead of waiting for good.
scenario() {
    d=$OUT/pictures
    rm -rf "$d"; mkdir -p "$d"
    python3 - "$d" <<'PY' || { check 0 "the test pictures"; return; }
import os, struct, sys, zlib
out = sys.argv[1]
def chunk(t, b): return struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b) & 0xffffffff)
def png(path, w, h, noise):
    row = (os.urandom(w * 3) if noise else b"\x30\x60\xc0" * w)
    rows = b"".join(b"\x00" + (os.urandom(w * 3) if noise and y % 16 == 0 else row) for y in range(h))
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b"")
    open(path, "wb").write(data)
# Large and slow to decode, small and quick, by turns.
for name, big in (("a", True), ("b", False), ("c", True), ("d", False)):
    if big:
        png(os.path.join(out, name + "-large.png"), 7000, 5000, True)
    else:
        png(os.path.join(out, name + "-small.png"), 64, 48, False)
# One cut short in its header: no picture in it.
open(os.path.join(out, "e-bad.png"), "wb").write(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0")
PY
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-files $d" > /dev/null
    wait_for 12 win_up vergence-files || { check 0 "FileView opened"; return; }
    sleep 1.5
    w=$(app_index vergence-files)
    n=$(vctl tree "$w" | grep -F 'a-large.png' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$w" "$n" press > /dev/null; sleep 0.4
    vctl focus "$w" > /dev/null
    preview() { vctl tree | awk '/^window / { on = index($0, "'"$1"'") > 0 && index($0, "vergence-files") > 0 } on'; }
    shows() { preview "$1" | grep -qF "drawing \"$1\""; }
    # The sizes the preview's window has asked for, one a line.
    asks() { grep -a '"vergence-files" window 2 asks' "$VERGENCE_HEADLESS_DIR/server.log" | sed 's/.* asks \([0-9x]*\),.*/\1/'; }
    # Space on the large one, and at once on to the small one after it.
    vctl key space > /dev/null
    vctl key Down > /dev/null
    wait_for 15 shows b-small.png
    sleep 2.5
    preview b-small.png > "$OUT/b.txt"
    check "$(yes_if "grep -qF 'drawing \"b-small.png\"' '$OUT/b.txt'")" "stepped at once from a large picture to a small one: the small one shows"
    # On through the rest and back, quickly: where it stops, the picture shows.
    vctl key Down > /dev/null; vctl key Down > /dev/null
    wait_for 15 shows d-small.png
    sleep 2.5
    preview d-small.png > "$OUT/d.txt"
    check "$(yes_if "grep -qF 'drawing \"d-small.png\"' '$OUT/d.txt'")" "past another large one to the next small one: it shows"
    vctl key Up > /dev/null; vctl key Up > /dev/null; vctl key Up > /dev/null; vctl key Down > /dev/null
    wait_for 15 shows b-small.png
    sleep 2.5
    preview b-small.png > "$OUT/b2.txt"
    check "$(yes_if "grep -qF 'drawing \"b-small.png\"' '$OUT/b2.txt'")" "back and forth over the large ones: the one stopped at shows"
    vctl key Up > /dev/null
    wait_for 20 shows a-large.png
    check "$(yes_if "shows a-large.png")" "and a large one, waited for, shows too"
    shot MEM-1 end > /dev/null
    asks > "$OUT/asks.txt"
    check "$(yes_if "[ \$(grep -c 656x496 '$OUT/asks.txt') -le 1 ]")" "the window takes the waiting size once, on opening, not at each step"
    for _ in 1 2 3 4; do vctl key Down > /dev/null; done
    failed() { preview e-bad.png | grep -qF 'This picture cannot be shown.'; }
    wait_for 15 failed
    check "$(yes_if failed)" "a picture that will not decode says so"
    shot MEM-1 bad > /dev/null
    vctl key Up > /dev/null
    wait_for 15 shows d-small.png
    check "$(yes_if "shows d-small.png")" "and the next one stepped to shows"
}
