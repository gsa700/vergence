# F1 opens Keyboard Shortcuts in every app: its commands and their keys,
# made from the table its menu is drawn from. Escape closes it.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    listed() { vctl windows | grep -qF '"Keyboard Shortcuts"'; }
    line() { vctl tree | grep -qF "label \"$1\""; }
    pids() { vctl windows | grep "\"$1\"" | sed -E 's/.* pid ([0-9]+).*/\1/' | sort -u; }
    stop() { for pid in $(pids "$1"); do case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac; done; }
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1.5
    vctl focus "$(first vergence-edit)" >/dev/null; sleep 0.3
    vctl key F1 >/dev/null
    check "$(yes_if 'wait_for 8 listed')" "F1 opens Keyboard Shortcuts"
    sleep 1
    check "$(yes_if 'line "Save: Ctrl+S"')" "a role's key from the table: Save, Ctrl+S"
    check "$(yes_if 'line "Go to line…: Ctrl+L"')" "the app's own: Go to line, Ctrl+L"
    check "$(yes_if 'line "Quit: Ctrl+Q"')" "and the desktop's: Quit, Ctrl+Q"
    shot MEM-1 keyboard-shortcuts >/dev/null
    vctl focus "$(vctl windows | grep -F '"Keyboard Shortcuts"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null
    check "$(yes_if 'wait_for 5 not listed')" "Escape closes it"
    stop vergence-edit
}
