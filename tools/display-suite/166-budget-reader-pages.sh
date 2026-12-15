# Perception milestone 1, step 4: a fast scroll in Reader never shows a
# blank page. The pages ahead of the motion are drawn before they come
# into sight (three the way the view moves, one the other way): flung down
# the whitepaper and back up, 10 notches every 50 ms, no page is in sight
# without its picture for more than a frame (Reader says each with
# VERGENCE_FRAME_TIMES), and each notch is still answered within 100 ms.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/reader-places" "$HEADLESS_HOME/.local/state/vergence/reader-session"
    d=$OUT/f; rm -rf "$d"; mkdir -p "$d"; cp "$ROOT/docs/Vergence-Whitepaper.pdf" "$d/paper.pdf"
    vctl spawn "env VERGENCE_FRAME_TIMES=1 $TARGET/vergence-reader $d/paper.pdf" >/dev/null
    wait_for 10 win_up vergence-reader; sleep 2
    set -- $(app_geo vergence-reader) 0 0 0 0
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.3
    vctl latency reset >/dev/null
    for way in 10 -10; do
        i=0; while [ $i -lt 30 ]; do vctl wheel $way >/dev/null; sleep 0.05; i=$((i + 1)); done
        sleep 1
    done
    vctl latency > "$OUT/latency.txt"
    grep "reader-times: .* blank in sight" "$HEADLESS/server.log" | sed 's/.*  //' > "$OUT/blank.txt"
    n=$(latency_of vergence-reader scroll count) p95=$(latency_of vergence-reader scroll p95)
    long=$(awk '$(NF - 1) + 0 > 17 { n++ } END { print n + 0 }' "$OUT/blank.txt")
    check "$(yes_if "[ '${n:-0}' -ge 50 ] 2>/dev/null && below '$p95' 100")" \
        "each notch answered within 100 ms (95th ${p95:-?} ms, $n notches)"
    check "$(yes_if "[ '$long' -eq 0 ]")" \
        "no page blank in sight longer than a frame ($long of $(wc -l < "$OUT/blank.txt") pages seen blank)"
}
