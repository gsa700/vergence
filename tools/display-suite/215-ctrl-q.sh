# Ctrl+Q quits: the last line of every app's menu, and its keys, are the
# desktop's. Every window of the app is asked to close as its close button
# asks (unsaved work is asked about). A terminal's Ctrl+Q is the program's
# (Quit is Ctrl+Shift+Q there).
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    count() { vctl windows | grep -c "\"$1\""; }
    is() { [ "$(count "$1")" = "$2" ]; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    titled() { vctl windows | grep -qF "$1"; }
    pids() { vctl windows | grep "\"$1\"" | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    stop() { for pid in $(pids "$1"); do case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac; done; }

    # Two Calculator windows: both go.
    vctl spawn "$TARGET/vergence-calc" >/dev/null
    wait_for 10 win_up vergence-calc; sleep 1
    vctl spawn "$TARGET/vergence-calc" >/dev/null
    wait_for 10 is vergence-calc 2; sleep 1
    vctl focus "$(first vergence-calc)" >/dev/null; sleep 0.3
    vctl key ctrl+q >/dev/null
    check "$(yes_if 'wait_for 8 is vergence-calc 0')" "Ctrl+Q quits Calculator, both windows ($(count vergence-calc) left)"
    stop vergence-calc

    # Edit with something typed: it asks, and nothing is lost.
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1.5
    vctl focus "$(first vergence-edit)" >/dev/null; sleep 0.3
    vctl type "unsaved words" >/dev/null; sleep 0.5
    vctl key ctrl+q >/dev/null
    check "$(yes_if 'wait_for 8 titled "Save changes"')" "Ctrl+Q with unsaved text asks first"
    check "$(yes_if 'vctl tree | grep -qF "unsaved words"')" "and the text is still there"
    stop vergence-edit
    sleep 0.5

    # A terminal: Ctrl+Q goes to the program.
    vctl spawn "$TARGET/vergence-term" >/dev/null
    wait_for 10 win_up vergence-term; sleep 1.5
    vctl focus "$(first vergence-term)" >/dev/null; sleep 0.3
    vctl key ctrl+q >/dev/null; sleep 1.5
    check "$(yes_if 'is vergence-term 1')" "a terminal keeps Ctrl+Q for its program"
    stop vergence-term
}
