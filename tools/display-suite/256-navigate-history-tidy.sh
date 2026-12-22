# Navigate's History, tidied: a heading for each day; a right click on a
# line opens its menu, a bookmark's too; Remove from History takes a page out
# of the list, every trail and the file; Forget This Site asks, then takes its
# pages. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HEADLESS_HOME
    web=$home/.local/share/vergence/web
    marks=$web/bookmarks
    mkdir -p "$web"
    rm -f "$home/.local/state/vergence/navigate-tabs" "$web/trails" "$marks"
    # At noon, so that no day's line is near its midnight.
    noon=$(date -d "today 12:00" +%s)
    old=$((noon - 11 * 86400))
    older=$((noon - 12 * 86400))
    {
        echo "trail 1 closed $old 2 "
        echo "page https://one.example/ First page"
        echo "page https://two.example/ Second page"
        echo "page https://a.two.example/deep Under the second"
        echo "at $older $old $old"
        echo "trail 2 closed $older 1 Kept by name"
        echo "page https://three.example/ Third page"
        echo "page https://one.example/ First page"
        echo "at $older $older"
    } >"$web/trails"
    printf 'vergence-bookmarks 1\nlast 3\nmark 3 1 0 https://kept.example/ Kept mark\n' >"$marks"
    page=$ROOT/tools/display-suite/web/page.html

    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v 'Bookmarks & History' | head -1; }
    lib_line() { vctl windows | grep '"Bookmarks & History"' | head -1; }
    lw() { lib_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/Bookmarks & History/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { has "$1" >/dev/null; vctl act "$(lw)" "$(node "$1")" press >/dev/null; }
    set_to() { has "$1" >/dev/null; vctl act "$(lw)" "$(node "$1")" set "$2" >/dev/null; }
    unkept() { i=0; while grep -q "$1" "$web/trails" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! grep -q "$1" "$web/trails"; }
    lines() { tree | grep -oE 'menuitem "[^"]*"' | sed -E 's/menuitem "(.*)"/\1/' | paste -sd, -; }
    listed() { i=0; while [ "$(lines)" != "$1" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(lines)" = "$1" ]; }
    # A right click on a line of the list.
    right_click() {
        has "$1" >/dev/null
        set -- $(tree | grep -F "$1" | head -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) .*/\1 \2/') \
            $(lib_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
        vctl pointer $(($3 + $1 + 120)) $(($4 + $2 + 8)) >/dev/null; sleep 0.3
        vctl press right >/dev/null; vctl release right >/dev/null
    }
    # The nth line that can be chosen, with the arrows and Enter.
    choose() { n=0; while [ $n -lt "$1" ]; do vctl key Down >/dev/null; sleep 0.1; n=$((n + 1)); done; vctl key Return >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser file://$page" >/dev/null
    i=0; while [ -z "$(nav_line)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 2
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key ctrl+h >/dev/null
    i=0; while [ -z "$(lib_line)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    vctl focus "$(lw)" >/dev/null; sleep 0.3

    # Without the year, or with it when that is another.
    said_day() { if [ "$(date -d "@$1" +%Y)" = "$(date +%Y)" ]; then LC_ALL=C date -d "@$1" "+%A, %B %-d"; else LC_ALL=C date -d "@$1" "+%A, %B %-d, %Y"; fi; }
    check "$(yes_if 'has "\"Today\"" && has "\"$(said_day $old)\"" && has "\"$(said_day $older)\""')" "a heading for each day ($(said_day $old), $(said_day $older))"
    shot MEM-1 days >/dev/null; sleep 1

    right_click 'button "page First page"'
    check "$(yes_if 'listed "Open,Open in New Tab,Copy Address,Bookmark,Remove from History,Forget This Site…"')" "a right click on a page: its menu ($(lines))"
    shot MEM-1 page-menu >/dev/null; sleep 1
    choose 3
    i=0; while ! vctl clipboard | grep -q "native client" && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
    # Pasted in the search field, to read it.
    set -- $(lib_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
    vctl pointer $(($1 + 200)) $(($2 + 29)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.2
    vctl key ctrl+v >/dev/null
    check "$(yes_if 'has "Search bookmarks and history\".*https://one.example/"')" "Copy Address: pasted, it is the page's"
    set_to 'field "Search bookmarks and history"' ""
    has '"Today"' >/dev/null

    right_click 'button "page First page"'
    listed "Open,Open in New Tab,Copy Address,Bookmark,Remove from History,Forget This Site…"
    choose 5
    check "$(yes_if 'gone "page First page"')" "Remove from History: gone from the list"
    check "$(yes_if 'has "page Second page" && has "page Third page"')" "the others still there"
    check "$(yes_if 'unkept "one.example"')" "and gone from both trails in the file, the named one too"

    # The whole site: asked first, and not on a No.
    right_click 'button "page Second page"'
    listed "Open,Open in New Tab,Copy Address,Bookmark,Remove from History,Forget This Site…"
    choose 6
    check "$(yes_if 'has "Forget two.example?"')" "Forget This Site: asked, the site named"
    shot MEM-1 forget >/dev/null; sleep 1
    press 'button "Cancel"'
    check "$(yes_if 'gone "Forget two.example?" && has "page Second page" && grep -q two.example "$web/trails"')" "Cancel: nothing gone"
    press 'button "Forget This Site…"'
    press 'button "Forget This Site now"'
    check "$(yes_if 'gone "page Second page" && gone "page Under the second" && has "page Third page"')" "answered yes: its pages gone, those under it too"
    check "$(yes_if 'unkept "two.example"')" "and from the file"

    # A search has no headings: its lines say their day (in the shot; the
    # tree has a line's name alone).
    set_to 'field "Search bookmarks and history"' "third"
    check "$(yes_if 'has "page Third page"')" "found by a search"
    shot MEM-1 found >/dev/null; sleep 1
    set_to 'field "Search bookmarks and history"' ""

    press 'button "folder: Toolbar"'
    right_click 'button "bookmark Kept mark"'
    check "$(yes_if 'listed "Open,Open in New Tab,Copy Address,Edit,Remove"')" "a right click on a bookmark: its menu ($(lines))"
    choose 4
    check "$(yes_if 'has "field \"Name\""')" "Edit from the menu"
    press 'button "Cancel"'
    right_click 'button "bookmark Kept mark"'
    listed "Open,Open in New Tab,Copy Address,Edit,Remove"
    choose 5
    check "$(yes_if 'gone "bookmark Kept mark"')" "Remove from the menu"

    # The test session's home as the other scenarios expect it.
    pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    i=0; while spgrep -f "$TARGET/vergence-web\$" >/dev/null && [ $i -lt 60 ]; do sleep 0.1; i=$((i + 1)); done
    rm -f "$marks" "$web/trails"
}
