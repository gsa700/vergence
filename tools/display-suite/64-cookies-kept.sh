# Navigate's cookies outlive the web service (security pass of 2026-11-30:
# they lived in memory only, every sign-in gone when the service ended): a
# page's cookie set, Navigate closed and the service gone, Navigate again:
# the cookie still there, in a file of the person's own beside the other
# site data. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HOME/.cache/vergence-headless/home
    web=$home/.local/share/vergence/web
    rm -rf "$web/cookies.sqlite" "$home/.config/vergence/protection" "$home/.local/state/vergence/navigate-tabs"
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
    url=http://127.0.0.1:$(cat "$OUT/port")/cookies.html

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    # The service this test's Navigate started: gone when that process is
    # (its last page's site waits 15 s for a quick return, then the linger).
    service_gone() { i=0; while kill -0 "$svc" 2>/dev/null && [ $i -lt 250 ]; do sleep 0.1; i=$((i + 1)); done; ! kill -0 "$svc" 2>/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $url" >/dev/null
    check "$(yes_if 'titled "cookie=no stored=no — Navigate"')" "a first visit: no cookie yet ($(nav_title))"
    sleep 1
    svc=$(pgrep -n -x vergence-web)
    check "$(yes_if '[ -n "$svc" ]')" "the web service running ($svc)"
    # Closed by the person, and the web service gone after its linger.
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key ctrl+w >/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if service_gone)" "Navigate closed, the web service gone"
    check "$(yes_if "[ -s '$web/cookies.sqlite' ]")" "the cookies in a file on disk"
    check "$(yes_if "[ \"\$(stat -c %a '$web/cookies.sqlite' 2>/dev/null || stat -f %Lp '$web/cookies.sqlite')\" = 600 ]")" "the person's alone"
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $url" >/dev/null
    check "$(yes_if 'titled "cookie=yes stored=yes — Navigate"')" "opened again: the cookie and stored data still there ($(nav_title))"
    kill $srv 2>/dev/null
}
