# The server's own menus (the desktop's right-click menu here) by keys:
# while one is open, what is typed does not go to the window behind it;
# Down lights a line; Escape closes it, and the window has the keys again.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    text() { vctl tree | grep -F 'text area' | head -1 | sed -E 's/.* = "([^"]*)".*/\1/'; }
    has() { [ "$(text)" = "$1" ]; }
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1.5
    vctl focus "$(first vergence-edit)" >/dev/null; sleep 0.3
    vctl type "ab" >/dev/null
    check "$(yes_if 'wait_for 5 has ab')" "Edit has what is typed ($(text))"
    # The desktop's menu, on the bare screen beside the window.
    vctl pointer 200 200 >/dev/null; sleep 0.2
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.8
    vctl type "cd" >/dev/null; sleep 0.8
    check "$(yes_if 'has ab')" "with the menu open, typing does not reach the window behind it ($(text))"
    vctl key Down >/dev/null; sleep 0.5
    shot MEM-1 menu-line-lit >/dev/null
    vctl key End >/dev/null; sleep 0.3
    vctl key Up >/dev/null; sleep 0.3
    vctl key Escape >/dev/null; sleep 0.5
    vctl focus "$(first vergence-edit)" >/dev/null; sleep 0.3
    vctl type "ef" >/dev/null
    check "$(yes_if 'wait_for 5 has abef')" "Escape closes it and the window has the keys again ($(text))"
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
}
