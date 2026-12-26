# Navigate: Go Back on a certificate's warning. The refused page never came,
# so the page its link was on is still there behind the warning: Go Back
# shows it, as it was left, and Back goes on from it. The same for an address
# typed, and for the toolbar's Back and its key. Refused from the start page,
# the start page, also with a page kept behind it for Forward. Skipped where
# WebKit, openssl or python3 is missing.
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
    rm -f "$state/navigate-tabs" "$state/navigate-prefs" "$OUT/port" "$OUT/loads"
    rm -f "$home/.local/share/vergence/web/trails" "$home/.local/share/vergence/web/certificates"
    openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=suite-own-cert" \
        -keyout "$OUT/key.pem" -out "$OUT/cert.pem" >/dev/null 2>&1
    cat >"$OUT/serve.py" <<'EOF'
import http.server, os, ssl, sys, threading
out = sys.argv[1]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        name = self.path.strip('/')
        to = {'first': '/second', 'second': 'https://127.0.0.1:%d/' % tls.server_address[1]}.get(name)
        if to is None:
            return self.send_error(404)
        open(out + '/loads', 'a').write(name + '\n')
        body = ('<!doctype html><title>%s</title><body style="margin:0">'
                '<a href="%s" style="display:block;height:100vh">on</a>' % (name, to)).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)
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
open(out + '/port.new', 'w').write('%d %d' % (s.server_address[1], tls.server_address[1]))
os.rename(out + '/port.new', out + '/port')
s.serve_forever()
EOF
    python3 -I "$OUT/serve.py" "$OUT" >"$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    read -r plain own <"$OUT/port"
    site=http://127.0.0.1:$plain
    bad=https://127.0.0.1:$own/
    printf 'vergence-bookmarks 1\nlast 4\nmark 3 1 0 %s/first First\nmark 4 1 1 %s Own\n' "$site" "$bad" >"$marks"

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
    loads() { grep -cx "$1" "$OUT/loads"; }
    warned() { has "certificate isn.t trusted"; }
    unwarned() { gone "certificate isn.t trusted"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=1 VERGENCE_WEB_DEBUG=1 $TARGET/vergence-browser" >/dev/null
    has 'button "bookmark First"'
    press 'button "bookmark First"'
    titled "first — Navigate"; sleep 1; click_page
    check "$(yes_if 'titled "second — Navigate"')" "a second page, by the first one's link ($(nav_title))"
    sleep 1; click_page
    check "$(yes_if warned)" "its link to a site with a certificate of its own: the warning"
    press 'button "Go Back"'
    check "$(yes_if 'unwarned && sleep 1 && titled "second — Navigate"')" "Go Back: the page the link was on ($(nav_title))"
    check "$(yes_if '[ "$(loads second)" = 1 ]')" "as it was left, not loaded again ($(loads second) loads)"
    shot MEM-1 back-at-second >/dev/null

    # The toolbar's Back, and its key, are the same.
    click_page
    check "$(yes_if warned)" "the link again: the warning"
    press 'button "Back"'
    check "$(yes_if 'unwarned && sleep 1 && titled "second — Navigate"')" "the toolbar's Back: the page the link was on ($(nav_title))"
    click_page
    check "$(yes_if warned)" "and again"
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key alt+Left >/dev/null
    check "$(yes_if 'unwarned && sleep 1 && titled "second — Navigate"')" "Alt+Left: the page the link was on ($(nav_title))"

    # An address typed over the same page.
    vctl act "$(w)" "$(node 'field "Address"')" set "$bad" >/dev/null
    vctl act "$(w)" "$(node 'field "Address"')" press >/dev/null
    check "$(yes_if warned)" "the site's address typed: the warning"
    press 'button "Go Back"'
    check "$(yes_if 'unwarned && sleep 1 && titled "second — Navigate"')" "Go Back: the page it was typed over ($(nav_title))"
    check "$(yes_if '[ "$(loads second)" = 1 ]')" "still as it was left ($(loads second) loads)"
    press 'button "Back"'
    check "$(yes_if 'titled "first — Navigate"')" "Back from it: the first page ($(nav_title))"
    sleep 0.5

    # From the start page gone back to, that page kept behind it.
    for how in "Go Back" "Back"; do
        press 'button "Back"'
        check "$(yes_if 'has "button \"bookmark Own\""')" "Back from the first page: the start page"
        press 'button "bookmark Own"'
        check "$(yes_if warned)" "the site's bookmark: the warning"
        press "button \"$how\""
        check "$(yes_if 'unwarned && sleep 1 && has "button \"bookmark Own\""')" "$how: the start page again"
        press 'button "Forward"'
        check "$(yes_if 'titled "first — Navigate" && gone "bookmark Own"')" "Forward: the page kept behind it ($(nav_title))"
        sleep 0.5
    done

    # From the start page, in a tab with no page yet.
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'has "button \"bookmark Own\""')" "a new tab: the start page"
    press 'button "bookmark Own"'
    check "$(yes_if warned)" "the site's bookmark: the warning"
    press 'button "Go Back"'
    check "$(yes_if 'unwarned && has "button \"bookmark Own\""')" "Go Back: the start page"
    kill $srv 2>/dev/null
}
