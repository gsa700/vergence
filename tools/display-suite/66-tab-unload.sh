# Navigate lets go of pages only when they are over the machine's budget for
# them (navigate memory milestone 1): with memory to spare every tab stays
# loaded; over a budget (forced small here by VERGENCE_WEB_BUDGET_MB, each
# page counted at 115 MB) tabs in back go, those used longest ago first, a
# page holding text typed and not sent kept (the next in line goes instead),
# until the pages fit. A tab let go keeps its title and is loaded again when
# chosen. Tabs in back less than VERGENCE_TAB_UNLOAD_SECS (five minutes
# outside tests) are kept. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -f "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    printf '<!doctype html><title>Plain</title><p>a page</p>\n' > "$site/plain.html"
    # Text in a field the page did not put there: typed, not sent.
    printf '<!doctype html><title>Typed</title><input id="f" value=""><script>document.getElementById("f").value = "a draft";</script>\n' > "$site/typed.html"
    printf '<!doctype html><title>Front</title><p>front</p>\n' > "$site/front.html"
    printf '<!doctype html><title>Other</title><p>other</p>\n' > "$site/other.html"
    printf '<!doctype html><title>Spare</title><p>spare</p>\n' > "$site/spare.html"
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    base=http://127.0.0.1:$(cat "$OUT/port")
    loads() { grep -c "GET /$1 " "$OUT/http.log"; }

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    key() { vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.2; vctl key "$1" >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }

    # Over a budget of 300 MB: four pages are 460; two must go to be under
    # 90% of it, the typed one kept.
    vctl spawn "sh -c 'echo \$\$ > $OUT/nav.pid; exec env VERGENCE_TAB_UNLOAD_SECS=3 VERGENCE_WEB_BUDGET_MB=300 VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/plain.html $base/typed.html $base/other.html $base/front.html'" >/dev/null
    check "$(yes_if 'titled "Front — Navigate"')" "four tabs, the last in front ($(nav_title))"
    sleep 1
    check "$(yes_if '[ "$(loads plain.html)" = 1 ] && [ "$(loads typed.html)" = 1 ] && [ "$(loads other.html)" = 1 ]')" "each page loaded once"
    # Past the wait, and a few looks after it.
    sleep 8
    check "$(yes_if 'grep -q "plain.html" "$home/.local/state/vergence/navigate-tabs"')" "the tabs still kept with their addresses"
    key ctrl+Tab
    check "$(yes_if 'titled "Plain — Navigate"')" "chosen again ($(nav_title))"
    check "$(yes_if '[ "$(loads plain.html)" = 2 ]')" "let go, its page loaded again ($(loads plain.html) loads)"
    key ctrl+Tab
    check "$(yes_if 'titled "Typed — Navigate"')" "the page with typed text ($(nav_title))"
    check "$(yes_if '[ "$(loads typed.html)" = 1 ]')" "kept, not let go ($(loads typed.html) load)"
    key ctrl+Tab
    check "$(yes_if 'titled "Other — Navigate"')" "the next in line ($(nav_title))"
    check "$(yes_if '[ "$(loads other.html)" = 2 ]')" "let go in the typed one's place, loaded again ($(loads other.html) loads)"
    # Under the budget (the same web service, its 300 MB; two pages are
    # 230): a tab long in back is kept.
    kill "$(cat "$OUT/nav.pid")" 2>/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    rm -f "$home/.local/state/vergence/navigate-tabs"
    vctl spawn "env VERGENCE_TAB_UNLOAD_SECS=2 VERGENCE_WEB_BUDGET_MB=300 VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/spare.html $base/front.html" >/dev/null
    check "$(yes_if 'titled "Front — Navigate"')" "under the budget: two tabs ($(nav_title))"
    sleep 7
    key ctrl+Tab
    check "$(yes_if 'titled "Spare — Navigate"')" "the tab long in back chosen ($(nav_title))"
    sleep 1
    check "$(yes_if '[ "$(loads spare.html)" = 1 ]')" "still loaded: not let go under the budget ($(loads spare.html) load)"
    kill $srv 2>/dev/null
}
