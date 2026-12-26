# A screen that goes while it is recorded, shared and viewed. Back within a
# moment (a link that bounces), nothing ends and all three go on; nor while
# the screens are off (monitors drop their link in standby). Gone for
# good, the recording stops by itself and is kept, the share is closed, the
# remote viewer is told and let go; a view of a screen that stays goes on.
# Back with other pixels, a recording ends cleanly, and a share; a share goes
# on, scaled, where the screen stays and only its mode changes.
CAST=$ROOT/target-check/release/examples/portal-cast

said() { j=0; while ! grep -q "$1" "$2" && [ $j -lt 80 ]; do sleep 0.1; j=$((j + 1)); done; grep -q "$1" "$2"; }
recording() { vctl record | grep -q '^recording'; }
record_it() {
    vctl record start screen MEM-2 | sed 's/^/  .. /'
    j=0; while ! vctl record | grep -q ' by ' && recording && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    vctl record | grep -q ' by '
}
frames() { grep -c '^frame ' "$OUT/probe.txt"; }

scenario() {
    headless "1280x800 300x188@60" "1280x800 300x188@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    rm -f "$HEADLESS_HOME/.local/state/vergence/screencast-programs"
    run=$(dirname "$VCTL_SOCKET")
    set -- $(screen_geo MEM-2)
    vctl pointer $(($1 + 100)) $(($2 + 100)) >/dev/null

    recorded=0; record_it && recorded=1
    [ $recorded = 1 ] || echo "  .. no recording here: $(vctl record)"

    cast=0
    if command -v pipewire >/dev/null; then
        env -u DBUS_SESSION_BUS_ADDRESS -u PIPEWIRE_REMOTE XDG_RUNTIME_DIR="$run" HOME="$HEADLESS_HOME" pipewire > "$OUT/pipewire.log" 2>&1 &
        pw=$!
        j=0; while [ ! -S "$run/pipewire-0" ] && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
        "$CAST" 90 > "$OUT/cast.txt" 2>&1 &
        c=$!
        j=0; while ! vctl portal-answer | grep -q ScreenCast && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
        sleep 1.1
        vctl portal-answer once >/dev/null
        said '^remote fds' "$OUT/cast.txt"
        check "$(yes_if "vctl screencast | grep -q 'sharing MEM-2'")" "a program shares the second screen"
        cast=1
    else
        echo "  .. no PipeWire installed: no share"
    fi

    env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 800x500 --frames 100000 --seconds 90 --name Viewer --screen MEM-2 \
        -- "$TARGET/vergence-remote" > "$OUT/probe.txt" 2>&1 &
    p=$!
    said '^frame ' "$OUT/probe.txt"
    check "$(yes_if "grep -q '^frame ' '$OUT/probe.txt'")" "a remote viewer looks at the second screen"
    vctl remote start MEM-1 800x500 Other >/dev/null
    sleep 1

    # A bounce: gone for 1.2 s, back under its name.
    vctl screen remove MEM-2 >/dev/null
    sleep 1.2
    check "$(yes_if "grep -q '^notice: .*screen' '$OUT/probe.txt'")" "the viewer hears that the screen went"
    vctl screen add --fake 1280x800 300x188 --as MEM-2 | sed 's/^/  .. /'
    n=$(frames)
    sleep 1
    set -- $(screen_geo MEM-2)
    pattern Back --size 400 300 && move Back $(($1 + 200)) $(($2 + 200))
    sleep 1
    [ $recorded = 1 ] && check "$(yes_if recording)" "back after 1.2 s: the recording goes on"
    [ $cast = 1 ] && check "$(yes_if "! grep -q '^closed$' '$OUT/cast.txt' && vctl screencast | grep -q 'sharing MEM-2'")" "the share goes on"
    check "$(yes_if "! grep -q 'bye: ' '$OUT/probe.txt' && [ '$(frames)' -gt '$n' ]")" "the viewer gets new frames ($n, then $(frames))"

    # The screens off: gone longer than a screen is waited for, back after.
    vctl energy screens-off >/dev/null
    vctl screen remove MEM-2 >/dev/null
    sleep 12
    check "$(yes_if "vctl energy | grep -q 'screens off'")" "the screens stayed off meanwhile"
    [ $recorded = 1 ] && check "$(yes_if recording)" "gone for 12 s with the screens off: the recording goes on"
    [ $cast = 1 ] && check "$(yes_if "! grep -q '^closed$' '$OUT/cast.txt'")" "the share goes on"
    check "$(yes_if "! grep -q 'bye: ' '$OUT/probe.txt'")" "the viewer is not let go"
    vctl energy wake >/dev/null
    vctl screen add --fake 1280x800 300x188 --as MEM-2 >/dev/null
    sleep 1

    # Gone for good: not at once, then all of them.
    vctl screen remove MEM-2 >/dev/null
    sleep 4
    [ $recorded = 1 ] && check "$(yes_if recording)" "gone for 4 s: still waited for"
    sleep 4
    if [ $recorded = 1 ]; then
        j=0; while recording && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
        out=$(vctl record)
        echo "  .. $out"
        check "$(yes_if "printf '%s\n' \"\$out\" | grep -q 'last: saved.*stopped: its screen went away'")" "gone for good: the recording stopped by itself, its file kept"
        check "$(yes_if "! vctl tiles | grep -q 'Recording the screen'")" "its tile gone"
        sleep 0.5
        check "$(yes_if "vctl record | grep -q '^thumbnail: '")" "its thumbnail shown on the screen that is left"
        shot MEM-1 after >/dev/null
    fi
    if [ $cast = 1 ]; then
        said '^closed$' "$OUT/cast.txt"
        check "$(yes_if "grep -q '^closed$' '$OUT/cast.txt'")" "the program sharing it hears the share closed"
        kill $c 2>/dev/null; wait $c 2>/dev/null
    fi
    said 'bye: ' "$OUT/probe.txt"
    grep '^notice\|bye: ' "$OUT/probe.txt" | sed 's/^/  .. /'
    check "$(yes_if "grep -q 'bye: .*unplugged' '$OUT/probe.txt'")" "the viewer told why, and let go"
    check "$(yes_if "[ \"\$(vctl remote list | grep -c .)\" = 1 ] && vctl remote list | grep -q MEM-1")" "the view of the other screen goes on"
    kill $p 2>/dev/null; wait $p 2>/dev/null

    # Back with other pixels (the same shape, so its view would still fit).
    if [ $recorded = 1 ]; then
        vctl screen add --fake 1280x800 300x188 --as MEM-2 >/dev/null
        sleep 1
        record_it
        sleep 1
        vctl screen remove MEM-2 >/dev/null
        sleep 1
        vctl screen add --fake 1920x1200 450x282 --as MEM-2 >/dev/null
        j=0; while recording && [ $j -lt 25 ]; do sleep 0.2; j=$((j + 1)); done
        out=$(vctl record)
        echo "  .. $out"
        check "$(yes_if "printf '%s\n' \"\$out\" | grep -q 'last: saved.*stopped: its screen changed size'")" "back with other pixels: the recording ends, its file kept"
    fi
    if [ $cast = 1 ]; then
        vctl screen remove MEM-2 >/dev/null
        vctl screen add --fake 1280x800 300x188 --as MEM-2 >/dev/null
        sleep 1
        set -- $(screen_geo MEM-2)
        vctl pointer $(($1 + 100)) $(($2 + 100)) >/dev/null
        "$CAST" 40 > "$OUT/cast2.txt" 2>&1 &
        c=$!
        j=0; while ! vctl portal-answer | grep -q ScreenCast && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
        sleep 1.1
        vctl portal-answer once >/dev/null
        said '^remote fds' "$OUT/cast2.txt"
        vctl screen resize MEM-2 1920x1200 | sed 's/^/  .. /'
        sleep 1.5
        check "$(yes_if "! grep -q '^closed$' '$OUT/cast2.txt' && vctl screencast | grep -q 'sharing MEM-2'")" "another mode of the same shape: the share goes on"
        vctl screen remove MEM-2 >/dev/null
        sleep 1
        vctl screen add --fake 1280x800 300x188 --as MEM-2 >/dev/null
        said '^closed$' "$OUT/cast2.txt"
        check "$(yes_if "grep -q '^closed$' '$OUT/cast2.txt'")" "gone and back with other pixels: the share ends"
        kill $c 2>/dev/null; wait $c 2>/dev/null
        kill $pw 2>/dev/null; wait $pw 2>/dev/null
    fi
    vctl remote end >/dev/null
}
