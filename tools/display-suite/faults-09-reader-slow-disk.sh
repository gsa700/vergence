# Reader opening a PDF from a slow disk (hostile input milestone 1, B3;
# vergence-faults' slow=: every read waits): the window answers at once
# and says it is opening, the document comes when it comes (principle 9:
# the answer before the work).
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    usb=$FAULTS/gone
    cp "$ROOT/docs/Vergence-Whitepaper.pdf" "$usb/paper.pdf"
    vctl spawn "env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$usb=slow=40 $TARGET/vergence-reader $usb/paper.pdf" >/dev/null
    wait_for 3 win_up vergence-reader
    check "$(yes_if "win_up vergence-reader")" "a window within three seconds"
    check "$(yes_if "responds vergence-reader")" "Reader keeps answering while it reads"
    app_tree vergence-reader > "$OUT/reader.tree.txt"
    check "$(yes_if "says vergence-reader 'opening|reading|paper.pdf'")" "it says what it is doing"
}
