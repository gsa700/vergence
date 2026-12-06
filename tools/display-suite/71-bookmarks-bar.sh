# Navigate's bookmarks toolbar: by default on new tabs only (on the start
# page, out of the way once a bookmark is chosen, not over pages); always,
# a row under the
# address field with the Toolbar folder's bookmarks, a folder's as a menu,
# "»" for those that don't fit; a bookmark pressed opens in the tab; the
# page's glass reaches under the row. A folder of more than a menu holds,
# with names longer than a menu line takes (a browser's import has both),
# opens its menu and Navigate stays. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HOME/.cache/vergence-headless/home
    marks=$home/.local/share/vergence/web/bookmarks
    prefs=$home/.local/state/vergence/navigate-prefs
    rm -f "$home/.local/state/vergence/navigate-tabs" "$prefs"
    page=$ROOT/tools/display-suite/web/page.html
    other=$ROOT/tools/display-suite/web/asks.html
    mkdir -p "$(dirname "$marks")" "$(dirname "$prefs")"
    {
        echo "vergence-bookmarks 1"
        echo "last 2"
        echo "mark 3 1 0 file://$page Suite page"
        echo "folder 4 1 0 Radio"
        echo "mark 5 4 0 file://$other Inside the folder"
        echo "mark 6 4 0 file://$other $(printf 'A page title far longer than a menu line takes %.0s' 1 2 3)"
        i=100
        while [ $i -lt 170 ]; do
            echo "mark $i 4 0 file://$other In the folder, number $i"
            i=$((i + 1))
        done
        i=10
        while [ $i -lt 24 ]; do
            echo "mark $i 1 0 file://$page A bookmark with a long name, number $i"
            i=$((i + 1))
        done
    } >"$marks"
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    # The window this scenario started, by its pid.
    close_nav() {
        pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
        [ -n "$pid" ] && kill "$pid" 2>/dev/null
        i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser file://$other" >/dev/null
    has 'button "Bookmark This Page"' >/dev/null
    check "$(yes_if '! tree | grep -q "bookmark Suite page"')" "by default, not over a page"
    close_nav

    # A new tab (no page asked, no tabs kept): the start page, the toolbar
    # on it; a bookmark chosen, its page, and the toolbar out of the way.
    rm -f "$home/.local/state/vergence/navigate-tabs"
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"bookmark Suite page\""')" "a new tab: the bookmarks toolbar on it"
    shot MEM-1 bookmarks-new-tab >/dev/null; sleep 2
    press 'button "bookmark Suite page"'
    check "$(yes_if 'has "field \"Address\".*page.html"')" "a bookmark chosen: its page"
    i=0; while tree | grep -q "bookmark Suite page" && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '! tree | grep -q "bookmark Suite page"')" "and the toolbar out of the way"
    close_nav

    echo "bookmarks-bar always" >"$prefs"
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser file://$other" >/dev/null
    check "$(yes_if 'has "button \"bookmark Suite page\""')" "always: the bookmarks toolbar over a page"
    check "$(yes_if 'has "button \"folder Radio\""')" "its folder in it"
    check "$(yes_if 'has "button \"More bookmarks\""')" "» for those that don't fit"
    shot MEM-1 bookmarks-bar >/dev/null; sleep 2
    press 'button "bookmark Suite page"'
    check "$(yes_if 'has "field \"Address\".*page.html"')" "a bookmark pressed: its page in the tab"
    sleep 1
    shot MEM-1 bookmarks-bar-page >/dev/null; sleep 2
    # A folder: its menu straight down from it, all 72, scrolling (bookmark
    # menus milestone 1): End reaches the last, Return opens it.
    press 'button "folder Radio"'
    sleep 1
    shot MEM-1 bookmarks-folder-menu >/dev/null; sleep 2
    check "$(yes_if '[ -n "$(nav_line)" ]')" "a folder of 72 with a long name: its menu, Navigate still there"
    check "$(yes_if 'grep -q "right-click menu: 72 lines" "$HOME/.cache/vergence-headless/server.log"')" "the whole folder in its menu (72 lines)"
    vctl key End >/dev/null
    sleep 1
    shot MEM-1 bookmarks-folder-end >/dev/null; sleep 2
    vctl key Return >/dev/null
    check "$(yes_if 'has "field \"Address\".*asks.html"')" "End, then Return: the last bookmark opened"
    vctl key Escape >/dev/null
    # The menu in the window's meaning: every line, those scrolled out of
    # view too, and a press on one (an agent's) opens it.
    press 'button "bookmark Suite page"'
    has 'field "Address".*page.html' >/dev/null
    press 'button "folder Radio"'
    check "$(yes_if 'has "menu \"Menu\""')" "the open menu in the window's tree"
    check "$(yes_if 'has "menuitem \"In the folder, number 150\".*hidden"')" "a line scrolled out of view listed, marked hidden"
    tree | grep -E 'menu|In the folder, number 1(00|50)' | head -4 > "$OUT/menu-tree.txt"
    press 'menuitem "In the folder, number 150"'
    check "$(yes_if 'has "field \"Address\".*asks.html"')" "pressed through the tree: that bookmark opened"
    check "$(yes_if '! tree | grep -q "menu \"Menu\""')" "and the menu gone from the tree"
    # The test session's home outlives the scenario: the toolbar back to its default
    # and the bookmarks gone, as the other scenarios expect.
    close_nav
    rm -f "$prefs" "$marks"
}
