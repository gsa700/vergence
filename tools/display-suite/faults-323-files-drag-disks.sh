# A drag between two disks copies, and on one disk it moves (the fault place's
# full/ is a file system of its own): the file stays on the stick it came from.
# Shift moves it all the same and Ctrl copies, also when pressed with the
# pointer still. From FileView to FileView, and to the desktop.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    desk=$HEADLESS_HOME/Desktop
    here=$HEADLESS_HOME/here
    usb=$FAULTS/full
    rm -rf "$desk" "$here"; mkdir -p "$desk" "$here/from" "$here/into" "$usb/stick"
    printf '[desktop]\nvolumes = false\n' >"$cfg"
    for n in plain shift late; do echo $n >"$usb/stick/$n.txt"; done
    for n in moved ctrl; do echo $n >"$here/from/$n.txt"; done
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-files --desktop" >/dev/null
    vctl spawn "$TARGET/vergence-files $usb/stick" >/dev/null
    wait_for 10 win_up vergence-files || { check 0 "FileView's window"; return; }
    sleep 1.5
    win() { vctl windows | grep '"vergence-files"' | head -1; }
    vctl move "$(win | cut -d' ' -f1)" 60 80 >/dev/null; sleep 0.5
    open() { vctl spawn "$TARGET/vergence-files $1" >/dev/null; sleep 1.5; vctl focus "$(win | cut -d' ' -f1)" >/dev/null; sleep 0.4; }
    # The middle of the row with these words, on the screen.
    row() {
        set -- $(vctl tree "$(win | cut -d' ' -f1)" | awk '/scroll area "Folder"/ { f = 1 } f' | grep -F "button \"$1\"" | head -1 |
            sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/') \
            $(win | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
        echo "$(($5 + $1 + 60)) $(($6 + $2 - 36 + $4 / 2))"
    }
    pull() { # pull <x> <y> <to x> <to y>, still held
        vctl pointer "$1" "$2" >/dev/null; sleep 0.2
        vctl press left >/dev/null; sleep 0.1
        vctl pointer $(($1 + 6)) $(($2 + 6)) >/dev/null; sleep 0.1
        vctl pointer $(($1 + 12)) $(($2 + 12)) >/dev/null; sleep 0.3
        vctl pointer "$3" "$4" >/dev/null; sleep 0.2
        vctl pointer $(($3 + 1)) "$4" >/dev/null; sleep 0.4
    }
    drop() { vctl release left >/dev/null; sleep 0.3; }
    bare="1700 700"
    both() { [ -e "$1" ] && [ -e "$2" ]; }
    only() { [ -e "$1" ] && [ ! -e "$2" ]; }

    pull $(row plain.txt) $bare
    shot MEM-1 copies >/dev/null; sleep 1.5
    drop
    check "$(yes_if "wait_for 5 both '$desk/plain.txt' '$usb/stick/plain.txt'")" "from another disk to the desktop: copied, and still there"
    vctl hold shift >/dev/null
    pull $(row shift.txt) $bare
    shot MEM-1 moves >/dev/null; sleep 1.5
    drop; vctl let-go shift >/dev/null
    check "$(yes_if "wait_for 5 only '$desk/shift.txt' '$usb/stick/shift.txt'")" "with Shift: moved"
    pull $(row late.txt) $bare
    vctl hold shift >/dev/null; sleep 0.4
    drop; vctl let-go shift >/dev/null
    check "$(yes_if "wait_for 5 only '$desk/late.txt' '$usb/stick/late.txt'")" "Shift pressed with the pointer still: moved"

    open "$here/from"
    pull $(row moved.txt) $bare; drop
    check "$(yes_if "wait_for 5 only '$desk/moved.txt' '$here/from/moved.txt'")" "on one disk: moved"
    vctl hold ctrl >/dev/null
    pull $(row ctrl.txt) $bare; drop; vctl let-go ctrl >/dev/null
    check "$(yes_if "wait_for 5 both '$desk/ctrl.txt' '$here/from/ctrl.txt'")" "with Ctrl: copied"
    if [ -n "$kept" ]; then printf '%s\n' "$kept" >"$cfg"; else rm -f "$cfg"; fi
    rm -rf "$desk" "$here" "$usb/stick"
}
