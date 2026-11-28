# Web milestone 2, step 4: the toolkit's web_view element (the vwebview
# example: Back, Forward, Reload and an address field above the page, a
# status line below). The page is laid out where the element is, under the
# toolbar; the title reaches the window; a click on the page's alert button
# is told to the program, which answers; a right click on a link opens the
# toolkit's menu, drawn by the server, whose first line asks the program for
# a new view; a select list opens as the server's menu and a line chosen
# with the keys reaches the page. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    page=$ROOT/tools/display-suite/web/asks.html
    log=$OUT/vwebview.log
    rm -f "$log"
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }
    last_title() { grep '^title' "$log" | tail -1 | cut -c7-; }
    titled() { i=0; while [ "$(last_title)" != "$1" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_title)" = "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "sh -c 'VERGENCE_WEB_LINGER=3 exec $TARGET/examples/vwebview file://$page >$log 2>$OUT/vwebview.err'" >/dev/null
    check "$(yes_if 'said "^title asks"')" "the page's title told to the program"
    i=0; while [ -z "$(win_line asks)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ -n "$(win_line asks)" ]')" "the window titled from the page"
    sleep 0.8

    # Where the page is: its red bar's top left corner, found in the window.
    set -- $(win_geo asks) 0 0 0 0
    x=$1 y=$2 w=$3 h=$4
    s=$(shot MEM-1 page)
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
    check "$(yes_if "[ $py -ge 20 ] && [ $py -le 90 ]")" "and below the toolbar ($py points down)"
    ox=$((x + px)) oy=$((y + py))

    vctl focus "$(win_index asks)" >/dev/null
    sleep 0.3
    # The page's alert, told to the program, answered by it.
    vctl pointer $((ox + 100)) $((oy + 80)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'said "^dialog Alert hello"')" "a page's alert told to the program"
    check "$(yes_if 'titled alerted')" "answered, the page goes on"

    # A right click on a link: the toolkit's menu, its first line Open Link in New Tab.
    vctl pointer $((ox + 300)) $((oy + 140)) >/dev/null; sleep 0.2
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.6
    shot MEM-1 link-menu >/dev/null
    vctl key Down >/dev/null; sleep 0.1
    vctl key Return >/dev/null
    check "$(yes_if 'said "^newview https://example.org/new"')" "the menu's Open Link in New Tab asks the program for a view"

    # A select list as the server's menu, a line chosen with the keys.
    vctl pointer $((ox + 300)) $((oy + 80)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.6
    shot MEM-1 select-menu >/dev/null
    # Down: Apple, then Lemon and Orange (the group's heading passed by).
    for k in 1 2 3; do vctl key Down >/dev/null; sleep 0.1; done
    vctl key Return >/dev/null
    check "$(yes_if 'titled "chose:o"')" "Orange chosen in the menu reaches the page ($(last_title))"
}
