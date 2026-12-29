# The free space at FileView's foot follows the disk: less when something is
# written there, by FileView or by another program, and back when it goes.
# (On the fault place's full/, a small file system of its own, where it shows.)
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    src=$HEADLESS_HOME/from
    usb=$FAULTS/full
    rm -rf "$src" "$usb"/*; mkdir -p "$src"
    head -c 200000 /dev/urandom > "$src/some.bin"
    free() { vctl tree | sed -n 's/.*"\([0-9.]* [KMG]B\) free".*/\1/p' | tail -1; }
    is() { [ "$(free)" = "$1" ]; }
    isnt() { [ -n "$(free)" ] && [ "$(free)" != "$1" ]; }
    show() { vctl spawn "$TARGET/vergence-files $1" >/dev/null; sleep 1.5; vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4; }

    show "$src"; vctl key ctrl+a >/dev/null; sleep 0.4; vctl key ctrl+c >/dev/null; sleep 0.6
    vctl key alt+F4 >/dev/null; sleep 0.6
    show "$usb"
    wait_for 5 isnt nothing; empty=$(free)
    check "$(yes_if "[ -n '$empty' ]")" "it is shown ($empty)"
    vctl key ctrl+v >/dev/null
    check "$(yes_if "wait_for 5 isnt '$empty'")" "less after a paste ($empty, then $(free))"
    pasted=$(free)
    head -c 300000 /dev/urandom > "$usb/other.bin"
    check "$(yes_if "wait_for 8 isnt '$pasted'")" "less when another program writes ($(free))"
    shot MEM-1 less >/dev/null
    rm -f "$usb/other.bin" "$usb/some.bin"
    check "$(yes_if "wait_for 8 is '$empty'")" "and back when it is gone ($(free))"
    rm -rf "$src"
}
