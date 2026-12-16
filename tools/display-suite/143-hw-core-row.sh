# System Monitor opens wide enough for a chip's eight Performance cores
# (two threads each) to stand in one row of tiles on the Processors page,
# not seven and one alone (as at 980 points). On a machine without eight
# Performance cores it says so and checks only that the tiles are there.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/window-places"
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-hw" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-hw"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(win_index "System Monitor")
    press() { n=$(vctl find "* > button:$1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'); [ -n "$n" ] && vctl act "$w" "$n" press >/dev/null; sleep 1.5; }
    press Processors
    vctl tree > "$OUT/tree.txt"
    picture "System Monitor" processors >/dev/null
    # y: a tile's top, from vctl find's place.
    y() { vctl find "* > $1" | grep -v '^nothing at' | head -1 | sed -nE 's/.* at -?[0-9.]+,(-?[0-9.]+).*/\1/p'; }
    if ! grep -q '"P8"' "$OUT/tree.txt"; then
        echo "  no eight Performance cores here: the row is checked on such a chip (hawking)"
        check "$(yes_if "grep -qE '\"(Core 1|Cores 1|P1|E1)' '$OUT/tree.txt'")" "the Processors page shows its core tiles"
        return
    fi
    y1=$(y 'label:P1'); y8=$(y 'label:P8')
    check "$(yes_if "[ -n '$y1' ] && [ '$y1' = '$y8' ]")" "the eight Performance cores stand in one row (P1 at y $y1, P8 at y $y8)"
    pid=$(vctl windows | grep '"vergence-hw"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
