# Navigate brings its tabs back: started with no addresses, it opens the tabs
# its session file kept (a logout or a crash left them), the one in front
# again in front; closed by the person, it forgets them. Skipped where WebKit
# is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    web=$ROOT/tools/display-suite/web
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    state=$HEADLESS_HOME/.local/state/vergence
    mkdir -p "$state"
    rm -rf "$state"/navigate-tabs*
    printf 'front 1\nfile://%s/page.html\nfile://%s/asks.html\n' "$web" "$web" > "$state/navigate-tabs"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'titled "asks — Navigate"')" "the kept tabs come back, the front one in front ($(nav_title))"
    # New Window: one new tab, not these again; and closed, it leaves what the
    # first window keeps as it is.
    navs() { vctl windows | grep -c '"vergence-browser"'; }
    kept() { grep -c '^file://' "$state/navigate-tabs" 2>/dev/null; }
    first=$(nav_line | cut -d' ' -f1)
    vctl focus "$first" >/dev/null; sleep 0.3
    vctl key ctrl+n >/dev/null
    i=0; while [ "$(navs)" -lt 2 ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
    # Each window writes its tabs within 5 seconds.
    i=0; while [ ! -e "$state/navigate-tabs-1" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(navs)" = 2 ] && [ -e "$state/navigate-tabs-1" ] && ! grep -q "^file://" "$state/navigate-tabs-1"')" "New Window has a new tab, not the first window's ($(navs) windows)"
    second=$(vctl windows | grep '"vergence-browser"' | grep -v 'asks — Navigate' | head -1 | cut -d' ' -f1)
    vctl focus "$second" >/dev/null; sleep 0.3
    vctl key ctrl+w >/dev/null
    i=0; while [ "$(navs)" -gt 1 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(navs)" = 1 ] && [ "$(kept)" = 2 ] && [ ! -e "$state/navigate-tabs-1" ]')" "closed, it leaves the first window's kept tabs alone ($(kept))"
    # Closed by the person (Ctrl+W on each tab): the file is gone.
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key ctrl+w >/dev/null; sleep 0.5
    check "$(yes_if 'titled "web suite — Navigate"')" "the other kept tab was there ($(nav_title))"
    vctl key ctrl+w >/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ ! -e "$state/navigate-tabs" ]')" "closed by the person, it forgets them"
}
