# Navigate: the web service ends with a window open (a crash of WebKit's own
# takes every page with it). The window starts it again by itself: the tab in
# front comes back with its history, the one in back when it is looked at. A
# service that ends again soon after is not started over and over: the window
# says so, and Reload, or an address, starts it. One that ends before the page
# is back takes nothing of its history, and of two windows both come back.
# Skipped where WebKit or python3 is missing.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs" "$OUT/port"
    site=$OUT/site
    mkdir -p "$site"
    printf '<!doctype html><title>One</title><a href=two.html style="position:fixed;inset:0">on</a>\n' >"$site/one.html"
    for n in Two Plain Typed; do
        printf '<!doctype html><title>%s</title><p>%s</p>\n' $n $n >"$site/$(echo $n | tr TP tp).html"
    done
    printf '<!doctype html><title>Before</title><a href=slow.html style="position:fixed;inset:0">on</a>\n' >"$site/before.html"
    printf '<!doctype html><title>Slow</title><p>slow</p>\n' >"$site/slow.html"
    # Never from WebKit's cache: a page loaded again is asked for again. The
    # slow page is slow the second time it is asked for.
    python3 -I -c "
import functools, http.server, time
asked = []
class H(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/slow.html':
            asked.append(1)
            self.log_message('asked for the slow page')
            if len(asked) == 2:
                time.sleep(6)
        super().do_GET()
    def end_headers(self):
        self.send_header('Cache-Control', 'no-store')
        super().end_headers()
h = functools.partial(H, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" >"$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    base=http://127.0.0.1:$(cat "$OUT/port")
    loads() { grep -c "GET /$1 " "$OUT/http.log"; }
    loaded() { i=0; while [ "$(loads "$1")" -lt "$2" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(loads "$1")" = "$2" ]; }
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    key() { vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.2; vctl key "$1" >/dev/null; }
    said() { i=0; while ! vctl tree | grep -qF "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; vctl tree | grep -qF "$1"; }
    # This session's own web service, ended as a crash ends it.
    service() { spgrep -f "$TARGET/vergence-web\$" | head -1; }
    ended() {
        was=$(service)
        [ -n "$was" ] && kill -9 "$was"
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/one.html $base/plain.html" >/dev/null
    check "$(yes_if 'titled "Plain — Navigate"')" "two tabs ($(nav_title))"
    key ctrl+Tab
    titled "One — Navigate"
    sleep 1
    vctl pointer 960 600 >/dev/null; vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "Two — Navigate"')" "the first went on to its second page ($(nav_title))"
    sleep 1

    ended
    check "$(yes_if 'loaded two.html 2')" "the service ended: the page in front is loaded again by itself ($(loads two.html) loads)"
    check "$(yes_if '[ -n "$(service)" ] && [ "$(service)" != "$was" ]')" "by a service started again"
    check "$(yes_if 'titled "Two — Navigate"')" "its title there ($(nav_title))"
    check "$(yes_if '! vctl tree | grep -qF "stopped working"')" "nothing to say of it"
    check "$(yes_if '[ "$(loads plain.html)" = 1 ]')" "the tab in back waits to be looked at"
    sleep 1
    shot MEM-1 back-again >/dev/null
    key alt+Left
    check "$(yes_if 'titled "One — Navigate"')" "Back goes where it went before ($(nav_title))"
    key ctrl+Tab
    check "$(yes_if 'titled "Plain — Navigate" && loaded plain.html 2')" "the tab in back loaded when looked at ($(nav_title), $(loads plain.html) loads)"
    sleep 1

    ended
    check "$(yes_if 'said "The web service stopped working"')" "ended again soon after: the window says so"
    sleep 3
    shot MEM-1 says-so >/dev/null
    check "$(yes_if '[ "$(loads plain.html)" = 2 ] && [ -z "$(service)" ]')" "and nothing is started over ($(loads plain.html) loads)"
    check "$(yes_if 'titled "Plain — Navigate"')" "its title kept ($(nav_title))"
    key ctrl+r
    check "$(yes_if 'loaded plain.html 3')" "Reload opens it again ($(loads plain.html) loads)"
    check "$(yes_if '! vctl tree | grep -qF "stopped working"')" "and the note goes"
    sleep 1

    ended
    said "The web service stopped working"
    key ctrl+l
    sleep 0.3
    n=$(vctl tree | sed -n '/vergence-browser/,$p' | grep -F 'field "Address"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$(nav_line | cut -d' ' -f1)" "$n" set "$base/typed.html" >/dev/null
    sleep 0.2
    vctl key Return >/dev/null
    check "$(yes_if 'titled "Typed — Navigate"')" "ended once more: an address typed opens ($(nav_title))"
    check "$(yes_if '! vctl tree | grep -qF "stopped working"')" "with no note left"

    # Ended again before the page it brings back has come: Reload has its history.
    fresh() {
        spstop -f "$TARGET/vergence-browser"
        spstop -f "$TARGET/vergence-web\$"
        rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"*
    }
    asked() { i=0; while [ "$(grep -c 'asked for the slow page' "$OUT/http.log")" -lt "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ $i -lt 100 ]; }
    fresh
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/before.html" >/dev/null
    titled "Before — Navigate"
    sleep 1
    vctl pointer 960 600 >/dev/null; vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "Slow — Navigate"')" "a page with one before it ($(nav_title))"
    sleep 1
    ended
    asked 2
    ended
    check "$(yes_if 'said "The web service stopped working"')" "ended while the page was coming back"
    key ctrl+r
    asked 3
    sleep 1
    key alt+Left
    check "$(yes_if 'titled "Before — Navigate"')" "after Reload, Back still goes to the page before ($(nav_title))"

    # Two windows on the one service, each reaching for the next at once.
    for n in 1 2 3 4; do
        fresh
        for w in a b; do
            vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser --new-window $base/plain.html?$w$n" >/dev/null
            loaded "plain.html?$w$n" 1
        done
        sleep 1
        ended
        back=0
        for w in a b; do loaded "plain.html?$w$n" 2 && back=$((back + 1)); done
        check "$(yes_if '[ $back = 2 ] && ! vctl tree | grep -qE "stopped working|could not be started"')" "two windows, time $n: both come back ($back did)"
    done
    kill $srv 2>/dev/null
}
