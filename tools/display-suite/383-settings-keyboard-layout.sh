# Settings > Keyboard > Layout, Change…: the keyboard layouts by name, a
# search, and the way back. None is chosen here: that would ask the vdm of the
# machine the suite runs on.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-settings --page keyboard" >/dev/null
    tree() { vctl tree; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    check "$(yes_if 'has "button \"Change the keyboard layout\""')" "the page has a button to change the layout"
    wait_for 10 win_up vergence-settings
    w=$(vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1)
    sleep 0.3
    shot MEM-1 keyboard >/dev/null
    for _ in 1 2; do
        vctl act "$w" "$(node 'button "Change the keyboard layout"')" press >/dev/null
        has 'text field "Search keyboard layouts"' && break
    done
    check "$(yes_if 'has "button \"Belgian"')" "it opens the list"
    shot MEM-1 layouts >/dev/null
    f=$(node 'text field "Search keyboard layouts"')
    vctl act "$w" "$f" set "zzzz" >/dev/null
    check "$(yes_if 'has "No layout matches"')" "a search that finds nothing says so"
    vctl act "$w" "$f" set "switz" >/dev/null
    check "$(yes_if 'has "button \"German (Switzerland)"')" "a search by country finds its layouts"
    check "$(yes_if 'has "button \"French (Switzerland)"')" "both of them"
    check "$(yes_if 'gone "button \"Belgian"')" "and nothing else"
    vctl act "$w" "$(node 'button "Back to Keyboard"')" press >/dev/null
    check "$(yes_if 'has "button \"Change the keyboard layout\""')" "and back"
}
