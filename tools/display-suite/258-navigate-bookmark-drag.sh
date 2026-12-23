# Bookmarks by dragging: along the bookmarks bar and into a folder on it, up and
# down the Bookmarks window's list and into a folder at its left; the page
# itself, by its site icon, onto the bar at a place. A line shows where a drop
# lands. Escape, or a drop anywhere else, changes nothing. Skipped where WebKit
# is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HEADLESS_HOME
    web=$home/.local/share/vergence/web
    marks=$web/bookmarks
    state=$home/.local/state/vergence
    mkdir -p "$web" "$state" "$OUT/site"
    rm -f "$state/navigate-tabs" "$web/trails"
    [ -f "$state/navigate-prefs" ] && cp "$state/navigate-prefs" "$OUT/prefs.before"
    echo "bookmarks-bar always" >"$state/navigate-prefs"
    cat >"$marks" <<'EOF'
vergence-bookmarks 1
last 2
mark 3 1 0 https://one.example/ One
mark 4 1 0 https://two.example/ Two
folder 5 1 0 News
mark 6 5 0 https://inside.example/ Inside
mark 7 1 0 https://three.example/ Three
folder 8 2 0 Later
EOF
    echo '<!doctype html><title>A page</title>Dropped on the bar.' >"$OUT/site/index.html"
    python3 -c "
import http.server, functools
H = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$OUT/site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), H)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" >"$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    port=$(cat "$OUT/port" 2>/dev/null)

    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v 'Bookmarks & History' | head -1; }
    lib_line() { vctl windows | grep '"Bookmarks & History"' | head -1; }
    # Where a thing in a window (nav_line, lib_line) is, on the screen: its left, top, width, height.
    place() {
        line=$($1); what=$2
        from=1; [ "$1" = lib_line ] && from='/Bookmarks & History/'
        set -- $(vctl tree | sed -n "$from,\$p" | grep -F "$what" | head -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/') \
            $(echo "$line" | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
        # A window with tabs counts its bar in; the Bookmarks window has none.
        case $line in *'Bookmarks & History'*) bar=0 ;; *) bar=36 ;; esac
        echo "$(($5 + $1)) $(($6 + $2 - bar)) $3 $4"
    }
    # Percents across and down it.
    point() { set -- $(place "$1" "$2") "$3" "$4"; echo "$(($1 + $3 * $5 / 100)) $(($2 + $4 * $6 / 100))"; }
    # Pressed at one point and pulled to another, still held.
    pull() {
        vctl pointer "$1" "$2" >/dev/null; sleep 0.2
        vctl press left >/dev/null; sleep 0.1
        vctl pointer $(($1 + 5)) $(($2 + 5)) >/dev/null; sleep 0.1
        vctl pointer $(($1 + 9)) $(($2 + 9)) >/dev/null; sleep 0.3
        vctl pointer "$3" "$4" >/dev/null; sleep 0.2
        vctl pointer $(($3 + 1)) "$4" >/dev/null; sleep 0.3
    }
    drop() { vctl release left >/dev/null; sleep 0.2; }
    # The names in a folder as the file has them, in order.
    names() { awk -v f="$1" '$3 == f { n = $1 == "folder" ? 5 : 6; s = $n; for (i = n + 1; i <= NF; i++) s = s " " $i; print s }' "$marks" | paste -sd, -; }
    kept() { i=0; while [ "$(names "$1")" != "$2" ] && [ $i -lt 40 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(names "$1")" = "$2" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill "$srv"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser http://127.0.0.1:$port/" >/dev/null
    shown() { vctl tree | grep -q '"bookmark One"' && nav_line | grep -q "A page"; }
    check "$(yes_if 'wait_for 15 shown')" "the page and the bookmarks bar"
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.5

    # Along the bar.
    pull $(point nav_line '"bookmark One"' 40 50) $(point nav_line '"bookmark Three"' 80 50)
    shot MEM-1 bar-line >/dev/null; sleep 1.5
    drop
    check "$(yes_if 'kept 1 "Two,News,Three,One"')" "on the bar: dropped past the last, it is last ($(names 1))"
    pull $(point nav_line '"bookmark One"' 40 50) $(point nav_line '"bookmark Two"' 10 50)
    drop
    check "$(yes_if 'kept 1 "One,Two,News,Three"')" "before the first, it is first ($(names 1))"
    pull $(point nav_line '"bookmark Three"' 40 50) $(point nav_line '"folder News"' 50 50)
    shot MEM-1 bar-folder >/dev/null; sleep 1.5
    drop
    check "$(yes_if 'kept 1 "One,Two,News" && kept 5 "Inside,Three"')" "on a folder, it goes in ($(names 1); $(names 5))"

    titled() { nav_line | grep -q "A page"; }
    # Given up, and let go where nothing takes it.
    pull $(point nav_line '"bookmark One"' 40 50) $(point nav_line '"bookmark Two"' 90 50)
    vctl key Escape >/dev/null; sleep 0.3
    shot MEM-1 bar-escape >/dev/null; sleep 1.5
    drop; sleep 1
    check "$(yes_if 'kept 1 "One,Two,News"')" "Escape: nothing moved ($(names 1))"
    pull $(point nav_line '"bookmark One"' 40 50) 960 600
    drop; sleep 1
    check "$(yes_if 'kept 1 "One,Two,News" && titled')" "let go over the page: nothing moved, nothing opened ($(names 1))"

    # The page itself.
    pull $(point nav_line 'button "Site' 50 50) $(point nav_line '"bookmark Two"' 10 50)
    drop
    check "$(yes_if 'kept 1 "One,A page,Two,News"')" "the page dropped between two: kept there, by its title ($(names 1))"

    # The Bookmarks window.
    vctl key ctrl+shift+o >/dev/null
    opened() { [ -n "$(lib_line)" ] && vctl tree | sed -n '/Bookmarks & History/,$p' | grep -q '"bookmark One"'; }
    check "$(yes_if 'wait_for 8 opened')" "the Bookmarks window"
    sleep 0.5
    pull $(point lib_line '"bookmark One"' 30 50) $(point lib_line '"bookmark Two"' 30 80)
    shot MEM-1 list-line >/dev/null; sleep 1.5
    drop
    check "$(yes_if 'kept 1 "A page,Two,One,News"')" "down the list: after the row it is let go on ($(names 1))"
    pull $(point lib_line '"folder News"' 30 50) $(point lib_line '"bookmark A page"' 30 10)
    drop
    check "$(yes_if 'kept 1 "News,A page,Two,One"')" "a folder up the list ($(names 1))"
    pull $(point lib_line '"folder News"' 30 50) $(point lib_line '"folder: News"' 50 50)
    drop; sleep 1
    check "$(yes_if 'kept 1 "News,A page,Two,One" && kept 5 "Inside,Three"')" "a folder on itself: nothing ($(names 1))"
    pull $(point lib_line '"bookmark Two"' 30 50) $(point lib_line '"folder: Later"' 50 50)
    shot MEM-1 list-folder >/dev/null; sleep 1.5
    drop
    check "$(yes_if 'kept 8 "Two" && kept 1 "News,A page,One"')" "into a folder at the left ($(names 8))"

    # As the other scenarios expect the test session's home.
    pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    kill "$srv" 2>/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    i=0; while spgrep -f "$TARGET/vergence-web\$" >/dev/null && [ $i -lt 60 ]; do sleep 0.1; i=$((i + 1)); done
    rm -f "$marks" "$web/trails" "$state/navigate-prefs"
    [ -f "$OUT/prefs.before" ] && cp "$OUT/prefs.before" "$state/navigate-prefs"
    true
}
