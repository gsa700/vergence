# A window with tabs narrowed by its edge: the row keeps the front tab in it
# (it was kept only when the front tab changed), and at the narrowest the
# arrows give way before the row would run under the window's buttons.
# Terminal with ten tabs, the last in front, its right edge pulled in step by
# step to its least width. Pictures of the bar: wide.png, middle.png and
# narrow.png; the eye judges the front tab (the one whose page is joined to
# the content) and the buttons standing clear.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    rm -f "$HOME/.cache/vergence-headless/home/.local/state/vergence/terminal-windows"
    vctl spawn "$TARGET/vergence-term" >/dev/null
    term_line() { vctl windows | grep '"vergence-term"' | head -1; }
    i=0; while [ -z "$(term_line)" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if '[ -n "$(term_line)" ]')" "Terminal open"
    [ -n "$(term_line)" ] || return
    place() { term_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    tabs() { vctl tree | grep -c ' tab "'; }
    vctl focus "$(term_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    n=1; while [ $n -lt 10 ]; do vctl key ctrl+shift+t >/dev/null; sleep 0.3; n=$((n + 1)); done
    sleep 1
    check "$(yes_if '[ "$(tabs)" = 10 ]')" "ten tabs, the last in front ($(tabs))"
    # bar <name>: the screen, then the window's bar cut from it (the 36
    # points above its content) by the sheet's tools; here the screen.
    bar() { shot MEM-1 "$1" >/dev/null; sleep 2; place > "$OUT/$1.place"; }
    bar wide
    # The right edge, in the resize band just outside the window, pulled
    # left in steps (a resize follows the pointer while held).
    set -- $(place)
    x=$1 y=$2 w=$3 h=$4
    ex=$((x + w + 3)) ey=$((y + h / 2))
    vctl pointer "$ex" "$ey" >/dev/null; sleep 0.2
    vctl press left >/dev/null
    for d in 80 160 240 320; do vctl pointer $((ex - d)) "$ey" >/dev/null; sleep 0.15; done
    vctl release left >/dev/null; sleep 0.8
    set -- $(place)
    check "$(yes_if "[ '$3' -lt '$w' ]")" "pulled in to $3 of $w"
    bar middle
    set -- $(place)
    ex=$(($1 + $3 + 3))
    vctl pointer "$ex" "$ey" >/dev/null; sleep 0.2
    vctl press left >/dev/null
    for d in 100 200 300 400 500; do vctl pointer $((ex - d)) "$ey" >/dev/null; sleep 0.15; done
    vctl release left >/dev/null; sleep 0.8
    set -- $(place)
    check "$(yes_if "[ '$3' -le 340 ]")" "pulled in to its least width ($3)"
    bar narrow
    check "$(yes_if "[ '$(tabs)' = 10 ]")" "no tab opened or closed by the pulls ($(tabs))"
}
