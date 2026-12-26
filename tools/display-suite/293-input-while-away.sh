# A viewer whose screen went sees a picture that stands still: what it types
# then reaches nothing, but what it held down is let go of. Its first input
# still wakes the screens.
scenario() {
    headless "1280x800 300x188@60" "1280x800 300x188@60" || { check 0 "headless session"; return; }
    run=$(dirname "$VCTL_SOCKET")
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    edit_line() { vctl windows | grep '"vergence-edit"' | head -1; }
    i=0; while [ -z "$(edit_line)" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 1
    [ -n "$(edit_line)" ] || { check 0 "Edit opened"; return; }
    vctl move "$(edit_line | cut -d' ' -f1)" 100 100 >/dev/null
    sleep 0.6
    set -- $(edit_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null
    vctl press >/dev/null; vctl release >/dev/null
    sleep 0.3
    # Shift is held when the screen goes, and let go of while it is away.
    env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 1280x800 --frames 1 --seconds 30 --name Viewer --screen MEM-2 \
        --script "type start; down 42; wait 3000; type bad; up 42; wait 3000; type ok; wait 3000; type z; wait 2000" \
        -- "$TARGET/vergence-remote" > "$OUT/probe.txt" 2>&1 &
    p=$!
    i=0; while ! vctl tree | grep -q start && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "vctl tree | grep -q start")" "the viewer types into the window with the keyboard"
    sleep 0.5
    vctl screen remove MEM-2 >/dev/null
    sleep 4
    vctl screen add --fake 1280x800 300x188 --as MEM-2 >/dev/null
    i=0; while ! vctl tree | grep -q 'start.*ok' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    vctl tree > "$OUT/tree.txt"
    check "$(yes_if "grep -q startok '$OUT/tree.txt'")" "nothing typed while it was away; typing goes on after, Shift let go of"
    sleep 0.5
    vctl energy screens-off >/dev/null
    vctl screen remove MEM-2 >/dev/null
    sleep 0.5
    check "$(yes_if "vctl energy | grep -q 'screens off'")" "the screens are off"
    sleep 3.5
    vctl energy | sed 's/^/  .. /'
    check "$(yes_if "vctl energy | grep -q 'screens on'")" "a key of the viewer's wakes them"
    vctl tree > "$OUT/tree2.txt"
    check "$(yes_if "grep -q startok '$OUT/tree2.txt' && ! grep -q startokz '$OUT/tree2.txt'")" "and types nothing, its screen still away"
    kill $p 2>/dev/null; wait $p 2>/dev/null
}
