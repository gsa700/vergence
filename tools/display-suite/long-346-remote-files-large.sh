# One file of 5 GB through the Remote window, each way (remote files milestone 1,
# step 5): past what 32 bits can count. Not in the full run: it wants 15 GB of
# disk and minutes. By name: `run.sh long-346`. The two sessions are
# remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair large-test || return
    here=$base/here there=$base/there back=$base/back
    mkdir -p "$here" "$back"
    on_far "mkdir -p '$there'"
    head -c 5000000000 /dev/urandom >"$here/large"
    want=$(sums "$here")
    # The memory of each part, at its most: what is carried is never held whole.
    peak() { for p in $(pgrep -u "$(id -u)" -f "^$TARGET/vergence-(files|remote|remote-viewer|server)( |\$)"); do sed -n 's/^VmHWM:[^0-9]*\([0-9]*\) kB/\1/p' "/proc/$p/status" 2>/dev/null; done | sort -n | tail -1; }
    now() { date +%s; }
    viewer

    show_here "$here"; key ctrl+a 0.4; key ctrl+c
    show_there "$there"; key ctrl+v 0; t=$(now)
    until_ 10 carrying; sleep 3; shot MEM-1 going >/dev/null
    until_ 300 '! carrying'; t=$(($(now) - t))
    check "$(yes_if "[ \"\$(far_sums '$there')\" = \"$want\" ]")" "5 GB arrive there whole ($t s, about $((5000 / (t + 1))) MB a second)"
    rm -rf "${here:?}/large"
    go vergence-remote-viewer; key ctrl+a 0.6; key ctrl+c 1
    show_here "$back"; key ctrl+v 0; t=$(now)
    until_ 10 carrying; until_ 300 '! carrying'; t=$(($(now) - t))
    check "$(yes_if "[ \"\$(sums '$back')\" = \"$want\" ]")" "and come back whole ($t s, about $((5000 / (t + 1))) MB a second)"
    m=$(peak)
    check "$(yes_if "[ ${m:-9999999} -lt 700000 ]")" "nothing held them in memory (the most: $((m / 1024)) MB)"
    rm -rf "${base:?}/back"; on_far "rm -rf '$there'"
    pair_ends
}
