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
}
