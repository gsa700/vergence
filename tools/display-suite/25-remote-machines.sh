# Remote milestone 1, step 4: Vergence Remote's machine list. Started with no
# host it lists the saved computers (here "localhost", this session) and
# offers to add one; choosing a computer opens its window.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    mkdir -p "$home/.config/vergence"
    printf 'localhost\n' > "$home/.config/vergence/remote-machines"
    vctl spawn "$TARGET/vergence-remote-viewer" >/dev/null
    i=0; while ! vctl windows | grep -q '"Vergence Remote"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1
    check "$(yes_if "vctl windows | grep -q '\"Vergence Remote\" \"vergence-remote-viewer\"'")" "the machine list's window"
    w=$(vctl windows | grep '"Vergence Remote"' | head -1 | cut -d' ' -f1)
    vctl tree "$w" > "$OUT/list.txt"
    check "$(yes_if "grep -q 'button \"Open localhost\"' '$OUT/list.txt' && grep -q 'field \"Computer\"' '$OUT/list.txt'")" "the saved computer, and a field to add one"
    check "$(yes_if "grep -q 'Desktop size on localhost' '$OUT/list.txt'")" "and the size of the desktop there"
    shot MEM-1 list >/dev/null
    n=$(vctl find '* > button:Open localhost' | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$w" "$n" press >/dev/null
    i=0; while ! vctl windows | grep -q '— Vergence Remote'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    check "$(yes_if "vctl windows | grep '\"vergence-remote-viewer\"' | grep -q '— Vergence Remote'")" "choosing it opens its window"
    check "$(yes_if "vctl remote list | grep -qE 'frames [1-9]'")" "and its session draws"
    # Its size is kept for the next time, whether opened from the list or by
    # name, and the first picture asked for is that size (the far session's
    # screen is made at it); the list keeps its own.
    line() { vctl windows | grep '"vergence-remote-viewer"' | grep -- "$1" | head -1; }
    box() { line "$1" | sed -nE 's/.*x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+).*/\1 \2 \3 \4/p'; }
    size() { box "$1" | cut -d' ' -f3,4; }
    there() { i=0; while [ -z "$(box "$1")" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done; sleep 1; }
    ses='— Vergence Remote'
    lst='"Vergence Remote"'
    list=$(size "$lst"); was=$(size "$ses")
    vctl focus "$(line "$ses" | cut -d' ' -f1)" >/dev/null; sleep 0.3
    set -- $(box "$ses")
    x=$(($1 + $3 + 1)) y=$(($2 + $4 + 1))
    vctl pointer $x $y >/dev/null; sleep 0.3
    vctl press left >/dev/null; sleep 0.1
    i=1; while [ $i -le 5 ]; do vctl pointer $((x + i * 30)) $((y + i * 20)) >/dev/null; sleep 0.1; i=$((i + 1)); done
    vctl release left >/dev/null; sleep 1
    kept=$(size "$ses")
    check "$(yes_if "[ -n '$kept' ] && [ '$kept' != '$was' ]")" "its window made larger ($was to $kept)"
    spkill -f vergence-remote-viewer; sleep 1
    vctl spawn "$TARGET/vergence-remote-viewer" >/dev/null
    there "$lst"
    check "$(yes_if "[ '$(size "$lst")' = '$list' ]")" "started again: the list at its own size ($(size "$lst"))"
    w=$(line "$lst" | cut -d' ' -f1)
    n=$(vctl find '* > button:Open localhost' | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$w" "$n" press >/dev/null
    there "$ses"
    check "$(yes_if "[ '$(size "$ses")' = '$kept' ]")" "the computer's window at the size it was left ($(size "$ses"))"
    spkill -f vergence-remote-viewer; sleep 1
    vctl spawn "$TARGET/vergence-remote-viewer localhost" >/dev/null
    there "$ses"
    check "$(yes_if "[ '$(size "$ses")' = '$kept' ]")" "and opened by name ($(size "$ses"))"
    spkill -f vergence-remote-viewer; sleep 1
}
