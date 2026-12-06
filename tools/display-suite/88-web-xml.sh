# WebKit's XML side, which runs on the libxml2 and libxslt carried inside the
# wpewebkit package: an XML document served over HTTP and styled by an XSLT
# stylesheet (the result page's title counts the items, its ground is the
# stylesheet's green), and an XHTML page with an internal DTD entity in its
# title and inline SVG (the orange rectangle top left, the page's blue beside
# it). Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    web=$ROOT/tools/display-suite/web
    web_line() { vctl windows | grep '"vergence-web-view"' | head -1; }
    web_title() { web_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    wait_title() { i=0; while ! web_title | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; }
    mean() {
        python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$1'), $2, $3, $4, $5)
print(*(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))"
    }
    near_color() { set -- $1 $2 $3 $4; [ $((${1} - $4)) -le 12 ] && [ $(($4 - ${1})) -le 12 ] && [ $((${2} - $5)) -le 12 ] && [ $(($5 - ${2})) -le 12 ] && [ $((${3} - $6)) -le 12 ] && [ $(($6 - ${3})) -le 12 ]; }

    # Over HTTP on this machine, as a feed arrives: a stylesheet beside a
    # file:// document is another origin to WebKit, and never loads.
    port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
    python3 -m http.server --bind 127.0.0.1 --directory "$web" "$port" >/dev/null 2>&1 &
    server_pid=$!
    sleep 0.5
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill "$server_pid"; return; }
    vctl spawn "$TARGET/vergence-web-view --size 800x600 http://127.0.0.1:$port/xml-feed.xml" >/dev/null
    wait_title "xslt items"
    check "$(yes_if "[ '$(web_title)' = 'xslt items 3' ]")" "XSLT: the stylesheet ran, titled from it ($(web_title))"
    sleep 1
    shot_png=$(picture "$(web_title)" "web-xslt")
    green=$(mean "$shot_png" 600 400 150 150)
    check "$(yes_if "near_color '$green' 32 160 96")" "XSLT: the stylesheet's ground ($green)"
    kill "$server_pid" 2>/dev/null

    headless "1920x1080 531x299@60" || { check 0 "headless session (xhtml)"; return; }
    vctl spawn "$TARGET/vergence-web-view --size 800x600 $web/xml-page.xhtml" >/dev/null
    wait_title "xhtml"
    check "$(yes_if "[ '$(web_title)' = 'xhtml entity' ]")" "XHTML: parsed as XML, its DTD entity expanded ($(web_title))"
    sleep 1
    shot_png=$(picture "$(web_title)" "web-xhtml")
    orange=$(mean "$shot_png" 50 50 200 150)
    blue=$(mean "$shot_png" 550 50 200 150)
    check "$(yes_if "near_color '$orange' 255 160 0")" "XHTML: the inline SVG rectangle ($orange)"
    check "$(yes_if "near_color '$blue' 48 96 208")" "XHTML: the page's ground ($blue)"
}
