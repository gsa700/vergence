# Settings > Keyboard, Special keys: the server follows desktop.toml
# [keyboard] live, rebuilding the keymap with xkb options, and our own apps
# get the new one at once. Swap Ctrl and Alt: Alt+A in Settings' test field
# selects everything (it is Ctrl+A now), so the next letter replaces it;
# switched off again, Alt+A selects nothing. The page shows the group.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    keyboard() { # keyboard <toml lines>: the [keyboard] table as the page saves it
        sed -i '/^\[keyboard\]/,/^\[/{/^\[keyboard\]/d;/^[a-z-]* = /d}' "$cfg"
        printf '\n[keyboard]\n%b' "$1" >> "$cfg"
    }
    vctl spawn "$TARGET/vergence-settings --page keyboard" >/dev/null
    tree() { vctl tree; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    check "$(yes_if 'has "Special keys"')" "the Keyboard page has the special keys"
    check "$(yes_if 'has "choice \"Caps Lock\""')" "Caps Lock's choice"
    check "$(yes_if 'has "switch \"Swap Ctrl and Alt\""')" "and the swaps"
    check "$(yes_if 'has "switch \"Num Lock on at the start\""')" "and Num Lock"
    shot MEM-1 keyboard-page >/dev/null
    w=$(vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1)
    n=$(tree | grep 'text field "Test"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    field() { tree | grep 'text field "Test"' | sed -E 's/.* = "([^"]*)".*/\1/'; }
    try() { # try: "qx", then Alt+A, then "z"; the field as it ends
        vctl act "$w" "$n" set "" >/dev/null; sleep 0.4
        vctl type qx >/dev/null; sleep 0.5
        vctl key alt+a >/dev/null; sleep 0.4
        vctl type z >/dev/null; sleep 0.8
        field
    }
    vctl focus "$w" >/dev/null; sleep 0.3
    vctl act "$w" "$n" focus >/dev/null; sleep 0.3 # a press does not take the keys; focus does
    check "$(yes_if "[ \"$(try)\" = qxz ]")" "as it comes: Alt+A selects nothing"
    keyboard 'swap-ctrl-alt = true\n'
    i=0; while ! grep -aq 'keyboard: options "ctrl:swap_lalt_lctl"' "$HEADLESS/server.log" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -aq 'keyboard: options \"ctrl:swap_lalt_lctl\"' '$HEADLESS/server.log'")" "the swap reaches the server's keymap"
    sleep 0.5
    check "$(yes_if "[ \"$(try)\" = z ]")" "swapped: Alt+A is Ctrl+A, everything replaced"
    keyboard ''
    i=0; while ! grep -aq 'keyboard: options ""' "$HEADLESS/server.log" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 0.5
    check "$(yes_if "[ \"$(try)\" = qxz ]")" "switched off again: as it came"
}
