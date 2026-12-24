# Deadwax's Disc page, as fixtures: an empty tray, a drive with no saved
# offset, a disc with two releases, and a disc MusicBrainz does not know.
# Light and dark, at 1920x1080 scale 1 and at 1.25 (1536x864 points). The
# 1.25 is chosen (`vctl scale`): a 24" 1080p panel calculates just under 1,
# and the sharp default would keep 1.25 as 1. Nothing here opens a drive.
# The fixtures are the `show` build. A normal build of the program has none.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    kept=""
    # style <light|dark>: the desktop's, in desktop.toml. The server and the
    # program both read it; a moment, then the next window opens in it.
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
    # open <show>: empty is a real start, with DEADWAX_SHOW unset.
    open() {
        if [ "$1" = empty ]; then
            vctl spawn "$SHOW/vergence-deadwax" >/dev/null
        else
            vctl spawn "env DEADWAX_SHOW=$1 $SHOW/vergence-deadwax" >/dev/null
        fi
        i=0
        while [ -z "$(win_line Deadwax)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 2
    }
    # words <show>: what that page says, and what it must not.
    words() {
        tree=$OUT/tree-$1-$2-x$3.txt
        vctl tree "$(win_index Deadwax)" > "$tree"
        has() { grep -qF "$1" "$tree"; }
        case "$1" in
        empty)
            check "$(yes_if "has 'Put a CD in the drive' && has 'Open tray' && has 'Full speed'")" "$2 x$3 empty: put a CD in, open tray, a speed"
            check "$(yes_if "! has 'Eject' && ! has 'Rip disc' && ! has 'Read the disc again' && ! has 'Measure the read offset'")" "$2 x$3 empty: no eject, no rip, no again, no measure"
            ;;
        measure)
            check "$(yes_if "has 'offset is not known yet' && has 'Measure the read offset from this disc' && has 'A CD is in' && has 'Eject'")" "$2 x$3 measure: the offset is unknown, and it can be measured"
            check "$(yes_if "! has 'Rip disc'")" "$2 x$3 measure: no rip"
            ;;
        match)
            # The row's name says "box set"; the chip drawn on it says "Box set".
            check "$(yes_if "has 'WHICH RELEASE IS THIS?' && has 'box set' && has 'WILL BE WRITTEN TO' && has 'The Early Years' && has 'Not read yet' && has 'No cover'")" "$2 x$3 match: the release, the set folder, no cover yet"
            check "$(yes_if "has 'Rip disc' && has 'Read the disc again' && has 'Eject' && has 'first release' && has 'this edition'")" "$2 x$3 match: rip, again, eject, the two years"
            # The cover's words sit in 32 points of padding, so the cover is
            # that label plus 64. The side scroll is the whole 420 column.
            look=$2
            tag=$3
            set -- $(box 'label "No cover"')
            cover=$((${3:-0} + 64))
            check "$(yes_if "[ $# -eq 4 ] && [ $cover -eq 364 ] && [ $1 -eq 60 ]")" "$look x$tag match: the cover is 364 wide ($cover, from $1)"
            set -- $(box 'scroll area')
            check "$(yes_if "[ $# -eq 4 ] && [ $1 -eq 0 ] && [ $3 -eq 420 ]")" "$look x$tag match: the side scroll is the column (${3} at $1)"
            set -- $(box 'box set')
            rel=$((${1:-0} + ${3:-0}))
            set -- $(box 'button "Rip disc"')
            rip=$((${1:-0} + ${3:-0}))
            check "$(yes_if "[ $rel -gt 0 ] && [ $rel -eq $rip ]")" "$look x$tag match: the release lines up with Rip ($rel, $rip)"
            set -- $(box 'text field "MusicBrainz release link"')
            fh=${4:-0}
            set -- $(box 'button "Use this release"')
            check "$(yes_if "[ $fh -gt 0 ] && [ $fh -eq ${4:-0} ]")" "$look x$tag match: the link field and Use this release are one height ($fh, ${4:-0})"
            ;;
        nomatch)
            check "$(yes_if "has 'not on any MusicBrainz release' && has 'Describe it yourself' && has 'Rip disc' && has 'Eject' && has '~/Music'")" "$2 x$3 nomatch: describe it, rip present, the music folder"
            check "$(yes_if "! has 'The Early Years' && ! has 'Box set'")" "$2 x$3 nomatch: no release and no set"
            ;;
        esac
    }
    # box <needle>: x y w h of the first line of the tree that has it.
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
        # The program names a drive from sysfs. It must not hold the device.
        pid=$(win_line Deadwax | sed -E 's/.* pid ([0-9]+).*/\1/')
        held=0
        case "$pid" in
        *[!0-9]* | '') held=1 ;;
        *) ls -l /proc/"$pid"/fd 2>/dev/null | grep -qE '/dev/sr|/dev/sg|/dev/cdrom' && held=1 ;;
        esac
        check "$(yes_if "[ $held -eq 0 ]")" "$look x$tag $show: the drive is not open"
    }
    bar_note() {
        vctl bar "$(win_index Deadwax)" > "$OUT/bar-$1-$2-x$3.txt"
        case "$1" in
        empty) ;;
        measure | match | nomatch)
            check "$(yes_if "grep -q '^note ' '$OUT/bar-$1-$2-x$3.txt'")" "$2 x$3 $1: the bar has its drive note"
            ;;
        esac
    }

    # The picture program has its own folder. The suite's binary stays a normal build.
    SHOW=$ROOT/target-check/show-264/release
    CARGO_TARGET_DIR=$ROOT/target-check/show-264 cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-deadwax --bin vergence-deadwax --features show \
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
            for show in empty measure match nomatch; do
                open "$show"
                if [ -z "$(win_line Deadwax)" ]; then
                    check 0 "$look x$scale $show: the window opened"
                    continue
                fi
                check 1 "$look x$scale $show: the window opened"
                words "$show" "$look" "$tag"
                fits "$show" "$look" "$tag"
                bar_note "$show" "$look" "$tag"
                shot MEM-1 "$show-$look-x$tag" >/dev/null
                picture Deadwax "window-$show-$look-x$tag" >/dev/null
                check "$(yes_if "[ -s '$OUT/$show-$look-x$tag.png' ] && [ -s '$OUT/window-$show-$look-x$tag.png' ]")" "$look x$scale $show: pictured"
                shut
            done
        done
        vctl scale reset >/dev/null 2>&1
    done
    [ -n "$kept" ] && printf '%s\n' "$kept" > "$cfg"
}
