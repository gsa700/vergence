# Navigate brings its tabs back: started with no addresses, it opens the tabs
# its session file kept (a logout or a crash left them), the one in front
# again in front; closed by the person, it forgets them. Skipped where WebKit
# is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    web=$ROOT/tools/display-suite/web
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    state=$HOME/.cache/vergence-headless/home/.local/state/vergence
    mkdir -p "$state"
    printf 'front 1\nfile://%s/page.html\nfile://%s/asks.html\n' "$web" "$web" > "$state/navigate-tabs"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'titled "asks — Navigate"')" "the kept tabs come back, the front one in front ($(nav_title))"
    # Closed by the person (Ctrl+W on each tab): the file is gone.
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key ctrl+w >/dev/null; sleep 0.5
    check "$(yes_if 'titled "web suite — Navigate"')" "the other kept tab was there ($(nav_title))"
    vctl key ctrl+w >/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ ! -e "$state/navigate-tabs" ]')" "closed by the person, it forgets them"
}
