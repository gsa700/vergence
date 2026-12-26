# Pages draw at the screen's own rate: on a 120 Hz screen a moving page draws
# well over the 62 frames a second WebKit's own timer gives. Once the page is
# still the service's frame ticks stop, so an open page that does nothing
# wakes nothing. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"
    nav_title() { vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }

    headless "1920x1080 531x299@120" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $ROOT/tools/display-suite/web/refresh-rate.html" >/dev/null
    i=0; while ! nav_title | grep -q '^drew ' && [ $i -lt 200 ]; do sleep 0.1; i=$((i + 1)); done
    fps=$(nav_title | sed -nE 's/^drew ([0-9]+).*/\1/p')
    check "$(yes_if "[ '${fps:-0}' -ge 80 ]")" "a page on a 120 Hz screen draws at its rate (${fps:-no} frames a second)"

    # The ticks' thread, by its name: how often it woke, before and after.
    ticks=
    for p in $(spgrep -f "$TARGET/vergence-web( |$)"); do
        for t in /proc/"$p"/task/*; do
            [ "$(cat "$t/comm" 2>/dev/null)" = page-frames ] && ticks=$t
        done
    done
    check "$(yes_if "[ -n '$ticks' ]")" "the service ticks for its pages"
    [ -n "$ticks" ] || return
    wakes() { awk '/^voluntary_ctxt_switches/ { print $2 }' "$ticks/status"; }
    # WebKit lets a few ticks go by before it stops them.
    sleep 2
    before=$(wakes); sleep 3; after=$(wakes)
    check "$(yes_if "[ $((after - before)) -le 2 ]")" "no ticks while the page is still ($((after - before)) in 3 s)"
}
