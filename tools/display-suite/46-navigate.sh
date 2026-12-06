# Web milestone 2, step 5: Navigate, the browser's skeleton
# (vergence-browser): the server's tabs, Navigate's toolbar under them, the
# page laid out below it across the window, the window titled from the page;
# a click reaching the page; a link with a target opening a second tab in
# front, the first keeping its page. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    page=$ROOT/tools/display-suite/web/page.html
    # nav_title: Navigate's window's title ("<page> — Navigate").
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }

    # Page color off: the strip's own gray is what the glass checks below
    # compare (93-navigate-page-color has the page's color).
    state=$HOME/.cache/vergence-headless/home/.local/state/vergence
    mkdir -p "$state"
    printf 'bookmarks-bar off\npage-color off\npage-color-level 100\n' >"$state/navigate-prefs"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $page" >/dev/null
    check "$(yes_if 'titled "web suite — Navigate"')" "the window titled from the page ($(nav_title))"
    sleep 0.8

    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2 w=$3 h=$4
    s=$(shot MEM-1 navigate)
    set -- $(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$s')
def red(p): return abs(p[0] - 224) < 14 and abs(p[1] - 32) < 14 and abs(p[2] - 32) < 14
for yy in range($y, $y + $h):
    for xx in range($x, $x + $w):
        if red(region.region(img, xx, yy, 1, 1)[0]):
            print(xx - $x, yy - $y); sys.exit()
print(-1, -1)")
    px=$1 py=$2
    check "$(yes_if "[ $px -ge 0 ] && [ $px -le 4 ]")" "the page starts at the window's left ($px)"
    check "$(yes_if "[ $py -ge 30 ] && [ $py -le 100 ]")" "and below the toolbar ($py points down)"
    ox=$((x + px)) oy=$((y + py))

    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null
    sleep 0.3
    vctl pointer $((ox + 120)) $((oy + 190)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "clicked — Navigate"')" "a click on the page's link ($(nav_title))"
    # The pointer still on the link: its address in a card at the bottom left.
    sleep 0.6
    s=$(shot MEM-1 hovered)
    card=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$s'), $((x + 12)), $((y + h - 16)), 80, 8)
print(*(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))")
    set -- $card
    check "$(yes_if "[ ${1:-255} -lt 235 ] || [ ${3:-255} -lt 235 ]")" "the hovered link's card at the bottom left ($card)"

    # The glass (navigate look milestone 1): scrolled a little, the page's red
    # block passes up under the bar, frosted there (reddened), while the
    # toolbar strip below the bar keeps its own solid gray.
    avg() { python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$1'), $2, $3, 60, 8)
print(*(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))"; }
    strip_before=$(avg "$(shot MEM-1 before-scroll)" $((ox + 20)) $((oy - 20)))
    vctl pointer $((ox + 700)) $((oy + 400)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.2
    # Down until the red block (the page's top 100 points) is under the bar:
    # the page says how far it scrolled in its title.
    scrolled() { nav_title | sed -nE 's/^scrolled:([0-9]+) .*/\1/p'; }
    k=0
    while [ $k -lt 8 ]; do
        n=$(scrolled)
        [ -n "$n" ] && [ "$n" -ge 70 ] && break
        vctl key Down >/dev/null; sleep 0.3; k=$((k + 1))
    done
    echo "  .. scrolled $(scrolled) points ($k presses)"
    sleep 0.8
    s=$(shot MEM-1 under-glass)
    strip_after=$(avg "$s" $((ox + 20)) $((oy - 20)))
    bar=$(avg "$s" $((ox + 20)) $((y - 18)))
    check "$(yes_if "[ \"$strip_before\" = \"$strip_after\" ]")" "scrolled, the toolbar strip keeps its own color ($strip_before, then $strip_after)"
    set -- $bar
    check "$(yes_if "[ ${1:-0} -gt $(( ${2:-0} + 20 )) ]")" "and the red block shows through the bar's frost above it ($bar)"
    i=0; while [ $i -lt $k ]; do vctl key Up >/dev/null; sleep 0.2; i=$((i + 1)); done; sleep 0.6

    # Shortcuts while the page has the keyboard (it was just clicked): the
    # window's own commands, sent by the server; a new tab's address field
    # takes the typing; Ctrl+W closes it again.
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'titled "Navigate"')" "Ctrl+T over the page opens a new tab ($(nav_title))"
    sleep 0.4
    vctl type "wqwq" >/dev/null; sleep 0.4
    check "$(yes_if 'vctl tree | grep -q wqwq')" "the new tab's address field takes the typing"
    vctl key ctrl+w >/dev/null
    i=0; while nav_title | grep -q '^Navigate$' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '! nav_title | grep -q "^Navigate$"')" "Ctrl+W closes it, the first page in front again ($(nav_title))"

    # The address field, on the glass over the page: a click there is
    # Navigate's, not the page's, and typing lands in the field.
    vctl pointer $((ox + 300)) $((oy - 20)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.3
    vctl type "zqzq" >/dev/null; sleep 0.4
    check "$(yes_if 'vctl tree | grep -q zqzq')" "a click on the address field over the page, and typing there, are Navigate's"
    vctl key Escape >/dev/null

    # A link with a target: a second tab, in front.
    vctl pointer $((ox + 480)) $((oy + 190)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "asks — Navigate"')" "a link with a target opens a tab in front ($(nav_title))"
    sleep 0.8
    s=$(shot MEM-1 second-tab)
    mark=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$s'), $((ox + 450)), $((oy + 60)), 60, 30)
print(*(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))")
    set -- $mark
    check "$(yes_if "[ ${1:-0} -ge 240 ] && [ ${2:-0} -ge 140 ] && [ ${2:-0} -le 165 ] && [ ${3:-255} -le 20 ]")" "the new tab's page shown (its orange mark: $mark)"
    rm -f "$state/navigate-prefs"
}
