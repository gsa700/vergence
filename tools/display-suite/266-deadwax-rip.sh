# Deadwax's Rip page, as a picture: a rip part way through, and the question
# asked before it stops. Light and dark, at 1920x1080 scale 1 and at 1.25
# (1536x864 points). The 1.25 is chosen (`vctl scale`). Nothing here opens a
# drive. The page is the `show` build. A normal build has none of the invented disc.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    kept=""
    style() {
        printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$1" >> "$cfg"
        sleep 2.5
    }
    shut() {
        pid=$(win_line Deadwax | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.6
    }
    open() {
        vctl spawn "env DEADWAX_SHOW=$1 $SHOW/vergence-deadwax" >/dev/null
        i=0
        while [ -z "$(win_line Deadwax)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 2
    }
    # The stop question opens with the window. If it has not, press Stop.
    ask() {
        i=0
        while [ -z "$(win_line 'Stop this rip')" ] && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
        if [ -z "$(win_line 'Stop this rip')" ]; then
            w=$(win_index Deadwax)
            n=$(vctl tree "$w" | grep -F 'button "Stop"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
            [ -n "$n" ] && vctl act "$w" "$n" press >/dev/null
            sleep 1
            i=0
            while [ -z "$(win_line 'Stop this rip')" ] && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
        fi
    }
    words() {
        tree=$OUT/tree-$1-$2-x$3.txt
        vctl tree "$(win_index Deadwax)" > "$tree"
        has() { grep -qF "$1" "$tree"; }
        check "$(yes_if "has 'Track 7 of 8' && has 'reading again, to confirm it' && has Breakwater && has Waiting && has 'Show engine log' && has Stop && has 'No cover' && has Accurate")" "$2 x$3 $1: the track in hand, the ones waiting, stop"
        check "$(yes_if "has '1235 cells' && has 'scroll area \"Tracks\"' && has 'track 7, Breakwater, 5:28, reading again'")" "$2 x$3 $1: the map and the row, in words"
        check "$(yes_if "! has '+667' && ! has offset && ! has Eject && ! has 'Put a CD' && ! has 'Rip disc'")" "$2 x$3 $1: no offset, and not the Disc page"
        look=$2
        tag=$3
        show=$1
        set -- $(box 'drawing "Front cover"')
        check "$(yes_if "[ $# -eq 4 ] && [ $3 -eq 112 ] && [ $4 -eq 112 ]")" "$look x$tag $show: the cover is 112 (${3}x${4})"
        set -- $(box 'label "Opening"')
        y1=${2:-0}
        set -- $(box 'label "North Wind"')
        y2=${2:-0}
        check "$(yes_if "[ $((y2 - y1)) -eq 48 ]")" "$look x$tag $show: the rows are 48 apart ($y1, $y2)"
        set -- $(box 'drawing "Whole disc"')
        check "$(yes_if "[ $# -eq 4 ] && [ $4 -eq 10 ]")" "$look x$tag $show: the disc bar is 10 high (${4})"
        set -- $(box 'drawing "Track 7"')
        check "$(yes_if "[ $# -eq 4 ] && [ $3 -eq 110 ] && [ $4 -eq 6 ]")" "$look x$tag $show: the track bar is 110 by 6 (${3}x${4})"
        set -- $(box 'button "Show engine log"')
        logx=${1:-0}
        set -- $(box 'button "Stop"')
        check "$(yes_if "[ ${1:-0} -gt $logx ] && [ $logx -gt 0 ]")" "$look x$tag $show: Stop is to the right of the log (${1}, $logx)"
        set -- $(box 'scroll area "Tracks"')
        top=${2:-0}
        bottom=$((top + ${4:-0}))
        set -- $(box 'label "Breakwater"')
        by=${2:-0}
        bh=${4:-0}
        check "$(yes_if "[ $by -ge $top ] && [ $((by + bh)) -le $bottom ]")" "$look x$tag $show: Breakwater is on screen ($by in $top..$bottom)"
    }
    box() {
        grep -F "$1" "$tree" | head -1 | sed -nE 's/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/p'
    }
    # fits: the content is on the screen, the bar above it is too, and the
    # bottom clears the dock's band (48 points, plus a point of room each side).
    fits() {
        show=$1
        look=$2
        tag=$3
        geo=$(win_geo Deadwax)
        scr=$(screen_geo MEM-1)
        set -- $geo $scr
        if [ $# -ne 8 ]; then
            check 0 "$look x$tag $show: no geometry ($geo) ($scr)"
            return
        fi
        bar=$(win_field Deadwax bar-h)
        case "$bar" in '' | *[!0-9]*) bar=0 ;; esac
        gap=$(($6 + $8 - ($2 + $4)))
        top=$(($2 - bar))
        check "$(yes_if "inside Deadwax MEM-1 && [ $3 -ge 1100 ] && [ $3 -le 1444 ] && [ $4 -ge 640 ] && [ $4 -le 1044 ] && [ $gap -ge 36 ] && [ $top -ge 0 ]")" \
            "$look x$tag $show: ${3}x$4 at $1,$2, bar $bar, ${gap}pt clear of the bottom, title at $top"
        check "$(yes_if "[ '$(win_field Deadwax title-bar)' = true ]")" "$look x$tag $show: the desktop draws the bar"
        pid=$(win_line Deadwax | sed -E 's/.* pid ([0-9]+).*/\1/')
        held=0
        case "$pid" in
        *[!0-9]* | '') held=1 ;;
        *) ls -l /proc/"$pid"/fd 2>/dev/null | grep -qE '/dev/sr|/dev/sg|/dev/cdrom' && held=1 ;;
        esac
        check "$(yes_if "[ $held -eq 0 ]")" "$look x$tag $show: the drive is not open"
    }
    asked() {
        look=$1
        tag=$2
        q=$(win_index 'Stop this rip')
        check "$(yes_if "[ -n '$q' ]")" "$look x$tag stop: the question is open"
        [ -z "$q" ] && return
        vctl tree "$q" > "$OUT/tree-ask-$look-x$tag.txt"
        check "$(yes_if "grep -F -q 'Stop this rip?' '$OUT/tree-ask-$look-x$tag.txt' && grep -F -q 'Keep ripping' '$OUT/tree-ask-$look-x$tag.txt' && grep -F -q 'The tracks read so far stay in your library until you remove them.' '$OUT/tree-ask-$look-x$tag.txt'")" \
            "$look x$tag stop: keep ripping is the safe answer"
        check "$(yes_if "inside 'Stop this rip' MEM-1")" "$look x$tag stop: the question is on the screen"
    }

    # The invented disc is not in a normal build. A real rip asks "Stop
    # this rip?", and its second read says it is reading again to confirm
    # it, so those words are allowed. The picture program is built into its
    # own folder, so this binary stays the suite's.
    if strings "$TARGET/vergence-deadwax" | grep -F -q \
        -e 'The Early Years' -e 'North Wind' -e 'Breakwater' -e 'DEADWAX_SHOW' \
        -e 'example-disc-not-on-musicbrainz'
    then
        check 0 "a normal build has none of the invented disc"
    else
        check 1 "a normal build has none of the invented disc"
    fi

    SHOW=$ROOT/target-check/show-266/release
    CARGO_TARGET_DIR=$ROOT/target-check/show-266 cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-deadwax --bin vergence-deadwax --features show \
        || { check 0 "the picture build"; return; }

    for scale in 1 1.25; do
        headless "1920x1080 531x299@60" || { check 0 "headless session (x$scale)"; continue; }
        [ -n "$kept" ] || kept=$(cat "$cfg" 2>/dev/null)
        if [ "$scale" = 1.25 ]; then
            vctl scale MEM-1 1.25 > "$OUT/scale-1.25.txt" 2>&1
            sleep 1.5
        fi
        got=$(screen_scale MEM-1)
        set -- $(screen_geo MEM-1)
        check "$(yes_if "near '$got' '$scale' 0.01")" "x$scale: screen scale $got"
        if [ "$scale" = 1 ]; then
            check "$(yes_if "[ '$3' -eq 1920 ] && [ '$4' -eq 1080 ]")" "x$scale: ${3}x$4 points"
        else
            check "$(yes_if "[ '$3' -ge 1530 ] && [ '$3' -le 1542 ] && [ '$4' -ge 858 ] && [ '$4' -le 870 ]")" "x$scale: ${3}x$4 points"
        fi
        tag=$(echo "$scale" | tr . -)
        for look in light dark; do
            style "$look"
            for show in rip stop; do
                open "$show"
                if [ -z "$(win_line Deadwax)" ]; then
                    check 0 "$look x$scale $show: the window opened"
                    continue
                fi
                check 1 "$look x$scale $show: the window opened"
                [ "$show" = stop ] && ask
                words "$show" "$look" "$tag"
                fits "$show" "$look" "$tag"
                vctl bar "$(win_index Deadwax)" > "$OUT/bar-$show-$look-x$tag.txt"
                check "$(yes_if "grep -q '^note ' '$OUT/bar-$show-$look-x$tag.txt'")" "$look x$tag $show: the bar names the drive"
                [ "$show" = stop ] && asked "$look" "$tag"
                shot MEM-1 "$show-$look-x$tag" >/dev/null
                picture Deadwax "window-$show-$look-x$tag" >/dev/null
                if [ "$show" = stop ]; then
                    picture "Stop this rip" "dialog-$look-x$tag" >/dev/null
                fi
                check "$(yes_if "[ -s '$OUT/$show-$look-x$tag.png' ] && [ -s '$OUT/window-$show-$look-x$tag.png' ]")" "$look x$scale $show: pictured"
                if [ "$show" = stop ]; then
                    check "$(yes_if "[ -s '$OUT/dialog-$look-x$tag.png' ]")" "$look x$scale stop: the question pictured"
                fi
                # The closed-log pictures are already taken. Opening the log
                # shortens the list; the row in hand has to stay on screen.
                if [ "$show" = rip ]; then
                    w=$(win_index Deadwax)
                    n=$(vctl tree "$w" | grep -F 'button "Show engine log"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
                    [ -n "$n" ] && vctl act "$w" "$n" press >/dev/null
                    sleep 1
                    tree=$OUT/tree-log-$look-x$tag.txt
                    vctl tree "$w" > "$tree"
                    set -- $(box 'scroll area "Tracks"')
                    top=${2:-0}
                    bottom=$((top + ${4:-0}))
                    set -- $(box 'label "Breakwater"')
                    by=${2:-0}
                    bh=${4:-0}
                    check "$(yes_if "[ $by -ge $top ] && [ $((by + bh)) -le $bottom ] && grep -F -q 'Hide engine log' '$tree' && grep -F -q 'Track 7, Breakwater:' '$tree'")" \
                        "$look x$tag rip: the open log keeps Breakwater on screen ($by in $top..$bottom)"
                fi
                shut
            done
        done
        vctl scale reset >/dev/null 2>&1
    done
    [ -n "$kept" ] && printf '%s\n' "$kept" > "$cfg"
}
