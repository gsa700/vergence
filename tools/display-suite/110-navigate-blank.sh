# Navigate: a new page that has committed but not drawn does not leave the
# last page's picture standing (the "previous website"). A local server
# holds page B's stylesheet back for 3 s, so B commits at once but cannot
# draw: within platform::BLANK_AFTER the red page A gives way to a plain
# white one, and B shows when its style comes. A quick page (C) replaces
# the last one with no blank between. Read from the service's trace
# (VERGENCE_WEB_DEBUG=1); the shots are for the eye.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    rm -f "$OUT/port"
    python3 -c "
import http.server, time
PAGES = {
    '/a': b'<!doctype html><title>page a</title><body style=\"margin:0;background:#c00;height:100vh\">',
    '/b': b'<!doctype html><title>page b</title><link rel=stylesheet href=/slow.css><body>b',
    '/c': b'<!doctype html><title>page c</title><body style=\"margin:0;background:#06c;height:100vh\">',
}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/slow.css':
            time.sleep(3)
            body, kind = b'body{margin:0;background:#0a0;height:100vh}', 'text/css'
        else:
            body, kind = PAGES.get(self.path, b'none'), 'text/html'
        self.send_response(200)
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Cache-Control', 'no-store')
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" >"$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    base=http://127.0.0.1:$(cat "$OUT/port")

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1 — Navigate" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1 — Navigate" ]; }
    go() { # go <url>: the address set as typed, then Enter
        w=$(nav_line | cut -d' ' -f1)
        n=$(vctl tree "$w" | grep -F 'field "Address"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
        vctl key ctrl+l >/dev/null; sleep 0.3
        vctl act "$w" "$n" set "$1" >/dev/null; sleep 0.2
        vctl key Return >/dev/null
    }
    blanks() { grep -c '^vergence-web [0-9.]*: blank view' "$OUT/web.err"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "sh -c 'VERGENCE_WEB_DEBUG=1 VERGENCE_WEB_LINGER=3 exec $TARGET/vergence-browser $base/a 2>$OUT/web.err'" >/dev/null
    check "$(yes_if 'titled "page a"')" "page A opens ($(nav_title))"
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null
    sleep 1
    shot MEM-1 a >/dev/null
    before=$(blanks)

    go "$base/b"
    sleep 1
    shot MEM-1 b-waiting >/dev/null
    check "$(yes_if "[ $(blanks) -gt $before ]")" "page B, committed but not drawn, blanked page A's picture"
    check "$(yes_if 'titled "page b"')" "page B shows once its style comes"
    sleep 3.5
    shot MEM-1 b-drawn >/dev/null

    before=$(blanks)
    go "$base/c"
    check "$(yes_if 'titled "page c"')" "page C opens"
    sleep 1
    shot MEM-1 c >/dev/null
    check "$(yes_if "[ $(blanks) -eq $before ]")" "a quick page (C) replaces the last with no blank between"

    pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    kill $srv 2>/dev/null
    sleep 1
}
