# Navigate takes what is opened from elsewhere into its own window: started
# with no addresses, then started again with a file (as FileView and the
# desktop open one), the second start hands the file over and ends, and the
# file opens as a new tab in front in the first window; still one window.
# New Window (--new-window) keeps to itself: a second window. Skipped where
# WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    web=$ROOT/tools/display-suite/web
    navs() { vctl windows | grep -c '"vergence-browser"'; }
    nav_title() { vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    rm -f "$HOME/.cache/vergence-headless/home/.local/state/vergence/navigate-tabs"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser file://$web/page.html" >/dev/null
    check "$(yes_if 'titled "web suite — Navigate"')" "the first Navigate, its page in front ($(nav_title))"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $web/asks.html" >/dev/null
    check "$(yes_if 'titled "asks — Navigate"')" "a second start's file opens in the first window, in front ($(nav_title))"
    sleep 1
    check "$(yes_if '[ "$(navs)" = 1 ]')" "still one Navigate window ($(navs))"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser --new-window file://$web/page.html" >/dev/null
    i=0; while [ "$(navs)" -lt 2 ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(navs)" = 2 ]')" "New Window keeps to itself: a second window ($(navs))"
}
