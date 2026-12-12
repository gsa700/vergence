# A viewer's tools centered in its bar (bus v68), the toolkit's parts
# example with them (vparts --bar-centered): one group on the window's
# middle, no title, Open at the far end, the row 44 points tall in the
# desktop's look; a tool is heard. Then drawn under its bar and asking it
# hidden only once in the whole screen (Close-Up's way): the bar over the
# picture's top has Leave whole screen in Maximize's place, and pressing it
# gives the window its place back and tells the program, whose own button
# follows.
# Pictures: centered.png, whole-bar.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/examples/vparts --bar-centered" >/dev/null
    i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    geo() { vctl windows | grep '"vparts"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    part() { vctl bar "$p" | awk -v n="$1" '{ k = $1 " " $2 } k == n { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }'; }
    pressed() { vctl tree "$p" | grep -oE 'label "Pressed: [^"]*' | sed 's/.*Pressed: //'; }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.8; }
    vctl bar "$p" > "$OUT/bar.txt"

    set -- $(geo)
    mid=$(($1 + $3 / 2))
    bar_h=$(awk '$1 == "bar" { print $5 }' "$OUT/bar.txt")
    check "$(yes_if "[ '$bar_h' = 44 ]")" "the row is 44 points tall ($bar_h)"
    check "$(yes_if "! grep -q '^title' $OUT/bar.txt")" "no title in the bar"
    # The nine tools (0 to 8) one group, centered on the window; Open (9) after.
    span=$(awk '$1 == "tool" && $2 <= 8 { if (a == "" || $3 < a) a = $3; if ($3 + $5 > b) b = $3 + $5 } END { print a, b }' "$OUT/bar.txt")
    set -- $span
    c=$((($1 + $2) / 2))
    check "$(yes_if "[ $((c - mid)) -ge -1 ] && [ $((c - mid)) -le 1 ]")" "the tools centered on the window ($1..$2, the window's middle $mid)"
    open_x=$(awk '$1 == "tool" && $2 == 9 { print $3 }' "$OUT/bar.txt")
    check "$(yes_if "[ -n '$open_x' ] && [ $open_x -gt $2 ]")" "Open after them, at the far end ($open_x)"
    click $(part "tool 4")
    check "$(yes_if "[ '$(pressed)' = 'button 25' ]")" "a centered tool is heard ($(pressed))"
    set -- $(geo)
    vctl pointer $(($1 + $3 / 2)) $(($2 + 300)) >/dev/null; sleep 0.5
    shot MEM-1 centered >/dev/null
    pid=$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
    sleep 1

    # Drawn under its bar, in the whole screen.
    vctl spawn "$TARGET/examples/vparts --bar-centered --bar-hidden-whole" >/dev/null
    i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    before=$(geo)
    # The tree's places are in the window's picture, which starts above the
    # window by the strip it draws under its bar.
    whole_button() {
        set -- $(geo)
        ph=$(vctl windows | grep '"vparts"' | head -1 | grep -oE 'commands, [0-9]+x[0-9]+' | sed -E 's/.*x//')
        vctl tree "$p" | grep -F '"Whole"' | head -1 | sed -E "s/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/" |
            awk -v x="$1" -v y="$(($2 - (ph - $4)))" '{ printf "%d %d\n", x + $1 + $3 / 2, y + $2 + $4 / 2 }'
    }
    wide() { vctl tree "$p" | grep -F 'button "Whole"' | head -1 | sed -E 's/.* ([0-9]+)x[0-9]+$/\1/'; }
    ph=$(vctl windows | grep '"vparts"' | head -1 | grep -oE 'commands, [0-9]+x[0-9]+' | sed -E 's/.*x//')
    set -- $before
    check "$(yes_if "[ $((ph - $4)) = 44 ]")" "under its bar, the strip it keeps is the row's height ($((ph - $4)))"
    w0=$(wide)
    click $(whole_button)
    w1=$(wide)
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    vctl pointer 960 700 >/dev/null; sleep 1.2
    check "$(yes_if "[ '$(geo)' = '0 0 1920 1080' ]")" "the window has the whole screen ($(geo))"
    vctl bar "$p" > "$OUT/bar-away.txt" 2>&1
    check "$(yes_if "grep -q '^bar ' $OUT/bar-away.txt && grep -qx hidden $OUT/bar-away.txt")" \
        "asked hidden once there: its bar kept, left out with the pointer away ($(head -1 $OUT/bar-away.txt))"
    vctl pointer 960 10 >/dev/null; sleep 0.6
    vctl bar "$p" > "$OUT/bar-whole.txt"
    shot MEM-1 whole-bar >/dev/null
    check "$(yes_if "grep -q '^button LeaveWholeScreen' $OUT/bar-whole.txt && ! grep -q '^button Maximize' $OUT/bar-whole.txt")" \
        "the bar over the picture has Leave whole screen in Maximize's place"
    lx=$(awk '$1 == "button" && $2 == "LeaveWholeScreen" { print $3 }' "$OUT/bar-whole.txt")
    mx=$(awk '$1 == "button" && $2 == "Maximize" { print $3 }' "$OUT/bar.txt")
    bx=$(echo "$before" | cut -d' ' -f1)
    check "$(yes_if "[ -n '$lx' ] && [ -n '$mx' ] && [ $lx = $((mx - bx)) ]")" "in Maximize's place (at $lx in the screen; Maximize at $((mx - bx)) in the window)"
    click $(part "button LeaveWholeScreen")
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    sleep 0.5
    check "$(yes_if "[ '$(geo)' = '$before' ]")" "pressed: back in its place ($(geo), was $before)"
    check "$(yes_if "[ '$(pressed)' = 'whole screen off' ]")" "the program is told ($(pressed))"
    # Its "Whole screen" button read "Leave whole screen" (wider) while there.
    check "$(yes_if "[ -n '$w0' ] && [ '$w1' -gt '$w0' ] && [ '$(wide)' = '$w0' ]")" \
        "its own button follows: Whole screen again (width $(wide); $w0 before, $w1 in the whole screen)"

    pid=$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
