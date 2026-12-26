# Navigate: a step along a resumed trail whose page never comes. Back at a
# resumed page loads the trail's page before it; stopped with Escape, turned
# into a download, or refused for its certificate, that load ends with the
# page left still there. Back and Forward then work as before it. A step
# between two places of one page loads nothing at all, and ends as the
# address changes. A certificate accepted, the step goes on as it would have.
# Skipped where WebKit, openssl or python3 is missing.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v openssl >/dev/null && command -v python3 >/dev/null || { echo "  skip openssl or python3 missing"; return; }
    home=$HEADLESS_HOME
    marks=$home/.local/share/vergence/web/bookmarks
    state=$home/.local/state/vergence
    mkdir -p "$(dirname "$marks")" "$state"
    rm -f "$state/navigate-tabs" "$state/navigate-prefs" "$OUT/port" "$OUT/asked" "$OUT/how"
    rm -f "$home/.local/share/vergence/web/trails" "$home/.local/share/vergence/web/certificates"
    openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=suite-own-cert" \
        -keyout "$OUT/key.pem" -out "$OUT/cert.pem" >/dev/null 2>&1
    # Three pages, each one link the size of the page to the next; how the
    # second comes is said by a file. And one page with two places in it.
    cat >"$OUT/serve.py" <<'EOF'
import http.server, os, ssl, sys, threading, time
out = sys.argv[1]
names = ['one', 'two', 'three']
def how():
    try:
        return open(out + '/how').read().strip()
    except OSError:
        return ''
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        name = self.path.strip('/')
        if self.server is tls:
            return self.page('<!doctype html><title>accepted</title><p>two, moved')
        if name == 'places':
            return self.page('<!doctype html><title>top</title><body style="margin:0">'
                '<a href="#part" style="display:block;height:100vh">on</a><p id="part">the part'
                '<script>function t(){document.title=location.hash?"part":"top"}t();onhashchange=t</script>')
        if name not in names:
            return self.send_error(404)
        way = how() if name == 'two' else ''
        if name == 'two':
            open(out + '/asked', 'a').write('asked\n')
        if way == 'slow':
            time.sleep(15)
        if way == 'refused':
            self.send_response(302)
            self.send_header('Location', 'https://127.0.0.1:%d/' % tls.server_address[1])
            self.send_header('Content-Length', '0')
            self.end_headers()
            return
        i = names.index(name)
        link = '<a href="/%s" style="display:block;height:100vh">on</a>' % names[i + 1] if i + 1 < len(names) else 'the end'
        self.page('<!doctype html><title>%s</title><body style="margin:0">%s' % (name, link), way == 'download')
    def page(self, text, attached=False):
        body = text.encode()
        try:
            self.send_response(200)
            self.send_header('Content-Type', 'text/html')
            self.send_header('Cache-Control', 'no-store')
            if attached:
                self.send_header('Content-Disposition', 'attachment; filename="vg-two.html"')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        except OSError:
            pass
    def log_message(self, *a):
        pass
class Quiet(http.server.ThreadingHTTPServer):
    def handle_error(self, *a):
        pass
