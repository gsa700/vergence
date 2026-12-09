# System Monitor reads the machine once a second while its window is seen,
# and not at all while it is not: minimized, its threads sleep until it is
# back (Mind the battery). Counted as the app checker counts being at rest:
# the times its threads gave up the processor of themselves, over five
# seconds, seen, then minimized, then seen again.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    gave_up() { cat /proc/"$1"/task/*/status 2>/dev/null | awk "/^voluntary_ctxt_switches/ { n += \$2 } END { print n + 0 }"; }
    over() { a=$(gave_up "$1"); sleep 5; b=$(gave_up "$1"); echo $((b - a)); }
    vctl spawn "$TARGET/vergence-hw" >/dev/null
    i=0; while ! vctl windows | grep -q "\"vergence-hw\""; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(vctl windows | grep "\"vergence-hw\"" | head -1 | cut -d" " -f1)
    pid=$(vctl windows | grep "\"vergence-hw\"" | head -1 | sed -E "s/.* pid ([0-9]+).*/\1/")
    check "$(yes_if "[ -n \"$pid\" ] && [ -d /proc/$pid ]")" "System Monitor opened"
    seen=$(over "$pid")
    check "$(yes_if "[ \"$seen\" -ge 10 ]")" "seen: it reads the machine (gave up the processor $seen times in 5 s)"
    vctl minimize "$w" >/dev/null; sleep 2.5
    unseen=$(over "$pid")
    check "$(yes_if "[ \"$unseen\" -le 4 ]")" "minimized: at rest ($unseen times in 5 s, at most 4)"
    shot MEM-1 minimized >/dev/null
    vctl restore "$w" >/dev/null; sleep 1.5
    back=$(over "$pid")
    check "$(yes_if "[ \"$back\" -ge 10 ]")" "seen again: it reads again ($back times in 5 s)"
    vctl tree > "$OUT/tree.txt"
    check "$(yes_if "grep -q \"vergence-hw\\|System Monitor\" \"$OUT/tree.txt\"")" "its window is back, with its readings"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
