# Escape stops a page still loading, as the Stop button does: with the page
# holding the keyboard (the web service stops it, and the page has the key
# too) and with the address field holding it (Navigate stops it). And
# Settings > Pages > Smooth scrolling: off by default, turned on and kept.
# The page that never finishes: a server here that sends its start and
# holds the rest. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    state=$HOME/.cache/vergence-headless/home/.local/state/vergence
    prefs=$state/navigate-prefs
    mkdir -p "$state"
    rm -f "$state/navigate-tabs" "$prefs"
    rm -f "$OUT/port"
    python3 -c "
import http.server, time
class Slow(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type', 'text/html; charset=utf-8')
        self.end_headers()
        self.wfile.write(b'<!doctype html><title>slow</title><p>still coming' + b' ' * 4096)
        self.wfile.flush()
        time.sleep(120)
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Slow)
s.daemon_threads = True
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    url=http://127.0.0.1:$(cat "$OUT/port")/slow.html

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1 — Navigate" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1 — Navigate" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $url" >/dev/null
    check "$(yes_if 'titled slow')" "a page that never finishes ($(nav_title))"
    check "$(yes_if 'has "button \"Stop\""')" "still loading: the Stop button"
    w=$(nav_line | cut -d' ' -f1)
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2 w_=$3 h=$4
    vctl focus "$w" >/dev/null; sleep 0.3

    # The page holds the keyboard (a click in it): Escape stops it.
    vctl pointer $((x + w_ / 2)) $((y + h / 2)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.3
    vctl key Escape >/dev/null
    check "$(yes_if 'gone "button \"Stop\""')" "Escape in the page: stopped"
    check "$(yes_if 'has "button \"Reload\""')" "and Reload in its place"

    # Loading again, the address field holding the keyboard: Escape stops it.
    vctl act "$w" "$(node 'button "Reload"')" press >/dev/null
    check "$(yes_if 'has "button \"Stop\""')" "reloaded: loading again"
    vctl key ctrl+l >/dev/null
    i=0; while ! tree | grep -F 'field "Address"' | grep -q focused && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
    vctl key Escape >/dev/null
    check "$(yes_if 'gone "button \"Stop\""')" "Escape in the address field: stopped"

    # Smooth scrolling in Settings > Pages: off by default, turned on and kept.
    vctl key ctrl+, >/dev/null
    i=0; while ! vctl windows | grep -q '"Navigate Settings"' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    vctl act "$sw" "$(node 'button "page: Pages"')" press >/dev/null
    check "$(yes_if 'has "switch \"Smooth scrolling\""')" "Settings > Pages: Smooth scrolling"
    check "$(yes_if '! tree | grep "switch \"Smooth scrolling\"" | grep -q " on"')" "off by default"
    vctl act "$sw" "$(node 'switch "Smooth scrolling"')" press >/dev/null
    i=0; while ! grep -q '^smooth-scrolling on' "$prefs" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q '^smooth-scrolling on' '$prefs'")" "turned on, and kept"
    sleep 0.5
    shot MEM-1 settings >/dev/null

    kill $srv 2>/dev/null
    rm -f "$prefs" "$state/navigate-tabs"
}
