# Transfers: the session's copies in one window. A copy that takes a while
# opens it, and the keyboard stays where it was; two to one stick (vergence-
# faults' stick) take turns; Pause gives the turn away and Cancel leaves
# nothing; the copy goes on when its FileView is closed; a logout asks; a stick
# pulled out too early is said, with what became of the files, and once it is
# back Try Again does the rest, with FileView closed too; and the window closes
# by itself when all went well.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    src=$HEADLESS_HOME/from
    usb=$FAULTS/gone
    disk=$FAULTS/usb/sdz
    rm -rf "$src"; mkdir -p "$src/one/deck" "$src/two/reel" "$src/fast" "$disk"
    echo 1 > "$disk/removable"
    n=100; while [ $n -lt 190 ]; do echo $n > "$src/one/deck/$n.txt"; echo $n > "$src/two/reel/$n.txt"; n=$((n + 1)); done
    echo quick > "$src/fast/quick.txt"
    printf '#!/bin/sh\nLD_PRELOAD=%s VERGENCE_FAULTS="%s=slow=120;%s=slow=120;%s=stick:%s,gone:%s" exec %s "$@"\n' "$FAULTLIB" \
        "$src/one/deck" "$src/two/reel" "$usb" "$disk" "$FAULTS/pulled" "$TARGET/vergence-files" > "$OUT/files.sh"
    chmod +x "$OUT/files.sh"
    shut() { i=0; while win_up vergence-files && [ $i -lt 12 ]; do vctl focus "$(app_index vergence-files)" >/dev/null; key alt+F4 0.8; i=$((i + 1)); done; }
    show() { vctl spawn "$OUT/files.sh $1" >/dev/null; sleep 1.5; vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4; }
    key() { vctl key "$1" >/dev/null; sleep "${2:-0.6}"; }
    all() { ls -A "$1" 2>/dev/null | tr '\n' ' '; }
    count() { find "$1" -name '*.txt' 2>/dev/null | wc -l; }
    whole() { [ "$(count "$usb/deck")" = "$(count "$src/one/deck")" ]; }
    lists() { says vergence-transfers "$1"; }
    windows() { vctl windows | grep -c '"vergence-files"'; }
    front() { vctl windows | tail -1; }
    press_button() { # press_button <app> <name> [first|last]: in that app's windows
        set -- "$1" "$2" $(vctl tree | awk -v a="$1" '/^window / { on = index($0, a) > 0; w = $2; sub(":", "", w) } on && index($0, "button \"'"$2"'\"") { match($0, /#[0-9]+/); print w, substr($0, RSTART + 1, RLENGTH - 1) }' | if [ "${3:-first}" = first ]; then head -1; else tail -1; fi)
        vctl act "$3" "$4" press >/dev/null
    }
    put() { show "$1"; key ctrl+a; key ctrl+c; show "$usb"; key ctrl+v "${2:-0.6}"; }

    put "$src/fast" 2
    check "$(yes_if "[ -e '$usb/quick.txt' ] && ! win_up vergence-transfers")" "a copy that is soon done opens nothing"

    put "$src/one"
    check "$(yes_if "wait_for 5 win_up vergence-transfers")" "a copy that takes a while opens Transfers"
    sleep 1
    vctl tree > "$OUT/one.tree.txt"; vctl windows > "$OUT/one.windows.txt"
    check "$(yes_if "lists 'Copying from one to' && lists 'deck'")" "what it is and where it goes"
    key ctrl+shift+n 1; key Escape
    check "$(yes_if "[ -d '$usb/New folder' ]")" "the keyboard stayed with FileView"
    shot MEM-1 one >/dev/null

    put "$src/two" 1.5
    check "$(yes_if "wait_for 3 lists 'Waiting for' && [ ! -e '$usb/reel' ]")" "a second copy to the stick waits its turn ($(all "$usb"))"
    shot MEM-1 two >/dev/null
    press_button vergence-transfers Pause
    check "$(yes_if "wait_for 3 lists 'Paused' && wait_for 3 not lists 'Waiting for'")" "paused, the first gives its turn to the second"
    paused() { app_tree vergence-files | grep -o 'paused · .* of [0-9]* bytes'; }
    stands() { [ -n "$(paused)" ]; }
    wait_for 5 stands
    n=$(paused); sleep 2
    check "$(yes_if "[ -n '$n' ] && [ '$(paused)' = '$n' ]")" "and nothing of it is written meanwhile ($n)"
    shot MEM-1 paused >/dev/null
    press_button vergence-transfers "Go On"
    check "$(yes_if "wait_for 3 lists 'Waiting for'")" "told to go on, it waits for the other"
    press_button vergence-transfers Cancel last
    check "$(yes_if "wait_for 5 not lists 'reel' && wait_for 3 test ! -e '$usb/reel' && wait_for 3 not lists 'Waiting for'")" "canceled, the second leaves nothing, and the first goes on ($(all "$usb"))"
    ls -A "$usb" > "$OUT/after-cancel.txt"

    # FileView closed, all its windows: the copy goes on.
    shut
    check "$(yes_if "[ $(windows) = 0 ] && lists 'deck'")" "FileView closes without asking, and the copy is still going"
    vctl action session.exit >/dev/null; sleep 0.6; key Return 1.5
    check "$(yes_if "wait_for 6 says vergence-transfers 'log out'")" "a logout asks about it"
    shot MEM-1 asked >/dev/null
    press_button vergence-transfers "Keep Going"
    check "$(yes_if "wait_for 60 whole")" "kept going, all of it is there ($(count "$usb/deck"))"
    check "$(yes_if "wait_for 10 not win_up vergence-transfers")" "and Transfers closes by itself"

    # Pulled out halfway.
    sleep 1; rm -rf "$usb/deck"
    put "$src/two" 5
    rm -r "$disk"; unplug
    check "$(yes_if "wait_for 10 lists 'pulled out too early.*reel.*was not finished'")" "a stick pulled out too early is said"
    sleep 0.5; shot MEM-1 pulled >/dev/null
    vctl tree > "$OUT/pulled.tree.txt"
    check "$(yes_if "vctl tree | grep -q 'was pulled out too early'")" "and FileView's window says it"
    sleep 4
    check "$(yes_if "win_up vergence-transfers")" "Transfers stays open on a failure"
    shut
    press_button vergence-transfers "Try Again"
    check "$(yes_if "wait_for 5 lists 'is not there. Plug the drive in' && [ -z '$(all "$usb")' ]")" "tried again without it, it says to plug it in"
    mkdir -p "$disk"; echo 1 > "$disk/removable"; plug
    press_button vergence-transfers "Try Again"
    check "$(yes_if "wait_for 5 lists 'button \"Cancel\"' && not lists 'button \"Try Again\"'")" "back in, it is copied again, in the same row"
    check "$(yes_if "wait_for 40 test -e '$usb/reel' && diff -r '$src/two/reel' '$usb/reel'")" "with FileView closed, and all of it is there ($(all "$usb"))"
    wait_for 5 lists 'button "Clear"'
    sleep 0.4; shot MEM-1 again >/dev/null
    check "$(yes_if "lists 'Copied from two to' && ! lists 'button \"Try Again\"' && wait_for 5 not spgrep -x vergence-files")" "it says so, and nothing of FileView stays behind"
    press_button vergence-transfers "Clear Finished"
    check "$(yes_if "wait_for 3 lists 'Nothing is being copied'")" "cleared, it is out of the list"
    rm -rf "$src"
}
