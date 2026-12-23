# A settings window with pages (AlbumWall's) opens as tall as its pages
# want, whatever short height an older one left behind, and after its
# corner is dragged opens again at that size, also from a new start of
# the app.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    kept=$HEADLESS_HOME/.local/state/vergence/settings-windows.toml
    mkdir -p "${kept%/*}"
    printf '"vergence-albumwall" = "800x400"\n' >"$kept"
    size() { vctl windows | grep -F '"AlbumWall Settings"' | head -1 | sed -E 's/.*width: ([0-9]+), height: ([0-9]+) \}.*/\1x\2/'; }
    place() { vctl windows | grep -F '"AlbumWall Settings"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    start() {
        vctl spawn "sh -c 'echo \$\$ >$OUT/pid; exec env VERGENCE_SOUND_OFF=pace $TARGET/vergence-albumwall'" >/dev/null
        wait_for 10 win_up vergence-albumwall; sleep 1.5
    }
    open() {
        vctl focus "$(vctl windows | grep vergence-albumwall | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.3
        vctl key ctrl+, >/dev/null
        wait_for 8 win_up "AlbumWall Settings"; sleep 1
    }
    shut() {
        vctl focus "$(win_index "AlbumWall Settings")" >/dev/null; sleep 0.3
        vctl key Escape >/dev/null; sleep 1
    }
    start; open
    check "$(yes_if "[ '$(size)' = 800x640 ]")" "opens 800 by 640, not at the short height kept before ($(size))"
    shot MEM-1 first >/dev/null
    set -- $(place)
    vctl pointer $(($1 + $3 + 1)) $(($2 + $4 + 1)) >/dev/null; sleep 0.3
    vctl press left >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 + 31)) $(($2 + $4 + 41)) >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 + 61)) $(($2 + $4 + 81)) >/dev/null; sleep 0.3
    vctl release left >/dev/null; sleep 1
    big=$(size)
    check "$(yes_if "[ '$big' != 800x640 ]")" "its corner dragged: $big"
    shut
    check "$(yes_if "! win_up 'AlbumWall Settings'")" "Escape closes it"
    open
    check "$(yes_if "[ '$(size)' = '$big' ]")" "opened again: the size it was left at ($(size))"
    # The app closed with its settings open, then started again.
    vctl focus "$(vctl windows | grep '"AlbumWall"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.3
    kill "$(cat "$OUT/pid")"; sleep 1.5
    start; open
    check "$(yes_if "[ '$(size)' = '$big' ]")" "from a new start: the same size ($(size))"
    shot MEM-1 again >/dev/null
    kill "$(cat "$OUT/pid")"; sleep 0.5
}
