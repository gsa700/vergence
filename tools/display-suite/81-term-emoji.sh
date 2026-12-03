# Terminal's emoji and wide characters: each row one character (a skin
# tone, a family joined by zero-width joiners, a heart asked for as an
# emoji and as text, a flag, a watch asked for as text, a kanji) between
# bars, so the bars line up where the widths are right; drawn in color from
# the emoji font, the whole cluster one glyph (the grid's widths are the
# terminal's unit tests'). The shot is kept to look at.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HOME/.cache/vergence-headless/home
    sheet=$home/vg-emoji.sh
    {
        echo 'for s in "ab" "👍🏽" "👨‍👩‍👧‍👦" "❤️" "❤" "🇺🇸" "⌚︎" "漢" "😀"; do'
        echo '  printf "|%s|%s|\n" "$s" "$s"'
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
    cp "$SHOTS/window-$t.png" "$OUT/emoji.png" 2>/dev/null
    check "$(yes_if "[ -s '$OUT/emoji.png' ]")" "the emoji sheet drawn (emoji.png)"
    rm -f "$sheet"
}
