# Mood Lighting from a page's first frame: the web service tells a page's
# color as soon as it draws, not only once it has loaded. A local server
# sends a page with a theme-color at once and holds back an image on it for
# 6 s: the color is told while the page is still loading, and again once it
# has loaded. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    rm -f "$OUT/port"
    python3 -c "
import http.server, time
PAGE = b'<!doctype html><title>slow</title><meta name=theme-color content=#c4552f><body><p>soon</p><img src=/slow.png>'
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/slow.png':
            time.sleep(6)
            body, kind = b'', 'image/png'
        else:
            body, kind = PAGE, 'text/html'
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
    port=$(cat "$OUT/port" 2>/dev/null)

    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 $TARGET/vweb open "\$1" http://127.0.0.1:$port/ <"$fifo" >"$log" 2>>"$OUT/vweb.err"
EOF
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill "$srv"; return; }
    vctl spawn "$TARGET/vnative --title web-host --size 800x600 --region 40,60,720,500 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    check "$(yes_if 'said "^title slow"')" "the page arrives ($(grep '^title' "$log" | tail -1))"
    check "$(yes_if 'said "^color .* hue 1[3-7] .*(theme-color)"')" "its theme-color told ($(grep '^color' "$log" | head -1))"
    check "$(yes_if "! grep -q '^progress 1.00 done' '$log'")" "while it is still loading (its image held back)"
    check "$(yes_if 'said "^progress 1.00 done"')" "then it loads"
    cp "$log" "$OUT/told.txt"

    echo "close" >&9
    said '^closed' >/dev/null
    exec 9>&-
    kill "$srv" 2>/dev/null
}
