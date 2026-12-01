# Navigate's start page is in a tab's history: a page opened from it (the
# address field) goes Back to it, past the page's own history, and Forward
# to the page again, kept behind it, without loading it again; a tab that
# opened on a page has no start page behind it. Skipped where WebKit is not
# installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    rm -f "$HOME/.cache/vergence-headless/home/.local/state/vergence/navigate-tabs"
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    enabled() { tree | grep -F "$1" | head -1 | grep -qv '\[off\]'; }
    turns_on() { i=0; while ! enabled "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; enabled "$1"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "Privacy Report"')" "a new window: the start page"
    check "$(yes_if '! enabled "button \"Back\""')" "Back goes nowhere from it"
    # A page opened from its address field (nothing serves it: a navigation
    # all the same, its error page shown).
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl type "localhost" >/dev/null; sleep 0.3
    vctl key Return >/dev/null
    check "$(yes_if 'gone "Privacy Report"')" "the page opened from it, the start page gone"
    check "$(yes_if 'turns_on "button \"Back\""')" "Back can go somewhere: the start page"
    # The page's load over (its error page shown) before going back.
    sleep 2
    press 'button "Back"'
    check "$(yes_if 'has "Privacy Report"')" "Back: the start page again"
    check "$(yes_if 'turns_on "button \"Forward\""')" "Forward can go to the page"
    press 'button "Forward"'
    check "$(yes_if 'gone "Privacy Report"')" "Forward: the page again"
}
