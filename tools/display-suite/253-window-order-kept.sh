# A program in the background asks for another place, a larger size and to be
# maximized: it gets them where it stands, under the window the person is in,
# never in front of it. With the keyboard, asking brings it nowhere new.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    id=$(XDG_RUNTIME_DIR=$HEADLESS/run "$TARGET/vbus" outputs 2>/dev/null | grep -oE '[0-9a-f]{16}' | head -1)
    check "$(yes_if "[ -n '$id' ]")" "the screen's id ($id)"
    pattern Front --size 700 500 || { check 0 "the test pattern"; return; }
    move Front 300 200
    vctl spawn "$TARGET/vnative --title Behind --size 400x300 --place $id:500,300" >/dev/null
    j=0; while [ -z "$(win_line Behind)" ] && [ $j -lt 80 ]; do sleep 0.1; j=$((j + 1)); done
    sleep 0.5
    behind_asks l "a place"
    set -- $(win_geo Behind)
    check "$(yes_if "[ '$1' = 40 ]")" "it was moved ($1,$2)"
    was="$3 $4"
    behind_asks s "a size larger than the screen"
    set -- $(win_geo Behind)
    check "$(yes_if "[ '$3 $4' != '$was' ]")" "it was given a new size ($was, then $3 $4)"
    # From somewhere else first: it fills the screen by now.
    move Behind 200 300
    behind_asks m "to be maximized"
}
# behind_asks <key> <what>: the key given to Behind, which asks two seconds
# later; by then Front has the keyboard and stands over it.
behind_asks() {
    vctl focus "$(win_index Behind)" >/dev/null; sleep 0.3
    vctl key "$1" >/dev/null; sleep 0.3
    vctl focus "$(win_index Front)" >/dev/null; sleep 0.5
    before="$(win_geo Behind)"
    check "$(yes_if "[ $(win_index Behind) -lt $(win_index Front) ]")" "Front is over Behind"
    sleep 2.7
    vctl windows > "$OUT/windows-$1.txt"
    check "$(yes_if "[ '$before' != '$(win_geo Behind)' ] && [ $(win_index Behind) -lt $(win_index Front) ]")" "Behind asked for $2: given it, still under Front"
}
