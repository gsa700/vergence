# Perception milestone 1, step 5: File Viewer makes the thumbnails on
# screen first. A folder of 360 photos in the icon view, scrolled straight
# to its end: the last row's thumbnails come within the budget, while most
# of the folder above still waits (asked top to bottom, they came last).
# Watched in the thumbnail cache (the freedesktop one, a folder of its own
# here): each thumbnail is a file there once made.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    command -v md5sum >/dev/null || { echo "  skip no md5sum"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    # view = "icons" in [files]: under its header if there is one (a second
    # [files] would make the whole file invalid), else a section of its own.
    if grep -qx '\[files\]' "$cfg" 2>/dev/null; then
        printf '%s\n' "$kept" | awk '/^\[files\]$/ { print; print "view = \"icons\""; on = 1; next }
            /^\[/ { on = 0 } on && /^view *=/ { next } { print }' > "$cfg"
    else
        printf '%s\n\n[files]\nview = "icons"\n' "$kept" > "$cfg"
    fi
    d=$OUT/photos; cache=$OUT/cache; rm -rf "$d" "$cache"; mkdir -p "$d" "$cache"
    # One photo (noise: slow to decode, as a real one is), copied: each copy
    # is a thumbnail of its own (by its address).
    python3 -I - "$TARGET/vergence-decode" "$d/pic-000.jpg" <<'PY'
import os, struct, subprocess, sys
helper, out = sys.argv[1], sys.argv[2]
w, h = 2400, 1600
row = os.urandom(w * 4)
rows = b"".join(row[(y * 4 * 37) % len(row):] + row[:(y * 4 * 37) % len(row)] for y in range(h))
raw = b"VDEC1" + struct.pack("<III", w, h, 1) + struct.pack("<I", 0) + rows
open(out, "wb").write(subprocess.run([helper, "--jpeg=85"], input=raw, capture_output=True, check=True).stdout)
PY
    [ -s "$d/pic-000.jpg" ] || { check 0 "the test photo made"; printf '%s\n' "$kept" > "$cfg"; return; }
    i=1; while [ $i -lt 360 ]; do cp "$d/pic-000.jpg" "$d/pic-$(printf %03d $i).jpg"; i=$((i + 1)); done
    made() { [ -f "$cache/thumbnails/large/$(printf 'file://%s/pic-%03d.jpg' "$d" "$1" | md5sum | cut -d' ' -f1).png" ]; }
    count() { ls "$cache/thumbnails/large" 2>/dev/null | wc -l; }

    vctl spawn "env XDG_CACHE_HOME=$cache $TARGET/vergence-files $d" >/dev/null
    wait_for 10 win_up vergence-files
    set -- $(app_geo vergence-files)
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null
    # Straight to the end: the wheel, many notches at once.
    k=0; while [ $k -lt 150 ]; do vctl wheel 1 >/dev/null; k=$((k + 1)); done
    t0=$(date +%s%3N)
    before=$(count)
    last=""
    while [ $(($(date +%s%3N) - t0)) -lt 15000 ]; do
        if made 359 && made 358 && made 357 && made 356; then last=$(($(date +%s%3N) - t0)); break; fi
        sleep 0.02
    done
    then=$(count)
    shot MEM-1 end >/dev/null
    echo "  .. made before the scroll ended: $before; when the last row's were in: $then of 360"
    check "$(yes_if "[ -n '$last' ] && below '$last' 3000")" "the last row's thumbnails within 3 s of the scroll (${last:-not in 15 s} ms)"
    check "$(yes_if "[ -n '$last' ] && [ $then -lt 180 ]")" "most of the folder above still waited ($then of 360 made)"
    printf '%s\n' "$kept" > "$cfg"
}
