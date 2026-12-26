# Navigate: a step along a resumed trail whose load never starts, or is not
# taken for the step's. A page asks whether to leave it and is told no; the
# page before is a file, which no page from the web may open; a page's script
# keeps it busy past the time a load is waited for; the page is reloaded
# instead; the place stepped to is renamed by the page; the page before cannot
# load, its server or its file gone. Back and Forward go on working after each. Skipped where WebKit or python3 is missing.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HEADLESS_HOME
    state=$home/.local/state/vergence
    mkdir -p "$state"
    rm -f "$state/navigate-tabs" "$OUT/port" "$OUT/hits" "$OUT/how"
    cat >"$OUT/serve.py" <<'EOF'
import http.server, os, sys, time
out = sys.argv[1]
def slow():
    try:
        return open(out + '/how').read().strip() == 'slow'
    except OSError:
        return False
def link(to):
    return '<a href="%s" style="display:block;height:100vh">on</a>' % to
pages = {
    'ask1': link('/ask2'),
    'ask2': '<p style="height:90vh">text</p><script>addEventListener("beforeunload",e=>{e.preventDefault();e.returnValue="x"})</script>',
    'web': 'the end',
    'dead1': link('/dead2'),
    'dead2': link('/dead3'),
    'dead3': 'the end',
    'busy1': link('/busy2'),
    'busy2': '<p style="height:90vh">text</p><script>addEventListener("mousedown",()=>{const e=Date.now()+13000;while(Date.now()<e);})</script>',
    'again1': link('/again2'),
    'again2': 'the end',
    'places': '<a id=l href="#part" style="display:block;height:100vh">on</a><p id="part">the part<p id="two">two<script>'
        'let was="";function t(){const h=location.hash;document.title=h?h.slice(1):"top";'
        'if(h=="#part"&&was=="#two")history.replaceState(null,"","#/part");if(h=="#part")l.href="#two";was=h}'
        't();onpopstate=t;addEventListener("scroll",()=>scrollTo(0,0))</script>',
}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        name = self.path.strip('/')
        if name not in pages:
            return self.send_error(404)
        open(out + '/hits', 'a').write(name + '\n')
        if name in ('busy1', 'again1') and slow():
            time.sleep(15)
        if name == 'dead2' and slow():
            self.close_connection = True
            return
        body = ('<!doctype html><title>%s</title><body style="margin:0">%s' % (name, pages[name])).encode()
        try:
            self.send_response(200)
            self.send_header('Content-Type', 'text/html')
            self.send_header('Cache-Control', 'no-store')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        except OSError:
            pass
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
    site=http://127.0.0.1:$(cat "$OUT/port")
    printf '<!doctype html><title>file</title><body style="margin:0"><a href="%s/web" style="display:block;height:100vh">on</a>' "$site" >"$OUT/file.html"

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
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
        # The service gone too (its linger): it writes the trails as it ends.
        i=0; while spgrep -x vergence-web >/dev/null && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    }
    hits() { grep -cx "$1" "$OUT/hits"; }
    more() { i=0; while [ "$(hits "$1")" = "$2" ] && [ $i -lt $(($3 * 10)) ]; do sleep 0.1; i=$((i + 1)); done; [ "$(hits "$1")" != "$2" ]; }
    # The page's question whether to leave: its window, and a button of it.
    asking() { vctl windows | grep '"vergence-browser"' | grep 'kind=Dialog' | cut -d' ' -f1 | head -1; }
    asks() { [ -n "$(asking)" ]; }
    settled() { i=0; while asks && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! asks; }
    answer() { k=$(asking); vctl act "$k" "$(vctl tree "$k" | grep -F "button \"$1\"" | grep -oE '#[0-9]+' | head -1 | tr -d '#')" press >/dev/null; }
    # A trail of `$1`, titled `$2`, and what its link leads to (then on once
    # more, with four), closed, and resumed at its last page.
    resumed() {
        rm -f "$state/navigate-tabs" "$home/.local/share/vergence/web/trails"
        vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser $1" >/dev/null
        titled "$2 — Navigate"; sleep 1; click_page
        titled "$3 — Navigate"; sleep 1
        [ -n "${4:-}" ] && { click_page; titled "$4 — Navigate"; sleep 1; }
        close_nav
        rm -f "$state/navigate-tabs"
        last=${4:-$3}
        vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser" >/dev/null
        has 'button "Resume '
        press 'button "Resume '
        check "$(yes_if 'titled "$last — Navigate"')" "$2: resumed at its last page ($(nav_title))"
        sleep 1
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }

    # Told to stay.
    resumed "$site/ask1" ask1 ask2
    click_page; sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'wait_for 5 asks')" "Back: the page asks whether to leave"
    answer Cancel
    check "$(yes_if settled)" "answered no"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'wait_for 5 asks')" "told to stay, and Back again: asked again"
    answer Leave
    check "$(yes_if 'titled "ask1 — Navigate"')" "and left: the page before ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "ask2 — Navigate"')" "and Forward ($(nav_title))"
    close_nav

    # From the web to a file.
    resumed "file://$OUT/file.html" file web
    press 'button "Back"'
    check "$(yes_if 'titled "file — Navigate"')" "Back to a file ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "web — Navigate"')" "and Forward ($(nav_title))"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "file — Navigate"')" "and Back once more ($(nav_title))"
    sleep 0.5; n=$(hits web)
    press 'button "Back"'; sleep 2
    check "$(yes_if '[ "$(hits web)" = "$n" ]')" "nothing of the trail before it: Back leads to no later page ($(nav_title))"
    close_nav

    # Busy as it is left, and the page before then slow to come.
    resumed "$site/busy1" busy1 busy2
    echo slow >"$OUT/how"; n=$(hits busy1)
    click_page; sleep 0.3
    press 'button "Back"'
    check "$(yes_if 'more busy1 "$n" 20')" "Back at a busy page: the page before is asked for in the end"
    sleep 0.5
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null; sleep 1
    : >"$OUT/how"
    press 'button "Back"'
    check "$(yes_if 'titled "busy1 — Navigate"')" "stopped with Escape, and Back again: the page before ($(nav_title))"
    close_nav

    # Reloaded instead.
    resumed "$site/again1" again1 again2
    echo slow >"$OUT/how"; n=$(hits again1)
    press 'button "Back"'
    more again1 "$n" 8
    n=$(hits again2)
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+r >/dev/null
    check "$(yes_if 'more again2 "$n" 8')" "reloaded while the page before is coming"
    : >"$OUT/how"; sleep 1; n=$(hits again2)
    press 'button "Forward"'; sleep 2
    check "$(yes_if '[ "$(hits again2)" = "$n" ]')" "nothing is ahead of the last page"
    press 'button "Back"'
    check "$(yes_if 'titled "again1 — Navigate"')" "and Back goes to the page before ($(nav_title))"
    close_nav

    # A place the page gives another name as it is reached.
    resumed "$site/places" top part two
    press 'button "Back"'
    check "$(yes_if 'titled "part — Navigate"')" "Back to a place its page renames ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "two — Navigate"')" "and Forward ($(nav_title))"
    sleep 0.5
    press 'button "Back"'
    titled "part — Navigate"; sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "top — Navigate"')" "and Back twice: the first place ($(nav_title))"
    close_nav

    # Its server drops the connection.
    resumed "$site/dead1" dead1 dead2 dead3
    echo slow >"$OUT/how"; n=$(hits dead2)
    press 'button "Back"'
    check "$(yes_if 'more dead2 "$n" 8')" "Back to a page whose server is gone: asked for"
    sleep 1; shot MEM-1 dead >/dev/null
    press 'button "Back"'
    check "$(yes_if 'titled "dead1 — Navigate"')" "Back from its error page: the page before it ($(nav_title))"
    : >"$OUT/how"; sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "dead2 — Navigate"')" "Forward, the server there again: its page ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "dead3 — Navigate"')" "and the last ($(nav_title))"
    close_nav

    # A file that is gone.
    printf '<!doctype html><title>file1</title><body style="margin:0"><a href="gone.html" style="display:block;height:100vh">on</a>' >"$OUT/file1.html"
    sed 's/<title>file</<title>gone</' "$OUT/file.html" >"$OUT/gone.html"
    resumed "file://$OUT/file1.html" file1 gone web
    mv "$OUT/gone.html" "$OUT/moved.html"
    press 'button "Back"'; sleep 2; shot MEM-1 gone >/dev/null
    press 'button "Back"'
    check "$(yes_if 'titled "file1 — Navigate"')" "Back twice over a file that is gone: the one before it ($(nav_title))"
    mv "$OUT/moved.html" "$OUT/gone.html"; sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "gone — Navigate"')" "Forward, the file there again ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "web — Navigate"')" "and the last ($(nav_title))"
    close_nav
    kill $srv 2>/dev/null
}
