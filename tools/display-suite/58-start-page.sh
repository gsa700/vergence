# Start page milestone 1, step 1: a new tab shows Navigate's start page,
# drawn by Navigate in the page's place: the search hint pointing at the
# address field, the Privacy Report card under the shield saying Protection
# is off, the keyboard in the address field. Opening an address leaves it;
# a new tab shows it again. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    page=$ROOT/tools/display-suite/web/page.html
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    in_tree() { i=0; while ! vctl tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; vctl tree | grep -q "$1"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    # No tabs kept by an earlier scenario: a fresh start.
    rm -f "$HOME/.cache/vergence-headless/home/.local/state/vergence/navigate-tabs"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'titled "Navigate"')" "Navigate opens with no address ($(nav_title))"
    check "$(yes_if 'in_tree "Search or type an address"')" "a new tab shows the start page"
    check "$(yes_if 'in_tree "Privacy Report"')" "and the Privacy Report card"
    check "$(yes_if 'in_tree "Turn Protection on"')" "saying Protection is off, a Turn On button on it"
    sleep 0.6
    shot MEM-1 start-page >/dev/null

    # The keyboard is in the address field.
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl type "wqwq" >/dev/null; sleep 0.4
    check "$(yes_if 'vctl tree | grep -q wqwq')" "the address field takes the typing"
    vctl key ctrl+w >/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done

    # A page's tab has no start page; a new tab beside it does, and closing
    # that tab shows the page again.
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $page" >/dev/null
    check "$(yes_if 'titled "web suite — Navigate"')" "a page opened ($(nav_title))"
    check "$(yes_if '! vctl tree | grep -q "Search or type an address"')" "its tab shows the page, not the start page"
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'in_tree "Search or type an address"')" "Ctrl+T: the new tab shows the start page"
    sleep 0.6
    shot MEM-1 start-page-second >/dev/null
    vctl key ctrl+w >/dev/null
    check "$(yes_if 'titled "web suite — Navigate"')" "Ctrl+W: the page again ($(nav_title))"
    check "$(yes_if '! vctl tree | grep -q "Search or type an address"')" "and no start page over it"
}
