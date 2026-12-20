# Navigate's commands with keys of their own: Reopen closed tab
# (Ctrl+Shift+T, and in a tab's menu) brings the tab closed last back with
# its Back and Forward; Page Source (Ctrl+U) and Save Page As (Ctrl+S) are
# commands, not only lines of the page's menu; Stop (Escape) ends a page
# that is still coming.
scenario() {
    site=$OUT/site; rm -rf "$site"; mkdir -p "$site"
    cat > "$site/serve.py" <<'EOF'
import sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
def page(title, link):
    return ('<!doctype html><html><head><title>%s</title></head><body style="margin:0">'
            '<a href="%s" style="display:block;width:600px;height:300px;font-size:60px">on</a></body></html>' % (title, link)).encode()
class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass
    def do_GET(self):
        if self.path.startswith('/slow'):
            # Its head at once, its body after a long while: a page still coming.
            self.send_response(200); self.send_header('Content-Type', 'text/html'); self.end_headers()
            self.wfile.write(b'<!doctype html><title>Slow Page</title>'); self.wfile.flush()
            try:
                time.sleep(20); self.wfile.write(b'<p>late</p>')
            except OSError:
                pass
            return
        if self.path.startswith('/c'):
            body = page('Page C', '/slow.html')
        else:
            body = page('Page B', '/a.html') if self.path.startswith('/b') else page('Page A', '/b.html')
        self.send_response(200); self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)
ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
EOF
    port=$(free_port)
    python3 -I "$site/serve.py" "$port" > "$OUT/site.log" 2>&1 &
    site_pid=$!
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $site_pid 2>/dev/null; return; }
    state=$HEADLESS_HOME/.local/state/vergence
    rm -rf "$state/navigate-tabs" "$state/navigate-tabs.states"
    nav() { vctl windows | grep '"vergence-browser"' | grep -v '"Navigate Settings"' | grep -v '"Save As"' | head -1 | cut -d' ' -f1; }
    titled() { vctl windows | grep '"vergence-browser"' | grep -q "\"$1 — Navigate\""; }
    tabs() { vctl bar "$(nav)" | grep -c '^tab '; }
    command() { vctl commands "$(nav)" | grep -F "\"$1\""; }
    pid_of() { vctl windows | grep "\"$1\"" | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    follow() {
        set -- $(app_geo vergence-browser)
        vctl pointer $(($1 + 200)) $(($2 + 48 + 150)) > /dev/null; sleep 0.3
        vctl press left > /dev/null; vctl release left > /dev/null
    }
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser http://127.0.0.1:$port/a.html" > /dev/null
    wait_for 15 win_up vergence-browser || { check 0 "Navigate"; kill $site_pid 2>/dev/null; return; }
    wait_for 15 titled "Page A"
    vctl focus "$(nav)" > /dev/null; sleep 0.4

    # The table: each with its keys, Reopen faint until a tab is closed.
    vctl commands "$(nav)" > "$OUT/commands.txt"
    check "$(yes_if "command 'Reopen closed tab' | grep -q 'Ctrl+Shift+T.* off'")" "Reopen closed tab has Ctrl+Shift+T, and is faint with nothing closed"
    check "$(yes_if "command 'Save Page As…' | grep -q 'Ctrl+S' && command 'Page Source' | grep -q 'Ctrl+U' && command 'Stop' | grep -q 'Escape'")" "Save Page As, Page Source and Stop are commands with their keys"
    check "$(yes_if "not grep -q '^FAULT' '$OUT/commands.txt'")" "no two commands share a key"

    # A tab with somewhere to go back to, closed and brought back.
    follow; wait_for 10 titled "Page B"
    # Its history is kept a moment after the page is there.
    sleep 3
    vctl key ctrl+t > /dev/null; sleep 0.8
    vctl key ctrl+shift+Tab > /dev/null; sleep 0.5
    wait_for 5 titled "Page B"
    vctl key ctrl+w > /dev/null; sleep 0.8
    check "$(yes_if "[ \"\$(tabs)\" = 1 ] && not titled 'Page B'")" "the tab is closed ($(tabs) left)"
    check "$(yes_if "[ -z \"\$(command 'Reopen closed tab' | grep ' off')\" ]")" "Reopen closed tab is alive now"
    # From a tab's menu: the program's own line, after the server's (the last).
    set -- $(vctl bar "$(nav)" | grep '^tab 0 ' | awk '{ printf "%d %d", $3 + $5 / 2, $4 + $6 / 2 }')
    vctl pointer "$1" "$2" > /dev/null; sleep 0.3
    vctl press right > /dev/null; vctl release right > /dev/null; sleep 0.8
    shot MEM-1 tab-menu > /dev/null
    vctl key End > /dev/null; sleep 0.2
    vctl key Return > /dev/null
    wait_for 10 titled "Page B"
    check "$(yes_if "[ \"\$(tabs)\" = 2 ] && titled 'Page B'")" "a tab's menu: Reopen Closed Tab brings it back, in front ($(tabs) tabs)"
    sleep 1
    vctl focus "$(nav)" > /dev/null; sleep 0.3
    vctl key alt+Left > /dev/null
    wait_for 10 titled "Page A"
    check "$(yes_if "titled 'Page A'")" "with its Back where it was"
    check "$(yes_if "command 'Reopen closed tab' | grep -q ' off'")" "nothing more to reopen: faint again"
    # And by its keys.
    sleep 3
    vctl key ctrl+w > /dev/null; sleep 0.8
    vctl key ctrl+shift+t > /dev/null
    wait_for 10 titled "Page A"
    check "$(yes_if "[ \"\$(tabs)\" = 2 ] && titled 'Page A'")" "Ctrl+Shift+T does the same ($(tabs) tabs)"

    # Page Source: in Edit.
    vctl key ctrl+u > /dev/null
    wait_for 10 win_up vergence-edit
    check "$(yes_if "win_up vergence-edit")" "Ctrl+U shows the page's source in Edit"
    pid=$(pid_of vergence-edit)
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    sleep 0.5
    vctl focus "$(nav)" > /dev/null; sleep 0.4

    # Save Page As: the Save dialog.
    vctl key ctrl+s > /dev/null
    wait_for 8 eval 'vctl windows | grep -q "\"Save As\""'
    check "$(yes_if "vctl windows | grep -q '\"Save As\"'")" "Ctrl+S opens Save As for the page"
    vctl key Escape > /dev/null; sleep 0.8
    vctl focus "$(nav)" > /dev/null; sleep 0.4

    # Stop: a page still coming is stopped by Escape. Its link followed in
    # the page, so the page has the keyboard, as it does when a person
    # clicks one.
    stop_shown() { vctl tree "$(nav)" | grep -q 'button "Stop"'; }
    reload_shown() { vctl tree "$(nav)" | grep -q 'button "Reload"'; }
    stop_alive() { [ -z "$(command Stop | grep ' off')" ]; }
    vctl spawn "$TARGET/vergence-browser http://127.0.0.1:$port/c.html" > /dev/null
    wait_for 10 titled "Page C"
    sleep 0.5
    follow
    wait_for 8 stop_shown
    wait_for 3 stop_alive
    check "$(yes_if "stop_shown && stop_alive")" "a page still coming: Stop is alive"
    vctl key Escape > /dev/null
    wait_for 5 reload_shown
    wait_for 3 not stop_alive
    check "$(yes_if "reload_shown && not stop_alive")" "Escape stops it"
    pid=$(pid_of vergence-browser)
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    kill $site_pid 2>/dev/null
}
