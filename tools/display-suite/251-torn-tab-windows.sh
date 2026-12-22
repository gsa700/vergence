# A tab torn off Edit, FileView and Reader: its window is as large as the one
# it left and opens where the tab was let go, its bar under the pointer. The
# toolkit sees to both (an app that said nothing got the toolkit's own size,
# in the middle of the screen); 230 is Terminal's, which asks by itself.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    d=$OUT/torn
    mkdir -p "$d/one" "$d/two"
    echo "first" > "$d/one.txt"
    echo "second" > "$d/two.txt"
    run="env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET"
    torn_tab vergence-edit Edit "$d/one.txt $d/two.txt"
    torn_tab vergence-files FileView "$d/one $d/two"
    torn_tab vergence-reader Reader "$ROOT/docs/Testing.pdf $ROOT/docs/Why-Vergence.pdf"
}
# torn_tab <program> <name> <what it opens, two of them>
torn_tab() {
    app=$1 name=$2
    lines() { vctl windows | grep "\"$app\""; }
    count() { [ "$(lines | wc -l)" = "$1" ]; }
    size_of() { echo "$1" | sed -E 's/.*width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2/'; }
    vctl spawn "$run/$app $3" > /dev/null
    wait_for 15 win_up "$app" || { check 0 "$name opened"; return; }
    sleep 1.5
    vctl focus "$(app_index "$app")" > /dev/null; sleep 0.3
    vctl move "$(app_index "$app")" 60 80 > /dev/null; sleep 0.5
    # Pulled by its corner to a size that is nobody's default.
    set -- $(app_geo "$app")
    cx=$(($1 + $3 + 2)) cy=$(($2 + $4 + 2))
    vctl pointer "$cx" "$cy" > /dev/null; sleep 0.2
    vctl press left > /dev/null
    for k in 1 2 3 4 5; do
        vctl pointer $((cx + ($1 + 702 - cx) * k / 5)) $((cy + ($2 + 482 - cy) * k / 5)) > /dev/null; sleep 0.1
    done
    vctl release left > /dev/null; sleep 0.8
    first=$(lines | head -1)
    was=$(size_of "$first")
    check "$(yes_if "[ '$was' != '820 520' ]")" "$name: a size that is not the toolkit's own ($was)"
    set -- $(vctl bar "$(app_index "$app")" | awk '$1 == "tab" && $2 == 1 { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }')
    [ $# = 2 ] || { check 0 "$name: two tabs"; return; }
    tx=$1 ty=$2 px=1100 py=300
    vctl pointer "$tx" "$ty" > /dev/null; sleep 0.2
    vctl press left > /dev/null
    for k in 1 2 3 4 5 6 7 8; do
        vctl pointer $((tx + (px - tx) * k / 8)) $((ty + (py - ty) * k / 8)) > /dev/null; sleep 0.1
    done
    vctl release left > /dev/null
    wait_for 5 count 2
    sleep 0.8
    check "$(yes_if "count 2")" "$name: the tab pulled off the row is a window of its own"
    new=$(lines | grep -v "x: 60, y: 80," | head -1)
    now=$(size_of "$new")
    check "$(yes_if "[ '$now' = '$was' ]")" "$name: as large as the window it left ($was; it is $now)"
    set -- $(vctl bar "$(echo "$new" | cut -d' ' -f1)" | awk '$1 == "bar" { printf "%d %d %d %d\n", $2, $3, $4, $5 }')
    under=0
    [ $# = 4 ] && [ $px -ge "$1" ] && [ $px -lt $(($1 + $3)) ] && [ $py -ge "$2" ] && [ $py -lt $(($2 + $4)) ] && under=1
    check "$under" "$name: its bar is under the pointer, where the tab was let go ($px,$py; the bar $*)"
    shot MEM-1 "$app" > /dev/null
    # Both closed, so the next app has the screen to itself.
    for k in 1 2; do
        i=$(app_index "$app")
        [ -n "$i" ] && vctl focus "$i" > /dev/null && sleep 0.3 && vctl key ctrl+q > /dev/null
        sleep 1
        count 0 && break
    done
}
