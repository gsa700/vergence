# The menus' search field: the dock's apps menu takes typing as soon as it
# opens, and its search field shows that, as a field in an app does: a caret
# that blinks (there in some pictures, gone in others a moment apart), shown
# at once after a key, the words typed in place of the placeholder.
scenario() {
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    sleep 1.5
    # The apps button: the first thing in the dock (found by where the dock starts).
    shot MEM-1 closed >/dev/null
    look() { # look <picture> <what>: answers from the pictures
        python3 - "$ROOT/tools/display-suite" "$OUT" "$@" <<'PY'
import sys
sys.path.insert(0, sys.argv[1]); import region
out, what = sys.argv[2], sys.argv[3]
def lit(row, x, bpp): return sum(row[x * bpp:x * bpp + 3]) > 40 * 3
if what == "dock":      # the dock's left edge and middle row
    w, h, bpp, rows = region.read(out + "/closed.png")
    y = h - 25
    print(next(x for x in range(w) if lit(rows[y], x, bpp)) + 24, y)
elif what == "top":     # the open menu's top row, in the column given
    w, h, bpp, rows = region.read(out + "/" + sys.argv[4])
    x = int(sys.argv[5])
    print(next(y for y in range(h) if lit(rows[y], x, bpp)))
elif what == "caret":   # how bright the caret's place is: <picture> <left> <top>
    pic = region.read(out + "/" + sys.argv[4])
    px = region.region(pic, int(sys.argv[5]), int(sys.argv[6]), 14, 34)
    print(sum(p[0] + p[1] + p[2] for p in px))
PY
    }
    set -- $(look dock) 0 0
    bx=$1 by=$2
    vctl pointer "$bx" "$by" >/dev/null; sleep 0.3
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 1
    # Five pictures over a second and more: the caret's blink is 530 ms each way.
    for i in 1 2 3 4 5; do shot MEM-1 "open-$i" >/dev/null; sleep 0.12; done
    top=$(look top open-1.png $((bx + 140)))
    check "$(yes_if "[ -n '$top' ] && [ '${top:-9999}' -lt $((by - 100)) ]")" "the apps button: its menu open (top at ${top:-none})"
    cx=$((bx + 6)) cy=$((${top:-0} + 8))
    seen=$(for i in 1 2 3 4 5; do look caret "open-$i.png" "$cx" "$cy"; done | sort -n | uniq | tr '\n' ' ')
    set -- $seen
    check "$(yes_if "[ $# -ge 2 ]")" "the search field's caret blinks (its place: $seen)"

    vctl type "term" >/dev/null; sleep 0.25
    shot MEM-1 typed >/dev/null
    ttop=$(look top typed.png $((bx + 140)))
    check "$(yes_if "[ '${ttop:-0}' -gt '${top:-9999}' ]")" "typed: the menu holds what was found alone (top at ${ttop:-none})"
    # The caret after the four letters, lit at once: brighter there than beside it.
    at=$(look caret typed.png $((cx + 22)) $((${ttop:-0} + 8)))
    beside=$(look caret typed.png $((cx + 120)) $((${ttop:-0} + 8)))
    check "$(yes_if "[ '${at:-0}' -gt $(( ${beside:-0} + 2000 )) ]")" "the words typed and the caret after them, shown at once ($at, beside it $beside)"
    vctl key Escape >/dev/null
}
