# Perception milestone 1, step 2: a list scrolled with the wheel answers
# each notch within 100 ms and misses no frame while it moves (the
# budgets): File Viewer over a folder of 400 files, twenty notches.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    d=$OUT/many; rm -rf "$d"; mkdir -p "$d"
    i=0; while [ $i -lt 400 ]; do : > "$d/file-$i.txt"; i=$((i + 1)); done
    vctl spawn "$TARGET/vergence-files $d" >/dev/null
    wait_for 10 win_up vergence-files; sleep 1.5
    set -- $(app_geo vergence-files)
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.3
    vctl latency reset >/dev/null
    k=0; while [ $k -lt 20 ]; do vctl wheel 1 >/dev/null; sleep 0.05; k=$((k + 1)); done
    sleep 1
    vctl latency > "$OUT/latency.txt"
    n=$(latency_of vergence-files scroll count) p95=$(latency_of vergence-files scroll p95)
    check "$(yes_if "[ '${n:-0}' -ge 15 ] 2>/dev/null && below '$p95' 100")" \
        "each wheel notch answered within 100 ms (95th: ${p95:-?} ms, $n notches)"
    m=$(missed_of vergence-files)
    check "$(yes_if "[ '$m' = 0 ]")" "no frame missed while the list moved ($m)"
}
