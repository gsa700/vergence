# The keypad's Enter is Enter (APP-31): a path set in File Viewer's path
# field is gone to with the keypad's Enter, as with Return. One-line fields
# answered Return alone, so a pasted path with the keypad's Enter went nowhere.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    d=$OUT/keypad; rm -rf "$d"; mkdir -p "$d/there"
    : > "$d/there/found-it.txt"
    : > "$d/at-the-top.txt"
    win() { vctl windows | grep '"vergence-files"' | head -1 | cut -d' ' -f1; }
    shows() { vctl tree "$(win)" | grep -qF "\"$1\""; }
    path_field() { vctl tree "$(win)" | grep -F 'field "Path"' | grep -q focused; }
    # The whole of it: the folder to go back to is the start of the one shown.
    set_to() { vctl tree "$(win)" | grep -F 'field "Path"' | grep -qF "= \"$1\""; }
    go() { # go <path> <key>: Ctrl+L, the path set as typed, then the key
        vctl key ctrl+l >/dev/null
        # The field itself, there and with the keyboard: a set before it is
        # up goes nowhere, and the key after it then opens what is chosen.
        wait_for 5 path_field
        n=$(vctl tree "$(win)" | grep -F 'field "Path"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
        vctl act "$(win)" "$n" set "$1" >/dev/null
        wait_for 5 set_to "$1"
        vctl key "$2" >/dev/null
    }
    vctl spawn "$TARGET/vergence-files $d" >/dev/null
    wait_for 10 win_up vergence-files; sleep 1.5
    vctl focus "$(win)" >/dev/null; sleep 0.3
    # A file of each folder says which is shown: the folder's own name is in
    # its tab too, before and after.
    check "$(yes_if 'wait_for 5 shows at-the-top.txt')" "File Viewer shows the folder"
    go "$d/there" KP_Enter
    check "$(yes_if 'wait_for 5 shows found-it.txt')" "the keypad's Enter goes to the path in the field"
    go "$d" Return
    check "$(yes_if 'wait_for 5 shows at-the-top.txt')" "Return goes to it as before"
    pid=$(vctl windows | grep '"vergence-files"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
}
