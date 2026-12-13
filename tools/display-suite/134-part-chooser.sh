# The toolkit's part chooser (vchooser: a part marked in the middle of a
# drawing): the pointer's shape is the toolkit's from what the app says is
# under it: the crosshair outside the part, the open hand on it, the closed
# hand while pressed there (kept wherever it is pulled), an edge's arrows on
# the edge. The presses still go on to the program (Close-Up takes a crop's
# presses itself): its title counts them.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/examples/vchooser" >/dev/null
    line() { vctl windows | grep '"vchooser"' | head -1; }
    i=0; while [ -z "$(line)" ]; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1
    line > "$OUT/window.txt"
    check "$(yes_if "[ -s '$OUT/window.txt' ]")" "vchooser opened"
    shape() { line | sed -E 's/.* cursor=([A-Za-z]+).*/\1/'; }
    # The window's content, as the server places it.
    set -- $(sed -E 's/.*\{ x: ([0-9-]+), y: ([0-9-]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/' "$OUT/window.txt")
    x0=$1; y0=$2; w=$3; h=$4
    # The part is the middle half: from a quarter to three quarters.
    at() { vctl pointer $((x0 + $1)) $((y0 + $2)) >/dev/null; sleep 0.4; }
    at $((w / 8)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = Crosshair ]")" "outside the part: the crosshair ($s)"
    shot MEM-1 crosshair >/dev/null
    at $((w / 2)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = Grab ]")" "on the part: the open hand ($s)"
    shot MEM-1 hand >/dev/null
    vctl press left >/dev/null; sleep 0.4
    s=$(shape); check "$(yes_if "[ '$s' = Grabbing ]")" "pressed on it: the closed hand ($s)"
    at $((w * 7 / 8)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = Grabbing ]")" "pulled past the part: still the closed hand ($s)"
    vctl release left >/dev/null; sleep 0.4
    s=$(shape); check "$(yes_if "[ '$s' = Crosshair ]")" "let go outside: the crosshair again ($s)"
    at $((w / 4)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = WResize ]")" "on the left edge: its arrows ($s)"
    at $((w * 3 / 4)) $((h / 4))
    s=$(shape); check "$(yes_if "[ '$s' = NeResize ]")" "on the top right corner: its arrows ($s)"
    check "$(yes_if "line | grep -q 'Part chooser, 1 presses'")" "the press went on to the program ($(line | grep -o '"Part chooser[^"]*"'))"
}
