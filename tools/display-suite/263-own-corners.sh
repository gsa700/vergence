# A Wayland program that draws its own frame without a word about it
# (plain-window.py: no xdg-decoration). One whose picture may be see-through
# at the corners gets no line round it, which would run square round its
# rounded frame; a solid one keeps the line. Both keep the resize band just
# outside. rounded.png, solid.png.
scenario() {
    command -v python3 >/dev/null || { echo "  ok   skipped: no python3 on this machine"; return 0; }
    WAYLAND=on
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    here=$ROOT/tools/display-suite
    bright() { python3 "$here/region.py" "$OUT/$1.png" - "$2" "$3" 1 100; }
    for k in rounded solid; do
        vctl spawn "sh -c 'exec python3 $here/plain-window.py $k >$OUT/$k.log 2>&1'" >/dev/null
        i=0; while [ -z "$(win_line "plain-$k")" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
        sleep 1
        shot MEM-1 "$k" >/dev/null
        set -- $(win_geo "plain-$k")
        if [ $# -ne 4 ]; then check 0 "$k: the window opened"; continue; fi
        # The column of points just outside the left edge, and one well clear of it.
        edge=$(bright "$k" $(($1 - 1)) $(($2 + 100)))
        clear=$(bright "$k" $(($1 - 30)) $(($2 + 100)))
        if [ $k = rounded ]; then
            check "$(yes_if "near $edge $clear 1")" "rounded: no line at its edge ($edge, beside it $clear)"
        else
            check "$(yes_if "! near $edge $clear 5")" "solid: a line at its edge ($edge, beside it $clear)"
        fi
        x=$(($1 + $3 + 3)) y=$(($2 + 150))
        vctl pointer $x $y >/dev/null; sleep 0.2
        vctl press left >/dev/null
        for d in 20 40 60; do vctl pointer $((x + d)) $y >/dev/null; sleep 0.1; done
        vctl release left >/dev/null
        sleep 0.4
        check "$(yes_if "grep -q 'asked for 4[5-6][0-9]x300' '$OUT/$k.log'")" "$k: pulled wider by the band outside it"
        pid=$(win_line "plain-$k" | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 1
    done
}
