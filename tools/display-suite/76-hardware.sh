# Hardware: every page reached by its name (the page switcher, whichever
# form it takes), each page's own picture taken, and the page shown said in
# the meaning tree. The pictures are what a change to the layout is judged
# by: look at them.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-hw" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-hw"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    check "$(yes_if "vctl windows | grep -q '\"vergence-hw\"'")" "Hardware opens"
    # A few readings, so the charts have something in them.
    sleep 4
    w=$(win_index Hardware)
    check "$(yes_if "[ -n '$w' ]")" "its window is found by its title"
    press() { n=$(vctl find "* > button:$1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'); [ -n "$n" ] && vctl act "$w" "$n" press >/dev/null; sleep 1.5; }
    picture Hardware opened >/dev/null
    for page in Processors Memory Storage Network Graphics; do
        press "$page"
        check "$(yes_if "vctl find '* > scroll:$page' | grep -q .")" "the $page page shows when its name is pressed"
        picture Hardware "page-$page" >/dev/null
    done
    # The whole screen, for the window with its bar.
    press Processors
    vctl pointer 2 2 >/dev/null; sleep 1
    shot MEM-1 screen >/dev/null
    win_geo Hardware > "$OUT/window-geometry.txt"
}
