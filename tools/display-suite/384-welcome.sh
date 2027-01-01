# The Welcome window of the live image (vergence-settings --welcome): its rows
# open Settings' own pages, each leads back to it, Settings opens beside it, and
# Try Vergence closes it. No zone or layout is chosen here: that would ask the
# vdm of the machine the suite runs on.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-settings --welcome" >/dev/null
    tree() { vctl tree; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$w" "$(node "$1")" press >/dev/null; }
    wait_for 10 win_up vergence-welcome
    w=$(vctl windows | grep '"vergence-welcome"' | head -1 | cut -d' ' -f1)
    check "$(yes_if 'has "button \"Try Vergence\""')" "the window opens with its button"
    check "$(yes_if '! tree | grep -q "Search settings"')" "it has no sidebar"
    check "$(yes_if '! tree | grep -q "Install"')" "and offers no install: this is no live session"
    sleep 0.5
    shot MEM-1 welcome >/dev/null
    press 'button "Change the time zone"'
    check "$(yes_if 'has "text field \"Search time zones\""')" "the time zones open"
    sleep 0.3
    shot MEM-1 zones >/dev/null
    press 'button "Back to Welcome"'
    check "$(yes_if 'has "button \"Change the keyboard layout\""')" "and lead back"
    press 'button "Change the keyboard layout"'
    check "$(yes_if 'has "text field \"Search keyboard layouts\""')" "the keyboard layouts open"
    press 'button "Back to Welcome"'
    check "$(yes_if 'has "button \"Try Vergence\""')" "and lead back"
    vctl spawn "$TARGET/vergence-settings --page sound" >/dev/null
    check "$(yes_if 'wait_for 10 win_up vergence-settings')" "Settings opens beside it, not in it"
    press 'button "Try Vergence"'
    i=0
    while win_up vergence-welcome && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '! win_up vergence-welcome')" "Try Vergence closes it"
    check "$(yes_if 'win_up vergence-settings')" "and only it"
}
