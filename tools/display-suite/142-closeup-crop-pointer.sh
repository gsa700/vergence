# Close-Up's crop mode through the toolkit's part chooser: the pointer
# says what a press there takes hold of. Outside the part, the crosshair
# (a new part); on it, the open hand (closed while pressed); on an edge,
# its arrows. Outside crop mode, the arrow. Crop mode begins with the
# middle half of the picture marked.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/closeup-session"
    d=$OUT/pictures
    rm -rf "$d"
    mkdir -p "$d"
    cp "$ROOT/docs/screenshots/desktop.jpg" "$d/a.jpg"
    run="env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    line() { vctl windows | grep '"vergence-closeup"' | head -1; }
    shape() { line | sed -E 's/.* cursor=([A-Za-z]+).*/\1/'; }
    key() { vctl focus "$(win_index vergence-closeup)" >/dev/null; vctl key "$1" >/dev/null; }

    vctl spawn "$run $TARGET/vergence-closeup $d/a.jpg" >/dev/null
    i=0; while [ -z "$(line)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 1
    set -- $(line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x0=$1 y0=$2 w=$3 h=$4
    # The picture (16:9) fills the window's width: the middle half is from
    # a quarter of it to three quarters across, about the middle down.
    at() { vctl pointer $((x0 + $1)) $((y0 + $2)) >/dev/null; sleep 0.4; }

    at $((w / 2)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' != Crosshair ] && [ '$s' != Grab ]")" "not cropping: the arrow on the picture ($s)"
    key c; sleep 0.6
    at $((w / 8)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = Crosshair ]")" "crop mode, outside the part: the crosshair ($s)"
    at $((w / 2)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = Grab ]")" "on the part: the open hand ($s)"
    vctl press left >/dev/null; sleep 0.3
    s=$(shape); check "$(yes_if "[ '$s' = Grabbing ]")" "pressed on it: the closed hand ($s)"
    vctl release left >/dev/null; sleep 0.3
    at $((w / 4)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = WResize ] || [ '$s' = EwResize ]")" "on the part's left edge: its arrows ($s)"
    at $((w * 3 / 4)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = EResize ] || [ '$s' = EwResize ]")" "on its right edge: its arrows ($s)"
    key Escape; sleep 0.6
    at $((w / 8)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' != Crosshair ]")" "crop mode left: the arrow again ($s)"

    pid=$(line | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
