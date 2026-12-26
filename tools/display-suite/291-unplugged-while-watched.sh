# A screen unplugged while it is recorded, shared and viewed: the recording
# stops by itself and is kept, the share is closed, the remote viewer is told
# and let go. A view of a screen that stays goes on.
CAST=$ROOT/target-check/release/examples/portal-cast

said() { j=0; while ! grep -q "$1" "$2" && [ $j -lt 80 ]; do sleep 0.1; j=$((j + 1)); done; grep -q "$1" "$2"; }

scenario() {
    headless "1280x800 300x188@60" "1280x800 300x188@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    rm -f "$HEADLESS_HOME/.local/state/vergence/screencast-programs"
    run=$(dirname "$VCTL_SOCKET")
    set -- $(screen_geo MEM-2)
    vctl pointer $(($1 + 100)) $(($2 + 100)) >/dev/null

    vctl record start screen MEM-2 | sed 's/^/  .. /'
    j=0; while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    recorded=0; vctl record | grep -q ' by ' && recorded=1
    [ $recorded = 1 ] || echo "  .. no recording here: $(vctl record)"

    cast=0
    if command -v pipewire >/dev/null; then
        env -u DBUS_SESSION_BUS_ADDRESS -u PIPEWIRE_REMOTE XDG_RUNTIME_DIR="$run" HOME="$HEADLESS_HOME" pipewire > "$OUT/pipewire.log" 2>&1 &
        pw=$!
        j=0; while [ ! -S "$run/pipewire-0" ] && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
        "$CAST" 30 > "$OUT/cast.txt" 2>&1 &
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

    env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 800x500 --frames 100000 --seconds 30 --name Viewer --screen MEM-2 \
        -- "$TARGET/vergence-remote" > "$OUT/probe.txt" 2>&1 &
    p=$!
    said '^frame ' "$OUT/probe.txt"
    check "$(yes_if "grep -q '^frame ' '$OUT/probe.txt'")" "a remote viewer looks at the second screen"
    vctl remote start MEM-1 800x500 Other >/dev/null
    sleep 1

    vctl screen remove MEM-2 >/dev/null
    if [ $recorded = 1 ]; then
        j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
        out=$(vctl record)
        echo "  .. $out"
        check "$(yes_if "printf '%s\n' \"\$out\" | grep -q 'last: saved.*stopped: its screen went away'")" "the recording stopped by itself, its file kept"
        check "$(yes_if "! vctl tiles | grep -q 'Recording the screen'")" "its tile gone"
        sleep 0.5
        check "$(yes_if "vctl record | grep -q '^thumbnail: '")" "its thumbnail shown on the screen that is left"
        shot MEM-1 after >/dev/null
    fi
    if [ $cast = 1 ]; then
        said '^closed$' "$OUT/cast.txt"
        check "$(yes_if "grep -q '^closed$' '$OUT/cast.txt'")" "the program sharing it hears the share closed"
        kill $c 2>/dev/null; wait $c 2>/dev/null
        kill $pw 2>/dev/null; wait $pw 2>/dev/null
    fi
    said 'bye: ' "$OUT/probe.txt"
    grep '^notice\|bye: ' "$OUT/probe.txt" | sed 's/^/  .. /'
    check "$(yes_if "grep -q 'bye: .*unplugged' '$OUT/probe.txt'")" "the viewer told why, and let go"
    check "$(yes_if "[ \"\$(vctl remote list | grep -c .)\" = 1 ] && vctl remote list | grep -q MEM-1")" "the view of the other screen goes on"
    kill $p 2>/dev/null; wait $p 2>/dev/null
    vctl remote end >/dev/null
}
