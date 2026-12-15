# Close-Up saving a cropped copy to a full disk (hostile input milestone 1,
# B3): Save a Copy fails for want of room; it must be said in the window,
# the original left as it was, no half-written copy left beside it.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    helper=$TARGET/vergence-decode
    f=$FAULTS/full/photo.jpg
    "$helper" < "$ROOT/docs/screenshots/desktop.jpg" | "$helper" --jpeg=90 | cat > "$f"
    sum=$(sha256sum < "$f")
    dd if=/dev/zero of="$FAULTS/full/filler" bs=4k 2>/dev/null
    vctl spawn "env PATH=$TARGET:/usr/bin:/bin $TARGET/vergence-closeup $f" >/dev/null
    wait_for 10 win_up vergence-closeup
    cu=$(vctl windows | grep '"vergence-closeup"' | head -1 | cut -d' ' -f1)
    vctl focus "$cu" >/dev/null; sleep 1
    # Crop to the middle half (C, then Enter keeps the part it marks).
    vctl key c >/dev/null; sleep 0.5
    vctl key Return >/dev/null; sleep 0.8
    node=$(app_tree vergence-closeup | sed -n 's/^ *#\([0-9]*\) button "Save a Copy" .*/\1/p' | head -1)
    check "$(yes_if "[ -n '$node' ]")" "cropped: Save a Copy is offered"
    [ -n "$node" ] && vctl act "$cu" "$node" press >/dev/null
    sleep 2
    app_tree vergence-closeup > "$OUT/closeup.tree.txt"
    check "$(yes_if "says vergence-closeup 'could not|couldn.t|not saved|no space|full'")" "the failure is said in the window"
    check "$(yes_if "[ \"\$(sha256sum < '$f')\" = '$sum' ]")" "the original is as it was"
    check "$(yes_if "[ ! -e '$FAULTS/full/photo (edited).jpg' ]")" "no half-written copy left beside it"
    check "$(yes_if "responds vergence-closeup")" "Close-Up keeps answering"
}
