# Web milestone 2, step 3: what a page asks of its program, through the web
# service (vweb as the program): find and its matches, a select list
# answered with Choose, a link to a new window, the page's alert, confirm and
# prompt answered, a permission granted, a right click's facts, a download
# saved where the program says, editing commands, the top inset moving the
# page below a program's glass, a load that fails, how the page came.
# Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    page=$ROOT/tools/display-suite/web/asks.html
    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log" "$OUT/hello.txt"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 $TARGET/vweb open "\$1" file://$page <"$fifo" >"$log" 2>"$OUT/vweb.err"
EOF
    # said <pattern>: up to 8 s for vweb to print a line matching it.
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }
    # last_title: the title vweb printed last.
    last_title() { grep '^title' "$log" | tail -1 | cut -c7-; }
    # titled <text>: up to 8 s for the last title to be exactly that.
    titled() { i=0; while [ "$(last_title)" != "$1" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_title)" = "$1" ]; }
    # ask_of <kind word>: the number of the last question of that kind.
    ask_of() { grep "^$1 " "$log" | tail -1 | cut -d' ' -f2; }
    click() { vctl pointer $((x + 20 + $1)) $((y + 20 + $2)) >/dev/null; sleep 0.2; vctl press "${3:-left}" >/dev/null; vctl release "${3:-left}" >/dev/null; }
    mean() {
        python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$1'), $2, $3, $4, $5)
print(*(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))"
    }
    near_color() { set -- $1 $2 $3 $4; [ $((${1} - $4)) -le 12 ] && [ $(($4 - ${1})) -le 12 ] && [ $((${2} - $5)) -le 12 ] && [ $(($5 - ${2})) -le 12 ] && [ $((${3} - $6)) -le 12 ] && [ $(($6 - ${3})) -le 12 ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vnative --title web-asks --size 640x500 --region 20,20,600,450 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    check "$(yes_if 'said "^title asks"')" "the page opens in the region"
    check "$(yes_if 'said "^security local"')" "a file is told as local"
    sleep 0.5
    set -- $(win_geo web-asks)
    x=$1 y=$2
    vctl focus "$(win_index web-asks)" >/dev/null
    sleep 0.3

    # Find.
    echo "find needle" >&9
    check "$(yes_if 'said "^found 3"')" "find: three matches, case aside"
    echo "findend" >&9
    echo "findcase needle" >&9
    check "$(yes_if 'said "^found 2"')" "find with case: two"
    echo "findend" >&9

    # A select list, answered by the program.
    click 300 80
    check "$(yes_if 'said "^select .* 5$"')" "the select list told with its five lines ($(grep '^select' "$log" | tail -1))"
    check "$(yes_if 'said "^  1 Citrus.*\[group\]"')" "its group heading marked"
    check "$(yes_if 'said "^  4 Pear.*\[disabled\]"')" "its disabled line marked"
    echo "choose 3" >&9
    check "$(yes_if 'titled "chose:o"')" "Choose picks Orange ($(last_title))"

    # A link to a new window: asked of the program, not opened.
    click 300 140
    check "$(yes_if 'said "^newview https://example.org/new user"')" "a link with a target asks for a new view"

    # The page's own dialogs.
    click 100 80
    check "$(yes_if 'said "^dialog [0-9]* alert hello"')" "alert told"
    echo "answer $(ask_of dialog) yes" >&9
    check "$(yes_if 'titled alerted')" "alert answered, the page goes on"
    click 100 140
    check "$(yes_if 'said "^dialog [0-9]* confirm sure?"')" "confirm told"
    echo "answer $(ask_of dialog) yes" >&9
    check "$(yes_if 'titled confirm:true')" "confirm answered yes ($(last_title))"
    click 100 200
    check "$(yes_if 'said "^dialog [0-9]* prompt name?"')" "prompt told"
    echo "answer $(ask_of dialog) yes abc" >&9
    check "$(yes_if 'titled prompt:abc')" "prompt answered with text ($(last_title))"

    # A permission.
    click 100 260
    check "$(yes_if 'said "^permission [0-9]* notifications file://"')" "notifications asked for ($(grep '^permission' "$log" | tail -1))"
    echo "answer $(ask_of permission) yes" >&9
    check "$(yes_if 'titled notify:granted')" "granted ($(last_title))"

    # A right click: what is under it, for the program's own menu.
    click 300 140 right
    check "$(yes_if 'said "^menu .* link=https://example.org/new"')" "a right click on a link told with its address"

    # A download, saved where the program says.
    click 100 320
    check "$(yes_if 'said "^download [0-9]* data:.* hello.txt"')" "a download told with its name"
    echo "save $(ask_of download) $OUT/hello.txt" >&9
    check "$(yes_if 'said "^downloaded [0-9]* /"')" "it is saved ($(grep '^downloaded' "$log" | tail -1))"
    check "$(yes_if "grep -q 'hello download' '$OUT/hello.txt' 2>/dev/null")" "with the page's bytes"

    # Editing commands.
    click 320 198
    sleep 0.3
    vctl type "xyz" >/dev/null
    check "$(yes_if 'titled typed:xyz')" "typing into the field"
    echo "selectall" >&9
    echo "cut" >&9
    check "$(yes_if 'titled typed:')" "Select All then Cut empties it ($(last_title))"

    # The top inset: the page laid out below the program's glass. WebKit
    # carries the page's top color up into the inset (as Safari tints its
    # bar), so the bar's lower edge is what moves: 40 points down, then 140.
    s=$(shot MEM-1 before-inset)
    bar=$(mean "$s" $((x + 20 + 300)) $((y + 20 + 10)) 40 20)
    below=$(mean "$s" $((x + 20 + 300)) $((y + 20 + 46)) 40 6)
    check "$(yes_if "near_color '$bar' 224 32 32")" "the page's red bar at the region's top ($bar)"
    check "$(yes_if "! near_color '$below' 224 32 32")" "and nothing red below its 40 points ($below)"
    echo "inset 100" >&9
    sleep 1
    s=$(shot MEM-1 after-inset)
    moved=$(mean "$s" $((x + 20 + 300)) $((y + 20 + 120)) 40 10)
    below=$(mean "$s" $((x + 20 + 300)) $((y + 20 + 146)) 40 6)
    check "$(yes_if "near_color '$moved' 224 32 32")" "with an inset of 100, the bar laid out 100 points down ($moved)"
    check "$(yes_if "! near_color '$below' 224 32 32")" "its lower edge at 140 ($below)"
    # The orange mark (50 to 90 points down) moves to 150: nothing of the
    # page as it was may stay in the band (the whole view drawn again).
    mark=$(mean "$s" $((x + 20 + 450)) $((y + 20 + 160)) 60 20)
    stale=$(mean "$s" $((x + 20 + 450)) $((y + 20 + 60)) 60 20)
    check "$(yes_if "near_color '$mark' 255 153 0")" "the orange mark moved down too ($mark)"
    # The band above the document is the page's background, cleared each
    # frame (our wpewebkit package's clear-every-frame patch, 2.54.3_3).
    check "$(yes_if "near_color '$stale' 255 255 255")" "and the band above the page white, nothing of it left there ($stale)"

    # A load that fails.
    echo "load http://nowhere.invalid/" >&9
    check "$(yes_if 'said "^failed http://nowhere.invalid/"')" "a failed load told ($(grep '^failed' "$log" | tail -1))"

    echo "close" >&9
    said '^closed' >/dev/null
    exec 9>&-
}
