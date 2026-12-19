# A scroll bar that widened under the pointer narrows again when the pointer
# goes: off the window's edge, and after its thumb was held and let go outside
# the window, with the window in front or behind another. Told by the thumb's
# width in the window's own picture, for Edit's text area and Terminal's
# scrollback.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -rf "$home/.local/state/vergence/terminal-windows"
    # thumb <app> <name>: the thumb's width in the window's picture, in pixels:
    # the widest run along its right edge that is not the ground's color
    # (a run of 15 or more is a strip across the window, not a thumb).
    thumb() {
        idx=$(app_index "$1")
        rm -f "$SHOTS/window-$idx.png"
        vctl picture "$idx" > /dev/null
        wait_for 8 test -s "$SHOTS/window-$idx.png"
        sleep 0.3
        cp "$SHOTS/window-$idx.png" "$OUT/$2.png"
        python3 -I - "$OUT/$2.png" "$ROOT/tools/display-suite" <<'PY'
import sys
sys.path.insert(0, sys.argv[2])
import region
w, h, bpp, rows = region.read(sys.argv[1])
best = 0
for y in range(h):
    row = rows[y]
    base = row[(w - 26) * bpp:(w - 26) * bpp + 3]
    n = sum(1 for x in range(w - 26, w) if max(abs(row[x * bpp + i] - base[i]) for i in range(3)) > 10)
    if n < 15:
        best = max(best, n)
print(best)
PY
    }
    at() { vctl pointer "$1" "$2" > /dev/null; sleep "${3:-0.2}"; }
    # try <app> <title> <thumb's y from the window's top, negative: from its foot>
    try() {
        app=$1 title=$2
        set -- $(app_geo "$title") "$3"
        x=$1 y=$2 w=$3 h=$4
        if [ "$5" -lt 0 ]; then ty=$((y + h + $5)); else ty=$((y + $5)); fi
        bx=$((x + w - 4)) out=$((x + w + 60))
        vctl focus "$(app_index "$title")" > /dev/null; sleep 0.4
        at $((x + w / 2)) $((y + h / 2)) 0.6
        rest=$(thumb "$title" "$app-rest")
        at "$bx" "$ty" 1.2
        wide=$(thumb "$title" "$app-wide")
        check "$(yes_if "[ '$wide' -gt '$rest' ]")" "$app: the bar widens under the pointer ($rest to $wide px)"
        at "$out" "$ty" 0.8
        a=$(thumb "$title" "$app-left")
        check "$(yes_if "[ '$a' = '$rest' ]")" "$app: it narrows when the pointer leaves the window ($a px)"
        # Held, pulled off the window, let go out there.
        at "$bx" "$ty" 1.2
        vctl press left > /dev/null; sleep 0.2
        at "$bx" $((ty + 6)); at "$out" $((ty + 6)) 0.3
        vctl release left > /dev/null; sleep 0.8
        b=$(thumb "$title" "$app-let-go-outside")
        check "$(yes_if "[ '$b' = '$rest' ]")" "$app: held, let go outside the window: narrow again ($b px)"
        # The same with another window in front.
        vctl focus "$(win_index front)" > /dev/null; sleep 0.4
        at "$bx" "$ty" 1.2
        c=$(thumb "$title" "$app-behind-wide")
        at "$out" "$ty" 0.8
        d=$(thumb "$title" "$app-behind-left")
        check "$(yes_if "[ '$d' = '$rest' ]")" "$app behind another window: the pointer came ($c px) and left: narrow ($d px)"
        vctl focus "$(win_index front)" > /dev/null; sleep 0.4
        at "$bx" "$ty" 1.2
        vctl press left > /dev/null; sleep 0.2
        at "$bx" $((ty + 6)); at "$out" $((ty + 6)) 0.3
        vctl release left > /dev/null; sleep 0.8
        e=$(thumb "$title" "$app-behind-let-go-outside")
        check "$(yes_if "[ '$e' = '$rest' ]")" "$app, taken hold of from behind, let go outside: narrow again ($e px)"
        vctl focus "$(win_index front)" > /dev/null; sleep 0.4
        at "$bx" "$ty" 1.2
        vctl press left > /dev/null; sleep 0.2
        at "$bx" $((ty + 6)) 0.3
        vctl release left > /dev/null; sleep 0.4
        at "$out" $((ty + 6)) 0.8
        f=$(thumb "$title" "$app-behind-let-go-inside")
        check "$(yes_if "[ '$f' = '$rest' ]")" "$app, taken hold of from behind, let go on the bar, then left: narrow again ($f px)"
        echo "  .. $app at $x,$y $w by $h: rest $rest wide $wide left $a outside $b behind $c/$d behind-outside $e behind-inside $f" >&2
    }
    pattern front || { check 0 "the pattern window"; return; }
    move front 1500 700

    seq 1 400 > "$OUT/long.txt"
    vctl spawn "$TARGET/vergence-edit $OUT/long.txt" > /dev/null
    wait_for 10 win_up vergence-edit
    sleep 1.5
    vctl move "$(app_index vergence-edit)" 100 80 > /dev/null; sleep 0.6
    try Edit vergence-edit 70

    vctl spawn "$TARGET/vergence-term" > /dev/null
    wait_for 10 win_up vergence-term
    sleep 1.5
    vctl focus "$(app_index vergence-term)" > /dev/null; sleep 0.3
    vctl type "seq 1 300" > /dev/null; vctl key Return > /dev/null; sleep 1
    vctl move "$(app_index vergence-term)" 100 80 > /dev/null; sleep 0.6
    try Terminal vergence-term -20
    shot MEM-1 end > /dev/null
}
