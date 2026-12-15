# Perception milestone 1, step 2: a press on a toolkit button changes what
# is seen within 100 ms (the budget): Calculator's 7, pressed ten times
# with the pointer, timed from the press to the VBlank that showed it.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-calc" >/dev/null
    wait_for 10 win_up vergence-calc; sleep 1
    c=$(app_index vergence-calc)
    set -- $(app_geo vergence-calc)
    wx=$1 wy=$2
    set -- $(vctl tree "$c" | grep 'button "7"' | head -1 | sed -E 's/.* at ([0-9]+),([0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/')
    check "$(yes_if "[ -n '${4:-}' ]")" "Calculator's 7 found"
    [ -n "${4:-}" ] || return
    vctl pointer $((wx + $1 + $3 / 2)) $((wy + $2 + $4 / 2)) >/dev/null; sleep 0.3
    vctl latency reset >/dev/null
    k=0
    while [ $k -lt 10 ]; do vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.15; k=$((k + 1)); done
    sleep 0.5
    vctl latency > "$OUT/latency.txt"
    n=$(latency_of vergence-calc press count) p95=$(latency_of vergence-calc press p95)
    check "$(yes_if "[ '${n:-0}' -ge 10 ] 2>/dev/null && below '$p95' 100")" \
        "a button press seen within 100 ms (95th: ${p95:-?} ms, $n presses)"
    check "$(yes_if "app_tree vergence-calc | grep -q '7777777777'")" "the presses did what they do (7777777777)"
}
