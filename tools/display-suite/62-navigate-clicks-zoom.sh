# Navigate: a link clicked with the middle button or Ctrl held opens in a
# new tab behind (the page stays in front); with Shift held, in a new tab in
# front. Ctrl+= zooms the page, a badge in the toolbar says how far, kept for
# the site; Ctrl+0 back to its size; Zoom text only in the settings window,
# kept. Protection's panel closes at a click on the toolbar. Navigate offered
# as a web browser (its desktop entry's types). Skipped where WebKit is not
# installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    check "$(yes_if "grep -q '^MimeType=.*x-scheme-handler/https' '$ROOT/data/applications/vergence-browser.desktop'")" \
        "Navigate's entry names the web's types (offered in Default apps)"
    home=$HOME/.cache/vergence-headless/home
    state=$home/.local/state/vergence
    rm -f "$state/navigate-tabs" "$state/navigate-zoom"
    site=$OUT/site
    mkdir -p "$site"
    printf '<!doctype html><title>Links</title><body style="margin:0"><a href="b.html" style="display:block;height:320px;font-size:40px;background:#eef">next page</a><p>below</p></body>\n' > "$site/links.html"
    printf '<!doctype html><title>Page B</title><body><h1>B</h1></body>\n' > "$site/b.html"

    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v '"Navigate Settings"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    w() { nav_line | cut -d' ' -f1; }
    # The tabs as Navigate keeps them: how many, and which is in front.
    tabs() { tail -n +2 "$state/navigate-tabs" 2>/dev/null | grep -c .; }
    front() { head -1 "$state/navigate-tabs" 2>/dev/null | sed 's/front //'; }
    # The file is written at most every 5 s (a page changing its address in
    # a loop would sync the disk each time): up to 8 s for it.
    tabs_are() { i=0; while [ "$(tabs)" != "$1" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(tabs)" = "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser file://$site/links.html" >/dev/null
    check "$(yes_if 'titled "Links — Navigate"')" "the page with a link ($(nav_title))"
    sleep 0.8
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl pointer $((x + 200)) $((y + 84 + 150)) >/dev/null; sleep 0.2

    vctl press middle >/dev/null; vctl release middle >/dev/null
    check "$(yes_if 'tabs_are 2')" "the middle button: a second tab ($(tabs))"
    check "$(yes_if '[ "$(front)" = 0 ] && titled "Links — Navigate"')" "behind: the page still in front ($(nav_title))"

    vctl hold ctrl >/dev/null
    vctl press left >/dev/null; vctl release left >/dev/null
    vctl let-go ctrl >/dev/null
    check "$(yes_if 'tabs_are 3')" "Ctrl+click: a third tab ($(tabs))"
    check "$(yes_if 'titled "Links — Navigate"')" "behind as well ($(nav_title))"

    vctl hold shift >/dev/null
    vctl press left >/dev/null; vctl release left >/dev/null
    vctl let-go shift >/dev/null
    check "$(yes_if 'titled "Page B — Navigate"')" "Shift+click: the link's tab in front ($(nav_title))"
    check "$(yes_if 'tabs_are 4')" "a fourth tab ($(tabs))"

    # Zoom, on the page in front (a file's page: kept under "file:").
    vctl key ctrl+= >/dev/null
    check "$(yes_if 'has "Zoom 110%"')" "Ctrl+=: the page zoomed, the toolbar's badge says 110%"
    check "$(yes_if "grep -q '^file: 1.1' '$state/navigate-zoom'")" "kept for its site"
    sleep 0.4
    shot MEM-1 zoomed >/dev/null
    vctl key ctrl+0 >/dev/null
    check "$(yes_if 'gone "Zoom 110%"')" "Ctrl+0: back to its size, no badge"

    # Protection's panel, then a click on the address field: it closes
    # (before the settings window opens: its Protection page names the
    # same switch).
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl act "$(w)" "$(node 'button "Protection"')" press >/dev/null
    check "$(yes_if 'has "switch \"Protection for every site\""')" "the shield's panel open"
    vctl pointer $((x + 300)) $((y + 60)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'gone "switch \"Protection for every site\""')" "a click on the address field closes it"
    vctl key Escape >/dev/null

    vctl key ctrl+, >/dev/null
    i=0; while ! vctl windows | grep -q '"Navigate Settings"' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    vctl act "$sw" "$(node 'button "page: Pages"')" press >/dev/null
    check "$(yes_if 'has "switch \"Zoom text only\""')" "the settings window's Pages: Zoom text only"
    vctl act "$sw" "$(node 'switch "Zoom text only"')" press >/dev/null
    i=0; while ! grep -q '^text-only 1' "$state/navigate-zoom" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q '^text-only 1' '$state/navigate-zoom'")" "turned on, and kept"
    sleep 0.4
    shot MEM-1 pages-settings >/dev/null


}
