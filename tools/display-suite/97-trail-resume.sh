# Navigate: a trail resumed brings its history back. Resume loaded the page
# the trail was left at and nothing more: Back had nowhere to go, and the
# trail's earlier pages could not be reached. Now Back at the resumed page
# goes to the page of the trail that led there, and on to its first, then to
# the start page; Forward returns along them; and each page in a trail's card
# is a link that resumes the trail there. Skipped where WebKit is not
# installed.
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
    rm -f "$home/.local/share/vergence/web/trails"
    # Three pages, each one link the size of the page to the next.
    python3 -c "
import http.server
names = ['one', 'two', 'three']
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        name = self.path.strip('/')
        if name not in names:
            self.send_error(404); return
        i = names.index(name)
        link = '<a href=\"/%s\" style=\"display:block;height:100vh\">on</a>' % names[i + 1] if i + 1 < len(names) else 'the end'
        body = ('<!doctype html><title>%s</title><body style=\"margin:0\">%s' % (name, link)).encode()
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
    printf 'vergence-bookmarks 1\nlast 3\nmark 3 1 0 %s/one Page one\n' "$site" >"$marks"

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    enabled() { tree | grep -F "$1" | head -1 | grep -qv '\[off\]'; }
    turns_on() { i=0; while ! enabled "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; enabled "$1"; }
    turns_off() { i=0; while enabled "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; ! enabled "$1"; }
    # A click in the middle of the page (its link).
    click_page() {
        set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
        vctl pointer $(($1 + $3 / 2)) $(($2 + $4 * 3 / 4)) >/dev/null; sleep 0.2
        vctl press left >/dev/null; vctl release left >/dev/null
    }
    close_nav() {
        pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
        [ -n "$pid" ] && kill "$pid" 2>/dev/null
        i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
        i=0; while [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    # A trail of three pages, each reached by the last one's link.
    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"bookmark Page one\""')" "a new window: the start page"
    press 'button "bookmark Page one"'
    check "$(yes_if 'titled "one — Navigate"')" "the first page ($(nav_title))"
    sleep 1; click_page
    check "$(yes_if 'titled "two — Navigate"')" "its link: the second ($(nav_title))"
    sleep 1; click_page
    check "$(yes_if 'titled "three — Navigate"')" "its link: the third ($(nav_title))"
    sleep 1
    # Navigate closed (its service with it, the trail kept), and opened again:
    # a new tab, nothing in its history.
    close_nav
    sleep 2.5
    rm -f "$state/navigate-tabs"
    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"Resume one\""')" "opened again: the trail on the start page"
    shot MEM-1 trail-card >/dev/null
    press 'button "Resume one"'
    check "$(yes_if 'titled "three — Navigate"')" "Resume: where it was left ($(nav_title))"
    check "$(yes_if 'turns_on "button \"Back\""')" "Back can go somewhere: along the trail"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "two — Navigate"')" "Back: the page that led there ($(nav_title))"
    check "$(yes_if 'turns_on "button \"Forward\""')" "Forward can go to the page stepped back from"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "three — Navigate"')" "Forward: there again ($(nav_title))"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "two — Navigate"')" "Back again ($(nav_title))"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "one — Navigate"')" "and Back to the trail's first page ($(nav_title))"
    sleep 0.5
    # The trail's first page: Back leads to the start page it was resumed from.
    press 'button "Back"'
    check "$(yes_if 'has "Privacy Report"')" "Back from its first page: the start page"
    # A page in the trail's card is a link: the trail resumed there.
    check "$(yes_if 'has "button \"Go to two in one\""')" "the trail's pages are links in its card"
    press 'button "Go to two in one"'
    check "$(yes_if 'titled "two — Navigate"')" "a page chosen in the card: the trail resumed there ($(nav_title))"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "one — Navigate"')" "Back from it: the page before it in the trail ($(nav_title))"
    # Gone on from a trail's page by its link: the view's own history again.
    sleep 1; click_page
    check "$(yes_if 'titled "two — Navigate"')" "the first page's link followed ($(nav_title))"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "one — Navigate"')" "Back: in the view's own history ($(nav_title))"
    close_nav
    kill $srv 2>/dev/null
}
