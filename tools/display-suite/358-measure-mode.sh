# A screen filled with a color for a meter (measure mode): the color exactly
# and alone, on that screen alone, with the pointer over it; presses and keys
# reach nothing behind it; Escape, the program's end and the lock each give
# the screen back.
scenario() {
    headless "1280x800 339x212@60" "1280x800 339x212@60" || { check 0 "headless session"; return; }
    pattern behind
    move behind 100 100
    vctl focus "$(win_index behind)" >/dev/null; sleep 0.4
    # The colors of a picture, most of it first, and how many there are.
    colors() {
        python3 -I -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region, collections
im = region.read('$1')
n = collections.Counter(tuple(p[:3]) for p in region.region(im, 0, 0, 1280, 800))
print('%02x%02x%02x' % n.most_common(1)[0][0], len(n))"
    }
    fill() { # fill <color>
        : >"$OUT/said.txt"
        "$TARGET/vergence-calibrate" show MEM-1 "$1" >"$OUT/said.txt" 2>&1 &
        pid=$!
        i=0
        while ! grep -q . "$OUT/said.txt" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    }
    ended() { i=0; while ! grep -q "$1" "$OUT/said.txt" && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$OUT/said.txt"; }
    # The desktop and the window on it: many colors, none of them everywhere.
    back() { [ "${c% *}" != 000000 ] && [ "${c% *}" != 80c041 ] && [ "${c#* }" -gt 50 ]; }

    vctl pointer 300 300 >/dev/null; sleep 0.3
    fill 80c041
    check "$(yes_if "grep -qx shown '$OUT/said.txt'")" "told once it shows ($(cat "$OUT/said.txt"))"
    c=$(colors "$(shot MEM-1 filled)")
    check "$(yes_if "[ '$c' = '80c041 1' ]")" "every pixel is the color, the pointer over it too ($c)"
    c=$(colors "$(shot MEM-2 beside)")
    check "$(yes_if "[ '${c% *}' != 80c041 ]")" "the other screen is as it was ($c)"

    # A press on the window behind it, and Alt+F4.
    # shellcheck disable=SC2046 # x, y, width, height
    set -- $(win_geo behind)
    vctl pointer $(($1 + 60)) $(($2 + 60)) >/dev/null; vctl press left >/dev/null; vctl release left >/dev/null
    vctl key alt+F4 >/dev/null; sleep 0.8
    check "$(yes_if 'win_up behind')" "keys reach nothing behind it"
    check "$(yes_if "kill -0 $pid 2>/dev/null")" "and do not end it"

    vctl key Escape >/dev/null
    check "$(yes_if 'ended "Escape was pressed"')" "Escape ends it, and the program is told ($(tail -1 "$OUT/said.txt"))"
    sleep 0.4
    c=$(colors "$(shot MEM-1 after)")
    check "$(yes_if back)" "the desktop is back ($c)"

    fill 000000
    c=$(colors "$(shot MEM-1 black)")
    check "$(yes_if "[ '$c' = '000000 1' ]")" "black ($c)"
    kill -9 $pid; wait $pid 2>/dev/null; sleep 0.6
    c=$(colors "$(shot MEM-1 killed)")
    check "$(yes_if back)" "a program that dies gives it back ($c)"

    fill 80c041
    vctl lock now >/dev/null
    check "$(yes_if 'ended "the screen was locked"')" "the lock ends it ($(tail -1 "$OUT/said.txt"))"
    c=$(colors "$(shot MEM-1 locked)")
    check "$(yes_if "[ '${c% *}' != 80c041 ]")" "and shows itself ($c)"
    "$TARGET/vergence-calibrate" show MEM-1 80c041 >"$OUT/said.txt" 2>&1
    check "$(yes_if "grep -q 'screen is locked' '$OUT/said.txt'")" "locked, none is filled"
    vctl lock test-unlock >/dev/null

    "$TARGET/vergence-calibrate" show NOPE-1 ffffff >"$OUT/said.txt" 2>&1
    check "$(yes_if "grep -q 'no such screen' '$OUT/said.txt'")" "a screen that is not there is refused"

    # Correcting colors is a monitor's graphics chip's to do: asked of a screen
    # in memory, or of none, it is refused and says so.
    "$TARGET/vergence-calibrate" on MEM-1 >"$OUT/said.txt" 2>&1
    check "$(yes_if "grep -q 'screen in memory' '$OUT/said.txt'")" "no colors to correct in memory ($(cat "$OUT/said.txt"))"
    "$TARGET/vergence-calibrate" on NOPE-1 >"$OUT/said.txt" 2>&1
    check "$(yes_if "grep -q 'no such screen' '$OUT/said.txt'")" "nor on a screen that is not there"
}
