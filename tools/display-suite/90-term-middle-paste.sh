# Middle-click paste in Terminal (terminal refinements milestone 1, step 3):
# text selected with the mouse becomes the primary selection, and the middle
# button pastes it at the prompt, as a paste. A word is printed on the first
# row, the row is selected with a triple click, the middle button pastes it,
# Return runs it: the word is a shell function that writes a file.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HOME/.cache/vergence-headless/home
    rc=$home/vg-paste-rc
    rm -f "$OUT/pasted.txt"
    printf '%s\n' "PS1='$ '" \
        "vgshow() { clear; echo vgpasted; }" \
        "vgpasted() { echo ran > $OUT/pasted.txt; }" > "$rc"
    vctl spawn "env SHELL=/bin/sh ENV=$rc $TARGET/vergence-term" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    line=$(vctl windows | grep '"vergence-term"' | head -1)
    echo "  window: $line" | cut -c1-200
    t=$(echo "$line" | cut -d' ' -f1)
    vctl focus "$t" >/dev/null
    sleep 0.5
    vctl type "vgshow" >/dev/null; vctl key Return >/dev/null; sleep 1
    geo=$(echo "$line" | sed -nE 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2/p')
    wx=${geo% *} wy=${geo#* }
    [ -n "$geo" ] || { check 0 "the window's place was read from vctl windows"; return; }
    # The first row of text, wherever the window's bar ends: tried a few
    # heights down from the window's top until a paste runs the word.
    for dy in 14 26 38 50 62; do
        x=$((wx + 40)) y=$((wy + dy))
        for n in 1 2 3; do vctl pointer "$x" "$y" >/dev/null; vctl press left >/dev/null; vctl release left >/dev/null; done
        sleep 0.4
        vctl pointer $((wx + 200)) $((wy + 200)) >/dev/null
        vctl press middle >/dev/null; vctl release middle >/dev/null
        sleep 0.4
        vctl key Return >/dev/null
        sleep 0.8
        [ -s "$OUT/pasted.txt" ] && break
        vctl type "vgshow" >/dev/null; vctl key Return >/dev/null; sleep 0.8
    done
    check "$(yes_if "[ -s '$OUT/pasted.txt' ]")" "a selection pasted with the middle button ran at the prompt"
    rm -f "$rc"
}
