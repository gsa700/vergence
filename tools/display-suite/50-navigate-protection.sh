# Protection milestone 1, step 8: the shield's panel in Navigate. The shield
# opens it over the page; Protection's switch there turns it on (its lists
# fetched, here the suite's own from a file), a click on the panel being
# Navigate's and not the page's beneath it; the front tab's site named with
# its own switch; the page's ad blocked, then shown again with the site
# turned off; a click on the page, or Escape, closes the panel. Skipped
# where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HEADLESS_HOME
    rm -rf "$home/.config/vergence/protection" "$home/.local/share/vergence/web" "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/protect.html" "$site/"
    python3 -c "
import struct, zlib
w = h = 64
raw = b''.join(b'\x00' + b'\x20\x60\xff' * w for _ in range(h))
def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
open('$site/ad-banner.png', 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))"
    printf '! Title: Suite list\n! Expires: 4 days\n/ad-banner.png\n##.ad-box\n##.ad-late\n' > "$OUT/list.txt"
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    url=http://127.0.0.1:$(cat "$OUT/port")/protect.html

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1 — Navigate" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1 — Navigate" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 VERGENCE_PROTECTION_LISTS='Suite list=file://$OUT/list.txt' $TARGET/vergence-browser $url" >/dev/null
    check "$(yes_if 'titled "img=loaded hidden=no collapsed=no late=no"')" "Protection off at first: the page whole ($(nav_title))"
    w=$(nav_line | cut -d' ' -f1)
    vctl focus "$w" >/dev/null; sleep 0.3
    # Where the page starts (the glass's foot): its red ad box, 20 points
    # down and in from the page's corner.
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2 wd=$3 ht=$4
    sleep 0.5
    s=$(shot MEM-1 page)
    glass=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$s')
def red(p): return abs(p[0] - 224) < 14 and abs(p[1] - 32) < 14 and abs(p[2] - 32) < 14
for yy in range($y, $y + $ht):
    if red(region.region(img, $x + 60, yy, 1, 1)[0]):
        print(yy - $y - 20); sys.exit()
