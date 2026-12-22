# Navigate's keys straight to a tab: Ctrl+1 to Ctrl+8 by its place, Ctrl+9 the
# last one, while a page has the keyboard and while the address field has it;
# with no such tab, nothing. In no menu, but among the keys F1 lists. Skipped
# where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"
    mkdir -p "$OUT/site"
    # A page that says which keys reached it.
    for p in one two three; do
        echo "<!doctype html><title>$p</title><script>addEventListener('keydown', e => { if (e.key >= '1' && e.key <= '9') document.title = 'got ' + e.key })</script>$p" >"$OUT/site/$p.html"
    done
    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v Shortcuts | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { [ "$(nav_title)" = "$1 — Navigate" ]; }
    w() { nav_line | cut -d' ' -f1; }
    node() { vctl tree "$(w)" | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    # A key, the tab it goes to, and what was being done.
    goes() {
        vctl key "$1" >/dev/null
        check "$(yes_if "wait_for 8 titled '$2'")" "$1$3: $2 ($(nav_title))"
        sleep 0.5
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-browser file://$OUT/site/one.html" >/dev/null
    check "$(yes_if 'wait_for 15 titled one')" "the first page ($(nav_title))"
    vctl focus "$(w)" >/dev/null; sleep 0.5
    for p in two three; do
        vctl key ctrl+t >/dev/null; sleep 0.8
        vctl act "$(w)" "$(node 'field "Address"')" set "file://$OUT/site/$p.html" >/dev/null; sleep 0.2
        vctl key Return >/dev/null
        check "$(yes_if "wait_for 15 titled $p")" "a tab for the next ($(nav_title))"
        sleep 0.8
    done

    goes ctrl+1 one ""
    goes ctrl+3 three ""
    goes ctrl+2 two ""
    goes ctrl+9 three ", the last tab"
    vctl key ctrl+7 >/dev/null; sleep 1
    check "$(yes_if 'titled three')" "Ctrl+7 with three tabs: nothing, and the page is not handed it ($(nav_title))"
    vctl key ctrl+l >/dev/null; sleep 0.4
    goes ctrl+1 one " in the address field"

    vctl commands "$(w)" >"$OUT/commands.txt"
    check "$(yes_if "[ $(grep -cE '"-" "(Tab [1-8]|Last tab)" keys "Ctrl\+[1-9]"' "$OUT/commands.txt") = 9 ]")" "nine keys, in no menu"
    check "$(yes_if "! grep -q FAULT '$OUT/commands.txt'")" "no other command has them"
    vctl key F1 >/dev/null
    listed() { vctl tree | grep -q '"Last tab: Ctrl+9"'; }
    check "$(yes_if 'wait_for 8 listed')" "F1 lists them"
    # Its end, where they are.
    vctl pointer 960 600 >/dev/null; sleep 0.2
    vctl wheel 40 >/dev/null; sleep 0.8
    shot MEM-1 shortcuts >/dev/null; sleep 1
}
