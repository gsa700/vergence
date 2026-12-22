# A screen larger than H.264 takes (5120 x 2880) shared with another program
# through the desktop portal: the pictures are drawn at 4096 x 2304, and the
# program's node has that size too, or its rows would be read at the wrong
# length and the picture come out slanted. Needs PipeWire installed, as 146.
CAST=$ROOT/target-check/release/examples/portal-cast
WATCH=$ROOT/target-check/release/examples/pw-watch

scenario() {
    if ! command -v pipewire >/dev/null || ! command -v pw-link >/dev/null; then
        echo "  .. no PipeWire installed: skipped"
        return
    fi
    headless "5120x2880 600x340@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -f "$HEADLESS_HOME/.local/state/vergence/screencast-programs"
    run=$HEADLESS/run
    env -u DBUS_SESSION_BUS_ADDRESS -u PIPEWIRE_REMOTE XDG_RUNTIME_DIR="$run" HOME="$HEADLESS_HOME" pipewire > "$OUT/pipewire.log" 2>&1 &
    pw=$!
    j=0; while [ ! -S "$run/pipewire-0" ] && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
    pattern Shared --size 500 300 || { check 0 "the test pattern"; kill $pw; return; }
    "$CAST" 30 > "$OUT/cast.txt" 2>&1 &
    cast=$!
    j=0; while ! vctl portal-answer | grep -q ScreenCast && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
    # No allowing answer counts in the question's first second.
    sleep 1.1
    vctl portal-answer once >/dev/null
    j=0; while ! grep -q '^remote fds' "$OUT/cast.txt" && [ $j -lt 80 ]; do sleep 0.1; j=$((j + 1)); done
    XDG_RUNTIME_DIR="$run" "$WATCH" 2.5 > "$OUT/watch.txt" 2>&1 &
    w=$!
    j=0; while ! XDG_RUNTIME_DIR="$run" pw-link -i | grep -q vergence-watch && [ $j -lt 30 ]; do sleep 0.1; j=$((j + 1)); done
    XDG_RUNTIME_DIR="$run" pw-link vergence-screencast:capture_1 vergence-watch:input_1 > "$OUT/link.txt" 2>&1
    move Shared 420 260
    wait $w
    echo "  .. $(cat "$OUT/watch.txt")"
    check "$(yes_if "grep -q 'pictures [1-9][0-9]* size 37748736 stride 16384' '$OUT/watch.txt'")" "the reader's pictures are 4096 x 2304, the size they are drawn at"
    vctl screencast stop >/dev/null
    wait $cast
    kill $pw 2>/dev/null
    wait $pw 2>/dev/null
}