print(84)")

    vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
    check "$(yes_if 'has "switch \"Protection for every site\""')" "the shield opens Protection's panel"
    check "$(yes_if 'has "switch \"Protection for every site\".*off"')" "Protection off in it"
    check "$(yes_if 'has "Off. Turned on"')" "saying what turning it on does"
    sleep 0.5
    shot MEM-1 panel-off >/dev/null

    # The switch clicked where it is drawn, over the page: the panel's right
    # edge 10 points in from the window's, the switch 14 more in, in the
    # panel's first line, under the glass (where the page starts).
    vctl pointer $((x + wd - 10 - 14 - 18)) $((y + glass + 6 + 14 + 12)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'has "switch \"Protection for every site\".*on"')" "a click on its switch turns Protection on"
    check "$(yes_if '[ "$(nav_title)" != "page clicked — Navigate" ]')" "and the page beneath the panel never got the click ($(nav_title))"
    check "$(yes_if 'has "Blocking ads and trackers with [0-9,]* filters from 2 lists"')" "the list fetched and made into filters, with the built-in social list"
    check "$(yes_if 'has "label \"127.0.0.1\""')" "the front tab's site named"
    check "$(yes_if 'has "switch \"Protection on this site\".*on"')" "with Protection on for it"
    sleep 0.4
    shot MEM-1 panel-on >/dev/null

    vctl key ctrl+r >/dev/null
    check "$(yes_if 'titled "img=blocked hidden=yes collapsed=yes late=yes"')" "reloaded: the ad blocked and hidden, and a box added after load hidden too ($(nav_title))"
    # The count beside the shield, where WebKit has our patch for it.
    lib=$WEBKIT_LIB
    if grep -q webkit_web_view_set_content_blocked_callback "$lib" 2>/dev/null; then
        check "$(yes_if 'has "button \"Protection\" = \"1 blocked\""')" "the shield counts the one load blocked"
        check "$(yes_if 'has "1 ad or tracker blocked on this page"')" "and its panel says so"
        check "$(yes_if 'has "label \"127.0.0.1\""')" "and of which host it was asked"
        sleep 0.4
        shot MEM-1 counted >/dev/null
    else
        echo "  skip the blocked count: this WebKit lacks the patch for it"
    fi
    vctl act "$w" "$(node 'switch "Protection on this site"')" press >/dev/null
    check "$(yes_if 'has "Off for this site"')" "Protection off for the site"
    vctl key ctrl+r >/dev/null
    check "$(yes_if 'titled "img=loaded hidden=no collapsed=no late=no"')" "the site shown whole ($(nav_title))"
    # The settings window (Ctrl+, from the app menu): the list and its
    # counts, the site that is off, turned on again from there.
    vctl key ctrl+, >/dev/null
    i=0; while ! vctl windows | grep -q '"Navigate Settings"' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if 'vctl windows | grep -q "\"Navigate Settings\""')" "Ctrl+, opens Navigate's settings window"
    # It opens on the page last left on: Protection, by its name.
    vctl act "$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)" "$(node 'button "page: Protection"')" press >/dev/null
    sleep 0.5
    check "$(yes_if 'has "label \"Suite list\""')" "its Protection page names the list"
    check "$(yes_if 'has "3 of 3 filters in use"')" "with its filters counted"
    check "$(yes_if 'has "Updated [A-Z][a-z][a-z] [0-9]*, [0-9]*:[0-9][0-9] [AP]M"')" "and when it was fetched"
    check "$(yes_if 'has "Turn on for 127.0.0.1"')" "the site Protection is off for, listed"
    check "$(yes_if 'has "label \"Vergence.s own list\""')" "the social trackers, built in, on by default"
    check "$(yes_if 'has "switch \"Hide cookie notices\".*off"')" "cookie notices shown until one says otherwise"
    sleep 0.5
    shot MEM-1 settings >/dev/null
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    # A list of one's own (a file here; HTTPS for anyone else), then removed.
    printf '! Title: Second\n##.nothing-here\n' > "$OUT/list2.txt"
    vctl act "$sw" "$(node 'field "New list address"')" set "file://$OUT/list2.txt" >/dev/null
    vctl act "$sw" "$(node 'button "Add List"')" press >/dev/null
    check "$(yes_if 'has "button \"Remove list2.txt\""')" "a list of one's own added, removable"
    check "$(yes_if 'has "Blocking ads and trackers with [0-9,]* filters from 3 lists"')" "and fetched with the others"
    vctl act "$sw" "$(node 'button "Remove list2.txt"')" press >/dev/null
    check "$(yes_if 'gone "button \"Remove list2.txt\""')" "and removed"
    # My Filters: one of one's own, saved and in effect.
    vctl act "$sw" "$(node 'text area "My Filters"')" set "example.org##.banner" >/dev/null
    vctl act "$sw" "$(node 'button "Save My Filters"')" press >/dev/null
    check "$(yes_if 'has "1 of your filters is in effect"')" "My Filters: one's own filter in effect"
    check "$(yes_if "grep -q 'example.org##.banner' '$home/.config/vergence/protection-filters'")" "and kept"
    # Cookie notices hidden: the switch kept (its list, here, from nowhere).
    vctl act "$sw" "$(node 'switch "Hide cookie notices"')" press >/dev/null
    check "$(yes_if 'has "switch \"Hide cookie notices\".*on"')" "Hide cookie notices turned on"
    check "$(yes_if "grep -q '^extra cookie-notices' '$home/.config/vergence/protection'")" "and kept"
    vctl act "$sw" "$(node 'switch "Hide cookie notices"')" press >/dev/null
    check "$(yes_if 'has "switch \"Hide cookie notices\".*off"')" "and off again"
    vctl act "$sw" "$(node 'button "Save My Filters"')" reveal >/dev/null; sleep 0.5
    shot MEM-1 my-filters >/dev/null
    vctl act "$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)" "$(node 'button "Turn on for 127.0.0.1"')" press >/dev/null
    check "$(yes_if 'has "None. Turn Protection off for one site"')" "turned on again from the settings window"
    w=$(nav_line | cut -d' ' -f1)
    vctl focus "$w" >/dev/null; sleep 0.3
    vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
    check "$(yes_if 'has "On for this site"')" "the shield's panel agrees"

    # A click in the page, away from the panel (and the settings window over
    # the middle): the panel closes, the page has the click.
    vctl pointer $((x + 100)) $((y + glass + 300)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'gone "switch \"Protection on this site\""')" "a click in the page closes the panel"
    check "$(yes_if 'titled "page clicked"')" "the click the page's ($(nav_title))"
    vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
    has "switch \"Protection on this site\"" >/dev/null
    vctl focus "$w" >/dev/null; sleep 0.2
    vctl key Escape >/dev/null
    check "$(yes_if 'gone "switch \"Protection on this site\""')" "Escape closes it too"

    # Protection Settings… in the panel: the settings window, open on
    # another page, turns to Protection.
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    vctl act "$sw" "$(node 'button "page: Sites"')" press >/dev/null
    check "$(yes_if 'has "button \"page: Sites\".*selected"')" "the settings window on Sites"
    w=$(nav_line | cut -d' ' -f1)
    vctl focus "$w" >/dev/null; sleep 0.2
    vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
    check "$(yes_if 'has "button \"Protection Settings\""')" "the shield's panel has Protection Settings"
    sleep 0.4
    shot MEM-1 panel-settings >/dev/null
    vctl act "$w" "$(node 'button "Protection Settings"')" press >/dev/null
    check "$(yes_if 'has "button \"page: Protection\".*selected"')" "which turns the settings window to Protection"
    check "$(yes_if 'gone "button \"Protection Settings\""')" "and closes the panel"

    vctl key ctrl+w >/dev/null
    kill $srv 2>/dev/null; wait $srv 2>/dev/null
}
