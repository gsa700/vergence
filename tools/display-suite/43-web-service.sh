# Web milestone 2, step 2: the web service. A program's window (vnative)
# asks for a region; vweb, the program side of the web protocol, hands the
# region's token to vergence-web (started on demand), which fills the region
# with a page: the page's blocks inside the window at the region's place, a
# click and typing reaching the page through the server, the title, history
# and Back told over the protocol, Close ending the view, and the service
# gone a while after its last view. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    page=$ROOT/tools/display-suite/web/page.html
    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log"
    mkfifo "$fifo"
    # vweb's requests come from the fifo; held open here, so it never ends early.
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 $TARGET/vweb open "\$1" file://$page <"\${3:-$fifo}" >"\${2:-$log}" 2>>"$OUT/vweb.err"
EOF
    # said <pattern>: up to 8 s for vweb to print a line matching it.
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }
    # By its path as given or with links resolved (a checkout reached through
    # a link runs the program by its real path); never by name alone, which
    # would find the session on the monitors' own web service.
    real=$(cd "$TARGET" 2>/dev/null && pwd -P)
    service() { spgrep -f "$TARGET/vergence-web\$" >/dev/null || spgrep -f "$real/vergence-web\$" >/dev/null; }
    mean() {
        python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$1'), $2, $3, $4, $5)
print(*(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))"
    }
    near_color() { set -- $1 $2 $3 $4; [ $((${1} - $4)) -le 12 ] && [ $(($4 - ${1})) -le 12 ] && [ $((${2} - $5)) -le 12 ] && [ $(($5 - ${2})) -le 12 ] && [ $((${3} - $6)) -le 12 ] && [ $(($6 - ${3})) -le 12 ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    check "$(yes_if '! service')" "no web service before a program asks"
    vctl spawn "$TARGET/vnative --title web-host --size 800x600 --region 40,60,720,500 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    said '^opened'
    check "$(yes_if 'said "^opened"')" "the service started and the view fills the region"
    check "$(yes_if 'service')" "vergence-web runs"
    check "$(yes_if 'said "^title web suite"')" "the page's title told ($(grep '^title' "$log" | tail -1))"
    check "$(yes_if 'said "^progress 1.00 done"')" "loading told to its end"
    # The page's color (navigate look milestone 1, step 6): told once it
    # loaded, from the colors at its top (it sets no theme-color).
    check "$(yes_if 'said "^color .*(page)"')" "the page's color told ($(grep '^color' "$log" | tail -1))"
    sleep 1

    # The page inside the window, at the region's place.
    set -- $(win_geo web-host)
    x=$1 y=$2
    s=$(shot MEM-1 inside)
    red=$(mean "$s" $((x + 40 + 20)) $((y + 60 + 20)) 160 60)
    # The page is 800 wide, its blue block at 600: cut by the 720-point region.
    blue=$(mean "$s" $((x + 40 + 610)) $((y + 60 + 20)) 90 60)
    edge=$(mean "$s" $((x + 40 + 725)) $((y + 60 + 20)) 10 60)
    check "$(yes_if "near_color '$red' 224 32 32")" "the page's red block inside the window at the region ($red)"
    check "$(yes_if "near_color '$blue' 32 96 255")" "its blue block, cut at the region's right ($blue)"
    check "$(yes_if "! near_color '$edge' 32 96 255")" "nothing of the page past the region ($edge)"

    # Input through the server to the service.
    vctl focus "$(win_index web-host)" >/dev/null
    sleep 0.3
    vctl pointer $((x + 40 + 120)) $((y + 60 + 190)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'said "^title clicked"')" "a click on the page's link"
    vctl pointer $((x + 40 + 150)) $((y + 60 + 280)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.3
    vctl type "abc" >/dev/null
    check "$(yes_if 'said "^title typed:abc"')" "typing into the page's field"

    # Navigation over the protocol.
    echo "html <title>markup</title><meta name=theme-color content=#c4552f><p>one</p>" >&9
    check "$(yes_if 'said "^title markup"')" "a page from markup (LoadHtml)"
    check "$(yes_if 'said "^color .* hue 1[3-7] .*(theme-color)"')" "its theme-color told as its color ($(grep '^color' "$log" | tail -1))"
    echo "load data:text/html,<title>second</title><p>two</p>" >&9
    check "$(yes_if 'said "^title second"')" "a page by its address (Load)"
    i=0; while [ "$(grep -c '^color' "$log")" -lt 3 ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep '^color' '$log' | tail -1 | grep -q 'saturation 0.00 .*(page)'")" "a plain white page has no color ($(grep '^color' "$log" | tail -1))"
    check "$(yes_if 'said "^history back -"')" "history told: Back can go"
    echo "back" >&9
    # The first page comes back from WebKit's page cache, as it was left
    # (its title still typed:abc); markup loads take no place in history.
    i=0; while ! grep '^address' "$log" | tail -1 | grep -q 'page.html$' && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep '^address' '$log' | tail -1 | grep -q 'page.html\$'")" "Back returns to the first page"
    check "$(yes_if 'said "^history - forward"')" "history told: Forward can go"

    # Close, then the service lingers its 3 s and goes.
    echo "close" >&9
    check "$(yes_if 'said "^closed"')" "Close ends the view"
    i=0; while service && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '! service')" "the service goes after its last view"

    # The window's program ending ends the region and its view; the view's
    # program (vweb) is told.
    log2=$OUT/vweb2.log
    fifo2=$OUT/vweb2.in
    rm -f "$fifo2"; mkfifo "$fifo2"
    exec 8<>"$fifo2"
    vctl spawn "$TARGET/vnative --title web-host-2 --size 600x400 --region 20,20,500,300 --embed-run 'sh $OUT/fill.sh {token} $log2 $fifo2'" >/dev/null
    i=0; while ! grep -q '^title web suite' "$log2" 2>/dev/null && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q '^title web suite' '$log2'")" "a second program's view (the service started again)"
    # Esc ends vnative (its keyboard is its own: the region was never clicked).
    vctl focus "$(win_index web-host-2)" >/dev/null; sleep 0.3
    vctl key Escape >/dev/null
    i=0; while ! grep -q '^closed' "$log2" 2>/dev/null && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q '^closed' '$log2'")" "its program ending closes the view, told to vweb"
    exec 9>&- 8>&-
}
