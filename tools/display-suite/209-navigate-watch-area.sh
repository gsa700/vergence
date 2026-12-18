# Watch Part of This Page… with nothing selected: an area dragged out over
# the page, as Super+Shift+4 takes one. The picker comes over the page (a bar
# saying what to do); a drag around the price finds the part that holds it
# and asks before watching it; Watch: a note says so, and the watch is kept
# by the path to the price. A drag over nothing says there is nothing there;
# Escape closes the picker. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HEADLESS_HOME
    rm -rf "$home/.local/share/vergence/web/watches" "$home/.local/share/vergence/web/trails" \
        "$home/.local/share/vergence/web/watch-pictures" \
        "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    cat > "$site/shop.html" <<'EOF'
<!doctype html><title>Area Shop</title>
<body style="margin:0;font:20px sans-serif">
<div style="height:260px;background:#eef"><p id="price" style="margin:0;padding:80px 40px;font-size:48px">$249.00</p></div>
<p>Free shipping on everything.</p>
</body>
EOF
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    url=http://127.0.0.1:$(cat "$OUT/port")/shop.html

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt ${2:-100} ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    w() { nav_line | cut -d' ' -f1; }
    # The picker's top on the screen: the drawing "Area to watch" starts under the glass.
    glass() { tree | grep 'drawing "Area to watch"' | sed -E 's/.* at -?[0-9]+,(-?[0-9]+) .*/\1/'; }
    pick() { # pick: the right-click menu's Watch Part of This Page…, third from its foot
        vctl focus "$(w)" >/dev/null; sleep 0.3
        vctl pointer $((x + 900)) $((y + 600)) >/dev/null; sleep 0.2
        vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.6
        for _ in 1 2 3; do vctl key Up >/dev/null; sleep 0.1; done
        vctl key Return >/dev/null
    }
    drag() { # drag <x0> <y0> <x1> <y1>, in the page's points
        g=$(glass)
        vctl pointer $((x + $1)) $((y + g + $2)) >/dev/null; vctl press left >/dev/null
        vctl pointer $((x + ($1 + $3) / 2)) $((y + g + ($2 + $4) / 2)) >/dev/null; sleep 0.1
        vctl pointer $((x + $3)) $((y + g + $4)) >/dev/null; sleep 0.1
        vctl release left >/dev/null
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "Watch a page, or part of one"')" "the start page says how to watch a part"
    vctl act "$(w)" "$(node 'field "Address"')" set "$url" >/dev/null
    vctl act "$(w)" "$(node 'field "Address"')" press >/dev/null
    check "$(yes_if 'titled "Area Shop — Navigate"')" "the shop's page opened ($(nav_title))"
    sleep 0.8
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2

    pick
    check "$(yes_if 'has "Drag around the part of the page to watch"')" "Watch Part of This Page…: the picker over the page"
    check "$(yes_if 'has "drawing \"Area to watch\""')" "the area to drag out in"
    shot MEM-1 watch-area-picker >/dev/null
    # Around the price, a little wider than it: the price is found, not its band.
    drag 20 60 330 170
    check "$(yes_if 'has "Watch .*249[.]00.*?"')" "a drag around the price: it is found and asked about"
    shot MEM-1 watch-area-found >/dev/null
    vctl act "$(w)" "$(node 'button "Watch" at')" press >/dev/null
    check "$(yes_if 'has "Watching .*249[.]00.*when it changes"')" "Watch: a note says the price is watched"
    check "$(yes_if 'gone "Area to watch"')" "and the picker is gone"

    pick
    check "$(yes_if 'has "drawing \"Area to watch\""')" "the picker again"
    drag 700 500 900 640
    check "$(yes_if 'has "Nothing is in that area"')" "a drag over nothing: nothing there, said"
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null
    check "$(yes_if 'gone "Area to watch"')" "Escape: the picker closed"
    # The service writes its watches at most once a minute (and as it quits,
    # which a site just left can put off): the file holds the watch by the
    # price's own path, not the band around it.
    watches=$home/.local/share/vergence/web/watches
    i=0; while ! grep -q '#price' "$watches" 2>/dev/null && [ $i -lt 400 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "grep -q '#price' '$watches'")" "kept by the path to the price"
    kill $srv 2>/dev/null
}
