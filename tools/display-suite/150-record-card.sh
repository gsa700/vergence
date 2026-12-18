# Recording milestone 1, step 5: a saved recording floats as a screenshot
# does, its last picture made small in the corner (a click opens it in the
# Media Player: capture.rs's opener, unit-tested). The thumbnail is the
# saved file's, with the helper's extension, not the .part.
# Without GStreamer's encoders the helper says what is missing: skipped.
scenario() {
    headless "1280x800 300x188@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    pattern Carded || { check 0 "the test pattern"; return; }
    move Carded 100 100
    sleep 0.6
    out=$(vctl record start area 80 80 640 400)
    echo "  .. $out"
    if echo "$out" | grep -q "not installed"; then
        check 0 "the recording helper is built ($out)"
        return
    fi
    j=0
    while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    if vctl record | grep -q "failed: this system has no"; then
        echo "  .. no encoder here: skipped"
        return
    fi
    check "$(yes_if "! vctl record | grep -q '^thumbnail:'")" "no thumbnail while it records"
    move Carded 300 200
    sleep 1.2
    vctl record stop >/dev/null
    j=0
    while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
    sleep 0.8
    status=$(vctl record)
    echo "$status" > "$OUT/status.txt"
    thumb=$(echo "$status" | sed -n 's/^thumbnail: //p')
    check "$(yes_if "printf '%s\n' \"\$thumb\" | grep -qE 'Screen Recording .*\\.(mp4|webm)\$'")" "the saved recording's thumbnail floats ($thumb)"
    check "$(yes_if "[ -f \"$thumb\" ]")" "it is the file that was saved"
    shot MEM-1 card >/dev/null
}
