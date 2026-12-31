# Navigate's star: a page bookmarked with one press (into Other Bookmarks,
# the star then filled), its editor opened by a second press (name, folder,
# Remove, Cancel, Done), the change kept by the web service in its file;
# Escape and Cancel close the editor keeping nothing; Remove takes the
# bookmark away and the star empties again. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HEADLESS_HOME
    marks=$home/.local/share/vergence/web/bookmarks
    rm -f "$home/.local/state/vergence/navigate-tabs" "$marks"
    page=$ROOT/tools/display-suite/web/page.html
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    kept() { i=0; while ! grep -q "$1" "$marks" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$marks" 2>/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser file://$page" >/dev/null
    check "$(yes_if 'has "button \"Bookmark This Page\""')" "a page: the star, empty"
    press 'button "Bookmark This Page"'
    check "$(yes_if 'has "button \"Edit This Bookmark\""')" "pressed: the page bookmarked, the star filled"
    check "$(yes_if "kept '^mark [0-9]* 2 [0-9]* file://$page '")" "kept in Other Bookmarks, in the service's file"
    shot MEM-1 star-filled >/dev/null; sleep 2

    # The editor: a new name and the Toolbar, kept with Done.
    press 'button "Edit This Bookmark"'
    check "$(yes_if 'has "choice \"Folder\""')" "pressed again: the editor"
    vctl act "$(w)" "$(node 'field "Name"')" set "Suite page" >/dev/null
    vctl act "$(w)" "$(node 'choice "Folder"')" set "Toolbar" >/dev/null
    shot MEM-1 star-editor >/dev/null; sleep 2
    press 'button "Done"'
    check "$(yes_if 'gone "choice \"Folder\""')" "Done: the editor closed"
    check "$(yes_if "kept '^mark [0-9]* 1 [0-9]* file://$page Suite page\$'")" "the new name and folder kept"
    check "$(yes_if '[ "$(ls -l "$marks" | cut -c1-10)" = "-rw-------" ]')" "the file is the person's alone"

    # Escape keeps nothing typed.
    press 'button "Edit This Bookmark"'
    has "choice \"Folder\"" >/dev/null
    vctl act "$(w)" "$(node 'field "Name"')" set "Not kept" >/dev/null
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null
    check "$(yes_if 'gone "choice \"Folder\""')" "Escape: the editor closed"
    sleep 0.5
    check "$(yes_if "! grep -q 'Not kept' '$marks'")" "nothing kept from it"

    # Cancel, the same with a press.
    press 'button "Edit This Bookmark"'
    has "choice \"Folder\"" >/dev/null
    vctl act "$(w)" "$(node 'field "Name"')" set "Not kept either" >/dev/null
    press 'button "Cancel"'
    check "$(yes_if 'gone "choice \"Folder\""')" "Cancel: the editor closed"
    sleep 0.5
    check "$(yes_if "! grep -q 'Not kept either' '$marks'")" "nothing kept from it"

    # Remove: the star empty again, the file without it.
    press 'button "Edit This Bookmark"'
    has "choice \"Folder\"" >/dev/null
    press 'button "Remove"'
    check "$(yes_if 'has "button \"Bookmark This Page\""')" "Remove: the star empty again"
    check "$(yes_if "kept '^vergence-bookmarks' && ! grep -q '^mark .*file:' '$marks'")" "the bookmark gone from the file"
}
