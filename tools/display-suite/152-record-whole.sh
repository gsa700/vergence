# A 5K screen is recorded at its own pixels where the encoder Best
# available chooses takes them on the graphics chip (HEVC on kepler's
# Radeon), else at most H.264's 4096 x 2304 (as 147). The server asks the
# helper (--fit) the first time and remembers: the first recording may be
# the smaller while it asks, the next is whole. Without GStreamer's
# encoders: skipped.

# Until the recording has run a second: its encoder chosen (' by ') is not
# yet a picture in the file, and one stopped at once (12 ms after the helper
# was ready, under -j 8) saved no video at all.
recorded() {
    j=0
    while vctl record | grep -q '^recording' && ! vctl record | grep -qE ' by .*, [1-9][0-9]*\.[0-9] s' \
        && [ $j -lt 50 ]; do
        sleep 0.2
        j=$((j + 1))
    done
}
stopped() {
    vctl record stop >/dev/null
    j=0
    while vctl record | grep -q '^recording' && [ $j -lt 60 ]; do sleep 0.2; j=$((j + 1)); done
}

scenario() {
    headless "5120x2880 600x340@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    # What this machine's encoders say, asked of the helper directly.
    fit=$("$TARGET/vergence-record" --fit 5120 2880 best 2>/dev/null)
    echo "  .. the helper: $fit"
    case "$fit" in full*) want=5120x2880 ;; *) want=4096x2304 ;; esac
    out=$(vctl record start screen MEM-1)
    echo "  .. first: $out"
    recorded
    if vctl record | grep -q "failed: this system has no"; then
        echo "  .. no encoder here: skipped"
        return
    fi
    stopped
    # The answer is in by now (a second or two, cold); the next is sized by it.
    sleep 3
    out=$(vctl record start screen MEM-1)
    echo "  .. second: $out"
    check "$(yes_if "printf '%s\n' \"\$out\" | grep -q 'MEM-1 $want'")" "the next recording is $want, as the encoder takes ($fit)"
    recorded
    status=$(vctl record)
    # Evaluated by yes_if as written: the status holds an apostrophe
    # ("the server's thread") once it has run.
    check "$(yes_if 'printf "%s\n" "$status" | grep -q " by "')" "and it records ($status)"
    stopped
    last=$(vctl record | sed -n 's/.*saved \(.*\) ([0-9.]* s.*/\1/p')
    if command -v gst-discoverer-1.0 >/dev/null && [ -n "$last" ]; then
        dims=$(gst-discoverer-1.0 "$last" 2>/dev/null | awk '/Width:/ { w = $2 } /Height:/ { h = $2 } END { print w "x" h }')
        check "$(yes_if "[ '$dims' = '$want' ]")" "the file is $want ($dims)"
    fi
}
