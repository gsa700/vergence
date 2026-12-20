# Navigate's keys from its command table, while a page has the keyboard
# (the server sends them) and while Navigate has it (the toolkit does):
# Alt+Left and Alt+Right go back and forward, as the toolbar's arrows, and
# F5 reloads, as Ctrl+R; Ctrl+L chooses the whole address. A local server counts how often each page is asked
# for. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    rm -f "$OUT/port" "$OUT/hits"
    python3 -c "
import http.server
PAGES = {
    '/a': b'<!doctype html><title>page a</title><body>a',
    '/b': b'<!doctype html><title>page b</title><body>b',
}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        open('$OUT/hits', 'a').write(self.path + '\\n')
        body = PAGES.get(self.path, b'none')
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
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
    titled() { [ "$(nav_title)" = "$1 — Navigate" ]; }
    hits() { grep -c "^$1\$" "$OUT/hits" 2>/dev/null; }
    more_b() { [ "$(hits /b)" -gt "$1" ]; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "$TARGET/vergence-browser $base/a" >/dev/null
    check "$(yes_if 'wait_for 15 titled "page a"')" "page A opens ($(nav_title))"
    w=$(nav_line | cut -d' ' -f1)
    vctl focus "$w" >/dev/null; sleep 1
    n=$(vctl tree "$w" | grep -F 'field "Address"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl key ctrl+l >/dev/null; sleep 0.3
    vctl act "$w" "$n" set "$base/b" >/dev/null; sleep 0.2
    vctl key Return >/dev/null
    check "$(yes_if 'wait_for 15 titled "page b"')" "page B by its address ($(nav_title))"
    sleep 1
    vctl key alt+Left >/dev/null
    check "$(yes_if 'wait_for 10 titled "page a"')" "Alt+Left goes back ($(nav_title))"
    sleep 0.5
    vctl key alt+Right >/dev/null
    check "$(yes_if 'wait_for 10 titled "page b"')" "Alt+Right goes forward ($(nav_title))"
    sleep 1
    was=$(hits /b)
    vctl key F5 >/dev/null
    check "$(yes_if "wait_for 10 more_b $was")" "F5 reads the page again (asked for $(hits /b) times, was $was)"
    was=$(hits /b)
    vctl key ctrl+r >/dev/null
    check "$(yes_if "wait_for 10 more_b $was")" "Ctrl+R too"
    # Ctrl+L chooses the whole address, not only the site shown before the
    # field had the keyboard: what is typed then replaces all of it.
    sleep 0.5
    vctl key ctrl+l >/dev/null; sleep 0.3
    vctl type "zq" >/dev/null; sleep 0.3
    addr() { vctl tree "$w" | grep -F 'field "Address"' | head -1; }
    typed_alone() { addr | grep -q zq && ! addr | grep -qF /b; }
    check "$(yes_if typed_alone)" "Ctrl+L chooses the whole address ($(addr | grep -oE '"[^"]*zq[^"]*"' | head -1))"
    vctl key Escape >/dev/null
    pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    kill $srv 2>/dev/null
}
