# Navigate: Page Source is the page's source, whatever the page downloads
# meanwhile. The page starts a download of its own just before the source
# comes, and the source comes by way of another address: each still goes where
# it belongs, the page's file to Downloads and the source to Edit; so too when
# the page's own is from the very address of the source. A source that never
# comes is said to have failed. Skipped where WebKit or python3 is missing.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs" "$OUT/port"
    cat >"$OUT/serve.py" <<'EOF'
import http.server, os, sys, time
out = sys.argv[1]
asked = lost = 0
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        global asked, lost
        if self.path == '/doc':
            asked += 1
            if asked == 1:
                return self.answer('<!doctype html><title>Busy page</title><p>words'
                    '<a id=same download="vg-same.bin" href="/doc">same</a><script>'
                    'const t=setInterval(async()=>{if(await(await fetch("/go")).text()==="yes")'
                    '{clearInterval(t);same.click();setTimeout(()=>{location="/vg-own.bin"},500)}},100)</script>')
            if asked == 3:
                return self.answer('the page\'s own of that address', 'vg-same.bin')
            time.sleep(3)
            self.send_response(302)
            self.send_header('Location', '/elsewhere')
            self.send_header('Content-Length', '0')
            self.end_headers()
        elif self.path == '/go':
            self.answer('yes' if asked > 1 else 'no')
        elif self.path == '/elsewhere':
            self.answer('<!doctype html><title>The real source</title>')
        elif self.path == '/lost':
            lost += 1
            if lost == 1:
                return self.answer('<!doctype html><title>Lost page</title><p>words')
            self.close_connection = True
        elif self.path == '/vg-own.bin':
            self.answer('the page\'s own file', 'vg-own.bin')
        else:
            self.send_error(404)
    def answer(self, text, name=None):
        body = text.encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/octet-stream' if name else 'text/html')
        self.send_header('Cache-Control', 'no-store')
        if name:
            self.send_header('Content-Disposition', 'attachment; filename="%s"' % name)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H)
open(out + '/port.new', 'w').write(str(s.server_address[1]))
os.rename(out + '/port.new', out + '/port')
s.serve_forever()
EOF
    python3 -I "$OUT/serve.py" "$OUT" >"$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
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
    dl=$HEADLESS_HOME/Downloads
    sources=$HEADLESS/run/navigate-source
    rm -rf "$dl"/vg-own* "$dl"/doc* "$dl"/elsewhere* "$sources"
    vctl spawn "env VERGENCE_WEB_LINGER=1 VERGENCE_WEB_DOWNLOADS=$OUT/downloads-list $TARGET/vergence-browser http://127.0.0.1:$(cat "$OUT/port")/doc" >/dev/null
    check "$(yes_if 'titled "Busy page — Navigate"')" "the page ($(nav_title))"
    sleep 1
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+u >/dev/null
    check "$(yes_if 'wait_for 8 test -s "$dl/vg-own.bin"')" "the page's own download is in Downloads"
    check "$(yes_if 'wait_for 8 grep -rq "own of that address" "$dl"')" "and its own from the source's address"
    check "$(yes_if 'wait_for 10 win_up vergence-edit')" "Page Source: Edit opens"
    ls -R "$sources" "$dl" >"$OUT/files.txt" 2>&1
    check "$(yes_if 'grep -rq "The real source" "$sources"')" "with the page's source"
    check "$(yes_if '! grep -rq "The real source" "$dl"')" "which is not among the downloads"
    check "$(yes_if '! grep -rq "own of that address" "$sources"')" "nor the page's own taken for it"
    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser http://127.0.0.1:$(cat "$OUT/port")/lost" >/dev/null
    check "$(yes_if 'titled "Lost page — Navigate"')" "another page ($(nav_title))"
    sleep 1
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+u >/dev/null
    check "$(yes_if 'has "source could not be read"')" "Page Source where none comes: said so"
    shot MEM-1 lost >/dev/null
    kill $srv 2>/dev/null
}
