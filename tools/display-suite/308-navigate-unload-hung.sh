# Navigate: a page that never answers whether it may be let go of (its script
# never rests) does not keep the tabs behind it loaded. Over a budget for
# four pages with two to go, the two used longest ago are stuck: once they
# have had their time to answer, the next in line goes. Skipped where WebKit
# or python3 is missing.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs" "$OUT/port"
    site=$OUT/site
    mkdir -p "$site"
    # Stuck from a moment after it is shown, and not for good: a test that
    # fails leaves nothing spinning.
    for n in 1 2; do
        printf '<!doctype html><title>Stuck %s</title><script>setTimeout(()=>{const e=Date.now()+60000;while(Date.now()<e);},2000)</script>\n' $n >"$site/stuck$n.html"
    done
    printf '<!doctype html><title>Idle</title><p>idle</p>\n' >"$site/idle.html"
    printf '<!doctype html><title>Front</title><p>front</p>\n' >"$site/front.html"
    # Never from WebKit's cache: a page let go and loaded again is asked for again.
    python3 -I -c "
import functools, http.server
class H(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        self.send_header('Cache-Control', 'no-store')
        super().end_headers()
h = functools.partial(H, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" >"$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    base=http://127.0.0.1:$(cat "$OUT/port")
    loads() { grep -c "GET /$1 " "$OUT/http.log"; }
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_TAB_UNLOAD_SECS=3 VERGENCE_WEB_BUDGET_MB=300 VERGENCE_MEMORY_LOG=1 VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/stuck1.html" >/dev/null
    titled "Stuck 1 — Navigate"
    for p in stuck2:"Stuck 2" idle:Idle front:Front; do
        vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/${p%%:*}.html" >/dev/null
        titled "${p#*:} — Navigate" || break
    done
    check "$(yes_if 'titled "Front — Navigate"')" "four tabs, the first two stuck, the last in front ($(nav_title))"
    check "$(yes_if '[ "$(loads idle.html)" = 1 ]')" "each loaded once"
    # In back long enough, the stuck ones' ten seconds, and a look or two.
    sleep 20
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+shift+Tab >/dev/null
    check "$(yes_if 'titled "Idle — Navigate"')" "the tab behind them chosen ($(nav_title))"
    i=0; while [ "$(loads idle.html)" -lt 2 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(loads idle.html)" = 2 ]')" "it was let go in their place, and is loaded again ($(loads idle.html) loads)"
    kill $srv 2>/dev/null
}
