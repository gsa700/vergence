# The address field names the page that is there: one that starts a load of
# another site which never answers, gone to at once or by way of a redirect,
# keeps its own address meanwhile; an address the person opened shows from its
# start.
# Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    rm -rf "$HEADLESS_HOME/.local/state/vergence"/navigate-tabs*
    port=$(free_port)
    # A site that takes a connection and says nothing, for as long as it runs.
    cat >"$OUT/silent.py" <<PY
import socket, time
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", $port)); s.listen(50)
held = []
while True:
    held.append(s.accept())
    print("asked", flush=True)
PY
    python3 -I "$OUT/silent.py" >>"$OUT/silent.txt" 2>&1 &
    silent=$!
    # The page: after a second it goes there, by the way its address says.
    own=$(free_port)
    cat >"$OUT/site.py" <<PY
import http.server
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        there = "http://localhost:$port/other"
        if self.path == "/redirect":
            self.send_response(302); self.send_header("Location", there); self.end_headers(); return
        to = "/redirect" if self.path == "/by-redirect" else there
        page = f'''<!doctype html><meta charset="utf-8"><title>first page</title><h1>Still this page</h1>
<script>setTimeout(() => {{ document.title = "going"; location.href = "{to}"; }}, 1000)</script>'''.encode()
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.end_headers(); self.wfile.write(page)
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", $own), H).serve_forever()
PY
    python3 -I "$OUT/site.py" >/dev/null 2>&1 &
    site=$!
    done_with() { kill "$silent" "$site" 2>/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; done_with; return; }
    nav() { vctl windows | grep '"vergence-browser"' | head -1; }
    shown() { sed -nE 's/.*"Address" = "([^"]*)".*/\1/p' "$1" | head -1; }
    tree() { vctl tree "$(nav | cut -d' ' -f1)"; }
    for how in at-once by-redirect; do
        : >"$OUT/silent.txt"
        vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser http://127.0.0.1:$own/$how" >/dev/null
        i=0; while [ ! -s "$OUT/silent.txt" ] && [ $i -lt 150 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 1
        tree >"$OUT/tree-$how.txt"; shot MEM-1 "$how" >/dev/null
        check "$(yes_if "[ -s '$OUT/silent.txt' ] && [ '$(shown "$OUT/tree-$how.txt")' = '127.0.0.1:$own' ]")" "a page going elsewhere $how keeps its own address ($(shown "$OUT/tree-$how.txt"))"
        [ $how = at-once ] && { spstop -f "$TARGET/vergence-browser( |\$)"; sleep 3; }
    done

    # The person's own (a link from another program, in a new tab): named at once.
    vctl spawn "$TARGET/vergence-browser http://localhost:$port/mine" >/dev/null
    i=0; while [ "$(tree | grep -c '"Address" = "localhost')" = 0 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    tree >"$OUT/tree-person.txt"; shot MEM-1 person >/dev/null
    check "$(yes_if "[ '$(shown "$OUT/tree-person.txt")' = 'localhost:$port' ]")" "an address the person opens shows from its start ($(shown "$OUT/tree-person.txt"))"
    done_with
}
