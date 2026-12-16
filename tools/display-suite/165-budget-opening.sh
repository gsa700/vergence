# Perception milestone 1, step 2: the first sign of a slow action within
# 100 ms, however long the work (the budget): Reader with a long PDF and
# Close-Up with a photo show their windows within 100 ms of being started
# (the median of three starts, each a new process), the document or the
# picture coming after.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    d=$OUT/f; rm -rf "$d"; mkdir -p "$d"
    cp "$ROOT/docs/Vergence-Whitepaper.pdf" "$d/paper.pdf"
    cp "$ROOT/docs/screenshots/desktop.jpg" "$d/photo.jpg"
    for app in "vergence-reader $d/paper.pdf" "vergence-closeup $d/photo.jpg"; do
        name=${app%% *}
        times=""
        for k in 1 2 3; do
            n0=$(vctl windows | grep -c "\"$name\"")
            t0=$(date +%s%3N)
            vctl spawn "$TARGET/$app" >/dev/null
            while [ "$(vctl windows | grep -c "\"$name\"")" -le "$n0" ] && [ $(($(date +%s%3N) - t0)) -lt 5000 ]; do
                sleep 0.005
            done
            times="$times $(($(date +%s%3N) - t0))"
            sleep 0.5
            # One window an app: ended (this session's alone), so the next is a start, not a hand-over.
            # (By its path: the kernel's name for "vergence-closeup" is cut at 15 letters.)
            spkill -f "$TARGET/$name"
            i=0; while spgrep -f "$TARGET/$name" >/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
        done
        mid=$(echo $times | tr ' ' '\n' | sort -n | sed -n 2p)
        check "$(yes_if "below '$mid' 100")" "$name: its window within 100 ms (median ${mid} ms of$times)"
    done
}
