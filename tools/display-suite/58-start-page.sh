# Start page milestone 1, step 1: a new tab shows Navigate's start page,
# drawn by Navigate in the page's place: the search hint pointing at the
# address field, the Privacy Report card under the shield saying Protection
# is off, the keyboard in the address field. Opening an address leaves it;
# a new tab shows it again. Step 3: the hint and the shield's arrow go after
# five uses of the address field and three openings of the shield's panel,
# counted across starts. Step 6: a fresh start page starts no page process,
# so nothing is fetched. Skipped where WebKit is not installed.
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
    state=$HOME/.cache/vergence-headless/home/.local/state/vergence
    rm -f "$state/navigate-tabs" "$state/navigate-hints"
    # Nothing watched: a watch would be read in a page process of its own.
    rm -f "$HOME/.cache/vergence-headless/home/.local/share/vergence/web/watches"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'titled "Navigate"')" "Navigate opens with no address ($(nav_title))"
    check "$(yes_if 'in_tree "in the field above"')" "a new tab shows the start page"
    check "$(yes_if 'in_tree "Privacy Report"')" "and the Privacy Report card"
    check "$(yes_if 'in_tree "Turn Protection on"')" "saying Protection is off, a Turn On button on it"
    sleep 0.6
    shot MEM-1 start-page >/dev/null
    # Nothing is loaded for it: the web service has started no page process
    # (no page, so nothing fetched).
    svc=$(pgrep -n -x vergence-web)
    pages=$(pgrep -P "${svc:-0}" -f WebProcess | wc -l | tr -d ' ')
    check "$(yes_if "[ -n '$svc' ] && [ '$pages' = 0 ]")" "a fresh start page starts no page process (service ${svc:-none}, $pages)"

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
    svc=$(pgrep -n -x vergence-web)
    pages=$(pgrep -P "${svc:-0}" -f WebProcess | wc -l | tr -d ' ')
    check "$(yes_if "[ '$pages' -gt 0 ]")" "a page's process found where the start page had none ($pages)"
    check "$(yes_if '! vctl tree | grep -q "in the field above"')" "its tab shows the page, not the start page"
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'in_tree "in the field above"')" "Ctrl+T: the new tab shows the start page"
    sleep 0.6
    shot MEM-1 start-page-second >/dev/null
    vctl key ctrl+w >/dev/null
    check "$(yes_if 'titled "web suite — Navigate"')" "Ctrl+W: the page again ($(nav_title))"
    check "$(yes_if '! vctl tree | grep -q "in the field above"')" "and no start page over it"

    # The hints, one use short of going each (as a past start left them).
    vctl key ctrl+w >/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    printf 'searches 4\nshield 2\n' > "$state/navigate-hints"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'in_tree "in the field above"')" "four uses of the address field: its hint still shown"
    check "$(yes_if 'in_tree "settings are under the shield"')" "two openings of the shield: its arrow still shown"
    w=$(nav_line | cut -d' ' -f1)
    node() { vctl tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    vctl act "$w" "$(node 'field "Address"')" set "file://$page" >/dev/null
    vctl act "$w" "$(node 'field "Address"')" press >/dev/null
    check "$(yes_if 'titled "web suite — Navigate"')" "the fifth use opens the page ($(nav_title))"
    vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
    in_tree 'Forget this site' >/dev/null
    vctl focus "$w" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'in_tree "Privacy Report"')" "a new tab: the start page"
    check "$(yes_if '! vctl tree | grep -q "in the field above"')" "without the address field's hint"
    check "$(yes_if '! vctl tree | grep -q "settings are under the shield"')" "or the shield's arrow"
    check "$(yes_if "grep -q 'searches 5' '$state/navigate-hints' && grep -q 'shield 3' '$state/navigate-hints'")" "the counts kept for the next start"
    sleep 0.6
    shot MEM-1 hints-gone >/dev/null
}
