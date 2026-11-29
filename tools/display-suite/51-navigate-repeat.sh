# A key held in a page repeats at the session's rate, and stops when let
# go, as it does in every other window: the web service repeats it (the
# server sends a key once). A tap types once. Skipped where WebKit is not
# installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    page=$ROOT/tools/display-suite/web/repeat.html
    rm -f "$HOME/.cache/vergence-headless/home/.local/state/vergence/navigate-tabs"
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    len() { nav_title | sed -nE 's/^len=([0-9]+).*/\1/p'; }
    titled() { i=0; while [ "$(nav_title)" != "$1 — Navigate" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1 — Navigate" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $page" >/dev/null
    check "$(yes_if 'titled "len=0"')" "the page with its field ($(nav_title))"
    sleep 0.6
    # A click in the field: the page has the keyboard. The window's place
    # is under its bar; 38 points of it are glass, the field 20 more down.
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.2
    vctl pointer $((x + 200)) $((y + 76)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.4
    vctl type x >/dev/null
    check "$(yes_if 'titled "len=1"')" "a tap types once ($(nav_title))"

    # Held for two seconds: past the delay, many more (the session's 30 a
    # second after 500 ms would be about 45).
    vctl hold x >/dev/null
    sleep 2
    vctl let-go x >/dev/null
    sleep 0.3
    held=$(len)
    check "$(yes_if "[ ${held:-0} -ge 15 ]")" "held, the key repeats ($held typed)"
    sleep 0.8
    check "$(yes_if "[ \"\$(len)\" = '$held' ]")" "let go, it stops ($(len))"
    shot MEM-1 repeated >/dev/null
    vctl key ctrl+w >/dev/null
}
