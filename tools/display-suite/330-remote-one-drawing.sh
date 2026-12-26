# A session with no monitors that is being viewed is drawn once a frame, for
# its viewer: the screen in memory, which nobody sees, is left out (the frame
# times say how many elements it was drawn from). The viewer's picture still
# follows what moves, a screenshot still has the whole screen, and the screen
# is drawn again once the viewer has gone.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    run=$(dirname "$VCTL_SOCKET")
    pattern Once || { check 0 "the test pattern"; return; }
    stir() { i=0; while [ $i -lt "$1" ]; do vctl move "$(win_index Once)" $((100 + i % 20 * 30)) 150 >/dev/null; sleep 0.05; i=$((i + 1)); done; }
    # The most elements the screen was drawn from, in the reports after line $1.
    most() { tail -n +"$(($1 + 1))" "$HEADLESS/server.log" | sed -nE 's/.*frames MEM-1:.* up to ([0-9]+) elements.*/\1/p' | sort -n | tail -1; }
    lines() { wc -l < "$HEADLESS/server.log"; }
    touch "$run/vergence-frame-times"
    sleep 1.2
    at=$(lines); stir 60
    n=$(most "$at")
    check "$(yes_if "[ '${n:-0}' -gt 0 ]")" "with no viewer the screen is drawn (${n:-no report} elements)"
    env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 1920x1080 --frames 100000 --seconds 60 --name Viewer \
        -- "$TARGET/vergence-remote" > "$OUT/probe.txt" 2>&1 &
    p=$!
    wait_for 10 grep -q '^frame ' "$OUT/probe.txt"
    # Past the report that still counts frames from before the viewer.
    stir 60
    at=$(lines); f0=$(grep -c '^frame ' "$OUT/probe.txt"); stir 70
    n=$(most "$at"); f1=$(grep -c '^frame ' "$OUT/probe.txt")
    check "$(yes_if "[ '${n:-none}' = 0 ]")" "viewed, only the view is drawn (the screen from ${n:-no report} elements)"
    check "$(yes_if "[ $((f1 - f0)) -ge 30 ]")" "the viewer's picture follows what moves ($((f1 - f0)) frames)"
    s=$(shot MEM-1 viewed)
    check "$(yes_if "[ -s '$s' ] && [ \$(wc -c < '$s') -gt 20000 ]")" "a screenshot while viewed has the screen"
    vctl tile-action remote end >/dev/null
    wait $p
    stir 60
    at=$(lines); stir 60
    n=$(most "$at")
    check "$(yes_if "[ '${n:-0}' -gt 0 ]")" "the viewer gone, the screen is drawn again (${n:-no report} elements)"
    rm -f "$run/vergence-frame-times"
}
