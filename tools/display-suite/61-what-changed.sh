# Start page milestone 1, step 5: What changed. A part of a page selected and
# watched from the page's right-click menu (Watch Part of This Page…, with
# the text selected: the selection is the part; 209 drags an area out), a note saying
# so; the start page lists the watch. The part changed on the server, then
# Check Now: the web service reads the page again in a view nobody sees, and
# the start page shows the part as it was and as it is. Opened from there,
# the change is looked at: the next start page has nothing new. Unwatched
# from the list of watches. Skipped where WebKit is not installed.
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
    shop() { # shop <price>: the page, its price chosen on load (as a person would select it)
        cat > "$site/shop.html" <<EOF
<!doctype html><title>Suite Shop</title>
<body style="margin:0;font:20px sans-serif">
<div style="height:260px;background:#eef"><p id="price" style="margin:0;padding:80px 40px;font-size:48px">$1</p></div>
<p>Free shipping on everything.</p>
<script>window.getSelection().selectAllChildren(document.getElementById("price"));</script>
</body>
EOF
    }
    shop '$199.99'
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
class H(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        self.send_header('Cache-Control', 'no-store')
        super().end_headers()
h = functools.partial(H, directory='$site')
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

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "Watch a page, or part of one"')" "nothing watched: the start page says how to watch"

    vctl act "$(w)" "$(node 'field "Address"')" set "$url" >/dev/null
    vctl act "$(w)" "$(node 'field "Address"')" press >/dev/null
    check "$(yes_if 'titled "Suite Shop — Navigate"')" "the shop's page opened ($(nav_title))"
    sleep 0.8
    # A right click on the selected price, then Watch Part of This Page… (the
    # selection is the part): third from the menu's foot, above Take
    # Screenshot and View Page Source, whatever is above it.
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl pointer $((x + 120)) $((y + 84 + 130)) >/dev/null; sleep 0.2
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.6
    shot MEM-1 part-menu >/dev/null
    for _ in 1 2 3; do vctl key Up >/dev/null; sleep 0.1; done
    vctl key Return >/dev/null
    check "$(yes_if 'has "199.99.*when it changes"')" "Watch Part of This Page…: a note says the selected price is watched"

    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'has "Watching 1 page"')" "the start page lists the watch"
    check "$(yes_if 'has "Nothing new since you last looked."')" "nothing changed yet"

    shop '$179.99'
    vctl act "$(w)" "$(node 'button "Check watched pages now"')" press >/dev/null
    check "$(yes_if 'has "label \"\$179.99\"" 300')" "Check Now: the page read again, the new price shown"
    check "$(yes_if 'has "label \"\$199.99\""')" "beside the old one"
    # Its picture, made of the frame the reading drew (no page fetched for
    # it): kept beside the watches, the part watched in it (the price's pale
    # blue band), shown on the start page.
    pics=$home/.local/share/vergence/web/watch-pictures
    i=0; while ! ls "$pics"/*.png >/dev/null 2>&1 && [ $i -lt 40 ]; do sleep 0.1; i=$((i + 1)); done
    pic=$(ls "$pics"/*.png 2>/dev/null | head -1)
    size=$([ -n "$pic" ] && od -An -tu1 -j16 -N8 "$pic" | awk '{ printf "%d %d", $3*256+$4, $7*256+$8 }')
    check "$(yes_if "[ '$size' = '192 136' ]")" "the watch's picture kept (${size:-none})"
    check "$(yes_if "[ -n '$pic' ] && [ \"\$(stat -c %a '$pic')\" = 600 ]")" "the person's alone"
    blue=$([ -n "$pic" ] && python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$pic')
px = region.region(img, 0, 0, img[0], img[1])
print(sum(1 for p in px if p[2] > p[0] + 10 and p[0] > 200))" 2>/dev/null)
    check "$(yes_if "[ '${blue:-0}' -gt 2000 ]")" "the price's band in it (${blue:-0} of its pixels)"
    check "$(yes_if 'has "Picture of Suite Shop"' )" "and shown beside the watch"
    sleep 0.5
    shot MEM-1 changed >/dev/null

    vctl act "$(w)" "$(node 'button "Open Suite Shop')" press >/dev/null
    check "$(yes_if 'titled "Suite Shop — Navigate"')" "Open: the page in the tab ($(nav_title))"
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'has "Nothing new since you last looked."')" "looked at: nothing new on the next start page"

    # The watched pages are listed whenever the part is open.
    check "$(yes_if 'has "choice \"How often Suite Shop"')" "the list: how often each is read"
    # The whole part folds away, and that is kept; Show brings it back.
    prefs=$HEADLESS_HOME/.local/state/vergence/navigate-prefs
    vctl act "$(w)" "$(node 'button "Hide What changed"')" press >/dev/null
    check "$(yes_if 'gone "choice \"How often Suite Shop"')" "Hide: What changed folded away"
    check "$(yes_if "grep -q '^start-hide changes' '$prefs'")" "and kept so"
    vctl act "$(w)" "$(node 'button "Show What changed"')" press >/dev/null
    check "$(yes_if 'has "choice \"How often Suite Shop"')" "Show: there again"
    check "$(yes_if "! grep -q '^start-hide changes' '$prefs'")" "and that kept too"
    vctl act "$(w)" "$(node 'button "Unwatch Suite Shop')" press >/dev/null
    check "$(yes_if 'has "Watch a page, or part of one"')" "Unwatch: nothing watched again"
    check "$(yes_if "! ls '$pics'/*.png >/dev/null 2>&1")" "and its picture gone"
    kill $srv 2>/dev/null
}
