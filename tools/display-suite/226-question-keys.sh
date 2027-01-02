# A program's question over the screen (the portal's: share your screen)
# by keys: Tab and the arrows go round its answers, Enter gives the one
# with the keyboard, which is Don't allow at first. Allow could not be
# chosen by key. Needs PipeWire, as 146-screencast.
CAST=$ROOT/target-check/release/examples/portal-cast

asked() { j=0; while ! vctl portal-answer | grep -q ScreenCast && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done; }
said() { j=0; while ! grep -q "$1" "$2" && [ $j -lt 80 ]; do sleep 0.1; j=$((j + 1)); done; grep -q "$1" "$2"; }
on() { vctl portal-answer | grep -q "the keyboard on $1\$"; }

scenario() {
    if ! command -v pipewire >/dev/null || ! command -v pw-link >/dev/null; then
        echo "  .. no PipeWire installed: skipped"
        return
    fi
    headless "1280x800 300x188@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -f "$HEADLESS_HOME/.local/state/vergence/screencast-programs"
    run=$HEADLESS/run
    env -u DBUS_SESSION_BUS_ADDRESS -u PIPEWIRE_REMOTE XDG_RUNTIME_DIR="$run" HOME="$HEADLESS_HOME" pipewire > "$OUT/pipewire.log" 2>&1 &
    pw=$!
    j=0; while [ ! -S "$run/pipewire-0" ] && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done

    "$CAST" 10 > "$OUT/cast1.txt" 2>&1 &
    c1=$!
    asked
    check "$(yes_if 'on "Don.t allow"')" "asked: the keyboard is on Don't allow ($(vctl portal-answer))"
    vctl key Tab >/dev/null
    check "$(yes_if 'wait_for 3 on "Allow once"')" "Tab: Allow once"
    shot MEM-1 once-ringed >/dev/null
    # No Always for a program root did not install (portal_shot.rs).
    vctl key Tab >/dev/null
    check "$(yes_if 'wait_for 3 on "Don.t allow"')" "Tab again: round to Don't allow"
    vctl key shift+Tab >/dev/null
    check "$(yes_if 'wait_for 3 on "Allow once"')" "Shift+Tab goes back: Allow once"
    vctl key Left >/dev/null
    check "$(yes_if 'wait_for 3 on "Don.t allow"')" "and Left"
    vctl key Right >/dev/null
    check "$(yes_if 'wait_for 3 on "Allow once"')" "Right: Allow once"
    sleep 1.1
    vctl key Return >/dev/null
    said '^streams' "$OUT/cast1.txt"
    check "$(yes_if "grep -q '^streams [0-9]* 1280 800' '$OUT/cast1.txt'")" "Enter there allows it once: the screen is shared"
    wait $c1

    "$CAST" 10 > "$OUT/cast2.txt" 2>&1 &
    c2=$!
    asked
    check "$(yes_if 'on "Don.t allow"')" "the next question starts on Don't allow again"
    sleep 1.1
    vctl key KP_Enter >/dev/null
    wait $c2
    check "$(yes_if "grep -q '^start 1' '$OUT/cast2.txt'")" "Enter alone refuses"
    kill $pw 2>/dev/null
    wait $pw 2>/dev/null
}
