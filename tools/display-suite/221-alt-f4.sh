# Alt+F4 closes the window with the keyboard, as its close button does:
# one window of two, not the app; with unsaved text it asks first.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    count() { vctl windows | grep -c "\"$1\""; }
    is() { [ "$(count "$1")" = "$2" ]; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    titled() { vctl windows | grep -qF "$1"; }
    pids() { vctl windows | grep "\"$1\"" | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    stop() { for pid in $(pids "$1"); do case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac; done; }

    vctl spawn "$TARGET/vergence-calc" >/dev/null
    wait_for 10 win_up vergence-calc; sleep 1
    vctl spawn "$TARGET/vergence-calc" >/dev/null
    wait_for 10 is vergence-calc 2; sleep 1
    vctl focus "$(first vergence-calc)" >/dev/null; sleep 0.3
    vctl key alt+F4 >/dev/null
    check "$(yes_if 'wait_for 8 is vergence-calc 1')" "Alt+F4 closes the window with the keyboard ($(count vergence-calc) left)"
    sleep 1
    check "$(yes_if 'is vergence-calc 1')" "and leaves the app's other window"
    stop vergence-calc

    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1.5
    vctl focus "$(first vergence-edit)" >/dev/null; sleep 0.3
    vctl type "unsaved words" >/dev/null; sleep 0.5
    vctl key alt+F4 >/dev/null
    check "$(yes_if 'wait_for 8 titled "Save changes"')" "with unsaved text it asks first"
    check "$(yes_if 'vctl tree | grep -qF "unsaved words"')" "and the text is still there"
    stop vergence-edit
}
