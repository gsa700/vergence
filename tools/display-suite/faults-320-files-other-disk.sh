# FileView between two disks (the fault place's full/ is a file system of its
# own, and a small one): a folder deleted there goes to the Trash whole and
# comes back with undo; a copy that does not fit leaves nothing behind; one
# still going on goes on when its window closes (Transfers has it), and has no
# name of its own until it is whole; and Empty Trash goes on past what it cannot delete.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    trash=$HEADLESS_HOME/.local/share/Trash
    src=$HEADLESS_HOME/from
    usb=$FAULTS/full
    chmod -R u+rwx "$trash" "$src" 2>/dev/null
    rm -rf "$trash" "$src"; mkdir -p "$src/large" "$src/film" "$src/to" "$usb/deck/ro"
    echo one > "$usb/deck/one.txt"; echo two > "$usb/deck/ro/two.txt"; chmod 555 "$usb/deck/ro"
    head -c 3000000 /dev/urandom > "$src/large/large.bin"
    head -c 25000000 /dev/urandom > "$src/film/film.bin"
    # The film is read slowly, so that its copy is seen going on; one item in
    # the Trash cannot be opened, so not deleted.
    printf '#!/bin/sh\nLD_PRELOAD=%s VERGENCE_FAULTS="%s=slow=300;%s=deny" exec %s "$@"\n' "$FAULTLIB" \
        "$src/film/film.bin" "$trash/files/stuck" "$TARGET/vergence-files" > "$OUT/files.sh"
    chmod +x "$OUT/files.sh"
    show() { vctl spawn "$OUT/files.sh $1" >/dev/null; sleep 1.5; vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4; }
    key() { vctl key "$1" >/dev/null; sleep "${2:-0.6}"; }
    all() { ls -A "$1" 2>/dev/null | tr '\n' ' '; }
    press_button() { # press_button <name>: in the window in front
        set -- "$1" $(vctl tree | awk '/^window / { w = $2; sub(":", "", w) } index($0, "button \"'"$1"'\"") { match($0, /#[0-9]+/); print w, substr($0, RSTART + 1, RLENGTH - 1) }' | tail -1)
        vctl act "$2" "$3" press >/dev/null
    }
    gone() { [ ! -e "$1" ]; }
    windows() { vctl windows | grep -c '"vergence-files"'; }

    vctl spawn "$OUT/files.sh $usb" >/dev/null
    wait_for 10 win_up vergence-files || { check 0 "FileView's window"; return; }
    sleep 1.5; vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4
    key ctrl+a; key Delete
    check "$(yes_if "wait_for 5 gone '$usb/deck'")" "a folder on another disk goes to the Trash ($(all "$usb"))"
    check "$(yes_if "[ \"\$(cat '$trash/files/deck/ro/two.txt')\" = two ] && [ -e '$trash/info/deck.trashinfo' ]")" "whole, and with what puts it back"
    key ctrl+z
    check "$(yes_if "wait_for 5 gone '$trash/files/deck' && [ \"\$(cat '$usb/deck/ro/two.txt')\" = two ]")" "undo brings it back"

    # More than the disk holds: copied, then cut.
    for k in ctrl+c ctrl+x; do
        show "$src/large"; key ctrl+a; key $k
        show "$usb"; key ctrl+v 1.5
        check "$(yes_if "wait_for 5 says vergence-files 'large.bin.*space'")" "$k: a disk that is full is said"
        check "$(yes_if "[ \"$(all "$usb")\" = 'deck ' ] && [ -e '$src/large/large.bin' ]")" "$k: nothing is left there, the original is ($(all "$usb"))"
    done
    shot MEM-1 full >/dev/null

    # Closed in the middle of a copy.
    show "$src/film"; key ctrl+a; key ctrl+c
    show "$src/to"; key ctrl+v 1
    n=$(windows)
    key alt+F4 1
    shot MEM-1 closed >/dev/null
    check "$(yes_if "[ $(windows) -lt $n ] && ! says vergence-files 'Stop and close' && says vergence-transfers film.bin")" "closed, its copy goes on in Transfers"
    check "$(yes_if "[ ! -e '$src/to/film.bin' ] && [ -n \"$(all "$src/to")\" ]")" "the unfinished copy does not have the name ($(all "$src/to"))"
    check "$(yes_if "wait_for 20 cmp -s '$src/film/film.bin' '$src/to/film.bin'")" "and is whole ($(all "$src/to"))"
    rm -f "$src/to/film.bin"; sleep 1.5

    # Emptied: two that go, one that cannot.
    mkdir -p "$trash/files/stuck" "$trash/files/mod/ro" "$trash/info"
    echo x > "$trash/files/stuck/x"; echo x > "$trash/files/mod/ro/x"; echo x > "$trash/files/plain"; chmod 555 "$trash/files/mod/ro"
    for n in stuck mod plain; do printf '[Trash Info]\nPath=/x/%s\nDeletionDate=2026-01-01T10:00:00\n' $n > "$trash/info/$n.trashinfo"; done
    show "$trash/files"; press_button "Empty Trash"; sleep 1; press_button "Empty Trash"; sleep 1.5
    check "$(yes_if "[ \"$(all "$trash/files")\" = 'stuck ' ] && [ -e '$trash/info/stuck.trashinfo' ]")" "Empty Trash goes on past what it cannot delete ($(all "$trash/files"))"
    check "$(yes_if "says vergence-files 'stuck.*could not be deleted'")" "and says what stayed"
    shot MEM-1 emptied >/dev/null

    show "$src/film"; key ctrl+a; key ctrl+c
    show "$src/to"; key ctrl+v 1
    wait_for 5 win_up vergence-transfers; sleep 0.5
    press_button Cancel
    check "$(yes_if "wait_for 5 not says vergence-transfers film.bin")" "canceled in Transfers, it is over"
    check "$(yes_if "[ -z \"$(all "$src/to")\" ]")" "and nothing of the copy is left ($(all "$src/to"))"
    chmod -R u+rwx "$usb/deck"; rm -rf "$src" "$trash"
}
