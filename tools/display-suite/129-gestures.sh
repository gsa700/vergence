# A trackpad's gestures (gestures milestone 1, bus v69), played with
# `vctl gesture` as libinput gives them: a pinch over a native window (the
# toolkit's parts example, vparts --gestures) reaches it, its center where
# the pointer was and its scale as played, and the window writes what it
# was told. A pinch begun on the window's bar, or while a button is held,
# reaches no one; a three-finger swipe is the desktop's and reaches no one;
# a hold reaches the window.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/examples/vparts --gestures" >/dev/null
    i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    geo() { vctl windows | grep '"vparts"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    told() { vctl tree "$p" | grep -oE 'label "Pinch: [^"]*' | sed 's/.*Pinch: //'; }
    set -- $(geo)
    # On the window's lower right, where nothing is pressed.
    px=$(($1 + 700)); py=$(($2 + 450)); lx=700; ly=450
    vctl pointer $px $py >/dev/null; sleep 0.3
    check "$(yes_if "[ '$(told)' = 'none yet' ]")" "nothing told before a gesture ($(told))"

    r=$(vctl gesture pinch 1.5 5)
    sleep 0.5
    check "$(yes_if "echo '$r' | grep -q '^Pinch 2 to native window'")" "a pinch over the window goes to it ($r)"
    check "$(yes_if "[ '$(told)' = 'end, scale 1.50, at $lx,$ly, 5 steps' ]")" \
        "the window was told it: its scale, its center at the pointer, each step ($(told))"
    r=$(vctl gesture pinch 0.5 3)
    sleep 0.5
    check "$(yes_if "[ '$(told)' = 'end, scale 0.50, at $lx,$ly, 3 steps' ]")" "and a pinch in ($(told))"
    # The fingers' middle slid while pinching: the center goes with it.
    vctl gesture pinch 2 4 -80 40 >/dev/null
    sleep 0.5
    check "$(yes_if "[ '$(told)' = 'end, scale 2.00, at $((lx - 80)),$((ly + 40)), 4 steps' ]")" \
        "the center follows the fingers' middle as they slide ($(told))"

    # On its bar: no one.
    by=$(vctl bar "$p" | awk '$1 == "bar" { print $3 + $5 / 2 }')
    vctl pointer $(($1 + 450)) "$by" >/dev/null; sleep 0.3
    r=$(vctl gesture pinch 2 4)
    sleep 0.3
    check "$(yes_if "echo '$r' | grep -q 'to no one' && [ '$(told)' = 'end, scale 2.00, at $((lx - 80)),$((ly + 40)), 4 steps' ]")" \
        "a pinch begun on the window's bar reaches no one ($r)"

    # A button held over the window: the press's, not a gesture's.
    vctl pointer $px $py >/dev/null; sleep 0.2
    vctl press left >/dev/null
    r=$(vctl gesture pinch 2 4)
    vctl release left >/dev/null
    sleep 0.3
    check "$(yes_if "echo '$r' | grep -q 'to no one'")" "a pinch with a button held reaches no one ($r)"

    # Three fingers slid: the desktop's, no window's.
    r=$(vctl gesture swipe 3 0 -200)
    check "$(yes_if "echo '$r' | grep -q '^Swipe 3 to no one'")" "a three-finger swipe is kept from the window ($r)"
    # (Up, it opened the Overview: the desktop's, 131. Closed again for what follows.)
    vctl gesture swipe 3 0 200 >/dev/null
    r=$(vctl gesture swipe 4 300 0)
    check "$(yes_if "[ '$r' = 'Swipe 4 to no one' ]")" "and a four-finger one ($r)"

    # Held still: the window has it (the toolkit does nothing with it yet).
    r=$(vctl gesture hold 2)
    check "$(yes_if "echo '$r' | grep -q '^Hold 2 to native window'")" "a hold goes to the window ($r)"

    pid=$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
