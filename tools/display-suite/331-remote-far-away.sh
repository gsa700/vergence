# A viewer far away: several frames are on their way at once, so the time
# there and back (60 ms here, for this viewer's own traffic) does not set the
# frame rate: one at a time gave 16 a second at the most. A view is drawn only
# when its viewer can take a frame; one that stands still is not drawn for,
# and has what changed meanwhile once it goes on.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    run=$(dirname "$VCTL_SOCKET")
    pattern Far || { check 0 "the test pattern"; return; }
    stir() { i=0; while [ $i -lt "$1" ]; do vctl move "$(win_index Far)" $((100 + i % 20 * 30)) 150 >/dev/null; sleep 0.01; i=$((i + 1)); done; }
    drawn() { vctl remote list | sed -n 's/.* frames //p' | head -1; }
    got() { grep -c '^frame ' "$OUT/probe.txt"; }
    env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 1280x720 --frames 100000 --seconds 90 --name Far \
        -- python3 "$ROOT/tools/display-suite/slow-link.py" 1000 60 "$TARGET/vergence-remote" > "$OUT/probe.txt" 2>&1 &
    p=$!
    wait_for 10 grep -q '^frame ' "$OUT/probe.txt"
    stir 100
    a=$(got) d=$(drawn) t0=$(date +%s%N)
    stir 200
    b=$(got) e=$(drawn) t1=$(date +%s%N)
    fps=$(((b - a) * 1000000000 / (t1 - t0)))
    check "$(yes_if "[ $fps -ge 20 ]")" "60 ms away: $fps frames a second"
    check "$(yes_if "[ $((e - d)) -le $((b - a + 12)) ]")" "drawn no more often than sent ($((e - d)) drawn, $((b - a)) came)"
    # The viewer stands still: what is on its way fills up, then no more is drawn.
    kill -STOP $p
    stir 100
    d=$(drawn); stir 100; e=$(drawn)
    check "$(yes_if "[ '$d' = '$e' ]")" "a viewer that stands still is not drawn for ($((e - d)) drawn)"
    sleep 1.5
    d=$(drawn); kill -CONT $p; sleep 1.5; e=$(drawn)
    check "$(yes_if "[ $((e - d)) -ge 1 ]")" "going on, it has what changed meanwhile ($((e - d)) drawn, with nothing moving)"
    a=$(got); stir 60; b=$(got)
    check "$(yes_if "[ $((b - a)) -ge 10 ]")" "and follows again ($((b - a)) frames)"
    vctl tile-action remote end >/dev/null
    wait $p
}
