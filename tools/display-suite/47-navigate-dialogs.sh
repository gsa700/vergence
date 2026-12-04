# Web milestone 2: a page's own dialogs in Navigate, as modal dialogs of its
# window naming the site that asks (here a local file: "A page"): confirm
# answered OK and Cancel, prompt answered with text, alert seen; and the
# clipboard between the page and Navigate, both ways. Skipped
# where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    page=$ROOT/tools/display-suite/web/asks.html
    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v '"A page"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    dialog() { vctl windows | grep '"A page"' | head -1 | cut -d' ' -f1; }
    opened() { i=0; while [ -z "$(dialog)" ] && [ $i -lt 60 ]; do sleep 0.1; i=$((i + 1)); done; [ -n "$(dialog)" ]; }
    node() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$1" "$(node "$1" "$2")" press >/dev/null; }
    click() { vctl pointer $((ox + $1)) $((oy + $2)) >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "sh -c 'VERGENCE_WEB_LINGER=3 exec $TARGET/vergence-browser $page 2>$OUT/nav.err'" >/dev/null
    check "$(yes_if 'titled "asks — Navigate"')" "the page opens ($(nav_title))"
    sleep 0.8
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2 w=$3 h=$4
    s=$(shot MEM-1 page)
    # The page's top: its red bar's first row inside the window, below the toolbar.
    oy=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$s')
for yy in range($y + 40, $y + $h):
    p = region.region(img, $x + 300, yy, 1, 1)[0]
    if abs(p[0] - 224) < 14 and abs(p[1] - 32) < 14 and abs(p[2] - 32) < 14:
        print(yy); break
else:
    print($y + 70)")
    ox=$x
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3

    click 100 140
    check "$(yes_if opened)" "confirm opens a dialog of the window, named for the site"
    d=$(dialog)
    sleep 0.5
    shot MEM-1 confirm >/dev/null
    check "$(yes_if 'vctl tree "$d" | grep -q "sure?"')" "with the page's question"
    press "$d" 'button "OK"'
    check "$(yes_if 'titled "confirm:true — Navigate"')" "OK answers yes ($(nav_title))"

    click 100 140
    opened >/dev/null; d=$(dialog)
    press "$d" 'button "Cancel"'
    check "$(yes_if 'titled "confirm:false — Navigate"')" "Cancel answers no ($(nav_title))"

    click 100 200
    opened >/dev/null; d=$(dialog)
    vctl act "$d" "$(node "$d" 'field "Answer"')" set abc >/dev/null
    press "$d" 'button "OK"'
    check "$(yes_if 'titled "prompt:abc — Navigate"')" "a prompt answered with text ($(nav_title))"

    click 100 80
    opened >/dev/null; d=$(dialog)
    press "$d" 'button "OK"'
    check "$(yes_if 'titled "alerted — Navigate"')" "an alert seen ($(nav_title))"

    # The clipboard, both ways: Navigate's address field to the page's field,
    # and the page's field back to the address field.
    vctl key ctrl+l >/dev/null; sleep 0.3
    vctl type "qzxq" >/dev/null
    vctl key ctrl+a >/dev/null; vctl key ctrl+c >/dev/null; sleep 0.3
    click 320 198; sleep 0.3
    vctl key ctrl+v >/dev/null
    check "$(yes_if 'titled "typed:qzxq — Navigate"')" "copied in Navigate, pasted in the page ($(nav_title))"
    vctl type "kv" >/dev/null
    titled "typed:qzxqkv — Navigate" >/dev/null
    vctl key ctrl+a >/dev/null; vctl key ctrl+c >/dev/null; sleep 0.3
    vctl key ctrl+l >/dev/null; sleep 0.3
    vctl key ctrl+v >/dev/null; sleep 0.5
    # The address field itself (the whole tree holds the page's field too,
    # where the text was typed, and would pass whether or not it pasted).
    check "$(yes_if 'vctl tree | grep -F "field \"Address\"" | grep -q qzxqkv')" "copied in the page, pasted in Navigate's address field"
}
