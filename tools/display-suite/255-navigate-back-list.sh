# Navigate: the pages under Back and Forward. A right click on Back, or
# holding it down, opens a menu of the pages that way, nearest first, then the
# start page the tab was opened from and Show All History; one chosen is
# gone to at once, and Forward has the ones passed. A plain click still goes
# one page. On a trail resumed the trail's pages are in it too, reached from
# further on as well. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HEADLESS_HOME
    marks=$home/.local/share/vergence/web/bookmarks
    state=$home/.local/state/vergence
    mkdir -p "$(dirname "$marks")" "$state"
    rm -f "$state/navigate-tabs" "$state/navigate-prefs" "$OUT/port"
    rm -f "$home/.local/share/vergence/web/trails"
    # Five pages, each one link the size of the page to the next.
    python3 -c "
import http.server
names = ['one', 'two', 'three', 'four', 'five']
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
    # The menu's lines as they are drawn, in order.
    lines() { tree | grep -oE 'menuitem "[^"]*"' | sed -E 's/menuitem "(.*)"/\1/' | paste -sd, -; }
    listed() { i=0; while [ "$(lines)" != "$1" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(lines)" = "$1" ]; }
    # The middle of a toolbar button: Back is the first, Forward beside it.
    at_button() {
        set -- "$1" $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2/')
        case "$1" in back) dx=25 ;; *) dx=57 ;; esac
        vctl pointer $(($2 + dx)) $(($3 + 20)) >/dev/null; sleep 0.3
    }
    right_click() { at_button "$1"; vctl press right >/dev/null; vctl release right >/dev/null; }
    hold() { at_button "$1"; vctl press left >/dev/null; sleep 0.8; }
    # The nth line chosen with the arrows and Enter.
    choose() { n=0; while [ $n -lt "$1" ]; do vctl key Down >/dev/null; sleep 0.1; n=$((n + 1)); done; vctl key Return >/dev/null; }

    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"bookmark Page one\""')" "a new window: the start page"
    press 'button "bookmark Page one"'
    titled "one — Navigate"
    for p in two three four five; do sleep 1; click_page; titled "$p — Navigate"; done
    check "$(yes_if 'titled "five — Navigate"')" "five pages, each by the last one's link ($(nav_title))"
    sleep 0.5
    vctl focus "$(w)" >/dev/null; sleep 0.3

    right_click back
    check "$(yes_if 'listed "four,three,two,one,Start Page,Show All History"')" "a right click on Back: the pages before, nearest first ($(lines))"
    shot MEM-1 back-menu >/dev/null; sleep 1
    choose 3
    check "$(yes_if 'titled "two — Navigate"')" "the third chosen: three back at once ($(nav_title))"
    sleep 0.5
    hold forward
    check "$(yes_if 'listed "three,four,five,Show All History"')" "Forward held down: the pages passed ($(lines))"
    vctl release left >/dev/null; sleep 0.5
    check "$(yes_if 'listed "three,four,five,Show All History" && titled "two — Navigate"')" "let go: the menu stays and nothing was pressed ($(nav_title))"
    shot MEM-1 forward-menu >/dev/null; sleep 1
    choose 2
    check "$(yes_if 'titled "four — Navigate"')" "the second chosen: two forward ($(nav_title))"
    sleep 0.5
    at_button back; vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "three — Navigate"')" "a plain click on Back: one page ($(nav_title))"
    sleep 1
    check "$(yes_if '[ -z "$(lines)" ]')" "and no menu"
    right_click back
    listed "two,one,Start Page,Show All History"
    choose 3
    check "$(yes_if 'has "Privacy Report"')" "Start Page: the start page"
    sleep 0.5
    right_click forward
    check "$(yes_if 'listed "three,four,five,Show All History"')" "Forward from it: the page left, then those after ($(lines))"
    choose 2
    check "$(yes_if 'titled "four — Navigate"')" "the second chosen, from the start page ($(nav_title))"
    sleep 0.5
    right_click back
    listed "three,two,one,Start Page,Show All History"
    choose 5
    check "$(yes_if 'wait_for 8 win_up "Bookmarks & History"')" "Show All History opens the history window"
    vctl windows | grep native >"$OUT/windows.txt"
    shot MEM-1 history >/dev/null; sleep 1

    # Opened again with nothing kept of the tab: the trail resumed at its
    # third page, and gone on from it.
    close_nav
    sleep 2.5
    rm -f "$state/navigate-tabs"; rm -rf "$state/navigate-tabs.states"
    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"Go to three in one\""')" "opened again: the trail on the start page"
    press 'button "Go to three in one"'
    check "$(yes_if 'titled "three — Navigate"')" "the trail resumed at its third page ($(nav_title))"
    sleep 1
    vctl focus "$(w)" >/dev/null; sleep 0.3
    right_click back
    check "$(yes_if 'listed "two,one,Start Page,Show All History"')" "Back: the trail's pages before it ($(lines))"
    vctl key Escape >/dev/null; sleep 0.3
    click_page
    titled "four — Navigate"; sleep 1
    right_click back
    check "$(yes_if 'listed "three,two,one,Start Page,Show All History"')" "gone on by its link: that page, then the trail's ($(lines))"
    choose 3
    check "$(yes_if 'titled "one — Navigate"')" "the trail's first page from further on ($(nav_title))"
    sleep 1
    right_click forward
    check "$(yes_if 'listed "two,three,four,Show All History"')" "Forward from it: the trail's pages passed, then the page gone on to ($(lines))"
    choose 3
    check "$(yes_if 'titled "four — Navigate"')" "the last of them chosen ($(nav_title))"
    sleep 0.5
    # Those between are still behind it.
    right_click back
    check "$(yes_if 'listed "three,two,one,Start Page,Show All History"')" "Back from it: every page passed ($(lines))"
    choose 3
    check "$(yes_if 'titled "one — Navigate"')" "the trail's first page again ($(nav_title))"
    sleep 1
    press 'button "Forward"'
    check "$(yes_if 'titled "two — Navigate"')" "and the Forward button: the page passed last ($(nav_title))"
    close_nav
    kill $srv 2>/dev/null
}
