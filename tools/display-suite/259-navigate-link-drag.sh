# A link dragged out of a page: onto the bookmarks bar at a place and into a
# folder on it, by its words or its picture's; a page may refuse, Escape gives
# it up, and letting go never opens it. Skipped where WebKit is not installed.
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
    cat >"$OUT/site/index.html" <<'EOF'
<!doctype html><title>A page</title>
<style>body{margin:0;font:20px sans-serif}a,p{display:block;height:100px;width:500px;margin:0}</style>
<a href="first.html">The first
link</a>
<a href="picture.html"><img alt="The picture" width=400 height=90
src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='40' height='9'%3E%3Crect width='40' height='9' fill='teal'/%3E%3C/svg%3E"></a>
<a id=no href="no.html">Not this one</a>
<p>No link.</p>
<script>document.getElementById('no').addEventListener('dragstart', e => e.preventDefault())</script>
EOF
    echo '<!doctype html><title>The first page</title>Opened.' >"$OUT/site/first.html"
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

    # The page's links, one below the other under the bar, 100 points each.
    link() { set -- $(point nav_line '"bookmark One"' 50 50) "$1"; echo "$(($(nav_left) + 200)) $(($2 + 70 + $3 * 100))"; }
    nav_left() { nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y.*/\1/'; }
    titled() { nav_line | grep -q "A page"; }

    pull $(link 0) $(point nav_line '"bookmark Two"' 10 50)
    shot MEM-1 link-bar >/dev/null; sleep 1.5
    drop
    check "$(yes_if 'kept 1 "One,The first link,Two,News,Three" && titled')" "a link dropped between two: kept there, by its words, and not opened ($(names 1))"
    check "$(yes_if 'grep -q " http://127.0.0.1:$port/first.html The first link\$" "$marks"')" "its address"
    pull $(link 1) $(point nav_line '"folder News"' 50 50)
    drop
    check "$(yes_if 'kept 5 "Inside,The picture" && titled')" "a picture in a link, onto a folder: the link goes in ($(names 5))"

    # Off the page in one step: the page hears of it after the pointer has left.
    vctl pointer $(link 0) >/dev/null; sleep 0.3
    to=$(point nav_line '"bookmark Three"' 80 50)
    vctl press left >/dev/null; vctl pointer $to >/dev/null; sleep 0.4
    vctl pointer $((${to% *} + 1)) ${to#* } >/dev/null; sleep 0.3
    drop
    check "$(yes_if 'kept 1 "One,The first link,Two,News,Three,The first link"')" "pulled off the page at once ($(names 1))"

    same='One,The first link,Two,News,Three,The first link'
    pull $(link 2) $(point nav_line '"bookmark Two"' 10 50)
    drop; sleep 1
    check "$(yes_if 'kept 1 "$same" && titled')" "a link whose page refuses the drag: nothing ($(names 1))"
    pull $(link 0) $(point nav_line '"bookmark Two"' 10 50)
    vctl key Escape >/dev/null; sleep 0.3
    drop; sleep 1
    check "$(yes_if 'kept 1 "$same" && titled')" "Escape: nothing kept, nothing opened ($(names 1))"
    pull $(link 0) $(link 3)
    drop; sleep 1
    check "$(yes_if 'kept 1 "$same" && titled')" "let go over the page: nothing kept, nothing opened"

    # A click is still a click.
    vctl pointer $(link 0) >/dev/null; sleep 0.3
    vctl press left >/dev/null; vctl release left >/dev/null
    went() { nav_line | grep -q "The first page"; }
    check "$(yes_if 'wait_for 8 went')" "then a click opens it"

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
