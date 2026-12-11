# Room to take hold of a window with many tabs: one window button of bare
# bar at each end of the tab row (vergence-bar's grab space), which tabs
# never take. Terminal with thirty tabs, the row scrolling: the bar pulled
# by the space after the row moves the window, and no tab is opened, closed
# or moved. Pictures of the screen, the bar in them: tabs-3.png and
# tabs-30.png.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    # Terminal reopens the tabs of the windows it last had: none, so the
    # count is this scenario's.
    rm -f "$HOME/.cache/vergence-headless/home/.local/state/vergence/terminal-windows"
    vctl spawn "$TARGET/vergence-term" >/dev/null
    term_line() { vctl windows | grep '"vergence-term"' | head -1; }
    i=0; while [ -z "$(term_line)" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if '[ -n "$(term_line)" ]')" "Terminal open"
    [ -n "$(term_line)" ] || return
    place() { term_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    tabs() { vctl tree | grep -c ' tab "'; }
    shoot() { # shoot <name>: the screen, the window's bar in it
        shot MEM-1 "$1" >/dev/null; sleep 2
    }
    vctl focus "$(term_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    n=1; while [ $n -lt 3 ]; do vctl key ctrl+shift+t >/dev/null; sleep 0.4; n=$((n + 1)); done
    sleep 1
    check "$(yes_if '[ "$(tabs)" = 3 ]')" "three tabs ($(tabs))"
    shoot tabs-3
    while [ $n -lt 30 ]; do vctl key ctrl+shift+t >/dev/null; sleep 0.3; n=$((n + 1)); done
    sleep 1.5
    check "$(yes_if '[ "$(tabs)" = 30 ]')" "thirty tabs, the row scrolling ($(tabs))"
    shoot tabs-30
    set -- $(place)
    x=$1 y=$2 w=$3
    before=$(vctl windows | grep -c '"vergence-term"')
    open=$(tabs)
    # The space after the row, at Standard: the window's right end less the
    # bar's margin (6), the app button (32 + 14) and its gap (2), then half
    # the grab space (32). The bar is the 36 points above the content.
    gx=$((x + w - 6 - 46 - 2 - 16)) gy=$((y - 18))
    vctl pointer "$gx" "$gy" >/dev/null; sleep 0.2
    vctl press left >/dev/null
    for d in 30 60 90 120; do vctl pointer $((gx + d)) $((gy + d)) >/dev/null; sleep 0.1; done
    vctl release left >/dev/null
    sleep 0.6
    set -- $(place)
    check "$(yes_if "[ '$1' -eq $((x + 120)) ] && [ '$2' -eq $((y + 120)) ]")" "pulled by the space after the tabs, the window moved ($x,$y to $1,$2)"
    check "$(yes_if "[ '$(vctl windows | grep -c '"vergence-term"')' = '$before' ] && [ '$(tabs)' = '$open' ]")" "no tab pulled out, closed or opened ($(tabs) tabs)"
    check "$(yes_if "[ -s '$OUT/tabs-3.png' ] && [ -s '$OUT/tabs-30.png' ]")" "both pictured"
}
