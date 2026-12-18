# A screen larger than H.264 takes (5120 x 2880: openh264 and most
# graphics chips stop at 4096 x 2304) is recorded smaller, its shape kept,
# rather than failing with "no H.264 encoder"; a part of it at the same
# scale. Without GStreamer's encoders: skipped.
recorded() {
    j=0
    while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 40 ]; do sleep 0.2; j=$((j + 1)); done
}
stopped() {
    vctl record stop >/dev/null
    j=0
    while vctl record | grep -q '^recording' && [ $j -lt 60 ]; do sleep 0.2; j=$((j + 1)); done
}

scenario() {
    headless "5120x2880 600x340@60" || { check 0 "headless session"; return; }
    sleep 2
    vids=$HEADLESS_HOME/Videos/"Screen Recordings"
    rm -rf "$HEADLESS_HOME/Videos"
    out=$(vctl record start screen MEM-1 compatible)
    echo "  .. $out"
    check "$(yes_if "printf '%s\n' \"\$out\" | grep -q 'MEM-1 4096x2304'")" "a 5K screen is recorded at 4096x2304"
    recorded
    status=$(vctl record)
    echo "  .. $status"
    if echo "$status" | grep -q "failed: this system has no"; then
        echo "  .. no encoder here: skipped"
        return
    fi
    check "$(yes_if "printf '%s\n' \"\$status\" | grep -q ' by '")" "the H.264 encoder takes it ($status)"
    pattern Big || { check 0 "the test pattern"; return; }
    move Big 300 200
    sleep 1.5
    stopped
    done_line=$(vctl record)
    echo "  .. $done_line"
    check "$(yes_if "printf '%s\n' \"\$done_line\" | grep -q 'last: saved'")" "saved"
    file=$(ls "$vids"/*/'Screen Recording '*.mp4 2>/dev/null | head -1)
    if command -v gst-discoverer-1.0 >/dev/null && [ -n "$file" ]; then
        gst-discoverer-1.0 "$file" > "$OUT/discover.txt" 2>&1
        check "$(yes_if "grep -qi 'width: 4096' '$OUT/discover.txt' && grep -qi 'height: 2304' '$OUT/discover.txt'")" "the file is 4096x2304"
    fi
    # A part bigger than H.264 takes at the screen's pixels: the same scale.
    out=$(vctl record start area 0 0 2400 1400 compatible)
    echo "  .. $out"
    check "$(yes_if "printf '%s\n' \"\$out\" | grep -qE 'MEM-1 [0-9]+x[0-9]+' && ! printf '%s\n' \"\$out\" | grep -qi fail")" "a large part of it starts too"
    recorded
    status=$(vctl record)
    echo "  .. $status"
    check "$(yes_if "printf '%s\n' \"\$status\" | grep -q ' by '")" "and the encoder takes it"
    stopped
    check "$(yes_if "vctl record | grep -q 'last: saved'")" "saved"
}
