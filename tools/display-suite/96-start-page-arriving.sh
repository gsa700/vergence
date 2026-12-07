# Navigate: a page opened from the start page. Its view has nothing to show
# yet (a white page stood in for a moment), or, on the start page reached by
# Back, still holds the page left (which showed for a moment); now the start
# page stays until the new page has drawn its first frame (the service tells
# when). A slow site (a second and a half before it answers) makes the moment long
# enough to look at. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HOME/.cache/vergence-headless/home
    marks=$home/.local/share/vergence/web/bookmarks
    state=$home/.local/state/vergence
    mkdir -p "$(dirname "$marks")" "$state"
    rm -f "$state/navigate-tabs" "$state/navigate-prefs" "$OUT/port"
    # /green answers at once, a green page; /slow after a second and a half, a blue one.
    python3 -c "
import http.server, time
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        slow = self.path.startswith('/slow')
        if slow:
            time.sleep(1.5)
        name, color = ('blue', '#1040e0') if slow else ('green', '#10c020')
        body = ('<!doctype html><title>%s</title><body style=\"margin:0;background:%s\">' % (name, color)).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    site=http://127.0.0.1:$(cat "$OUT/port")
    printf 'vergence-bookmarks 1\nlast 4\nmark 3 1 0 %s/green Green page\nmark 4 1 0 %s/slow Slow page\n' "$site" "$site" >"$marks"

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone_in() { i=0; while tree | grep -q "$1" && [ $i -lt "$2" ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    # The color in the middle of the page (the lower half of the window).
    middle() {
        set -- "$1" $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
        python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$1'), $2 + $4 // 2 - 20, $3 + $5 * 3 // 4, 40, 20)
print(*(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))"
    }
    green() { set -- $1; [ "${2:-0}" -gt 150 ] && [ "${1:-255}" -lt 90 ] && [ "${3:-255}" -lt 90 ]; }
    blue() { set -- $1; [ "${3:-0}" -gt 180 ] && [ "${1:-255}" -lt 90 ] && [ "${2:-255}" -lt 120 ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    # A new window's start page, the slow page asked for: the start page
    # stays (no white page in its place) until the page has drawn.
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"bookmark Slow page\""')" "a new window: the start page, its bookmarks"
    press 'button "bookmark Slow page"'
    sleep 0.4
    check "$(yes_if 'tree | grep -q "Privacy Report"')" "its first page on its way: the start page still shown"
    check "$(yes_if 'titled "blue — Navigate"')" "the slow page came ($(nav_title))"
    check "$(yes_if 'gone_in "Privacy Report" 8')" "its first frame drawn: the start page gone at once"
    sleep 0.5
    c=$(middle "$(shot MEM-1 new-window)")
    check "$(yes_if "blue '$c'")" "the page is blue ($c)"
    nav_pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    [ -n "$nav_pid" ] && kill "$nav_pid" 2>/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    i=0; while kill -0 "$nav_pid" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    rm -f "$state/navigate-tabs"
    # Again, by Back this time: the view then holds the page left.
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"bookmark Green page\""')" "a new window: the start page, its bookmarks"
    press 'button "bookmark Green page"'
    check "$(yes_if 'titled "green — Navigate"')" "the first page opened from it ($(nav_title))"
    sleep 1.5
    c=$(middle "$(shot MEM-1 first)")
    check "$(yes_if "green '$c'")" "the page is green ($c)"
    press 'button "Back"'
    check "$(yes_if 'has "Privacy Report"')" "Back: the start page again"
    sleep 0.5
    # The slow page asked for: while it has not answered, the start page
    # stays, and the page left by Back is not in sight.
    press 'button "bookmark Slow page"'
    sleep 0.4
    check "$(yes_if 'tree | grep -q "Privacy Report"')" "the slow page on its way: the start page still shown"
    c=$(middle "$(shot MEM-1 waiting)")
    check "$(yes_if "! green '$c'")" "and the page left by Back is not ($c)"
    check "$(yes_if 'titled "blue — Navigate"')" "the slow page came ($(nav_title))"
    # Told of its first frame, well before the three seconds a page that
    # draws nothing is waited for.
    check "$(yes_if 'gone_in "Privacy Report" 8')" "its first frame drawn: the start page gone at once"
    sleep 0.5
    c=$(middle "$(shot MEM-1 came)")
    check "$(yes_if "blue '$c'")" "the page is blue ($c)"
    # Back and Forward as before: the start page, then the page kept behind
    # it, at once (nothing new to draw).
    press 'button "Back"'
    check "$(yes_if 'titled "green — Navigate"')" "Back: the page before, in the view's own history ($(nav_title))"
    kill $srv 2>/dev/null
}
