# Gestures milestone 1, step 4: a trackpad's pinch, played with vctl
# gesture, zooms Close-Up's picture freely, about the fingers' middle, as
# the wheel does; pinched in as far, it is back to the zoom it had. A pinch
# begun off the picture (the title bar) zooms nothing.
# Picture: closeup-pinched.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/closeup-session"
    d=$OUT/pictures
    rm -rf "$d"
    mkdir -p "$d"
    cp "$ROOT/docs/screenshots/desktop.jpg" "$d/a.jpg"
    run="env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    tree() { vctl tree | awk '/^window / { on = index($0, "vergence-closeup") > 0 } on'; }
    # zoom: the status line's zoom, in percent.
    zoom() { tree | grep -oE 'label "[0-9]+%' | grep -oE '[0-9]+' | head -1; }

    vctl spawn "$run $TARGET/vergence-closeup $d/a.jpg" >/dev/null
    i=0; while [ -z "$(zoom)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    line=$(vctl windows | grep '"vergence-closeup"' | head -1)
    set -- $(echo "$line" | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    wx=$1 wy=$2 ww=$3 wh=$4

    # Off the picture: the title bar (above the window's place in vctl windows).
    vctl pointer $((wx + ww / 2 - 200)) $((wy - 20)) >/dev/null; sleep 0.3
    before=$(zoom)
    r=$(vctl gesture pinch 2 6); sleep 0.8
    off=$(zoom)
    check "$(yes_if "[ -n '$before' ] && [ '$off' = '$before' ]")" "a pinch begun on the title bar zooms nothing ($before% to $off%; $r)"

    vctl pointer $((wx + ww / 2)) $((wy + wh / 2)) >/dev/null; sleep 0.3
    r=$(vctl gesture pinch 2 6); sleep 0.8
    after=$(zoom)
    check "$(yes_if "[ -n '$after' ] && [ \$(( after * 10 )) -ge \$(( before * 19 )) ] && [ \$(( after * 10 )) -le \$(( before * 21 )) ]")" \
        "pinched out to twice the spread over the picture: twice the zoom ($before% to $after%; $r)"
    check "$(yes_if "! tree | grep -q '(fitted)'")" "pinched: no longer fitted"
    shot MEM-1 closeup-pinched >/dev/null
    vctl gesture pinch 0.5 6 >/dev/null; sleep 0.8
    back=$(zoom)
    check "$(yes_if "[ -n '$back' ] && [ \$(( back - before )) -le 1 ] && [ \$(( before - back )) -le 1 ]")" \
        "pinched in as far: back to the zoom it had ($back%, was $before%)"

    pid=$(echo "$line" | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
