# Title bar milestone 2: a bar its program asks to hide (Bar::Row's hidden,
# bus v66), the toolkit's parts example drawn under its bar (vparts
# --bar-row title --bar-hidden). With the pointer away the server leaves the
# bar out of the picture; with the pointer in its strip the bar is drawn and
# its buttons are heard; it stays a moment after the pointer leaves, then
# goes again. Pictures: hidden.png, shown.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/examples/vparts --bar-row title --bar-hidden" >/dev/null
    i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    # part <name>: its middle on the screen, from vctl bar.
    part() { vctl bar "$p" | awk -v n="$1" '{ k = $1 " " $2 } k == n { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }'; }
    pressed() { vctl tree "$p" | grep -oE 'label "Pressed: [^"]*' | sed 's/.*Pressed: //'; }
    hidden() { vctl bar "$p" | grep -qx hidden && echo yes || echo no; }

    # Away from the window: the bar is left out.
    vctl pointer 1900 1060 >/dev/null
    sleep 1.2
    shot MEM-1 hidden >/dev/null
    check "$(yes_if "[ $(hidden) = yes ]")" "with the pointer away, the bar it asked hidden is left out"

    # Into its strip: drawn, and its buttons work.
    set -- $(vctl bar "$p" | awk '$1 == "bar" { printf "%d %d\n", $2 + $4 / 2, $3 + $5 / 2 }') 0 0
    vctl pointer "$1" "$2" >/dev/null
    sleep 0.4
    shot MEM-1 shown >/dev/null
    check "$(yes_if "[ $(hidden) = no ]")" "with the pointer in its strip, the bar is drawn"
    set -- $(part "tool 2") 0 0
    vctl pointer "$1" "$2" >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.5
    check "$(yes_if "[ '$(pressed)' = 'button 13' ]")" "a button of the bar shown is heard ($(pressed))"

    # Away again: it stays a moment, then goes.
    vctl pointer 1900 1060 >/dev/null
    sleep 0.15
    soon=$(hidden)
    sleep 1.2
    later=$(hidden)
    check "$(yes_if "[ $soon = no ] && [ $later = yes ]")" "it stays a moment after the pointer leaves ($soon), then goes ($later)"

    pid=$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
