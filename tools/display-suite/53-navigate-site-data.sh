# Protection milestone 1, step 6, in Navigate: a page that asks to show
# notifications is asked in a bar under the toolbar, and the answer is
# remembered for the site; the shield's panel says what is kept of the
# site's cookies and data, changes it, and lists the remembered answer; the
# settings window's Sites page lists both and takes them back. Skipped where
# WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.config/vergence/protection" "$home/.local/share/vergence/web" "$home/.local/state/vergence/navigate-tabs"
    settings=$home/.config/vergence/protection
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/cookies.html" "$site/"
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    url=http://127.0.0.1:$(cat "$OUT/port")/cookies.html

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1 — Navigate" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1 — Navigate" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    in_file() { i=0; while ! grep -q "$1" "$settings" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$settings" 2>/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $url" >/dev/null
    check "$(yes_if 'titled "cookie=no stored=no"')" "the page opens ($(nav_title))"
    w=$(nav_line | cut -d' ' -f1)
    vctl focus "$w" >/dev/null; sleep 0.3
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2 wd=$3 ht=$4

    # A click in the page asks to show notifications: a bar under the toolbar.
    vctl pointer $((x + wd / 2)) $((y + ht / 2)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'has "Allow notifications?"')" "the request asked in a bar, what is asked first"
    check "$(yes_if 'has "label \"127.0.0.1\""')" "and the site on its own"
    # Allow takes a press only after a moment (a click the page asked for
    # must not land on it): pressed at once, nothing; then it does.
    vctl act "$w" "$(node 'button "Allow"')" press >/dev/null
    sleep 0.1
    check "$(yes_if '! titled "notify:granted"')" "Allow does nothing the moment the bar appears"
    check "$(yes_if 'has "button \"Don.t Allow\""')" "with Don't Allow"
    sleep 0.8
    shot MEM-1 asking >/dev/null
    vctl act "$w" "$(node 'button "Allow"')" press >/dev/null
    check "$(yes_if 'titled "notify:granted"')" "Allow: the page is allowed ($(nav_title))"
    check "$(yes_if 'gone "wants to show notifications"')" "and the bar goes"
    check "$(yes_if 'in_file "^permission 127.0.0.1:[0-9]* notifications allow"')" "the answer remembered for the site"

    # The shield's panel: what is kept of the site's data, the answer listed.
    vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
    check "$(yes_if 'has "Cookies and site data"')" "the panel says what is kept of the site's data"
    check "$(yes_if 'has "Notifications: allowed"')" "and lists the remembered answer"
    vctl act "$w" "$(node '"Forget when its tabs close"')" press >/dev/null
    check "$(yes_if 'in_file "^data 127.0.0.1 forget"')" "Forget when its tabs close, chosen and kept"
    sleep 0.5
    shot MEM-1 panel >/dev/null
    vctl act "$w" "$(node '"Forget the notifications answer"')" press >/dev/null
    check "$(yes_if 'gone "Notifications: allowed"')" "the answer forgotten from the panel"
    check "$(yes_if '! grep -q "^permission " "$settings"')" "and from the settings"
    vctl key Escape >/dev/null

    # The settings window's Sites page.
    vctl key ctrl+, >/dev/null
    i=0; while ! vctl windows | grep -q '"Navigate Settings"' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    vctl act "$sw" "$(node 'page: Sites')" press >/dev/null
    check "$(yes_if 'has "Cookies and site data for a new site"')" "the Sites page: the setting for new sites"
    check "$(yes_if 'has "Remove the setting for 127.0.0.1"')" "and the site with its own setting"
    sleep 0.5
    shot MEM-1 sites >/dev/null
    vctl act "$sw" "$(node 'Remove the setting for 127.0.0.1')" press >/dev/null
    check "$(yes_if 'gone "Remove the setting for 127.0.0.1"')" "its setting removed from there"
    check "$(yes_if '! grep -q "^data 127.0.0.1" "$settings"')" "and from the settings"

    kill $srv 2>/dev/null
}
