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

    # Full again, with no room for a new list either: an answer is kept all the same.
    echo "plain words" > "$OUT/plain.txt"
    vctl spawn "$run $OUT/plain.txt" >/dev/null; sleep 1.5
    vctl focus "$(app_index vergence-edit)" >/dev/null
    vctl type "unwanted-" >/dev/null
    check "$(yes_if "wait_for 5 kept unwanted")" "a second document's change is kept"
    sleep 1
    dd if=/dev/zero of="$FAULTS/full/filler" bs=4k 2>/dev/null
    vctl key ctrl+w >/dev/null
    asks() { vctl windows | grep -q '"Save changes'; }
    wait_for 5 asks
    q=$(vctl windows | grep '"Save changes' | head -1 | cut -d' ' -f1)
    n=$(vctl find "* > button:Don't save" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$q" "$n" press >/dev/null
    check "$(yes_if "wait_for 5 not kept unwanted")" "Don't save, the disk full: its copy goes"
    check "$(yes_if "kept now")" "and the other document's stays"
    kill -9 $(spgrep -x vergence-edit); wait_for 5 not win_up vergence-edit
    vctl spawn "$run" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    app_tree vergence-edit > "$OUT/after.tree.txt"
    check "$(yes_if "grep -q 'now-' '$OUT/after.tree.txt' && ! vctl windows | grep -q unwanted && ! kept unwanted")" "after a crash that one comes back, the other does not"
    rm -f "$FAULTS/full/filler"
    kill -9 $(spgrep -x vergence-edit)
}
