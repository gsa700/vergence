# Navigate's run of 2026-12-12: text selected in a page, right-clicked,
# offers "Search DuckDuckGo for" it, and "Go to" an address it names; each
# opens a new tab beside the page's own, as a link opened in a new tab does
# (a tab opened from a page goes after its opener and the tabs it opened
# before, not at the end). Zoom goes in even 10% steps.
# Pictures: selection-menu.png.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    state=$HEADLESS_HOME/.local/state/vergence
    rm -f "$state/navigate-tabs" "$state/navigate-zoom"
    site=$OUT/site
    mkdir -p "$site"
    # The address selected when the page loads, as a person's drag would.
    printf '%s\n' '<!doctype html><title>Words</title><body style="margin:0;font:40px sans-serif">' \
        '<p id="a" style="margin:0;padding:20px">news.example</p>' \
        '<p id="b" style="margin:0;padding:20px">pinch words</p>' \
        '<a href="b.html" style="display:block;padding:20px">a link</a>' \
        '<script>getSelection().selectAllChildren(document.getElementById("a"));' \
        'addEventListener("keydown",e=>{if(e.key==="b")getSelection().selectAllChildren(document.getElementById("b"))})</script></body>' > "$site/words.html"
    printf '<!doctype html><title>Page B</title><body><h1>B</h1></body>\n' > "$site/b.html"

    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v '"Navigate Settings"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 150 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    # A tab of the bar chosen by a click, k from the left.
    tab() { set -- $(vctl bar "$(w)" | awk -v k="$1" '$1 == "tab" && $2 == k { printf "%d %d\n", $3 + $5 / 2 + 40, $4 + $6 / 2 }') 0 0
        vctl pointer "$1" "$2" >/dev/null; sleep 0.1; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.6; }
    # The tabs in the bar's order, by what each shows, read by choosing
    # each in turn; the first is chosen again after.
    order() { n=$(vctl bar "$(w)" | grep -c '^tab '); k=0; out=
        while [ $k -lt "$n" ]; do tab $k
            out="$out$(tree | grep 'field "Address"' | grep -oE 'words.html|news.example|b.html' | head -1) "; k=$((k + 1)); done
        tab 0; echo "$out"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser file://$site/words.html" >/dev/null
    check "$(yes_if 'titled "Words — Navigate"')" "the page with words ($(nav_title))"
    sleep 0.8
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2
    vctl focus "$(w)" >/dev/null; sleep 0.3

    # Right-click the selected address.
    vctl pointer $((x + 60)) $((y + 84 + 45)) >/dev/null; sleep 0.2
    vctl press right >/dev/null; vctl release right >/dev/null
    check "$(yes_if 'has "menuitem \"Go to news.example\""')" "selected, an address offers Go to it"
    check "$(yes_if 'has "menuitem \"Search DuckDuckGo for .news.e"')" "and a search for it"
    shot MEM-1 selection-menu >/dev/null
    tree | grep -E 'menuitem' > "$OUT/selection-menu.txt"

    # Go to: a new tab beside this one, in front.
    press 'menuitem "Go to news.example"'
    check "$(yes_if 'has "field \"Address\".*news.example"')" "Go to: the address opened in front"
    o=$(order)
    check "$(yes_if "echo '$o' | grep -q '^words.html news.example'")" "in a new tab just after the page's ($o)"

    # Back to the page (order leaves the first tab chosen); a link with the
    # middle button: after the one it opened.
    check "$(yes_if 'titled "Words — Navigate"')" "back on the page ($(nav_title))"
    vctl pointer $((x + 60)) $((y + 84 + 215)) >/dev/null; sleep 0.2
    vctl press middle >/dev/null; vctl release middle >/dev/null
    i=0; while [ "$(vctl bar "$(w)" | grep -c '^tab ')" -lt 3 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    o=$(order)
    check "$(yes_if "echo '$o' | grep -q '^words.html news.example b.html'")" \
        "a link in a new tab goes after the ones the page opened before, not before them ($o)"

    # Words selected: searched for.
    # (The page selects them at b: a drag's selection, as the address's was.)
    vctl pointer $((x + 60)) $((y + 84 + 130)) >/dev/null
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.3
    vctl key b >/dev/null; sleep 0.3
    vctl press right >/dev/null; vctl release right >/dev/null
    check "$(yes_if 'has "menuitem \"Search DuckDuckGo for .pinch"')" "words selected: a search for them"
    check "$(yes_if '! tree | grep -q "menuitem \"Go to"')" "and no Go to"
    vctl key Escape >/dev/null

    # Zoom: even tenths.
    vctl key ctrl+= >/dev/null
    check "$(yes_if 'has "Zoom 110%"')" "Ctrl+=: 110%"
    vctl key ctrl+= >/dev/null
    check "$(yes_if 'has "Zoom 120%"')" "again: 120%, a tenth more"
    vctl key ctrl+0 >/dev/null

    pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
