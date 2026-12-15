# Edit saving to a full disk (hostile input milestone 1, B3): the save
# fails, and Edit says so in its window, keeps answering, keeps what was
# typed, and leaves the file on disk as it was.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    f=$FAULTS/full/notes.txt
    echo "first words" > "$f"
    sum=$(sha256sum < "$f")
    # The disk filled to the last byte.
    dd if=/dev/zero of="$FAULTS/full/filler" bs=4k 2>/dev/null
    vctl spawn "$TARGET/vergence-edit $f" >/dev/null
    wait_for 10 win_up vergence-edit
    vctl focus "$(vctl windows | grep '"vergence-edit"' | head -1 | cut -d' ' -f1)" >/dev/null
    vctl key ctrl+End >/dev/null
    vctl type " added words" >/dev/null; sleep 0.5
    vctl key ctrl+s >/dev/null; sleep 1.5
    app_tree vergence-edit > "$OUT/edit.tree.txt"
    check "$(yes_if "says vergence-edit 'could not be saved|no space|full'")" "the failure is said in the window"
    check "$(yes_if "[ \"\$(sha256sum < '$f')\" = '$sum' ]")" "the file on disk is as it was"
    check "$(yes_if "grep -q 'added words' '$OUT/edit.tree.txt'")" "what was typed is still there to save elsewhere"
    check "$(yes_if "responds vergence-edit")" "Edit keeps answering"
}
