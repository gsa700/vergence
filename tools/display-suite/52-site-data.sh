# Protection milestone 1, step 6: a site's cookies and data, and the
# permissions it asked for. A page served over HTTP by the suite sets a
# cookie and stored data on each visit: kept by default; set to be forgotten
# when its tabs close, they are gone a little after its page is left; set to
# be kept, they stay; Forget Now removes them at once. A permission answered
# with "remember" is kept for the site, and the site is not asked again
# until it is taken back. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.config/vergence/protection" "$home/.local/share/vergence/web" "$home/.local/share/vergence-web"
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/cookies.html" "$site/"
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
    url=http://127.0.0.1:$port/cookies.html

    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 $TARGET/vweb open "\$1" $url <"$fifo" >"$log" 2>>"$OUT/vweb.err"
EOF
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }
    last_title() { grep '^title' "$log" | tail -1 | cut -c7-; }
    titled() { i=0; while [ "$(last_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_title)" = "$1" ]; }
    last_data() { grep '^data ' "$log" | tail -1; }
    dataed() { i=0; while [ "$(last_data)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_data)" = "$1" ]; }
    ask_of() { grep "^$1 " "$log" | tail -1 | cut -d' ' -f2; }
    # visit: the page loaded afresh (after a blank page, so its title is new).
    visit() { echo "load about:blank" >&9; sleep 0.5; echo "load $url" >&9; }
    # leave_for <seconds>: the site's page left (a blank page shown) that long.
    leave_for() { echo "load about:blank" >&9; sleep "$1"; }
    settings=$home/.config/vergence/protection

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "$TARGET/vnative --title site-data --size 800x600 --region 20,20,760,560 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    check "$(yes_if 'titled "cookie=no stored=no"')" "the first visit finds nothing ($(last_title))"
    check "$(yes_if 'dataed "data 127.0.0.1 keep"')" "the site's data is kept by default ($(last_data))"
    visit
    check "$(yes_if 'titled "cookie=yes stored=yes"')" "the next visit finds its cookie and data ($(last_title))"

    # Kept: still there after the page has been left longer than the grace.
    leave_for 22
    visit
    check "$(yes_if 'titled "cookie=yes stored=yes"')" "kept: still there after leaving the site ($(last_title))"

    # Forgotten when its tabs close: gone a little after the page is left.
    echo "data 127.0.0.1 forget" >&9
    check "$(yes_if 'dataed "data 127.0.0.1 forget"')" "set to be forgotten when its tabs close, told"
    check "$(yes_if "grep -q '^data 127.0.0.1 forget' '$settings'")" "and kept in the settings"
    # Back within the grace: still there.
    leave_for 3
    visit
    check "$(yes_if 'titled "cookie=yes stored=yes"')" "back within the grace: still there ($(last_title))"
    leave_for 22
    visit
    check "$(yes_if 'titled "cookie=no stored=no"')" "left longer than the grace: forgotten ($(last_title))"

    # Forget Now.
    echo "data 127.0.0.1 keep" >&9
    check "$(yes_if 'dataed "data 127.0.0.1 keep"')" "set to be kept again"
    visit
    check "$(yes_if 'titled "cookie=yes stored=yes"')" "its cookie set again ($(last_title))"
    echo "forget 127.0.0.1" >&9
    sleep 2
    visit
    check "$(yes_if 'titled "cookie=no stored=no"')" "Forget Now: gone at once ($(last_title))"

    # A permission, remembered for the site.
    sleep 0.5
    set -- $(win_geo site-data)
    x=$1 y=$2
    vctl focus "$(win_index site-data)" >/dev/null
    click() { vctl pointer $((x + 300)) $((y + 300)) >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; }
    click
    check "$(yes_if 'said "^permission [0-9]* notifications http://127.0.0.1"')" "the page asks to show notifications"
    echo "remember $(ask_of permission) yes" >&9
    check "$(yes_if 'titled notify:granted')" "allowed ($(last_title))"
    check "$(yes_if 'dataed "data 127.0.0.1 keep notifications=allow"')" "the answer told with the site ($(last_data))"
    check "$(yes_if "grep -q '^permission 127.0.0.1:[0-9]* notifications allow' '$settings'")" "and kept in the settings"
    asked=$(grep -c '^permission ' "$log")
    visit
    titled "cookie=yes stored=yes" >/dev/null
    click
    check "$(yes_if 'titled notify:granted')" "asked again on the next visit: allowed ($(last_title))"
    check "$(yes_if "[ \"\$(grep -c '^permission ' '$log')\" = $asked ]")" "without asking the program again"
    echo "forgetpermission 127.0.0.1 notifications" >&9
    check "$(yes_if 'dataed "data 127.0.0.1 keep"')" "taken back, told ($(last_data))"
    check "$(yes_if "! grep -q '^permission ' '$settings'")" "and gone from the settings"
    echo "sitedata" >&9
    check "$(yes_if 'said "^sitedata default=keep"')" "the settings as a whole, told on asking"
    check "$(yes_if 'said "^  data 127.0.0.1 keep"')" "with the site's own setting"

    echo "close" >&9
    said '^closed' >/dev/null
    exec 9>&-
    kill $srv 2>/dev/null
}
