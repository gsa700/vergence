# FileView moving a folder and loose files to a disk that takes every write and then says it
# could not put them there (vergence-faults' diskfail): said in the window,
# the originals whole, and nothing left on that disk.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    src=$HEADLESS_HOME/from
    usb=$FAULTS/full
    rm -rf "$src"; mkdir -p "$src/deck/sub"
    echo one > "$src/deck/one.txt"; echo two > "$src/deck/sub/two.txt"; echo three > "$src/three.txt"; echo four > "$src/four.txt"
    show() { vctl spawn "env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$usb=diskfail $TARGET/vergence-files $1" >/dev/null; wait_for 10 win_up vergence-files; sleep 1.5; vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4; }
    show "$src"; vctl key ctrl+a >/dev/null; sleep 0.4; vctl key ctrl+x >/dev/null; sleep 0.6
    show "$usb"; vctl key ctrl+v >/dev/null
    check "$(yes_if "wait_for 5 says vergence-files 'error.*and 2 more'")" "the failure is said"
    check "$(yes_if "[ \"\$(cat '$src/deck/one.txt' '$src/deck/sub/two.txt' '$src/three.txt' '$src/four.txt' | tr '\\n' ' ')\" = 'one two three four ' ]")" "the originals are whole"
    check "$(yes_if "[ -z \"$(ls -A "$usb")\" ]")" "nothing of it is on the disk ($(ls -A "$usb"))"
    rm -rf "$src"
}
