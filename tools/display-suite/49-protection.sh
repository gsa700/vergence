# Protection milestone 1, steps 3 and 5: Protection is off until turned on,
# and nothing is fetched before then; turned on, its lists (here one of the
# suite's own, from a file) are fetched and made into WebKit's filters, and
# a page served over HTTP by the suite loses its ad image (a network
# filter) and its ad box (element hiding); Protection off for the site
# shows both again, and off altogether as well. The settings and the list
# are kept. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HEADLESS_HOME
    rm -rf "$home/.config/vergence/protection" "$home/.local/share/vergence/web"
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/protect.html" "$site/"
    # A 64x64 picture for the ad image.
    python3 -c "
import struct, zlib
w = h = 64
raw = b''.join(b'\x00' + b'\x20\x60\xff' * w for _ in range(h))
def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
open('$site/ad-banner.png', 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))"
    printf '! Title: Suite list\n! Expires: 4 days\n/ad-banner.png\n##.ad-box\n##.ad-late\n' > "$OUT/list.txt"
    # The suite's web server, on a free port.
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    port=$(cat "$OUT/port")
    url=http://127.0.0.1:$port/protect.html

    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 VERGENCE_PROTECTION_LISTS="Suite list=file://$OUT/list.txt" $TARGET/vweb open "\$1" $url <"$fifo" >"$log" 2>>"$OUT/vweb.err"
EOF
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }
    last_title() { grep '^title' "$log" | tail -1 | cut -c7-; }
    titled() { i=0; while [ "$(last_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_title)" = "$1" ]; }
    # The last Site line told.
    last_site() { grep '^site ' "$log" | tail -1; }
    sited() { i=0; while [ "$(last_site)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_site)" = "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "$TARGET/vnative --title protect-host --size 800x600 --region 20,20,760,560 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    check "$(yes_if 'titled "img=loaded hidden=no collapsed=no late=no"')" "Protection off at first: the ad image and box shown ($(last_title))"
    check "$(yes_if 'sited "site 127.0.0.1 off"')" "the view told its site and that Protection is off there"
    check "$(yes_if '[ ! -e "$home/.local/share/vergence/web/lists" ]')" "nothing fetched before Protection is turned on"
    shot MEM-1 off >/dev/null

    echo "protection on" >&9
    check "$(yes_if 'said "^protection on fetching"')" "turned on: the lists fetched"
    check "$(yes_if 'said "^  list Suite list 3/3 updated=[1-9]"')" "the list read: 3 filters, all carried"
    check "$(yes_if 'said "^protection on ready"')" "and made into WebKit's filters"
    check "$(yes_if 'sited "site 127.0.0.1 on"')" "the view told Protection is on for its site"
    echo "reload" >&9
    check "$(yes_if 'titled "img=blocked hidden=yes collapsed=yes late=yes"')" "the ad image blocked and collapsed, the box hidden, and one added after load ($(last_title))"
    shot MEM-1 on >/dev/null
    check "$(yes_if "grep -q '^protection on' '$home/.config/vergence/protection'")" "the setting kept"
    check "$(yes_if "[ -s '$home/.local/share/vergence/web/lists/list-0.txt' ]")" "the list kept"

    echo "site 127.0.0.1 off" >&9
    check "$(yes_if 'sited "site 127.0.0.1 off"')" "Protection off for the site, told"
    echo "reload" >&9
    check "$(yes_if 'titled "img=loaded hidden=no collapsed=no late=no"')" "the site shown whole ($(last_title))"
    check "$(yes_if "grep -q '^site-off 127.0.0.1' '$home/.config/vergence/protection'")" "the site's setting kept"

    echo "site 127.0.0.1 on" >&9
    check "$(yes_if 'sited "site 127.0.0.1 on"')" "on again for the site"
    echo "reload" >&9
    check "$(yes_if 'titled "img=blocked hidden=yes collapsed=yes late=yes"')" "blocked again ($(last_title))"

    echo "protection off" >&9
    check "$(yes_if 'said "^protection off ready"')" "turned off, told"
    echo "reload" >&9
    check "$(yes_if 'titled "img=loaded hidden=no collapsed=no late=no"')" "off: the page whole ($(last_title))"

    echo "close" >&9
    exec 9>&-
    kill $srv 2>/dev/null; wait $srv 2>/dev/null
}
