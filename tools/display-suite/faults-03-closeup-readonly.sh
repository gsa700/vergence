# Close-Up saving a turned photo in a read-only folder (hostile input
# milestone 1, B3): the 2026-12-14 audit read that a failed save goes only
# to stderr (main.rs 1045/1079); here it must be said in the window, the
# file left as it was, Close-Up answering.
prepare() {
    helper=$TARGET/vergence-decode
    "$helper" < "$ROOT/docs/screenshots/desktop.jpg" | "$helper" --jpeg=90 | cat > "$FAULTS/readonly/photo.jpg"
}
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    f=$FAULTS/readonly/photo.jpg
    sum=$(sha256sum < "$f")
    vctl spawn "env PATH=$TARGET:/usr/bin:/bin $TARGET/vergence-closeup $f" >/dev/null
    wait_for 10 win_up vergence-closeup
    cu=$(vctl windows | grep '"vergence-closeup"' | head -1 | cut -d' ' -f1)
    vctl focus "$cu" >/dev/null; sleep 1
    vctl key r >/dev/null; sleep 1
    node=$(app_tree vergence-closeup | sed -n 's/^ *#\([0-9]*\) button "Save" .*/\1/p' | head -1)
    check "$(yes_if "[ -n '$node' ]")" "turned: Save is offered"
    [ -n "$node" ] && vctl act "$cu" "$node" press >/dev/null
    sleep 2
    app_tree vergence-closeup > "$OUT/closeup.tree.txt"
    check "$(yes_if "says vergence-closeup 'could not|couldn.t|not saved|read-only|permission'")" "the failure is said in the window"
    check "$(yes_if "[ \"\$(sha256sum < '$f')\" = '$sum' ]")" "the photo on disk is as it was"
    check "$(yes_if "responds vergence-closeup")" "Close-Up keeps answering"
}
