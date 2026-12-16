# System Monitor beside a mount that never answers (hostile input milestone
# 1, B3): the audit read that `df` runs on the window's thread every five
# seconds (main.rs 378-428), so a dead network mount would hold the window.
# vergence-faults makes the fault place's full/ (a mount df asks about)
# hang, in System Monitor and the df it starts.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$FAULTS/full=hang $TARGET/vergence-hw" >/dev/null
    wait_for 10 win_up vergence-hw
    # Past its first df and the next.
    sleep 7
    check "$(yes_if "responds vergence-hw")" "System Monitor keeps answering"
}
