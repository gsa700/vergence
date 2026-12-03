# Terminal's text styles as programs send them: bold, dim, italic, the
# underlines (plain, double, curly, dotted, dashed, colored by semicolons
# and by colons), strikethrough, overline, conceal, inverse, and a 256-color
# and truecolor sample, each beside the same words plain. The shot is kept
# to look at.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HOME/.cache/vergence-headless/home
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    printf '\n[terminal]\nblink = false\n' >> "$cfg"
    sheet=$home/vg-styles.sh
    {
        echo 'e=$(printf "\033")'
        echo 'for s in "1" "2" "3" "4" "21" "4:3" "4:4" "4:5" "4;58:2::255:0:0" "4:3;58:5:33" "9" "53" "8" "7" "38;5;208" "38:2::80:160:240"; do'
        echo '  printf "%-18s plain words | ${e}[%smstyled words${e}[0m\n" "$s" "$s"'
        echo 'done'
        echo 'sleep 30'
    } > "$sheet"
    vctl spawn "$TARGET/vergence-term -e sh $sheet" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    t=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
    rm -f "$SHOTS/window-$t.png"
    vctl picture "$t" >/dev/null
    i=0; while [ ! -s "$SHOTS/window-$t.png" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 0.3
    cp "$SHOTS/window-$t.png" "$OUT/styles.png" 2>/dev/null
    check "$(yes_if "[ -s '$OUT/styles.png' ]")" "the style sheet drawn (styles.png)"
    rm -f "$sheet"
    printf '%s\n' "$kept" > "$cfg"
}
