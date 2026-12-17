# Protection milestone 4, step 2c: blocks judged outside WebKit's rules.
# A list blocking a script and an image by their types (one image let
# through by an exception for images), the page itself (`$document`) and a
# pop-up (`$popup`): the typed blocks and the exception hold; the blocked
# page is never fetched and Navigate's own page says why in its place; the
# pop-up is never asked for. Skipped where WebKit is not installed.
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
    cp "$ROOT/tools/display-suite/web/protect-pages.html" "$site/index.html"
    echo 'window.adScript = true;' >"$site/ad-script.js"
    printf '<title>the blocked page</title>' >"$site/blocked-page.html"
    printf '<title>the pop-up</title>' >"$site/pop.html"
    python3 -c "
import struct, zlib
w = h = 32
raw = b''.join(b'\x00' + b'\x20\x60\xff' * w for _ in range(h))
def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
open('$site/ad-img.png', 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))"
    printf '! Title: Suite list\n! Expires: 4 days\n/ad-script.js$script\n/ad-img.png$image\n@@/ad-img.png?ok$image\n/blocked-page.html$document\n/pop.html$popup\n' >"$OUT/list.txt"
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" >"$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    base=http://127.0.0.1:$(cat "$OUT/port")

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1 — Navigate" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1 — Navigate" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt "${2:-100}" ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    go() {
        vctl key ctrl+l >/dev/null; sleep 0.3
        vctl act "$w" "$(node 'field "Address"')" set "$1" >/dev/null; sleep 0.2
        vctl key Return >/dev/null
    }
    served() { grep -q "GET /$1" "$OUT/http.log"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    mkdir -p "$home/.config/vergence"
    printf 'protection on\n' >"$home/.config/vergence/protection"
    vctl spawn "sh -c 'VERGENCE_WEB_DEBUG=1 VERGENCE_WEB_LINGER=3 VERGENCE_PROTECTION_LISTS=\"Suite list=file://$OUT/list.txt\" exec $TARGET/vergence-browser about:blank >$OUT/web.out 2>$OUT/web.err'" >/dev/null
    i=0; while ! nav_line | grep -q . && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    sleep 1
    w=$(nav_line | cut -d' ' -f1)
    vctl focus "$w" >/dev/null
    vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
    check "$(yes_if 'has "Blocking ads and trackers with [0-9,]* filters from 2 lists" 300')" "the suite's list in use"
    vctl key Escape >/dev/null; sleep 0.5

    go "$base/index.html"
    check "$(yes_if 'titled "script=blocked img=blocked okimg=loaded"')" "a script and an image blocked by their types, one let through by an exception ($(nav_title))"

    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    vctl pointer $(($1 + 300)) $(($2 + 300)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    sleep 1.5
    check "$(yes_if '! served pop.html')" "the pop-up never fetched"
    check "$(yes_if '[ "$(vctl windows | grep -c "\"vergence-browser\"")" = 1 ] && ! tree | grep -q "the pop-up"')" "and no window or tab opened for it"
    check "$(yes_if 'grep -q "blocked the pop-up" "$OUT/web.err"')" "Protection said it blocked the pop-up"

    go "$base/blocked-page.html"
    check "$(yes_if 'titled "Blocked: 127.0.0.1"')" "the page itself blocked: Navigate's page says why ($(nav_title))"
    check "$(yes_if '! served blocked-page.html')" "and the page was never fetched"
    shot MEM-1 blocked-page >/dev/null
    kill $srv 2>/dev/null
}
