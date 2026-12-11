# A bar with more tabs than fit: the tabs stop shrinking where their titles
# can still be read, the row scrolls (‹ ›) with the front tab kept in it, and
# a list (▾) names every tab, as many as the screen holds, paging to the
# rest. Shots of each, for the eye. Navigate's forty tabs; skipped where
# WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    site=$OUT/site; mkdir -p "$site"
    printf '<!doctype html><title>B</title><p>b</p><script>document.title = "Page " + location.search.slice(1);</script>\n' > "$site/b.html"
    urls=""; n=1; while [ $n -le 40 ]; do urls="$urls file://$site/b.html?$n"; n=$((n + 1)); done
    rm -f "$HOME/.cache/vergence-headless/home/.local/state/vergence/navigate-tabs"

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $urls" >/dev/null
    check "$(yes_if 'titled "Page 40 — Navigate"')" "forty tabs, the last in front ($(nav_title))"
    sleep 1
    shot MEM-1 front-last >/dev/null; sleep 2
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key ctrl+Tab >/dev/null
    check "$(yes_if 'titled "Page 1 — Navigate"')" "Ctrl+Tab round the end: the first ($(nav_title))"
    sleep 1
    shot MEM-1 front-first >/dev/null; sleep 2
    # The window where the headless session places it: the list button near
    # its right end, in the bar above its content; the list's rows below.
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    gx=$1 gy=$2
    # One window button of bare bar after the row (vergence-bar's grab
    # space, 32 points at Standard) moves the list button that much in.
    grab=32
    click $((gx + 985 - grab)) $((gy - 17))
    sleep 0.8
    shot MEM-1 list >/dev/null; sleep 2
    # Its second row: Page 2.
    click $((gx + 1040 - grab)) $((gy + 26 + 28))
    check "$(yes_if 'titled "Page 2 — Navigate"')" "a tab chosen from the list comes to the front ($(nav_title))"
}
