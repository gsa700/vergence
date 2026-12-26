# Edit's copies of unsaved work and a full disk: with no room for the newest
# copy, the one from before stays, and a start after a crash brings that back.
# What Edit keeps is on a disk of its own here, filled after the first words
# were kept.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    state=$FAULTS/full/state
    run="env XDG_STATE_HOME=$state $TARGET/vergence-edit"
    vctl spawn "$run" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    vctl focus "$(app_index vergence-edit)" >/dev/null
    vctl type "the first words" >/dev/null
    kept() { cat "$state"/vergence/edit/text-* 2>/dev/null | grep -q "$1"; }
    wait_for 5 kept "the first words"
    check "$(yes_if "kept 'the first words'")" "the first words are kept"
    dd if=/dev/zero of="$FAULTS/full/filler" bs=4k 2>/dev/null
    vctl type " and more" >/dev/null; sleep 3
    check "$(yes_if "kept 'the first words'")" "the disk full, the copy from before is still there"
    check "$(yes_if "responds vergence-edit")" "Edit keeps answering"
    kill -9 $(spgrep -x vergence-edit); wait_for 5 not win_up vergence-edit
    vctl spawn "$run" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    app_tree vergence-edit > "$OUT/edit.tree.txt"
    check "$(yes_if "grep -q 'the first words' '$OUT/edit.tree.txt'")" "after a crash the first words come back"
    # Room again: the next change is kept.
    rm -f "$FAULTS/full/filler"
    vctl focus "$(app_index vergence-edit)" >/dev/null
    vctl type "now-" >/dev/null
    wait_for 5 kept "now"
    check "$(yes_if "kept now")" "room again: what is typed is kept"
    kill -9 $(spgrep -x vergence-edit)
}
