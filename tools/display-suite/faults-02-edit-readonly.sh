# Edit and a file in a read-only folder (hostile input milestone 1, B3):
# Edit sees it on opening and says so before anything is typed (the text
# read-only, nothing to lose); a save asked anyway leaves the file as it
# was, and Edit answering.
prepare() {
    echo "first words" > "$FAULTS/readonly/notes.txt"
}
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    f=$FAULTS/readonly/notes.txt
    sum=$(sha256sum < "$f")
    vctl spawn "$TARGET/vergence-edit $f" >/dev/null
    wait_for 10 win_up vergence-edit
    vctl focus "$(vctl windows | grep '"vergence-edit"' | head -1 | cut -d' ' -f1)" >/dev/null
    vctl key ctrl+End >/dev/null
    vctl type " added words" >/dev/null; sleep 0.5
    vctl key ctrl+s >/dev/null; sleep 1.5
    app_tree vergence-edit > "$OUT/edit.tree.txt"
    check "$(yes_if "says vergence-edit 'open read-only|can read this file but not change'")" "said at once: read-only"
    check "$(yes_if "grep -q 'read-only' '$OUT/edit.tree.txt'")" "the text is read-only (nothing typed to lose)"
    check "$(yes_if "[ \"\$(sha256sum < '$f')\" = '$sum' ]")" "the file on disk is as it was"
    check "$(yes_if "responds vergence-edit")" "Edit keeps answering"
}
