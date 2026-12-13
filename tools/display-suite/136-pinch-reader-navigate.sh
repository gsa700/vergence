# Gestures milestone 1, step 5: a trackpad's pinch, played with vctl
# gesture, zooms Reader's pages (freely, about the pinch's center) and
# Navigate's page (by Ctrl+plus's steps, kept for its site).
# Pictures: reader-pinched.png, navigate-pinched.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    state=$HEADLESS_HOME/.local/state/vergence
    rm -f "$state/reader-places" "$state/reader-session" "$state/navigate-tabs" "$state/navigate-zoom"

    # Reader.
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-reader $ROOT/docs/Vergence-Whitepaper.pdf" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-reader"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    line=$(vctl windows | grep '"vergence-reader"' | head -1)
    set -- $(echo "$line" | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    zoom() { vctl find "* > drawing:Pages" | grep -oE '[0-9]+%' | head -1 | tr -d %; }
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.3
    before=$(zoom)
    r=$(vctl gesture pinch 2 6); sleep 1
    after=$(zoom)
    check "$(yes_if "[ -n '$before' ] && [ \$(( after * 10 )) -ge \$(( before * 19 )) ] && [ \$(( after * 10 )) -le \$(( before * 21 )) ]")" \
        "Reader: pinched out to twice the spread, the pages are twice as large ($before% to $after%; $r)"
    shot MEM-1 reader-pinched >/dev/null
    vctl gesture pinch 0.5 6 >/dev/null; sleep 1
    back=$(zoom)
    check "$(yes_if "[ -n '$back' ] && [ \$(( back - before )) -le 1 ] && [ \$(( before - back )) -le 1 ]")" \
        "pinched in as far: back to as they were ($back%, were $before%)"
    pid=$(echo "$line" | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
    sleep 0.5

    # Navigate (WebKit needed).
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip Navigate: WebKit is not installed (the wpewebkit package)"
        return
    fi
    site=$OUT/site
    mkdir -p "$site"
    printf '<!doctype html><title>Pinch</title><body><h1>Pinch me</h1></body>\n' > "$site/pinch.html"
    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v '"Navigate Settings"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 150 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    kept() { sed -n 's/^file: //p' "$state/navigate-zoom" 2>/dev/null; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser file://$site/pinch.html" >/dev/null
    check "$(yes_if 'titled "Pinch — Navigate"')" "Navigate shows the page ($(nav_title))"
    sleep 0.8
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.3
    vctl gesture pinch 1.1 3 >/dev/null; sleep 0.8
    check "$(yes_if "[ -z '$(kept)' ]")" "Navigate: a slight pinch leaves the page as it was ($(kept))"
    vctl gesture pinch 1.5 6 >/dev/null; sleep 0.8
    z=$(kept)
    check "$(yes_if "[ -n '$z' ] && awk 'BEGIN { exit !($z > 1.05) }'")" "pinched out: the page zoomed by steps, kept for its site ($z)"
    shot MEM-1 navigate-pinched >/dev/null
    vctl gesture pinch 0.4 8 >/dev/null; sleep 0.8
    z2=$(kept)
    check "$(yes_if "[ -n '$z2' ] && awk 'BEGIN { exit !($z2 < 0.95) }'")" "pinched in: smaller than its own size ($z2)"
    pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