tls = Quiet(('127.0.0.1', 0), H)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
c.load_cert_chain(out + '/cert.pem', out + '/key.pem')
tls.socket = c.wrap_socket(tls.socket, server_side=True)
threading.Thread(target=tls.serve_forever, daemon=True).start()
s = Quiet(('127.0.0.1', 0), H)
open(out + '/port.new', 'w').write(str(s.server_address[1]))
os.rename(out + '/port.new', out + '/port')
s.serve_forever()
EOF
    python3 -I "$OUT/serve.py" "$OUT" >"$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    site=http://127.0.0.1:$(cat "$OUT/port")
    printf 'vergence-bookmarks 1\nlast 4\nmark 3 1 0 %s/one Page one\nmark 4 1 1 %s/places Places\n' "$site" "$site" >"$marks"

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
    asked() { grep -c asked "$OUT/asked" 2>/dev/null; }
    asked_more() { i=0; while [ "$(asked)" = "$1" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(asked)" != "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    dl=$home/Downloads
    rm -f "$dl"/vg-two*
    start() { vctl spawn "env VERGENCE_WEB_LINGER=1 VERGENCE_WEB_DOWNLOADS=$OUT/downloads-list $TARGET/vergence-browser" >/dev/null; }
    start
    has 'button "bookmark Page one"'
    press 'button "bookmark Page one"'
    titled "one — Navigate"; sleep 1; click_page
    titled "two — Navigate"; sleep 1; click_page
    check "$(yes_if 'titled "three — Navigate"')" "a trail of three pages ($(nav_title))"
    sleep 1; close_nav
    rm -f "$state/navigate-tabs"
    start
    has 'button "Resume one"'
    press 'button "Resume one"'
    check "$(yes_if 'titled "three — Navigate"')" "resumed where it was left ($(nav_title))"
    sleep 1

    # Stopped while it is still coming.
    echo slow >"$OUT/how"; n=$(asked)
    press 'button "Back"'
    check "$(yes_if 'asked_more "$n"')" "Back: the page before is asked for"
    sleep 0.3
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null; sleep 1
    : >"$OUT/how"
    check "$(yes_if 'titled "three — Navigate"')" "stopped with Escape: the page left is there ($(nav_title))"
    press 'button "Back"'
    check "$(yes_if 'titled "two — Navigate"')" "Back again: the page before ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "three — Navigate"')" "and Forward ($(nav_title))"
    sleep 0.5

    # Turned into a download.
    echo download >"$OUT/how"
    press 'button "Back"'
    check "$(yes_if 'wait_for 8 test -s "$dl/vg-two.html"')" "Back to a page that comes as a download: saved"
    : >"$OUT/how"; sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "two — Navigate"')" "Back again: the page before ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "three — Navigate"')" "and Forward ($(nav_title))"
    sleep 0.5

    # Refused for its certificate.
    echo refused >"$OUT/how"
    press 'button "Back"'
    check "$(yes_if 'has "certificate isn.t trusted"')" "Back to a page refused for its certificate: the warning"
    : >"$OUT/how"
    press 'button "Go Back"'
    check "$(yes_if 'gone "certificate isn.t trusted" && sleep 1 && titled "three — Navigate"')" "Go Back: the page left ($(nav_title))"
    press 'button "Back"'
    check "$(yes_if 'titled "two — Navigate"')" "Back again: the page before ($(nav_title))"
    shot MEM-1 stepped >/dev/null
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "three — Navigate"')" "and Forward ($(nav_title))"
    sleep 0.5
    echo refused >"$OUT/how"
    press 'button "Back"'
    has 'button "Advanced'; press 'button "Advanced'
    has 'button "Accept'; press 'button "Accept'
    check "$(yes_if 'titled "accepted — Navigate"')" "refused again and accepted: the page before, where it moved to ($(nav_title))"
    sleep 1
    press 'button "Back"'
    check "$(yes_if 'titled "one — Navigate"')" "Back from it: the page before that ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "accepted — Navigate"')" "Forward: the page accepted ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "three — Navigate"')" "and the last page ($(nav_title))"
    : >"$OUT/how"
    close_nav

    # Two places of one page.
    rm -f "$state/navigate-tabs" "$home/.local/share/vergence/web/trails"
    start
    has 'button "bookmark Places"'
    press 'button "bookmark Places"'
    titled "top — Navigate"; sleep 1; click_page
    check "$(yes_if 'titled "part — Navigate"')" "a trail of two places in one page ($(nav_title))"
    sleep 1; close_nav
    rm -f "$state/navigate-tabs"
    start
    has 'button "Resume '
    press 'button "Resume '
    check "$(yes_if 'titled "part — Navigate"')" "resumed at the second ($(nav_title))"
    sleep 1
    press 'button "Back"'
    check "$(yes_if 'titled "top — Navigate"')" "Back: the first ($(nav_title))"
    sleep 0.5
    press 'button "Forward"'
    check "$(yes_if 'titled "part — Navigate"')" "Forward: the second again ($(nav_title))"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "top — Navigate"')" "and Back once more ($(nav_title))"
    close_nav
    kill $srv 2>/dev/null
}
