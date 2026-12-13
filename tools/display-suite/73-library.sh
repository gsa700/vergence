# Navigate's Bookmarks & History window: opened from the app menu's
# History (Ctrl+H) on History; the folders at the left
# with History last; a folder chosen shows what is in it; a search finds
# bookmarks and history alike; History lists the pages visited by day; a
# bookmark edited there is kept by the service. Skipped where WebKit is not
# installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HEADLESS_HOME
    marks=$home/.local/share/vergence/web/bookmarks
    rm -f "$home/.local/state/vergence/navigate-tabs" "$home/.local/share/vergence/web/trails" "$marks"
    page=$ROOT/tools/display-suite/web/page.html
    other=$ROOT/tools/display-suite/web/asks.html
    mkdir -p "$(dirname "$marks")"
    {
        echo "vergence-bookmarks 1"
        echo "last 2"
        echo "mark 3 1 0 file://$page Suite page"
        echo "folder 4 1 0 Radio"
        echo "mark 5 4 0 file://$other Inside the folder"
        echo "mark 6 2 0 https://example.org/ Elsewhere"
    } >"$marks"
    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v 'Bookmarks & History' | head -1; }
    lib_line() { vctl windows | grep '"Bookmarks & History"' | head -1; }
    w() { nav_line | cut -d' ' -f1; }
    lw() { lib_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/Bookmarks & History/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    # A control acted on once it is there (under load the tree catches up a
    # moment after the press before).
    press() { has "$1" >/dev/null; vctl act "$(lw)" "$(node "$1")" press >/dev/null; }
    set_to() { has "$1" >/dev/null; vctl act "$(lw)" "$(node "$1")" set "$2" >/dev/null; }
    kept() { i=0; while ! grep -q "$1" "$marks" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$marks"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser file://$page" >/dev/null
    i=0; while [ -z "$(nav_line)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 2
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+h >/dev/null
    i=0; while [ -z "$(lib_line)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ -n "$(lib_line)" ]')" "Ctrl+H: the Bookmarks & History window"
    check "$(yes_if 'has "Today" && has "button \"page web suite\""')" "on History: the page visited, under Today"
    check "$(yes_if 'has "button \"folder: Other Bookmarks\"" && has "button \"History\""')" "the folders at the left, History last"
    shot MEM-1 library-history >/dev/null; sleep 2

    press 'button "folder: Toolbar"'
    check "$(yes_if 'has "button \"bookmark Suite page\""')" "the Toolbar folder: its bookmark listed"
    shot MEM-1 library >/dev/null; sleep 2

    press 'button "folder: Radio"'
    check "$(yes_if 'has "button \"bookmark Inside the folder\""')" "a folder chosen: what is in it"

    set_to 'field "Search bookmarks and history"' "elsewhere"
    check "$(yes_if 'has "button \"bookmark Elsewhere\""')" "a search finds a bookmark in another folder"
    set_to 'field "Search bookmarks and history"' "web suite"
    check "$(yes_if 'has "button \"page web suite\""')" "and a page of history by its title"
    set_to 'field "Search bookmarks and history"' ""

    # Edited there: the service keeps the new name.
    press 'button "folder: Toolbar"'
    has 'button "bookmark Suite page"' >/dev/null
    press 'button "bookmark Suite page"'
    press 'button "Edit"'
    check "$(yes_if 'has "field \"Name\""')" "Edit: the name and address in place"
    set_to 'field "Name"' "Renamed page"
    press 'button "Save"'
    check "$(yes_if "kept '^mark 3 1 0 file://$page Renamed page\$'")" "Save: kept by the service"
    check "$(yes_if 'has "button \"bookmark Renamed page\""')" "and listed with its new name"

    # The test session's home as the other scenarios expect it.
    pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    rm -f "$marks"
}
