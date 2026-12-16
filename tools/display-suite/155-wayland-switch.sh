# No Wayland milestone 1: the Wayland layer is for programs of other desktops,
# and a session runs without it. Off (the suite's default, lib.sh): no
# Wayland socket in the session's folder, no WAYLAND_DISPLAY for what it
# starts, and the session named by its bus alone (vergence-bus-N). Settings >
# Windows > Applications for other desktops shows Wayland applications off
# and X11 applications waiting on it; its switch turned on opens the socket at
# once ([wayland] enabled = true), and what is started then has
# WAYLAND_DISPLAY. Pictures: off.png, on.png.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    sleep 1
    run=$(dirname "$VERGENCE_BUS")
    sockets() { ls "$run" | grep -E '^wayland-[0-9]+$'; }
    # What a program started by the session finds in its environment.
    printf 'env > "$1.tmp" && mv "$1.tmp" "$1"\n' > "$OUT/envdump.sh"
    env_of() {
        rm -f "$OUT/$1"
        vctl spawn "sh $OUT/envdump.sh $OUT/$1" >/dev/null
        i=0; while [ ! -s "$OUT/$1" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    }

    check "$(yes_if "basename '$VERGENCE_BUS' | grep -qE '^vergence-bus-[0-9]+\$'")" "the session named by its bus ($(basename "$VERGENCE_BUS"))"
    check "$(yes_if "[ -z \"\$(sockets)\" ]")" "Wayland off: no Wayland socket in the session's folder ($(sockets | tr '\n' ' '))"
    env_of env-off.txt
    check "$(yes_if "[ -s '$OUT/env-off.txt' ] && ! grep -q '^WAYLAND_DISPLAY=' '$OUT/env-off.txt'")" "what the session starts has no WAYLAND_DISPLAY"
    check "$(yes_if "grep -q '^VERGENCE_BUS=' '$OUT/env-off.txt'")" "and finds the session by VERGENCE_BUS"

    vctl spawn "$TARGET/vergence-settings --page windows" >/dev/null
    sw_of() { vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1; }
    node() { vctl find "* > $1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    i=0; while [ -z "$(sw_of)" ]; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    i=0; while [ -z "$(node 'switch:Wayland applications')" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    vctl tree > "$OUT/tree-off.txt"
    check "$(yes_if "grep -q 'switch \"Wayland applications\" = \"off\"' '$OUT/tree-off.txt'")" "Settings > Windows: Wayland applications, off"
    check "$(yes_if "grep -q 'which needs Wayland applications on' '$OUT/tree-off.txt'")" "X11 applications wait on it"
    vctl act "$(sw_of)" "$(node 'switch:X11 applications')" reveal >/dev/null; sleep 0.8
    shot MEM-1 off >/dev/null

    vctl act "$(sw_of)" "$(node 'switch:Wayland applications')" press >/dev/null
    i=0; while [ -z "$(sockets)" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "awk '/^\\[/ { t = \$0 } t == \"[wayland]\" && /^enabled = true\$/ { f = 1 } END { exit !f }' '$cfg'")" "turned on: [wayland] enabled = true"
    check "$(yes_if "[ -n \"\$(sockets)\" ]")" "the Wayland socket opens at once ($(sockets | tr '\n' ' '))"
    env_of env-on.txt
    w=$(sockets | head -1)
    check "$(yes_if "grep -qx 'WAYLAND_DISPLAY=$w' '$OUT/env-on.txt'")" "what is started now has WAYLAND_DISPLAY=$w"
    sleep 0.5
    vctl tree > "$OUT/tree-on.txt"
    check "$(yes_if "grep -q 'switch \"Wayland applications\" = \"on\"' '$OUT/tree-on.txt' && ! grep -q 'which needs Wayland applications on' '$OUT/tree-on.txt'")" "the switch on, X11 applications offered"
    vctl act "$(sw_of)" "$(node 'switch:X11 applications')" reveal >/dev/null; sleep 0.8
    shot MEM-1 on >/dev/null
}
