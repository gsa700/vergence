# Links in Terminal: a link a program marked (OSC 8) shows, under the
# pointer, a dotted underline and the address it really goes to at the foot
# of the pane (its text says something else). Pictured with the pointer off
# the text and then on the link; the two must differ, and the pointer moved
# away again puts the picture back.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HOME/.cache/vergence-headless/home
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    printf '\n[terminal]\nblink = false\n' >> "$cfg"
    page=$home/vg-links.sh
    # A quoted heredoc: nothing in it is read by this shell or by echo.
    cat > "$page" <<'SHEET'
printf '\033]8;;https://example.com/the/real/place\033\\a marked link\033]8;;\033\\ and https://example.org plain\n'
sleep 60
SHEET
    vctl spawn "$TARGET/vergence-term -e sh $page" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    set -- $(vctl windows | grep '"vergence-term"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    wx=$1; wy=$2; ww=$3; wh=$4
    region() { python3 "$ROOT/tools/display-suite/region.py" "$@"; }
    vctl pointer $((wx + ww / 2)) $((wy + wh - 60)) >/dev/null; sleep 0.6
    shot MEM-1 off >/dev/null
    # The link's text starts at the first column of the first row.
    vctl pointer $((wx + 30)) $((wy + 12)) >/dev/null; sleep 0.6
    shot MEM-1 on >/dev/null
    vctl pointer $((wx + ww / 2)) $((wy + wh - 60)) >/dev/null; sleep 0.6
    shot MEM-1 away >/dev/null
    d=$(region "$OUT/off.png" "$OUT/on.png" $wx $wy $ww $wh)
    check "$(yes_if "awk 'BEGIN{exit !($d > 0.05)}'")" "a marked link under the pointer is shown (differs by $d; off.png, on.png)"
    d=$(region "$OUT/off.png" "$OUT/away.png" $wx $wy $ww $wh)
    check "$(yes_if "awk 'BEGIN{exit !($d < 0.01)}'")" "the pointer gone, so is the link's mark (differs by $d; away.png)"
    rm -f "$page"
    printf '%s\n' "$kept" > "$cfg"
}
