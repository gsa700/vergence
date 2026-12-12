# A hidden bar kept in the whole screen: the toolkit's parts example drawn
# under a bar it asks hidden (vparts --bar-row title --bar-hidden), taken to
# the whole screen with its "Whole screen" button. The window keeps the
# screen; its bar is left out until the pointer reaches the screen's top,
# then drawn over the picture there, its buttons heard; a drag on it moves
# nothing; it has no Maximize; it goes again after the pointer leaves.
# "Leave whole screen" gives the window and its bar back their places. In
# the whole screen its picture is the screen's size: no strip is kept above
# it for the bar.
# Pictures: whole-hidden.png, whole-shown.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/examples/vparts --bar-row title --bar-hidden" >/dev/null
    i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    geo() { vctl windows | grep '"vparts"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    part() { vctl bar "$p" | awk -v n="$1" '{ k = $1 " " $2 } k == n { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }'; }
    pressed() { vctl tree "$p" | grep -oE 'label "Pressed: [^"]*' | sed 's/.*Pressed: //'; }
    hidden() { vctl bar "$p" | grep -qx hidden && echo yes || echo no; }
    # The tree's places are in the window's picture, which starts above the
    # window by the strip it draws under its bar (the picture's height less the window's).
    whole_button() {
        set -- $(geo)
        ph=$(vctl windows | grep '"vparts"' | head -1 | grep -oE 'commands, [0-9]+x[0-9]+' | sed -E 's/.*x//')
        vctl tree "$p" | grep -F '"Whole"' | head -1 | sed -E "s/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/" |
            awk -v x="$1" -v y="$(($2 - (ph - $4)))" '{ printf "%d %d\n", x + $1 + $3 / 2, y + $2 + $4 / 2 }'
    }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; sleep 1; }
    before=$(geo)

    # Into the whole screen.
    click $(whole_button)
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    vctl pointer 960 700 >/dev/null
    sleep 1.2
    check "$(yes_if "[ '$(geo)' = '0 0 1920 1080' ]")" "the window has the whole screen ($(geo))"
    # No strip kept above the screen for a bar: the picture is the screen,
    # the bar comes over its top (it was 36 points taller and set above it).
    ph=$(vctl windows | grep '"vparts"' | head -1 | grep -oE 'commands, [0-9]+x[0-9]+' | sed -E 's/.*, //')
    check "$(yes_if "[ '$ph' = '1920x1080' ]")" "its picture is the screen, nothing above it ($ph)"
    check "$(yes_if "vctl bar $p | grep -q '^bar ' && [ $(hidden) = yes ]")" "its bar is kept, left out with the pointer away"
    shot MEM-1 whole-hidden >/dev/null

    # The pointer at the screen's top: the bar over the picture, its buttons heard.
    vctl pointer 960 10 >/dev/null
    sleep 0.5
    shot MEM-1 whole-shown >/dev/null
    bar=$(vctl bar "$p" | awk '$1 == "bar" { print $2, $3, $4 }')
    check "$(yes_if "[ $(hidden) = no ] && [ '$bar' = '0 0 1920' ]")" "the pointer at the top: the bar is drawn over the picture's top ($bar)"
    check "$(yes_if "! vctl bar $p | grep -q 'button Maximize'")" "it has no Maximize (Leave whole screen is in its place, scenario 128)"
    set -- $(part "tool 2") 0 0
    vctl pointer "$1" "$2" >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.5
    check "$(yes_if "[ '$(pressed)' = 'button 13' ]")" "a button of the bar is heard ($(pressed))"
    # A drag on the bar's middle moves nothing.
    set -- $(vctl bar "$p" | awk '$1 == "title" { printf "%d %d\n", $2 + $4 / 2, $3 + $5 / 2 }') 0 0
    vctl pointer "$1" "$2" >/dev/null; sleep 0.2
    vctl press left >/dev/null
    vctl pointer $(($1 + 150)) $(($2 + 200)) >/dev/null; sleep 0.2
    vctl pointer $(($1 + 300)) $(($2 + 400)) >/dev/null; sleep 0.2
    vctl release left >/dev/null; sleep 0.5
    check "$(yes_if "[ '$(geo)' = '0 0 1920 1080' ]")" "a drag on its bar moves nothing ($(geo))"

    # Away: it goes again.
    vctl pointer 960 700 >/dev/null
    sleep 1.5
    check "$(yes_if "[ $(hidden) = yes ]")" "the pointer away: left out again"

    # Back to its place.
    click $(whole_button)
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    sleep 0.5
    check "$(yes_if "[ '$(geo)' = '$before' ]")" "Leave whole screen: back in its place ($(geo), was $before)"
    set -- $(geo)
    by=$(vctl bar "$p" | awk '$1 == "bar" { print $3 + $5 }')
    check "$(yes_if "[ '$by' = '$2' ]")" "its bar above the window again (bar ends at $by, window at $2)"

    pid=$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
