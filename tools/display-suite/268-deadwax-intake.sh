# Deadwax's Intake page, as a picture: a rip that finished and was filed.
# Light and dark, at 1920x1080 scale 1 and at 1.25 (1536x864 points). The
# 1.25 is chosen (`vctl scale`). Nothing here opens a drive. The page is the
# `show` build, in its own folder. A normal build has none of the invented album.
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
        vctl spawn "env DEADWAX_SHOW=intake $SHOW/vergence-deadwax" >/dev/null
        i=0
        while [ -z "$(win_line Deadwax)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 2
    }
    words() {
        tree=$OUT/tree-intake-$1-x$2.txt
        vctl tree "$(win_index Deadwax)" > "$tree"
        has() { grep -qF "$1" "$tree"; }
        check "$(yes_if "has 'All 8 tracks accurately ripped' && has 'one read matched' && has 'INTO THE LIBRARY' && has Read && has AccurateRip && has 'Filed correctly' && has '8 × FLAC' && has 'View log' && has 'Open folder' && has 'Eject, next disc' && has 'No cover'")" \
            "$1 x$2 intake: the verdict, the steps, the files, eject"
        check "$(yes_if "has '~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)/' && has '.cue' && has '.log' && has '.m3u' && has '.toc'")" \
            "$1 x$2 intake: the folder and the files"
        check "$(yes_if "! has 'Back cover' && ! has Lyrics && ! has '+667' && ! has offset && ! has 'Filed as its own album'")" \
            "$1 x$2 intake: no cover step that is not built, and no offset"
        look=$1
        tag=$2
        set -- $(box 'drawing "Front cover"')
        check "$(yes_if "[ $# -eq 4 ] && [ $3 -eq 364 ] && [ $4 -eq 364 ]")" "$look x$tag intake: the cover is 364 (${3}x${4})"
        set -- $(box 'button "View log"')
        logx=${1:-0}
        set -- $(box 'button "Eject, next disc"')
        check "$(yes_if "[ ${1:-0} -gt $logx ] && [ $logx -gt 0 ]")" "$look x$tag intake: Eject is to the right of View log (${1}, $logx)"
        set -- $(box 'label "FILES"')
        filesx=${1:-0}
        set -- $(box 'label "~/Music/Harbor/2019 - The Early Years (Disc 2 of 2)/"')
        check "$(yes_if "[ $filesx -gt 0 ] && [ ${1:-0} -ge $((filesx + 12)) ] && [ ${1:-0} -le $((filesx + 28)) ]")" \
            "$look x$tag intake: the folder starts inside the card (${1}, FILES at $filesx)"
        set -- $(box 'label "Harbor - The Early Years (Disc 2 of 2).cue"')
        cuey=${2:-0}
        cueh=${4:-0}
        set -- $(box 'label "Harbor - The Early Years (Disc 2 of 2).log"')
        logy=${2:-0}
        if [ "$logy" -eq "$cuey" ]; then gap=0; else gap=$((logy - cuey - cueh)); fi
        check "$(yes_if "[ $cueh -gt 0 ] && [ $gap -ge 0 ] && [ $gap -le 10 ]")" \
            "$look x$tag intake: the file lines sit close ($gap)"
    }
    box() {
        grep -F "$1" "$tree" | head -1 | sed -nE 's/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/p'
    }
    fits() {
        look=$1
        tag=$2
        geo=$(win_geo Deadwax)
        scr=$(screen_geo MEM-1)
        set -- $geo $scr
        if [ $# -ne 8 ]; then
            check 0 "$look x$tag intake: no geometry ($geo) ($scr)"
            return
        fi
        bar=$(win_field Deadwax bar-h)
        case "$bar" in '' | *[!0-9]*) bar=0 ;; esac
        gap=$(($6 + $8 - ($2 + $4)))
        top=$(($2 - bar))
        check "$(yes_if "inside Deadwax MEM-1 && [ $3 -ge 1100 ] && [ $3 -le 1444 ] && [ $4 -ge 640 ] && [ $4 -le 1044 ] && [ $gap -ge 36 ] && [ $top -ge 0 ]")" \
            "$look x$tag intake: ${3}x$4 at $1,$2, bar $bar, ${gap}pt clear of the bottom, title at $top"
        check "$(yes_if "[ '$(win_field Deadwax title-bar)' = true ]")" "$look x$tag intake: the desktop draws the bar"
        pid=$(win_line Deadwax | sed -E 's/.* pid ([0-9]+).*/\1/')
        held=0
        case "$pid" in
        *[!0-9]* | '') held=1 ;;
        *) ls -l /proc/"$pid"/fd 2>/dev/null | grep -qE '/dev/sr|/dev/sg|/dev/cdrom' && held=1 ;;
        esac
        check "$(yes_if "[ $held -eq 0 ]")" "$look x$tag intake: the drive is not open"
    }

    # The invented album is not in a normal build. A finished rip uses the
    # page's own words, so those stay. The picture program is built into
    # its own folder, so this binary stays the suite's.
    if strings "$TARGET/vergence-deadwax" | grep -F -q \
        -e 'All 8 tracks accurately ripped' -e 'The Early Years' -e 'Harbor' \
        -e 'Filed correctly'
    then
        check 0 "a normal build has none of the invented album"
    else
        check 1 "a normal build has none of the invented album"
    fi

    SHOW=$ROOT/target-check/show-268/release
    CARGO_TARGET_DIR=$ROOT/target-check/show-268 cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-deadwax --bin vergence-deadwax --features show \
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
            open
            if [ -z "$(win_line Deadwax)" ]; then
                check 0 "$look x$scale intake: the window opened"
                continue
            fi
            check 1 "$look x$scale intake: the window opened"
            words "$look" "$tag"
            fits "$look" "$tag"
            vctl bar "$(win_index Deadwax)" > "$OUT/bar-intake-$look-x$tag.txt"
            check "$(yes_if "grep -q '^note ' '$OUT/bar-intake-$look-x$tag.txt'")" "$look x$tag intake: the bar names the drive"
            shot MEM-1 "intake-$look-x$tag" >/dev/null
            picture Deadwax "window-intake-$look-x$tag" >/dev/null
            check "$(yes_if "[ -s '$OUT/intake-$look-x$tag.png' ] && [ -s '$OUT/window-intake-$look-x$tag.png' ]")" "$look x$scale intake: pictured"
            shut
        done
        vctl scale reset >/dev/null 2>&1
    done
    [ -n "$kept" ] && printf '%s\n' "$kept" > "$cfg"
}
