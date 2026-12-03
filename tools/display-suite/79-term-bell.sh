# A bell in a terminal tab that is not in front: the tab is marked with a
# dot until it is looked at. Tab 1 rings after a pause while tab 2 is in
# front; the bar is pictured before and after the bell, and again once tab
# 1 is chosen (the mark gone).
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HOME/.cache/vergence-headless/home
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    printf '\n[terminal]\nblink = false\n' >> "$cfg"
    ring=$home/vg-bell.sh
    printf 'sleep 5\nprintf "\\a"\nsleep 60\n' > "$ring"
    vctl spawn "$TARGET/vergence-term -e sh $ring" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    t=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
    vctl focus "$t" >/dev/null
    sleep 0.3
    vctl key ctrl+shift+t >/dev/null
    sleep 1
    # The bar is the server's: pictured from the screen, the strip above the
    # window's content (the window picture has no bar).
    set -- $(vctl windows | grep '"vergence-term"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    bx=$1; by=$(($2 - 36)); bw=$3
    region() { python3 "$ROOT/tools/display-suite/region.py" "$@"; }
    shot MEM-1 before >/dev/null
    sleep 4
    shot MEM-1 rung >/dev/null
    d=$(region "$OUT/before.png" "$OUT/rung.png" $bx $by $bw 36)
    check "$(yes_if "awk 'BEGIN{exit !($d > 0.2)}'")" "the tab that rang is marked (bar differs by $d; before.png, rung.png)"
    vctl key ctrl+Page_Up >/dev/null
    sleep 0.8
    vctl key ctrl+Page_Down >/dev/null
    sleep 0.8
    shot MEM-1 seen >/dev/null
    d=$(region "$OUT/before.png" "$OUT/seen.png" $bx $by $bw 36)
    check "$(yes_if "awk 'BEGIN{exit !($d < 0.05)}'")" "looked at, the mark is gone (bar differs by $d; seen.png)"
    rm -f "$ring"
    printf '%s\n' "$kept" > "$cfg"
}
