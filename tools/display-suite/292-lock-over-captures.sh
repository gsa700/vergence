# Nothing of the screenshots' and recordings' own is drawn over the lock: not
# the floating thumbnail (a picture of the session), not the bar or the
# picker. Behind Vergence Remote's curtain the viewer sees the thumbnail of
# the screenshot they took and the desk does not.
thumb() { vctl record | grep -q '^thumbnail: '; }
# The lower part of the screen, where the thumbnail and the bar come (the
# lock's own dialog and time are above it), against the bare lock's.
bare() { # bare <picture>: the mean difference from the lock with nothing over it
    python3 -I "$ROOT/tools/display-suite/region.py" "$OUT/lock-bare.png" "$1" 0 560 1280 240
}
locked_shot() { vctl lock now >/dev/null; sleep 0.8; shot MEM-1 "$1" >/dev/null; }

scenario() {
    headless "1280x800 300x188@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    run=$(dirname "$VCTL_SOCKET")
    pattern Secret --size 700 500 || { check 0 "the test pattern"; return; }
    vctl pointer 10 10 >/dev/null
    locked_shot lock-bare
    check "$(yes_if "vctl lock | grep -q '^locked'")" "locked"
    vctl lock test-unlock >/dev/null; sleep 0.5

    # A screenshot, then the lock while its thumbnail floats.
    vctl capture screen >/dev/null
    wait_for 5 thumb
    check "$(yes_if thumb)" "a screenshot's thumbnail floats"
    shot MEM-1 thumbnail >/dev/null
    d=$(bare "$OUT/thumbnail.png"); echo "  .. unlocked, with it: differs by $d"
    locked_shot lock-thumbnail
    d=$(bare "$OUT/lock-thumbnail.png")
    check "$(yes_if "below '$d' 0.05")" "locked: the thumbnail is not over the lock (differs by $d)"
    vctl lock test-unlock >/dev/null; sleep 0.5

    # The bar, with its picker armed.
    vctl key super+shift+5 >/dev/null; sleep 0.6
    shot MEM-1 bar >/dev/null
    locked_shot lock-bar
    d=$(bare "$OUT/lock-bar.png")
    check "$(yes_if "below '$d' 0.05")" "locked: the bar is not over the lock (differs by $d)"
    vctl lock test-unlock >/dev/null; sleep 0.5
    shot MEM-1 unlocked >/dev/null
    d=$(python3 -I "$ROOT/tools/display-suite/region.py" "$OUT/unlocked.png" "$OUT/bar.png" 340 560 600 180)
    check "$(yes_if "! below '$d' 0.05")" "unlocked again: the bar is closed (differs by $d)"

    # A recording the lock stops: saved while locked, no thumbnail then.
    vctl record start screen MEM-1 >/dev/null
    j=0; while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    if vctl record | grep -q ' by '; then
        sleep 1
        vctl lock now >/dev/null
        j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
        sleep 1
        check "$(yes_if "vctl record | grep -q 'last: saved.*the screen locked'")" "the lock stopped the recording, its file kept"
        shot MEM-1 lock-recording >/dev/null
        d=$(bare "$OUT/lock-recording.png")
        check "$(yes_if "below '$d' 0.05")" "its thumbnail does not come over the lock (differs by $d)"
        vctl lock test-unlock >/dev/null; sleep 0.5
    else
        echo "  .. no recording here: $(vctl record)"
    fi

    # The curtain: the viewer takes a screenshot (Super+Shift+3).
    sleep 5
    env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 1280x800 --frames 100000 --seconds 20 --name Viewer \
        --script "privacy on; wait 1200; down 125; down 42; key 4; up 42; up 125; wait 6000" \
        -- "$TARGET/vergence-remote" > "$OUT/probe.txt" 2>&1 &
    p=$!
    wait_for 8 thumb
    check "$(yes_if "thumb && vctl lock curtain | grep -q '^curtain'")" "behind the curtain, the viewer's screenshot has its thumbnail"
    shot MEM-1 desk >/dev/null
    v=$(vctl remote list | head -1 | cut -d' ' -f1)
    vctl remote check "$v" >/dev/null; sleep 0.5
    cp "$SHOTS/remote-$v.png" "$OUT/view.png" 2>/dev/null
    d=$(bare "$OUT/desk.png")
    check "$(yes_if "below '$d' 0.05")" "the desk's screen shows the lock alone (differs by $d)"
    d=$(python3 -I "$ROOT/tools/display-suite/region.py" "$OUT/view.png" "$OUT/unlocked.png" 1040 600 230 190)
    check "$(yes_if "! below '$d' 0.05")" "the viewer's shows the thumbnail (differs from the screen without it by $d)"
    vctl lock test-unlock >/dev/null
    kill $p 2>/dev/null; wait $p 2>/dev/null

    # The viewer opens the bar behind the curtain and leaves: a plain lock,
    # and no bar when the desk unlocks.
    sleep 5
    env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 1280x800 --frames 2 --seconds 20 --name Viewer \
        --script "privacy on; wait 1200; down 125; down 42; key 6; up 42; up 125; wait 2500" \
        -- "$TARGET/vergence-remote" > "$OUT/probe2.txt" 2>&1 &
    p=$!
    wait_for 8 eval "vctl lock curtain | grep -q '^curtain'"
    sleep 2.2
    v=$(vctl remote list | head -1 | cut -d' ' -f1)
    vctl remote check "$v" >/dev/null; sleep 0.5
    cp "$SHOTS/remote-$v.png" "$OUT/view-bar.png" 2>/dev/null
    d=$(python3 -I "$ROOT/tools/display-suite/region.py" "$OUT/view-bar.png" "$OUT/unlocked.png" 340 560 600 180)
    check "$(yes_if "! below '$d' 0.05")" "the viewer opened the bar (differs by $d)"
    wait $p 2>/dev/null
    sleep 0.5
    check "$(yes_if "vctl lock | grep -q '^locked' && vctl lock curtain | grep -q '^no curtain'")" "the viewer gone: a plain lock"
    vctl lock test-unlock >/dev/null; sleep 0.8
    shot MEM-1 unlocked-after >/dev/null
    d=$(python3 -I "$ROOT/tools/display-suite/region.py" "$OUT/unlocked-after.png" "$OUT/unlocked.png" 340 560 600 180)
    check "$(yes_if "below '$d' 0.05")" "unlocked: the viewer's bar is not there (differs by $d)"
}
