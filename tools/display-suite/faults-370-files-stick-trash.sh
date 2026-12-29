# What is thrown away on a USB stick stays on it, in the folder other Linux
# desktops use, and the Trash shows it with the rest: put back from there,
# emptied with it, or alone from the stick's own menu, which says how much it
# is. A stick with no room for a trash: asked whether to delete for good.
# Pictures: menu, ask, trash, empty, full.
prepare() { export FAULT_STICK=PHOTOS FAULT_STICK_SIZE=4m; }
scenario() {
    usb=$(readlink "$FAULTS/stick")
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    trash=$HEADLESS_HOME/.local/share/Trash
    docs=$HEADLESS_HOME/docs
    rm -rf "$trash" "$docs"; mkdir -p "$docs" "$usb/trip"
    bin=$usb/.Trash-$(id -u)
    echo letter > "$docs/letter.txt"
    head -c 1200000 /dev/urandom > "$usb/trip/beach.jpg"; echo x > "$usb/notes.txt"
    key() { vctl key "$1" >/dev/null; sleep "${2:-0.6}"; }
    show() { vctl spawn "$TARGET/vergence-files $1" >/dev/null; wait_for 10 win_up vergence-files; sleep 1.5; vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4; }
    has() { vctl tree | grep -qF -- "$1"; }
    press_button() { # press_button <name>: in the window in front
        set -- "$1" $(vctl tree | awk '/^window / { w = $2; sub(":", "", w) } index($0, "button \"'"$1"'\"") { match($0, /#[0-9]+/); print w, substr($0, RSTART + 1, RLENGTH - 1) }' | tail -1)
        vctl act "$2" "$3" press >/dev/null
    }
    gone() { [ ! -e "$1" ]; }
    there() { [ -e "$1" ]; }

    sleep 2.5
    check "$(yes_if "vctl drives | grep -q 'PHOTOS.*Removable.*mounted'")" "the session has the stick ($(vctl drives | tr '\t' ' '))"
    show "$docs"; key ctrl+a; key Delete
    check "$(yes_if "wait_for 5 there '$trash/files/letter.txt'")" "at home: to the Trash there"
    show "$usb/trip"; key ctrl+a; key Delete
    check "$(yes_if "wait_for 5 there '$bin/files/beach.jpg' && gone '$usb/trip/beach.jpg'")" "on the stick: it stays on the stick"
    check "$(yes_if "grep -qx 'Path=trip/beach.jpg' '$bin/info/beach.jpg.trashinfo' && gone '$trash/files/beach.jpg'")" "with where it was, from the stick's top"
    key ctrl+z
    check "$(yes_if "wait_for 5 there '$usb/trip/beach.jpg'")" "undo puts it back"
    key ctrl+a; key Delete
    wait_for 5 there "$bin/files/beach.jpg"

    # The stick's own menu, in the sidebar.
    f=$(app_index vergence-files)
    set -- $(app_geo vergence-files)
    vctl tree "$f" > "$OUT/files-tree.txt"
    shot MEM-1 files >/dev/null
    y=$(sed -n 's/.*button "PHOTOS" at [0-9]*,\([0-9]*\) .*/\1/p' "$OUT/files-tree.txt")
    vctl pointer $(($1 + 90)) $(($2 + y - 22)) >/dev/null; sleep 0.2
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.8
    shot MEM-1 menu >/dev/null
    vctl tree > "$OUT/menu-tree.txt"
    check "$(yes_if "has 'Empty Trash on This Drive (1.2 MB)…'")" "its menu says how much its trash is"
    n=$(sed -n 's/.*#\([0-9]*\) menuitem "Empty Trash on This Drive.*/\1/p' "$OUT/menu-tree.txt")
    vctl act "$f" "$n" press >/dev/null
    wait_for 5 has 'Empty the trash on “PHOTOS”?'
    check "$(yes_if "has 'Empty the trash on “PHOTOS”?' && has '1 item (1.2 MB) will be deleted for good'")" "and its line asks first"
    sleep 0.5; shot MEM-1 ask >/dev/null
    press_button Cancel; sleep 0.5

    # The Trash shows both.
    vctl spawn "$TARGET/vergence-files --trash" >/dev/null; sleep 2
    check "$(yes_if "has beach.jpg && has letter.txt")" "the Trash shows what is on the stick with the rest"
    shot MEM-1 trash >/dev/null
    vctl focus "$(vctl windows | grep Trash | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.4
    press_button "Empty Trash"; sleep 1
    check "$(yes_if "has '2 items will be deleted for good, 1 on “PHOTOS”.'")" "emptying it says what is on the stick"
    shot MEM-1 empty >/dev/null
    press_button "Empty Trash"
    check "$(yes_if "wait_for 5 gone '$bin' && gone '$trash/files/letter.txt'")" "both are empty, and nothing of a trash is left on the stick ($(ls -A "$usb" | tr '\n' ' '))"
    check "$(yes_if "there '$usb/notes.txt'")" "what was not thrown away is there"
    vctl key alt+F4 >/dev/null; sleep 0.8

    # No room for a trash.
    dd if=/dev/zero of="$usb/film.bin" bs=4k 2>/dev/null
    show "$usb"; key ctrl+a; key Delete 1
    check "$(yes_if "has 'the drive “PHOTOS” is full'")" "a full stick: asked, and why"
    check "$(yes_if "there '$usb/film.bin'")" "nothing is deleted before the answer"
    shot MEM-1 full >/dev/null
    press_button "Delete Forever"
    check "$(yes_if "wait_for 5 gone '$usb/film.bin' && gone '$usb/notes.txt'")" "agreed, they are deleted"
    rm -rf "$docs" "$trash"
}
