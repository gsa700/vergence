# Recording milestone 1, step 6: another program shares the screen through
# the desktop portal's ScreenCast. The person is asked (the screenshot
# question's rules); allowed, the program is handed a PipeWire video node of
# the screen and a connection to PipeWire, and real pictures come through
# it; the dock's tile names the program and Stop ends the share (the program
# hears Closed); Always allowed is kept apart from screenshots'; the lock
# ends a share; Don't allow refuses it. Needs PipeWire installed: the
# session gets a PipeWire of its own, in its own runtime directory.
CAST=$ROOT/target-check/release/examples/portal-cast
WATCH=$ROOT/target-check/release/examples/pw-watch

asked() { j=0; while ! vctl portal-answer | grep -q ScreenCast && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done; }
said() { j=0; while ! grep -q "$1" "$2" && [ $j -lt 80 ]; do sleep 0.1; j=$((j + 1)); done; grep -q "$1" "$2"; }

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
    check "$(yes_if "[ -S '$run/pipewire-0' ]")" "the session's own PipeWire runs"
    pattern Shared --size 500 300 || { check 0 "the test pattern"; kill $pw; return; }
    move Shared 390 250

    # Allowed once: a node of the screen, pictures through it.
    "$CAST" 30 > "$OUT/cast1.txt" 2>&1 &
    c1=$!
    asked
    q=$(vctl portal-answer)
    echo "  .. $q"
    # Asked again, not $q quoted into the test: its words have an apostrophe.
    check "$(yes_if "vctl portal-answer | grep -q 'portal-cast.*ScreenCast'")" "the person is asked about the program"
    sleep 1.1
    vctl portal-answer once >/dev/null
    said '^remote fds' "$OUT/cast1.txt"
    cat "$OUT/cast1.txt" | sed 's/^/  .. /'
    check "$(yes_if "grep -q '^streams [0-9]* 1280 800' '$OUT/cast1.txt'")" "Start: a stream of the screen, its node and size"
    check "$(yes_if "grep -q '^remote fds 1' '$OUT/cast1.txt'")" "OpenPipeWireRemote: a descriptor"
    check "$(yes_if "vctl screencast | grep -q 'sharing MEM-1 1280x800 node'")" "the share runs"
    vctl tiles > "$OUT/tiles.txt"
    check "$(yes_if "grep -q 'portal-cast.*is sharing your screen' '$OUT/tiles.txt'")" "the dock's tile names the program"
    XDG_RUNTIME_DIR="$run" "$WATCH" 2.5 > "$OUT/watch.txt" 2>&1 &
    w=$!
    j=0; while ! XDG_RUNTIME_DIR="$run" pw-link -i | grep -q vergence-watch && [ $j -lt 30 ]; do sleep 0.1; j=$((j + 1)); done
    XDG_RUNTIME_DIR="$run" pw-link vergence-screencast:capture_1 vergence-watch:input_1 > "$OUT/link.txt" 2>&1
    move Shared 420 260
    wait $w
    echo "  .. $(cat "$OUT/watch.txt")"
    check "$(yes_if "grep -q 'pictures [1-9][0-9]* size 4096000 stride 5120' '$OUT/watch.txt'")" "a reader linked to the node gets the screen's pictures"
    vctl tile-action screencast stop >/dev/null
    said '^closed$' "$OUT/cast1.txt"
    check "$(yes_if "grep -q '^closed$' '$OUT/cast1.txt' && vctl screencast | grep -q 'no sessions'")" "Stop on the tile: the program hears Closed, the session goes"
    check "$(yes_if "! vctl tiles | grep -q 'sharing your screen'")" "the tile gone"
    wait $c1

    # Always is only for a program root installed (portal_shot.rs can_always), which
    # this one is not: as good as once, whatever is in the kept list.
    mkdir -p "$HEADLESS_HOME/.local/state/vergence"
    printf 'allow\t%s\tportal-cast\n' "$(readlink -f "$CAST")" > "$HEADLESS_HOME/.local/state/vergence/screencast-programs"
    "$CAST" 30 > "$OUT/cast2.txt" 2>&1 &
    c2=$!
    asked; sleep 1.1
    vctl portal-answer always >/dev/null
    said '^streams' "$OUT/cast2.txt"
    vctl screencast stop >/dev/null
    wait $c2
    check "$(yes_if "grep -q '^streams' '$OUT/cast2.txt'")" "a program of the person's own in the list: asked all the same"
    "$CAST" 30 hidden > "$OUT/cast3.txt" 2>&1 &
    c3=$!
    asked; sleep 1.1
    check "$(yes_if "! grep -q '^streams' '$OUT/cast3.txt' && vctl portal-answer | grep -q ScreenCast")" "and asked the next time"
    vctl portal-answer once >/dev/null
    said '^streams' "$OUT/cast3.txt"
    # The lock ends it.
    vctl lock now >/dev/null
    said '^closed$' "$OUT/cast3.txt"
    check "$(yes_if "grep -q '^closed$' '$OUT/cast3.txt'")" "the lock ends the share"
    vctl lock test-unlock >/dev/null
    wait $c3

    # Don't allow: refused.
    rm -f "$HEADLESS_HOME/.local/state/vergence/screencast-programs"
    "$CAST" 10 > "$OUT/cast4.txt" 2>&1 &
    c4=$!
    asked
    vctl portal-answer deny >/dev/null
    wait $c4
    check "$(yes_if "grep -q '^start 1' '$OUT/cast4.txt'")" "Don't allow: Start answers 1, nothing shared"
    kill $pw 2>/dev/null
    wait $pw 2>/dev/null
}
