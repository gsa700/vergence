# File Viewer opening a folder on a network mount that never answers
# (hostile input milestone 1, B3; vergence-faults' hang): the audit read
# that folders are read on the window's thread (tab.rs:122). The window
# must keep answering, and say it is waiting.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    nfs=$FAULTS/gone/nfs
    mkdir -p "$nfs"
    vctl spawn "env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$nfs=hang $TARGET/vergence-files $nfs" >/dev/null
    wait_for 10 win_up vergence-files
    sleep 1
    check "$(yes_if "vctl windows | grep -q '\"vergence-files\"'")" "a window is shown"
    check "$(yes_if "responds vergence-files")" "File Viewer keeps answering"
    app_tree vergence-files > "$OUT/files.tree.txt"
    check "$(yes_if "says vergence-files 'reading|waiting|not answering|loading'")" "it says it is waiting for the folder"
}
