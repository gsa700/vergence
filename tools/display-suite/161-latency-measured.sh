# Perception milestone 1, step 1: the server times each input to the frame
# that showed its answer. Keys typed into Edit (a toolkit app on bus 70: it
# says what each picture answers) are timed and not guessed; `vctl latency`
# reports them per app and kind; `vctl latency reset` starts afresh.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    d=$OUT/files
    rm -rf "$d"; mkdir -p "$d"
    : > "$d/notes.txt"
    vctl spawn "$TARGET/vergence-edit $d/notes.txt" >/dev/null
    wait_for 10 win_up vergence-edit
    vctl focus "$(vctl windows | grep '"vergence-edit"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 1
    vctl latency reset >/dev/null
    check "$(yes_if "vctl latency | grep -q 'nothing timed yet'")" "reset: nothing timed"
    vctl type "hello world" >/dev/null; sleep 1
    vctl latency > "$OUT/latency.txt"
    cat "$OUT/latency.txt"
    # app kind count p50 p95 worst guessed
    set -- $(grep '^vergence-edit  *key ' "$OUT/latency.txt") x x x x x x x
    count=$3 worst=$6 guessed=$7
    check "$(yes_if "[ '$count' -ge 10 ] 2>/dev/null")" "Edit's key presses are timed ($count of 11)"
    check "$(yes_if "[ '$guessed' = 0 ]")" "told by the toolkit, none guessed ($guessed)"
    check "$(yes_if "awk -v w='$worst' 'BEGIN { exit !(w > 0 && w < 1000) }'")" "the times are times (worst $worst ms)"
}
