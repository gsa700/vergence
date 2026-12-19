# A tab torn off Terminal into a window of its own: the new window is as
# large as the one it left (it was taller by the title bar's height), and
# text copied in the tab before it was torn off pastes there (it pasted as
# nothing until copied again: the program's own copy was forgotten when the
# new window was told the clipboard). Copying and pasting go on working in
# both windows after.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -f "$home/.local/state/vergence/terminal-windows"
    keptrc=$(cat "$home/.zshrc" 2>/dev/null)
    printf 'alias say="echo copyme; echo copyme; echo copyme; echo copyme; echo copyme; echo copyme"\nalias keepa="cat > %s/a.txt"\nalias keepb="cat > %s/b.txt"\nalias keepc="cat > %s/c.txt"\n' "$OUT" "$OUT" "$OUT" > "$home/.zshrc"
    vctl spawn "$TARGET/vergence-term" > /dev/null
    wait_for 10 win_up vergence-term || { check 0 "Terminal"; return; }
    sleep 1.5
    lines() { vctl windows | grep '"vergence-term"'; }
    geo_of() { echo "$1" | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    t=$(app_index vergence-term)
    vctl focus "$t" > /dev/null; sleep 0.3
    set -- $(geo_of "$(lines | head -1)")
    ox=$1 oy=$2 ow=$3 oh=$4
    vctl key ctrl+shift+t > /dev/null; sleep 1
    vctl type "say" > /dev/null; vctl key Return > /dev/null; sleep 0.8
    dbl() { vctl pointer "$1" "$2" > /dev/null; sleep 0.2; vctl press left > /dev/null; vctl release left > /dev/null; sleep 0.05; vctl press left > /dev/null; vctl release left > /dev/null; sleep 0.5; }
    paste_to() { vctl type "$1" > /dev/null; vctl key Return > /dev/null; sleep 0.5; vctl key ctrl+shift+v > /dev/null; sleep 0.6; vctl key Return > /dev/null; sleep 0.2; vctl key ctrl+d > /dev/null; sleep 0.6; }
    # Copied in the tab before it is torn off.
    dbl $((ox + 30)) $((oy + 90))
    vctl key ctrl+shift+c > /dev/null; sleep 0.5
    t=$(app_index vergence-term)
    set -- $(vctl bar "$t" | awk '$1 == "tab" && $2 == 1 { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }')
    tx=$1 ty=$2
    vctl pointer "$tx" "$ty" > /dev/null; sleep 0.2
    vctl press left > /dev/null
    for d in 40 80 120 160 200 240 300; do vctl pointer $((tx + d)) $((ty + d)) > /dev/null; sleep 0.1; done
    vctl release left > /dev/null
    sleep 1.5
    # The torn-off window: the one that is not where the first was.
    new=$(lines | grep -v "x: $ox, y: $oy," | head -1)
    set -- $(geo_of "$new")
    nx=$1 ny=$2 nw=$3 nh=$4
    check "$(yes_if "[ -n '$new' ] && [ \"\$(lines | wc -l)\" = 2 ]")" "the tab pulled off the row is a window of its own"
    check "$(yes_if "[ '$nw' = '$ow' ] && [ '$nh' = '$oh' ]")" "as large as the window it left ($ow by $oh; it is $nw by $nh)"
    echo "  .. first at $ox,$oy; torn off at $nx,$ny; focused: $(vctl focused 2>&1 | head -2 | tr '\n' ' ' | cut -c1-160)" >&2
    dbl() { vctl pointer "$1" "$2" > /dev/null; sleep 0.2; vctl press left > /dev/null; vctl release left > /dev/null; sleep 0.05; vctl press left > /dev/null; vctl release left > /dev/null; sleep 0.5; }
    paste_to() { vctl type "$1" > /dev/null; vctl key Return > /dev/null; sleep 0.5; vctl key ctrl+shift+v > /dev/null; sleep 0.6; vctl key Return > /dev/null; sleep 0.2; vctl key ctrl+d > /dev/null; sleep 0.6; }
    # A: what was copied before the tear, pasted in the torn-off window, nothing copied again.
    paste_to keepa
    a=$(cat "$OUT/a.txt" 2>/dev/null | tr -d '\n')
    check "$(yes_if "[ '$a' = copyme ]")" "copied in the tab before, pasted in its new window ($a)"
    # B: copy again, paste again.
    dbl $((nx + 30)) $((ny + 90))
    vctl key ctrl+shift+c > /dev/null; sleep 0.5
    paste_to keepb
    b=$(cat "$OUT/b.txt" 2>/dev/null | tr -d '\n')
    check "$(yes_if "[ '$b' = copyme ]")" "copied again there and pasted ($b)"
    # C: paste in the first window.
    vctl pointer $((ox + 300)) $((oy + 300)) > /dev/null; sleep 0.2; vctl press left > /dev/null; vctl release left > /dev/null; sleep 0.4
    paste_to keepc
    c=$(cat "$OUT/c.txt" 2>/dev/null | tr -d '\n')
    check "$(yes_if "[ '$c' = copyme ]")" "and pasted in the window it left ($c)"
    shot MEM-1 end > /dev/null
    printf '%s' "$keptrc" > "$home/.zshrc"
}
