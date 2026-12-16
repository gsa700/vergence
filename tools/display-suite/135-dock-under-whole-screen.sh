# The dock under a whole-screen window: neither drawn nor pressed, and the
# pointer resting where its icons would be opens nothing. A native window
# (the toolkit's parts example) taken to the whole screen with its "Whole
# screen" button; the pointer rests on its app's place on the dock. Before,
# that brought up the dock's window picker over the picture.
# Pictures: dock-picker.png (in a window: the picker opens), dock-covered.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/examples/vparts --bar-row title --bar-hidden" >/dev/null
    i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    geo() { vctl windows | grep '"vparts"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    # The tree's places are in the window's picture, which starts above the
    # window by the strip it draws under its bar (scenario 125).
    whole_button() {
        set -- $(geo)
        ph=$(vctl windows | grep '"vparts"' | head -1 | grep -oE 'commands, [0-9]+x[0-9]+' | sed -E 's/.*x//')
        vctl tree "$p" | grep -F '"Whole"' | head -1 | sed -E "s/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/" |
            awk -v x="$1" -v y="$(($2 - (ph - $4)))" '{ printf "%d %d\n", x + $1 + $3 / 2, y + $2 + $4 / 2 }'
    }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; sleep 1; }
    icon() { vctl shelf | grep 'windows 1' | head -1 | sed -E 's/.* at ([0-9]+),([0-9]+).*/\1 \2/'; }

    # In a window: resting on its icon opens the picker (the test can see one).
    set -- $(icon) 0 0
    ix=$(($1 + 24)); iy=$(($2 + 24))
    vctl pointer "$ix" "$iy" >/dev/null; sleep 1.2
    check "$(yes_if "[ '$(vctl picker)' != 'closed' ]")" "in a window, resting on its icon opens the picker ($(vctl picker | head -1 | cut -c1-40))"
    shot MEM-1 dock-picker >/dev/null
    vctl pointer 960 400 >/dev/null; sleep 1
    check "$(yes_if "[ '$(vctl picker)' = 'closed' ]")" "the picker goes when the pointer leaves"

    # Into the whole screen.
    click $(whole_button)
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    vctl pointer 960 700 >/dev/null; sleep 1.2
    check "$(yes_if "[ '$(geo)' = '0 0 1920 1080' ]")" "the window has the whole screen ($(geo))"

    # Resting where its icon was: nothing opens.
    vctl pointer "$ix" "$iy" >/dev/null; sleep 0.3
    vctl pointer "$((ix + 1))" "$iy" >/dev/null; sleep 1.5
    check "$(yes_if "[ '$(vctl picker)' = 'closed' ]")" "in the whole screen, resting where the dock was opens no picker ($(vctl picker | head -1 | cut -c1-40))"
    shot MEM-1 dock-covered >/dev/null

    # Back in its window: the dock is there again, its picker with it.
    vctl pointer 960 700 >/dev/null; sleep 0.3
    click $(whole_button)
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    set -- $(icon) 0 0
    vctl pointer $(($1 + 24)) $(($2 + 24)) >/dev/null; sleep 1.2
    check "$(yes_if "[ '$(vctl picker)' != 'closed' ]")" "out of the whole screen, the picker opens again"

    pid=$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
