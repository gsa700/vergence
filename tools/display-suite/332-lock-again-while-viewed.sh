# A second screen in memory that is being viewed, locked twice: each lock is
# shown on every screen. Only its view is drawn while unlocked, so at the
# second lock the screen still holds the first one's picture; with nothing
# changed no frame came of it, and what waits for the lock (sleep) waited on.
scenario() {
    headless "1920x1080 531x299@60" "1280x800 338x211@60" || { check 0 "headless session"; return; }
    run=$(dirname "$VCTL_SOCKET")
    vctl pointer 300 300 >/dev/null
    env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 1280x800 --frames 100000 --seconds 60 --name Viewer \
        --screen MEM-2 -- "$TARGET/vergence-remote" > "$OUT/probe.txt" 2>&1 &
    p=$!
    wait_for 10 grep -q '^frame ' "$OUT/probe.txt"
    shown() { grep -c 'lock: shown on every screen' "$HEADLESS/server.log"; }
    for n in 1 2 3; do
        a=$(shown)
        vctl lock now >/dev/null
        sleep 1.5
        b=$(shown)
        check "$(yes_if "vctl lock | grep -q '^locked' && [ $((b - a)) -eq 1 ]")" "lock $n: shown on every screen"
        vctl lock test-unlock >/dev/null
        sleep 1
    done
    vctl tile-action remote end >/dev/null
    wait $p
}
