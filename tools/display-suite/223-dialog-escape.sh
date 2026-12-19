# Escape closes a dialog's window, any app's: its close button by key
# (Calculator's settings window took no key at all); Enter presses the
# button the dialog marks for it, the safe answer. And Ctrl+Tab takes
# the keyboard out of a text area, where Tab is the text's own.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    titled() { vctl windows | grep -qF "\"$1\""; }
    pids() { vctl windows | grep "\"$1\"" | sed -E 's/.* pid ([0-9]+).*/\1/' | sort -u; }
    stop() { for pid in $(pids "$1"); do case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac; done; }
    vctl spawn "$TARGET/vergence-calc" >/dev/null
    wait_for 10 win_up vergence-calc; sleep 1.5
    vctl focus "$(first vergence-calc)" >/dev/null; sleep 0.3
    vctl key ctrl+, >/dev/null
    check "$(yes_if 'wait_for 8 titled "Calculator Settings"')" "Ctrl+, opens Calculator's settings"
    sleep 0.8
    vctl focus "$(vctl windows | grep -F '"Calculator Settings"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null
    check "$(yes_if 'wait_for 5 not titled "Calculator Settings"')" "Escape closes it"
    check "$(yes_if 'win_up vergence-calc')" "and Calculator stays"
    # Enter presses the button a dialog marks for it: Close, in Keyboard Shortcuts.
    vctl focus "$(first vergence-calc)" >/dev/null; sleep 0.3
    vctl key F1 >/dev/null
    check "$(yes_if 'wait_for 8 titled "Keyboard Shortcuts"')" "F1 opens Keyboard Shortcuts"
    sleep 0.8
    vctl focus "$(vctl windows | grep -F '"Keyboard Shortcuts"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key Return >/dev/null
    check "$(yes_if 'wait_for 5 not titled "Keyboard Shortcuts"')" "Enter closes it (its Close takes Enter)"
    stop vergence-calc

    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1.5
    vctl focus "$(first vergence-edit)" >/dev/null; sleep 0.3
    in_text() { vctl focused | grep -q 'text area'; }
    check "$(yes_if 'wait_for 5 in_text')" "Edit starts with the keyboard in its text ($(vctl focused | head -1 | cut -c1-80))"
    vctl key Tab >/dev/null; sleep 0.3
    check "$(yes_if 'in_text')" "Tab stays in the text"
    vctl key ctrl+Tab >/dev/null
    check "$(yes_if 'wait_for 5 not in_text')" "Ctrl+Tab takes the keyboard out ($(vctl focused | head -1 | sed -E 's/.*#[0-9]+ //' | cut -c1-60))"
    stop vergence-edit
}
