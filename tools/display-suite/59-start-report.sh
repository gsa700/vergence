# Start page milestone 1, step 2: the start page's Privacy Report. Protection
# off: the card says so, and its Turn On button turns it on (the suite's
# list, from a file), the filters' line shown as they are ready; nothing
# blocked yet. A page whose ad is blocked, opened from the address field;
# then a new tab: the card counts it for the week, and opened, names the site. The
# site's data forgotten from the shield's panel: its count goes too, and the
# file the counts are kept in is the person's alone. Skipped where WebKit is
# not installed or lacks our patch for counting blocked loads.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    lib=${VERGENCE_WEBKIT_LIB:-/usr/lib/libWPEWebKit-2.0.so.1}
    if ! grep -q webkit_web_view_set_content_blocked_callback "$lib" 2>/dev/null; then
        echo "  skip this WebKit lacks the patch for counting blocked loads"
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
    printf '! Title: Suite list\n! Expires: 4 days\n/ad-banner.png\n##.ad-box\n' > "$OUT/list.txt"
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

    nav_lines() { vctl windows | grep '"vergence-browser"'; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    env="env VERGENCE_WEB_LINGER=3 VERGENCE_PROTECTION_LISTS='Suite list=file://$OUT/list.txt'"

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "$env $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "Protection is off. Ads and trackers can follow you."')" "the start page's card: Protection off"
    w() { nav_lines | head -1 | cut -d' ' -f1; }
    vctl act "$(w)" "$(node 'button "Turn Protection on"')" press >/dev/null
    check "$(yes_if 'has "Blocking ads and trackers with [0-9,]* filters from 2 lists"')" "Turn On: the list fetched, its filters ready"
    check "$(yes_if 'has "Nothing blocked this week yet."')" "and nothing blocked yet"
    sleep 0.5
    shot MEM-1 report-on >/dev/null

    # The page opened from the address field: its ad blocked.
    vctl act "$(w)" "$(node 'field "Address"')" set "$url" >/dev/null
    vctl act "$(w)" "$(node 'field "Address"')" press >/dev/null
    check "$(yes_if 'has "img=blocked hidden=yes collapsed=yes"')" "a page opened from the address field, its ad blocked"

    # A new tab: the week's count, and the site.
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'has "1 ad or tracker blocked this week."')" "a new tab's card counts it for the week"
    check "$(yes_if 'has "label \"127.0.0.1\""')" "the card names the site it was blocked on"
    sleep 0.5
    shot MEM-1 report-sites >/dev/null

    # The site's data forgotten from the page's shield: its count goes too.
    vctl key ctrl+w >/dev/null
    has 'img=blocked' >/dev/null
    vctl act "$(w)" "$(node 'button "Protection"')" press >/dev/null
    has 'button "Forget this site.s data now"' >/dev/null
    vctl act "$(w)" "$(node 'button "Forget this site.s data now"')" press >/dev/null
    sleep 0.5
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'has "Nothing blocked this week yet."')" "forgotten: the site's count gone from the report"
    f=$home/.local/share/vergence/web/blocked
    # Forgetting saves it at once, but written whole (synced, then renamed
    # into place): under load that takes a moment after the card changes.
    j=0; while [ ! -e "$f" ] && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
    check "$(yes_if "[ -e '$f' ] && [ \"\$(stat -c %a '$f' 2>/dev/null || stat -f %Lp '$f')\" = 600 ]")" "the counts' file is the person's alone"
    kill $srv 2>/dev/null
}
