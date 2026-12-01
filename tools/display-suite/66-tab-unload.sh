# Navigate unloads a page long in back (five minutes; seconds here, by
# VERGENCE_TAB_UNLOAD_SECS): its tab keeps its title, and the page is loaded
# again when the tab is chosen; a page holding text typed and not sent is
# kept. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -f "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    printf '<!doctype html><title>Plain</title><p>a page</p>\n' > "$site/plain.html"
    # Text in a field the page did not put there: typed, not sent.
    printf '<!doctype html><title>Typed</title><input id="f" value=""><script>document.getElementById("f").value = "a draft";</script>\n' > "$site/typed.html"
    printf '<!doctype html><title>Front</title><p>front</p>\n' > "$site/front.html"
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    base=http://127.0.0.1:$(cat "$OUT/port")
    loads() { grep -c "GET /$1 " "$OUT/http.log"; }

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    key() { vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.2; vctl key "$1" >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_TAB_UNLOAD_SECS=3 VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/plain.html $base/typed.html $base/front.html" >/dev/null
    check "$(yes_if 'titled "Front — Navigate"')" "three tabs, the last in front ($(nav_title))"
    sleep 1
    check "$(yes_if '[ "$(loads plain.html)" = 1 ] && [ "$(loads typed.html)" = 1 ]')" "each page loaded once"
    # Past the wait, and a look or two after it.
    sleep 8
    check "$(yes_if 'grep -q "plain.html" "$home/.local/state/vergence/navigate-tabs"')" "unloaded, the tab still kept with its address"
    key ctrl+Tab
    check "$(yes_if 'titled "Plain — Navigate"')" "chosen again ($(nav_title))"
    check "$(yes_if '[ "$(loads plain.html)" = 2 ]')" "its page loaded again ($(loads plain.html) loads)"
    key ctrl+Tab
    check "$(yes_if 'titled "Typed — Navigate"')" "the page with typed text ($(nav_title))"
    check "$(yes_if '[ "$(loads typed.html)" = 1 ]')" "kept, not unloaded ($(loads typed.html) load)"
    kill $srv 2>/dev/null
}
