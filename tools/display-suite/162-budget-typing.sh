# Perception milestone 1, step 2: a typed character is shown within two
# frames (the budget, accepted 2026-12-14), in Edit and in Terminal, input
# to the VBlank that showed it. The median is held to two frames; the 95th
# percentile to three: the suite runs eight sessions at once on one GPU (a
# person's machine runs one), where Edit's 95th was seen at 35.4 ms once in
# two full runs while its median stayed under 27.
#
# Typed a key at a time, 50-110 ms apart at random, as a person types: each
# key comes at another point of the screen's frame, so the median and 95th
# are of many. (`vctl type` with the whole line sends every key at once:
# all shown in one frame, a run was one sample, passing or failing on where
# that one fell.)
type_slowly() {
    s=$1
    while [ -n "$s" ]; do
        c=${s%"${s#?}"} s=${s#?}
        vctl type "$c" >/dev/null
        sleep "$(awk -v seed="$(date +%N)" 'BEGIN { srand(seed); printf "%.3f", 0.05 + rand() * 0.06 }')"
    done
}

scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    frame=16.7
    two=$(awk -v f=$frame 'BEGIN { print 2 * f }') three=$(awk -v f=$frame 'BEGIN { print 3 * f }')
    d=$OUT/f; rm -rf "$d"; mkdir -p "$d"; : > "$d/notes.txt"
    vctl spawn "$TARGET/vergence-edit $d/notes.txt" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    vctl focus "$(app_index vergence-edit)" >/dev/null; sleep 0.5
    vctl latency reset >/dev/null
    type_slowly "thequickbrownfoxjumpsoverthelazydogpackmybox"; sleep 1
    vctl latency > "$OUT/latency.txt"
    n=$(latency_of vergence-edit key count) p50=$(latency_of vergence-edit key p50) p95=$(latency_of vergence-edit key p95)
    check "$(yes_if "[ '${n:-0}' -ge 40 ] 2>/dev/null && below '$p50' $two && below '$p95' $three")" \
        "Edit: typed characters shown within two frames (median ${p50:-?} ms, 95th ${p95:-?} ms, $n keys)"
    vctl spawn "$TARGET/vergence-term" >/dev/null
    wait_for 10 win_up vergence-term; sleep 2
    vctl focus "$(app_index vergence-term)" >/dev/null; sleep 0.5
    vctl latency reset >/dev/null
    type_slowly "echothequickbrownfoxjumps"; sleep 1
    vctl latency > "$OUT/latency.txt"
    n=$(latency_of vergence-term key count) p50=$(latency_of vergence-term key p50) p95=$(latency_of vergence-term key p95)
    check "$(yes_if "[ '${n:-0}' -ge 20 ] 2>/dev/null && below '$p50' $two && below '$p95' $three")" \
        "Terminal: typed characters shown within two frames (median ${p50:-?} ms, 95th ${p95:-?} ms, $n keys)"
}
