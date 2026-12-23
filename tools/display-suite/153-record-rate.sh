# Recording milestone 2, step 1: a recording costs the server's own thread
# little, so the desktop keeps drawing while one runs. A window dragged
# without pause on a 2560 x 1440 screen: pictures are read back from the
# GPU while the next frames draw and copied on the recording's own thread,
# so the server spends a few milliseconds a picture (about 50 at 5K before)
# and the file holds the pictures it was said to keep. Without GStreamer's
# encoders: skipped.
scenario() {
    headless "2560x1440 600x340@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    pattern Moving --rich --size 1200 800 || { check 0 "the test pattern"; return; }
    out=$(vctl record start screen MEM-1)
    echo "  .. $out"
    j=0; while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    if vctl record | grep -q "failed: this system has no"; then
        echo "  .. no encoder here: skipped"
        return
    fi
    wi=$(win_index Moving)
    end=$(( $(date +%s) + 5 )); i=0
    while [ "$(date +%s)" -lt $end ]; do
        i=$((i + 1))
        # A new place each time: back and forth between two, the window is
        # often where the last frame had it, and there is no change to take.
        vctl move "$wi" $((100 + i * 37 % 599)) $((100 + i * 23 % 307)) >/dev/null
        [ $((i % 100)) = 0 ] && vctl record | head -1 >> "$OUT/rates.txt"
    done
    status=$(tail -1 "$OUT/rates.txt")
    echo "  .. $(echo "$status" | sed 's/.*s, //')"
    fps=$(echo "$status" | sed -nE 's/.*, ([0-9]+) pictures a second.*/\1/p')
    ms=$(echo "$status" | sed -nE 's/.*\(([0-9.]+) ms each.*/\1/p')
    check "$(yes_if "[ -n '$ms' ] && near '${ms:-99}' 0 8")" "the server's thread: a few milliseconds a picture (${ms:-?} ms)"
    check "$(yes_if "[ '${fps:-0}' -ge 20 ]")" "about 30 pictures kept a second while the window moves (${fps:-?})"
    vctl record stop >/dev/null
    j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
    file=$(find "$HEADLESS_HOME/Videos" -name '*.mp4' -o -name '*.webm' | head -1)
    n=$(gst-launch-1.0 -v filesrc location="$file" ! decodebin ! fakesink silent=false sync=false 2>/dev/null | grep -c "chain")
    echo "  .. $n pictures in the file"
    check "$(yes_if "[ '${n:-0}' -ge 25 ]")" "the file holds them ($n)"
}
