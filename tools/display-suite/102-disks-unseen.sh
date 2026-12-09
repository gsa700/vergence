# Disks opens on the machine's drives, and asks for them again every five
# seconds only while its window is seen: minimized, its thread sleeps and
# nothing is read (Mind the battery; `zpool` is a program run each time).
# Counted as the app checker counts being at rest: the times its threads
# gave up the processor of themselves, over twelve seconds each. Nothing is
# changed on any drive: the scenario only looks.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    gave_up() { cat /proc/"$1"/task/*/status 2>/dev/null | awk "/^voluntary_ctxt_switches/ { n += \$2 } END { print n + 0 }"; }
    over() { a=$(gave_up "$1"); sleep 12; b=$(gave_up "$1"); echo $((b - a)); }
    vctl spawn "$TARGET/vergence-disks" >/dev/null
    i=0; while ! vctl windows | grep -q "\"vergence-disks\""; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(vctl windows | grep "\"vergence-disks\"" | head -1 | cut -d" " -f1)
    pid=$(vctl windows | grep "\"vergence-disks\"" | head -1 | sed -E "s/.* pid ([0-9]+).*/\1/")
    check "$(yes_if "[ -n \"$pid\" ] && [ -d /proc/$pid ]")" "Disks opened"
    vctl tree > "$OUT/tree.txt"
    check "$(yes_if "[ \"\$(grep -c \"button\\|label\" \"$OUT/tree.txt\")\" -ge 5 ]")" "its window shows the machine's drives (controls and labels in the tree)"
    shot MEM-1 open >/dev/null
    seen=$(over "$pid")
    check "$(yes_if "[ \"$seen\" -ge 2 ]")" "seen: it asks again every five seconds (gave up the processor $seen times in 12 s)"
    vctl minimize "$w" >/dev/null; sleep 6
    unseen=$(over "$pid")
    check "$(yes_if "[ \"$unseen\" -le 1 ]")" "minimized: at rest ($unseen times in 12 s, at most 1)"
    vctl restore "$w" >/dev/null; sleep 1
    back=$(over "$pid")
    check "$(yes_if "[ \"$back\" -ge 2 ]")" "seen again: it asks again ($back times in 12 s)"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
