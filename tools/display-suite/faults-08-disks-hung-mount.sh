# Disks beside a mount that never answers (hostile input milestone 1, B3):
# the audit read that Disks reads everything on the window's thread every
# five seconds (main.rs:576); a dead network mount would hold its window.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$FAULTS/full=hang $TARGET/vergence-disks" >/dev/null
    wait_for 10 win_up vergence-disks
    check "$(yes_if "win_up vergence-disks")" "a window is shown"
    sleep 6
    check "$(yes_if "responds vergence-disks")" "Disks keeps answering"
}
