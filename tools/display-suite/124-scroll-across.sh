# A scrolling place that moves side to side (the toolkit's scroll(...).across(),
# for Close-Up's strip of several pictures): the parts example's strip of 30
# thumbnails along the window's foot (vparts --strip). The strip laid out past
# the window's edge, the bar in a gutter under it; "Last picture" moves the
# mark out of sight and the strip follows it (keep_in_view when the mark
# moves); its bar dragged back along the foot, and a finger's drag, move it
# sideways; a press on the bar presses no picture; a thumbnail pressed is
# shown. Pictures: strip.png (the start), strip-end.png (the last shown).
# A wheel's turn is the toolkit's tests' (vctl sends none).
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/examples/vparts --strip" >/dev/null
    i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    set -- $(vctl windows | grep '"vparts"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    wx=$1 wy=$2 ww=$3
    tree() { vctl tree "$p" > "$OUT/tree.txt"; }
    # at <name>: its x y w h in the window, as the tree says.
    at() { grep -F "\"$1\"" "$OUT/tree.txt" | head -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/'; }
    pct() { grep -F '"Strip"' "$OUT/tree.txt" | grep -oE 'scroll:[0-9]+%' | tr -dc 0-9; }
    shown() { grep -oE 'label "Shown: picture [0-9]+' "$OUT/tree.txt" | grep -oE '[0-9]+$'; }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.6; }

    tree
    set -- $(at Strip)
    sx=$1 sy=$2 sw=$3 sh=$4
    set -- $(at "Picture 1"); p1x=$1 p1h=$4
    set -- $(at "Picture 30"); p30x=$1
    check "$(yes_if "[ '$(pct)' = 0 ] && [ $p1x -ge 0 ] && [ $p30x -gt $ww ]")" "the strip is laid out past the window's edge, at its start (Picture 30 at $p30x of $ww, scroll:$(pct)%)"
    check "$(yes_if "[ $sh -ge $((p1h + 10)) ] && [ $sw -eq $ww ]")" "as wide as the window, with a gutter under the thumbnails for its bar (${sw}x$sh, thumbnails $p1h tall)"
    shot MEM-1 strip >/dev/null

    # "Last picture": the mark moves out of sight, and the strip follows it.
    set -- $(at "Last picture")
    click $((wx + $1 + $3 / 2)) $((wy + $2 + $4 / 2))
    tree
    set -- $(at "Picture 30")
    check "$(yes_if "[ '$(shown)' = 30 ] && [ $1 -ge 0 ] && [ $(($1 + $3)) -le $ww ] && [ '$(pct)' = 100 ]")" "the mark moved to the last: the strip follows it into sight (Picture 30 at $1, scroll:$(pct)%)"
    vctl pointer $((wx + 40)) $((wy + 40)) >/dev/null
    sleep 0.6
    shot MEM-1 strip-end >/dev/null

    # The bar along the foot, its thumb at the right end now: dragged back to the left.
    y=$((wy + sy + sh - 4))
    vctl pointer $((wx + ww - 60)) $y >/dev/null; sleep 0.8
    vctl press left >/dev/null; sleep 0.2
    vctl pointer $((wx + ww - 400)) $y >/dev/null; sleep 0.2
    vctl pointer $((wx + 5)) $y >/dev/null; sleep 0.3
    vctl release left >/dev/null; sleep 0.6
    tree
    check "$(yes_if "[ -n '$(pct)' ] && [ '$(pct)' -le 2 ] && [ '$(shown)' = 30 ]")" "its bar dragged along the foot moves it back to the start, pressing no picture (scroll:$(pct)%, shown $(shown))"

    # A finger's drag to the left moves it on.
    ty=$((wy + sy + 30))
    vctl touch down $((wx + 700)) $ty >/dev/null; sleep 0.05
    for x in 690 660 600 500 400; do vctl touch move $((wx + x)) $ty >/dev/null; sleep 0.05; done
    sleep 0.3
    vctl touch up >/dev/null; sleep 1.5
    tree
    check "$(yes_if "[ -n '$(pct)' ] && [ '$(pct)' -gt 5 ] && [ '$(shown)' = 30 ]")" "a finger's drag moves it sideways, pressing no picture (scroll:$(pct)%)"

    # A thumbnail in sight, pressed: shown.
    set -- $(at "Picture 12")
    click $((wx + $1 + $3 / 2)) $((wy + $2 + $4 / 2))
    tree
    check "$(yes_if "[ '$(shown)' = 12 ]")" "a thumbnail pressed is shown (picture $(shown))"

    pid=$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
