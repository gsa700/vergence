# The desktop-wide primary selection (terminal refinements milestone 1,
# step 4; bus v61): a word selected in one program is pasted in another with
# the middle button. Edit shows a file whose first word names a shell
# function; a double click on it selects it (the toolkit's text area sets the
# primary selection); a middle click in Terminal pastes it at the prompt and
# Return runs it, which writes a file.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HOME/.cache/vergence-headless/home
    rc=$home/vg-primary-rc
    files=$OUT/files
    rm -rf "$files" "$OUT/pasted.txt"
    mkdir -p "$files"
    printf 'vgacross\n' > "$files/word.txt"
    printf '%s\n' "PS1='$ '" "vgacross() { echo ran > $OUT/pasted.txt; }" > "$rc"

    vctl spawn "env SHELL=/bin/sh ENV=$rc $TARGET/vergence-term" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    vctl spawn "$TARGET/vergence-edit $files/word.txt" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2

    # Both windows' places in the screen's points (vctl windows); Edit's text
    # area fills its window under the bar, so its first line is near the top.
    vctl windows > "$OUT/windows.txt"
    geo() { grep "\"$1\"" "$OUT/windows.txt" | head -1 | sed -nE 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/p'; }
    e=$(grep '"vergence-edit"' "$OUT/windows.txt" | head -1 | cut -d' ' -f1)
    t=$(grep '"vergence-term"' "$OUT/windows.txt" | head -1 | cut -d' ' -f1)
    egeo=$(geo vergence-edit) tgeo=$(geo vergence-term)
    echo "  places: edit $egeo, terminal $tgeo"
    [ -n "$egeo" ] && [ -n "$tgeo" ] || { check 0 "both windows' places read from vctl windows"; return; }
    ex=${egeo%% *} rest=${egeo#* } ey=${rest%% *}
    tx=${tgeo%% *} rest=${tgeo#* } ty=${rest%% *}
    tx=$((tx + 200)) ty=$((ty + 200))

    # The word, by a double click near the start of the first line: tried a
    # few heights down (wherever the bar ends) until the paste runs it.
    for dy in 10 20 30 40 50 60; do
        vctl focus "$e" >/dev/null; sleep 0.3
        x=$((ex + 30)) y=$((ey + dy))
        for n in 1 2; do vctl pointer "$x" "$y" >/dev/null; vctl press left >/dev/null; vctl release left >/dev/null; done
        sleep 0.5
        vctl focus "$t" >/dev/null; sleep 0.3
        vctl pointer "$tx" "$ty" >/dev/null
        vctl press middle >/dev/null; vctl release middle >/dev/null
        sleep 0.5
        vctl key Return >/dev/null
        sleep 0.8
        [ -s "$OUT/pasted.txt" ] && break
    done
    check "$(yes_if "[ -s '$OUT/pasted.txt' ]")" "a word selected in Edit, pasted in Terminal with the middle button, ran"
    rm -f "$rc"
}
